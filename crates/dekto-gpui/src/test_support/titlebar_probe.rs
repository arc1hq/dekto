//! The wash on a standard title bar without a window on the screen (hue-11f): real
//! `NSWindow`s that are never ordered in, washed through the production code and drawn into
//! a bitmap. `AppKit` windows need the main thread, where no libtest test runs, so
//! `dekto-gpui-platform-titlebar` uses this from its own `main`.

use crate::appkit::titlebar;
use crate::selection_colors::SelectionColors;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSAccessibility as _, NSAppearance, NSAppearanceCustomization as _, NSBitmapImageRep,
    NSColorSpace, NSView, NSViewController, NSWindow, NSWindowButton, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, ns_string};

/// How a probed window is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    /// A title bar above the content, as Dekto's standard one.
    Standard,
    /// The content reaches under the title bar, as under Dekto's transparent one.
    ContentBelow,
    /// No title bar at all.
    Bare,
}

/// The appearance a window is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// `AppKit`'s `NSAppearanceNameAqua`.
    Light,
    /// `AppKit`'s `NSAppearanceNameDarkAqua`.
    Dark,
}

/// A grey and how much of what is below it shows through, both from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wash {
    /// The fill's red, which its green and blue equal.
    pub grey: f64,
    /// How much of the fill covers what is below it.
    pub alpha: f64,
}

/// A title bar's drawing.
pub struct Shot {
    /// The red of each pixel from 0 to 255, in rows from the top; `None` where a window
    /// button draws.
    pub rows: Vec<Vec<Option<f64>>>,
    /// How many rows a point takes.
    pub scale: usize,
}

impl Shot {
    /// Every pixel outside the buttons, row by row.
    pub fn pixels(&self) -> impl Iterator<Item = f64> {
        self.rows.iter().flatten().flatten().copied()
    }
}

/// A window that is never on the screen.
pub struct TitlebarProbe {
    window: Retained<NSWindow>,
    look: Look,
}

impl TitlebarProbe {
    /// A window 400 by 100 points, titled, in `look`, laid out and drawn once.
    #[must_use]
    pub fn new(frame: Frame, look: Look, mtm: MainThreadMarker) -> Self {
        let page = NSViewController::new(mtm);
        page.setView(&NSView::new(mtm));
        // Titled, with all three buttons, resizable, and not on the screen.
        let window = NSWindow::windowWithContentViewController(&page);
        match frame {
            Frame::Standard => {}
            Frame::ContentBelow => {
                window.setStyleMask(window.styleMask() | NSWindowStyleMask::FullSizeContentView);
            }
            Frame::Bare => window.setStyleMask(NSWindowStyleMask::Borderless),
        }
        window.setContentSize(NSSize::new(400.0, 100.0));
        window.setTitle(ns_string!("Document title"));
        let mut probe = Self { window, look };
        probe.set_look(look);
        let _ = probe.shot();
        probe
    }

    /// Changes the window's appearance, as the system does, with no layout after it yet.
    pub fn set_look(&mut self, look: Look) {
        let name = match look {
            Look::Light => ns_string!("NSAppearanceNameAqua"),
            Look::Dark => ns_string!("NSAppearanceNameDarkAqua"),
        };
        self.look = look;
        self.window
            .setAppearance(NSAppearance::appearanceNamed(name).as_deref());
    }

    /// Puts the window on a display whose gamma is 1.8, where an sRGB grey is another number.
    pub fn set_other_gamma(&self) {
        self.window
            .setColorSpace(Some(&NSColorSpace::genericRGBColorSpace()));
    }

    /// Makes the content `width` points wide.
    pub fn set_width(&self, width: f64) {
        self.window.setContentSize(NSSize::new(width, 100.0));
    }

    /// Gives the production code [`Self::wash_of`] a sheet, or none.
    pub fn wash(&self, shown: Option<f32>) {
        if let Some(content) = self.window.contentView() {
            let wash = shown.map(|shown| self.backdrop(shown));
            titlebar::wash(&self.window, &content, wash);
        }
    }

    /// The wash of a sheet that is `shown` of the way in, from 0 to 1.
    #[must_use]
    pub fn wash_of(&self, shown: f32) -> Wash {
        let wash = self.backdrop(shown);
        Wash {
            grey: f64::from(gpui::Rgba::from(wash).r),
            alpha: f64::from(wash.a),
        }
    }

    fn backdrop(&self, shown: f32) -> gpui::Hsla {
        SelectionColors::FALLBACK
            .with_appearance(match self.look {
                Look::Light => gpui::WindowAppearance::Light,
                Look::Dark => gpui::WindowAppearance::Dark,
            })
            .sheet_backdrop
            .opacity(shown)
    }

    /// The window's views: its frame's, its title bar's, and theirs.
    #[must_use]
    pub fn views(&self) -> usize {
        fn count(view: &NSView) -> usize {
            1 + view
                .subviews()
                .iter()
                .map(|view| count(&view))
                .sum::<usize>()
        }
        self.frame().map_or(0, |frame| count(&frame))
    }

    /// Whether the title bar's view at `index` places from the lowest window button down is
    /// one assistive technology skips and the pointer passes through, which the wash is and
    /// what `AppKit` puts there is not.
    #[must_use]
    pub fn wash_below_buttons(&self) -> bool {
        let Some(bar) = self.bar() else {
            return false;
        };
        let buttons = self.buttons();
        let views = bar.subviews().to_vec();
        let lowest = views
            .iter()
            .position(|view| buttons.iter().any(|button| button == view));
        lowest
            .and_then(|lowest| views.get(lowest.checked_sub(1)?))
            .is_some_and(|below| {
                let frame = below.frame();
                let middle = NSPoint::new(
                    frame.origin.x + frame.size.width / 2.0,
                    frame.origin.y + frame.size.height / 2.0,
                );
                frame == bar.bounds()
                    && below.mouseDownCanMoveWindow()
                    && below.hitTest(middle).is_none()
                    && !below.isAccessibilityElement()
            })
    }

    /// The address of the view the pointer meets at each of many points of the title bar.
    #[must_use]
    pub fn hits(&self) -> Vec<Option<usize>> {
        let (Some(frame), Some(bar)) = (self.frame(), self.bar()) else {
            return Vec::new();
        };
        let size = bar.bounds().size;
        let across = |step: i32, extent: f64| f64::from(step) * extent / 40.0;
        (1..40)
            .flat_map(|column| (1..40).map(move |row| (column, row)))
            .map(|(column, row)| {
                let point = NSPoint::new(across(column, size.width), across(row, size.height));
                frame
                    .hitTest(bar.convertPoint_toView(point, Some(&frame)))
                    .map(|view| Retained::as_ptr(&view).addr())
            })
            .collect()
    }

    /// Lays the window out and draws its title bar.
    #[must_use]
    pub fn shot(&self) -> Shot {
        let empty = Shot {
            rows: Vec::new(),
            scale: 1,
        };
        let Some(frame) = self.frame() else {
            return empty;
        };
        frame.layoutSubtreeIfNeeded();
        let bounds = frame.bounds();
        let Some(bitmap) = frame.bitmapImageRepForCachingDisplayInRect(bounds) else {
            return empty;
        };
        frame.cacheDisplayInRect_toBitmapImageRep(bounds, &bitmap);
        let Some(bar) = self.bar() else {
            return empty;
        };
        let height = bar.bounds().size.height;
        let buttons: Vec<NSRect> = self
            .buttons()
            .iter()
            .map(|button| button.convertRect_toView(button.bounds(), Some(&bar)))
            .collect();
        let scale = f64::from(i32::try_from(bitmap.pixelsWide()).unwrap_or(0)) / bounds.size.width;
        let points = |extent: f64| {
            (0_i32..)
                .map(f64::from)
                .take_while(move |pixel| *pixel < extent * scale)
        };
        let pixel = |column: f64, row: f64| {
            let x = column / scale;
            let y = height - row / scale;
            // Their shadows reach a little further than their frames.
            let button = buttons.iter().any(|button| {
                x > button.origin.x - 3.0
                    && x < button.origin.x + button.size.width + 3.0
                    && y > button.origin.y - 3.0
                    && y < button.origin.y + button.size.height + 3.0
            });
            (!button).then(|| red(&bitmap, column, row)).flatten()
        };
        Shot {
            rows: points(height)
                .map(|row| {
                    points(bounds.size.width)
                        .map(|column| pixel(column, row))
                        .collect()
                })
                .collect(),
            scale: points(1.0).count(),
        }
    }

    fn frame(&self) -> Option<Retained<NSView>> {
        let content = self.window.contentView()?;
        titlebar::superview(&content)
    }

    fn bar(&self) -> Option<Retained<NSView>> {
        let button = self
            .window
            .standardWindowButton(NSWindowButton::CloseButton)?;
        titlebar::superview(&button)
    }

    fn buttons(&self) -> Vec<Retained<NSView>> {
        [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ]
        .into_iter()
        .filter_map(|kind| self.window.standardWindowButton(kind))
        .map(|button| Retained::into_super(Retained::into_super(button)))
        .collect()
    }
}

/// The red the bitmap holds at a pixel, as it is. `colorAtX:y:` calls it Generic RGB, whatever
/// the bitmap's colour space; converting that to sRGB reads 204 as 213 and 24 as 31.
fn red(bitmap: &NSBitmapImageRep, column: f64, row: f64) -> Option<f64> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a pixel index of a 400-point window"
    )]
    let (column, row) = (column as isize, row as isize);
    Some(bitmap.colorAtX_y(column, row)?.redComponent() * 255.0)
}
