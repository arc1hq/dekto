//! The `AppKit` status items (TRAY-1): one `NSStatusItem` per installed slot, its button
//! showing the slot's chrome and its `NSMenu` built from the slot's rows.
//!
//! Every choosable menu item, in every menu ever built, has the same target: one
//! `DektoStatusMenuTarget` that lives as long as the platform, which the process's
//! [`super::StatusBar`] holds. A menu item does not retain its target, so one long-lived
//! target means a menu the person keeps open after it was replaced still messages a live
//! object. The target's `select:` does one thing: it offers the item's tag to the bar's
//! bounded queue ([`Offers`]) and returns, so no `AppKit` callback calls into GPUI or JS.
//! The bar's foreground task resolves the tag, and a tag of a replaced menu resolves to
//! nothing.
//!
//! What a button shows follows plain rules ([`shown_title`], [`image_position`],
//! [`symbol_name`]) tested without `AppKit`; menus and buttons are checked on the main
//! thread by `dekto-gpui-platform-status-menu`, which builds an unattached menu and never
//! touches the status bar.

#![expect(
    unsafe_code,
    reason = "a menu target needs a defined class and the unsafe setTarget/setAction"
)]

use super::model::{Chrome, InstalledSlot, Row, SlotIndex, Tag};
use super::{Offers, StatusPlatform};
use dekto_core::StatusIcon;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject},
    sel,
};
use objc2_app_kit::{
    NSAccessibility as _, NSButton, NSCellImagePosition, NSControlStateValueOff,
    NSControlStateValueOn, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::NSString;
use std::cell::RefCell;

/// What an item shows when neither an image nor any text would: only an empty app name
/// leads there, and an empty item has no width, so its menu could never open.
pub(crate) const LAST_RESORT_TITLE: &str = "Dekto";

/// The menu target's state: where it offers chosen tags.
pub(crate) struct TargetIvars {
    offers: Offers,
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements, and this class does not
    // implement `Drop`; objc2 drops its ivars when the object is deallocated. The class
    // is main-thread-only, as the `NSMenuItem`s it reads are: it is made with a
    // `MainThreadMarker` and is only the target of menu items, whose actions `AppKit`
    // sends on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DektoStatusMenuTarget"]
    #[ivars = TargetIvars]
    pub(crate) struct Target;

    impl Target {
        // SAFETY: `NSMenu` sends an item's action as `-(void)select:(id)sender` with the
        // item as the sender (`NSMenuItem.h`, `action`): one object argument, no
        // result. The argument is taken as an optional untyped object and checked
        // before use, so any sender, nil included, is sound.
        #[unsafe(method(select:))]
        fn select(&self, sender: Option<&AnyObject>) {
            let Some(item) = sender.and_then(AnyObject::downcast_ref::<NSMenuItem>) else {
                return;
            };
            // Every tag this module gives is a non-negative `NSInteger`; anything else
            // resolves to nothing in the bar.
            if let Ok(tag) = i64::try_from(item.tag()) {
                self.ivars().offers.offer(tag);
            }
        }
    }
);

impl Target {
    /// A target that offers every chosen item's tag to `offers`.
    pub(crate) fn new(offers: Offers, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetIvars { offers });
        // SAFETY: `init` is `NSObject`'s designated initializer and returns the object
        // it was sent to, fully initialized; the ivars are already set.
        unsafe { msg_send![super(this), init] }
    }
}

/// The SF Symbols name an icon shows now, or `None`. An asset icon shows no image yet,
/// so the item shows its text instead (TRAY-1's fallback).
pub(crate) fn symbol_name(icon: Option<&StatusIcon>) -> Option<&str> {
    match icon {
        Some(StatusIcon::Symbol { symbol }) => Some(symbol),
        Some(StatusIcon::Bundle { .. }) | None => None,
    }
}

/// The text a button shows beside its image, or alone. With an image it is the declared
/// title, if any. Without one it is never empty: the title, else the app's name, else
/// [`LAST_RESORT_TITLE`].
pub(crate) fn shown_title(chrome: &Chrome, has_image: bool) -> Option<&str> {
    if has_image {
        return chrome.title.as_deref();
    }
    if chrome.fallback_title.trim().is_empty() {
        Some(LAST_RESORT_TITLE)
    } else {
        Some(&chrome.fallback_title)
    }
}

/// Where a button draws its image: before the title when it has both, alone without a
/// title, and not at all without an image.
pub(crate) fn image_position(has_image: bool, has_title: bool) -> NSCellImagePosition {
    match (has_image, has_title) {
        (true, true) => NSCellImagePosition::ImageLeading,
        (true, false) => NSCellImagePosition::ImageOnly,
        (false, _) => NSCellImagePosition::NoImage,
    }
}

/// The `NSInteger` an item's tag becomes.
fn native_tag(tag: Tag) -> isize {
    isize::try_from(tag.get()).unwrap_or_else(|_| {
        unreachable!("macOS targets are 64-bit, so an NSInteger holds every tag")
    })
}

/// Shows `chrome` on `button`, replacing everything a previous chrome set: the image,
/// the title, their positions, the tooltip and the accessibility label. A symbol image is
/// a template, drawn in the menu bar's own ink.
pub(crate) fn apply_chrome(button: &NSButton, chrome: &Chrome) {
    let label = chrome.label.as_deref().map(NSString::from_str);
    let image = symbol_name(chrome.icon.as_ref()).and_then(|symbol| {
        NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(symbol),
            label.as_deref(),
        )
    });
    let title = shown_title(chrome, image.is_some());
    button.setImage(image.as_deref());
    button.setTitle(&NSString::from_str(title.unwrap_or("")));
    button.setImagePosition(image_position(image.is_some(), title.is_some()));
    button.setToolTip(chrome.tooltip.as_deref().map(NSString::from_str).as_deref());
    button.setAccessibilityLabel(label.as_deref());
}

fn new_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    // Enabled states are the declaration's, never inferred from the target.
    menu.setAutoenablesItems(false);
    menu
}

fn titled_item(label: &str, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    let item = NSMenuItem::new(mtm);
    item.setTitle(&NSString::from_str(label));
    item
}

/// The menu of `slot`'s rows, or `None` when it has none. A row with a table entry is
/// enabled, tagged with its slot's build and row, and sends `select:` to `target`; a row
/// without one is disabled and sends nothing. Linear in the rows.
pub(crate) fn menu(
    slot: &InstalledSlot,
    target: &Target,
    mtm: MainThreadMarker,
) -> Option<Retained<NSMenu>> {
    if slot.rows().is_empty() {
        return None;
    }
    let root = new_menu(mtm);
    let mut current = root.clone();
    let mut parents: Vec<Retained<NSMenu>> = Vec::new();
    for row in slot.rows() {
        match row {
            Row::Item {
                label,
                checked,
                row,
            } => {
                let item = titled_item(label, mtm);
                item.setState(if *checked {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
                if let Some(row) = row {
                    item.setTag(native_tag(slot.tag(*row)));
                    // SAFETY: `target` implements `select:` with the signature `NSMenu`
                    // sends (see `Target`). A menu item does not retain its target; the
                    // target belongs to the platform, which outlives every menu it
                    // installed (`AppKit` removes its items before releasing it).
                    unsafe { item.setTarget(Some(target)) };
                    // SAFETY: `select:` takes the sender and returns nothing, as an
                    // action must.
                    unsafe { item.setAction(Some(sel!(select:))) };
                    item.setEnabled(true);
                } else {
                    item.setEnabled(false);
                }
                current.addItem(&item);
            }
            Row::Separator => current.addItem(&NSMenuItem::separatorItem(mtm)),
            Row::SubmenuStart { label } => {
                let item = titled_item(label, mtm);
                let submenu = new_menu(mtm);
                submenu.setTitle(&NSString::from_str(label));
                item.setSubmenu(Some(&submenu));
                current.addItem(&item);
                parents.push(std::mem::replace(&mut current, submenu));
            }
            Row::SubmenuEnd => {
                current = parents.pop().unwrap_or_else(|| {
                    unreachable!("the model brackets every submenu with its start and end")
                });
            }
        }
    }
    debug_assert!(
        parents.is_empty(),
        "the model closes every submenu it opens"
    );
    Some(root)
}

/// The status items `AppKit` shows. Made and used on the main thread only.
pub(crate) struct AppKit {
    mtm: MainThreadMarker,
    /// The shown items, in slot order.
    items: RefCell<Vec<Retained<NSStatusItem>>>,
    /// The one target of every menu item (see the module doc).
    target: Retained<Target>,
}

impl AppKit {
    /// A platform whose menus offer chosen tags to `offers`.
    pub(crate) fn new(offers: Offers, mtm: MainThreadMarker) -> Self {
        Self {
            mtm,
            items: RefCell::default(),
            target: Target::new(offers, mtm),
        }
    }

    fn item(&self, index: SlotIndex) -> Retained<NSStatusItem> {
        self.items
            .borrow()
            .get(index.0)
            .cloned()
            .unwrap_or_else(|| unreachable!("the bar changes only items it created"))
    }

    fn show_chrome(&self, item: &NSStatusItem, chrome: &Chrome) {
        // An item made with a length and given no custom view always has a button
        // (`NSStatusItem.h`); without one there is nothing to draw into.
        if let Some(button) = item.button(self.mtm) {
            apply_chrome(&button, chrome);
        }
    }

    fn show_menu(&self, item: &NSStatusItem, slot: &InstalledSlot) {
        item.setMenu(menu(slot, &self.target, self.mtm).as_deref());
    }
}

impl StatusPlatform for AppKit {
    fn create(&self, index: SlotIndex, slot: &InstalledSlot) {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        self.show_chrome(&item, slot.chrome());
        self.show_menu(&item, slot);
        let mut items = self.items.borrow_mut();
        debug_assert_eq!(index.0, items.len(), "items are created after the others");
        items.push(item);
    }

    fn set_chrome(&self, index: SlotIndex, chrome: &Chrome) {
        self.show_chrome(&self.item(index), chrome);
    }

    fn set_menu(&self, index: SlotIndex, slot: &InstalledSlot) {
        self.show_menu(&self.item(index), slot);
    }

    fn remove(&self, index: SlotIndex) {
        let item = self
            .items
            .borrow_mut()
            .pop()
            .unwrap_or_else(|| unreachable!("the bar removes only items it created"));
        debug_assert_eq!(
            index.0,
            self.items.borrow().len(),
            "items are removed from the end"
        );
        NSStatusBar::systemStatusBar().removeStatusItem(&item);
    }
}

impl Drop for AppKit {
    /// Removes every shown item before the target is released, so no menu is left that
    /// could message it.
    fn drop(&mut self) {
        let bar = NSStatusBar::systemStatusBar();
        for item in self.items.get_mut().drain(..) {
            item.setMenu(None);
            bar.removeStatusItem(&item);
        }
    }
}
