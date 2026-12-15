# NET-STREAM: A response body is read piece by piece, and a quiet stream reads on

## Context

`fetch` settles once, with the whole body ([APP-FETCH](APP-FETCH.md)). An app that shows an
AI reply as it is written needs the head first and then each piece as it arrives, for as
long as the reply takes.

Two things stood in the way in dekto-net. The 300 s deadline was ureq's `timeout_global`,
which is fixed before the request is sent and covers the body too. The 60 s idle limit is
also fixed at that point, when nobody knows yet whether the app will stream the body.

## Decision

- **Open, then read.** `Agent::open` returns the final response's head, after redirects,
  and a `BodyReader` on the connection. Each read returns as soon as any byte of the body
  is there. `Agent::execute` is the same open followed by reading everything.
- **A body starts out bounded and can be made a stream.** Until its `StreamSwitch` is
  used, it keeps the request's deadline, the idle limit and the 16 MiB wire cap. A stream
  has none of them. It fails `timeout` once one wait for the body's next bytes on the wire
  has lasted 300 s (`STREAM_IDLE_TIMEOUT`).
- **The idle limit is a tick.** When a read has been quiet for 60 s, `Wire`, below the
  gzip decoder, looks at the switch. A stream's read is made again on the same connection;
  any other body fails `timeout`. The switch is looked at then, not when the read began, so
  a body made a stream while a read waits survives that wait.
- **The deadline before the head is a limit per phase.** ureq has no limit that stops at
  the head. So `open` gives the name lookup, the connect, sending the head, sending the
  body and receiving the head each what was left of the deadline when the hop began.
- **A request wanted whole keeps `timeout_global`**: `Agent::execute` and `Owner::submit`,
  whose bodies are never a stream. Its deadline can still end a read in the middle of its
  wait.
- **A pipe joins the thread that reads a body to the JS thread that asks for it**
  (`client/pipe.rs`). Every request of a `Client` runs through one. `Owner::open` hands out
  the head, and `Ticket::read` asks for the body. `Owner::submit`, which app `fetch` uses so
  far, asks for all of it before the head goes out and collects it.
- **A body that can wait for JS is lent its thread**, so that open streams do not hold up
  other requests ([Lending](#lending)).
- **One clock per client ends every body that is due** ([The clock](#the-clock)).

## The three modes

JS changes the mode only by asking, and no mode is ever entered again once left.

| Mode          | Entered when               | The worker reads              | JS gets                                            |
| ------------- | -------------------------- | ----------------------------- | -------------------------------------------------- |
| **Undecided** | the head arrives           | ahead, until the body is held | one answer at the body's end, unasked              |
| **Rest**      | JS asks for everything     | on, to the 16 MiB cap         | one answer at the end, or `too_large` past the cap |
| **Stream**    | JS asks for the next bytes | while fewer than 256 KiB wait | one answer per ask, of at most 256 KiB             |

An undecided body is **held**, with its worker waiting, once any of these is reached:

- 16 MiB of it, which is all that can be read whole;
- 256 KiB of it, when its `Content-Length` is already over 16 MiB;
- for gzip, 16 MiB less 128 KiB on the wire. Its reader fails for good past 16 MiB on the
  wire, and one read can fill the decoder's 64 KiB buffer after a short piece that yields
  nothing. Without this, gzip that barely compresses would fail before JS had chosen.

A held body can still go either way. Asked for whole, it reads on and ends at exactly
16 MiB or fails `too_large` one byte later; it fails at once when its `Content-Length` or
its wire count is already over.

## The pipe

- **One ask at a time.** A second one is refused, and so is asking for everything once the
  body is a stream. Asking never waits.
- **Answers are returned, not sent.** Whoever caused one (JS's ask, the worker's write or
  ending, the clock) gets it back and delivers it after the pipe's lock is gone. A stream
  answers only an ask, its ending included, and any other body has one answer in all. So two
  answers of one body are never under way together, and none can overtake another.
- **The first ending wins** and later ones are ignored, whether they come from the reader, a
  cancel or the clock. What each does:

  | Ending         | Undecided or rest           | Stream with an ask waiting | Stream with no ask waiting                            |
  | -------------- | --------------------------- | -------------------------- | ----------------------------------------------------- |
  | The body's end | answers with everything     | answers with the end       | the next asks get the bytes, the last marked so       |
  | A reader error | drops the bytes, answers it | answers with it            | the next asks get the bytes, then the error           |
  | `timeout`      | drops the bytes, answers it | answers with it            | drops the bytes; the next ask gets `timeout`          |
  | A cancel       | drops the bytes, no answer  | no answer                  | drops the bytes, no answer, also after another ending |

  A reader error keeps a stream's bytes, so what an app sees of a reply that breaks off does
  not depend on how fast it read. A timeout drops them, because bytes wait that long only for
  an app that stopped reading, and giving them back is what the limit is for.
- **One silence limit for both sides.** A body that was never held and is no stream is due at
  its request's deadline. A stream, and a body from its hold on, is due when for 300 s no
  byte moved into the pipe or out of it. Asking moves no byte. An ended body is never due.
- **The gate.** A held body counts whole against the session's 32 MiB of untaken bytes, and a
  stream counts what it holds over its 256 KiB, which it can only have read before it was
  one. Any other body counts nothing until its answer is delivered. The pipe returns each
  change and takes no lock of the client's.
- **A stream that has ended waits for its reader without a limit.** What the app has not read
  stays charged, until it is read, the request is cancelled, or the owner closes, which the end
  of its session does. Data that arrived in full is not thrown away for being read late: it
  holds neither a thread nor a connection, and an app only uses up its own 32 MiB.

## Lending

A client runs at most 6 workers (`MAX_WORKERS`), and a request keeps its thread until its body
has ended. That is at most the deadline for a body that is wanted whole, but as long as JS
likes for one that is held or a stream. Six of those would stop every other request.

So once a body is held or made a stream, its thread stops counting as a worker, and if a
request is queued a replacement starts. The thread itself goes on reading: nothing moves from
one thread to another, and the agent stays with the connection.

- At most 32 bodies are lent a thread (`MAX_STREAMS`), over all owners, so a client never has
  more than 38 threads that run requests.
- A further one works as any other, but its thread keeps its worker's place. When a lent body
  ends, the oldest of these is lent its thread instead, and the thread that came free takes the
  worker's place.
- A thread whose lent body has ended is a worker again if fewer than 6 run. Otherwise it ends.
- Threads are named `dekto-net-<n>` from a counter that only goes up, so a name never stands
  for two threads of one client.
- The client's stop waits for all of them. It keeps handles of the clock and the first 6 only,
  because later ones come and go for as long as the app streams. So only those are in the
  counts it returns.

## The clock

A reader looks at its limits between two of ureq's reads, and one such read goes on for as long
as bytes arrive that yield nothing: chunk trailers without end, one TLS record a byte at a time,
gzip that inflates to nothing. And a thread that waits for room reads nothing at all.

So each client has one thread more, `dekto-net-clock`. It starts with the first body, sleeps
until the earliest due time of the bodies being read, and ends a body that is due with
`timeout`: the pipe first, then the agent. The app sees `timeout` and never the shutdown that
followed. While no body is being read it sleeps without a time, so it costs nothing.

It is woken when a body becomes due before it would wake: a new body, or one that is held or
made a stream, whose silence limit can end before the request's deadline does. No other change
brings a due time forward. When bytes move, the due time only gets later, which the clock finds
out when it wakes. The reader's own limits stay, and end the common cases without it.

If the clock's thread cannot start, the request fails `crashed`, since nothing would bound its
body.

## Why

A second agent with a 300 s idle limit for streams would have to be chosen before the
request is sent. One 300 s limit for every request would notice a dead server four minutes
later. Ticking needs neither.

The tick sits below the decoder because flate2 treats an error as the end of the gzip
stream: read again after one, it reports a clean end. For the same reason a `BodyReader`
that failed stays failed.

Reading again after a timeout is not something ureq promises. In 3.5.2 the connection's
buffers and the chunk parser keep their state, and so does rustls in the middle of a
record. `crates/dekto-net/src/tests/streaming.rs` holds each case: a chunk cut in its size
and in its data, a `Content-Length` body, and TLS records cut after 7 bytes.

## What the code must keep doing

- Only ureq's `Timeout::PerRead` is waited out. Its other timeouts stay passed once they
  pass, so reading on would spin.
- The order of locks is a pipe's, then the client's, never the reverse. It is written where the
  client's lock is declared (`Shared` in `client.rs`). Nobody takes both today.
- An ending reaches an agent only through its request's slot, which the thread clears before it
  takes the next request. Otherwise a late cancel or timeout would end a request it has nothing
  to do with.
- The client is told that a body is held or a stream at the pipe's `Step::lends`, not at JS's
  first ask for a piece: a held body that is asked for whole has left its deadline behind too.
  The thread is lent, the reader switched and the clock woken there.
- An error that answers JS's ask at once also shuts the agent down, because the body's thread
  can still be inside a read.
- The three kinds of resumed read stay tested. If a ureq upgrade breaks one, the fallback
  is a 300 s idle limit on every request.
- A cancel shuts the agent down, as for any request. The flag alone is seen at the next
  tick.
- Cancels and timeouts end the pipe first and shut the agent down second, outside every lock,
  because a read cut off by the shutdown can look like the body's clean end.
- A worker waiting for room is in no socket, so a shutdown does not reach it. Every change
  from the other side wakes it through the pipe: room, a new mode and each ending.
- The gate's changes are added up apart from the leases, and never clamped or dropped: two
  threads can bring theirs the other way round, and one can come after its owner is gone.
- The pipe never reads the time. Callers pass it in, and a timeout is checked again under the
  lock, since a byte may have moved after the clock looked.

## Limits of this design

- The phases before the head are bounded one by one, not together, for a request opened rather
  than wanted whole. A server that uses up several of them holds it that much longer than
  300 s. The clock starts with the body.
- A name lookup and a TCP connect cannot be interrupted, by the clock or by anything else. The
  connect limit bounds them.
- `Agent::open` without a client has no clock. Its stream's silence is noticed at a tick, up to
  60 s late, and so is a deadline that passes while a read waits. Bytes that yield nothing keep
  its read going past every limit, until a cancel.
- With 38 bodies held or streaming, no other request runs until one of them ends. The clock ends
  only those on which no byte moves for 300 s.
- A connection that a cancel shut down can look like the body's clean end. Whoever reads without
  a pipe has to look at the cancel flag before it believes an end.
