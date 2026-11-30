# Packaged apps

A packaged app is a macOS `<Name>.app` bundle that holds the runner, the app's JS bundle and
its launch settings. Finder, the Dock and `open` start it like any other app. `tansy package`
writes it ([Packaging an app](#packaging-an-app)); [How a packaged app starts](#how-a-packaged-app-starts)
describes what the runner reads.

## Packaging an app

Run this in the app's directory:

```sh
tansy package                         # dist/<Name>.app
tansy package --out dist/release      # dist/release/<Name>.app
tansy package --runner <path>         # a runner binary of your own (also TANSY_RUNNER)
tansy package --build 42              # CFBundleVersion 42 instead of the version
```

The command bundles the app for production, the same build `tansy build` makes. It writes
`<Name>.app`, signs it ad hoc, and has `codesign` verify the signature. It runs on macOS
only, because it signs with macOS's `codesign`.

### What it reads

| Where                  | Key                                    | Becomes                                                                                   |
| ---------------------- | -------------------------------------- | ----------------------------------------------------------------------------------------- |
| package.json `"tansy"` | `app`                                  | `CFBundleIdentifier` and launch.json `app`. Required: the app id rule of [ota.md](ota.md) |
| package.json `"tansy"` | `name`                                 | the `.app` name, its executable's name and `CFBundleName`. Defaults to `title`            |
| package.json `"tansy"` | `icon`                                 | `Contents/Resources/AppIcon.icns` and `CFBundleIconFile`; optional                        |
| package.json `"tansy"` | `title`, `width`, `height`, `titlebar` | launch.json `window`, each only when it is set                                            |
| package.json           | `version`                              | `CFBundleShortVersionString`, and `CFBundleVersion` unless `--build` is given             |
| the runner binary      | LC_BUILD_VERSION `minos`               | `LSMinimumSystemVersion` (11.0 today)                                                     |

Rules:

- **Name:** 1 to 128 UTF-8 bytes. It may not hold `/`, `:` or control characters, start
  with `.`, or start or end with whitespace. It must also be well-formed Unicode without
  U+FFFE or U+FFFF, because Info.plist is XML. A title that breaks this rule cannot name the
  app; set `"tansy".name` as well.
- **Version:** one to three dot-separated whole numbers without leading zeros, such as
  `1.2.0`. `1.0.0-beta.1` is refused. `--build` follows the same rule; breaking it is a
  usage error with exit status 2.
- **Icon:** a path relative to the app that ends in `.png` or `.icns`, in any case. An
  absolute path or another extension is a config error for every command; `tansy dev` and
  `tansy build` accept the key and do not read the file. `tansy package` checks the file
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
- **Runner:** found as `tansy dev` finds it: `--runner`, `TANSY_RUNNER`, the
  `tansy-runner-darwin-arm64` package (its hash checked), or in this repository
  `cargo build --release -p tansy-runner`. It must be an arm64 Mach-O executable that states
  macOS in one LC_BUILD_VERSION. A universal binary, another CPU type, or a file that is not
  a Mach-O is refused by name.

### What it writes

```
<out>/<Name>.app/
  Contents/
    Info.plist
    MacOS/<Name>                 the runner binary, written as new bytes, mode 0755
    Resources/AppIcon.icns       only with "tansy".icon
    Resources/tansy/
      launch.json                format 1: format, app, window
      package/
        bundle.js                the production bundle
        assets/...               the files of the app's assets/ directory
```

The bundle and assets follow the update caps of [ota.md](ota.md): the bundle size, each
asset's size, the file count, the total size and the path rule. An asset that breaks a cap
is refused by name. No source map is written. launch.json is at most 16 KiB, which is
`MAX_LAUNCH_SETTINGS_BYTES`; a title that would make it larger is refused.

Info.plist has these keys: `CFBundleIdentifier`, `CFBundleName`, `CFBundleDisplayName`,
`CFBundleExecutable` (the last three are the name), `CFBundlePackageType` `APPL`,
`CFBundleInfoDictionaryVersion` `6.0`, `CFBundleShortVersionString`, `CFBundleVersion`,
`LSMinimumSystemVersion`, `NSHighResolutionCapable` `true`, and `CFBundleIconFile`
`AppIcon` when the app has an icon.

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

### Where it writes, and what it replaces

- `--out` defaults to `dist` in the app. It must resolve inside the app directory. The
  check resolves symlinks in the nearest existing ancestor, so a symlinked `dist` or
  `--out` that leads out of the app is refused before any work. Missing directories are
  made.
- The app is made in `<out>/.package-<random>/`, then signed and verified there. Only after
  that is it moved to `<out>/<Name>.app`.
- If `<out>/<Name>.app` already exists, it must hold
  `Contents/Resources/tansy/launch.json`, the file that marks an app `tansy package` wrote.
  Otherwise the command refuses with "remove it yourself or pass another --out". A marked
  app is replaced as a whole: the old one is moved into the staging directory, the new one
  into place, and then the staging directory is deleted.
- If any step fails, the old app stays as it was and the staging directory is removed. In
  one case the staging directory is kept: the new app could not be moved into place, and
  the old app could not be moved back. The message then says where the old app is.

### Signing

The app is signed ad hoc with `codesign --force --sign - <app>`, then checked with
`codesign --verify --strict <app>`. An ad-hoc signed app runs on this Mac. A copy
downloaded onto another Mac gets a quarantine attribute, and Gatekeeper then blocks it
until the user allows it in System Settings. Ad hoc means "runs on your Mac", not "ready to
hand out"; Developer ID signing and notarization are separate, later steps.

### Not yet

The `updates` key and the `--embed`, `--sign` and `--zip` flags do not exist yet. Each is
refused as unknown: `"tansy".updates` is not a known key, and `--sign` is an unknown
option.

## How a packaged app starts

Finder, the Dock and `open` start an app's executable with no arguments. The runner then
looks for launch settings inside its own bundle instead of printing its usage.

### When the runner reads `launch.json`

All three must hold:

1. The runner was given no arguments.
2. Its executable is `<Name>.app/Contents/MacOS/<file>`. `<Name>` must be UTF-8 and not
   blank. This is the same rule that names the app in the default menu bar.
3. `<Name>.app/Contents/Resources/tansy/launch.json` exists. The runner does not follow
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

The runner runs `<Name>.app/Contents/Resources/tansy/package/bundle.js`. Its images come
from `package/assets/`, as for any bundle. The window takes its title, size and titlebar
from `launch.json`. Everything else is as a run with no flags: no `--timings`, no
`--development`, and no update settings.

### `launch.json`, format 1

```json
{
  "format": 1,
  "app": "com.example.notes",
  "window": {
    "title": "Notes",
    "width": 1280,
    "height": 860,
    "titlebar": "standard"
  }
}
```

| Key               | Type             | Required | Rule                                                                             |
| ----------------- | ---------------- | -------- | -------------------------------------------------------------------------------- |
| `format`          | unsigned integer | yes      | `1`                                                                              |
| `app`             | string           | yes      | the app id rule of `--update-app` (reverse-DNS, lowercase; see [ota.md](ota.md)) |
| `window`          | object           | no       | each member optional; an absent one keeps the runner's default                   |
| `window.title`    | string           | no       | as `--title`                                                                     |
| `window.width`    | number           | no       | as `--width`: finite, positive points                                            |
| `window.height`   | number           | no       | as `--height`                                                                    |
| `window.titlebar` | string           | no       | as `--titlebar`: `standard`, `transparent` or `transparent:<points>` (28 to 96)  |

The file is decoded as strictly as an update source's `latest.json`:

- A missing required key, an unknown key or a key given twice in the same object is
  refused, and so is a value of the wrong JSON type. `null` is a wrong type, not an absent
  member.
- `format` is checked before the other keys. A file of a newer format reports itself as
  that, even if it has keys format 1 does not know.
- `updates` is not part of format 1 yet, so a file that has it is refused as having an
  unknown key.
- A width or height is checked by the same function as the `--width` and `--height`
  flags, on the number's JSON text. A value too large for the window's 32-bit points
  becomes infinite and is refused.

### Limits

| Constant (`tansy_runner`)   | Value  | Meaning                                                           |
| --------------------------- | ------ | ----------------------------------------------------------------- |
| `LAUNCH_SETTINGS_FORMAT`    | 1      | the only format this runner reads                                 |
| `MAX_LAUNCH_SETTINGS_BYTES` | 16 KiB | the largest `launch.json`; the runner reads at most one byte more |

### Errors

If `launch.json` cannot be used, the runner writes one line to stderr and exits with
status 1 before any window opens. The line names the field and never repeats the file's
text:

```text
[fatal] launch.json: window.width: width must be finite positive points
[fatal] launch.json: app: the app id needs two or more dot-separated labels, such as com.example.notes
[fatal] launch.json: the object has an unknown key; format 1 defines format, app and window
[fatal] launch.json: window has an unknown key; format 1 defines title, width, height and titlebar
[fatal] launch.json: window.title must be a string
[fatal] launch.json: app is missing
[fatal] launch.json: the object has a duplicate key
[fatal] launch.json format 2 was written by a newer tansy; this runner reads format 1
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
