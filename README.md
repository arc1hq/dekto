# Tansy

Native desktop apps in React and TypeScript, drawn on the GPU by
[GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui). Pre-alpha.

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
pnpm gallery      # also: pnpm counter, pnpm stall
pnpm updates      # the over-the-air update demo (docs/ota.md, "Try it")
pnpm dev:gallery  # the same with `tansy dev`: reloads on every save
pnpm dev:native   # an app with its own Rust modules (docs/native-modules.md)
pnpm check        # formatting, lints, type checks and all tests
```

The runner takes `--title`, `--width`, `--height`, `--min-width`, `--min-height`, `--titlebar` and `--timings` after the bundle path.

## Layout

| Path                           | Role                                                       |
| ------------------------------ | ---------------------------------------------------------- |
| `crates/tansy-core`            | Node tree, op protocol, atomic apply                       |
| `crates/tansy-gpui`            | The only crate that depends on GPUI                        |
| `crates/tansy-js`              | The only crate that depends on QuickJS; owns the JS thread |
| `crates/tansy-runner`          | The binary that wires them together                        |
| `crates/tansy-assets`          | Bounded PNG and JPEG loading for images                    |
| `crates/tansy-updates`         | Signed update packages, the update store, rollback         |
| `crates/tansy-module`          | Values, the Module trait and limits for native modules     |
| `packages/tansy`               | React reconciler and components                            |
| `packages/tansy-cli`           | The `tansy` command: [`tansy dev`](docs/dev.md), updates   |
| `packages/runner-darwin-arm64` | The prebuilt runner, private; `pnpm build:runner` fills it |

Contracts: [protocol](docs/protocol.md), [host](docs/host.md),
[host APIs](docs/host-apis.md), [updates](docs/ota.md),
[native modules](docs/native-modules.md), [packaged apps](docs/packaging.md)
(`tansy package` makes `dist/<Name>.app`, signed ad hoc or with a Developer ID, and with
`--zip` `dist/<Name>.zip`; `tansy notarize` has Apple notarize a Developer ID signed one).

## License

[Apache-2.0](LICENSE)
