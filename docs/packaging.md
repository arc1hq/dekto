# Packaged apps

A packaged app is a macOS `<Name>.app` bundle that holds the runner, the app's JS bundle and
its launch settings. Finder, the Dock and `open` start it like any other app. The command that
writes such a bundle is not built yet; this page describes what the runner reads.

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
