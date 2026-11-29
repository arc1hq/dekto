# Over-the-air update packages

An app's UI and logic ship as a JS bundle, so a new bundle can reach installed apps without
a new runner binary. This file is the format of an update package and how the
`tansy-updates` crate verifies one. Fetching, storing, choosing and rolling back packages
are built on top of it and are not described here yet.

## Where trust comes from

What a package must match (the app id, the Ed25519 public key, the protocol version and the
host interface version) is a `tansy_updates::Trust` built from the native launch settings,
never from a bundle. A bundle that could choose its own key or source could pin itself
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
  "protocol": 54,
  "hostInterface": 3,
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
| `format`        | `1`. Checked before anything else, so a newer format reports itself.        |
| `app`           | A string equal to the trusted app id, byte for byte.                        |
| `sequence`      | An unsigned 64-bit integer chosen by the publisher, strictly increasing.    |
| `protocol`      | Equal to the runner's protocol version (`PROTOCOL_VERSION`), at most `u32`. |
| `hostInterface` | Equal to the runner's host interface version, at most `u32`.                |
| `bundle`        | An entry whose `path` is exactly `bundle.js`.                               |
| `files`         | An array of entries, every `path` under `assets/`; may be empty.            |

An entry is `{ "path": string, "bytes": integer, "sha256": string }`: the package-relative
path, the exact size and the sha256 of exactly those bytes as 64 lowercase hex digits.

Decoding is strict, like the wire: an unknown key, a missing key, a duplicate key at any
level, a value of the wrong JSON type, a number with a sign, fraction or exponent, or one
out of its range is rejected with an error that names the field (`files[3].sha256`). The
error never echoes manifest text. Duplicate keys are found by parsing into a tree that
keeps every object entry; `serde_json::Value` would silently keep only the last.

A JSON number above 2^53 loses precision in JavaScript. The publishing tools should keep
`sequence` below that even though the verifier reads the full `u64` range.

## Paths

Every path, in the manifest and in an update source's `latest.json`, obeys one rule
(`tansy_updates::validate_relative_path`): one or more `/`-separated segments of ASCII
letters, digits, `.`, `_`, `-`, `@` and `+` (so `logo@2x.png` works), none empty, `.` or
`..`. So there is no absolute path, no traversal, no backslash, no drive prefix and no
character a filesystem might normalise. An asset whose name has any other character (a
space, a non-ASCII letter) cannot ship in an update; `tansy build` reports it.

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
| `MAX_BUNDLE_BYTES`   | 32 MiB  | Equals `tansy_runner::MAX_BUNDLE_BYTES`.                        |
| `MAX_ASSET_BYTES`    | 8 MiB   | Equals `tansy_assets::MAX_ENCODED_BYTES`, pinned by a test.     |
| `MAX_TOTAL_BYTES`    | 256 MiB | The bundle and every file together, from the declared sizes.    |

Every entry costs about 100 manifest bytes, so the manifest cap leaves room for `MAX_FILES`
entries of ordinary path length. `tansy-updates` does not depend on
`tansy-runner`, so the bundle cap is a second constant; the runner asserts that the two are
equal when it starts using this crate.

## Verification order

`VerifiedPackage::verify(directory, trust)` checks a package in place:

1. Open the package directory (a FIFO or file there is refused without blocking).
2. Read `manifest.json` and `manifest.sig`, each within its cap.
3. Verify the signature over the exact manifest bytes with ed25519-dalek's
   `VerifyingKey::verify_strict`, which also rejects a non-canonical `S`, a small-order
   `R` and a small-order key. Nothing in the manifest is parsed before this succeeds.
4. Decode the manifest (every rule above, the total size from the declared sizes).
5. Check `app`, `protocol` and `hostInterface` against the trust.
6. For the bundle and then each file in manifest order: open it relative to the package
   directory one segment at a time, never following a symlink (inside or outside the
   package) and refusing a directory, FIFO or other non-regular file; stream it through a
   `VerifyingReader`, which reads at most one byte past the declared size, so a growing
   or lying file cannot make it read more; then compare the size and the sha256.

The first failure is returned. A public key is refused when it is not a curve point or has
small order. The same `VerifyingReader` hashes while copying, so copying a package into a
store verifies it in the same pass.

## What this does not check

- **The sequence floor.** The manifest's `sequence` is exposed; refusing an old or replayed
  sequence belongs to the store, which knows the highest sequence it accepted.
- **Files the manifest does not list.** They are ignored in place; a copy into the store
  copies only listed files.
- **The bundle's contents.** UTF-8 and the script itself are checked when the runner loads
  it, as for any bundle.
- **Later changes on disk.** A package verified in place can change afterwards; reads
  through `VerifiedPackage::directory` with a `VerifyingReader` re-check the bytes they
  return, a path-based read does not.
