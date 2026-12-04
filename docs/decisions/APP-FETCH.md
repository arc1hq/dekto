# APP-FETCH: Apps get a global `fetch`, served by a second HTTP crate

## Context

Expo and React Native apps call a global `fetch`. A Dekto app had no network access
without a native module, which needs its own runner binary. dekto-updates was the only
crate allowed to name an HTTP or TLS crate, and its client is locked down on purpose: no
redirects, no proxies, no decompression, Mozilla's roots only.

## Decision

- A new crate, `dekto-net`, owns the client behind app `fetch`: the ureq agent, the URL
  policy, manual redirects, gzip inflation, worker threads and cancellation. It and
  dekto-updates are the only crates that name an HTTP or TLS crate, and it depends on no
  UI or JS crate. `pnpm check:repo` enforces both.
- The request and response types, error codes and limits live in `dekto_core::http`, so
  dekto-js decodes JS into them without depending on the client.
- `fetch`, `URL`, `AbortController` and their companions are a prelude the runner
  evaluates before the bundle, so app bundles pay no bytes for them.
- Defaults: HTTPS to any host; plain `http://` only to `localhost`, 127.0.0.0/8 and
  `[::1]`; no proxy, cookie jar or streaming bodies; gzip inflated by dekto-net; 16 MiB
  request and response bodies; 256 requests in flight per session.
- ureq's own decompression features stay off workspace-wide: features unify, and
  dekto-updates must see `Content-Encoding`. A dekto-net test pins this.

## Why

A second crate keeps the update client's locked-down configuration untouched while app
traffic gets redirects and compression. Keeping the types in dekto-core keeps ring's C
build out of every dekto-js test build. A prelude keeps the minimal app's bundle budget.

## What the code must keep doing

Only dekto-updates and dekto-net name HTTP or TLS crates. dekto-net never turns on a ureq
decompression feature. Every limit is a Rust constant in `dekto_core::http`.
