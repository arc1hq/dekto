# A runner's Mach-O header

`dekto-runner-head.bin` is the first 4,144 bytes of a release `dekto-runner` built for
`aarch64-apple-darwin`: its 32-byte `mach_header_64` and its 34 load commands
(`sizeofcmds` 4,112), and nothing after them. Its LC_BUILD_VERSION states macOS, `minos`
11.0. `src/macho.test.ts` reads it with the reader `dekto package` uses for
`LSMinimumSystemVersion`; the load commands name only system libraries.

To capture again, from the repository root, after `cargo build --release -p dekto-runner`:

```sh
otool -h target/release/dekto-runner          # sizeofcmds
head -c $((32 + <sizeofcmds>)) target/release/dekto-runner \
  > packages/dekto-cli/fixtures/macho/dekto-runner-head.bin
```
