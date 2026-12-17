//! Identity lookup of a GPUI window's `AppKit` objects, and what Dekto changes in its title bar.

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

/// Reads the painted close-button height on the main thread, before first paint.
pub(crate) fn close_button_height(window: &Window) -> Option<f32> {
    let native = native_window(window)?;
    let button = native
        .window
        .standardWindowButton(objc2_app_kit::NSWindowButton::CloseButton)?;
    Some(f32::from(gpui::Pixels::from(button.frame().size.height)))
}

/// Copies live control frames into owned window-relative logical-point metrics.
pub(crate) fn traffic_light_frames(
    window: &Window,
) -> Option<[crate::application::environment::ButtonFrame; 3]> {
    use crate::application::environment::ButtonFrame;
    use objc2_app_kit::NSWindowButton;
    let native = native_window(window)?;
    let frame = |kind| {
        let button = native.window.standardWindowButton(kind)?;
        // Conversion includes titlebar-container offsets; absolute screen frames are irrelevant.
        let rect = button.convertRect_toView(button.bounds(), None);
        Some(ButtonFrame {
            x: rect.origin.x,
            width: rect.size.width,
        })
    };
    Some([
        frame(NSWindowButton::CloseButton)?,
        frame(NSWindowButton::MiniaturizeButton)?,
        frame(NSWindowButton::ZoomButton)?,
    ])
}

/// Lays `wash` over the hosting window's title bar, or takes it away for `None`, on the
/// GPUI main thread (hue-11f). A test window needs no platform effect.
pub(crate) fn wash_titlebar(window: &Window, wash: Option<gpui::Hsla>) {
    if let Some(native) = native_window(window) {
        titlebar::wash(&native.window, &native.view, wash);
    }
}

/// Whether the frame GPUI draws in `window` now is presented in the Core Animation
/// transaction that ends the main thread's turn, with every change of an `AppKit` view
/// (hue-14). GPUI sets its Metal layer so while `AppKit` has the view display itself
/// (`gpui_macos/src/window.rs`, `display_layer`). A layer that cannot say is not.
/// `true` without an `AppKit` view.
pub(crate) fn presents_with_transaction(window: &Window) -> bool {
    native_window(window).is_none_or(|native| display::presents_with_transaction(&native.view))
}

/// Has `AppKit` display GPUI's view as the main thread's turn ends, which draws a frame if
/// something asks for one by then (hue-14). Returns whether there is such a view.
pub(crate) fn display_view(window: &Window) -> bool {
    // Never `displayIfNeeded`: GPUI may hold the app now, and a second display would follow
    // as the turn ends.
    native_window(window).is_some_and(|native| {
        native.view.setNeedsDisplay(true);
        true
    })
}

/// How GPUI's view presents the frame it draws.
pub(crate) mod display {
    #![expect(
        unsafe_code,
        reason = "the binding of `NSView.layer` and those of `CAMetalLayer` are in a crate Dekto does not depend on"
    )]

    use objc2::{msg_send, rc::Retained, runtime::AnyObject, sel};
    use objc2_app_kit::NSView;

    /// Whether `view`'s layer presents in the transaction of the current turn.
    pub(crate) fn presents_with_transaction(view: &NSView) -> bool {
        // SAFETY: `@property (nullable, strong) CALayer *layer` (`NSView.h`) takes nothing and
        // returns an object its caller does not own, which `msg_send!` retains.
        let layer: Option<Retained<AnyObject>> = unsafe { msg_send![view, layer] };
        layer.is_some_and(|layer| {
            // SAFETY: `-(BOOL)respondsToSelector:(SEL)aSelector` (`NSObject.h`), which every
            // layer has as an `NSObject`.
            let known: bool =
                unsafe { msg_send![&layer, respondsToSelector: sel!(presentsWithTransaction)] };
            if !known {
                return false;
            }
            // SAFETY: `@property BOOL presentsWithTransaction` (`CAMetalLayer.h`), which the
            // layer just said it has.
            unsafe { msg_send![&layer, presentsWithTransaction] }
        })
    }
}

/// The view that dims a standard title bar behind an open sheet.
///
/// It is a subview of the title bar, found through public accessors alone:
/// `standardWindowButton:` and that button's `superview`. It lies just below the lowest
/// window button, and so over the title, a toolbar and a tab bar and under the buttons,
/// where `AppKit`'s own wash for a sheet lies. A title bar that is not built that way is
/// left as it is.
pub(crate) mod titlebar {
    #![expect(
        unsafe_code,
        reason = "a view the pointer passes through needs a defined class, and `superview` and a colour in the window's own colour space have only unsafe bindings"
    )]

    use gpui::{Hsla, Rgba};
    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    };
    use objc2_app_kit::{
        NSAutoresizingMaskOptions, NSColor, NSCompositingOperation, NSRectFillUsingOperation,
        NSView, NSWindow, NSWindowButton, NSWindowOrderingMode,
    };
    use objc2_foundation::{NSPoint, NSRect};
    use std::{
        cell::Cell,
        ptr::{self, NonNull},
    };

    /// How far apart two edges may be, in points, and still count as one: less than a pixel
    /// of any display.
    const SAME_EDGE: f64 = 0.25;

    define_class!(
        // SAFETY: `NSView` allows subclassing and needs nothing of a subclass that keeps its
        // designated initializer, and this class does not implement `Drop`; objc2 drops its
        // ivars when the object is deallocated.
        #[unsafe(super(NSView))]
        #[thread_kind = MainThreadOnly]
        #[name = "DektoTitlebarWash"]
        #[ivars = Cell<Rgba>]
        /// Fills itself with its ivar, whose alpha is 1. How much of the bar
        /// that covers is the view's `alphaValue`, so a fade redraws nothing.
        struct Strip;

        impl Strip {
            // SAFETY: `-(void)drawRect:(NSRect)dirtyRect` (`NSView.h`).
            #[unsafe(method(drawRect:))]
            fn draw_rect(&self, _dirty: NSRect) {
                self.color().set();
                // Over, not `NSRectFill`'s copy: without a layer of its own the view draws
                // into the bar's.
                NSRectFillUsingOperation(self.bounds(), NSCompositingOperation::SourceOver);
            }

            // SAFETY: `-(nullable NSView *)hitTest:(NSPoint)point` (`NSView.h`), which
            // returns an object its caller does not own, as `method_id` makes it.
            #[unsafe(method_id(hitTest:))]
            fn hit_test(&self, _point: NSPoint) -> Option<Retained<NSView>> {
                // Every click, drag and double click reaches what lies below.
                None
            }

            // SAFETY: `@property (readonly) BOOL mouseDownCanMoveWindow` (`NSView.h`).
            #[unsafe(method(mouseDownCanMoveWindow))]
            fn mouse_down_can_move_window(&self) -> bool {
                true
            }
        }
    );

    impl Strip {
        fn new(frame: NSRect, mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(Cell::default());
            // SAFETY: `initWithFrame:` is `NSView`'s designated initializer, takes one
            // `NSRect` and returns the object it was sent to; the ivars are already set.
            let strip: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
            strip.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            strip
        }

        /// The fill in the window's own colour space. GPUI's layer has none, which Core
        /// Animation does not convert (`CAMetalLayer.h`, `colorspace`), so the page's wash
        /// reaches the display as the numbers it is, and this one must too: a colour tagged
        /// sRGB would be converted, and differ at the seam on a display of another gamma.
        fn color(&self) -> Retained<NSColor> {
            let Rgba { r, g, b, a } = self.ivars().get();
            let [red, green, blue, alpha] = [r, g, b, a].map(f64::from);
            let Some(space) = self.window().and_then(|window| window.colorSpace()) else {
                return NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, alpha);
            };
            if space.numberOfColorComponents() != 3 {
                return NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, alpha);
            }
            let mut components = [red, green, blue, alpha];
            // SAFETY: the pointer is to the four numbers above, three for the space and one
            // for alpha as counted, which outlive the call; `AppKit` copies them.
            unsafe {
                NSColor::colorWithColorSpace_components_count(
                    &space,
                    NonNull::from(&mut components).cast(),
                    4,
                )
            }
        }

        fn show(&self, wash: Hsla) {
            let fill = Rgba::from(wash.alpha(1.0));
            if self.ivars().replace(fill) != fill {
                self.setNeedsDisplay(true);
            }
            self.setAlphaValue(f64::from(wash.a));
        }
    }

    /// Lays `wash` over `window`'s title bar, or takes it away for `None`. `content` is the
    /// view the page is drawn in. Calling it again changes only what differs. A wash of alpha
    /// 0 leaves its view in the bar, which `AppKit` draws as the turn ends, so that a later
    /// call has only its `alphaValue` to change (hue-15).
    pub(crate) fn wash(window: &NSWindow, content: &NSView, wash: Option<Hsla>) {
        let buttons: Vec<Retained<NSView>> = [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ]
        .into_iter()
        .filter_map(|kind| window.standardWindowButton(kind))
        .map(|button| Retained::into_super(Retained::into_super(button)))
        .collect();
        let Some(bar) = buttons.first().and_then(|button| superview(button)) else {
            return;
        };
        // Looked for, not kept: a surface that ended cannot leave one behind.
        let shown = bar
            .subviews()
            .iter()
            .find_map(|view| view.downcast::<Strip>().ok());
        let Some(wash) = wash else {
            if let Some(strip) = shown {
                strip.removeFromSuperview();
            }
            return;
        };
        let strip = match shown {
            Some(strip) => strip,
            None if is_titlebar(&bar, window, content) => Strip::new(bar.bounds(), bar.mtm()),
            None => return,
        };
        strip.show(wash);
        // `AppKit` takes its title out and puts it back just below the close button, over the
        // strip, when the appearance changes, in a layout pass that may still be due.
        bar.layoutSubtreeIfNeeded();
        let views = bar.subviews().to_vec();
        let place = |wanted: &NSView| {
            views
                .iter()
                .position(|view| Retained::as_ptr(view) == ptr::from_ref(wanted))
        };
        // One of them is in the bar: its superview is how the bar was found.
        let lowest = buttons.iter().filter_map(|button| place(button)).min();
        if let Some(lowest) = lowest
            && place(&strip).map(|index| index + 1) != Some(lowest)
        {
            bar.addSubview_positioned_relativeTo(
                &strip,
                NSWindowOrderingMode::Below,
                views.get(lowest).map(|view| &**view),
            );
        }
    }

    /// The view `view` lies in.
    pub(crate) fn superview(view: &NSView) -> Option<Retained<NSView>> {
        // SAFETY: a view does not retain its superview but clears the reference when that one
        // goes, on the main thread, where every `NSView` is; the binding retains what it returns.
        unsafe { view.superview() }
    }

    /// Whether `bar` is a title bar a wash may cover: as wide as the window it is in, and
    /// above `content`. A bar `AppKit` took into a window of its own, as in full screen, lies
    /// over no content of ours.
    fn is_titlebar(bar: &NSView, window: &NSWindow, content: &NSView) -> bool {
        let Some(host) = bar.window() else {
            return false;
        };
        let content = (Retained::as_ptr(&host) == ptr::from_ref(window))
            .then(|| content.convertRect_toView(content.bounds(), None));
        covers_titlebar(
            bar.convertRect_toView(bar.bounds(), None),
            host.frame().size.width,
            content,
        )
    }

    /// [`is_titlebar`]'s rule on rectangles in the window's coordinates, whose y runs up.
    pub(crate) fn covers_titlebar(bar: NSRect, width: f64, content: Option<NSRect>) -> bool {
        bar.size.height > SAME_EDGE
            && bar.origin.x.abs() <= SAME_EDGE
            && (bar.size.width - width).abs() <= SAME_EDGE
            && content.is_none_or(|content| {
                bar.origin.y >= content.origin.y + content.size.height - SAME_EDGE
            })
    }
}
