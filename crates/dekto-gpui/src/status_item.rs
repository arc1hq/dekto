//! Status items: the icons an app puts in the macOS menu bar's status area, owned by the
//! process and shown from the main root's `status_items` declaration (TRAY-1).
//!
//! [`StatusBar`] is the process's one GPUI global for them. A session's commit asks for a
//! sync ([`crate::session_core::SessionCore::update_status_items`]); the sync turns the
//! retained declaration into a [`model::StatusModel`] and hands the platform only what
//! changed, through the [`StatusPlatform`] seam. A chosen menu item's tag reaches the
//! bar through a bounded channel, never as a call into the app, and one foreground task
//! resolves it against the installed tables and posts `menu_select` on the running
//! session's root.

pub(crate) mod model;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod recorded;

use gpui::BorrowAppContext as _;
use model::{Chrome, Installed, InstalledSlot, Selection, SlotChange, SlotIndex, StatusModel, Tag};
use std::rc::Rc;
use std::time::Duration;

/// Chosen items waiting for the foreground task. A click that finds the queue full is
/// dropped, so the platform's callback never waits on the app.
pub(crate) const STATUS_SELECTION_QUEUE: usize = 16;

/// The shortest time between two native syncs: changes inside it are coalesced and only
/// the latest declaration is shown.
pub(crate) const STATUS_SYNC_INTERVAL: Duration = Duration::from_millis(100);

/// The calls that show status items. The bar makes them on the GPUI main thread, in the
/// order [`Installed::update`] returns its changes, and never with a slot it has not
/// created first.
pub(crate) trait StatusPlatform {
    /// Shows a new item after the others, with its chrome and menu.
    fn create(&self, index: SlotIndex, slot: &InstalledSlot);

    /// Shows an item's new chrome; its menu stays.
    fn set_chrome(&self, index: SlotIndex, chrome: &Chrome);

    /// Replaces an item's menu with one of its rows under its new build.
    fn set_menu(&self, index: SlotIndex, slot: &InstalledSlot);

    /// Removes the last item.
    fn remove(&self, index: SlotIndex);
}

/// The platform where Dekto shows no status items: every declaration still validates,
/// retains and diffs, and nothing is shown.
pub(crate) struct Unsupported;

impl StatusPlatform for Unsupported {
    fn create(&self, _: SlotIndex, _: &InstalledSlot) {}

    fn set_chrome(&self, _: SlotIndex, _: &Chrome) {}

    fn set_menu(&self, _: SlotIndex, _: &InstalledSlot) {}

    fn remove(&self, _: SlotIndex) {}
}

/// The process's status items: what the platform shows, the session whose declaration
/// it is, and the queue chosen items arrive on.
pub(crate) struct StatusBar {
    installed: Installed,
    /// The main surface of the session whose declaration is installed; its commands
    /// post only while that session is the app's command target.
    session: Option<gpui::EntityId>,
    platform: Rc<dyn StatusPlatform>,
    #[cfg_attr(
        not(any(test, feature = "test-support")),
        expect(
            dead_code,
            reason = "the AppKit menu target offers through it in tray-4; until then only test harnesses do"
        )
    )]
    selections: async_channel::Sender<i64>,
    /// Takes chosen items off the queue for as long as the bar exists.
    _delivery: gpui::Task<()>,
}

impl gpui::Global for StatusBar {}

impl StatusBar {
    /// Queues the native tag of a chosen menu item for the foreground task and returns
    /// at once. A full queue drops the choice.
    #[cfg_attr(
        not(any(test, feature = "test-support")),
        expect(
            dead_code,
            reason = "the AppKit menu target offers through it in tray-4; until then only test harnesses do"
        )
    )]
    pub(crate) fn offer(&self, tag: i64) {
        // A full queue is the bound working: the click is dropped. The receiver lives
        // as long as the bar, so the queue is never closed here.
        let _ = self.selections.try_send(tag);
    }

    /// Shows `model` as the declaration of `session`, making only the platform calls
    /// its difference from the installed items asks for.
    fn show(&mut self, model: StatusModel, session: gpui::EntityId) {
        self.session = Some(session);
        for change in self.installed.update(model) {
            match change {
                SlotChange::Create(index) => self.platform.create(index, self.slot(index)),
                SlotChange::Chrome(index) => {
                    self.platform.set_chrome(index, self.slot(index).chrome());
                }
                SlotChange::Menu(index) => self.platform.set_menu(index, self.slot(index)),
                SlotChange::Remove(index) => self.platform.remove(index),
            }
        }
    }

    fn slot(&self, index: SlotIndex) -> &InstalledSlot {
        self.installed.slot(index).unwrap_or_else(|| {
            unreachable!("Installed::update creates, changes and keeps every slot it names")
        })
    }
}

/// Makes `platform` the process's status bar and starts the task that delivers chosen
/// items. Call once, before the first session commits.
pub(crate) fn install(platform: Rc<dyn StatusPlatform>, cx: &mut gpui::App) {
    let (selections, chosen) = async_channel::bounded(STATUS_SELECTION_QUEUE);
    let delivery = cx.spawn(async move |cx| {
        while let Ok(tag) = chosen.recv().await {
            cx.update(|cx| deliver(tag, cx));
        }
    });
    cx.set_global(StatusBar {
        installed: Installed::default(),
        session: None,
        platform,
        selections,
        _delivery: delivery,
    });
}

/// Shows `model`, the declaration of the session whose main surface is `session`, on
/// the process's status bar; without one (a harness that installed none) it does
/// nothing.
pub(crate) fn sync(model: StatusModel, session: gpui::EntityId, cx: &mut gpui::App) {
    if cx.has_global::<StatusBar>() {
        cx.update_global::<StatusBar, _>(|bar, _| bar.show(model, session));
    }
}

/// Acts on the menu item tagged `tag`: a command posts `menu_select` on the command
/// target's root, but only while the session that declared it is that target. A tag of
/// a replaced or removed menu resolves nothing and does nothing.
fn deliver(tag: i64, cx: &gpui::App) {
    let Some(bar) = cx.try_global::<StatusBar>() else {
        return;
    };
    let Some(selection) = Tag::from_native(tag).and_then(|tag| bar.installed.resolve(tag)) else {
        return;
    };
    match selection {
        // Activating the app before the post is tray-3b's (TRAY-1).
        Selection::Command { item, .. } => {
            if let Some(target) = cx.try_global::<crate::app_menu::CommandTarget>()
                && bar.session == Some(target.session)
            {
                (target.event)(dekto_core::Event {
                    node: target.root,
                    kind: dekto_core::EventKind::MenuSelect { item },
                });
            }
        }
        // The open and quit roles are tray-3b's (TRAY-1); until then choosing one does
        // nothing.
        Selection::Role(_) => {}
    }
}
