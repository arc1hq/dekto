# Dekto

<a href="https://dekto.dev">
  <img src=".github/banner.svg" width="1000" alt="In Dark, the narrow block of the dekto logo turns into a text caret and types a few lines of React, while the wide block opens into a Mac window that draws each line; a pointer clicks the counter to 3 and turns on a switch named Light, which turns the whole picture light, and both blocks fold back into the logo" />
</a>

Native desktop apps in React and TypeScript, drawn on the GPU by
[GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui). Early preview.

React runs in QuickJS on its own thread. Each commit becomes one batch of ops that a
Rust-owned node tree applies atomically. GPUI draws that tree, and hover, scrolling,
animation and list virtualisation run in Rust without calling JS on each frame. UI and app
logic ship as a JS bundle that can update over the air: signed update packages from a local
or HTTPS update source, with rollback of a package that fails its trial
([updates](docs/ota.md)).

## Run

Requires Node 24, pnpm 10 and rustup.

```sh
pnpm install
pnpm counter      # also: pnpm stall
pnpm gallery      # every component in a Mac component browser (examples/gallery)
pnpm chat         # an AI chat app with a demo server (examples/chat/README.md)
pnpm menu-bar     # an app that runs from the menu bar only (examples/menu-bar)
pnpm updates      # the over-the-air update demo (docs/ota.md, "Try it")
pnpm dev:chat     # the same with `dekto dev`: a save keeps the app's state
pnpm testbench    # the test bench: every component in many states, for Dekto's own tests
pnpm dev:native   # an app with its own Rust modules (docs/native-modules.md)
pnpm check        # formatting, lints, type checks and all tests
pnpm pack:release # the npm packages in dist/npm, checked; publishes nothing (docs/dev.md)
```

The runner takes `--title`, `--width`, `--height`, `--min-width`, `--min-height`, `--titlebar`, `--menu-bar-app` and `--timings` after the bundle path.

## Layout

| Path                           | Role                                                       |
| ------------------------------ | ---------------------------------------------------------- |
| `crates/dekto-core`            | Node tree, op protocol, atomic apply                       |
| `crates/dekto-gpui`            | The only crate that depends on GPUI                        |
| `crates/dekto-js`              | The only crate that depends on QuickJS; owns the JS thread |
| `crates/dekto-runner`          | The binary that wires them together                        |
| `crates/dekto-assets`          | Bounded PNG and JPEG loading for images                    |
| `crates/dekto-updates`         | Signed update packages, the update store, rollback         |
| `crates/dekto-module`          | Values, the Module trait and limits for native modules     |
| `packages/dekto`               | React reconciler and components                            |
| `packages/dekto-cli`           | The `dekto` command: [`dekto dev`](docs/dev.md), updates   |
| `packages/runner-darwin-arm64` | The prebuilt runner; `pnpm build:runner` fills it          |

Contracts: [protocol](docs/protocol.md), [host](docs/host.md),
[host APIs](docs/host-apis.md), [updates](docs/ota.md),
[native modules](docs/native-modules.md), [packaged apps](docs/packaging.md)
(`dekto package` makes `dist/<Name>.app`, signed ad hoc or with a Developer ID, and with
`--zip` `dist/<Name>.zip`; `dekto notarize` has Apple notarize a Developer ID signed one).

## License

[Apache-2.0](LICENSE)
