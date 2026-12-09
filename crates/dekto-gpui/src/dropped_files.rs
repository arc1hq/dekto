//! The drop path's side of the session's file grants: GPUI's drop position and the
//! `drop_files` payload. Building payloads never touches the disk.
use dekto_core::{DropFiles, Finite, HostApiPolicy};
use gpui::{Pixels, Point};
use std::path::PathBuf;

/// The session's file handle table, shared with image workers; no lock is held during
/// filesystem I/O.
pub(crate) type Shared = dekto_core::files::SharedGrants;

/// The session's file handle table (DLG-1).
pub(crate) type Table = dekto_core::files::Grants;

/// Builds a drop's payload from the table.
pub(crate) trait DropPayload {
    /// Admits a pasteboard prefix under every wire cap without filesystem I/O. A denied
    /// grant, a spent handle space or a position outside the wire's coordinate range
    /// admits nothing and returns `None`.
    fn payload(
        &mut self,
        entries: &[PathBuf],
        position: Point<Pixels>,
        policy: &HostApiPolicy,
    ) -> Option<DropFiles>;
}

impl DropPayload for Table {
    fn payload(
        &mut self,
        entries: &[PathBuf],
        position: Point<Pixels>,
        policy: &HostApiPolicy,
    ) -> Option<DropFiles> {
        if !policy.file_drops {
            return None;
        }
        let coordinate = |value: Pixels| {
            let value = f64::from(f32::from(value));
            (value.abs() <= 16_777_216.0)
                .then(|| Finite::new(value).ok())
                .flatten()
        };
        let payload = DropFiles {
            x: coordinate(position.x)?,
            y: coordinate(position.y)?,
            files: self.admit_drop(entries, policy.reveal_dropped_paths)?,
            total: u32::try_from(entries.len()).unwrap_or(u32::MAX),
        };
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
