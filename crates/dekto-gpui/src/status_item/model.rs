//! What native shows for the declared status items, and the diff that tells the platform
//! which items to create, change or remove (TRAY-1). It names no GPUI and no `AppKit`
//! (`check:repo` keeps it engine-free), so it is tested without a window or a status bar.
//!
//! A slot's menu is flat rows in document order, each submenu bracketed by its start and
//! end, so the platform builds an `NSMenu` with one stack and two menus of the same shape
//! compare equal. Tokens and `activates` stay out of the rows: they live in the slot's
//! selection table, one entry per choosable row, indexed by the row number its menu item's
//! tag carries. A declaration that keeps a menu's shape but gives it fresh tokens swaps
//! only the table, so the platform's menu, possibly open, is not touched and its rows now
//! post the new tokens.
//!
//! A menu item's tag packs the build of its menu in the high 47 bits and its row in the
//! low 16, so it stays a non-negative `NSInteger`. Every rebuilt menu gets a new build, so
//! a choice made in a replaced or removed menu resolves to nothing.
//!
//! An item's bundle icon is part of its chrome once the session has loaded it
//! ([`StatusModel::show_icons`]), so the icon arriving is a chrome change like any other.
//!
//! A menu-bar-only app always gets a way to open and quit it
//! ([`StatusModel::with_safety_net`]): a fallback item when none is declared, and a Quit
//! appended to the first item's menu when no menu has one. The fallback is slot 0 like
//! any first item, so the first declared item takes its place without moving.

use crate::stopped::STOPPED_TEXT;
use dekto_core::{
    MAX_STATUS_MENU_ITEMS, MenuItemToken, StatusIcon, StatusItem, StatusItems, StatusMenuItem,
    StatusRole,
};
use std::sync::Arc;

/// Bits of a tag that carry the row.
const ROW_BITS: u32 = 16;

/// The largest build: the 47 bits above the row, so a tag never goes negative.
const MAX_BUILD: i64 = i64::MAX >> ROW_BITS;

/// Whether the session that declared the items still runs. After it stopped, every item
/// keeps its chrome and its menu becomes the stopped menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionState {
    /// The session runs: items show their declared menus.
    Running,
    /// The session stopped because of an error: every menu is the stop notice, "Open
    /// _App_" and "Quit _App_".
    Stopped,
}

/// A bundle icon's pixels as dekto-assets checked them, shared by the session's icon
/// cache and every item showing them. Two are equal only when they are the same load, so
/// comparing chrome never compares pixels.
#[derive(Clone)]
pub(crate) struct IconPixels(Arc<dekto_assets::DecodedImage>);

impl IconPixels {
    /// Pixels `image` holds, within the icon limits `dekto_assets::load_icon` checked.
    pub(crate) fn new(image: dekto_assets::DecodedImage) -> Self {
        Self(Arc::new(image))
    }

    /// The width in pixels, never zero.
    pub(crate) fn width(&self) -> u32 {
        self.0.width
    }

    /// The height in pixels, never zero.
    pub(crate) fn height(&self) -> u32 {
        self.0.height
    }

    /// Row-major straight-alpha BGRA, exactly width × height × 4 bytes.
    #[cfg_attr(
        not(target_os = "macos"),
        expect(dead_code, reason = "only AppKit draws an icon's pixels")
    )]
    pub(crate) fn bgra(&self) -> &[u8] {
        &self.0.bgra
    }
}

impl PartialEq for IconPixels {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for IconPixels {}

impl std::fmt::Debug for IconPixels {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "IconPixels({} x {})",
            self.width(),
            self.height()
        )
    }
}

/// What an item shows in the menu bar itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Chrome {
    /// The declared icon, shown before the title.
    pub(crate) icon: Option<StatusIcon>,
    /// A bundle icon's pixels once the session has loaded them. `None` for a symbol or no
    /// icon, and for a bundle icon still loading or one that failed, which shows the
    /// fallback text instead.
    pub(crate) pixels: Option<IconPixels>,
    /// The declared title.
    pub(crate) title: Option<String>,
    /// The declared hover text.
    pub(crate) tooltip: Option<String>,
    /// The declared accessibility label.
    pub(crate) label: Option<String>,
    /// The text shown while the icon loads or after it failed, so an item is never
    /// empty: the title, else the app's name.
    pub(crate) fallback_title: String,
}

/// The index of a choosable row in its slot's selection table, in document order. A
/// validated declaration has at most [`MAX_STATUS_MENU_ITEMS`] rows, so it fits the 16
/// bits a tag gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RowIndex(u16);

/// One row of a menu, flat in document order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// A line of text. It is enabled and chosen through `row` when it has one, and shown
    /// disabled when it has none.
    Item {
        /// The text, declared or native.
        label: String,
        /// Whether a checkmark shows.
        checked: bool,
        /// Its entry in the selection table; `None` for a disabled command or a notice.
        row: Option<RowIndex>,
    },
    /// A separator line.
    Separator,
    /// Opens a submenu holding the rows up to its matching [`Row::SubmenuEnd`].
    SubmenuStart {
        /// The submenu's label.
        label: String,
    },
    /// Closes the innermost open submenu.
    SubmenuEnd,
}

/// What choosing a row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    /// Post `menu_select` with `item`, activating the app first when `activates` is set.
    Command {
        /// The declared token.
        item: MenuItemToken,
        /// Whether native activates the app before posting.
        activates: bool,
    },
    /// Perform a native role; nothing is posted.
    Role(StatusRole),
}

/// One item as native shows it: its chrome, its menu's rows and the selection table those
/// rows index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Slot {
    chrome: Chrome,
    rows: Vec<Row>,
    table: Vec<Selection>,
}

impl Slot {
    /// What the item shows in the bar.
    pub(crate) fn chrome(&self) -> &Chrome {
        &self.chrome
    }

    /// The menu's rows; empty when the item has no menu.
    #[cfg_attr(
        not(any(test, feature = "test-support", target_os = "macos")),
        expect(
            dead_code,
            reason = "only a platform that shows menus reads it: AppKit, and Recorded in tests"
        )
    )]
    pub(crate) fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The selection table, one entry per row that has a [`RowIndex`], in that order.
    pub(crate) fn selections(&self) -> &[Selection] {
        &self.table
    }
}

/// Builds one slot's rows and table together, so every choosable row has exactly one
/// table entry.
struct MenuBuilder<'name> {
    app_name: &'name str,
    rows: Vec<Row>,
    table: Vec<Selection>,
}

impl<'name> MenuBuilder<'name> {
    fn new(app_name: &'name str) -> Self {
        Self {
            app_name,
            rows: Vec::new(),
            table: Vec::new(),
        }
    }

    fn choosable(&mut self, label: String, checked: bool, selection: Selection) {
        debug_assert!(
            self.table.len() < MAX_STATUS_MENU_ITEMS,
            "a validated menu fits"
        );
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a validated declaration has at most MAX_STATUS_MENU_ITEMS (256) entries and the stopped menu two, so the table index fits 16 bits"
        )]
        let row = RowIndex(self.table.len() as u16);
        self.table.push(selection);
        self.rows.push(Row::Item {
            label,
            checked,
            row: Some(row),
        });
    }

    fn disabled(&mut self, label: String, checked: bool) {
        self.rows.push(Row::Item {
            label,
            checked,
            row: None,
        });
    }

    fn role(&mut self, role: StatusRole) {
        let label = match role {
            StatusRole::Open => format!("Open {}", self.app_name),
            StatusRole::Quit => format!("Quit {}", self.app_name),
        };
        self.choosable(label, false, Selection::Role(role));
    }

    /// Adds `menu` depth-first in document order without recursion, so the walk is
    /// linear in the entries.
    fn declared(&mut self, menu: &[StatusMenuItem]) {
        let mut pending = vec![menu.iter()];
        while let Some(entries) = pending.last_mut() {
            let Some(entry) = entries.next() else {
                pending.pop();
                if !pending.is_empty() {
                    self.rows.push(Row::SubmenuEnd);
                }
                continue;
            };
            match entry {
                StatusMenuItem::Command {
                    item,
                    label,
                    checked,
                    disabled,
                    activates,
                } => {
                    if *disabled {
                        self.disabled(label.clone(), *checked);
                    } else {
                        let selection = Selection::Command {
                            item: *item,
                            activates: *activates,
                        };
                        self.choosable(label.clone(), *checked, selection);
                    }
                }
                StatusMenuItem::Role { role } => self.role(*role),
                StatusMenuItem::Separator { .. } => self.rows.push(Row::Separator),
                StatusMenuItem::Submenu { label, items } => {
                    self.rows.push(Row::SubmenuStart {
                        label: label.clone(),
                    });
                    pending.push(items.iter());
                }
            }
        }
    }

    /// The notice that the app stopped, a separator, "Open _App_" and "Quit _App_".
    fn stopped(&mut self) {
        self.disabled(STOPPED_TEXT.to_owned(), false);
        self.rows.push(Row::Separator);
        self.role(StatusRole::Open);
        self.role(StatusRole::Quit);
    }

    fn finish(self, chrome: Chrome) -> Slot {
        Slot {
            chrome,
            rows: self.rows,
            table: self.table,
        }
    }
}

fn slot(item: &StatusItem, app_name: &str, state: SessionState) -> Slot {
    let chrome = Chrome {
        icon: item.icon.clone(),
        pixels: None,
        title: item.title.clone(),
        tooltip: item.tooltip.clone(),
        label: item.label.clone(),
        fallback_title: item.title.as_deref().unwrap_or(app_name).to_owned(),
    };
    match state {
        SessionState::Running => {
            let mut menu = MenuBuilder::new(app_name);
            menu.declared(&item.menu);
            menu.finish(chrome)
        }
        SessionState::Stopped => stopped_slot(chrome, app_name),
    }
}

/// An item showing `chrome` whose menu is the stopped menu, whatever it declared.
fn stopped_slot(chrome: Chrome, app_name: &str) -> Slot {
    let mut menu = MenuBuilder::new(app_name);
    menu.stopped();
    menu.finish(chrome)
}

/// The item a menu-bar-only app shows while none is declared: the app's name, and a
/// menu to open and quit it, or the stopped menu once its session stopped.
fn fallback_slot(app_name: &str, state: SessionState) -> Slot {
    let chrome = Chrome {
        icon: None,
        pixels: None,
        title: Some(app_name.to_owned()),
        tooltip: None,
        label: None,
        fallback_title: app_name.to_owned(),
    };
    let mut menu = MenuBuilder::new(app_name);
    match state {
        SessionState::Running => {
            menu.role(StatusRole::Open);
            menu.role(StatusRole::Quit);
        }
        SessionState::Stopped => menu.stopped(),
    }
    menu.finish(chrome)
}

impl Slot {
    /// Ends the menu with a separator and "Quit _App_", or makes it just that when the
    /// item has no menu.
    fn append_quit(&mut self, app_name: &str) {
        debug_assert!(
            self.table.len() <= MAX_STATUS_MENU_ITEMS,
            "a validated menu fits"
        );
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a validated declaration has at most MAX_STATUS_MENU_ITEMS (256) entries, so with the appended Quit the table index still fits 16 bits"
        )]
        let row = RowIndex(self.table.len() as u16);
        if !self.rows.is_empty() {
            self.rows.push(Row::Separator);
        }
        self.table.push(Selection::Role(StatusRole::Quit));
        self.rows.push(Row::Item {
            label: format!("Quit {app_name}"),
            checked: false,
            row: Some(row),
        });
    }
}

/// The items native should show for one declaration, in declaration order. Two models
/// are equal when they show the same slots: the state they were built for only decides
/// the menu of the fallback item that the safety net gives a model without slots.
#[derive(Clone, Debug)]
pub(crate) struct StatusModel {
    slots: Vec<Slot>,
    /// The state the menus were built for, which the fallback item's menu follows.
    state: SessionState,
}

impl PartialEq for StatusModel {
    fn eq(&self, other: &Self) -> bool {
        self.slots == other.slots
    }
}

impl Eq for StatusModel {}

impl StatusModel {
    /// The model of `items`, a declaration core has validated, for an app named
    /// `app_name` whose session is in `state`. Linear in the items and menu entries.
    pub(crate) fn new(items: &StatusItems, app_name: &str, state: SessionState) -> Self {
        debug_assert_eq!(
            items.validate(),
            Ok(()),
            "core retains validated declarations"
        );
        Self {
            slots: items
                .items
                .iter()
                .map(|item| slot(item, app_name, state))
                .collect(),
            state,
        }
    }

    /// What a menu-bar-only app shows before any session declared items: the fallback
    /// item alone ([`StatusModel::with_safety_net`]).
    pub(crate) fn fallback(app_name: &str) -> Self {
        Self {
            slots: Vec::new(),
            state: SessionState::Running,
        }
        .with_safety_net(app_name)
    }

    /// This model with the ways out a menu-bar-only app, which has no Dock icon and no
    /// visible app menu, must always offer (TRAY-1). Without items it shows one fallback
    /// item titled `app_name` whose menu is "Open _App_" and "Quit _App_" (the stopped
    /// menu once the session stopped). With items of which no menu has the `quit` role,
    /// the first item's menu gets a separator and "Quit _App_" at its end, or becomes
    /// just that when it has no menu. Linear in the rows.
    pub(crate) fn with_safety_net(mut self, app_name: &str) -> Self {
        let quits = self
            .slots
            .iter()
            .any(|slot| slot.table.contains(&Selection::Role(StatusRole::Quit)));
        match self.slots.first_mut() {
            None => self.slots.push(fallback_slot(app_name, self.state)),
            Some(_) if quits => {}
            Some(first) => first.append_quit(app_name),
        }
        self
    }

    /// The slots, in declaration order.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the model's tests read it; the bar reads one slot through its tags"
        )
    )]
    pub(crate) fn slots(&self) -> &[Slot] {
        &self.slots
    }

    /// Gives every slot whose icon is a bundle PNG the pixels `loaded` has for its path;
    /// a slot `loaded` has none for keeps showing its text.
    pub(crate) fn show_icons(&mut self, mut loaded: impl FnMut(&str) -> Option<IconPixels>) {
        for slot in &mut self.slots {
            if let Some(StatusIcon::Bundle { bundle, .. }) = &slot.chrome.icon {
                slot.chrome.pixels = loaded(bundle);
            }
        }
    }
}

/// The build of an installed menu: the high 47 bits of its items' tags. Builds start at 1
/// and only grow, wrapping to 1 after the largest, so build 0, the tag `AppKit` gives an
/// untagged item, never names an installed menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Build(i64);

impl Build {
    /// The build that follows this one. At ten rebuilds a second the wrap is over 400,000
    /// years away, so a tag of a replaced menu never meets a live build that reused its
    /// number.
    pub(crate) fn after(self) -> Self {
        if self.0 >= MAX_BUILD {
            Self(1)
        } else {
            Self(self.0 + 1)
        }
    }
}

/// A menu item's native tag: its menu's build in the high 47 bits and its row in the low
/// 16. Always non-negative.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tag(i64);

impl Tag {
    /// The tag of `row` in the menu of `build`.
    #[cfg_attr(
        not(any(test, feature = "test-support", target_os = "macos")),
        expect(
            dead_code,
            reason = "only a platform that shows menus reads it: AppKit, and Recorded in tests"
        )
    )]
    pub(crate) fn new(build: Build, row: RowIndex) -> Self {
        Self((build.0 << ROW_BITS) | i64::from(row.0))
    }

    /// A tag read back from a native menu item, or `None` when it is negative, which no
    /// tag this module makes is.
    pub(crate) fn from_native(raw: i64) -> Option<Self> {
        (raw >= 0).then_some(Self(raw))
    }

    /// The value to give the native menu item.
    #[cfg_attr(
        not(any(test, feature = "test-support", target_os = "macos")),
        expect(
            dead_code,
            reason = "only a platform that shows menus reads it: AppKit, and Recorded in tests"
        )
    )]
    pub(crate) fn get(self) -> i64 {
        self.0
    }

    /// The build in the high 47 bits.
    pub(crate) fn build(self) -> Build {
        Build(self.0 >> ROW_BITS)
    }

    /// The row in the low 16 bits.
    pub(crate) fn row(self) -> RowIndex {
        #[expect(
            clippy::cast_sign_loss,
            reason = "a tag is non-negative, and the mask keeps its low 16 bits"
        )]
        RowIndex((self.0 & 0xFFFF) as u16)
    }
}

/// A slot's position among the installed items, counted from the first declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SlotIndex(pub(crate) usize);

/// One platform change [`Installed::update`] asks for. The platform reads what to show
/// from [`Installed::slot`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlotChange {
    /// A new item after the others: show its chrome and a menu of its rows under its
    /// build.
    Create(SlotIndex),
    /// Show the item's new chrome.
    Chrome(SlotIndex),
    /// Replace the item's menu with one of its rows under its new build.
    Menu(SlotIndex),
    /// Remove the item, which was the last one. Removals come last, from the end.
    Remove(SlotIndex),
}

/// An item native shows, with the build of its menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InstalledSlot {
    slot: Slot,
    build: Build,
}

impl InstalledSlot {
    /// What the item shows in the bar.
    pub(crate) fn chrome(&self) -> &Chrome {
        self.slot.chrome()
    }

    /// The rows of the installed menu.
    #[cfg_attr(
        not(any(test, feature = "test-support", target_os = "macos")),
        expect(
            dead_code,
            reason = "only a platform that shows menus reads it: AppKit, and Recorded in tests"
        )
    )]
    pub(crate) fn rows(&self) -> &[Row] {
        self.slot.rows()
    }

    /// The table a choice resolves through; it may be newer than the menu's rows, never
    /// of another shape.
    pub(crate) fn selections(&self) -> &[Selection] {
        self.slot.selections()
    }

    /// The build of the installed menu.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the model's tests read it; the bar reads one slot through its tags"
        )
    )]
    pub(crate) fn build(&self) -> Build {
        self.build
    }

    /// The tag to give the menu item of `row`.
    #[cfg_attr(
        not(any(test, feature = "test-support", target_os = "macos")),
        expect(
            dead_code,
            reason = "only a platform that shows menus reads it: AppKit, and Recorded in tests"
        )
    )]
    pub(crate) fn tag(&self, row: RowIndex) -> Tag {
        Tag::new(self.build, row)
    }
}

/// The items native shows, and the builds handed out so far, for the life of the process.
#[derive(Debug, Default)]
pub(crate) struct Installed {
    slots: Vec<InstalledSlot>,
    last_build: Build,
}

impl Installed {
    /// Makes `model` the installed state and returns the platform changes that show it,
    /// in order: per kept slot its chrome, then its menu; then new slots in order; then
    /// removed slots from the end. A kept slot whose rows are unchanged keeps its build
    /// and native menu, and takes the new table. Linear in the rows.
    pub(crate) fn update(&mut self, model: StatusModel) -> Vec<SlotChange> {
        let mut changes = Vec::new();
        let kept = model.slots.len();
        let mut incoming = model.slots.into_iter();
        for (index, installed) in self.slots.iter_mut().enumerate() {
            let Some(slot) = incoming.next() else {
                break;
            };
            if installed.slot.chrome != slot.chrome {
                changes.push(SlotChange::Chrome(SlotIndex(index)));
            }
            if installed.slot.rows != slot.rows {
                self.last_build = self.last_build.after();
                installed.build = self.last_build;
                changes.push(SlotChange::Menu(SlotIndex(index)));
            }
            installed.slot = slot;
        }
        for slot in incoming {
            self.last_build = self.last_build.after();
            changes.push(SlotChange::Create(SlotIndex(self.slots.len())));
            self.slots.push(InstalledSlot {
                slot,
                build: self.last_build,
            });
        }
        while self.slots.len() > kept {
            self.slots.pop();
            changes.push(SlotChange::Remove(SlotIndex(self.slots.len())));
        }
        changes
    }

    /// The installed items, in order.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the model's tests read it; the bar reads one slot through its tags"
        )
    )]
    pub(crate) fn slots(&self) -> &[InstalledSlot] {
        &self.slots
    }

    /// Whether no item is installed.
    pub(crate) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// The installed items with their chrome kept and the stopped menu: what a session
    /// that stopped before a declaration of its own took them over shows (TRAY-1).
    pub(crate) fn stopped(&self, app_name: &str) -> StatusModel {
        StatusModel {
            slots: self
                .slots
                .iter()
                .map(|installed| stopped_slot(installed.slot.chrome.clone(), app_name))
                .collect(),
            state: SessionState::Stopped,
        }
    }

    /// The installed item at `slot`, or `None` past the last.
    pub(crate) fn slot(&self, slot: SlotIndex) -> Option<&InstalledSlot> {
        self.slots.get(slot.0)
    }

    /// What a choice of the menu item tagged `tag` does now, or `None` when its menu was
    /// replaced or removed or its row has no entry.
    pub(crate) fn resolve(&self, tag: Tag) -> Option<Selection> {
        let build = tag.build();
        let slot = self.slots.iter().find(|slot| slot.build == build)?;
        slot.selections().get(usize::from(tag.row().0)).copied()
    }
}
