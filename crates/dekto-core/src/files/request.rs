//! Dialog and file service requests and results, and their pure validation.

use super::{
    EntryKind, FileHandle, MAX_DIALOG_LABEL_BYTES, MAX_DIALOG_MESSAGE_BYTES, MAX_DIALOG_NAME_BYTES,
    MAX_DIALOG_TYPE_BYTES, MAX_DIALOG_TYPES, MAX_FILE_READ_BYTES, MAX_FILE_WRITE_BYTES,
    MAX_LIST_ENTRIES, MAX_PICK_BYTES, MAX_PICKED_FILES, Right,
};
use crate::{FIRST_NODE_ID, HostApiError, HostApiReplyError, NodeId};
use std::path::PathBuf;

/// Native-generated session identity, distinct from every other request family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialogRequestId(u64);

impl DialogRequestId {
    /// First identity in a fresh session.
    pub const FIRST: Self = Self(1);

    /// Advances without wrapping; exhaustion refuses further admission.
    #[must_use]
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// What an open dialog lets the person choose. Choosing nothing is not representable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choose {
    /// Files only (the default).
    Files,
    /// Folders only.
    Folders,
    /// Files and folders.
    FilesAndFolders,
}

impl Choose {
    /// The choice for the request's `files` and `folders` flags; `None` when both are
    /// false.
    #[must_use]
    pub const fn new(files: bool, folders: bool) -> Option<Self> {
        match (files, folders) {
            (true, false) => Some(Self::Files),
            (false, true) => Some(Self::Folders),
            (true, true) => Some(Self::FilesAndFolders),
            (false, false) => None,
        }
    }

    /// Whether files can be chosen.
    #[must_use]
    pub const fn files(self) -> bool {
        matches!(self, Self::Files | Self::FilesAndFolders)
    }

    /// Whether folders can be chosen.
    #[must_use]
    pub const fn folders(self) -> bool {
        matches!(self, Self::Folders | Self::FilesAndFolders)
    }
}

/// An open dialog's options, as the app gave them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenDialog {
    /// Files, folders or both.
    pub choose: Choose,
    /// Whether more than one entry may be picked.
    pub multiple: bool,
    /// File extensions without the dot; empty allows any file.
    pub types: Vec<String>,
    /// Text above the file list.
    pub message: Option<String>,
    /// The default button's label.
    pub button_label: Option<String>,
    /// Whether the picks may also be written.
    pub writable: bool,
}

/// A save dialog's options, as the app gave them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveDialog {
    /// The name filled into the name field.
    pub default_name: Option<String>,
    /// Extensions the saved name may have; the panel adds the first to a bare name.
    pub types: Vec<String>,
    /// Text above the name field.
    pub message: Option<String>,
    /// The default button's label.
    pub button_label: Option<String>,
}

/// Which panel a dialog request shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogKind {
    /// The open panel.
    Open(OpenDialog),
    /// The save panel.
    Save(SaveDialog),
}

/// One dialog request from JS, without a native routing identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogRequest {
    /// The window root the panel is a sheet on; native checks that it is open.
    pub root: NodeId,
    /// Open or save, with its options.
    pub kind: DialogKind,
}

impl DialogRequest {
    /// Checks every option's cap and character rule before native work. Checks no
    /// window: whether `root` is open is native's question.
    ///
    /// # Errors
    /// `InvalidRoot` for a root at or above `FIRST_NODE_ID`; `TooLarge` for more than
    /// [`MAX_DIALOG_TYPES`] types or a string over its cap; `InvalidArgument` for a type
    /// that is not `[A-Za-z0-9][A-Za-z0-9_+-]*`, a message holding NUL, a button label
    /// that is empty or holds CR, LF or NUL, or a default name that is empty, starts
    /// with `.` or holds `/` or NUL.
    pub fn validate(&self) -> Result<(), HostApiError> {
        if self.root.get() >= FIRST_NODE_ID {
            return Err(HostApiError::InvalidRoot);
        }
        let (types, message, button_label) = match &self.kind {
            DialogKind::Open(open) => (&open.types, &open.message, &open.button_label),
            DialogKind::Save(save) => {
                if let Some(name) = &save.default_name {
                    validate_default_name(name)?;
                }
                (&save.types, &save.message, &save.button_label)
            }
        };
        validate_types(types)?;
        if let Some(message) = message {
            validate_message(message)?;
        }
        if let Some(label) = button_label {
            validate_button_label(label)?;
        }
        Ok(())
    }
}

/// Checks a dialog's `types` list.
///
/// # Errors
/// `TooLarge` for more than [`MAX_DIALOG_TYPES`] entries or one over
/// [`MAX_DIALOG_TYPE_BYTES`]; `InvalidArgument` for one that is empty or not
/// `[A-Za-z0-9][A-Za-z0-9_+-]*` (a leading dot, a slash or a second dot included).
pub fn validate_types(types: &[String]) -> Result<(), HostApiError> {
    if types.len() > MAX_DIALOG_TYPES {
        return Err(HostApiError::TooLarge);
    }
    for extension in types {
        if extension.len() > MAX_DIALOG_TYPE_BYTES {
            return Err(HostApiError::TooLarge);
        }
        let mut bytes = extension.bytes();
        let starts = bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric());
        if !starts
            || !bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'+' | b'-'))
        {
            return Err(HostApiError::InvalidArgument);
        }
    }
    Ok(())
}

/// Checks a dialog's message.
///
/// # Errors
/// `TooLarge` over [`MAX_DIALOG_MESSAGE_BYTES`]; `InvalidArgument` when it holds NUL,
/// which native display strings cannot carry.
pub fn validate_message(message: &str) -> Result<(), HostApiError> {
    if message.len() > MAX_DIALOG_MESSAGE_BYTES {
        return Err(HostApiError::TooLarge);
    }
    if message.contains('\0') {
        return Err(HostApiError::InvalidArgument);
    }
    Ok(())
}

/// Checks a dialog's button label, by the alert's button rules.
///
/// # Errors
/// `TooLarge` over [`MAX_DIALOG_LABEL_BYTES`]; `InvalidArgument` when it is empty or
/// holds CR, LF or NUL.
pub fn validate_button_label(label: &str) -> Result<(), HostApiError> {
    if label.len() > MAX_DIALOG_LABEL_BYTES {
        return Err(HostApiError::TooLarge);
    }
    if label.is_empty() || label.contains(['\r', '\n', '\0']) {
        return Err(HostApiError::InvalidArgument);
    }
    Ok(())
}

/// Checks a save dialog's default name: one visible file name, never a path.
///
/// # Errors
/// `TooLarge` over [`MAX_DIALOG_NAME_BYTES`]; `InvalidArgument` when it is empty, starts
/// with `.` (a hidden file) or holds `/` or NUL.
pub fn validate_default_name(name: &str) -> Result<(), HostApiError> {
    if name.len() > MAX_DIALOG_NAME_BYTES {
        return Err(HostApiError::TooLarge);
    }
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\0']) {
        return Err(HostApiError::InvalidArgument);
    }
    Ok(())
}

/// One entry a panel returned or a listing found, before admission. `Debug` shows the
/// path's byte length only, never the path.
#[derive(Clone, PartialEq, Eq)]
pub struct PickedEntry {
    /// The absolute path, native authority only.
    pub path: PathBuf,
    /// File or folder.
    pub kind: EntryKind,
}

impl std::fmt::Debug for PickedEntry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PickedEntry")
            .field("path_bytes", &self.path.as_os_str().len())
            .field("kind", &self.kind)
            .finish()
    }
}

/// One admitted open pick or listing entry, as JS sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickedFile {
    /// Opaque session handle.
    pub handle: FileHandle,
    /// The basename; invalid UTF-8 in it shows as U+FFFD.
    pub name: String,
    /// File or folder.
    pub kind: EntryKind,
    /// The absolute path, only under the `reveal_picked_paths` grant.
    pub path: Option<String>,
}

/// An admitted save target, as JS sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveTarget {
    /// Opaque session handle, write only until a write to it succeeds.
    pub handle: FileHandle,
    /// The basename; invalid UTF-8 in it shows as U+FFFD.
    pub name: String,
    /// The absolute path, only under the `reveal_picked_paths` grant.
    pub path: Option<String>,
}

/// A dialog's successful completion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogResult {
    /// The admitted picks, in the panel's order.
    Opened(Vec<PickedFile>),
    /// Where to save; nothing has been written.
    Saved(SaveTarget),
    /// The person cancelled, or native ended the panel.
    Cancelled,
}

impl DialogResult {
    /// Checks the completion against the request it answers.
    ///
    /// # Errors
    /// `Kind` when an open result answers a save request or the reverse; `TooLarge` for
    /// more picks than the request allows ([`MAX_PICKED_FILES`], or one without
    /// `multiple`) or picks over [`MAX_PICK_BYTES`].
    pub fn validate(&self, kind: &DialogKind) -> Result<(), HostApiReplyError> {
        match (self, kind) {
            (Self::Opened(picks), DialogKind::Open(open)) => {
                let most = if open.multiple { MAX_PICKED_FILES } else { 1 };
                if picks.len() > most || picked_bytes(picks) > MAX_PICK_BYTES {
                    return Err(HostApiReplyError::TooLarge);
                }
                Ok(())
            }
            (Self::Saved(_), DialogKind::Save(_)) | (Self::Cancelled, _) => Ok(()),
            _ => Err(HostApiReplyError::Kind),
        }
    }
}

fn picked_bytes(picks: &[PickedFile]) -> usize {
    picks.iter().fold(0_usize, |bytes, pick| {
        bytes
            .saturating_add(pick.name.len())
            .saturating_add(pick.path.as_ref().map_or(0, String::len))
    })
}

/// One file operation on a handle. `Debug` shows a write's byte length only, never its
/// contents.
#[derive(Clone, PartialEq, Eq)]
pub enum FileOperation {
    /// Read the whole file as strict UTF-8.
    ReadText,
    /// Read the whole file's bytes.
    ReadBytes,
    /// Replace the whole file with this text.
    WriteText(String),
    /// Replace the whole file with these bytes.
    WriteBytes(Vec<u8>),
    /// List a folder's entries, one level.
    List,
}

impl FileOperation {
    /// The right the handle must carry.
    #[must_use]
    pub const fn right(&self) -> Right {
        match self {
            Self::ReadText | Self::ReadBytes => Right::Read,
            Self::WriteText(_) | Self::WriteBytes(_) => Right::Write,
            Self::List => Right::List,
        }
    }
}

impl std::fmt::Debug for FileOperation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ReadText => formatter.write_str("ReadText"),
            Self::ReadBytes => formatter.write_str("ReadBytes"),
            Self::WriteText(text) => formatter
                .debug_struct("WriteText")
                .field("bytes", &text.len())
                .finish(),
            Self::WriteBytes(bytes) => formatter
                .debug_struct("WriteBytes")
                .field("bytes", &bytes.len())
                .finish(),
            Self::List => formatter.write_str("List"),
        }
    }
}

/// One file request from JS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRequest {
    /// The file or folder to use.
    pub handle: FileHandle,
    /// What to do with it.
    pub operation: FileOperation,
}

impl FileRequest {
    /// Checks the request's size before it is queued. Checks no right: the handle
    /// table answers that on the worker.
    ///
    /// # Errors
    /// `TooLarge` for a write over [`MAX_FILE_WRITE_BYTES`].
    pub fn validate(&self) -> Result<(), HostApiError> {
        let bytes = match &self.operation {
            FileOperation::WriteText(text) => text.len(),
            FileOperation::WriteBytes(bytes) => bytes.len(),
            FileOperation::ReadText | FileOperation::ReadBytes | FileOperation::List => 0,
        };
        if bytes > MAX_FILE_WRITE_BYTES {
            return Err(HostApiError::TooLarge);
        }
        Ok(())
    }
}

/// A file call's successful completion. `Debug` shows lengths only, never contents.
#[derive(Clone, PartialEq, Eq)]
pub enum FileResult {
    /// The whole file, strict UTF-8.
    Text(String),
    /// The whole file's bytes.
    Bytes(Vec<u8>),
    /// The file was replaced.
    Written,
    /// A folder's admitted entries, sorted by name.
    Listing {
        /// At most [`MAX_LIST_ENTRIES`] admitted entries.
        entries: Vec<PickedFile>,
        /// Every regular file and folder the listing found, admitted or not.
        total: u32,
    },
}

impl std::fmt::Debug for FileResult {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => formatter
                .debug_struct("Text")
                .field("bytes", &text.len())
                .finish(),
            Self::Bytes(bytes) => formatter
                .debug_struct("Bytes")
                .field("bytes", &bytes.len())
                .finish(),
            Self::Written => formatter.write_str("Written"),
            Self::Listing { entries, total } => formatter
                .debug_struct("Listing")
                .field("entries", &entries.len())
                .field("total", total)
                .finish(),
        }
    }
}

impl FileResult {
    /// Checks the completion against the operation it answers.
    ///
    /// # Errors
    /// `Kind` when the result's shape differs from the operation's; `TooLarge` for a
    /// read over [`MAX_FILE_READ_BYTES`], or a listing over [`MAX_LIST_ENTRIES`] or
    /// [`MAX_PICK_BYTES`] or whose `total` counts fewer than its entries.
    pub fn validate(&self, operation: &FileOperation) -> Result<(), HostApiReplyError> {
        let fits = match (self, operation) {
            (Self::Text(text), FileOperation::ReadText) => text.len() <= MAX_FILE_READ_BYTES,
            (Self::Bytes(bytes), FileOperation::ReadBytes) => bytes.len() <= MAX_FILE_READ_BYTES,
            (Self::Written, FileOperation::WriteText(_) | FileOperation::WriteBytes(_)) => true,
            (Self::Listing { entries, total }, FileOperation::List) => {
                entries.len() <= MAX_LIST_ENTRIES
                    && picked_bytes(entries) <= MAX_PICK_BYTES
                    && usize::try_from(*total).is_ok_and(|total| total >= entries.len())
            }
            _ => return Err(HostApiReplyError::Kind),
        };
        if fits {
            Ok(())
        } else {
            Err(HostApiReplyError::TooLarge)
        }
    }
}
