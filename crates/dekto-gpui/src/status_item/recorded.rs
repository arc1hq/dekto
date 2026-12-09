//! A status platform that shows nothing and keeps what it was asked to show, built only
//! from the calls it received, so a test sees the platform's view of the items and the
//! calls that made it.
//!
//! It knows every SF Symbol except the names in Dekto's own namespace,
//! [`UNKNOWN_SYMBOL_PREFIX`], which no system has, so a test can declare an unknown one.

use super::model::{Chrome, InstalledSlot, Row, SlotIndex};
use super::{ChromeShown, StatusPlatform};
use dekto_core::StatusIcon;
use std::cell::RefCell;

/// The start of every SF Symbols name the recorded platform does not know.
pub const UNKNOWN_SYMBOL_PREFIX: &str = "dekto.";

/// The image an item's button shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusImage {
    /// The declared SF Symbol.
    Symbol(String),
    /// The declared bundle PNG, loaded.
    Pixels {
        /// Its width in pixels.
        width: u32,
        /// Its height in pixels.
        height: u32,
    },
}

/// A menu item's native tag, as the platform gave it to the item. Offering it
/// ([`crate::headless::Headless::select_status`]) is what choosing the item does, even
/// after its menu was replaced, as a menu the person kept open still can.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusTag(pub(crate) i64);

impl StatusTag {
    /// The tag's value, as the native menu item carries it.
    #[must_use]
    pub fn get(self) -> i64 {
        self.0
    }
}

/// One row of a shown menu, in document order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusRow {
    /// A line of text, enabled exactly when it has a tag.
    Item {
        /// The text.
        label: String,
        /// Whether a checkmark shows.
        checked: bool,
        /// The tag choosing it offers; `None` for a disabled row.
        tag: Option<StatusTag>,
    },
    /// A separator line.
    Separator,
    /// Opens a submenu holding the rows up to its matching [`StatusRow::SubmenuEnd`].
    SubmenuStart {
        /// The submenu's label.
        label: String,
    },
    /// Closes the innermost open submenu.
    SubmenuEnd,
}

/// One status item as the platform shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusItemShown {
    /// The declared icon.
    pub icon: Option<dekto_core::StatusIcon>,
    /// The image the button shows; `None` while it shows only text: without an icon, with
    /// an unknown symbol, and while a bundle icon loads or after it failed.
    pub image: Option<StatusImage>,
    /// The declared title.
    pub title: Option<String>,
    /// The declared hover text.
    pub tooltip: Option<String>,
    /// The declared accessibility label.
    pub label: Option<String>,
    /// What shows while the icon loads or after it failed: the title, else the app's
    /// name.
    pub fallback_title: String,
    /// The menu a click opens; empty when the item has none.
    pub menu: Vec<StatusRow>,
}

/// One call the platform received, naming the item by its position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusCall {
    /// A new item after the others.
    Create(usize),
    /// An item's new chrome.
    Chrome(usize),
    /// An item's new menu.
    Menu(usize),
    /// The last item removed.
    Remove(usize),
}

/// Keeps the shown items and every call, in order.
#[derive(Default)]
pub(crate) struct Recorded {
    shown: RefCell<Vec<StatusItemShown>>,
    calls: RefCell<Vec<StatusCall>>,
}

impl Recorded {
    /// The items shown now, in order.
    pub(crate) fn shown(&self) -> Vec<StatusItemShown> {
        self.shown.borrow().clone()
    }

    /// The calls received since the previous take.
    pub(crate) fn take_calls(&self) -> Vec<StatusCall> {
        self.calls.take()
    }

    fn change(&self, index: SlotIndex, change: impl FnOnce(&mut StatusItemShown)) {
        let mut shown = self.shown.borrow_mut();
        let item = shown
            .get_mut(index.0)
            .unwrap_or_else(|| unreachable!("the bar changes only items it created"));
        change(item);
    }
}

/// What `chrome` shows as its image, and whether its symbol is known.
fn image(chrome: &Chrome) -> (Option<StatusImage>, ChromeShown) {
    match (&chrome.icon, &chrome.pixels) {
        (Some(StatusIcon::Symbol { symbol }), _) if symbol.starts_with(UNKNOWN_SYMBOL_PREFIX) => {
            (None, ChromeShown::UnknownSymbol)
        }
        (Some(StatusIcon::Symbol { symbol }), _) => (
            Some(StatusImage::Symbol(symbol.clone())),
            ChromeShown::AsDeclared,
        ),
        (Some(StatusIcon::Bundle { .. }), Some(pixels)) => (
            Some(StatusImage::Pixels {
                width: pixels.width(),
                height: pixels.height(),
            }),
            ChromeShown::AsDeclared,
        ),
        (Some(StatusIcon::Bundle { .. }) | None, _) => (None, ChromeShown::AsDeclared),
    }
}

fn set_chrome(item: &mut StatusItemShown, chrome: &Chrome) -> ChromeShown {
    let (image, shown) = image(chrome);
    item.image = image;
    item.icon.clone_from(&chrome.icon);
    item.title.clone_from(&chrome.title);
    item.tooltip.clone_from(&chrome.tooltip);
    item.label.clone_from(&chrome.label);
    item.fallback_title.clone_from(&chrome.fallback_title);
    shown
}

/// The rows of `slot`'s menu as the platform shows them, each with the tag it carries.
pub(crate) fn menu(slot: &InstalledSlot) -> Vec<StatusRow> {
    slot.rows()
        .iter()
        .map(|row| match row {
            Row::Item {
                label,
                checked,
                row,
            } => StatusRow::Item {
                label: label.clone(),
                checked: *checked,
                tag: row.map(|row| StatusTag(slot.tag(row).get())),
            },
            Row::Separator => StatusRow::Separator,
            Row::SubmenuStart { label } => StatusRow::SubmenuStart {
                label: label.clone(),
            },
            Row::SubmenuEnd => StatusRow::SubmenuEnd,
        })
        .collect()
}

impl StatusPlatform for Recorded {
    fn create(&self, index: SlotIndex, slot: &InstalledSlot) -> ChromeShown {
        let mut item = StatusItemShown {
            icon: None,
            image: None,
            title: None,
            tooltip: None,
            label: None,
            fallback_title: String::new(),
            menu: menu(slot),
        };
        let symbol = set_chrome(&mut item, slot.chrome());
        let mut shown = self.shown.borrow_mut();
        debug_assert_eq!(index.0, shown.len(), "items are created after the others");
        shown.push(item);
        self.calls.borrow_mut().push(StatusCall::Create(index.0));
        symbol
    }

    fn set_chrome(&self, index: SlotIndex, chrome: &Chrome) -> ChromeShown {
        let mut symbol = ChromeShown::AsDeclared;
        self.change(index, |item| symbol = set_chrome(item, chrome));
        self.calls.borrow_mut().push(StatusCall::Chrome(index.0));
        symbol
    }

    fn set_menu(&self, index: SlotIndex, slot: &InstalledSlot) {
        self.change(index, |item| item.menu = menu(slot));
        self.calls.borrow_mut().push(StatusCall::Menu(index.0));
    }

    fn remove(&self, index: SlotIndex) {
        let mut shown = self.shown.borrow_mut();
        debug_assert_eq!(index.0 + 1, shown.len(), "items are removed from the end");
        shown.pop();
        self.calls.borrow_mut().push(StatusCall::Remove(index.0));
    }
}
