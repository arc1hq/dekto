# dekto-cli

The `dekto` command of [Dekto](https://github.com/arc1hq/dekto), a framework for native
desktop apps written in React and TypeScript. It bundles an app with esbuild, runs it in the
Dekto runner with Fast Refresh (`dekto dev`), builds signed update packages (`dekto build`,
`dekto keygen`, `dekto publish`), and makes a macOS app (`dekto package`, `dekto notarize`).
Early preview; the runner is prebuilt for macOS on Apple silicon only.

## Install

```sh
pnpm add -D dekto-cli
pnpm exec dekto dev
```

Install it next to `@dekto/core` of the same release; `@dekto/core` says which runner it needs, and the
command stops if the runner does not match. On an Apple silicon Mac the runner comes with
it, as the optional dependency `dekto-runner-darwin-arm64`. Requires Node 24 or newer.

## Docs

- [`dekto dev`](https://github.com/arc1hq/dekto/blob/main/docs/dev.md)
- [Packaged apps](https://github.com/arc1hq/dekto/blob/main/docs/packaging.md)
- [Updates over the air](https://github.com/arc1hq/dekto/blob/main/docs/ota.md)
- [Native modules](https://github.com/arc1hq/dekto/blob/main/docs/native-modules.md)

## License

Apache-2.0
