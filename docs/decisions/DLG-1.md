# DLG-1: Picked files are handles with rights, in the table drops already use

## Context

Apps want to open and save files through the system's open and save panels. Until now a
bundle could name a file only through a drop: native gave JS the basename and an opaque
handle, and only `Image source={{ dropped }}` could use the handle. There was no file
reader, and a path reached JS only under the native `reveal_dropped_paths` grant, which
no runner sets.

A path tells a bundle the account's short name and the folder layout, and an over-the-air
bundle could send it anywhere with `fetch` (AGENTS.md invariant 6: a bundle is untrusted).
Picking is a deliberate choice by the person, but it does not change that.

## Decision

- **Handles, not paths.** An open pick, a save target and a folder listing's entry each
  come back as a handle and a name, as a dropped file does. `path` is null unless the
  packager grants `reveal_picked_paths` (`HostApiPolicy`, default false). In this version
  no runner can set any `HostApiPolicy` grant, so every app gets null; a route for grants
  from `launch.json` is a later stage. `HostApiPolicy::file_dialogs` (default true) refuses
  every dialog `permission_denied` when false.
- **One handle space per session, shared with drops.** dekto-gpui's dropped-file table
  moved to dekto-core as `dekto_core::files::Grants`, pure data with no filesystem I/O.
  Drops, picks, save targets and listings draw handles from one counter, so
  `Image source={{ dropped: handle }}` shows any file handle with no wire change, and the
  runner's file worker and dekto-gpui's image workers share one `SharedGrants` without
  either naming the other. The rules drops had stay for every kind:
  - a handle is never reused, even after its group is evicted, and once the u32 space is
    spent nothing more is admitted;
  - at most `MAX_FILE_HANDLES` (4,096, the old `MAX_DROP_HANDLES`) handles are live; past
    that, whole groups (one drop, one pick, one save target, one listing) are evicted,
    oldest first;
  - admission takes a prefix: the first entry with a bad name or path, or past the
    group's count or byte cap, ends it;
  - handles live as long as their session. A reload, an applied update or any session
    replacement starts an empty table.
- **Rights per origin.** Each handle carries the rights its origin gives:

  | Where it came from | Rights                                                     |
  | ------------------ | ---------------------------------------------------------- |
  | Dropped file       | read                                                       |
  | Open panel, file   | read, and write when the request said `writable: true`     |
  | Open panel, folder | list; its entries inherit write when it was writable       |
  | Listed entry       | as an open pick of its kind, with the folder's writability |
  | Save panel         | write; read too once a write to it succeeded               |

  A call the handle's rights do not allow rejects `permission_denied`. Asking a folder to
  read or write, or a file to list, rejects `not_a_file`. An unknown or evicted handle
  rejects `not_found`. An `Image` needs the read right: a handle without it fails
  `denied`, and that failure is never cached, so a save target shows once it is written.
- **A small Files API on handles.** Without a reader a pick is useless, so the batch adds
  `Files.readText`, `readBytes`, `writeText`, `writeBytes` and `list` (one level). Reads
  and writes are capped at 16 MiB (`MAX_FILE_READ_BYTES`, `MAX_FILE_WRITE_BYTES`), at most
  8 calls are in flight per session (`MAX_FILE_CALLS`), a listing admits at most 1,024
  entries (`MAX_LIST_ENTRIES`), and the I/O runs on a runner worker thread, never on the
  JS or main thread (invariant 1). Dropped files become readable through it, read only,
  under the existing `file_drops` grant.
- **Atomic replace.** A write creates a temporary sibling, writes and syncs it, renames
  it over the name and syncs the folder. A failed write leaves the old file and no
  temporary. The file gets a new inode: hard links to it split and extended attributes
  and ACLs are lost; permission bits are copied. A write never follows the file's own
  name, so an existing symlink there rejects `not_a_file` instead of being replaced. This
  holds for every write handle, a writable open pick as well as a save target: once a
  save target has been written, `Grants` cannot tell it from a writable pick, so the
  runner applies one rule. A picked symlink therefore reads (a read follows it to its
  target) but does not write.
- **Three new error codes** on `HostApiError`: `not_found`, `not_a_file` and `io_failed`
  (any other OS error; the message names the error kind, never the path).
- **Versions.** The dialogs and files add `__dekto` members, so the host interface moves
  8 → 9, one bump shared by the whole second feature batch (dialogs, notifications and
  the menu-bar icon) while no release falls between them. The wire protocol does not
  change: no op, event or batch changes, and the image source already carries a handle.
- **Not in this version:** a starting folder, access that outlives the session (bookmarks,
  "Open Recent"), free-standing panels, accessory views, named filter groups, a stat
  call, writes to dropped files, native modules reading handles, streamed reads, and a
  neutral spelling of the image source key.

## Why

Handles keep drops and picks under one rule: names and handles by default, paths only
under a native grant a bundle can never give itself. One table means one eviction rule,
one counter and one lock, and a handle from any origin works wherever a handle is taken.
Keeping the table in dekto-core, with no I/O, lets the runner's worker and dekto-gpui's
image workers share it while dekto-core still knows nothing of GPUI or the engine
(invariants 3 to 5).

Rights make the residual risk small and visible. A hostile bundle can read only files the
person dropped, picked or that sit in a folder they picked, and can write only a save
target the person confirmed or a pick the bundle asked to be writable. Write is off by
default so the common app never holds a right it does not use. A save target reads only
after a write so that "save, then read back" works without reading a file the person only
named.

Atomic replace is what document editors do and what `dekto-storage` does for its own
file; a half-written document is worse than a lost hard link.

## Consequences

- `dekto_core::MAX_DROP_HANDLES` is an alias of `dekto_core::files::MAX_FILE_HANDLES`,
  kept for the drop docs; the TypeScript pin of `protocol.ts`'s `MAX_DROP_HANDLES` reads
  `MAX_FILE_HANDLES`.
- dekto-gpui's drop path keeps the GPUI drop position and the `drop_files` payload; it
  asks `Grants::admit_drop` for the entries.
- A hostile bundle that a person opened a file with, writable, can overwrite that file;
  the same bundle could ask them to save over it. This is the stage's main residual risk.
- Units: dlg-1 (this record, dekto-core's `files` module, dekto-gpui on `Grants`), dlg-2
  (atomic replace in dekto-fs), dlg-3 (the `dialog` member, host 9), dlg-4 and dlg-4b
  (the dialog controller and its plumbing), dlg-5 (AppKit panels), dlg-6 (secondary
  windows), dlg-7 (the `files` member and the runner's worker), dlg-8 (folders), dlg-9
  (TypeScript facades), dlg-10 (docs), dlg-11 (gallery).
