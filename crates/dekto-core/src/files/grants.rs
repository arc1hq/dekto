//! The session's file handle table: which path each handle names and what it may do.

use super::{
    EntryKind, FileHandle, MAX_FILE_HANDLES, MAX_LIST_ENTRIES, MAX_PICK_BYTES, MAX_PICKED_FILES,
    PickedEntry, PickedFile, Right, SaveTarget,
};
use crate::{
    DroppedFile, HostApiError, MAX_DROP_BYTES, MAX_DROP_FILES, MAX_DROP_NAME_BYTES,
    MAX_DROP_PATH_BYTES,
};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

/// The table one session's drop path, dialogs, image workers and file worker share. Hold
/// the lock only to admit or to copy a path, never across I/O. Every write leaves the
/// table consistent, so a poisoned lock still guards a valid table.
pub type SharedGrants = Arc<RwLock<Grants>>;

/// The set of [`Right`]s one handle carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rights(u8);

impl Rights {
    const NONE: Self = Self(0);

    const fn bit(right: Right) -> u8 {
        match right {
            Right::Read => 1,
            Right::Write => 2,
            Right::List => 4,
        }
    }

    const fn with(self, right: Right) -> Self {
        Self(self.0 | Self::bit(right))
    }

    const fn allows(self, right: Right) -> bool {
        self.0 & Self::bit(right) != 0
    }

    /// A file reads and a folder lists. `writable` adds write: on a file it replaces the
    /// file, on a folder it is what the folder's listed entries inherit.
    const fn entry(kind: EntryKind, writable: bool) -> Self {
        let base = match kind {
            EntryKind::File => Self::NONE.with(Right::Read),
            EntryKind::Directory => Self::NONE.with(Right::List),
        };
        if writable {
            base.with(Right::Write)
        } else {
            base
        }
    }
}

struct Grant {
    path: PathBuf,
    rights: Rights,
}

/// One admitted entry, before it takes its result type's shape.
struct Admitted {
    handle: FileHandle,
    name: String,
    path: Option<String>,
}

/// The caps of one admitted group.
struct Caps {
    files: usize,
    bytes: usize,
}

const DROP: Caps = Caps {
    files: MAX_DROP_FILES,
    bytes: MAX_DROP_BYTES,
};

const PICK: Caps = Caps {
    files: MAX_PICKED_FILES,
    bytes: MAX_PICK_BYTES,
};

const SAVE: Caps = Caps {
    files: 1,
    bytes: MAX_PICK_BYTES,
};

const LIST: Caps = Caps {
    files: MAX_LIST_ENTRIES,
    bytes: MAX_PICK_BYTES,
};

/// The files one session's JS may name, each by an opaque [`FileHandle`] with its
/// [`Right`]s. A drop, a pick, a save target and a listing are each one group.
///
/// Guarantees: admission does no filesystem I/O; handles only increase and are never
/// reused, even after their group is evicted, and once the u32 space is spent nothing
/// more is admitted; at most [`MAX_FILE_HANDLES`] handles are live, and past that whole
/// groups are evicted, oldest first; every retained path is absolute, NUL-free and at
/// most [`MAX_DROP_PATH_BYTES`] bytes, so the table's memory has a fixed ceiling.
pub struct Grants {
    next: Option<FileHandle>,
    entries: HashMap<FileHandle, Grant>,
    groups: VecDeque<Vec<FileHandle>>,
}

impl Default for Grants {
    fn default() -> Self {
        Self {
            next: FileHandle::new(1),
            entries: HashMap::new(),
            groups: VecDeque::new(),
        }
    }
}

impl std::fmt::Debug for Grants {
    /// Shows counts only, never a path.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Grants")
            .field("handles", &self.entries.len())
            .field("groups", &self.groups.len())
            .field("exhausted", &self.is_exhausted())
            .finish_non_exhaustive()
    }
}

impl Grants {
    /// Live handles, at most [`MAX_FILE_HANDLES`].
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no handle is live.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether the handle space is spent; every later admission admits nothing.
    #[must_use]
    pub fn is_exhausted(&self) -> bool {
        self.next.is_none()
    }

    /// Whether `handle` is live, whatever its rights. Never copies or exposes the path.
    #[must_use]
    pub fn contains(&self, handle: FileHandle) -> bool {
        self.entries.contains_key(&handle)
    }

    /// Checks that `handle` may be used for `right`, without copying the path.
    ///
    /// # Errors
    /// `NotFound` for an unknown or evicted handle; `NotAFile` when a folder is asked
    /// to read or write, or a file to list; `PermissionDenied` when the handle lacks the
    /// right otherwise (a read-only pick asked to write, a save target read before a
    /// write to it succeeded).
    pub fn check(&self, handle: FileHandle, right: Right) -> Result<(), HostApiError> {
        self.grant_for(handle, right).map(|_| ())
    }

    /// Copies the path `handle` names, for a worker that will use it for `right`. The
    /// path is native authority and never reaches JS through this call.
    ///
    /// # Errors
    /// As [`Grants::check`].
    pub fn resolve_for(&self, handle: FileHandle, right: Right) -> Result<PathBuf, HostApiError> {
        self.grant_for(handle, right)
            .map(|grant| grant.path.clone())
    }

    fn grant_for(&self, handle: FileHandle, right: Right) -> Result<&Grant, HostApiError> {
        let grant = self.entries.get(&handle).ok_or(HostApiError::NotFound)?;
        let folder = grant.rights.allows(Right::List);
        let file = grant.rights.allows(Right::Read);
        match right {
            Right::Read | Right::Write if folder => Err(HostApiError::NotAFile),
            Right::List if file => Err(HostApiError::NotAFile),
            _ if grant.rights.allows(right) => Ok(grant),
            _ => Err(HostApiError::PermissionDenied),
        }
    }

    /// Records that a write to `handle` succeeded: a save target becomes readable, so
    /// an app can read back what it saved (DLG-1). A handle evicted while the write ran
    /// stays gone, and a folder never gains read.
    pub fn record_write(&mut self, handle: FileHandle) {
        if let Some(grant) = self.entries.get_mut(&handle)
            && grant.rights.allows(Right::Write)
            && !grant.rights.allows(Right::List)
        {
            grant.rights = grant.rights.with(Right::Read);
        }
    }

    /// Admits a drop's pasteboard paths, read only, as one group. Paths are revealed
    /// only when `reveal_paths`.
    ///
    /// Admits a prefix: the first entry that is invalid (no file name, as for `/`,
    /// a name over [`MAX_DROP_NAME_BYTES`] or holding `/` or NUL, a path that is not
    /// absolute, over [`MAX_DROP_PATH_BYTES`] or holding NUL) or that would pass
    /// [`MAX_DROP_FILES`] or [`MAX_DROP_BYTES`] ends it, as does a spent handle space.
    /// `None` when the space was spent before the drop: it then sends no event.
    pub fn admit_drop(
        &mut self,
        entries: &[PathBuf],
        reveal_paths: bool,
    ) -> Option<Vec<DroppedFile>> {
        if self.is_exhausted() {
            return None;
        }
        let read = Rights::NONE.with(Right::Read);
        let files = self
            .admit(
                entries.iter().map(|path| (path.as_path(), read)),
                &DROP,
                reveal_paths,
            )
            .into_iter()
            .map(|entry| DroppedFile {
                name: entry.name,
                handle: entry.handle,
                path: entry.path,
            })
            .collect();
        Some(files)
    }

    /// Admits an open dialog's picks as one group, in the panel's order: a file reads, a
    /// folder lists, and `writable` adds write. Admits a prefix by the drop rules, under
    /// [`MAX_PICKED_FILES`] and [`MAX_PICK_BYTES`].
    pub fn admit_open(
        &mut self,
        entries: &[PickedEntry],
        writable: bool,
        reveal_paths: bool,
    ) -> Vec<PickedFile> {
        self.admit_entries(entries, writable, &PICK, reveal_paths)
    }

    /// Admits a save dialog's target as a group of one, write only until a write to it
    /// succeeds ([`Grants::record_write`]). `None` when the path breaks a drop rule or
    /// the handle space is spent.
    pub fn admit_save(&mut self, path: &Path, reveal_paths: bool) -> Option<SaveTarget> {
        let write = Rights::NONE.with(Right::Write);
        self.admit(std::iter::once((path, write)), &SAVE, reveal_paths)
            .pop()
            .map(|entry| SaveTarget {
                handle: entry.handle,
                name: entry.name,
                path: entry.path,
            })
    }

    /// Admits one level of `folder`'s entries as one group: each file reads, each folder
    /// lists, and both write when `folder` was picked writable. Admits a prefix by the
    /// drop rules, under [`MAX_LIST_ENTRIES`] and [`MAX_PICK_BYTES`].
    ///
    /// # Errors
    /// As [`Grants::check`] for `folder` and [`Right::List`]; nothing is admitted.
    pub fn admit_listing(
        &mut self,
        folder: FileHandle,
        entries: &[PickedEntry],
        reveal_paths: bool,
    ) -> Result<Vec<PickedFile>, HostApiError> {
        let writable = self
            .grant_for(folder, Right::List)?
            .rights
            .allows(Right::Write);
        Ok(self.admit_entries(entries, writable, &LIST, reveal_paths))
    }

    fn admit_entries(
        &mut self,
        entries: &[PickedEntry],
        writable: bool,
        caps: &Caps,
        reveal_paths: bool,
    ) -> Vec<PickedFile> {
        let admitted = self.admit(
            entries
                .iter()
                .map(|entry| (entry.path.as_path(), Rights::entry(entry.kind, writable))),
            caps,
            reveal_paths,
        );
        admitted
            .into_iter()
            .zip(entries)
            .map(|(admitted, entry)| PickedFile {
                handle: admitted.handle,
                name: admitted.name,
                kind: entry.kind,
                path: admitted.path,
            })
            .collect()
    }

    /// Admits a prefix of `entries` as one group, then evicts whole groups, oldest first,
    /// until at most [`MAX_FILE_HANDLES`] are live.
    fn admit<'a>(
        &mut self,
        entries: impl Iterator<Item = (&'a Path, Rights)>,
        caps: &Caps,
        reveal_paths: bool,
    ) -> Vec<Admitted> {
        let mut admitted = Vec::new();
        let mut group = Vec::new();
        let mut bytes = 0;
        for (path, rights) in entries.take(caps.files) {
            let Some(name) = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
            else {
                break;
            };
            if name.is_empty() || name.len() > MAX_DROP_NAME_BYTES || name.contains(['/', '\0']) {
                break;
            }
            // Even undisclosed paths are bounded so table memory has a fixed ceiling.
            let raw = path.to_string_lossy();
            if !path.is_absolute() || raw.len() > MAX_DROP_PATH_BYTES || raw.contains('\0') {
                break;
            }
            let revealed = reveal_paths.then(|| raw.into_owned());
            let entry_bytes = name.len() + revealed.as_ref().map_or(0, String::len);
            if bytes + entry_bytes > caps.bytes {
                break;
            }
            let Some(handle) = self.next else {
                break;
            };
            self.next = handle.get().checked_add(1).and_then(FileHandle::new);
            bytes += entry_bytes;
            group.push(handle);
            self.entries.insert(
                handle,
                Grant {
                    path: path.to_path_buf(),
                    rights,
                },
            );
            admitted.push(Admitted {
                handle,
                name,
                path: revealed,
            });
        }
        if !group.is_empty() {
            self.groups.push_back(group);
        }
        while self.entries.len() > MAX_FILE_HANDLES {
            let Some(oldest) = self.groups.pop_front() else {
                unreachable!("every live handle belongs to a group");
            };
            for handle in oldest {
                self.entries.remove(&handle);
            }
        }
        admitted
    }
}

#[cfg(test)]
mod tests;
