//! Open and save panels (DLG-1): what a dialog request carries on the commit FIFO, the
//! seam that shows a panel, and how a panel's answer becomes handles in the session's
//! [`dekto_core::files::Grants`].
//!
//! A panel is the session's one native sheet, so the alert controller presents it
//! ([`crate::prompt::Controller::open_dialog`]) and its quit, window-closure and
//! replacement teardown end it as they end an alert. A panel is a sheet on the window
//! that draws the request's root: the main window or a window the session opened beside
//! it ([`Target`]), whose closure resolves the panel `window_closed` and ends its sheet.
//! The production [`Panel`] is `AppKit`'s open and save panel on macOS (`macos`) and
//! completes `unavailable` on every other platform.

use crate::application::Surface;
use crate::session_core::SessionCore;
use dekto_core::{
    HostApiError, NodeId,
    files::{DialogKind, DialogRequest, DialogResult, EntryKind, Grants, PickedEntry},
};
use gpui::{AsyncApp, Window, WindowHandle};
use std::{
    future::Future,
    pin::Pin,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(target_os = "macos")]
pub(crate) mod macos;

/// Receives exactly one completion per queued request. It is the runner's reply and
/// must return without waiting on the JS thread.
pub(crate) type Completion = Box<dyn FnOnce(Result<DialogResult, HostApiError>) + Send + 'static>;

/// One dialog request on the session's commit FIFO.
pub(crate) struct Pending {
    pub(crate) request: DialogRequest,
    /// Set once the JS session stopped; a stopped session's request is refused.
    pub(crate) stopped: std::sync::Arc<AtomicBool>,
    pub(crate) complete: Completion,
}

/// What the person did with a panel, as the platform reported it. Paths are untrusted:
/// admission checks each one ([`resolve`]).
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(
    not(any(test, target_os = "macos")),
    expect(dead_code, reason = "only the AppKit panels answer with a choice")
)]
pub(crate) enum Outcome {
    /// The person confirmed: the entries the panel returned, in its order. A save
    /// panel returns its one target.
    Chosen(Vec<PickedEntry>),
    /// The person cancelled, or the panel ended without a choice.
    Cancelled,
    /// The platform cannot show a panel on this window.
    Unavailable,
}

/// The platform's eventual answer to one panel.
pub(crate) type Answer = Pin<Box<dyn Future<Output = Outcome>>>;

/// Shows the prepared panel and returns its answer. The controller calls it in a
/// main-thread task of its own, outside every GPUI update: `AppKit` may call GPUI's
/// window callbacks back from inside `beginSheetModalForWindow:`, and those borrow the
/// app (design dlg-d §11, Risks).
pub(crate) type Begin = Box<dyn FnOnce(DialogKind, &mut AsyncApp) -> Answer>;

/// What [`Panel::prepare`] hands back for one request.
pub(crate) struct Prepared {
    /// Shows the panel, later, outside every update.
    pub(crate) begin: Begin,
    /// Ends the panel's sheet early; `None` when the window has no sheet the controller
    /// can end, such as GPUI's test window.
    pub(crate) end_sheet: Option<crate::prompt::EndSheet>,
}

/// Shows open and save panels as sheets on a window. Production uses [`native`]; tests
/// substitute a recording fake.
pub(crate) trait Panel {
    /// Captures, inside the target window's update, what showing a panel on `window`
    /// needs. Shows nothing: showing is [`Prepared::begin`]'s.
    fn prepare(&self, window: &mut Window) -> Prepared;
}

/// What a panel prepares where none can be shown: its request completes `unavailable`,
/// and it has no sheet to end.
fn unavailable() -> Prepared {
    Prepared {
        begin: Box::new(|_, _| Box::pin(std::future::ready(Outcome::Unavailable))),
        end_sheet: None,
    }
}

/// The production panel of a platform without one: every request completes
/// `unavailable`, as on a macOS window without an `AppKit` view.
#[cfg(not(target_os = "macos"))]
struct NoPanel;

#[cfg(not(target_os = "macos"))]
impl Panel for NoPanel {
    fn prepare(&self, _: &mut Window) -> Prepared {
        unavailable()
    }
}

/// The platform's panel: `AppKit`'s open and save panels on macOS, none elsewhere.
pub(crate) fn native() -> Rc<dyn Panel> {
    #[cfg(target_os = "macos")]
    {
        Rc::new(macos::AppKitPanel)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Rc::new(NoPanel)
    }
}

/// Checks a queued request against its session before any panel: the JS session has
/// not stopped and the native one has not failed (`stopped`), the request passes its
/// own validation, the packager allows dialogs (`permission_denied`), and its root is
/// drawn by an open window of the session: the window the panel is a sheet on. Any
/// other root completes `window_closed`.
pub(crate) fn admit(
    core: &SessionCore,
    request: &DialogRequest,
    stopped: &AtomicBool,
) -> Result<Target, HostApiError> {
    if core.failed || stopped.load(Ordering::Acquire) {
        return Err(HostApiError::Stopped);
    }
    request.validate()?;
    if !core.clipboard.policy.file_dialogs {
        return Err(HostApiError::PermissionDenied);
    }
    target(core, request.root)
}

/// The window a panel is a sheet on.
pub(crate) enum Target {
    /// The session's main window, whose controller shows the panel.
    Main,
    /// A window the session opened beside its main window, open when the request was
    /// admitted.
    Beside(WindowHandle<Surface>),
}

fn target(core: &SessionCore, root: NodeId) -> Result<Target, HostApiError> {
    if root == core.root {
        Ok(Target::Main)
    } else {
        core.windows
            .window(root)
            .map(Target::Beside)
            .ok_or(HostApiError::WindowClosed)
    }
}

/// Turns a panel's answer into the request's result, admitting the chosen entries into
/// `grants` with the rights DLG-1 gives their origin. Paths are revealed only when
/// `reveal_paths`.
///
/// An open request admits a prefix of the entries: one entry unless it allowed
/// `multiple`, and the first entry of a kind it did not let the person choose ends the
/// prefix, as an invalid path does in [`Grants::admit_open`]. A save request admits the
/// first entry's path. A choice with no entry is a cancellation. A choice of which
/// nothing could be admitted (a path the session cannot hold, or a spent handle space)
/// completes `unavailable`.
pub(crate) fn resolve(
    kind: &DialogKind,
    outcome: Outcome,
    grants: &mut Grants,
    reveal_paths: bool,
) -> Result<DialogResult, HostApiError> {
    let mut entries = match outcome {
        Outcome::Chosen(entries) if !entries.is_empty() => entries,
        Outcome::Chosen(_) | Outcome::Cancelled => return Ok(DialogResult::Cancelled),
        Outcome::Unavailable => return Err(HostApiError::Unavailable),
    };
    let admitted = match kind {
        DialogKind::Open(open) => {
            let most = if open.multiple { entries.len() } else { 1 };
            let allowed = entries
                .iter()
                .take(most)
                .take_while(|entry| match entry.kind {
                    EntryKind::File => open.choose.files(),
                    EntryKind::Directory => open.choose.folders(),
                })
                .count();
            entries.truncate(allowed);
            let files = grants.admit_open(&entries, open.writable, reveal_paths);
            (!files.is_empty()).then_some(DialogResult::Opened(files))
        }
        DialogKind::Save(_) => entries.first().and_then(|entry| {
            grants
                .admit_save(&entry.path, reveal_paths)
                .map(DialogResult::Saved)
        }),
    };
    admitted.ok_or(HostApiError::Unavailable)
}
