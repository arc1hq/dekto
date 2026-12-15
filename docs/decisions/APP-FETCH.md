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
  `[::1]`; a redirect never moves a request onto this machine (loopback, `0.0.0.0` or
  `localhost`, however spelled, over http or https and on any port) unless the URL that
  redirected was on this machine too; no proxy, cookie jar or streaming request bodies;
  gzip inflated by dekto-net; 16 MiB for a request body and for a response body read whole;
  256 requests in flight per session.
- ureq's own decompression features stay off workspace-wide: features unify, and
  dekto-updates must see `Content-Encoding`. A dekto-net test pins this.
- App traffic verifies certificates against the macOS trust store, through ureq's
  `platform-verifier` feature (rustls-platform-verifier, SecTrust). Roots an
  administrator or the user installed, such as an enterprise CA or a TLS-inspecting
  proxy's root, are trusted. dekto-updates keeps Mozilla's roots: it names
  `RootCerts::WebPki` itself, and ureq builds the platform verifier only for
  `RootCerts::PlatformVerifier`, so the unified feature does not change its roots.

## Why

A second crate keeps the update client's locked-down configuration untouched while app
traffic gets redirects and compression. Keeping the types in dekto-core keeps ring's C
build out of every dekto-js test build. A prelude keeps the minimal app's bundle budget.

Desktop apps run on enterprise networks with admin-installed CAs and TLS inspection.
With Mozilla's roots, every app request there fails `certificate`, and nothing in the
app can fix that. NSURLSession apps, which include React Native and Expo apps, trust
the keychain. Updates do not need this, because a package is trusted by its Ed25519
signature, not by TLS. SecTrust may fetch OCSP, CRL or intermediate certificate data
outside ureq's timeouts. That happens on a dekto-net worker thread, so neither JS nor
GPUI waits on it. The redirect rule exists because an https server must not be able to
steer an app's request at a local service.

## What the code must keep doing

Only dekto-updates and dekto-net name HTTP or TLS crates. dekto-net never turns on a ureq
decompression feature. dekto-updates names its roots (`RootCerts::WebPki`) and never
relies on ureq's default. dekto-net's `root_certs()` is the one place app traffic's
roots are chosen. A redirect onto this machine is checked against the URL that
redirected. Every limit is a Rust constant in `dekto_core::http`.

Both crates build their ureq agent with `dekto_net::transport::agent` and classify ureq's
errors with `dekto_net::transport::classify`, so the shared settings cannot drift. The
roots, whether plain `http://` is refused and the `Accept-Encoding` are required fields of
its `Settings`, with no default, and each crate has a test that pins what its production
agent holds. Where the two report a failure differently (a request ureq refuses is
`invalid_argument` for app fetch, `Protocol` for updates), `transport::Failure` keeps both and
its doc lists every difference. A connection that ends before the whole body is `connect` in
both since api-1; app fetch gives it a message of its own (`HttpError::Broken`).

How dekto-net reads a body piece by piece, and which limits a streamed body keeps, is in
[NET-STREAM](NET-STREAM.md). Every app request is opened at its head, where `fetch` resolves.
The body is asked for when the app reads it: whole, or part by part through `response.body`.

What apps get, and every default above in detail, is in
[host-apis.md](../host-apis.md#networking) ("Networking") and
[host.md](../host.md#web-globals-host-interface-7).
