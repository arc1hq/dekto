//! Bounded, window-session file authority. Building payloads never touches the disk.
use dekto_core::{
    DropFiles, DroppedFile, DroppedFileHandle, Finite, HostApiPolicy, MAX_DROP_BYTES,
    MAX_DROP_FILES, MAX_DROP_HANDLES, MAX_DROP_NAME_BYTES, MAX_DROP_PATH_BYTES,
};
use gpui::{Pixels, Point};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{Arc, RwLock},
};

/// Shared only with image workers; no lock is held during filesystem I/O.
pub(crate) type Shared = Arc<RwLock<Table>>;

/// Handles never repeat, even after an entire older drop has been evicted.
pub(crate) struct Table {
    next: Option<u32>,
    paths: HashMap<DroppedFileHandle, PathBuf>,
    drops: VecDeque<Vec<DroppedFileHandle>>,
}

impl Default for Table {
    fn default() -> Self {
        Self {
            next: Some(1),
            paths: HashMap::new(),
            drops: VecDeque::new(),
        }
    }
}

impl Table {
    /// Tests authority for cache admission without copying or exposing the path.
    pub(crate) fn contains(&self, handle: DroppedFileHandle) -> bool {
        self.paths.contains_key(&handle)
    }

    /// Copies native authority without exposing paths to JavaScript.
    pub(crate) fn resolve(&self, handle: DroppedFileHandle) -> Option<PathBuf> {
        self.paths.get(&handle).cloned()
    }

    /// Admits a pasteboard prefix under every wire cap without filesystem I/O.
    /// Invalid entries stop the prefix just like an exceeded cap. Exhaustion of the
    /// identity space rejects subsequent drops rather than reusing an old handle.
    pub(crate) fn payload(
        &mut self,
        entries: &[PathBuf],
        position: Point<Pixels>,
        policy: &HostApiPolicy,
    ) -> Option<DropFiles> {
        if !policy.file_drops || self.next.is_none() {
            return None;
        }
        let coordinate = |value: Pixels| {
            let value = f64::from(f32::from(value));
            (value.abs() <= 16_777_216.0)
                .then(|| Finite::new(value).ok())
                .flatten()
        };
        let mut payload = DropFiles {
            x: coordinate(position.x)?,
            y: coordinate(position.y)?,
            files: Vec::new(),
            total: u32::try_from(entries.len()).unwrap_or(u32::MAX),
        };
        let mut admitted = Vec::new();
        let mut bytes = 0;
        for path in entries.iter().take(MAX_DROP_FILES) {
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
            let revealed = policy.reveal_dropped_paths.then(|| raw.into_owned());
            let entry_bytes = name.len() + revealed.as_ref().map_or(0, String::len);
            if bytes + entry_bytes > MAX_DROP_BYTES {
                break;
            }
            let Some(handle) = self.next.and_then(DroppedFileHandle::new) else {
                break;
            };
            self.next = handle.get().checked_add(1);
            bytes += entry_bytes;
            admitted.push(handle);
            self.paths.insert(handle, path.clone());
            payload.files.push(DroppedFile {
                name,
                handle,
                path: revealed,
            });
        }
        if !admitted.is_empty() {
            self.drops.push_back(admitted);
        }
        while self.paths.len() > MAX_DROP_HANDLES {
            let Some(oldest) = self.drops.pop_front() else {
                unreachable!("every retained path belongs to a drop");
            };
            for handle in oldest {
                self.paths.remove(&handle);
            }
        }
        debug_assert!(payload.is_valid());
        Some(payload)
    }
}

impl crate::application::Surface {
    /// Resolves the submit position before ending the session. Returns one outcome
    /// and whether ending its overlay needs a frame; the caller posts after its lease.
    pub(crate) fn finish_file_drop(
        &mut self,
        paths: &[PathBuf],
        position: Point<Pixels>,
        cx: &gpui::App,
    ) -> (Option<dekto_core::Event>, bool) {
        let core = self.core.read(cx);
        let policy = &core.clipboard.policy;
        self.renderer
            .file_drag_moved(&core.tree, position, policy.file_drops);
        let event = self.renderer.drop_target().and_then(|node| {
            // Workers only read, and every write leaves the table consistent, so a
            // poisoned lock still guards a valid table.
            let mut table = core
                .dropped_files
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            table
                .payload(paths, position, policy)
                .map(|payload| dekto_core::Event {
                    node,
                    kind: dekto_core::EventKind::DropFiles(Box::new(payload)),
                })
        });
        let repaint = self.renderer.end_file_drag(&core.tree);
        (event, repaint)
    }
}

#[cfg(test)]
#[path = "tests/dropped_files.rs"]
mod tests;
