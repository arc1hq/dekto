//! Native file drops: the `drop_files` event's payload, its caps and the session
//! handles that name dropped files.
#[cfg(feature = "serde")]
use super::wire;

/// Invalid native drag-and-drop event payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DragDropError {
    /// A file field, count, total or combined byte budget is invalid.
    #[error("invalid file-drop payload")]
    DropPayload,
    /// Reorder indices must differ and remain below the logical row limit.
    #[error("invalid reorder indices")]
    ReorderIndices,
}

/// Maximum entries retained in a single drop event.
pub const MAX_DROP_FILES: usize = 256;
/// Maximum UTF-8 bytes of a dropped basename.
pub const MAX_DROP_NAME_BYTES: usize = 1024;
/// Maximum UTF-8 bytes of a revealed absolute path.
pub const MAX_DROP_PATH_BYTES: usize = 4096;
/// Maximum combined basename and path bytes per event.
pub const MAX_DROP_BYTES: usize = 256 * 1024;
/// Maximum live native file handles per session: the drop docs' name for
/// [`crate::files::MAX_FILE_HANDLES`], which drops now share with picks and listings and
/// which a compile-time assertion keeps equal.
pub const MAX_DROP_HANDLES: usize = 4096;

/// Nonzero opaque dropped-file identity, distinct from node and request identities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct DroppedFileHandle(std::num::NonZeroU32);

impl DroppedFileHandle {
    /// Constructs a session handle; zero is never a valid identity.
    #[must_use]
    pub const fn new(value: u32) -> Option<Self> {
        match std::num::NonZeroU32::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    /// Returns the exact nonzero wire identity.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0.get()
    }
}

/// One native file entry. Paths are absent unless the packager grants disclosure.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "wire::MapOnly<wire::DroppedFileWire>")
)]
pub struct DroppedFile {
    /// UTF-8 basename, never a path.
    pub name: String,
    /// Nonzero opaque session handle.
    pub handle: DroppedFileHandle,
    /// Granted absolute path, or explicit null.
    #[cfg_attr(feature = "serde", serde(deserialize_with = "wire::required_path"))]
    pub path: Option<String>,
}

/// Bounded file-drop gesture; native construction must honor the same caps.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "wire::MapOnly<wire::DropFilesWire>")
)]
pub struct DropFiles {
    /// Horizontal window coordinate.
    pub x: crate::Finite,
    /// Vertical window coordinate.
    pub y: crate::Finite,
    /// Files admitted in pasteboard order.
    pub files: Vec<DroppedFile>,
    /// Number offered before caps were applied.
    pub total: u32,
}

// Finite coordinates and owned strings have reflexive equality.
impl Eq for DropFiles {}

impl DropFiles {
    /// Whether all payload bounds and basename/path invariants hold.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.files.len() <= MAX_DROP_FILES
            && usize::try_from(self.total).is_ok_and(|total| total >= self.files.len())
            && self.files.iter().all(|file| {
                !file.name.is_empty()
                    && file.name.len() <= MAX_DROP_NAME_BYTES
                    && !file.name.contains(['/', '\0'])
                    && file.path.as_ref().is_none_or(|path| {
                        path.starts_with('/')
                            && path.len() <= MAX_DROP_PATH_BYTES
                            && !path.contains('\0')
                    })
            })
            && self.payload_bytes() <= MAX_DROP_BYTES
    }

    /// Combined basename and path bytes charged to transport budgets.
    #[must_use]
    pub fn payload_bytes(&self) -> usize {
        self.files.iter().fold(0_usize, |bytes, file| {
            bytes
                .saturating_add(file.name.len())
                .saturating_add(file.path.as_ref().map_or(0, String::len))
        })
    }
}
