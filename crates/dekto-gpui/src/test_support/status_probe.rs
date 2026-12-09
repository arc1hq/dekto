//! The `AppKit` status item code without a status bar (TRAY-1): menus and buttons built
//! exactly as the production platform builds them, but unattached, so nothing shows and
//! no `NSStatusItem` is made. `AppKit` objects need the main thread, where no libtest test
//! runs, so `dekto-gpui-platform-status-menu` uses this from its own `main`.

use crate::headless::{StatusRow, StatusTag};
use crate::status_item::model::{IconPixels, Installed, SessionState, SlotIndex, StatusModel};
use crate::status_item::{ChromeShown, STATUS_SELECTION_QUEUE, native, queue, recorded};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSButton, NSMenu};

/// How many chosen tags the selection queue holds before it drops the next.
pub const SELECTION_QUEUE: usize = STATUS_SELECTION_QUEUE;

/// One declaration installed as the status bar installs it, with a menu target that
/// offers to a queue of [`SELECTION_QUEUE`] tags this probe drains.
pub struct StatusItemProbe {
    installed: Installed,
    target: Retained<native::Target>,
    chosen: async_channel::Receiver<i64>,
}

impl StatusItemProbe {
    /// Installs `items`, a declaration that must pass
    /// [`dekto_core::StatusItems::validate`], for an app named `app_name` whose session
    /// runs.
    #[must_use]
    pub fn new(items: &dekto_core::StatusItems, app_name: &str, mtm: MainThreadMarker) -> Self {
        Self::with_icons(items, app_name, Vec::new(), mtm)
    }

    /// Installs `items` as [`StatusItemProbe::new`] does, with `icons` loaded: each
    /// bundle icon whose path is listed shows those pixels.
    #[must_use]
    pub fn with_icons(
        items: &dekto_core::StatusItems,
        app_name: &str,
        icons: Vec<(String, dekto_assets::DecodedImage)>,
        mtm: MainThreadMarker,
    ) -> Self {
        let loaded: Vec<(String, IconPixels)> = icons
            .into_iter()
            .map(|(path, image)| (path, IconPixels::new(image)))
            .collect();
        let mut model = StatusModel::new(items, app_name, SessionState::Running);
        model.show_icons(|path| {
            loaded
                .iter()
                .find(|(loaded, _)| loaded == path)
                .map(|(_, pixels)| pixels.clone())
        });
        let mut installed = Installed::default();
        installed.update(model);
        let (offers, chosen) = queue();
        Self {
            installed,
            target: native::Target::new(offers, mtm),
            chosen,
        }
    }

    /// A new unattached menu of item `slot`, as the platform builds it; `None` past the
    /// last item or when the item has no menu.
    #[must_use]
    pub fn menu(&self, slot: usize, mtm: MainThreadMarker) -> Option<Retained<NSMenu>> {
        let slot = self.installed.slot(SlotIndex(slot))?;
        native::menu(slot, &self.target, mtm)
    }

    /// The rows the model gives item `slot`'s menu, each with the tag choosing it
    /// offers; `None` past the last item.
    #[must_use]
    pub fn rows(&self, slot: usize) -> Option<Vec<StatusRow>> {
        self.installed.slot(SlotIndex(slot)).map(recorded::menu)
    }

    /// Shows item `slot`'s chrome on `button` as the platform shows it on a status item's
    /// button, replacing what it showed. `Some(false)` when the system has no symbol of
    /// the declared name, `Some(true)` otherwise, and `None` past the last item.
    pub fn apply_chrome(&self, slot: usize, button: &NSButton) -> Option<bool> {
        let slot = self.installed.slot(SlotIndex(slot))?;
        Some(native::apply_chrome(button, slot.chrome()) == ChromeShown::AsDeclared)
    }

    /// The tags the menu target offered since the last take, in order.
    #[must_use]
    pub fn take_offered(&self) -> Vec<StatusTag> {
        std::iter::from_fn(|| self.chosen.try_recv().ok())
            .map(StatusTag)
            .collect()
    }
}
