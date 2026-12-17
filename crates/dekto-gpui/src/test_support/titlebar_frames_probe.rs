//! A real GPUI window that is never on the screen, whose frames `AppKit` asks for while the
//! wash on its title bar changes (hue-14). `AppKit` windows need the main thread, where no
//! libtest test runs, so `dekto-gpui-platform-titlebar` uses this from its own `main`.
//!
//! The window is not visible, so GPUI makes no display link for it: every frame here is one
//! `AppKit` asked for, and [`FramesProbe::update`] stands for the link's update.

use crate::appkit;
use crate::application::{Surface, window_options};
use crate::titlebar_wash::Route;
use dekto_core::{
    Batch, Color, Kind, Layer, NodeId, NonNegative, Op, PROTOCOL_VERSION, Patch, Props, PropsPatch,
    SheetLayer, Style, Tree,
};
use gpui::{App, AppContext as _, AsyncApp, Window, WindowHandle};
use objc2_app_kit::NSWindowButton;
use std::{cell::RefCell, rc::Rc, time::Duration};

/// The longest wait for a frame, in steps of [`STEP`].
const PATIENCE: u32 = 1000;
const STEP: Duration = Duration::from_millis(5);
/// Longer than GPUI holds back a frame of a window that is not key, 33 ms.
const APART: Duration = Duration::from_millis(45);

/// Why a probe could not go on.
#[derive(Debug, thiserror::Error)]
pub enum Broken {
    /// GPUI gave an error, such as for a window that has closed.
    #[error("GPUI: {0}")]
    Gpui(String),
    /// The core refused the probe's own value or batch.
    #[error("the core refused the probe's page: {0}")]
    Core(String),
}

/// One wash the title bar was given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Given {
    /// How much of the bar the wash covers, from 0 to 1.
    pub strength: f32,
    /// Whether the frame being drawn then was presented in the turn's transaction.
    pub joined: bool,
    /// The wash's view in the title bar before that.
    pub before: View,
}

/// The view that washes a title bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// The bar has none.
    Absent,
    /// The bar has one that has not drawn itself.
    Blank,
    /// The bar has one that has drawn itself, whatever it covers.
    Drawn,
}

/// What the main thread's turns did since the last look.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    /// The frames drawn.
    pub frames: u64,
    /// What the title bar was given, in order.
    pub given: Vec<Given>,
    /// How much of the page the wash covers in the latest frame, from 0 to 1.
    pub page: f32,
    /// The wash's view in the title bar now.
    pub view: View,
}

/// The platform's route in a window that counts as key, which one never shown cannot be.
/// [`FramesProbe::seen`] leaves GPUI the time by which it holds the frames of others apart.
struct AsKey(Rc<dyn Route>);

impl Route for AsKey {
    fn joined(&self, window: &Window) -> bool {
        self.0.joined(window)
    }

    fn ask(&self, window: &Window) -> bool {
        self.0.ask(window)
    }

    fn holds_back(&self, _: &Window, _: &App) -> bool {
        false
    }
}

/// The window and what its title bar was given.
pub struct FramesProbe {
    window: WindowHandle<Surface>,
    sheet: NodeId,
    given: Rc<RefCell<Vec<Given>>>,
    frames: u64,
}

/// Runs `script` in an app with no Dock icon and the probe's window, and ends the process
/// with success if it returned `true`.
pub fn run(script: impl AsyncFnOnce(Result<FramesProbe, Broken>, &mut AsyncApp) -> bool + 'static) {
    // GPUI's name for the Accessory policy: nothing takes the focus.
    let application = gpui_platform::application().with_windowing(gpui::WindowingRequest::Headless);
    application.run(move |cx| {
        let probe = FramesProbe::open(cx);
        cx.spawn(async move |cx| {
            let held = script(probe, cx).await;
            std::process::exit(i32::from(!held));
        })
        .detach();
    });
}

/// The view that washes the title bar of `window`.
fn view(window: &Window) -> View {
    let strip = appkit::native_window(window)
        .and_then(|native| {
            native
                .window
                .standardWindowButton(NSWindowButton::CloseButton)
        })
        .and_then(|button| appkit::titlebar::superview(&button))
        .and_then(|bar| {
            bar.subviews()
                .iter()
                .find(|view| view.class().name() == c"DektoTitlebarWash")
        });
    let Some(strip) = strip else {
        return View::Absent;
    };
    // `AppKit` sets the flag as the view comes into a window and clears it once it has drawn.
    if strip.needsDisplay() {
        View::Blank
    } else {
        View::Drawn
    }
}

fn refused(error: impl std::fmt::Display) -> Broken {
    Broken::Core(error.to_string())
}

fn gpui_error(error: impl std::fmt::Display) -> Broken {
    Broken::Gpui(error.to_string())
}

impl FramesProbe {
    fn open(cx: &mut App) -> Result<Self, Broken> {
        let root = NodeId::new(0).map_err(refused)?;
        let sheet = NodeId::new(65_536).map_err(refused)?;
        let mut tree = Tree::default();
        tree.add_root(root).map_err(refused)?;
        let options = crate::Options::default();
        let bounds = gpui::Bounds::new(
            gpui::Point::default(),
            gpui::size(gpui::px(400.0), gpui::px(300.0)),
        );
        // Never ordered in, in front or focused.
        let window = gpui::WindowOptions {
            show: false,
            focus: false,
            ..window_options(&options, bounds)
        };
        let given = Rc::<RefCell<Vec<Given>>>::default();
        let record = given.clone();
        let window = cx
            .open_window(window, |window, cx| {
                cx.new(|cx| {
                    let page = Some(Color::from([255, 255, 255, 255]));
                    let mut surface = Surface::new(tree, root, page, Rc::new(|_| {}), window, cx);
                    surface.titlebar_wash.route =
                        Rc::new(AsKey(surface.titlebar_wash.route.clone()));
                    let platform = surface.titlebar_wash.effect.clone();
                    surface.titlebar_wash.effect = Rc::new(move |window, wash| {
                        let before = view(window);
                        platform(window, wash);
                        record.borrow_mut().push(Given {
                            strength: wash.map_or(0.0, |wash| wash.a),
                            joined: appkit::presents_with_transaction(window),
                            before,
                        });
                    });
                    surface
                })
            })
            .map_err(gpui_error)?;
        Ok(Self {
            window,
            sheet,
            given,
            frames: 0,
        })
    }

    /// Whether the window is on the screen, or a frame drawn outside a display `AppKit`
    /// asked for would be in the transaction.
    ///
    /// # Errors
    /// [`Broken`] when the window has closed.
    pub fn at_rest(&self, cx: &mut AsyncApp) -> Result<(bool, bool), Broken> {
        self.window
            .update(cx, |_, window, _| {
                let visible =
                    appkit::native_window(window).is_some_and(|native| native.window.isVisible());
                (visible, appkit::presents_with_transaction(window))
            })
            .map_err(gpui_error)
    }

    /// Sets whether the app reduces motion, in which a sheet comes and goes at one stroke.
    pub fn reduce_motion(&self, reduce: bool, cx: &mut AsyncApp) {
        cx.update(|cx| cx.set_reduce_motion(reduce));
    }

    fn commit(&self, ops: Vec<Op>, cx: &mut AsyncApp) -> Result<(), Broken> {
        let version = PROTOCOL_VERSION;
        self.window
            .update(cx, |surface, _, cx| {
                surface.apply(Batch { version, ops }, cx)
            })
            .map_err(gpui_error)?
            .map_err(refused)
    }

    /// Commits an open sheet into the page.
    ///
    /// # Errors
    /// [`Broken`] when the window has closed.
    pub fn mount_sheet(&self, cx: &mut AsyncApp) -> Result<(), Broken> {
        let side = NonNegative::new(100.0).map_err(refused)?;
        let root = NodeId::new(0).map_err(refused)?;
        let style = Style {
            width: Some(dekto_core::Length::Points(side)),
            height: Some(dekto_core::Length::Points(side)),
            ..Style::default()
        };
        let props = Props {
            style: style.into(),
            view: Layer::Sheet(SheetLayer { open: true }).into(),
            ..Props::default()
        };
        let sheet = self.sheet;
        self.commit(
            vec![
                Op::Create {
                    id: sheet,
                    kind: Kind::View(props),
                },
                Op::Append {
                    parent: root,
                    child: sheet,
                },
            ],
            cx,
        )
    }

    /// Commits whether the sheet is open.
    ///
    /// # Errors
    /// [`Broken`] when the window has closed.
    pub fn set_open(&self, open: bool, cx: &mut AsyncApp) -> Result<(), Broken> {
        let props = PropsPatch {
            view: Patch::Set(Layer::Sheet(SheetLayer { open })).into(),
            ..PropsPatch::default()
        };
        self.commit(
            vec![Op::Patch {
                id: self.sheet,
                props,
            }],
            cx,
        )
    }

    /// Shows the notice of a stopped app.
    ///
    /// # Errors
    /// [`Broken`] when the window has closed.
    pub fn stop(&self, cx: &mut AsyncApp) -> Result<(), Broken> {
        self.window
            .update(cx, |surface, _, cx| surface.show_stopped(cx))
            .map_err(gpui_error)
    }

    /// Runs what waits for the next frame, as an update of the display link does, and
    /// returns how much waited. It draws nothing, where the link's would draw a dirty page.
    ///
    /// # Errors
    /// [`Broken`] when the window has closed.
    pub fn update(&self, cx: &mut AsyncApp) -> Result<usize, Broken> {
        // Without a lease of the surface, which the callbacks take themselves.
        gpui::AnyWindowHandle::from(self.window)
            .update(cx, |_, window, cx| window.simulate_next_frame(cx))
            .map_err(gpui_error)
    }

    /// Has `AppKit` display the window, which draws what is due.
    ///
    /// # Errors
    /// [`Broken`] when the window has closed.
    pub fn display(&self, cx: &mut AsyncApp) -> Result<(), Broken> {
        self.window
            .update(cx, |_, window, _| {
                appkit::display_view(window);
            })
            .map_err(gpui_error)
    }

    /// Lets the main thread's turns end until a frame came, or a generous time passed, and
    /// then a little longer, in which a second frame would come. Returns what they did since
    /// the last call.
    ///
    /// # Errors
    /// [`Broken`] when the window has closed.
    pub async fn seen(&mut self, cx: &mut AsyncApp) -> Result<Seen, Broken> {
        let timer = cx.background_executor().clone();
        for _ in 0..PATIENCE {
            timer.timer(STEP).await;
            if self.drawn(cx)? > self.frames {
                break;
            }
        }
        self.seen_soon(cx).await
    }

    /// [`Self::seen`] without the wait for a frame.
    ///
    /// # Errors
    /// [`Broken`] when the window has closed.
    pub async fn seen_soon(&mut self, cx: &mut AsyncApp) -> Result<Seen, Broken> {
        cx.background_executor().clone().timer(APART).await;
        let drawn = self.drawn(cx)?;
        let frames = drawn - std::mem::replace(&mut self.frames, drawn);
        let (page, view) = self
            .window
            .update(cx, |_, window, _| {
                let page = window.viewport_size().scale(window.scale_factor());
                let uncovered = window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| quad.bounds.size == page)
                    .filter_map(|quad| quad.background.as_solid())
                    .filter(|fill| fill.a < 1.0)
                    .map(|fill| 1.0 - fill.a)
                    .product::<f32>();
                (1.0 - uncovered, view(window))
            })
            .map_err(gpui_error)?;
        Ok(Seen {
            frames,
            given: self.given.take(),
            page,
            view,
        })
    }

    /// Whether the latest frame drew the sheet on its way in or out.
    ///
    /// # Errors
    /// [`Broken`] when the window has closed.
    pub fn fades(&self, cx: &mut AsyncApp) -> Result<bool, Broken> {
        self.window
            .update(cx, |surface, _, cx| surface.renderer.sheet_fades(cx))
            .map_err(gpui_error)
    }

    fn drawn(&self, cx: &mut AsyncApp) -> Result<u64, Broken> {
        self.window
            .update(cx, |surface, _, _| surface.renderer.frames())
            .map_err(gpui_error)
    }
}
