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
