//! Native file authority for one session (DLG-1): the handle table that file drops, the
//! open and save dialogs and folder listings share, the right each handle carries, the
//! dialog and file service requests and results, and their limits. Pure data: nothing
//! here touches the filesystem, so a lock on the table is never held across I/O.

mod grants;
mod request;

pub use grants::*;
pub use request::*;

/// One handle space for every file a session's JS can name: dropped, picked, saved to or
/// listed. It is the wire's dropped-file handle, so `Image source={{ dropped }}` takes any
/// of them.
pub use crate::DroppedFileHandle as FileHandle;

/// Maximum UTF-8 bytes of a dialog's message, as for an alert's title.
pub const MAX_DIALOG_MESSAGE_BYTES: usize = 4096;

/// Maximum UTF-8 bytes of a dialog's button label, as for an alert's button.
pub const MAX_DIALOG_LABEL_BYTES: usize = 256;

/// Maximum UTF-8 bytes of a save dialog's default name: one APFS file name.
pub const MAX_DIALOG_NAME_BYTES: usize = 255;

/// Maximum file extensions in one dialog's `types`.
pub const MAX_DIALOG_TYPES: usize = 64;

/// Maximum ASCII bytes of one file extension in `types`.
pub const MAX_DIALOG_TYPE_BYTES: usize = 32;

/// Maximum files one open dialog result admits, as for one drop.
pub const MAX_PICKED_FILES: usize = 256;

/// Maximum combined name and revealed path bytes of one pick or listing result, as for
/// one drop.
pub const MAX_PICK_BYTES: usize = 262_144;

/// Maximum live file handles per session, shared by drops, picks, save targets and
/// listings. Past it, whole groups are evicted oldest first.
pub const MAX_FILE_HANDLES: usize = 4096;

/// Maximum bytes one file read returns, as for a fetch response or a module result.
pub const MAX_FILE_READ_BYTES: usize = 16 * 1024 * 1024;

/// Maximum bytes one file write takes, as for a fetch request body.
pub const MAX_FILE_WRITE_BYTES: usize = 16 * 1024 * 1024;

/// Maximum file calls in flight per session, from admission until JS takes the reply.
pub const MAX_FILE_CALLS: usize = 8;

/// Maximum entries one folder listing admits; `total` still counts the rest.
pub const MAX_LIST_ENTRIES: usize = 1024;

// The drop docs and the TypeScript pin keep the old name; it must stay the same number.
const _: () = assert!(crate::MAX_DROP_HANDLES == MAX_FILE_HANDLES);

/// One thing a handle may let the app do with its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Right {
    /// Read the file's bytes. Dropped files, open picks and listed files have it; a save
    /// target gains it after a write to it succeeded.
    Read,
    /// Replace the file's bytes. Save targets have it, and open picks and listed entries
    /// whose request asked for `writable`.
    Write,
    /// List a picked folder's entries.
    List,
}

/// What the person picked or a listing found, as `AppKit` or the directory reported it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A file; its handle reads (and writes when writable).
    File,
    /// A folder; its handle lists.
    Directory,
}
