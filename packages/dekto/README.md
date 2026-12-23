# @dekto/core

The React side of [Dekto](https://github.com/arc1hq/dekto), a framework for native desktop
apps written in React and TypeScript. This package has the components, hooks and host APIs
an app imports, and the React reconciler that turns each commit into one batch of ops for
the Dekto runner, which draws them with GPUI. Early preview; macOS on Apple silicon only.

## Install

`npm create dekto my-app` makes a new app with all of this. To add it by hand:

```sh
pnpm add @dekto/core react@19.3.1
pnpm add -D dekto-cli @types/react
```

`react` is the version `@dekto/core` depends on, so the app and `@dekto/core` share one copy.
`@types/react` is needed only to type-check the app. `dekto-cli` bundles the app and
starts it in the runner (`dekto dev`, `dekto build`, `dekto package`).

## Docs

- [Host APIs](https://github.com/arc1hq/dekto/blob/main/docs/host-apis.md): what an app
  imports from `@dekto/core`
- [`dekto dev`](https://github.com/arc1hq/dekto/blob/main/docs/dev.md)
- [Appearance](https://github.com/arc1hq/dekto/blob/main/docs/appearance.md),
  [refs and layout](https://github.com/arc1hq/dekto/blob/main/docs/refs-and-layout.md),
  [fonts](https://github.com/arc1hq/dekto/blob/main/docs/fonts.md),
  [storage](https://github.com/arc1hq/dekto/blob/main/docs/storage.md)

## License

Apache-2.0
