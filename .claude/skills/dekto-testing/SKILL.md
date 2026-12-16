---
name: dekto-testing
description: Where Dekto's tests go and which shared harness to use. Load before adding or moving a test in Rust or TypeScript, or when a test needs a window, a whole app session, a runner process, fixtures or golden batches.
---

# Testing in Dekto

Every behaviour you add has a test that fails without it. Cover error paths and
invariants, not only the happy path. Never synchronise with sleeps or depend on
wall-clock time. In GPUI tests, drive the clock with `advance` and `step`.

## Pick the harness

Reuse these instead of writing your own. `check:repo` reports helpers copied between
test files.

| You need                                                                     | Use                                                                                                                                |
| ---------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| A production `Surface` in a GPUI test window: batches, input, painted output | `TestWindow` in `crates/dekto-gpui/src/tests/support.rs` ([guide](../../../docs/gpui/README.md#testwindow))                        |
| A whole app session with transport, menus and alerts, behind a public API    | `headless::Headless` (`crates/dekto-gpui/src/test_support/headless.rs`)                                                            |
| Replacing a session in a running process                                     | `headless::Sessions`                                                                                                               |
| A real runner process over pipes in `--dev` mode                             | `Runner` in `crates/dekto-runner/tests/dev.rs`                                                                                     |
| Other whole-process runner tests                                             | `crates/dekto-runner/tests/support/mod.rs`                                                                                         |
| dekto-core integration                                                       | `crates/dekto-core/tests/integration/support.rs`. New tests are modules of `tests/integration/main.rs`, not new files in `tests/`. |
| Protocol fixtures from Rust                                                  | `fixture::parse` (`crates/dekto-core/tests/integration/support/fixture.rs`)                                                        |
| A JS realm with the real reconciler                                          | `createRealm` (`packages/dekto/src/realm.test-helper.ts`)                                                                          |
| Fixtures and goldens from TS                                                 | `readFixture`, `expectGolden` (`packages/dekto/src/fixture.test-helper.ts`)                                                        |
| One case per prop kind and wire key                                          | `wire-prop-cases.test-helper.ts`                                                                                                   |
| What core keeps for one element                                              | `native-node.test-helper.ts`                                                                                                       |
| Host-sibling search steps of a commit (placement cost)                       | `host-sibling-steps.test-helper.ts`                                                                                                |
| Raw texts a batch wrote; a text that grows is an `append_text` op            | `textWrites`, `textAfter` (`packages/dekto/src/batch-ops.test-helper.ts`)                                                          |
| An app's `Storage` over a Map, for a realm's services                        | `storageOver` (`packages/dekto/src/storage.test-helper.ts`)                                                                        |
| Signed update packages, and an `HttpsConfig` trusting the test TLS root      | `dekto-updates`'s `test-support` feature (`dekto_updates::testing`, `testing::tls::trusted`)                                       |
| A loopback HTTPS server and its test-only root                               | `dekto-net`'s `test-support` feature (`dekto_net::testing::tls::{TlsServer, TEST_ROOT}`)                                           |
| A loopback plain-HTTP server for app fetch                                   | `dekto-net`'s `test-support` feature (`dekto_net::testing::Server`)                                                                |
| A loopback WebSocket server played byte by byte, plain or TLS                | `dekto-net`'s `test-support` feature (`dekto_net::testing::socket::{SocketServer, SocketPeer}`)                                    |
| A socket in a JS session whose client the test plays by hand                 | `ByHand` in `crates/dekto-js/src/socket/tests.rs`; `src/tests/socket.rs` reaches the private functions, `src/tests/web_socket.rs` the `WebSocket` class                             |
| A loopback reply whose pieces the test releases one by one, plain or TLS     | `dekto_net::testing::{Script, Cue}` with `Reply::Script`, also in `testing::tls`; `byte_by_byte()`, `then_stall()` (plain HTTP)    |
| A `fetch` response the test gives a whole session by hand, part by part      | `http::tests::ByHand` with `Running` (`crates/dekto-js/src/tests/mod.rs`), as in `crates/dekto-js/src/tests/web_body.rs`           |
| The prelude's `fetch` in an engine that collects only when the test asks     | `with_fetch` in `crates/dekto-js/src/session/http_calls/tests.rs`                                                                  |
| A new loopback test server (another protocol or wrapper)                      | `dekto_net::testing::Loopback`: the accept loop, connection count, records and stop the servers above are built on                |
| An HTTPS round trip through app fetch's agent                                | `dekto_net::Agent::with_test_root` with `dekto_net::testing::tls::TEST_ROOT`                                                       |

## Shared fixtures

The TypeScript and Rust suites both check these, so a change to one moves both.

- `fixtures/protocol/`: op batches and host messages. They leave out the current
  protocol version, which the loaders fill in; only the counted old-version cases state
  one ([Versions](../../../fixtures/protocol/README.md#versions)).
- `fixtures/reconciler/`: golden batches the real React reconciler emits.
- `fixtures/updates/`: packages signed with a test-only key, plus `ed25519.json` and
  `sources.json` holding the runner's verdict on each key, signature and source.
- `fixtures/packaging/`: `launch.json` files `dekto package` writes.
- `packages/dekto-cli/fixtures/{stacks,macho}/`: captured engine stacks and a Mach-O
  header. Each README has the capture command, so don't edit them by hand.

## Where test code lives

- A test that needs a module's private items goes in `<module>/tests.rs` or
  `<module>/<topic>_tests.rs`, declared `#[cfg(test)] mod tests;`. A production file
  holds no inline test module over about 150 lines.
- A test module that needs a feature is still declared with a bare `#[cfg(test)]`. Its
  file starts with the gate, for example `#![cfg(feature = "serde")]`, so clippy reads it
  as test code.
- Every `tests/*.rs` crate root carries `#![cfg(test)]` among its leading inner
  attributes.
- `dekto-gpui` production code reaches tests through one-line hooks only:
  `test_count!` counters, oracle bodies in `<module>/oracle_tests.rs`, and accessors in
  `debug_tests.rs` that return named-field structs. Both kinds of hook are capped by
  `check:repo` ([details](../../../docs/gpui/README.md#test-hooks-in-production-files)).
- TS helpers are `*.test-helper.ts` files beside the code they serve.

## In test code

- Write `.unwrap()`, `.expect("why")` and plain indexing. Never suppress
  `unwrap_used`, `expect_used`, `panic` or `indexing_slicing` in a `#[test]` or under a
  bare `#[cfg(test)]`, because `clippy.toml` already allows them there. Helpers under
  `cfg(any(test, …))`, `feature = "test-support"`, examples and benches get no such
  allowance.
- In new tests, assert the specific error variant (`assert_eq!(result, Err(…))`), not
  just `is_err()`, which also passes on the wrong error.
- A timing benchmark never asserts on time. It gates on counts: frames, restyles,
  requests, work budgets.

## Repeating tests to find a race

- Put a time limit on every process, so that a hang is a result and not a stuck terminal.
- One run of dekto-net's socket tests leaves about 150 loopback ports in TIME_WAIT for 30 s, of
  the 16,384 macOS has. Some 18 rounds of six processes without a pause use them all, and tests
  then fail with `AddrNotAvailable`. Pause 30 s between bursts.
