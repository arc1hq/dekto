# WEB-SOCKET: Dekto has its own WebSocket client

## Context

Realtime APIs and chat servers speak WebSocket (RFC 6455), and an app had no way to reach
them. `fetch` already settles most of what a socket needs: the URL policy, TLS checked
against the macOS trust store, and worker threads with a bounded stop
([APP-FETCH](APP-FETCH.md)). What is missing is the opening handshake, the framing, and a
thread that keeps one connection going both ways.

This record covers the types, the codec and the handshake. Nothing uses them yet: the socket
thread, the engine's side and the `WebSocket` global build on them.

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

In `dekto_core::socket`. The thread and the engine's side keep the ones that count sockets,
queues and time.

| Constant                    | Value           | Past it                                         |
| --------------------------- | --------------- | ----------------------------------------------- |
| `MAX_SOCKETS`               | 16 per session  | `busy`                                          |
| `MAX_MESSAGE_BYTES`         | 16 MiB each way | received: `too_large`, and the server gets 1009 |
| `MAX_UNTAKEN_MESSAGES`      | 256             | the connection is read no further               |
| `MAX_UNTAKEN_MESSAGE_BYTES` | 1 MiB           | the connection is read no further               |
| `MAX_SEND_QUEUE_BYTES`      | 16 MiB          | the socket fails                                |
| `MAX_PROTOCOLS`             | 16 names        | `SyntaxError`                                   |
| `MAX_PROTOCOL_BYTES`        | 1,024 in all    | `SyntaxError`                                   |
| `MAX_CLOSE_REASON_BYTES`    | 123             | `SyntaxError`                                   |
| `PING_AFTER`                | 30 s            | a ping is sent                                  |
| `PONG_WAIT`                 | 30 s more       | the socket fails                                |
| `CLOSE_WAIT`                | 5 s             | the socket fails                                |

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

## What the code must keep doing

No byte sequence from a server may panic, and no announced length may cause an allocation.
`codec.rs` and `handshake.rs` stay free of I/O, clocks and randomness. Every frame we send
has a masking key of its own, drawn from the operating system's randomness. No extension is
accepted without the code that implements it. `codec/tests/peer.rs` is written from the RFC
and does not call the codec, so that the two can disagree.
