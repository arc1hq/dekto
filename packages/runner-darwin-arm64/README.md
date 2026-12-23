# dekto-runner-darwin-arm64

The prebuilt Dekto runner for macOS on Apple silicon: the native binary that runs a
[Dekto](https://github.com/arc1hq/dekto) app's JavaScript bundle and draws it with GPUI.
`bin/runner.json` states its version, the protocol it speaks and its sha256, which
`dekto-cli` checks before it starts the binary.

## Install

Do not install it yourself: `dekto-cli` depends on it as an optional dependency, and the
package manager installs it on an Apple silicon Mac.

## Docs

- [`dekto dev`](https://github.com/arc1hq/dekto/blob/main/docs/dev.md)
- [Packaged apps](https://github.com/arc1hq/dekto/blob/main/docs/packaging.md)

## License

Apache-2.0
