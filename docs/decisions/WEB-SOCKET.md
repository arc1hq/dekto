# WEB-SOCKET: Dekto has its own WebSocket client

## Context

Realtime APIs and chat servers speak WebSocket (RFC 6455), and an app had no way to reach
them. `fetch` already settles most of what a socket needs: the URL policy, TLS checked
against the macOS trust store, and worker threads with a bounded stop
([APP-FETCH](APP-FETCH.md)). What is missing is the opening handshake, the framing, and a
thread that keeps one connection going both ways.

This record covers the types, the codec, the handshake and the socket's thread. The engine's
side (`dekto-js`, `socket.rs` and `session/socket_calls.rs`) is built on their types. Apps
reach it through the `WebSocket` global (`crates/dekto-js/src/web/socket.js`), and the
runner's adapter (`crates/dekto-runner/src/net.rs`) joins the two.

## Decision

- **Our own client, with no new package.** dekto-net gains direct dependencies on
  `httparse`, `ring` and `base64`, each at the version already locked.
- **The protocol is pure functions of bytes.** `socket/codec.rs` and `socket/handshake.rs`
  do no I/O, read no clock and draw no random numbers. The caller passes in the handshake's
  nonce and one masking key per frame. A key cannot be copied, so no frame reuses one.
- **The types and limits are in `dekto_core::socket`**, so dekto-js decodes JS into them
  without depending on the client. URLs, headers and error codes are `fetch`'s.
- **Headers follow `fetch`'s rules.** An app may set its own, such as `Authorization`. The
  ones `fetch` drops are dropped here too, and so is every `Sec-WebSocket-` one. There is no
  `Origin` unless the app sets one.

## Why not tungstenite

`tungstenite` is a codec over a stream its caller provides. Its own TLS features offer
Mozilla's roots or the system's root list, not the platform verifier. So the policy, the
connect, TLS, the thread, the queues and the timers are ours either way. The choice is about
the codec and the handshake only:

|                              | tungstenite, default features                                        | tungstenite without `handshake` | our own  |
| ---------------------------- | -------------------------------------------------------------------- | ------------------------------- | -------- |
| New packages in the lock     | 8                                                                    | 1                               | 0        |
| Code we write for this part  | a stricter handshake check                                           | the handshake                   | both     |
| Code we take on              | 5,519 lines, with the server's side and `unsafe`                     | most of the same                | none     |
| Memory for an announced size | reserved at once, up to the frame limit                              | the same                        | none     |
| Handshake gaps               | refuses `Connection: keep-alive, Upgrade`; does not check extensions | ours                            | ours     |
| Tested with any bytes        | no fuzz targets in the package                                       | through a stream that is faked  | directly |
| Use in the world             | wide                                                                 | the same                        | none     |

A client needs half of a small, well specified protocol: no server role, no extensions, no
masked input. Our own adds no package, and the workspace's lints against panics and unsafe
code cover all of it.

The case against it is the last row: new protocol code has new bugs. The tests answer it.
They hold the RFC's own example frames. A second decoder and encoder, written apart from the
codec and in another style, must agree with it on random streams, on broken ones down to
which rule was broken, and on bytes that are no frames at all. If the codec still proves
wrong in use, tungstenite without `handshake` can replace `codec.rs` alone.

## Limits

In `dekto_core::socket`, apart from `MAX_QUEUED_MESSAGES`, which is dekto-net's own.

| Constant                    | Value           | Past it                                         |
| --------------------------- | --------------- | ----------------------------------------------- |
| `MAX_SOCKETS`               | 16 per session  | `busy`                                          |
| `MAX_MESSAGE_BYTES`         | 16 MiB each way | received: `too_large`, and the server gets 1009 |
| `MAX_UNTAKEN_MESSAGES`      | 256             | the connection is read no further               |
| `MAX_UNTAKEN_MESSAGE_BYTES` | 1 MiB           | the connection is read no further               |
| `MAX_SEND_QUEUE_BYTES`      | 16 MiB          | the socket fails `too_large`                    |
| `MAX_QUEUED_MESSAGES`       | 262,144         | the socket fails `too_large`                    |
| `MAX_PROTOCOLS`             | 16 names        | `SyntaxError`                                   |
| `MAX_PROTOCOL_BYTES`        | 1,024 in all    | `SyntaxError`                                   |
| `MAX_CLOSE_REASON_BYTES`    | 123             | `SyntaxError`                                   |
| `PING_AFTER`                | 30 s            | a ping is sent                                  |
| `PONG_WAIT`                 | 30 s more       | the socket fails `timeout`                      |
| `CLOSE_WAIT`                | 5 s             | the socket fails `timeout`                      |

The answer's head is held to `fetch`'s limits: 64 KiB and 128 headers.

## The handshake

The answer is admitted only if all of this holds. Anything else fails `protocol`.

- It is HTTP/1.1 with status 101. A redirect fails, so a server cannot steer a socket at a
  local service. An interim response before the 101 fails too.
- `Upgrade` is `websocket` and nothing else, and `Connection` lists `upgrade` (`keep-alive,
  Upgrade` is fine), both in any letter case.
- `Sec-WebSocket-Accept` is there once and has exactly the key's value.
- There is no `Sec-WebSocket-Extensions`, because none is offered.
- `Sec-WebSocket-Protocol` names one offered subprotocol, once and in its exact spelling. It
  is missing only when none was offered. RFC 6455 lets a server leave its choice out; the
  WebSocket standard makes that a failure, and we follow the standard.

Two offered names that differ only in letter case count as a repetition, as the Web Platform
Tests have it.

The head is parsed once, when its empty line has arrived, so a server that sends it a byte at
a time costs no more than one that does not. Bytes after the head are left for the codec,
because a server may send its first frame in the same packet.

## The codec

- **One event per call.** The decoder reads from the front of its input up to the end of one
  message or control frame. So the thread can stop between any two messages when JS is
  behind, even inside one read full of tiny ones.
- **Nothing is allocated for an announced length.** A message's buffer grows as its bytes
  arrive, by doubling, never past the limit. A frame that would take its message over the
  limit is refused at its header. A length with its top bit set, which the RFC forbids, is
  refused the same way, with 1009.
- **Violations are final and found early.** Each is reported at the first byte that shows it.
  Reserved bits, unknown opcodes, masked frames, long or fragmented control frames, lengths
  in more bytes than they need, fragments out of place and broken close frames get 1002. Text
  that is not UTF-8 gets 1007.
- **Text is checked as it arrives**, across frames and reads, with at most three bytes of an
  unfinished character kept aside.
- **Close codes a server may send** are 1000–1003, 1007–1014 and 3000–4999. 1012–1014 were
  registered after the RFC. An app may send 1000 and 3000–4999.
- **After the server's close frame** everything is ignored.
- **A message we send goes out in frames of at most 32 KiB.** A pong or a close can go between
  them, so it never waits for a whole 16 MiB message, and only one frame's bytes are copied
  to be masked.

## The thread

Each socket has one thread, which waits in one `poll` for its connection and for the app.
What the app does goes into a `Link` behind a mutex, and a byte on a socket pair wakes the
thread. So `send` and `close` never wait, and no lock is held while the thread does.

- **The lookup and the TCP connect have a helper thread**, because neither can be
  interrupted. The socket's own thread waits for the result like for everything else, so an
  app can close a socket whose lookup hangs and hear of it at once.
- **The helper holds the socket's slot** until the lookup and the connect are over. Sockets
  opened and closed in a loop against a name server that does not answer therefore stop at
  `MAX_SOCKETS`, and cannot pile up threads.
- **Trust is `fetch`'s.** The policy is checked with `wss` as `https` and `ws` as `http`. The
  roots are read from the agent `fetch` uses, so one function chooses them for both. Roots of
  a kind the socket does not know fail it.
- **Each step of connecting** (the lookup, TCP, TLS, the handshake) has `fetch`'s connect
  timeout, 15 s. The addresses of a name share TCP's: each but the last gets half of what is
  left.
- **A frame is added only when the last one is gone.** A pong goes first, then messages, then
  the app's close frame. Only the latest ping is answered (RFC 6455 §5.5.3 allows that), so a
  flood of them keeps one pong. After a pong, a message's frame or the close frame goes before
  the next one.
- **The nonce and the masking keys** come from the operating system through ring. If it gives
  none, the socket fails `crashed` and nothing more is sent, not even a close frame.

### An app or a server that falls behind

- **Received.** Each message goes to the app with a lease, which the app drops once it has
  copied the message. While 256 leases are held, or leases for 1 MiB, the thread decodes and
  reads nothing. The system's buffers fill up, and TCP stops the server. Pings are not answered
  meanwhile.
- **A paused socket waits for the app alone.** Its connection is left out of `poll` unless
  there is something to send. POSIX has `poll` report a hang-up on a connection that is asked
  for nothing, at once and every time, which would keep the thread running. (Linux documents
  that it does. macOS 27 did not when we tried it.) So a server that hangs up then is noticed
  when the app has caught up, and until then the socket keeps its slot. The app's close, its
  owner's and a stop reach it at once.
- **Sent.** The limit is on `bufferedAmount`, and a second one on the number of messages covers
  empty ones. The message that passes either fails the socket, as the standard asks for a full
  buffer, and the queue is dropped in that call.
- **After `close()`** at most one more message reaches the app: the one the thread was handing
  over at that moment. A message gets its lease under the lock that `close()` takes, so the rest
  of a read full of small ones is dropped.

In memory, one socket holds at most:

- 17 MiB of received messages: just under 1 MiB, and then one of 16 MiB. A buffer that grew by
  doubling can have up to twice a message's length, though never more than 16 MiB, so 18 MiB is
  the bound. While a long message's buffer grows the last time, up to 16 MiB more are in use.
- 32 MiB of messages to send, though `bufferedAmount` stays at 16 MiB: a message is kept whole
  until its last frame goes. The queue's own entries add at most 8 MiB, and 4 MiB for a moment
  while the queue grows.

Measured at the allocator, with a server and an app that go for the limits: 17.0 MiB of 256
received messages (33 MiB while the last one's buffer grew), and 39.1 MiB of messages to send
with `bufferedAmount` near 16 MiB. An open socket that does nothing has under 50 KB, the test
server's end included.

### Silence

After 30 s in which the server sent nothing, it gets a ping, and 30 s later the socket fails.
Any byte ends the silence, not only a pong. So does room in a connection that had none, because
the server's system made it by taking what was sent; a long upload over a slow line is no
silence. What the app sends does not count by itself. The thread looks at the connection before
it decides, so a pong that has arrived is never missed. While the app is behind nothing is read,
so nothing is counted either, and the server gets its full time again after that.

### TLS buffers

rustls's own buffers are bounded too. It takes at most 64 KiB of plaintext ahead of the
connection, which is two frames, and it is given one at a time. It keeps at most 16 KiB of
received plaintext unread before it refuses more, and one incomplete record of at most
18,437 bytes, or 64 KiB while it joins a handshake message.

### Endings

| What happens                           | The app gets                     | The server gets                |
| -------------------------------------- | -------------------------------- | ------------------------------ |
| The app closes, and the server answers | the server's code and reason     | the queued messages, the close |
| The app closes while connecting        | `stopped`                        | the connection's end           |
| The server closes                      | its code and reason              | the same close frame back      |
| The server breaks the protocol         | `protocol` or `too_large`        | 1002, 1007 or 1009             |
| The connection ends with no close      | `connect`                        | nothing                        |
| The app queues more than the limit     | `too_large`                      | the connection's end           |
| The server is silent after a ping      | `timeout`                        | the connection's end           |
| TLS fails                              | `tls`, or `certificate`          | TLS's own alert                |
| Another limit on time passes           | `timeout`                        | the connection's end           |
| The owner closes or the client stops   | nothing; its receiver is dropped | 1001, if it fits in at once    |

`CLOSE_WAIT` runs from the app's close and starts again whenever the server takes some of a
message or of the close frame. Pongs do not count, because the server decides how many there are.

After a close frame that ends the connection, the thread stays for at most `CLOSE_WAIT` until
the server has closed its side. Closing first, with bytes of the server's unread, would reset
the connection, and the server could lose the frame. The app has been told by then, and an
owner's close or a stop ends the wait.

`Client::stop` waits for the sockets' threads within its bound. Two things it cannot
interrupt: a helper inside a lookup or a connect, which it does not wait for and which shares
only the slot with the client, and macOS verifying a certificate, as with `fetch`.

## What the code must keep doing

No byte sequence from a server may panic, and no announced length may cause an allocation.
`codec.rs` and `handshake.rs` stay free of I/O, clocks and randomness. Every frame we send
has a masking key of its own, drawn from the operating system's randomness. A socket's thread
blocks nowhere but in its `poll`, apart from the certificate check, and holds no lock there.
No extension is accepted without the code that implements it. `codec/tests/peer.rs` is written from the RFC
and does not call the codec, so that the two can disagree.
