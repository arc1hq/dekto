# Packaged apps

A packaged app is a macOS `<Name>.app` bundle that holds the runner, the app's JS bundle and
its launch settings. Finder, the Dock and `open` start it like any other app. `dekto package`
writes it ([Packaging an app](#packaging-an-app)), and `dekto notarize` has Apple notarize a
Developer ID signed one ([Notarizing](#notarizing)); [How a packaged app starts](#how-a-packaged-app-starts)
describes what the runner reads.

## Packaging an app

Run this in the app's directory:

```sh
dekto package                         # dist/<Name>.app
dekto package --out dist/release      # dist/release/<Name>.app
dekto package --runner <path>         # a runner binary of your own (also DEKTO_RUNNER)
dekto package --build 42              # CFBundleVersion 42 instead of the version
dekto package --embed ../updates/12   # an app that updates: embed a package dekto publish signed
dekto package --sign "Developer ID Application: Jane Doe (ABCDE12345)"   # Developer ID
dekto package --sign -                # ad hoc, even when "dekto".signing names an identity
dekto package --zip                   # also dist/<Name>.zip of the signed app
```

The command bundles the app for production, the same build `dekto build` makes. It writes
`<Name>.app`, signs it (ad hoc unless an identity is given, see [Signing](#signing)), and
has `codesign` verify the signature. With `--zip` it also writes `<Name>.zip`. It runs on
macOS only, because it signs with macOS's `codesign`. An app with `"dekto".updates` is not
bundled: it embeds the package `--embed` names instead
([Updates over the air](#updates-over-the-air)).

### What it reads

| Where                  | Key                                                             | Becomes                                                                                        |
| ---------------------- | --------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| package.json `"dekto"` | `app`                                                           | `CFBundleIdentifier` and launch.json `app`. Required: the app id rule of [ota.md](ota.md)      |
| package.json `"dekto"` | `name`                                                          | the `.app`, executable (NFD), `CFBundleName` and launch.json `name`. Defaults to `title`       |
| package.json `"dekto"` | `icon`                                                          | `Contents/Resources/AppIcon.icns` and `CFBundleIconFile`; optional                             |
| package.json `"dekto"` | `updates`                                                       | launch.json `updates`; optional, and then `--embed` is required                                |
| package.json `"dekto"` | `signing`                                                       | the identity the app is signed with, unless `--sign` is given; optional                        |
| package.json `"dekto"` | `title`, `width`, `height`, `minWidth`, `minHeight`, `titlebar` | launch.json `window`, each only when it is set; a minimum at most the size (below)             |
| package.json `"dekto"` | `menuBarApp`                                                    | launch.json `menuBarApp` and Info.plist `LSUIElement`, each only when it is true; optional     |
| package.json           | `version`                                                       | `CFBundleShortVersionString`, and `CFBundleVersion` unless `--build` is given                  |
| the runner binary      | LC_BUILD_VERSION `minos`                                        | `LSMinimumSystemVersion` (11.0 today)                                                          |
| the runner binary      | `--version --json`                                              | nothing; its protocol, host interface, native modules and launch.json keys are checked (below) |

Rules. A config error below stops every command that reads package.json, before it writes
anything, with the same message and exit status 1: `dekto dev`, `dekto build`,
`dekto package`, `dekto native init` and `dekto native types`. `dekto keygen`,
`dekto publish` and `dekto notarize` do not read package.json.

- **Name:** 1 to 128 UTF-8 bytes. It may not hold `/`, `:` or control characters, start
  with `.`, or start or end with whitespace. It must also be well-formed Unicode without
  U+FFFE or U+FFFF, because Info.plist is XML. A title that breaks this rule cannot name the
  app; set `"dekto".name` as well.
- **Name, decomposed:** the executable, `Contents/MacOS/<Name>`, and `CFBundleExecutable`
  take the name decomposed (Unicode NFD): `Héllo` with `é` as one code point (U+00E9)
  gives an executable named `He` + U+0301 + `llo`. `codesign --verify --strict` refuses an
  app whose executable's name holds a precomposed character such as `é` or a Hangul
  syllable, and verifies the same app with that name decomposed (seen on macOS 26). The
  `.app` directory, the zip, its marker entry, `CFBundleName`, `CFBundleDisplayName` and
  launch.json `name` keep the name as written. Both forms go to disk, so the decomposed name must be at most
  128 UTF-8 bytes too: `é` is 2 bytes as one code point and 3 decomposed, so 64 of them
  (128 bytes) are refused as 192 bytes decomposed. An app packaged before this rule, whose
  executable is named as written, is replaced as a whole like any app `dekto package`
  wrote.
- **Version:** one to three dot-separated whole numbers without leading zeros, such as
  `1.2.0`. `1.0.0-beta.1` is refused. `--build` follows the same rule; breaking it is a
  usage error with exit status 2.
- **Icon:** a path relative to the app that ends in `.png` or `.icns`, in any case. An
  absolute path or another extension is a config error for every command that reads package.json; `dekto dev` and
  `dekto build` accept the key and do not read the file. `dekto package` checks the file
  before any work and refuses it by name if it breaks a rule:
  - It must exist and resolve, through any symlinks, to a regular file inside the app
    directory. A path or symlink that leads out of the app is refused, and so is a
    directory.
  - A PNG is at most 8 MiB (`MAX_PNG_ICON_BYTES`). It starts with the PNG signature and an
    IHDR chunk, is square and at least 512 px on a side, and states a bit depth and colour
    type that PNG defines. Its chunks must be whole with a correct CRC, up to a final IEND
    with nothing after it. The pixels themselves are decoded by `sips`.
  - Use a 1024 px PNG. A smaller one works, but its largest image, 512 points at 2x, is
    scaled up from it, and the command prints a warning.
  - An `.icns` file is at most 16 MiB (`MAX_ICNS_BYTES`). It starts with `icns` and a
    big-endian length equal to the file's size, and its entries are whole.
- **Runner:** found as `dekto dev` finds it: `--runner`, `DEKTO_RUNNER`, with
  `"dekto".native` the app's own runner crate built by cargo
  ([dev.md](dev.md#the-apps-own-runner)), the `dekto-runner-darwin-arm64` package (its hash
  checked), or in this repository `cargo build --release -p dekto-runner`. It must be an arm64 Mach-O executable that states
  macOS in one LC_BUILD_VERSION. A universal binary, another CPU type, or a file that is not
  a Mach-O is refused by name. Only then is it run, as `<runner> --version --json`. The
  protocol and host interface it states must equal those of the app's `@dekto/core` (its
  package.json `dektoRunner`) or, with `--embed`, those of the embedded package's
  manifest; otherwise the app would stop at its first batch or refuse its package at
  launch, so the command refuses before it writes anything. An app that resolves no
  `@dekto/core` is not checked, as under `dekto dev`. With `--embed`, a format 2 package's
  native modules ([ota.md](ota.md#the-manifest)) must each be among the `modules` the
  runner states, at the package's minimum version or newer; a module the runner lacks or
  has older is refused by name (`--embed <dir>: the package needs native module echo 2 or
  newer, but the runner … has echo 1, so the app would not start; …`), as is a runner
  whose `modules` is not an object of names and versions. A runner that states no
  `modules` has none. With `"dekto".native`, with or without `--embed`, the runner must
  also have every module its `modules` names, at that version or newer, because the bundle
  calls them; a module it lacks or has older is refused by name (`the runner … has
  greeting 1, but package.json "dekto".native needs greeting 2 or newer; …`).
  With `"dekto".native`, the command also asks the runner for its module types
  (`--module-types`) and compares them with `"dekto".native.types` (default
  `src/native-modules.d.ts`) as `dekto native types --check` does, without writing it. A
  missing or stale file, a runner older than the flag, and types the CLI refuses are each
  a warning, and the app is still packaged. Each module the runner states newer than
  package.json needs is a warning too ([dev.md](dev.md#module-types-on-start)).
  The `launch` member of `--version --json` lists the `launch.json` keys the runner reads,
  by object (`"launch": {"window": ["title", "width", "height", "titlebar", "minWidth",
  "minHeight"], "menuBarApp": true}`); a runner that states no `launch` reads the original
  four window keys, `title`, `width`, `height` and `titlebar`. A window key the app sets that the runner
  does not list is refused by name (`package.json "dekto".minWidth is written to launch.json
  as window.minWidth, which the runner … does not read, so the app would not start; …`),
  and so is any key beyond the original four when the runner states `launch` in a shape
  this CLI does not read. With `"dekto".menuBarApp` true, a runner whose `launch` does not
  say `"menuBarApp": true` is refused before anything is written (`package.json
  "dekto".menuBarApp is written to launch.json as menuBarApp, but the runner … does not say
  that it knows menu-bar-only apps (--version --json), and one that does not would not start
  the app; pass a dekto-runner of this release with --runner <path>`).
- **Window:** `minWidth` and `minHeight` follow the rule of `width` and `height` (finite
  positive points), each on its own axis, and must be at most the window's size on that
  axis: the `width` or `height` the app sets, else the runner's default, 640 × 480 points
  (`DEFAULT_WINDOW_WIDTH` and `DEFAULT_WINDOW_HEIGHT` in dekto-gpui). A larger one is a
  config error for every command that reads package.json, naming both values, since the runner would refuse it at
  launch.
- **Menu-bar-only app:** `menuBarApp` is `true` or `false`; anything else is a config error
  for every command that reads package.json. `false` is the same as leaving it out: neither file then mentions it, so
  a runner from before the key still works. It belongs to the package: `dekto build` does not
  put it in an update and no update can change it. What such an app does is in
  [host-apis.md](host-apis.md#menu-bar-apps).
- **Updates:** `"dekto".updates` is `{ "key": <public key>, "source"?: <source> }`, with no
  other member. `key` is the public key `dekto keygen` printed: 44 characters of standard
  base64 with padding, canonical, as the runner's `--update-key` takes it, and like the
  runner the CLI refuses a key that is not a curve point or has small order (a weak key,
  under which signatures verify for many messages). `source` is
  optional, and is where the app installs newer packages from: an absolute directory, or an
  `https://` URL by the rules of `--update-source` in [ota.md](ota.md#running-with-updates)
  (no user, query or fragment; a host name, IPv4 or bracketed IPv6 address; a port from 1
  to 65535; RFC 3986 path characters only). A relative directory is refused, because a
  packaged app's working directory is wherever it was started from (`/` from Finder).
  These are config errors for every command that reads package.json; only `dekto package` uses the key.
  `fixtures/updates/ed25519.json` and `fixtures/updates/sources.json` hold keys and
  sources with the runner's verdict on each, and both suites check theirs against them.
- **Signing:** `"dekto".signing` is `{ "identity": <identity> }`, with no other member.
  `identity` is a non-empty string without NUL: a Developer ID Application identity's full
  name or its SHA-1, as for `--sign`. `"-"` is refused, because ad hoc is what an app without
  `"dekto".signing` gets. These are config errors for every command that reads package.json; only `dekto package`
  uses the identity, and `--sign` overrides it.

### What it writes

```
<out>/<Name>.app/
  Contents/
    Info.plist
    MacOS/<Name>                 the runner binary, written as new bytes, mode 0755; its
                                 name decomposed (NFD), see the name rules
    Resources/AppIcon.icns       only with "dekto".icon
    Resources/THIRD-PARTY-NOTICES.txt  the runner package's notices, see below
    Resources/dekto/
      launch.json                format 1: format, app, name, menuBarApp, window, updates
      package/
        bundle.js                the production bundle, or the embedded package's
        assets/...               the files of the app's assets/ directory, or the
                                 embedded package's
        manifest.json            only with --embed
        manifest.sig             only with --embed
```

With `--zip`, `<out>/<Name>.zip` sits beside the app. It is
`ditto -c -k --norsrc --keepParent <Name>.app <Name>.zip` of the signed app, so its top
entry is `<Name>.app/` and every entry is inside it. Without `--norsrc`, ditto would also
store each file's extended attributes as an AppleDouble `._` entry beside it, and macOS adds
`com.apple.provenance` to files some processes write, so every path would have one (seen on
macOS 26). An unzip tool that does not know AppleDouble writes those entries into the app as
files, which breaks its seal. `--norsrc`, which implies `--noextattr` and `--noacl`, leaves
them out: the signature is in the executable and `Contents/_CodeSignature`, which are files,
so the app unpacked by `ditto -x -k` or by `unzip` verifies with
`codesign --verify --deep --strict`. A zip ditto made with an entry outside `<Name>.app/`
(such as the `__MACOSX/` of `--sequesterRsrc`) is refused, and the old app and zip stay.
A zip an older `dekto package` wrote with `._` entries is still recognised and replaced.

The bundle and assets follow the update caps of [ota.md](ota.md): the bundle size, each
asset's size, the file count, the total size and the path rule. An asset that breaks a cap
is refused by name. Fonts in `assets/fonts/` are checked as `dekto build` checks them
([ota.md](ota.md#building-and-publishing)); an embedded package is not checked again. Fonts
ride in `Resources/dekto/package/assets/fonts/`, the code signature covers them, and the
app loads them for itself only: they are never installed for other apps
([fonts.md](fonts.md)). No source map is written. launch.json is at most 16 KiB, which is
`MAX_LAUNCH_SETTINGS_BYTES`; a title (or update source) that would make it larger is
refused.

Info.plist has these keys: `CFBundleIdentifier`, `CFBundleName`, `CFBundleDisplayName`,
`CFBundleExecutable` (the last three are the name, `CFBundleExecutable` decomposed),
`CFBundlePackageType` `APPL`,
`CFBundleInfoDictionaryVersion` `6.0`, `CFBundleShortVersionString`, `CFBundleVersion`,
`LSMinimumSystemVersion`, `NSHighResolutionCapable` `true`, `LSUIElement` `true` when the
app is a menu-bar-only one, and `CFBundleIconFile` `AppIcon` when the app has an icon.

### The icon

An `.icns` icon is written as new bytes from the bytes that were checked. A PNG icon is
made into one in the staging directory, never inside the app:

1. The checked bytes are written to `AppIcon.png` in staging.
2. `sips -z <n> <n> AppIcon.png --out AppIcon.iconset/<file>` writes the ten images of an
   iconset: `icon_16x16.png`, `icon_16x16@2x.png`, and so on for 32, 128, 256 and 512
   points. Each `@2x` image has twice the pixels.
3. `iconutil -c icns AppIcon.iconset -o <app>/Contents/Resources/AppIcon.icns` converts
   the iconset.
4. The `.icns` iconutil made is read back and checked as a given one would be, because
   iconutil can exit with status 0 having made less.

Tested on macOS 26: `sips` and `iconutil` accept every bit depth and colour type PNG
defines, and an interlaced 8-bit RGBA PNG. A failure in any step is refused with the tool's first line
of stderr, as in `sips -z 64 64 failed for icon_32x32@2x.png: …`. The old app then stays
as it was.

### Third-party notices

The runner links about 290 third-party crates, and the bundle carries React,
react-reconciler and scheduler; their licences ask for their notices to travel with them.
`dekto package` copies `THIRD-PARTY-NOTICES.txt` from the runner package
(`dekto-runner-darwin-arm64`, an optional dependency of `dekto-cli`) into
`Contents/Resources/` byte for byte, before signing, so the seal covers it. It finds the
package from the CLI, as Node resolves it, and copies the same file whichever runner the
app gets: the prebuilt one, the one cargo builds in this repository, the app's own runner
crate, or `--runner` and `DEKTO_RUNNER`. If the package is not installed, or the file
cannot be read, nothing is written and the command fails, naming the file.

The file lists, for the release runner for `aarch64-apple-darwin` that Cargo.lock
resolves, every crate it links (normal dependencies with the runner's features; no
build-only, dev or proc-macro crates), each one's stated licence and, for an `OR`, the one
taken; the licence texts the packages ship, each text once with the packages it covers and
their copyright lines; vendored code inside crates (QuickJS-NG and its Unicode tables in
rquickjs-sys, ring's BoringSSL and fiat-crypto parts, the Unicode tables of regex-syntax,
rustybuzz's Microsoft data); the JavaScript an app's bundle carries; and react-refresh,
which `dekto-cli` ships for `dekto dev` and no app carries. `scripts/third-party-notices.mjs`
writes it from `cargo tree`, `cargo metadata` and the packages' own files, offline;
`pnpm check` runs it with `--check` and fails when the committed file and Cargo.lock no
longer agree. It also fails for a licence outside its allowlist, naming the crate, and for
a crate that ships no text of the licence it takes unless that crate is settled by hand in
the script with a reason.

The allowlist holds MIT, Apache-2.0 (also WITH LLVM-exception), BSD-2-Clause, BSD-3-Clause,
ISC, Zlib, 0BSD, Unlicense and BSL-1.0, which are permissive; Unicode-3.0, for the Unicode data
tables crates compile in; CDLA-Permissive-2.0, for Mozilla's root certificates in webpki-roots;
and MPL-2.0, for option-ext, whose licence is copyleft per file: the covered files' source must
stay available, and crates.io serves the unmodified crate, which the file links to. GPL-2.0,
GPL-3.0, LGPL-2.1, AGPL-3.0 and every other GPL, LGPL or AGPL licence are refused, unless an
`OR` offers an allowed one. Of an `OR`, the first of MIT, Apache-2.0, Zlib, ISC, the BSD
licences, 0BSD, BSL-1.0 and Unlicense whose text the crate ships is taken. The texts are the
files at the top of each crate (LICENSE, LICENSE-MIT, LICENSE-APACHE, COPYING, NOTICE and the
like). A licence file deeper in a crate is vendored code: the script lists each one as given
(ring's once_cell and fiat-crypto files, regex-syntax's LICENSE-UNICODE, rquickjs-sys's
QuickJS-NG LICENSE and the Unicode notice in its tables) or left out with a reason (test fonts
and images, wasi-libc, which is built only for wasm, and tracing-core's spin, which is built
only without `std`). The file is a statement of what the packages say, not legal advice, and it
does not promise compliance.

What the file does not cover, and the app's author must add if their app has it:

- **The app's own JavaScript dependencies.** The bundle carries every package the app
  imports. The file lists only React, react-reconciler and scheduler, at the versions
  Dekto's lockfile resolves; an app that resolves other versions or bundles other packages
  must give those notices itself, for instance as a file in `assets/`, which goes into
  `Resources/dekto/package/assets/`. The same holds for each update an app publishes.
- **An app's own runner crate** (`"dekto".native`) links Dekto's runner and the crates of
  its native modules. The file covers Dekto's runner at the versions Dekto's Cargo.lock
  resolves; the module crates, and any crate the app's own Cargo.lock resolves to another
  version, are the author's to list.
- **A `--runner` or `DEKTO_RUNNER` binary** gets the file of the CLI's release. If that
  binary links anything else, the author lists it.
- **The Rust standard library** is linked into every runner; the file states its licence
  (MIT OR Apache-2.0) but not the texts of the crates the standard library itself uses.
- Fonts, images and other files in the app's `assets/` carry whatever licence their
  source gives them; `dekto package` does not look at them.

### Where it writes, and what it replaces

- `--out` defaults to `dist` in the app. It must resolve inside the app directory. The
  check resolves symlinks in the nearest existing ancestor, so a symlinked `dist` or
  `--out` that leads out of the app is refused before any work. Missing directories are
  made.
- The app is made in `<out>/.package-<random>/`, then signed and verified there, and with
  `--zip` zipped there. Only after that is it moved to `<out>/<Name>.app`.
- If `<out>/<Name>.app` already exists, it must hold
  `Contents/Resources/dekto/launch.json`, the file that marks an app `dekto package` wrote.
  Otherwise the command refuses with "remove it yourself or pass another --out". A marked
  app is replaced as a whole: the old one is moved into the staging directory, the new one
  into place, and then the staging directory is deleted.
- With `--zip`, an existing `<out>/<Name>.zip` must be a regular file and a zip with the
  entry `<Name>.app/Contents/Resources/dekto/launch.json`, compared byte for byte.
  Otherwise the command refuses with "remove it yourself or pass another --out", before any
  work. To tell, it reads only the zip's end record (the last 22 bytes plus at most a 64 KiB
  comment) and its central directory, up to `MAX_ZIP_DIRECTORY_BYTES` (about 7.5 MiB,
  derived from the update caps in `package.ts`). A zip64, multi-disk or malformed zip, or a
  larger directory, is not one it wrote. Without `--zip`, an existing zip is neither read
  nor replaced.
- The zip is checked too after ditto made it: it must hold that entry, because ditto can
  exit with status 0 having made less.
- The replacement renames, in order: the old app into the staging directory, the new app
  into place, then the new zip over the old one, which replaces it in one step. If a rename
  fails, the ones before it are undone, last first, so the old app and zip are as they were.
- If any step fails, the old app and zip stay as they were and the staging directory is
  removed. In one case the staging directory is kept: a rename failed and an earlier one
  could not be undone. The message then says what is where, for example where the old app
  is.

### Signing

The identity comes from `--sign <identity>`, else from `"dekto".signing.identity`. With
neither, or with `--sign -`, the app is signed ad hoc. `--sign -` lets a developer sign ad
hoc on their own Mac when the app's package.json names an identity.

#### Ad hoc

The app is signed ad hoc with `codesign --force --sign - <app>`, then checked with
`codesign --verify --strict <app>`. Nothing else runs: the keychain is not read. An ad-hoc
signed app runs on this Mac. A copy downloaded onto another Mac gets a quarantine
attribute, and Gatekeeper then blocks it until the user allows it in System Settings. Ad
hoc means "runs on your Mac", not "ready to hand out". `spctl --assess --type execute`
rejects every ad-hoc signed app, quarantined or not (seen on macOS 26), so `rejected` for
an app on the Mac that packaged it is expected and does not stop it from running there.

#### Developer ID

To hand an app out, sign it with a Developer ID Application certificate from your Apple
Developer account, installed in your keychain:

```sh
security find-identity -v -p codesigning     # lists your valid identities: SHA-1 and name
dekto package --sign "Developer ID Application: Jane Doe (ABCDE12345)"
```

Before it bundles or writes anything, the command runs
`security find-identity -v -p codesigning`, which lists the valid code-signing identities
by SHA-1 and name (never their keys), and checks the identity against it:

- It must match exactly one listed identity, by its full name (exactly, not part of it) or
  by its 40-digit SHA-1 in either case. The same certificate in two keychains counts once.
  A line the command does not recognise is skipped, including an identity listed with a
  status after its name.
- An identity not listed is refused, with the command that lists them. A name listed for
  two certificates is refused; give the SHA-1 of the one to use.
- The identity's name must start with `Developer ID Application: `. Any other identity,
  such as `Apple Development: …`, is refused: a Developer ID Application identity is what
  an app needs to be handed out and notarized. Ad hoc stays the default for this Mac.
- If `security` fails, the command stops with its first line of standard error.

The app is then signed with the identity's SHA-1, which names exactly the certificate that
was checked, whatever else the keychain holds:

```sh
codesign --force --sign <SHA-1> --options runtime --timestamp <app>
codesign --verify --strict <app>
codesign -dv <app>
```

`--options runtime` turns on the hardened runtime, which notarization requires.
`--timestamp` asks Apple's timestamp server to countersign the signature, so this step
needs the network. `codesign -dv` describes the signature on standard error; its
`CodeDirectory` line must state flags with the runtime bit (`0x10000`, shown as
`runtime`), or the command refuses. The app gets no entitlements: QuickJS-NG, the JS
engine, compiles nothing to machine code. GPUI compiles its Metal shaders when the app
starts; if a Developer ID signed app fails to start under the hardened runtime, report it.
The app is not sandboxed, so `fetch` needs no network entitlement
(`com.apple.security.network.client` applies only under App Sandbox). On macOS 15 and later
the system may ask the user to let the app reach devices on the local network the first
time it connects to an address there, such as an `https://` URL of another machine on the
LAN; requests to this machine (`localhost`, 127.0.0.0/8, `[::1]`), the only ones plain
`http://` may reach ([host-apis.md](host-apis.md#where-requests-may-go)), do not ask.

A Developer ID signature alone does not let a downloaded copy past Gatekeeper: Apple must
also notarize the app ([Notarizing](#notarizing)).

#### What it prints

On success the command prints one line for the app, then with `--zip` one for the zip:

```text
Packaged Notes 1.2.0 (build 1.2.0) as dist/Notes.app, signed ad hoc: it runs on this Mac, and a copy downloaded onto another Mac is blocked by Gatekeeper.
Zipped it as dist/Notes.zip.
```

Signed with a Developer ID, the first line ends `signed by Developer ID Application: Jane
Doe (ABCDE12345) with the hardened runtime: notarize it with dekto notarize before you hand
it out, or Gatekeeper blocks a downloaded copy.` Warnings and errors go to standard error.

### Notarizing

Gatekeeper lets a downloaded copy of a Developer ID signed app run only once Apple has
notarized it. `dekto notarize` uploads the app to Apple's notary service, waits for the
answer and staples the ticket Apple issues to the app. Nothing else runs it, and it needs
the network.

Once, store your notarization credentials in the keychain under a profile name, with
`notarytool`'s own prompt (an Apple ID with an app-specific password, or an App Store
Connect API key):

```sh
xcrun notarytool store-credentials notes-notary
```

Then, after `dekto package --sign`:

```sh
dekto notarize dist/Notes.app --keychain-profile notes-notary
dekto notarize dist/Notes.app --keychain-profile notes-notary --zip   # also dist/Notes.zip
```

dekto passes only the profile's name to `notarytool`. It never reads, asks for or stores an
Apple ID, password, team id or API key, and has no option for them. `notarytool` and
`stapler` come with the Command Line Tools or Xcode. The command runs on macOS only.

Before anything is uploaded, the command refuses, by name:

- a path that is not a `<Name>.app` directory holding `Contents/Resources/dekto/launch.json`,
  the marker of an app `dekto package` wrote. A symlink to one is followed.
- with `--zip`, an existing `<Name>.zip` beside the app that dekto did not write, by the
  rule `dekto package --zip` uses (a regular file and a zip with the entry
  `<Name>.app/Contents/Resources/dekto/launch.json`).
- a signature `codesign --verify --strict` refuses, as for an app that is not signed.
- from `codesign -dvv`, which describes the signature on standard error: an ad-hoc
  signature (a `CodeDirectory` line with the `adhoc` flag, `0x2`); a signature whose
  certificate, the first `Authority=` line, is not a `Developer ID Application: ` one, such
  as `Apple Development: …`; and a signature without the hardened runtime (`0x10000`). Plain
  `codesign -dv` prints no `Authority=` lines, which is why this check asks for `-dvv`.

Each refusal says how to sign the app: `dekto package --sign "Developer ID Application: …"`.
Then these run, in this order:

```sh
codesign --verify --strict <app>
codesign -dvv <app>
ditto -c -k --norsrc --keepParent <app> <dir>/.notarize-<random>/<Name>.zip
xcrun notarytool submit <zip> --keychain-profile <profile> --wait --output-format json
xcrun stapler staple <app>
xcrun stapler validate <app>
```

The upload zip goes in a fresh `.notarize-<random>` directory beside the app, and must hold
the marker entry, as `--zip` checks its zip. The directory is removed when the command ends,
whatever happened. `notarytool submit --wait` uploads the zip and waits for Apple's answer,
which can take minutes; the command prints a line before it starts.

`notarytool` answers with JSON. Only the status `Accepted` is stapled. For another status,
such as `Invalid` or `Rejected`, the command fetches the submission's log with
`xcrun notarytool log <id> --keychain-profile <profile>`, lists its first 10 `issues`
(`MAX_LISTED_ISSUES` in `notarize.ts`) as `<path>: <message>`, and fails with that command
for the whole log; nothing is stapled. An id is passed back to `notarytool` only if it is
letters, digits and hyphens and starts with a letter or digit (Apple's ids are UUIDs). If
`notarytool` exits with an error, the command fails with the first line of its standard
error, unless its standard output still holds a refused submission, which is reported as
above. An answer without a status fails too, and points at
`xcrun notarytool history --keychain-profile <profile>`. A failed staple or validate is
reported the same way.

The JSON shapes (`id` and `status` from `submit`, and the log's `issues` with `path` and
`message`) are from Apple's documentation and memory, not from a run: the tests use fakes
built from them, and Dekto has not yet notarized a real app.

The ticket becomes part of the app, so a zip made before stapling lacks it. `--zip` zips the
stapled app again with `ditto -c -k --norsrc --keepParent` and moves the zip over
`<Name>.zip` beside the app. The upload uses the same command: Apple's notarization guide
gives `ditto -c -k --keepParent` (from memory), and `--norsrc` only leaves out the
AppleDouble `._` entries of extended attributes, as for `dekto package --zip`; the code
signature the notary service checks is in the app's files. No upload with `--norsrc` has
been made: Dekto has not yet notarized a real app.

On success it prints:

```text
Uploading Notes.app to Apple's notary service and waiting for its answer; this can take minutes.
Apple notarized dist/Notes.app (submission 2efe2717-52ef-43a5-96dc-0797e4ca1041), and its ticket is stapled to it, so Gatekeeper lets a downloaded copy run.
Zipped it as dist/Notes.zip.
```

### Notifications

In a packaged app, `Notifications` ([host APIs](host-apis.md#notifications)) uses macOS's
notification centre: the runner is inside `<Name>.app` with a bundle identifier, which
macOS requires. Nothing extra is packaged for them. `dekto package` adds no key,
entitlement or usage string, and the Info.plist above is all Dekto relies on:

- `CFBundleIdentifier`, the app id, is the identity macOS is expected to keep the
  person's answer under.
- `CFBundleDisplayName` and `CFBundleName` are the name, and `CFBundleIconFile` the icon,
  that macOS is expected to show in the prompt, the banners and System Settings ›
  Notifications.

Dekto asks macOS for permission only when the app calls
`Notifications.requestPermission()`, never at launch and never from a post. Signing ad
hoc or with a Developer ID does not change what Dekto does: both apps are inside a `.app`
and use the notification centre. The Developer ID app keeps the hardened runtime and no
entitlements.

If macOS keys the answer by app id, as expected, a re-packaged or re-signed app, whose
code signature changed, keeps it, and an app with another id asks again.
`dekto dev` runs under `<app id>.dev`, so permission given while developing is apart from
the packaged app's ([dev.md](dev.md#notifications-under-dekto-dev)).

**Not verified.** Nobody has watched a packaged app's notifications on screen yet. These
are expectations: that macOS lets an ad hoc signed app ask for permission and post, that
a Developer ID signed and notarized app needs no entitlement for them, the name and icon
macOS shows, and that the answer survives re-packaging. If macOS refuses an ad hoc app,
`requestPermission` rejects `notification_failed` or `post` rejects `not_allowed`, and
signing with a Developer ID is the fallback to try.

### Updates over the air

An app with `"dekto".updates` checks every update against the key the app itself carries,
and starts from an embedded package that must verify under that key too. Publish first,
then package that exact signed package:

```sh
dekto keygen --out update.pem          # once; prints the public key for "dekto".updates.key
dekto build --sequence 12
dekto publish dist/update --key update.pem --to ../updates
dekto package --embed ../updates/12
```

Packaging never needs the private key: `--embed` takes a package `dekto publish` already
signed, usually `<source>/<sequence>/`, and copies it byte for byte into
`Resources/dekto/package/` (`manifest.json`, `manifest.sig`, `bundle.js`, `assets/`). The
app is not bundled again, so its own entry need not build. The embedded package is the
same bytes as on the update source, so an app with sequence 12 embedded finds nothing
newer at 12, and its sequence is the floor no stored package may be at or below
([ota.md](ota.md#running-with-updates)). A new `.app` with a higher embedded sequence
runs its own package instead of an older stored one, so shipping a new app also moves its
users forward.

Before it writes anything, the command checks the package as the runner will when it
starts, and refuses it by name: the directory holds only `manifest.json`, `manifest.sig`,
`bundle.js` and `assets/`; `manifest.sig` is there (the package `dekto build` wrote has
none) and is one base64 line of 88 characters with at most one newline; the signature
verifies the exact manifest bytes with `"dekto".updates.key` (Node's Ed25519, plus the
checks the runner's `verify_strict` makes and Node does not: neither the key nor the
signature's `R` may have small order), before the manifest is read; the manifest is exactly in the form `dekto build` writes (the check
`dekto publish` makes); its `app` is `"dekto".app`; it lists exactly the files under
`assets/`, and every listed file has the size and sha256 it states; and its `protocol` and
`hostInterface` are those the runner states. launch.json then gets `updates` with the key
and, if set, the source, exactly as the runner decodes it.

`"dekto".updates` without `--embed` is refused: the app would have no package that
verifies. `--embed` without `"dekto".updates` is refused too: nothing would say which key
the package is checked with.

## How a packaged app starts

Finder, the Dock and `open` start an app's executable with no arguments. The runner then
looks for launch settings inside its own bundle instead of printing its usage.

### When the runner reads `launch.json`

All three must hold:

1. The runner was given no arguments.
2. Its executable is `<Name>.app/Contents/MacOS/<file>`. `<Name>` must be UTF-8 and not
   blank. This is the same rule that names the app in the default menu bar when
   launch.json states no `name`.
3. `<Name>.app/Contents/Resources/dekto/launch.json` exists. The runner does not follow
   it if it is a symlink: a symlink, a directory or anything else that is not a regular
   file is refused with `launch.json is not a regular file`.

If any of them fails, the command line is parsed as it always is. With no arguments
outside a bundle, the runner prints its usage and exits with status 2. Arguments given to
a packaged executable, as in `open -a Notes --args --version`, are parsed exactly as on
the command line, and `launch.json` is not read.

The runner uses the executable's path as the system reports it (`current_exe`) and does
not resolve symlinks in it. A symlink to `Notes.app/Contents/MacOS/Notes` placed
elsewhere therefore does not start the packaged app. Started through that link with no
arguments, the runner prints its usage.

### What it runs

Without `updates`, the runner runs `<Name>.app/Contents/Resources/dekto/package/bundle.js`.
Its images come from `package/assets/`, as for any bundle. The main window takes its title,
size, minimum size and titlebar from `launch.json`; the windows the app opens beside it with
`Window` take theirs from their props ([Windows](host-apis.md#windows)), and nothing about
them is packaged or restored at the next launch. With `menuBarApp` true the app is a
menu-bar-only one ([host-apis.md](host-apis.md#menu-bar-apps)), as with `--menu-bar-app`. The
default menu bar's About, Hide and Quit items name the app by launch.json `name`. Everything
else is as a run with no flags: no `--timings`, no `--development`, and no update settings.

With or without `updates`, the app id is launch.json `app`, as `--app` gives it on the
command line. It names the directory of the app's stored data,

```
$HOME/Library/Application Support/<app id>/storage
```

beside the update store and by the same `HOME` rule (below): if `HOME` names no directory,
the app has none. `dekto dev` uses `storage-dev` beside it instead
([dev.md](dev.md#the-runner)), so a development run never shares the installed app's data.

With `updates`, the run is the one the `--update-*` flags make
([ota.md](ota.md#running-with-updates)): the bundle argument is the embedded package's
directory, `<Name>.app/Contents/Resources/dekto/package`; the app id is launch.json `app`;
the key and the source are `updates.key` and `updates.source`; and the update store is

```
$HOME/Library/Application Support/<app id>/updates
```

created when missing, as `--update-store`'s is. The embedded package must verify under
that trust, or the runner reports `[fatal] the embedded update package: …` and exits with
status 1 before any window opens. Everything else, the window included, is as without
`updates`.

The store is read from the `HOME` environment variable only, never from the user
database. If `HOME` is not set, is empty, is not UTF-8 or is not an absolute path, the store
counts as unavailable, by the rule for a store that cannot be opened: the embedded package
runs, nothing is recorded or installed this launch, and the reason is on standard error:

```text
[update] the update store is unavailable, so the embedded package runs: HOME is not set
```

(or `HOME is empty`, `HOME is not UTF-8`, `HOME is not an absolute path`).

The store is outside the `.app` because the code signature seals the bundle: a write into
`Contents/` would break it, and `/Applications` may not be writable by the user. Nothing
the runner does writes into `Contents/`, so launch.json, the native launch settings, sits
next to the binary under the same seal, and an update cannot change the key or the source
it is checked against, nor whether the app is a menu-bar-only one. A local process running as
the user can edit the file, but it can edit the binary too, which is the threat the store
already accepts.

### `launch.json`, format 1

```json
{
  "format": 1,
  "app": "com.example.notes",
  "name": "Notes",
  "window": {
    "title": "Notes",
    "width": 1280,
    "height": 860,
    "minWidth": 480,
    "titlebar": "standard"
  },
  "updates": {
    "key": "DXVQdU4IAKXSN+71gmA1dmubPloVhoqUCrKJlYeI47A=",
    "source": "https://updates.example.com/notes"
  }
}
```

| Key                | Type             | Required | Rule                                                                             |
| ------------------ | ---------------- | -------- | -------------------------------------------------------------------------------- |
| `format`           | unsigned integer | yes      | `1`                                                                              |
| `app`              | string           | yes      | the app id rule of `--update-app` (reverse-DNS, lowercase; see [ota.md](ota.md)) |
| `name`             | string           | no       | the app's name as `CFBundleName` holds it, by the name rule (below)              |
| `menuBarApp`       | boolean          | no       | as `--menu-bar-app`: true makes a menu-bar-only app; false and absent do not     |
| `window`           | object           | no       | the main window; each member optional, an absent one keeps the runner's default  |
| `window.title`     | string           | no       | as `--title`                                                                     |
| `window.width`     | number           | no       | as `--width`: finite, positive points                                            |
| `window.height`    | number           | no       | as `--height`                                                                    |
| `window.titlebar`  | string           | no       | as `--titlebar`: `standard`, `transparent` or `transparent:<points>` (28 to 96)  |
| `window.minWidth`  | number           | no       | as `--min-width`: finite, positive points, at most the window's width            |
| `window.minHeight` | number           | no       | as `--min-height`: finite, positive points, at most the window's height          |
| `updates`          | object           | no       | the app has update settings; its members below                                   |
| `updates.key`      | string           | yes      | as `--update-key`: the public key `dekto keygen` printed                         |
| `updates.source`   | string           | no       | as `--update-source`, and a directory must be absolute; absent installs nothing  |

The file is decoded as strictly as an update source's `latest.json`:

- A missing required key, an unknown key or a key given twice in the same object is
  refused, and so is a value of the wrong JSON type. `null` is a wrong type, not an absent
  member.
- `format` is checked before the other keys. A file of a newer format reports itself as
  that, even if it has keys format 1 does not know.
- `updates` is an optional member of format 1, added after the first runner that read
  format 1. That runner refuses a file with `updates` as having an unknown key, so it never
  runs an app that updates as one that does not: a file it cannot read in full fails
  loudly, which is why the format stayed 1.
- `name` names the app in the default menu bar's About, Hide and Quit items. Without it,
  the `<Name>` of the `.app` directory in the executable's path does, as the system reports
  the path. That path can spell the name in another Unicode form than the one written on
  disk: started with `open`, `Café Counter.app` with `é` as one code point (U+00E9) is
  reported with the directory decomposed, `e` + U+0301 (seen on macOS 26), while the menu
  bar's bold title, `CFBundleName`, keeps `é`. The two look alike, but text matching, as
  automation and accessibility searches do, finds only one of them. `dekto package` writes
  `name` as `CFBundleName`, so every item matches the title.
- `name` follows `dekto package`'s name rule: 1 to `MAX_APP_NAME_BYTES` (128) UTF-8 bytes,
  without `/`, `:`, control characters, U+FFFE or U+FFFF, not starting with `.`, and not
  starting or ending with whitespace. The rule's bound on the decomposed form is not
  checked, since that needs Unicode normalisation and the runner only shows the name.
- `name` is an optional member of format 1, added as `updates` was: a runner from before
  it refuses a file with `name` as having an unknown key, so it never runs without it, and
  the format stayed 1. `dekto package` writes `name` for every app but checks only the
  runner's protocol, host interface, native modules and window keys (`--version --json`),
  not whether it reads `name`. An app packaged with a runner built before `name` (an old
  `--runner`, `DEKTO_RUNNER` or own runner crate) therefore packages, and then quits at
  launch with `[fatal] launch.json: the object has an unknown key; …`.
- A width or height is checked by the same function as the `--width` and `--height`
  flags, on the number's JSON text. A value too large for the window's 32-bit points
  becomes infinite and is refused.
- `window.minWidth` and `window.minHeight` are checked as `--min-width` and `--min-height`
  are: by the width rule, then each against the window's size on its axis, the stated one
  or the default 640 × 480. A minimum larger than it is refused, naming both values,
  because the window would open smaller than its own minimum. The window's content cannot
  be made smaller than a minimum; an axis without one keeps the system's own.
- `window.minWidth` and `window.minHeight` are optional members of format 1, added as
  `updates` and `name` were: a runner from before them refuses a file with either as having
  an unknown key, so the format stayed 1. Unlike `name`, `dekto package` checks for them:
  it writes them only for a runner whose `--version --json` lists them under
  `launch.window`, and refuses otherwise (see [What it reads](#what-it-reads)).
- `menuBarApp` is an optional member of format 1 too. A file without it, as every file from
  before the key, is a normal app's. `null`, a string or a number is refused as a wrong type.
  `dekto package` writes it only when it is true, and only for a runner that says it reads
  it.

### Limits

| Constant (`dekto_runner`)   | Value  | Meaning                                                           |
| --------------------------- | ------ | ----------------------------------------------------------------- |
| `LAUNCH_SETTINGS_FORMAT`    | 1      | the only format this runner reads                                 |
| `MAX_LAUNCH_SETTINGS_BYTES` | 16 KiB | the largest `launch.json`; the runner reads at most one byte more |
| `MAX_APP_NAME_BYTES`        | 128    | the longest `name`, in UTF-8 bytes, as `dekto package` bounds it  |

### Errors

If `launch.json` cannot be used, the runner writes one line to stderr and exits with
status 1 before any window opens. The line names the field and never repeats the file's
text:

```text
[fatal] launch.json: window.width: width must be finite positive points
[fatal] launch.json: app: the app id needs two or more dot-separated labels, such as com.example.notes
[fatal] launch.json: name holds "/" or ":"
[fatal] launch.json: name is 132 UTF-8 bytes, more than 128
[fatal] launch.json: the object has an unknown key; format 1 defines format, app, name, menuBarApp, window and updates
[fatal] launch.json: window has an unknown key; format 1 defines title, width, height, titlebar, minWidth and minHeight
[fatal] launch.json: window.minWidth: the minimum width (700 points) is larger than the initial width (640 points); the window would open smaller than its own minimum
[fatal] launch.json: updates has an unknown key; format 1 defines key and source
[fatal] launch.json: updates.key is missing
[fatal] launch.json: updates.key: the update key is not the base64 of 32 bytes
[fatal] launch.json: updates.source must be an absolute directory or an https:// URL
[fatal] launch.json: updates.source is empty; it needs an absolute directory or an https:// URL
[fatal] launch.json: updates.source takes an absolute directory or an https:// URL; no other URL scheme is supported
[fatal] launch.json: updates.source: an update source URL must not name a user
[fatal] launch.json: window.title must be a string
[fatal] launch.json: menuBarApp must be a boolean
[fatal] launch.json: app is missing
[fatal] launch.json: the object has a duplicate key
[fatal] launch.json format 2 was written by a newer dekto; this runner reads format 1
[fatal] launch.json format 0 is not supported; this runner reads format 1
[fatal] launch.json exceeds 16384 bytes
[fatal] launch.json is not UTF-8
[fatal] launch.json is not valid JSON: <the parser's position and reason>
[fatal] launch.json is not a regular file
[fatal] launch.json could not be opened: <the OS error>
```

An error in the bundle itself is reported as for any run, for example `[fatal] bundle is
not UTF-8` or `[fatal] could not read bundle: …`.

Finder discards stderr, so an app started from Finder whose `launch.json` is broken quits
without a message for now. Showing an alert first is an open question.
