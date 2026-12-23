# Releasing

`.github/workflows/release.yml` publishes the four npm packages of one version. It is the
only workflow here; `pnpm check` runs on a developer's Mac, and passes there before a tag is
made.

1. Give the new version to the four `packages/*/package.json` and to `version` in the root
   `Cargo.toml`, run `pnpm check`, and push the commit to `main`.
2. Push the tag: `git tag v<version> && git push origin v<version>`.
3. Approve the `npm` environment when the run asks for it. Nothing is published before.

What the run does:

| Job              | Machine | What                                                                                                                                        |
| ---------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `pack`           | macOS   | refuses a tag that is not the packages' version or not on `main`; `pnpm pack:release`, then `node scripts/accept-dev.mjs` on those tarballs |
| `publish`        | Linux   | after the approval: checks `SHA256SUMS`, publishes the same tarballs, dependencies first                                                    |
| `github-release` | Linux   | makes the GitHub release, with `SHA256SUMS`                                                                                                 |

Started by hand (`gh workflow run release.yml`), it packs and accepts, and publishes nothing.

The runner is linked with the macOS SDK that `pack` names (27.2, as 0.0.1 was), and the job
fails with any other: AppKit draws a program by the SDK it was linked with. Look at an app on
screen before moving to a newer one.

GitHub sometimes has no free Mac and ends a job "not acquired by Runner"; run it again.

A failed `publish` may be run again: a package that is on npm with the same bytes is passed
over, and one with other bytes stops the run. A version on npm can never be replaced.

## Trust instead of a token

No npm token exists. Each package on npm names this repository, `release.yml` and the `npm`
environment as its trusted publisher, so npm accepts the run's own short-lived identity and
records where each package was built. Set it up once for each package, with npm 11.15 or newer:

```sh
npm trust github <package> --file release.yml --repo arc1hq/dekto --env npm --allow-publish
```

npm drops a trusted publisher that has not published within two days of being added. A
renamed workflow file or environment needs a new one.
