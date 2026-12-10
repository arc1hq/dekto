//! Status items: the icons an app puts in the macOS menu bar's status area, owned by the
//! process and shown from the main root's `status_items` declaration (TRAY-1).
//!
//! [`StatusBar`] is the process's one GPUI global for them. A session's commit asks for a
//! sync ([`crate::session_core::SessionCore::update_status_items`]); the sync turns the
//! retained declaration into a [`model::StatusModel`] and hands the platform only what
//! changed, through the [`StatusPlatform`] seam: `AppKit` on macOS (`native`), nothing
//! elsewhere. A chosen menu item's tag reaches the bar through a bounded channel
//! ([`Offers`]), never as a call into the app, and one foreground task
//! resolves it against the installed tables: a command posts `menu_select` on the running
//! session's root, activating the app first when it `activates`, and the `open` and `quit`
//! roles act natively without JS.
//!
//! A bundle icon is loaded by its session off the main thread ([`icons`]) and shown once
//! loaded; until then, and when it fails or its SF Symbol is unknown, the item shows its
//! title or the app's name, and the session reports it once.
//!
//! The items belong to the process, not to a session. A replacement leaves them shown and
//! inert: the ended session's commands post nothing, while its roles still work. The new
//! session takes them over with a sync after its first applied batch, so the same items
//! are updated in place and never removed and created again; one that stops first gives
//! them the stopped menu.

pub(crate) mod icons;
pub(crate) mod model;
#[cfg(target_os = "macos")]
pub(crate) mod native;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod recorded;

use dekto_core::{StatusIcon, StatusRole};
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

/// How long a menu-bar-only app waits for its first session to show an item before it
/// shows the fallback item, so an app that declares one early never shows the fallback.
pub(crate) const STATUS_FALLBACK_WAIT: Duration = Duration::from_secs(1);

/// Whether a platform could show the SF Symbol an item's chrome declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub(crate) enum ChromeShown {
    /// The chrome shows as declared: its symbol, if it declares one, exists.
    AsDeclared,
    /// The system has no symbol of the declared name; the item shows its text instead.
    UnknownSymbol,
}

/// An item whose declared SF Symbol the platform does not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnknownSymbol {
    /// The item's position in the declaration.
    pub(crate) slot: usize,
    /// The declared name.
    pub(crate) symbol: String,
}

/// The calls that show status items. The bar makes them on the GPUI main thread, in the
/// order [`Installed::update`] returns its changes, and never with a slot it has not
/// created first.
pub(crate) trait StatusPlatform {
    /// Shows a new item after the others, with its chrome and menu.
    fn create(&self, index: SlotIndex, slot: &InstalledSlot) -> ChromeShown;

    /// Shows an item's new chrome; its menu stays.
    fn set_chrome(&self, index: SlotIndex, chrome: &Chrome) -> ChromeShown;

    /// Replaces an item's menu with one of its rows under its new build.
    fn set_menu(&self, index: SlotIndex, slot: &InstalledSlot);

    /// Removes the last item.
    fn remove(&self, index: SlotIndex);
}

/// The platform where Dekto shows no status items: every declaration still validates,
/// retains and diffs, and nothing is shown.
#[cfg(not(target_os = "macos"))]
pub(crate) struct Unsupported;

#[cfg(not(target_os = "macos"))]
impl StatusPlatform for Unsupported {
    fn create(&self, _: SlotIndex, _: &InstalledSlot) -> ChromeShown {
        ChromeShown::AsDeclared
    }

    fn set_chrome(&self, _: SlotIndex, _: &Chrome) -> ChromeShown {
        ChromeShown::AsDeclared
    }

    fn set_menu(&self, _: SlotIndex, _: &InstalledSlot) {}

    fn remove(&self, _: SlotIndex) {}
}

/// The process's status items: what the platform shows, the session whose declaration
/// it is, and the queue chosen items arrive on.
pub(crate) struct StatusBar {
    installed: Installed,
    /// Per installed item, whether the platform lacked its SF Symbol when its chrome was
    /// last shown.
    unknown_symbols: Vec<bool>,
    /// The main surface of the session whose declaration is installed, while it runs;
    /// its commands post only while that session is the app's command target. `None`
    /// once that session ended, so the items are inert until another takes them over.
    session: Option<gpui::EntityId>,
    /// The process's main window, which `open` shows.
    main: gpui::AnyWindowHandle,
    /// The app's name in a menu-bar-only app, whose every shown model gets the safety net
    /// ([`StatusModel::with_safety_net`]); `None` in any other app.
    menu_bar_app: Option<String>,
    platform: Rc<dyn StatusPlatform>,
    /// The queue as a test harness offers to it; the platform's menu target holds its
    /// own clone.
    #[cfg(any(test, feature = "test-support"))]
    selections: Offers,
    /// Takes chosen items off the queue for as long as the bar exists.
    _delivery: gpui::Task<()>,
}

impl gpui::Global for StatusBar {}

impl StatusBar {
    /// Queues the native tag of a chosen menu item for the foreground task, as a click
    /// does, and returns at once. A full queue drops the choice.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn offer(&self, tag: i64) {
        self.selections.offer(tag);
    }

    /// Shows `model` as the declaration of `session`, making only the platform calls
    /// its difference from the installed items asks for. Returns every shown item whose
    /// SF Symbol the platform did not have when its chrome was last shown, so a session
    /// that takes over unchanged items still learns of them.
    fn show(&mut self, model: StatusModel, session: gpui::EntityId) -> Vec<UnknownSymbol> {
        self.session = Some(session);
        self.apply(model)
    }

    /// Makes the platform show `model`, with the safety net in a menu-bar-only app, and
    /// returns the shown items whose SF Symbol the platform lacks.
    fn apply(&mut self, model: StatusModel) -> Vec<UnknownSymbol> {
        let model = match &self.menu_bar_app {
            Some(app_name) => model.with_safety_net(app_name),
            None => model,
        };
        for change in self.installed.update(model) {
            let (index, shown) = match change {
                SlotChange::Create(index) => (index, self.platform.create(index, self.slot(index))),
                SlotChange::Chrome(index) => (
                    index,
                    self.platform.set_chrome(index, self.slot(index).chrome()),
                ),
                SlotChange::Menu(index) => {
                    self.platform.set_menu(index, self.slot(index));
                    continue;
                }
                SlotChange::Remove(index) => {
                    self.platform.remove(index);
                    self.unknown_symbols.truncate(index.0);
                    continue;
                }
            };
            if self.unknown_symbols.len() <= index.0 {
                self.unknown_symbols.resize(index.0 + 1, false);
            }
            if let Some(unknown) = self.unknown_symbols.get_mut(index.0) {
                *unknown = shown == ChromeShown::UnknownSymbol;
            }
        }
        self.unknown_symbols
            .iter()
            .enumerate()
            .filter(|(_, unknown)| **unknown)
            .filter_map(
                |(slot, _)| match &self.installed.slot(SlotIndex(slot))?.chrome().icon {
                    Some(StatusIcon::Symbol { symbol }) => Some(UnknownSymbol {
                        slot,
                        symbol: symbol.clone(),
                    }),
                    Some(StatusIcon::Bundle { .. }) | None => None,
                },
            )
            .collect()
    }

    fn slot(&self, index: SlotIndex) -> &InstalledSlot {
        self.installed.slot(index).unwrap_or_else(|| {
            unreachable!("Installed::update creates, changes and keeps every slot it names")
        })
    }
}

/// Where a chosen menu item's native tag goes: the bar's bounded queue. A platform's menu
/// target holds a clone and offers from its `AppKit` callback, which never waits and
/// never calls into the app (TRAY-1).
#[derive(Clone)]
pub(crate) struct Offers(async_channel::Sender<i64>);

impl Offers {
    /// Queues `tag` for the bar's foreground task and returns at once. A full queue drops
    /// it.
    #[cfg_attr(
        not(any(test, feature = "test-support", target_os = "macos")),
        expect(
            dead_code,
            reason = "only a platform that shows menus offers: AppKit, and the harnesses in tests"
        )
    )]
    pub(crate) fn offer(&self, tag: i64) {
        // A full queue is the bound working: the click is dropped. The receiver lives as
        // long as the bar, and a closed queue (the bar is gone) has no one to tell.
        let _ = self.0.try_send(tag);
    }
}

/// A new selection queue of [`STATUS_SELECTION_QUEUE`] tags: what offers to it, and what
/// takes from it.
pub(crate) fn queue() -> (Offers, async_channel::Receiver<i64>) {
    let (sender, receiver) = async_channel::bounded(STATUS_SELECTION_QUEUE);
    (Offers(sender), receiver)
}

/// Makes the platform `make` returns the process's status bar, with `main` the window
/// `open` shows, and starts the task that delivers chosen items. `make` receives the
/// queue the platform's menus offer chosen tags to. In a menu-bar-only app (the process
/// installed [`crate::main_window::MenuBarApp`] first) every shown model gets the safety
/// net, and the fallback item shows [`STATUS_FALLBACK_WAIT`] after this call unless an
/// item shows by then. Call once, before the first session commits.
pub(crate) fn install(
    make: impl FnOnce(Offers) -> Rc<dyn StatusPlatform>,
    main: gpui::AnyWindowHandle,
    cx: &mut gpui::App,
) {
    let (selections, chosen) = queue();
    let platform = make(selections.clone());
    let delivery = cx.spawn(async move |cx| {
        while let Ok(tag) = chosen.recv().await {
            cx.update(|cx| deliver(tag, cx));
        }
    });
    let menu_bar_app = crate::main_window::MenuBarApp::app_name(cx);
    if menu_bar_app.is_some() {
        let wait = cx.background_executor().timer(STATUS_FALLBACK_WAIT);
        cx.spawn(async move |cx| {
            wait.await;
            cx.update(show_fallback);
        })
        .detach();
    }
    cx.set_global(StatusBar {
        installed: Installed::default(),
        unknown_symbols: Vec::new(),
        session: None,
        main,
        menu_bar_app,
        platform,
        #[cfg(any(test, feature = "test-support"))]
        selections,
        _delivery: delivery,
    });
}

/// Shows a menu-bar-only app's fallback item if no item shows yet: no session has
/// synced a declaration, so nothing would let the person open or quit the app. Its
/// roles work for whichever session runs; the first session's first applied batch
/// takes the item over.
fn show_fallback(cx: &mut gpui::App) {
    if let Some(bar) = cx.try_global::<StatusBar>()
        && bar.installed.is_empty()
        && let Some(app_name) = bar.menu_bar_app.clone()
    {
        cx.update_global::<StatusBar, _>(|bar, _| {
            // The fallback has no SF Symbol to lack.
            let _ = bar.apply(StatusModel::fallback(&app_name));
        });
    }
}

/// Makes the platform this system shows status items with the process's status bar:
/// `AppKit` on macOS, `Unsupported` elsewhere. Call once, on the main thread, before the
/// first session commits.
pub(crate) fn install_native(main: gpui::AnyWindowHandle, cx: &mut gpui::App) {
    #[cfg(target_os = "macos")]
    {
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            unreachable!("GPUI runs the app's callbacks on the main thread")
        };
        install(|offers| Rc::new(native::AppKit::new(offers, mtm)), main, cx);
    }
    #[cfg(not(target_os = "macos"))]
    install(|_| Rc::new(Unsupported), main, cx);
}

/// Shows `model`, the declaration of the session whose main surface is `session`, on
/// the process's status bar, and returns the items whose newly shown SF Symbol the
/// platform does not have; without a bar (a harness that installed none) it does
/// nothing.
pub(crate) fn sync(
    model: StatusModel,
    session: gpui::EntityId,
    cx: &mut gpui::App,
) -> Vec<UnknownSymbol> {
    if cx.has_global::<StatusBar>() {
        cx.update_global::<StatusBar, _>(|bar, _| bar.show(model, session))
    } else {
        Vec::new()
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
            if activates && let Some(effects) = crate::app_menu::effects(cx) {
                effects.activate(cx);
            }
            event(dekto_core::Event {
                node: root,
                kind: dekto_core::EventKind::MenuSelect { item },
            });
        }
        Selection::Role(StatusRole::Quit) => {
            if let Some(effects) = crate::app_menu::effects(cx) {
                effects.quit(cx);
            }
        }
        Selection::Role(StatusRole::Open) => crate::main_window::reveal(main, cx),
    }
}
