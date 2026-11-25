# Stacks of the real engine

`engine.json` holds what QuickJS-NG, as `tansy-js` runs it, reported for the cases in `src`,
with the bundle they ran from and its source map. It pins the stack format that
`src/stack-frames.ts` parses and the columns that `src/bundle-map.ts` maps.

`cargo test -p tansy-js stacks` bundles `src` as `tansy dev` does, runs it and compares. To
capture again, from the repository root:

```sh
TANSY_CAPTURE_STACKS=1 cargo test -p tansy-js stacks
npx biome check --write packages/tansy-cli/fixtures
```
