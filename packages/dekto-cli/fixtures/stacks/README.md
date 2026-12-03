# Stacks of the real engine

`engine.json` holds what QuickJS-NG, as `dekto-js` runs it, reported for the cases in `src`,
with the bundle they ran from and its source map. It pins the stack format that
`src/stack-frames.ts` parses and the columns that `src/bundle-map.ts` maps.

`cargo test -p dekto-js stacks` bundles `src` as `dekto dev` does, runs it and compares. To
capture again, from the repository root:

```sh
DEKTO_CAPTURE_STACKS=1 cargo test -p dekto-js stacks
npx biome check --write packages/dekto-cli/fixtures
```
