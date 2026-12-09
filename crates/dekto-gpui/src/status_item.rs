//! Status items: the icons an app puts in the macOS menu bar's status area, owned by the
//! process and shown from the main root's `status_items` declaration (TRAY-1).
//!
//! [`StatusBar`] is the process's one GPUI global for them. A session's commit asks for a
//! sync ([`crate::session_core::SessionCore::update_status_items`]); the sync turns the
//! retained declaration into a [`model::StatusModel`] and hands the platform only what
//! changed, through the [`StatusPlatform`] seam. A chosen menu item's tag reaches the
//! bar through a bounded channel, never as a call into the app, and one foreground task
//! resolves it against the installed tables: a command posts `menu_select` on the running
//! session's root, activating the app first when it `activates`, and the `open` and `quit`
//! roles act natively without JS.
//!
//! The items belong to the process, not to a session. A replacement leaves them shown and
//! inert: the ended session's commands post nothing, while its roles still work. The new
//! session takes them over with a sync after its first applied batch, so the same items
//! are updated in place and never removed and created again; one that stops first gives
//! them the stopped menu.

pub(crate) mod model;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod recorded;

use dekto_core::StatusRole;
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
    /// The main surface of the session whose declaration is installed, while it runs;
    /// its commands post only while that session is the app's command target. `None`
    /// once that session ended, so the items are inert until another takes them over.
    session: Option<gpui::EntityId>,
    /// The process's main window, which `open` shows.
    main: gpui::AnyWindowHandle,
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

/// Makes `platform` the process's status bar, with `main` the window `open` shows, and
/// starts the task that delivers chosen items. Call once, before the first session
/// commits.
pub(crate) fn install(
    platform: Rc<dyn StatusPlatform>,
    main: gpui::AnyWindowHandle,
    cx: &mut gpui::App,
) {
    let (selections, chosen) = async_channel::bounded(STATUS_SELECTION_QUEUE);
    let delivery = cx.spawn(async move |cx| {
        while let Ok(tag) = chosen.recv().await {
            cx.update(|cx| deliver(tag, cx));
        }
    });
    cx.set_global(StatusBar {
        installed: Installed::default(),
        session: None,
        main,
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

/// Whether the bar shows items that `session`, the main surface of a running session,
/// did not declare: those of a session it replaced, which it takes over with its first
/// applied batch.
pub(crate) fn inherited(session: gpui::EntityId, cx: &gpui::App) -> bool {
    cx.try_global::<StatusBar>()
        .is_some_and(|bar| !bar.installed.is_empty() && bar.session != Some(session))
}

/// The installed items with their chrome kept and the stopped menu, for a session that
/// stopped before it took them over; `None` without a bar.
pub(crate) fn stopped(app_name: &str, cx: &gpui::App) -> Option<StatusModel> {
    cx.try_global::<StatusBar>()
        .map(|bar| bar.installed.stopped(app_name))
}

/// Makes the items of `session`, whose main surface ended, inert: none of their commands
/// posts or activates again, and their roles still work.
pub(crate) fn end(session: gpui::EntityId, cx: &mut gpui::App) {
    if let Some(bar) = cx.try_global::<StatusBar>()
        && bar.session == Some(session)
    {
        cx.update_global::<StatusBar, _>(|bar, _| bar.session = None);
    }
}

/// Acts on the menu item tagged `tag`. A command posts `menu_select` on the command
/// target's root, activating the app first when it `activates`, but only while the
/// session that declared it is that target. `quit` quits as the app menu's Quit does;
/// `open` activates the app and brings the main window to the front; both act whatever
/// the session's state. A tag of a replaced or removed menu resolves nothing and does
/// nothing.
fn deliver(tag: i64, cx: &mut gpui::App) {
    let Some(bar) = cx.try_global::<StatusBar>() else {
        return;
    };
    let Some(selection) = Tag::from_native(tag).and_then(|tag| bar.installed.resolve(tag)) else {
        return;
    };
    let (session, main) = (bar.session, bar.main);
    match selection {
        Selection::Command { item, activates } => {
            let Some(target) = cx.try_global::<crate::app_menu::CommandTarget>() else {
                return;
            };
            if session != Some(target.session) {
                return;
            }
            let (root, event) = (target.root, target.event.clone());
            if activates && let Some(effects) = effects(cx) {
                effects.activate(cx);
            }
            event(dekto_core::Event {
                node: root,
                kind: dekto_core::EventKind::MenuSelect { item },
            });
        }
        Selection::Role(StatusRole::Quit) => {
            if let Some(effects) = effects(cx) {
                effects.quit(cx);
            }
        }
        Selection::Role(StatusRole::Open) => {
            if let Some(effects) = effects(cx) {
                effects.activate(cx);
            }
            // A closed main window has nothing to show; the app is quitting then.
            let _ = main.update(cx, |_, window, _| window.activate_window());
        }
    }
}

/// The app-level platform calls the app menu makes, which the roles and `activates`
/// share; `None` in a harness that installed no app menu.
fn effects(cx: &gpui::App) -> Option<Rc<dyn crate::app_menu::PlatformEffects>> {
    cx.try_global::<crate::app_menu::WindowMenu>()
        .map(|menu| menu.effects.clone())
}
