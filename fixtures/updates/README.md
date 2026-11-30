# Update package fixtures

`hello/` is an update package as `tansy build` and `tansy publish` write it: `bundle.js`,
one asset (`assets/pixel.png`, a 1 by 1 PNG), `manifest.json` and `manifest.sig`, for the
app `dev.tansy.test`, sequence 1, and the protocol and host interface versions of
`packages/tansy/package.json` `tansyRunner`. The format is [docs/ota.md](../../docs/ota.md).

`hello-modules/` is the same package needing the native module `echo` at version 1 or
newer, so its manifest is format 2 with `"modules": { "echo": 1 }`; its bundle and asset
are `hello/`'s.

Both are signed with a TEST-ONLY key: the Ed25519 seed of 32 bytes `0x5a`, the same seed
`crates/tansy-updates/src/test_support.rs` signs with. The seed is public, so anyone can
sign with it; no runner may trust its public key, `test-key.pub` (the text the runner's
update key takes, without a newline). No real key is in the repository.

- `packages/tansy-cli/src/update-fixture.test.ts` builds and publishes both packages again
  and compares every byte. Ed25519 signatures are deterministic, so the bytes are too.
- `crates/tansy-updates/tests/fixture.rs` verifies them with `VerifiedPackage::verify` and
  checks that a tampered copy fails, and that `hello-modules` verifies only with a trust
  whose modules have `echo` at version 1 or newer.

After a `tansyRunner` bump both fail. Write the fixtures again with
`TANSY_UPDATE_GOLDENS=1 npx vitest run packages/tansy-cli/src/update-fixture.test.ts`
at the repository root.
