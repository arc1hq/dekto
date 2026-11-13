# Tansy

Tansy is a pre-alpha framework for native desktop apps written in React and TypeScript.
The Rust runner evaluates a classic JS bundle on its own thread and renders the retained tree in a GPUI window.
The counter demonstrates React state updates from native clicks; the stall example deliberately blocks JS while the native window continues drawing.
Bundles are local files today; over-the-air delivery is not implemented.

Install Node 24, pnpm 10 and rustup, then run `pnpm install` and `pnpm check`.
Run `pnpm counter` or `pnpm stall` to build both bundles and launch the selected example with the release runner.
The runner also accepts `--title`, `--width`, `--height` and `--timings` after the bundle path.
Unix requires a 4 MiB main-thread stack (the default macOS and Linux limits pass); the runner checks the process soft stack limit with `getrlimit(RLIMIT_STACK)` before opening a window. This checks the process budget, not the remaining stack or a custom embedding thread’s stack.
Windows builds reserve 8 MiB at link time.
See [the protocol](docs/protocol.md), [host contract](docs/host.md) and
[host APIs for app developers](docs/host-apis.md).
