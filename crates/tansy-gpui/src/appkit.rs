//! Safe identity lookup of a GPUI window's `AppKit` objects.

use gpui::Window;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSApplication, NSView, NSWindow};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The matched GPUI view and the application window that hosts it.
pub(crate) struct NativeWindow {
    /// The application window hosting the matched view.
    pub(crate) window: Retained<NSWindow>,
    /// The view whose identity equals the raw window handle's view pointer.
    pub(crate) view: Retained<NSView>,
}

/// Finds the GPUI view by identity among the application's windows instead of
/// retaining the raw handle's pointer, so no `unsafe` is needed. GPUI adds that
/// view as a subview of its window's content view (`gpui_macos/src/window.rs`,
/// `addSubview: native_view`); the content view itself is also checked in case a
/// later GPUI installs it directly. Returns `None` without an `AppKit` view, such as
/// for GPUI's test window.
pub(crate) fn native_window(window: &Window) -> Option<NativeWindow> {
    // Fully qualified: the inherent `Window::window_handle` returns GPUI's own handle.
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return None;
    };
    let target = appkit.ns_view.as_ptr().cast_const();
    let main_thread = MainThreadMarker::new()?;
    NSApplication::sharedApplication(main_thread)
        .windows()
        .to_vec()
        .into_iter()
        .find_map(|native| {
            let content = native.contentView()?;
            let mut views = content.subviews().to_vec();
            views.push(content);
            let view = views
                .into_iter()
                .find(|view| Retained::as_ptr(view).cast::<std::ffi::c_void>() == target)?;
            Some(NativeWindow {
                window: native,
                view,
            })
        })
}

/// Changes only the hosting window's close button, on the GPUI main thread.
/// A test window or a window without a close button needs no platform effect.
pub(crate) fn close_button_enabled(window: &Window, enabled: bool) {
    if let Some(native) = native_window(window)
        && let Some(button) = native
            .window
            .standardWindowButton(objc2_app_kit::NSWindowButton::CloseButton)
    {
        button.setEnabled(enabled);
    }
}
