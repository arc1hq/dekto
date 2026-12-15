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
- **`execute` keeps `timeout_global`**, because its body is never a stream. Its deadline
  can still end a read in the middle of its wait.
- **A pipe joins the worker that reads a body to the JS thread that asks for it**
  (`client/pipe.rs`). It is a type on its own, tested without sockets. The worker pool does
  not use it yet, so the next two sections are not true of app requests so far.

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
- The three kinds of resumed read stay tested. If a ureq upgrade breaks one, the fallback
  is a 300 s idle limit on every request.
- A cancel shuts the agent down, as for any request. The flag alone is seen at the next
  tick.
- Cancels and timeouts end the pipe first and shut the agent down second, outside every lock,
  because a read cut off by the shutdown can look like the body's clean end.
- A worker waiting for room is in no socket, so a shutdown does not reach it. Every change
  from the other side wakes it through the pipe: room, a new mode and each ending.
- The gate's changes are added up, never applied as if in order: two threads can bring theirs
  the other way round.
- The pipe never reads the time. Callers pass it in, and a timeout is checked again under the
  lock, since a byte may have moved after the clock looked.

## Limits of this design

- A stream's silence is noticed at a tick, so it can end up to 60 s after the 300 s.
- Outside `execute`, the phases before the head are bounded one by one, not together, so a
  server that uses up several of them holds the request that much longer than 300 s.
- Outside `execute`, the deadline is checked between reads. A read that is waiting when it
  passes ends at the next byte or tick, up to 60 s later.
- Bytes that yield nothing to read do not return from ureq. A server that sends chunk
  trailers without end, or one TLS record a byte at a time, keeps a read going, and with it
  the thread, past the deadline and the stream's idle limit. A cancel ends it. `execute` is
  not affected, because `timeout_global` is checked on each of ureq's own reads.
- A stream of gzip that inflates to nothing is never silent and never yields, so one read
  goes on for as long as the server sends. A cancel ends it at the next bytes.
- A connection that a cancel shut down can look like the body's clean end. Whoever reads has
  to look at the cancel flag before it believes an end.
