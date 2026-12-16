# File drop

`View` and `Pressable` accept `onFileDrop` and `dropStyle`; declaring the callback
accepts files dragged in from other apps. Native resolves the target, applies the
overlay and builds the payload; JS gets one `drop_files` event per drop and no move
events. Session: `dekto_gpui::retained::drag` (`FileDrag`, `file_drag_moved`,
`end_file_drag`). Payload: `dekto_gpui::dropped_files` (`DropPayload::payload`,
`finish_file_drop`). Handles: `dekto_core::files::Grants` (`admit_drop`), the table
drops share with picked files ([DLG-1](../../decisions/DLG-1.md)), which the session
brings as `dekto_gpui::Session::files`. Caps:
`dekto_core::protocol` (`MAX_DROP_*`).

## Session

GPUI turns an AppKit file drag into pointer input (`crates/gpui/src/window.rs:5933-5976`
at the pin): `Entered` stores a GPUI drag holding the `ExternalPaths` and,
like `Pending`, becomes a primary-held `MouseMoveEvent`; `Submit` becomes a primary
`MouseUpEvent`; `Exited` and `Ended` stay `FileDropEvent`. Dekto never starts a GPUI
drag, so `cx.has_active_drag()` means a file drag is over the window.

The first such move starts the session. Hover, the cursor and tooltips turn off, and
any held press (with its native control drag) and reorder drag are cancelled. Moves
then skip hover, menu pointer focus, tooltips and input, slider and selection drags.
Each move resolves the target: the node hover would find (topmost region, so occluders
and dismiss regions hide what is behind), then its nearest shown ancestor-or-self
declaring `drop`. A `drop` declaration gives a View a hit region. Under
`file_drops: false` hover is still suppressed but no target resolves.

`drop_style` applies to the target only, after `style`, `focus_style`,
`hover_style`, `pressed_style`, `inactive_style` and `selected_style`
(`overlay::Activity::drop_target`). A target change restyles at
most the old and new target through the hover path (`restyle_state`). Paint's rehover
re-resolves the target at the still pointer, so a commit that moves, hides or
withdraws it retargets in the same frame.

The session ends on `Exited` or `Ended` (posting nothing), on the drop (the host div's
`on_drop::<ExternalPaths>`, the only way GPUI hands out paths), on the first move
after GPUI drops its drag, on a real press, and on window deactivation or an alert
sheet even if no exit arrives. Mouse-up returns early while GPUI holds a drag, so the
drop completes no press and ends no slider drag. After `Exited`, pointer, hover and
cursor clear until the pointer returns; after `Ended` or a drop, hover resolves at the
retained pointer.

## Payload

The drop listener resolves the submit position before ending the session and posts
one ordered `drop_files` after releasing its surface lease. No target, or
`file_drops` off, posts nothing. The event carries window coordinates, file metadata
and `total`, the offered count including omitted entries.

No filesystem I/O: basenames come from the supplied paths. It admits a prefix within
`MAX_DROP_FILES` (256) entries, `MAX_DROP_NAME_BYTES` (1,024), `MAX_DROP_PATH_BYTES`
(4,096) and `MAX_DROP_BYTES` (256 KiB) combined. The first invalid entry stops the
prefix, including an overlong path while disclosure is off, which bounds retained
authority memory. Paths are null unless the packager grants `reveal_dropped_paths`.

## Handles and images

Each entry carries an opaque handle with the read right. A window session keeps at most
`MAX_FILE_HANDLES` (4,096; `MAX_DROP_HANDLES` is the same number) across drops, picked
files, save targets and folder listings and evicts whole groups, oldest first. Handles
only increase and are never reused; u32 exhaustion stops admission.

The bundle reads a dropped file with `Files.readText` or `Files.readBytes`
([host APIs](../../host-apis.md#files)), read only, under the same `file_drops` grant: the
runner's file worker resolves the handle in the same table, follows a symlink to its
target and reads at most 16 MiB. A drop gives no write or list right, so writing a dropped
file rejects `permission_denied`, and reading or listing a dropped folder `not_a_file`.

`Image` takes `source={{ dropped: file.handle }}`, and the same key takes any file handle:
a pick from an open panel, a save target once written, or a listed entry. The handle
needs the read right: an unknown or evicted one fails `not_found`, one without read fails
`denied`. Only the
background image worker resolves the path: it grants the canonical parent and uses the bounded,
descriptor-relative regular-file PNG/JPEG loader. Unknown or evicted handles report the
sanitized `not_found` error. Cache admission checks membership without resolving, so a
request cannot reuse an evicted handle or cache a failure for an unissued one or for a
handle that may not be read yet. Eviction
keeps already decoded pixels.

## Invariants

- With no drag every hook is one `Option` check; recovery stays out of line.
- A move that keeps the target converts no style, writes no layout, rebuilds no
  paragraph and shapes nothing. GPUI draws a frame per move; Dekto paints it from
  caches. After the session the window draws no further frames.
- `render_timing -- --drag-only` drags over 5,000 sibling drop targets and fails unless
  each move draws one frame, resolves the expected target and restyles two nodes on a
  target change and none otherwise (`Headless::take_restyles`). Tests:
  `tests::file_drag`.

Stage IDs: DND-F2, DND-F3, DND-FIX-N
