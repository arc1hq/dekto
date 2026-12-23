# Over-the-air update packages

An app's UI and logic ship as a JS bundle, so a new bundle can reach installed apps without
a new runner binary. This file is the format of an update package, how the
`dekto-updates` crate verifies one, how its store installs packages and records which one
to run, how a launch chooses a package and judges a trial, the layout of an update source,
the commands that build and publish packages, and how the runner launches with update
settings and installs from a source. A source is a local directory or an `https://` URL
that serves the same layout. Of the update path, only `dekto-updates` has network code (app
requests go through `dekto-net`, [host-apis.md](host-apis.md#networking)); the runner's `--update-source` takes either.

## Where trust comes from

What a package must match (the app id, the Ed25519 public key, the protocol version, the
host interface version and the runner's native modules) is a `dekto_updates::Trust` built
from the native launch settings and the runner's own module registry, never from a bundle. A bundle that could choose its own key or source could pin itself
forever or grant itself authority. Everything read from a package is untrusted: every
failure is a typed error, never a panic or a hang.

## The package

An update package is one directory:

```
manifest.json    signed metadata, UTF-8 JSON
manifest.sig     the Ed25519 signature of manifest.json's exact bytes
bundle.js        the classic script the runner loads
assets/...       optional files the bundle names, such as images
```

`manifest.sig` holds the 64-byte signature as standard base64 with padding (88 characters)
on one line, optionally followed by one `\n`. Anything else is rejected: no other
whitespace, no `\r`, no second line, no non-canonical padding bits.

## The manifest

Format 1, for example:

```json
{
  "format": 1,
  "app": "com.example.notes",
  "sequence": 12,
  "protocol": 69,
  "hostInterface": 10,
  "bundle": {
    "path": "bundle.js",
    "bytes": 48213,
    "sha256": "<64 hex digits>"
  },
  "files": [
    { "path": "assets/logo.png", "bytes": 5120, "sha256": "<64 hex digits>" }
  ]
}
```

| Field           | Rule                                                                        |
| --------------- | --------------------------------------------------------------------------- |
| `format`        | `1`, or `2` (below). Checked first, so a newer format reports itself.       |
| `app`           | A string equal to the trusted app id, byte for byte.                        |
| `sequence`      | An unsigned 64-bit integer chosen by the publisher, strictly increasing.    |
| `protocol`      | Equal to the runner's protocol version (`PROTOCOL_VERSION`), at most `u32`. |
| `hostInterface` | Equal to the runner's host interface version, at most `u32`.                |
| `bundle`        | An entry whose `path` is exactly `bundle.js`.                               |
| `files`         | An array of entries, every `path` under `assets/`; may be empty.            |

Format 2 is format 1 with `"format": 2` and one more required key, last:

```json
  "modules": { "echo": 1, "files": 3 }
```

`modules` names the native modules the package needs: an object of 1 to
`dekto_module::MAX_MODULES` (64) members. Each name follows the module name rule
(`dekto_module::validate_name`: an ASCII letter, then ASCII letters, digits and `_`, at most
64 bytes) and appears once, compared byte for byte; each value is the oldest version of the
module that serves the package, an integer from 1 to `u32::MAX`. A format 1 manifest needs no module and may not have `modules`; a format 2 manifest with an
empty `modules` is refused (a package that needs none is format 1). Members may come in
any order; the decoded requirements are sorted by name. Errors name a member by its
position (`modules member 2`), never by its text, since a name is untrusted until it
passes the rule. A runner older than format 2 reports such a package as `manifest format 2
is not supported`. OTA packages cannot add, remove or configure modules: they only state
what they need, which can only make a runner refuse them.

An entry is `{ "path": string, "bytes": integer, "sha256": string }`: the package-relative
path, the exact size and the sha256 of exactly those bytes as 64 lowercase hex digits.

Decoding is strict, like the wire: an unknown key, a missing key, a duplicate key at any
level, a value of the wrong JSON type, a number with a sign, fraction or exponent, or one
out of its range is rejected with an error that names the field (`files[3].sha256`). The
error never echoes manifest text. Duplicate keys are found by parsing into a tree that
keeps every object entry; `serde_json::Value` would silently keep only the last.

A JSON number above 2^53 loses precision in JavaScript. `dekto build` and `dekto publish`
keep `sequence` from 1 to 2^53 - 1 even though the verifier reads the full `u64` range.

## Paths

Every path, in the manifest and in an update source's `latest.json`, obeys one rule
(`dekto_updates::validate_relative_path`): one or more `/`-separated segments of ASCII
letters, digits, `.`, `_`, `-`, `@` and `+` (so `logo@2x.png` works), none empty, `.` or
`..`. So there is no absolute path, no traversal, no backslash, no drive prefix and no
character a filesystem might normalise. An asset whose name has any other character (a
space, a non-ASCII letter) cannot ship in an update; `dekto build` reports it.

On top of that rule the manifest requires:

- the bundle's path is exactly `bundle.js`;
- every `files` path starts with the segment `assets` and has at least one more;
- no `files` path names the bundle, compared case-insensitively;
- no two paths are equal when compared case-insensitively (APFS stores `a.png` and `A.png`
  as one file), so no file is listed twice;
- no path is a directory of another (`assets/a` and `assets/a/b.png`).

## Limits

| Constant             | Value   | Guarantees                                                      |
| -------------------- | ------- | --------------------------------------------------------------- |
| `MAX_MANIFEST_BYTES` | 1 MiB   | The manifest is read at most this far, even when metadata lies. |
| `MAX_FILES`          | 4096    | Entries in `files`, the bundle not counted.                     |
| `MAX_BUNDLE_BYTES`   | 32 MiB  | Equals `dekto_runner::MAX_BUNDLE_BYTES`.                        |
| `MAX_ASSET_BYTES`    | 8 MiB   | Equals `dekto_assets::MAX_ENCODED_BYTES`, pinned by a test.     |
| `MAX_TOTAL_BYTES`    | 256 MiB | The bundle and every file together, from the declared sizes.    |

In the two-space form `dekto build` writes, an entry costs about 130 bytes plus its path,
so the manifest cap leaves room for `MAX_FILES` entries with paths of up to about 120
characters (a test checks 4096 entries of ordinary names). `dekto-updates` does not depend on
`dekto-runner`, so the bundle cap is a second constant; the runner asserts that the two are
equal when it starts using this crate.

## Verification order

`VerifiedPackage::verify(directory, trust)` checks a package in place:

1. Open the package directory (a FIFO or file there is refused without blocking).
2. Read `manifest.json` and `manifest.sig`, each within its cap.
3. Verify the signature over the exact manifest bytes with ed25519-dalek's
   `VerifyingKey::verify_strict`, which also rejects a non-canonical `S`, a small-order
   `R` and a small-order key. Nothing in the manifest is parsed before this succeeds.
4. Decode the manifest (every rule above, the total size from the declared sizes).
5. Check `app`, `protocol` and `hostInterface` against the trust, then each module a format
   2 manifest needs, in name order: the trust's `modules` must have it at its minimum
   version or newer, or the package is refused with `VerifyError::Module { name, needed,
   present }` (`present` is `None` when the runner has no such module). Modules the
   package does not name are fine. The stock runner has no modules, so it refuses every
   format 2 package this way. A module a runner registers at version 0 serves no package.
6. For the bundle and then each file in manifest order: open it relative to the package
   directory one segment at a time, never following a symlink (inside or outside the
   package) and refusing a directory, FIFO or other non-regular file; stream it through a
   `VerifyingReader`, which reads at most one byte past the declared size, so a growing
   or lying file cannot make it read more; then compare the size and the sha256.

The first failure is returned. A public key is refused when it is not a curve point or has
small order. The same `VerifyingReader` hashes while copying, so copying a package into a
store verifies it in the same pass.

`LaunchPackage::open_for_launch(directory, trust)` is the cheaper check a launch makes
(see "Opening a package for launch"). Steps 1 to 5 are the same. Then:

6. The bundle is read once, through a `VerifyingReader`, into memory, and its size and
   sha256 are compared. Those bytes are what the launch runs (`LaunchPackage::bundle`); the
   file is not read again.
7. Each file in manifest order is opened as in step 6 above (confined, no symlink, a
   regular file), and its size must equal the manifest's. Its bytes are not read or hashed.

## What this does not check

- **The sequence floor.** The manifest's `sequence` is exposed; refusing an old or replayed
  sequence belongs to the store, which knows the highest sequence it accepted.
- **Files the manifest does not list.** They are ignored in place; a copy into the store
  copies only listed files.
- **The bundle's contents.** UTF-8 and the script itself are checked when the runner loads
  it, as for any bundle.
- **Later changes on disk.** A package verified in place can change afterwards; reads
  through `VerifiedPackage::directory` with a `VerifyingReader` re-check the bytes they
  return, a path-based read does not. A launch's bundle is immune: it runs from the bytes
  the check hashed. Its assets are read by path when an image loads.

## Update source

An update source is a directory, or an `https://` URL that serves the same files (see
"Installing from an HTTPS source"), that holds signed packages and names the newest:

```
latest.json      {"format":1,"sequence":12,"path":"12"}
11/              a package, as above, manifest.sig included
12/
```

`latest.json` is one UTF-8 JSON object of at most `MAX_LATEST_BYTES` (1 KiB) with exactly
these keys, each once (`dekto_updates::Latest::decode`; format `SOURCE_FORMAT`, file name
`LATEST_FILE`):

| Key        | Rule                                                                                           |
| ---------- | ---------------------------------------------------------------------------------------------- |
| `format`   | `1`, checked first so a newer format reports itself.                                           |
| `sequence` | The newest package's signed `sequence`: an integer from 1 to 2^53 - 1 (`MAX_LATEST_SEQUENCE`). |
| `path`     | The package's directory, relative to the source; a string obeying the path rule.               |

Decoding is strict like the manifest's: an unknown, missing or duplicate key, a value of
the wrong type, and a number with a sign, fraction or exponent are refused. The runner
allows JSON whitespace, as in the manifest, within the size cap. `dekto publish` writes
the file compact, in the key order above, with one final `\n`, and reads back only a file
in exactly that form.

`latest.json` is not signed. A runner reads it only as a hint of where to look: it trusts
the signed `sequence` in the package's manifest, never this one, refuses the package by
the rules above whatever `latest.json` says, and ignores a package whose signed sequence
is not above the newest it has accepted. `dekto publish` writes `latest.json` in exactly
the form above with a final newline, through a temporary file and a rename, so a reader
sees the old or the new file whole.

### Installing from a source

`Store::install_latest(source, trust, embedded_sequence)` installs a source's newest
package. The source directory comes from the native launch settings; everything in it is
untrusted. In order:

1. Refuse, reading nothing, when the state is corrupt or a launched trial has no verdict
   (`InstallError::TrialInProgress`), as `install` does.
2. Open the source directory, then `latest.json` inside it without following a symlink and
   refusing a directory, FIFO or other non-regular file without blocking, read at most one
   byte past its cap, and decode it.
3. When its `sequence` does not exceed the floor, the larger of the state's `highest` and
   `embedded_sequence`, stop: `SourceCheck::NothingNewer`, and no package is opened.
4. Open the directory its `path` names below the source one segment at a time, never
   following a symlink, so neither a symlinked package directory nor one on the way to it
   is read.
5. Install that directory exactly as `Store::install` installs a path, from step 2 of
   "Install" on: the signature, the trust, the signed sequence against the floor
   (`InstallError::Stale`), then the verified copy.

So a `latest.json` that names a higher sequence than its package is signed with installs
nothing old, and one that names a lower sequence only skips a package the next publish
names again. Every refusal is a `SourceError` and leaves the store as it was.

### Installing from an HTTPS source

`Store::install_latest_https(source, trust, embedded_sequence)` installs from an
`HttpsSource`: the directory steps above, through the same code, one GET per file. The
URL comes from the native launch settings, and it is opt-in: there is no default URL, no
polling (a launch checks at most once) and no telemetry. Everything the server sends is
untrusted.

`HttpsSource::new(url, config)` parses the URL without any network or TLS work, so a
launch can check it before anything starts. It accepts `https://host[:port][/path]` only
(`UrlError`):

- `http://`, `file://` and every other scheme are refused (`Scheme`), and nothing falls
  back to plain HTTP;
- a user (`https://user@host/`), a `?query` or a `#fragment` is refused;
- the host is a DNS name or IPv4 address of ASCII letters, digits, `.` and `-`, or a
  bracketed IPv6 address; the port is decimal, 1 to 65535; the path has only RFC 3986 path
  characters and `%` with two hex digits.

The URL names the source's directory, so a `/` is added when the path does not end with
one: `https://example.com/updates` and `https://example.com/updates/` are the same source,
and its `latest.json` is `https://example.com/updates/latest.json`. A file's URL is that
base, the package path and the file's path, joined segment by segment. Every character the
path rule allows is an RFC 3986 path character, so nothing is percent-encoded except `+`,
sent as `%2B`, since some object stores read a bare `+` in a path as a space.

The client is ureq 3 over rustls with the ring provider, and it verifies the server's
certificate against Mozilla's root certificates (webpki-roots), in-process. Those roots
are fixed when the runner is built: a certificate authority added or removed later reaches
users with the next runner, and roots installed on the machine (an enterprise's own CA, a
TLS-inspecting proxy) are not trusted, so such a network fails the check. The Ed25519
signature, not TLS, is what makes a package trusted: TLS keeps the check private and stops
a network from serving its own `latest.json`, and a network that blocks the source only
delays updates, as an unreachable directory does. Tests may replace the roots with a
test-only root (`HttpsConfig::with_test_root`, only in test builds); nothing turns
certificate verification off. The runner's tests pass such a source to the launch in its
`UpdateSettings`; the runner's command line has no way to, and reads no root from the
environment or a file.

Every request:

- is a GET with `Accept-Encoding: identity` and `User-Agent: dekto-updates/<version>`
  (`USER_AGENT`), and nothing about the app, the user or the machine: no query string, no
  cookie, no credentials;
- goes straight to the host: no proxy from the environment (`HTTPS_PROXY` and the like are
  ignored), and no redirect is followed;
- must answer 200. A 3xx is `FetchError::Redirect`, any other status `FetchError::Status`,
  each with the status;
- must have no `Content-Encoding` other than `identity` (`FetchError::ContentEncoding`):
  nothing is decompressed;
- may have one `Content-Length`, a decimal number (`FetchError::ContentLength` otherwise).
  Over the cap of `latest.json`, the manifest or the signature, it is refused as too
  large; for a listed file, any value but the signed size is
  `FetchError::LengthMismatch`. Both are refused before the body is read.

Bodies are read exactly as files are: `latest.json`, `manifest.json` and `manifest.sig` at
most one byte past their caps whatever `Content-Length` says, and each listed file through a
`VerifyingReader`, at most one byte past its signed size, hashed as it streams into staging.
In order:

1. Refuse, requesting nothing, when the state is corrupt or a launched trial has no verdict.
2. Fetch `latest.json` and decode it. When its sequence does not exceed the floor, stop
   (`SourceCheck::NothingNewer`): nothing else is requested.
3. Fetch the package's `manifest.json` and `manifest.sig` and verify the signature, the
   trust and the signed sequence against the floor (`InstallError::Stale`) before any
   listed file is requested.
4. Fetch each listed file into staging and verify it, then finish as `Store::install`
   does. A failure removes the staging directory; the store stays as it was.

Time is bounded three ways, by `HttpsConfig` (`HttpsConfig::default()` holds the named
constants; tests inject shorter ones through the same type):

| Constant          | Value  | Bounds                                                                                     |
| ----------------- | ------ | ------------------------------------------------------------------------------------------ |
| `CONNECT_TIMEOUT` | 15 s   | A name lookup, and a connection with its TLS handshake: TCP's fourth SYN retry is at 15 s. |
| `READ_TIMEOUT`    | 30 s   | Silence between two reads or writes of a connection.                                       |
| `CHECK_DEADLINE`  | 30 min | The whole check. `MAX_TOTAL_BYTES` (256 MiB) arrives within it at 150 kB/s (1.2 Mbit/s).   |

Each request is given what is left of the deadline, not a fresh budget, and one that
would start after it is not sent. A server that accepts and never answers, or stops
partway through a body, ends in `FetchError::Timeout` (`Connect`, `Read` or `Deadline`),
never a hang. One that closes the connection partway through a body ends in
`FetchError::Connect`. A request failure is a `FetchError` inside the `SourceError`:
`LatestError::Fetch` for `latest.json`, `PackageError::Fetch` with the file for a package
file. The HTTP client and its TLS state are built inside `install_latest_https`, on the
caller's thread, and dropped before it returns, so a launch that does not check does no
TLS work.

## Building and publishing

```sh
dekto keygen --out update.pem          # once; prints the public key for the runner
dekto build --sequence 12              # writes dist/update, the map to dist/update.map/
dekto publish dist/update --key update.pem --to ../updates
```

`dekto build [entry] --sequence <n> [--out <dir>]` bundles the app for production
(minified, `NODE_ENV` production, the same esbuild options as every other bundle) and
writes an unsigned package: `bundle.js`, the files of the app's `assets` directory under
`assets/`, and `manifest.json` with the app id from package.json `"dekto".app` and the
protocol and host interface versions from the `dektoRunner` field of the `@dekto/core` the app
resolves. `--out` defaults to `dist/update` in the app and must not exist or be an empty
directory: the build never deletes files, so remove an old package first. The package is
written beside `--out` under another name and renamed into place, so `--out` holds a whole
package or nothing. The source map goes to `<out>.map/bundle.js.map`, outside the package,
so it is never shipped; it is replaced on every build.

The app id is a reverse-DNS name such as `com.example.notes`: two or more `.`-separated
labels of lowercase ASCII letters, digits and inner hyphens, each at most 63 characters
and 253 in all (a DNS name's limits). Lowercase keeps one spelling per app, since the
verifier compares the id byte for byte. `dekto dev` does not need it; when it is set,
`dekto dev` passes it to the runner as `--app`, which names the directory of the app's stored
data ([dev.md](dev.md#the-runner)).

`dekto build` refuses every asset a package cannot carry, by name: a name outside the path
rule, two names one case-insensitive disk stores as one file, a file that is also another's
directory, a symlink (file or directory, `assets` itself included), anything but a regular
file or directory, an asset over `MAX_ASSET_BYTES`, more than `MAX_FILES` assets, and a
bundle, total or manifest over its cap. Every file of `assets` ships, `.DS_Store` included;
the build adds nothing it does not find and skips nothing it finds. Assets are listed in
byte order of their paths, so a build of the same files writes the same manifest.

Fonts are ordinary assets: the runner finds them among the manifest's `files`, as
`assets/fonts/<Family>/<face>.ttf` or `.otf` ([fonts.md](fonts.md),
[FONTS-1](decisions/FONTS-1.md)), so the manifest format does not change. `dekto build` refuses the font mistakes that would
otherwise ship silently, by name: a `.ttf`, `.otf`, `.ttc`, `.otc`, `.woff`, `.woff2` or
`.dfont` directly in `assets/fonts/`; a family folder holding one of those whose name is not an
ASCII letter followed by at most 31 ASCII letters, digits, `-` or `_`, or is `system` or
`monospace` in any case; a `.ttc`, `.otc`, `.woff`, `.woff2` or `.dfont` in a family folder;
a `.ttf` or `.otf` that does not start with `00 01 00 00` or `OTTO`; and more than
`MAX_FONT_FACES` faces, `MAX_FONT_FAMILIES` families or `MAX_FONT_TOTAL_BYTES` of faces.
Other files in `assets/fonts/`, and folders below a family folder, ship and are not fonts.
Everything else about a face (its tables, names, glyphs and weight, and two faces with
one weight and style) only the runner checks, when it loads the package: it skips a face it
cannot use, with a warning.

An app that declares native modules in package.json `"dekto".native` (`{ "crate": <the
runner crate's directory, relative to the app>, "modules": { <name>: <minimum version> } }`,
each name by the module name rule, each version an integer from 1 to `u32::MAX`, at most
`MAX_MODULES` of them, which the CLI checks when it reads package.json) gets a format 2
manifest whose `modules` are those, so every update states what it needs. With no
`"dekto".native`, or an empty `modules`, the build writes format 1, byte for byte what it
wrote before format 2 existed. With `"dekto".native`, `dekto build` also reads the header of
the module types file (`"dekto".native.types`) and warns for each module it states newer
than the minimum the update signs ([dev.md](dev.md#module-types-on-start)); without the
file, or without a header dekto wrote, it says nothing.

`manifest.json` is two-space-indented JSON with its keys in the order of the example above
(`modules` last, its members sorted by name in byte order) and a final newline. That form
is part of the contract between the two commands:

`dekto publish <package> --key <file> --to <dir>` signs only what `dekto build` wrote, in
either format. It refuses a manifest that is not exactly in that form (which also refuses duplicate keys and
other number spellings that a JSON parser would hide), a manifest that breaks any rule
above, a package with a file its manifest does not list or without one it lists, a package
that already has `manifest.sig`, and a listed file whose size or sha256 differs or that is
a symlink. It refuses a sequence that is not above `latest.json`'s, a sequence whose
directory exists, and a `latest.json` it did not write. Each file's bytes are checked and
then written into a temporary directory in the source; the signature is made from the
exact manifest bytes with the Ed25519 private key, checked against its public key, and
written as `manifest.sig`. Then the directory is renamed to `<sequence>/` and
`latest.json` is replaced. The source changes only by those two renames. One publisher
at a time: two publishes into one source at once are not guarded against.

`dekto keygen --out <file>` writes a new Ed25519 private key as PKCS#8 PEM with mode
0600, refusing any existing file, and prints the public key as the runner takes it
(`PublicKey::from_base64`): the 32 raw bytes in standard base64 with padding, 44
characters. It never prints the private key. Keep the private key out of the app's
repository; anyone who has it can sign updates the runner trusts.

`fixtures/updates/hello` is a package these commands wrote with a test-only key, and
`fixtures/updates/hello-modules` the same package needing the module `echo` at version 1
(format 2); both suites check them (`fixtures/updates/README.md`).

## Try it

`examples/updates` is an app that shows its update status (`useUpdateStatus`) and has an
"Apply update now" button that calls `Updates.applyPending()`. From the repo root:

```sh
pnpm updates
```

builds the CLI, then `node examples/updates/demo.mjs run`: the first time, it makes a key
and publishes release 1 (`src/index.tsx`) and release 2 (`src/next.tsx`) into the local
update source `examples/updates/dist/demo/source`, then starts
`cargo run --release -p dekto-runner --` with package 1 embedded and the four update flags
(`node examples/updates/demo.mjs setup` prints the same command without running it). The
window shows the first release while the runner checks the source and installs package 2;
it then says package 2 is pending and enables the button. With a local source the check
usually ends before the first frame, so "checking…" is rarely seen. Pressing the button shows
the next release in the same window as a trial, which is kept 10 s after it first draws. A
later launch runs package 2 and finds nothing newer. The runner checks the source once per
launch, never while the app runs, so a release published while the window is open is found
by the next launch that checks (one that is not a trial); until then "Apply update now"
applies the pending package this launch already installed.
`node examples/updates/demo.mjs publish src/next.tsx` publishes another release, which looks
like package 2; `node examples/updates/demo.mjs publish src/broken.tsx` publishes one that
throws at startup, so applying it rejects the trial and the window falls back to package 2
without a stop notice. When the pending package is gone after "Apply update now" and the
window still shows the release it ran before, that package was tried and rejected: the window
says so, and the runner's `[update]` lines on standard error say why.
`node examples/updates/demo.mjs setup --fresh` starts over; it removes only the demo's own
directory. The private key stays in
`examples/updates/dist/demo/update.pem` (mode 0600) and is never printed.

## The store

`dekto_updates::Store` keeps verified copies of installed packages for one app. Its root
comes from the native launch settings, like the trust; everything inside the root is
untrusted (another local process, a crash or a disk fault can leave anything there), so
every entry is opened relative to a directory handle without following a symlink, and
removal never leaves the root. The store needs a no-replace rename, so it exists on macOS
and Linux only. Filesystem work has no deadline: use it from a background thread.

```
<root>/lock                 the advisory lock file
<root>/state.json           which packages to keep and run
<root>/packages/<sequence>/ one verified package per directory, named by its sequence
<root>/staging-<unique>/    an install in progress
<root>/state.json.tmp       a state write in progress
```

### The lock

`Store::open` takes an exclusive `flock` on `lock` without waiting and holds it until the
store drops. The drop unlocks it explicitly before the file closes: a `flock` belongs to
the open file, which a child process spawned while the store is open shares until its
exec closes the copy, so a close alone could leave the lock held for a moment after the
drop, and a store opened in that moment would be `Busy`. A second store on the same root, in any process including the same one, gets
`StoreError::Busy` and removes nothing, so two app instances never change one store at once.
The lock is advisory: it orders Dekto runners, not arbitrary processes.

### state.json

Format 1, one line, every key present:

```json
{
  "format": 1,
  "current": 5,
  "previous": 4,
  "trial": { "sequence": 6, "launches": 0 },
  "highest": 6
}
```

| Field      | Meaning                                                                                                           |
| ---------- | ----------------------------------------------------------------------------------------------------------------- |
| `format`   | `1`. Checked first, so a newer format reports itself.                                                             |
| `current`  | The package that last proved healthy, or `null`.                                                                  |
| `previous` | The healthy package before it, kept as a fallback, or `null`.                                                     |
| `trial`    | `{sequence, launches}` for the newest install until it proves healthy or bad, or `null`. `launches` fits a `u32`. |
| `highest`  | The highest sequence ever installed or rejected. An install must exceed it.                                       |

Decoding is as strict as the manifest's: an unknown, duplicate or missing key, a wrong
type, a number out of range or a file over `MAX_STATE_BYTES` (1 KiB; the longest state the
store writes is under 200 bytes) rejects with an error that names the field. On top of
that, `current`, `previous` and `trial.sequence` are each at most `highest` and no two are
equal. An empty store's `highest` is 0, so published sequences start at 1.

No `state.json` means an empty state (`LoadedState::Absent`). A `state.json` that is corrupt
or unreadable (a symlink, a directory, malformed) is `LoadedState::Corrupt` with the reason:
the store then neither installs nor collects garbage (`StoreError::StateUnreadable`) until
the caller writes a state, so it never guesses what to keep or which sequences were seen.

`Store::write_state` replaces the file atomically: remove a leftover temp file, create
`state.json.tmp` exclusively, write it, flush it to storage, rename it over `state.json`
(first removing a directory found there, which a rename cannot replace), flush the root
directory. It refuses a state that breaks the rules above, and one that
names a sequence with no directory (a symlink does not count) in `packages/`, before
writing anything, so a written state never names a package that is not there.

### Install

`Store::install(source, trust, embedded_sequence)`:

1. Refuse when the state is corrupt, and while the trial has a launch counted
   (`InstallError::TrialInProgress`): that trial may be the package running, and
   replacing it would collect its directory underneath it. Nothing is read.
2. Open the source with `PackageDir` and verify its manifest: signature first, then the
   format and the trust.
3. Refuse a sequence that does not exceed both `highest` and `embedded_sequence`, the
   sequence of the bundle shipped in the runner binary (`InstallError::Stale`): a package
   at or below it would never run. Nothing has been created yet.
4. Create `staging-<pid>-<counter>-<time>` exclusively (a clash fails, never reuses).
5. Write the exact `manifest.json` and `manifest.sig` bytes that verified in step 2 (not
   a re-read), then copy the bundle and every listed file through a `VerifyingReader`,
   creating only the directories their paths need. Each copy reads at most one byte past
   the declared size, so a growing or lying source cannot fill the disk, and a size or
   digest mismatch aborts. Files the manifest does not list are not copied. Each file is
   flushed after it is verified.
6. Flush every created directory, then flush the staging directory to storage.
7. Rename the staging directory to `packages/<sequence>` with a no-replace rename, then
   flush `packages/` to storage.
8. Write the state: `trial = {sequence, launches: 0}`, `highest = sequence`, `current`
   and `previous` unchanged. An earlier package still on trial is replaced and becomes
   garbage.
9. Collect garbage. Its result is returned in `Installed::collected`; a failure there
   does not undo the install.

A failure before the state rename removes the staging directory and `packages/<sequence>`
(the state cannot name it: every named sequence is at most `highest`) and leaves the state
as it was. A failure flushing the root after the rename leaves the new state in place.

"Flush" is `fsync`, which on macOS sends data to the drive but not out of its cache.
"Flush to storage" is `File::sync_all`, which on macOS is `F_FULLFSYNC` and empties the
drive's cache of everything written before it. The store uses the full flush only at the
points that order what a crash can see (the staging directory before its rename,
`packages/` after it, the state temp file before its rename, the root after it), so an
install costs four full flushes whatever its file count. On Linux both are `fsync`.

### What a crash leaves

| Crash after                        | On disk                                 | Next open                     |
| ---------------------------------- | --------------------------------------- | ----------------------------- |
| any step up to the staging flush   | old state, a partial `staging-*`        | removes the staging directory |
| the rename into `packages/`        | old state, an unnamed `packages/<seq>`  | removes it; a retry installs  |
| writing or flushing the state temp | old state, `state.json.tmp`             | removes the temp file         |
| the state rename                   | new state, every named package complete | keeps it; a retry is `Stale`  |
| any garbage collection step        | new state, some garbage                 | removes the rest              |

So the state is always the old one or the new one, and never names a missing or partial
package. Tests stop an install after every filesystem change it makes and check the copy
of the root at that moment.

### Garbage collection

`Store::gc` removes every entry of `packages/` whose name is not the canonical decimal
name of a sequence the state names (`current`, `previous`, `trial`), including entries
that are not sequence names at all (`007`, `+7`, files, symlinks), and every leftover
`staging-*` directory. It never touches an entry the state names, nor the package this
store's `choose_launch` chose to run, or the trial `apply_trial` tried after it: the store
remembers that sequence for as long as it is open, so a verdict recorded while the app runs (a trial rejected at its startup
deadline goes on running) never removes the files the app is still loading images from.
The next store to open collects it if its state does not name it. Removal unlinks a
symlink instead of following it and empties a directory with an explicit stack, so a deep
tree costs open descriptors, never the call stack. `Store::open` does the same after
taking the lock when the state is readable, and always removes leftover staging
directories and the state temp file.

### Opening a package for launch

`Store::package(sequence, trust)` opens `packages/<sequence>` without following a
symlink, verifies it in place exactly like `VerifiedPackage::verify`, and checks that its
signed sequence equals `sequence`, so a renamed directory cannot run an older package
under a newer name. `Store::package_for_launch(sequence, trust)` does the same with the
launch check, `LaunchPackage::open_for_launch`, and is what `choose_launch` uses. Whether
the state names it is the caller's decision.

A launch hashes the bundle and checks each asset's presence, kind and size, but does not
hash the assets. The reason is the threat model:

- **A bad source** is what hashing defends against, and every byte of a package is hashed
  when it is installed, before it can run.
- **At rest**, the store belongs to the user the app runs as. A process running as that
  user can rewrite anything there, `state.json` and the runner binary included, so hashing
  assets at every launch would buy no security. It would only catch disk corruption.
- **The bundle is still hashed**: corruption there would run the wrong code. A corrupt
  image only fails to decode.
- **The cost**: sha2 hashes about 580 MB/s on an M4 Pro, so hashing assets at every
  launch would add about 1.8 ms per MiB of images. A launch would then scale with an
  app's images rather than with its bundle.

## Launching and rollback

A launch runs one of four things: the package on trial, `current`, `previous`, or the
bundle embedded in the runner binary, which is the floor and never changes. The store
chooses (`Store::choose_launch(embedded_sequence, trust)`); `dekto_updates::TrialMonitor`
judges a trial while it runs; the store records the verdict. All of it is library code:
it reads no clock and starts no thread.

### Choosing a package

`choose_launch` returns a `Launch` (`Trial`, `Current` or `Previous` with the
`VerifiedPackage`, or `Embedded`) and the `LaunchEvent`s that explain it. It never fails;
every failure is an event.

1. A corrupt `state.json` is replaced by a fresh state that names no package
   (`LaunchEvent::Recovered`), and the packages are collected. Its `highest` is the largest
   of the embedded sequence and every directory in `packages/` whose name is a canonical
   sequence (`7`, not `07` or `+7`). Only an install creates such a directory, and only for
   a sequence at most `highest`, so this never lowers `highest` below a package still on
   disk and a replayed older update stays `Stale`. Rejected sequences whose package is
   already gone are not evidenced; nothing else records them. Names are counted without
   verifying the packages, so a package signed for an older runner still counts; a local
   process that can create directories in the store could as well have written
   `state.json`. The launch then runs the embedded bundle. If the listing or the write
   fails, the state stays corrupt (`RecoveryFailed`) and the embedded bundle runs.
2. A trial already launched `MAX_TRIAL_LAUNCHES` (2) times without a verdict is rejected
   without running (`TrialRejected`): the process died during each of those launches.
   One power loss or force quit therefore does not reject a good update.
3. Otherwise the trial, then `current`, then `previous`, runs if its sequence is above
   `embedded_sequence` and `Store::package_for_launch` checks it (signature, the app,
   protocol and host interface, the native modules it needs, the bundle's bytes, and every
   asset's presence and size).
   A package that fails is dropped (`Dropped`, with the role, sequence and reason) and the
   next is tried. So a new runner binary with a different protocol or host interface, or a
   newer embedded bundle, runs its own bundle instead of a stale store: a host interface 10
   runner drops every stored package signed for host interface 9 and, with nothing else
   usable, runs the embedded package. A stored package that needs a native module the
   runner lacks, or has at an older version, is dropped the same way.
   Packages behind the chosen one are checked for presence and the embedded floor but
   not verified, since they do not run. A dropped `current` is replaced by `previous`, so
   the next commit keeps it as the fallback.
4. When the trial is chosen, its `launches` is raised by one and written to storage before
   `Trial` is returned, so a crash during the run is counted at the next launch. If that
   write fails (`WriteFailed`, then `TrialNotCounted`), the trial does not run and the
   launch falls back to `current`, `previous` or the embedded bundle; a failure flushing
   the root after the rename may still have counted the launch, which only rejects the
   trial sooner.
5. Every drop, rejection and count goes into one state write, followed by a garbage
   collection. A launch of `current` or `previous` with nothing dropped writes nothing and
   removes nothing.

### Trying the trial while the app runs

`Store::apply_trial(sequence, embedded_sequence, trust)` tries the trial in a process that
already runs another package, as the next launch's `choose_launch` would. It refuses, and
writes nothing, when the state is corrupt, when its trial is not `sequence`
(`ApplyError::NotOnTrial`), when the trial was launched `MAX_TRIAL_LAUNCHES` times
(`Exhausted`) and when `sequence` is not above `embedded_sequence` (`NotAboveEmbedded`).
Otherwise it raises `launches` by one and writes it to storage first (a failure is
`NotCounted`, and nothing runs), then opens the package with the launch check
(`Store::package_for_launch`). A package that fails the check after the count is `Invalid`
and stays counted, as a launch that died would; the next launch's choice drops it. On
success the package is the one this store runs, kept by every collection until the store
closes, and is judged like a launched trial. If its session then never starts (the window
refuses it), the runner writes the count back with `inconclusive_trial` and judges nothing:
a launch that never ran showed nothing.

### Judging a trial

`TrialMonitor` is a state machine fed the trial session's signals with `at`, the monotonic
time since launch, which the caller reads: `started(at)`, `applied(at)` (the first batch
reached the tree), `stopped(at)`, `quit(at)` (a clean quit) and `tick(at)`. Each returns a
`Verdict`, and `next_deadline()` says when to call `tick` next, so the caller needs one
timer.

| Signal                                                  | Verdict                 |
| ------------------------------------------------------- | ----------------------- |
| `SETTLE` (10 s) after the first `applied`, with no stop | `Commit`                |
| a clean quit after `applied`                            | `Commit`                |
| a stop before the verdict                               | `Reject(Stopped)`       |
| no `applied` by `STARTUP_DEADLINE` (30 s after launch)  | `Reject(NoFirstCommit)` |
| a clean quit before `applied`                           | `Inconclusive`          |

The startup deadline counts from launch, not from `started`, so a session that never
starts is caught too. A deadline is reached when `at` is at or past it, and it applies
before an event with the same `at`: a first commit at exactly 30 s is too late, and a stop
at exactly 10 s after the first commit comes after the commit. So the verdict depends on
the events' times, not on whether the timer or a session signal is delivered first. An
`at` earlier than one already seen counts as the latest time seen. Once the verdict is not
`Pending`, later events return it unchanged.

### Recording the verdict

Each transition refuses (`TrialError::NotOnTrial`, `NotLaunched`, or the store's
`StateUnreadable`) and writes nothing when the state's trial is not the given sequence,
has no launch counted, or the state is corrupt. Otherwise it writes the state once and
collects garbage (`Concluded::collected` reports a collection failure separately).

| Call                      | New state                                                        |
| ------------------------- | ---------------------------------------------------------------- |
| `commit_trial(sequence)`  | `previous` = old `current`, `current` = `sequence`, no trial     |
| `reject_trial(sequence)`  | no trial; `highest` stays at or above `sequence`, so never again |
| `inconclusive_trial(seq)` | `launches` − 1: the launch is not counted, the trial stays       |

A crash during any of these writes leaves the old state or the new one, like an install.

### What the runner must do

- Call `choose_launch` before loading a bundle, run what it returns and report every
  event.
- Run a `TrialMonitor` only for `Launch::Trial` or a trial `apply_trial` opened, feed it
  the session's signals and one timer at `next_deadline()`, and record its first verdict
  other than `Pending` with the matching transition; the commit on a clean quit runs in the quit callback.
  An applied trial whose session the window refuses never ran: record no verdict, and write
  its counted launch back with `inconclusive_trial`.
- Never install while a trial runs. `install` also refuses while the trial has a launch
  counted, which is the case for the whole run of a trial.

## Running with updates

```sh
dekto-runner <package dir> --update-app <id> --update-key <base64> --update-store <dir> [--update-source <dir>|<https://url>]
```

The three flags are the native update settings: the app id (the `dekto build` rule above,
`dekto_updates::AppId`), the public key `dekto keygen` printed, and the store's directory
(created when missing). They are given together or not at all, each once, and never under
`--dev`, whose reloads are not updates; each misuse is its own usage error (exit status 2).
`--update-source` names the update source and needs the three. A value that starts like a
URL (`<scheme>://`) is an HTTPS source, parsed by `HttpsSource::new` with
`HttpsConfig::default()` (see "Installing from an HTTPS source"): `https://` only, so
`http://`, `file://` and every other scheme are refused with `--update-source takes a local
directory or an https:// URL; no other URL scheme is supported`, and a URL that breaks one
of the URL rules is refused as `--update-source: <the rule>` (a user, a query, a fragment,
the host, the port, the path; a byte that is not UTF-8 breaks the rule of the part it is
in). Any other value is a local directory, including names that only contain `://` later
on, such as `./https://x`. An empty value is refused. The command line cannot name another
trust root or other timeouts: a release runner checks only with Mozilla's roots and the
named limits.
The window flags, `--timings` and `--development` work as without them. `--app` is a
usage error beside them (`--app cannot be used with --update-app, which names the app
already`): the update settings' app id is the run's, so a run has one id, and it also names
the app's stored data, `$HOME/Library/Application Support/<app id>/storage`
([packaging.md](packaging.md#what-it-runs)). Without the three
flags the runner runs `<bundle.js>` exactly as before. macOS and Linux only, like the store.

A packaged macOS app takes the same settings from its `launch.json` instead of flags: the
app id from `app`, the key and source from `updates`, the embedded package from
`Contents/Resources/dekto/package`, and the store at
`$HOME/Library/Application Support/<app id>/updates`, which is unavailable (and the
embedded package runs) when `HOME` cannot name it. `dekto package --embed` puts a package
`dekto publish` signed into the app. See [packaging.md](packaging.md#updates-over-the-air).

Updates and rollbacks do nothing to an app's stored data ([storage.md](storage.md)): it is
kept by app id beside `updates/`, not inside it, so a rolled-back bundle can find data its
newer successor wrote. Version stored formats (a `schemaVersion` key, say) and read unknown
versions defensively. An update or rollback that replaces the running session cancels
that session's `fetch` requests, as a reload does
([host-apis.md](host-apis.md#reloads-updates-and-quit)).

With them, the bundle argument names the **embedded package**: a package directory as
`dekto build` and `dekto publish` write it (`manifest.json`, `manifest.sig`, `bundle.js`,
`assets/`), signed for the same app, key, protocol and host interface. Its signed sequence
is the floor no stored package may be at or below. The trust of the launch also holds the
runner's native modules, each name with its version from the registry the runner was
built with (`dekto_runner::main(Modules)`; the stock runner has none). That one trust
checks the embedded package, the store's choice, the install from the update source and
applying the pending package now, so a package that needs a module this runner lacks, or
has at an older version, never runs: as the embedded package it is a `[fatal]` startup
error, in the store it is dropped, and from the source it is not installed. A launch:

1. Verifies the embedded package's signature and manifest, for its sequence. If that
   fails, the floor is unknown: the runner reports `[fatal] the embedded update package:
   …` and exits with status 1 before any window opens.
2. Opens the store. When another instance holds its lock (`Busy`) or it cannot be opened,
   the embedded package runs and nothing is recorded this launch: there is no read-only
   view of a locked store, and the embedded package needs none.
3. Calls `choose_launch` and runs what it returns. The script is the bundle bytes the launch
   check hashed, never a second read of the file, and the size and UTF-8 rules of any
   bundle apply. The package's `assets/` is the image root. The embedded package gets the
   same launch check, `LaunchPackage::open_for_launch`, only when it runs. A failure there
   is the startup error of step 1. A chosen stored package whose bundle cannot be used as a
   script (not UTF-8) is reported, rejected if it is the trial, and the embedded package
   runs.
4. Holds the store, and so its lock, until the process exits, so another instance never
   collects a package this one runs from. The store keeps the running package even after
   its verdict, so a trial rejected while it runs still loads its images.

A trial is judged while it runs. A thread of the runner owns the store and a
`TrialMonitor`; the session's start, its first applied batch and its first stop (an uncaught
exception or any `Stopped` report) reach it with the time since the launch began, read from
the runner's monotonic clock, and its one timer waits for `next_deadline()`. Neither the
main thread nor the JS thread waits for it. Its first verdict is recorded once:

| Verdict                                    | Store call           | The app                          |
| ------------------------------------------ | -------------------- | -------------------------------- |
| Commit (settled, or a clean quit after it) | `commit_trial`       | runs on                          |
| Reject (a stop)                            | `reject_trial`       | is replaced in the window        |
| Reject (no first commit by the deadline)   | `reject_trial`       | is replaced in the window        |
| Inconclusive (a clean quit before it)      | `inconclusive_trial` | quits; the launch does not count |

A clean quit is the quit path with a successful outcome: its verdict is written before the
process exits. A failed outcome (a stop, a window error) or a process that dies records
nothing, so the launch stays counted, and `MAX_TRIAL_LAUNCHES` such launches reject the
trial. A store error while recording is reported and the app goes on.

### Replacing a rejected trial in the window

Once a rejection is recorded (or failed to record), the judge replaces the trial's session
in the same window with what the store would launch next: `current`, then `previous`, then
the embedded package, never the trial. Each runs only if its sequence is above the embedded
package's and it passes the launch check again (`Store::package_for_launch`, or
`LaunchPackage::open_for_launch` for the embedded package), and the bytes that check hashed
are what runs. One that fails is reported, `[update] package 4 cannot replace the rejected
trial: …`, and the next is tried; nothing is written, and the next launch's choice drops it.
The judge then asks for the session through the same replacement `dekto dev` uses, from its
own thread, and reports `[update] package 5 rejected (it stopped); running package 4` (or
`running the previous package 3`, `running the embedded package 1`). Neither the main thread
nor the JS thread waits for it. The window shows the trial's last frame, inert, until the
new session's first commit, as any replacement does. The trial's files stay until the store
closes, so nothing it still draws breaks before then.

What the user sees:

- **No stop notice for a stop a replacement covers.** The trial session's notice is held
  from its start until the judge decides. When a replacement is asked for, the notice is
  never shown. When nothing can replace the trial (every candidate fails, reported as
  `[update] package 5 rejected (it stopped); nothing can replace it`), the window is
  closing, or the window refuses the new session (reported as a refused session after the
  `running package 4` line), the notice is shown as without updates. A trial rejected for
  no first commit has not stopped: when nothing replaces it, it runs on.
- **At most one applied update and one fallback per process.** Only one trial is judged
  per process, once: the one launched, or the one applied
  ([Applying the pending package now](#applying-the-pending-package-now)); a trial launch
  cannot apply. If the fallback also stops, its window shows the stop notice, and nothing
  replaces it; its stop is an ordinary app's and records nothing, and it cannot apply. A
  committed trial that stops later shows the notice too, as does a launch of `current`,
  `previous` or the embedded package that applies nothing: none of them is judged. So a
  window changes session at most twice, and never in a loop.
- **The exit status is that of the session the window shows**, as without updates: a
  replacement that runs and quits cleanly exits 0, one that stops exits 1, and a trial that
  stops with nothing to replace it still exits 1. The rejection is in the `[update]` lines
  either way. A clean quit after a replacement records nothing more: the verdict is already
  written.

The next launch runs what the replacement ran, since the state no longer names the trial;
if recording the rejection failed, it tries the trial again, as before.

### Installing from the update source

With `--update-source`, a launch that is not a trial checks the source once, after the
launch choice: one thread, `dekto-updates`, takes the store and calls `install_latest` (a
directory) or `install_latest_https` (an `https://` URL) with the embedded package's
sequence. It never runs during a trial, whose judge owns the store
and whose files an install's garbage collection would remove; nor when the store is
unavailable (`Busy`), since there is nothing to install into. A launch starts at most one
check and the runner never checks again while it runs. An installed package is the trial
of the next launch; this one goes on running what it chose.

The thread reports one line: `installed package <n> from the update source; the next
launch tries it`, `the update source has nothing newer: it names <n>, and packages must be
above <floor>`, or `nothing installed from the update source: <reason>`, the typed
`SourceError` (a missing directory or `latest.json`, a symlink, a stale signed sequence, a
package that does not verify, a store failure). A refusal changes nothing and the app runs
on. If the thread cannot start, that is reported and nothing is checked.

From an `https://` source the check fetches, in order, `latest.json`, and only when it names
a sequence above the floor the package's `manifest.json` and `manifest.sig`, and only when
those verify each listed file (see "Installing from an HTTPS source"). Nothing is fetched
during a trial, with a busy store, or by `--dev`, and nothing is fetched again while the app
runs: there is no periodic check. All of it, the TLS handshake included, runs on the
`dekto-updates` thread: the main thread and the JS thread do no network or TLS work, and
none is done before that thread starts (parsing the URL is the only HTTPS step before it).
It runs with `HttpsConfig::default()`: each name lookup and connection (with its handshake)
within `CONNECT_TIMEOUT` (15 s), each wait for data within `READ_TIMEOUT` (30 s), and the
whole check within `CHECK_DEADLINE` (30 min). A refusal is reported as the typed
`SourceError`, a request failure as the `FetchError` inside it with the file it was for:
for example `nothing installed from the update source: latest.json could not be fetched:
the update source timed out (waiting for data)`, or `… the update source's certificate did
not verify: …`, `the TLS connection to the update source failed: …`, `the update source
could not be reached: …`, `the update source answered 404, not 200`, `the update source answered 302,
a redirect, which is never followed`. The certificate is checked against Mozilla's roots
(webpki-roots), fixed when the runner is built, not against the machine's trust settings:
on a network that inspects TLS with its own certificate authority, the check fails closed
with the certificate refusal and the app runs on, unchanged.

A slow check holds the store's lock for as long as it runs, up to `CHECK_DEADLINE`, and the
launch holds it after that until it exits, as every launch with update settings does. A
second instance of the app launched meanwhile finds the store `Busy`: it runs the embedded
package (not `current`, since a locked store cannot be read), records nothing, judges no
trial and checks no source, as step 2 above says, and reports `the update store is
unavailable, so the embedded package runs: …`.

Neither the main thread nor the JS thread waits for the check, and neither does quitting.
The thread hands the store back before it reports, and the launch holds it until the
process exits, as without a source, unless an apply takes it from there
([Applying the pending package now](#applying-the-pending-package-now)). Its handle is dropped when it starts: nothing joins
it. At exit the store is released if the check has handed it back; otherwise, a stalled
HTTPS request included, the process exits at once with the install unfinished, which the store's crash safety covers (a leftover
staging directory is removed when the store next opens).

### Applying the pending package now

A launch that is not a trial and holds the store lets its first session ask to try the
pending package now, through `Updates.applyPending()` ([host-apis.md](host-apis.md#updates);
`__dekto.applyUpdate()` in [host.md](host.md#update-status-host-interface-4)). The engine
refuses without asking the runner when the session's newest status has no `pending`, runs a
trial or still says `checking`, and under a runner without update settings or `dekto dev`,
whose sessions have nowhere to send it. The runner refuses a second request in the process,
and one that comes as the app quits. Each refusal is `false` to JS, which the facade throws
as `unavailable`, and changes nothing.

The store has one owner at a time. The launch holds it, or the check of the update source
does until it hands it back; the check posts its result to the status only after that, so
a status that no longer says `checking` means the store is back. A taken request moves it
to a thread started for it, `dekto-apply`, and from then on that thread owns it until the
process exits. The JS thread only starts that thread: it never waits for the store, the
disk, the check or the window, and neither does the main thread. If the thread cannot
start, that is reported (`package 5 is not applied now: no thread could apply it: …`), the
store stays where it was and the request is `false`. A store the check has not handed back
is never waited for (`… the update source's check still holds the store`).

The thread, in order:

1. Calls `Store::apply_trial` with the embedded sequence: the state is re-read, the launch
   is counted on storage, then the package gets the launch check. A refusal is reported,
   `[update] package 5 is not applied now: <reason>`, and the session that asked goes on,
   with its status unchanged; no notice is shown and nothing replaces it. A package that
   fails its check stays counted, as a launch that died would, and the next launch drops it.
   A bundle that is not UTF-8 is reported the same way and rejected, as at a launch.
2. Asks for the package's session (session 2) through the same replacement the judge's
   fallback and `dekto dev` use, and once the window has taken the request reports
   `[update] trying package 5`; a window that is closing takes none, and nothing is
   reported. The window keeps the first session's last frame, inert, until the new
   session's first commit.

   The window may still refuse session 2 when it comes to start it: its display
   environment is invalid, its transport cannot be built, or the window went away between
   the request and its turn. The refusal is reported for session 2 as any refused session
   is, and the first session goes on untouched: it is resumed, nothing replaces it and no
   notice is shown. Package 5 never ran, so nothing is judged: the thread writes the launch
   it counted back (`inconclusive_trial`: `launches` − 1, one more write, made by the
   thread that owns the store), then reports `[update] package 5 is not applied now: the
   window refused it` (`…, but its launch stays counted: <reason>` if that write fails, as
   for a launch that died). It keeps the store until the process exits and records nothing
   more, at a quit or a startup deadline. The first session's status is unchanged, so it
   still names package 5 as `pending`; the app may not ask again in this process, and the
   next launch tries package 5 as a trial launched once fewer.
3. Judges it with a `TrialMonitor` exactly as a launched trial, on the same thread: the
   same signals, the same `SETTLE` and `STARTUP_DEADLINE`, counted from the moment the apply
   began (the time since the launch, less the time at the apply), and the same verdicts
   recorded the same way. Its stop notice is held from its start until the verdict, as a
   launched trial's is.

| Verdict                               | State                                         | The window                                    |
| ------------------------------------- | --------------------------------------------- | --------------------------------------------- |
| Commit                                | `previous` = the old `current`, `current` = 5 | runs on                                       |
| Reject (a stop, or no first commit)   | the trial ends, never installed again         | replaced by `current`, `previous` or embedded |
| Inconclusive (a clean quit before it) | `launches` − 1: the apply does not count      | quits                                         |
| None: the window refused session 2    | `launches` − 1: the apply does not count      | the first session runs on                     |

The fallback follows "Replacing a rejected trial in the window" exactly: what the store
would launch next, never the trial, each candidate re-checked, the same reports and the same
notice rules. Quitting during the applied trial is a quit during a trial: a clean quit sends
the judge its quit and waits only for that verdict's write, and a failed exit or a death
records nothing, so the launch stays counted. A window that closes after the request and
before it starts session 2 takes that path too: the request is dropped, the quit is a clean
quit before the first commit, and it is the one write. The exit status is that of the
session the window shows last: the first session's when session 2 never started, the
applied trial's, or its fallback's.

### What the app is told

Each session's JS reads its update status through the `Updates` API
([host-apis.md](host-apis.md#updates)), filled before its bundle runs:

| Launch                                        | `running`                             | `pending`                                                | `check`                               |
| --------------------------------------------- | ------------------------------------- | -------------------------------------------------------- | ------------------------------------- |
| without update settings, or `--dev`           | `embedded`, sequence 0                | `null`                                                   | `none`                                |
| the store unavailable (`Busy`)                | `embedded`, its sequence              | `null`                                                   | `none`                                |
| a trial                                       | `stored`, its sequence, `trial: true` | `null`                                                   | `none`                                |
| `current`, `previous` or the embedded package | its kind and sequence                 | a stored trial whose launch was not counted, else `null` | `checking` with a source, else `none` |

The check thread changes `check` to `installed` (and `pending` to the installed sequence),
`nothing_newer` or `failed` (a refused source, or a thread that could not start) before it
reports its line; the judge sets `trial` to `false` once it has a verdict, before it reports
or replaces anything. An applied trial's session starts with `running: { kind: "stored",
sequence, trial: true }`, `pending: null` and the launch's `check`. A session replacing a
rejected trial starts with the status of what it runs, with `trial: false`, `pending: null`
and the trial session's `check` (`"none"` after a trial launch). The first session's status
does not change when an apply is refused, or when the window refuses the applied session.
Nothing waits for JS to take a status. A status with a sequence above 2^53 − 1, which `dekto build` never writes, is
not given to JS (reported as `the app is not told its update status: …`): a session then
keeps the status it has, or starts with that of a runner without update settings.

Everything a launch does is reported on standard error, one `[update]` line each: what runs
(`running package 5`, `trying package 6`, `running the embedded package 1`), every
`LaunchEvent`, an unavailable store, an unreadable package, every verdict, each replacement
of a rejected trial, each apply that is refused, and the check of
the update source. An observer
sees them as `Observation::Update`. `dekto dev` never sees one, so its line protocol is
unchanged.
