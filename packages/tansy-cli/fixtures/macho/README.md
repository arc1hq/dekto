# A runner's Mach-O header

`tansy-runner-head.bin` is the first 4,144 bytes of a release `tansy-runner` built for
`aarch64-apple-darwin`: its 32-byte `mach_header_64` and its 34 load commands
(`sizeofcmds` 4,112), and nothing after them. Its LC_BUILD_VERSION states macOS, `minos`
11.0. `src/macho.test.ts` reads it with the reader `tansy package` uses for
`LSMinimumSystemVersion`; the load commands name only system libraries.

To capture again, from the repository root, after `cargo build --release -p tansy-runner`:

```sh
otool -h target/release/tansy-runner          # sizeofcmds
head -c $((32 + <sizeofcmds>)) target/release/tansy-runner \
  > packages/tansy-cli/fixtures/macho/tansy-runner-head.bin
```
