//! The one test window that tests driving a production [`Surface`] directly share.
//!
//! It opens the surface in GPUI's test window, applies batches through the production
//! apply path, simulates platform input and reads what the retained renderer drew. Each
//! test file keeps only its own domain probes, in a small harness that derefs to
//! [`TestWindow`] (see [`test_window_harness`]).
//!
//! GPUI's input simulation settles the executor before it returns, so the pointer, key
//! and wheel helpers add nothing after it. Helpers that add a settle or a draw say so
//! in their names and docs: the private harnesses this replaces differed exactly
//! there, and a test's timing depends on which one it calls.
//!
//! [`crate::headless::Headless`] stays separate. It stands for a whole app session
//! (submission transport, menu bar, alert controller, linking) behind a public API
//! with no renderer types, and it compiles under the `test-support` feature for
//! examples and benches. This window is test-only and exposes the surface's private
//! state.
use super::{OpenActive, batch, id, surface};
use crate::application::Surface;
use crate::retained::{
    Counters, RecordedPath, Renderer,
    a11y::{AccessibilityAction, ActionTarget, SharedSnapshot},
};
use crate::selection_colors::{Reader, SelectionColors, WindowColors};
use crate::system_colors::SystemColors;
use dekto_core::{Color, ColorScheme, Event, NodeId, Op, Tree};
use gpui::{
    App, Bounds, Hsla, Modifiers, MouseButton, Pixels, Point, ScaledPixels, TestAppContext,
    VisualTestContext, accesskit, point, px, size,
};
use std::{cell::RefCell, error::Error, rc::Rc, time::Duration};

/// Replaces the measured system colours of every surface that a `TestReader` serves and
/// that is created while this is set.
pub(crate) struct TestSystemColors(pub(crate) Rc<dyn Fn(ColorScheme) -> SystemColors>);

impl gpui::Global for TestSystemColors {}

/// What a `TestReader` reads: the selection colours alone.
pub(crate) type SelectionReader =
    Rc<dyn Fn(&gpui::Window, gpui::WindowAppearance) -> SelectionColors>;

/// A reader of `selection` and, beside it, of [`TestSystemColors`] or else the measured
/// colours.
pub(crate) fn with_system_colors(selection: SelectionReader, cx: &App) -> Reader {
    let system = cx
        .try_global::<TestSystemColors>()
        .map(|TestSystemColors(system)| system.clone());
    Rc::new(move |window, appearance| {
        let scheme = crate::appearance::scheme(appearance);
        WindowColors {
            selection: selection(window, appearance),
            system: system
                .as_ref()
                .map_or_else(|| SystemColors::measured(scheme), |system| system(scheme)),
        }
    })
}

/// Events a test window's surface posted, in order.
pub(crate) type Events = Rc<RefCell<Vec<Event>>>;

/// A pointer location a test names, in logical window coordinates.
pub(crate) trait Position {
    /// The location as a GPUI point.
    fn position(self) -> Point<Pixels>;
}

impl Position for Point<Pixels> {
    fn position(self) -> Point<Pixels> {
        self
    }
}

impl Position for (f32, f32) {
    fn position(self) -> Point<Pixels> {
        point(px(self.0), px(self.1))
    }
}

/// The production surface in GPUI's test window, with every event it posts recorded.
pub(crate) struct TestWindow {
    /// The surface view the window draws.
    pub(crate) entity: gpui::Entity<Surface>,
    /// The window's test context.
    pub(crate) cx: VisualTestContext,
    /// Every event the surface posted and no test has taken yet.
    pub(crate) events: Events,
    /// Whether [`TestWindow::commit`] and [`TestWindow::update`] settle the executor
    /// after a change they applied.
    parks: bool,
    /// GPUI marks the next primary press as a first click ([`TestWindow::press_behind`]).
    marks_next_press: bool,
}

/// No modifier held.
pub(crate) const PLAIN: Modifiers = Modifiers {
    platform: false,
    shift: false,
    control: false,
    alt: false,
    function: false,
};

/// Command alone held: a click with it leaves a window behind where it is.
pub(crate) const COMMAND: Modifiers = Modifiers {
    platform: true,
    ..PLAIN
};

/// Whether a primary press of one click in a window behind makes the window key. `AppKit`
/// leaves it behind only with Command alone held: with Shift, Option or Control beside it the
/// press is like any other (`-[NSWindow _handleLeftMouseDownEvent:isDelayedEvent:]`, macOS
/// 27.2).
pub(crate) fn comes_forward(modifiers: Modifiers) -> bool {
    Modifiers {
        function: false,
        ..modifiers
    } != Modifiers::command()
}

impl TestWindow {
    /// Opens an active window ([`OpenActive::add_active_window_view`]) of GPUI's
    /// default size whose surface records events. Nothing is committed yet.
    pub(crate) fn open(app: &mut TestAppContext) -> Self {
        Self::open_with(app, |_| {})
    }

    /// [`TestWindow::open`], then commits `ops`.
    pub(crate) fn new(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let mut window = Self::open(app);
        window.commit(ops)?;
        Ok(window)
    }

    /// [`TestWindow::open`] with the window's scale factor set while the surface is
    /// built, before activation, so the scale stands from the first frame.
    pub(crate) fn open_scaled(app: &mut TestAppContext, scale: f32) -> Self {
        Self::open_with(app, |window| window.set_scale_factor(scale))
    }

    /// Opens the window through GPUI's own opener, which leaves it inactive, as a
    /// background app's window is. [`super::activate`] makes it key.
    pub(crate) fn open_inactive(app: &mut TestAppContext) -> Self {
        let events = Events::default();
        let sink = events.clone();
        let (entity, cx) = app.add_window_view(move |window, cx| {
            surface(
                Rc::new(move |event| sink.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        Self::from_parts(entity, cx.clone(), events)
    }

    /// Opens an active window of `window_size` ([`OpenActive::open_active_window`])
    /// whose surface records events. Nothing is committed yet.
    pub(crate) fn open_sized(app: &mut TestAppContext, window_size: gpui::Size<Pixels>) -> Self {
        let events = Events::default();
        let sink = events.clone();
        let window = app.open_active_window(window_size, move |window, cx| {
            surface(
                Rc::new(move |event| sink.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let entity = window.root(app).expect("new test window has a root");
        Self::from_parts(
            entity,
            VisualTestContext::from_window(window.into(), app),
            events,
        )
    }

    /// Opens a 640x480 window in an app of its own ([`TestWindow::open_sized`]), commits
    /// `ops` and drops the events that commit posted, so a test sees only what it does.
    pub(crate) fn committed(ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let mut app = TestAppContext::single();
        let mut window = Self::open_sized(&mut app, size(px(640.0), px(480.0)));
        window.commit(ops)?;
        window.events.borrow_mut().clear();
        Ok(window)
    }

    /// Wraps a surface a test opened itself, for openers that need the window handle
    /// or must observe the build. `events` should be what the surface posts to.
    pub(crate) fn from_parts(
        entity: gpui::Entity<Surface>,
        cx: VisualTestContext,
        events: Events,
    ) -> Self {
        Self {
            entity,
            cx,
            events,
            parks: false,
            marks_next_press: false,
        }
    }

    fn open_with(app: &mut TestAppContext, prepare: impl FnOnce(&mut gpui::Window)) -> Self {
        let events = Events::default();
        let sink = events.clone();
        let (entity, cx) = app.add_active_window_view(move |window, cx| {
            prepare(window);
            surface(
                Rc::new(move |event| sink.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        Self::from_parts(entity, cx.clone(), events)
    }

    /// The window beside this one that a commit through this window opened for the
    /// window root `root` ([`TestWindow::commit`] with an `open_window` op), as
    /// production opens it (mw-6a). The two surfaces share the session's tree and event
    /// callback, so the window beside records into the same [`TestWindow::events`]. It
    /// does not park ([`TestWindow::parking`]). It opens inactive, and this window stays
    /// active: [`TestWindow::activate`] makes it key. Input and probes on the returned
    /// window reach only it, and the session's router (mw-5) hands its surface its root's
    /// share of every later commit. Panics when no window of the session draws `root`.
    pub(crate) fn beside(&mut self, root: u64) -> Self {
        let entity = self.entity.clone();
        let (surface, window) = self.cx.update(|_, cx| {
            let core = entity.read(cx).core.read(cx);
            let opened = core
                .windows
                .iter()
                .find(|window| window.root == id(root))
                .expect("a commit opened the window");
            (
                opened.surface.upgrade().expect("its surface is live"),
                opened.window,
            )
        });
        Self::from_parts(
            surface,
            VisualTestContext::from_window(window, &self.cx.cx),
            self.events.clone(),
        )
    }

    /// Makes this window key through the platform path ([`super::activate`]). The
    /// window key before it is told it is inactive first, in the same settle.
    pub(crate) fn activate(&mut self) {
        super::activate(&mut self.cx);
    }

    /// Makes [`TestWindow::commit`] and [`TestWindow::update`] run the executor until
    /// parked after each change they apply, so work the change scheduled has run
    /// before the test reads the result.
    pub(crate) fn parking(mut self) -> Self {
        self.parks = true;
        self
    }

    /// Applies one batch through the production surface path; GPUI's test harness
    /// draws the window before the update returns. The windows the batch opens or closes
    /// then open and close as production's do, outside the window's update
    /// ([`crate::windows::settle`]). A parking window then settles the executor; a
    /// rejected batch returns before that.
    pub(crate) fn commit(&mut self, ops: Vec<Op>) -> Result<(), dekto_core::ApplyError> {
        let entity = self.entity.clone();
        self.cx
            .update(|_, cx| entity.update(cx, |surface, cx| surface.apply(batch(ops), cx)))?;
        self.cx.cx.update(|cx| crate::windows::settle(&entity, cx));
        if self.parks {
            self.cx.run_until_parked();
        }
        Ok(())
    }

    /// Runs `read` on the surface.
    pub(crate) fn read<R>(&mut self, read: impl FnOnce(&Surface) -> R) -> R {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| read(entity.read(cx)))
    }

    /// Runs `read` on the surface with the app, which reads its session.
    pub(crate) fn read_with<R>(&mut self, read: impl FnOnce(&Surface, &gpui::App) -> R) -> R {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| read(entity.read(cx), cx))
    }

    /// Changes the renderer and tree directly, then notifies the view so the next frame
    /// draws the change. A parking window then settles the executor.
    pub(crate) fn update(&mut self, update: impl FnOnce(&mut Renderer, &mut Tree)) {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface.lease(cx, |renderer, core, _| update(renderer, &mut core.tree));
                cx.notify();
            });
        });
        if self.parks {
            self.cx.run_until_parked();
        }
    }

    /// Runs `call` as the platform input handler would, outside any frame. Nothing
    /// settles or draws after it.
    pub(crate) fn handler<R>(
        &mut self,
        call: impl FnOnce(&mut Surface, &mut gpui::Window, &mut gpui::Context<Surface>) -> R,
    ) -> R {
        platform_call(&mut self.cx, &self.entity, call)
    }

    /// Takes every event the surface posted since the last take.
    pub(crate) fn take_events(&self) -> Vec<Event> {
        self.events.take()
    }

    /// Focus events and close requests since the last take, as `kind:node`. Drops every
    /// other event.
    pub(crate) fn focus_and_closes(&self) -> Vec<String> {
        self.take_events()
            .into_iter()
            .filter_map(|event| {
                let kind = match event.kind {
                    dekto_core::EventKind::Focus => "focus",
                    dekto_core::EventKind::Blur => "blur",
                    dekto_core::EventKind::RequestClose => "close",
                    _ => return None,
                };
                Some(format!("{kind}:{}", event.node.get()))
            })
            .collect()
    }

    /// Bounds the renderer painted `node` with in the latest frame.
    pub(crate) fn painted(&mut self, node: u64) -> Option<Bounds<Pixels>> {
        self.read(|surface| surface.renderer.painted_bounds(id(node)))
    }

    /// [`TestWindow::painted`], failing when `node` was not painted.
    pub(crate) fn bounds(&mut self, node: u64) -> Result<Bounds<Pixels>, Box<dyn Error>> {
        self.painted(node)
            .ok_or_else(|| format!("node {node} was not painted").into())
    }

    /// The solid fill of the borderless quad painted exactly over `node`, if any.
    pub(crate) fn fill(&mut self, node: u64) -> Option<Hsla> {
        let bounds = self.painted(node)?;
        self.cx.update(|window, _| {
            let scaled = bounds.scale(window.scale_factor());
            window
                .painted_quads()
                .into_iter()
                .find(|quad| quad.bounds == scaled && quad.border_widths == gpui::Edges::default())
                .and_then(|quad| quad.background.as_solid())
        })
    }

    /// Every path the latest frame recorded, in paint order.
    pub(crate) fn paths(&mut self) -> Vec<RecordedPath> {
        self.read(|surface| surface.renderer.recorded_paths())
    }

    /// The renderer's work counters.
    pub(crate) fn counters(&mut self) -> Counters {
        self.read(|surface| surface.renderer.counters())
    }

    /// Frames the renderer has drawn.
    pub(crate) fn frames(&mut self) -> u64 {
        self.read(|surface| surface.renderer.frames())
    }

    /// Focus rings of the latest frame: a clear fill and a border in `color`, with the
    /// border width and corner radius, in logical points. GPUI emits a border-only quad
    /// as several strips that keep its bounds; each ring is listed once.
    pub(crate) fn rings(&mut self, color: Hsla) -> Vec<(Bounds<Pixels>, f32, f32)> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.border_color == color
                        && quad
                            .background
                            .as_solid()
                            .is_some_and(|solid| solid.a == 0.0)
                })
                .map(|quad| {
                    (
                        logical(quad.bounds, scale),
                        quad.border_widths.top.0 / scale,
                        quad.corner_radii.top_left.0 / scale,
                    )
                })
                .fold(Vec::new(), |mut rings, ring| {
                    if !rings.contains(&ring) {
                        rings.push(ring);
                    }
                    rings
                })
        })
    }

    /// Nodes the pointer currently presses.
    pub(crate) fn pressed(&mut self) -> Vec<NodeId> {
        self.read(|surface| surface.renderer.pressed())
    }

    /// Nodes the pointer currently hovers.
    pub(crate) fn hovered(&mut self) -> Vec<NodeId> {
        self.read(|surface| surface.renderer.hovered())
    }

    /// The node keyboard focus targets.
    pub(crate) fn focus_target(&mut self) -> Option<NodeId> {
        self.read(|surface| surface.renderer.focus_target())
    }

    /// The node focus targets while JS is blocked, before any reply commit.
    pub(crate) fn blocking_focus_target(&mut self) -> Option<NodeId> {
        self.read(|surface| surface.renderer.blocking_test_focus_target())
    }

    /// The value of the Stepper `node`, if it is mounted.
    pub(crate) fn stepper_value(&mut self, node: u64) -> Option<f64> {
        self.read_with(|surface, cx| {
            surface
                .tree(cx)
                .stepper_state(id(node))
                .map(dekto_core::StepperState::value)
        })
    }

    /// A full accessibility update over an empty viewport.
    pub(crate) fn accessibility(&mut self) -> accesskit::TreeUpdate {
        let entity = self.entity.clone();
        self.cx.update(|window, cx| {
            let surface = entity.read(cx);
            surface.renderer.accessibility_update(
                surface.tree(cx),
                Bounds::default(),
                window.scale_factor(),
            )
        })
    }

    /// The accessibility node published for `target` over the window's viewport.
    pub(crate) fn accessibility_node(&mut self, target: u64) -> Option<accesskit::Node> {
        let entity = self.entity.clone();
        self.cx.update(|window, cx| {
            let surface = entity.read(cx);
            surface.renderer.accessibility_node(
                surface.tree(cx),
                id(target),
                Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()),
                window.scale_factor(),
            )
        })
    }

    /// Builds the shared accessibility snapshot twice over the window's viewport, so
    /// the second build reads the renderer's cache, and returns `target`'s cached node
    /// and the renderer's accessibility build count.
    pub(crate) fn cached_node(&mut self, target: u64) -> (accesskit::Node, u64) {
        let entity = self.entity.clone();
        self.cx.update(|window, cx| {
            entity.update(cx, |surface, cx| {
                let shared = SharedSnapshot::default();
                let viewport = Bounds::new(point(px(0.0), px(0.0)), window.viewport_size());
                for _ in 0..2 {
                    shared.build(
                        surface.tree(cx),
                        &mut surface.renderer,
                        viewport,
                        window.scale_factor(),
                    );
                }
                (
                    surface
                        .renderer
                        .cached_accessibility_node(ActionTarget::Node(id(target)))
                        .expect("cached node"),
                    surface.renderer.counters().a11y_builds,
                )
            })
        })
    }

    /// Performs an assistive-technology `action` on `target` through the production
    /// action path. It does not settle the executor.
    pub(crate) fn act(&mut self, target: u64, action: AccessibilityAction) {
        let weak = self.entity.downgrade();
        self.cx.update(|window, cx| {
            crate::application::accessibility_action(&weak, id(target), action, window, cx);
        });
    }

    /// Delivers the platform request `action` with `data` on `target` as GPUI's
    /// listener for it does, decoding included. It does not settle the executor.
    pub(crate) fn request(
        &mut self,
        target: u64,
        action: accesskit::Action,
        data: Option<&accesskit::ActionData>,
    ) {
        let weak = self.entity.downgrade();
        self.cx.update(|window, cx| {
            crate::application::accessibility_request(
                &weak,
                ActionTarget::Node(id(target)),
                action,
                data,
                window,
                cx,
            );
        });
    }

    /// Asks the window to redraw, then settles the executor, which draws it.
    pub(crate) fn redraw(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    /// Asks the window to redraw and draws it at once, without settling the executor.
    pub(crate) fn draw(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// Advances the fake clock, then settles the executor.
    pub(crate) fn wake(&mut self, milliseconds: u64) {
        self.cx
            .executor()
            .advance_clock(Duration::from_millis(milliseconds));
        self.cx.run_until_parked();
    }

    /// Advances the fake clock, runs every task it made ready, then settles the
    /// executor.
    pub(crate) fn advance(&mut self, milliseconds: u64) {
        self.cx
            .background_executor
            .advance_clock(Duration::from_millis(milliseconds));
        while self.cx.background_executor.tick() {}
        self.cx.run_until_parked();
    }

    /// Advances the fake clock, simulates the next display frame and settles the
    /// executor. Returns how many animation frames were requested.
    pub(crate) fn step(&mut self, milliseconds: u64) -> usize {
        self.cx
            .executor()
            .advance_clock(Duration::from_millis(milliseconds));
        let requested = self.cx.update(gpui::Window::simulate_next_frame);
        self.cx.run_until_parked();
        requested
    }

    /// A primary-button press of one click at `at`.
    pub(crate) fn press(&mut self, at: impl Position) {
        self.press_with(at, 1, Modifiers::default(), MouseButton::Left);
    }

    /// A press of `button` at `at` with `clicks` as the platform's click count.
    pub(crate) fn press_with(
        &mut self,
        at: impl Position,
        clicks: usize,
        modifiers: Modifiers,
        button: MouseButton,
    ) {
        self.cx.simulate_event(gpui::MouseDownEvent {
            position: at.position(),
            modifiers,
            button,
            click_count: clicks,
            first_mouse: button == MouseButton::Left && std::mem::take(&mut self.marks_next_press),
        });
    }

    /// A primary press of one click at `at` in a window behind, with `modifiers` held, as
    /// GPUI gives it to the window: before the notice that it is key now, if it is
    /// ([`comes_forward`]).
    ///
    /// When `AppKit` makes the window key, it asks GPUI's view whether it wants the press too,
    /// and GPUI marks the next primary press after that question. A press that leaves the
    /// window behind is delivered without the question and so without the mark. With Control
    /// held GPUI makes a secondary press of it, which leaves the mark for a later one
    /// (`gpui_macos`'s `window.rs`, `handle_view_event` and `accepts_first_mouse`).
    pub(crate) fn press_behind(&mut self, at: impl Position, modifiers: Modifiers) {
        self.marks_next_press |= comes_forward(modifiers);
        let button = if modifiers.control {
            MouseButton::Right
        } else {
            MouseButton::Left
        };
        let modifiers = Modifiers {
            control: false,
            ..modifiers
        };
        self.press_with(at, 1, modifiers, button);
    }

    /// A pointer move to `at` with the primary button held.
    pub(crate) fn drag(&mut self, at: impl Position) {
        self.cx
            .simulate_mouse_move(at.position(), MouseButton::Left, Modifiers::default());
    }

    /// A pointer move to `at` with no button held.
    pub(crate) fn hover(&mut self, at: impl Position) {
        self.cx
            .simulate_mouse_move(at.position(), None, Modifiers::default());
    }

    /// A primary-button release of one click at `at`.
    pub(crate) fn release(&mut self, at: impl Position) {
        self.release_with(at, MouseButton::Left, Modifiers::default());
    }

    /// A release of `button` at `at`, of one click.
    pub(crate) fn release_with(
        &mut self,
        at: impl Position,
        button: MouseButton,
        modifiers: Modifiers,
    ) {
        self.cx.simulate_mouse_up(at.position(), button, modifiers);
    }

    /// A primary-button press and release at `at`.
    pub(crate) fn click(&mut self, at: impl Position) {
        let at = at.position();
        self.press(at);
        self.release(at);
    }

    /// A wheel scroll at `at` by `delta_y` logical pixels.
    pub(crate) fn wheel(&mut self, at: impl Position, delta_y: f32) {
        self.cx.simulate_event(gpui::ScrollEvent {
            position: at.position(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(delta_y))),
            ..Default::default()
        });
    }

    /// Key down then key up of the key `name`, with no typed character.
    pub(crate) fn key(&mut self, name: &str) {
        self.key_with(name, Modifiers::default());
    }

    /// [`TestWindow::key`] with `modifiers` held.
    pub(crate) fn key_with(&mut self, name: &str, modifiers: Modifiers) {
        self.keystroke(
            gpui::Keystroke {
                modifiers,
                key: name.to_owned(),
                key_char: None,
            },
            false,
        );
    }

    /// Key down then key up of the key `name` with `modifiers`; a one-character name
    /// also types that character, as the platform reports a printable key. `held` marks
    /// the down as an autorepeat.
    pub(crate) fn typed(&mut self, name: &str, modifiers: Modifiers, held: bool) {
        let mut characters = name.chars();
        let key_char = match (characters.next(), characters.next()) {
            (Some(_), None) => Some(name.to_owned()),
            _ => None,
        };
        self.keystroke(
            gpui::Keystroke {
                modifiers,
                key: name.to_owned(),
                key_char,
            },
            held,
        );
    }

    fn keystroke(&mut self, keystroke: gpui::Keystroke, held: bool) {
        self.cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: held,
            prefer_character_input: false,
        });
        self.cx.simulate_event(gpui::KeyUpEvent { keystroke });
    }
}

/// Gives a file's harness struct, which holds its [`TestWindow`] in a field named
/// `base`, every [`TestWindow`] method. A method the harness defines itself shadows
/// the shared one; each such method says why it differs.
macro_rules! test_window_harness {
    ($harness:ty) => {
        impl std::ops::Deref for $harness {
            type Target = $crate::tests::support::TestWindow;

            fn deref(&self) -> &Self::Target {
                &self.base
            }
        }

        impl std::ops::DerefMut for $harness {
            fn deref_mut(&mut self) -> &mut Self::Target {
                &mut self.base
            }
        }
    };
}

pub(crate) use test_window_harness;

/// Runs `call` on `entity`'s surface in `cx` as the platform input handler would,
/// outside any frame, for a harness that holds its own window instead of a
/// [`TestWindow`].
pub(crate) fn platform_call<R>(
    cx: &mut VisualTestContext,
    entity: &gpui::Entity<Surface>,
    call: impl FnOnce(&mut Surface, &mut gpui::Window, &mut gpui::Context<Surface>) -> R,
) -> R {
    cx.update(|window, cx| entity.update(cx, |surface, cx| call(surface, window, cx)))
}

/// The node AccessKit's consumer `consumer` publishes for Dekto node `node`, if any.
pub(crate) fn published(
    consumer: &accesskit_consumer::Tree,
    node: u64,
) -> Option<accesskit_consumer::Node<'_>> {
    consumer
        .state()
        .node_by_tree_local_id(accesskit::NodeId(node), accesskit::TreeId::ROOT)
}

/// Converts device-pixel bounds from GPUI's scene to logical pixels at `scale`.
pub(crate) fn logical(bounds: Bounds<ScaledPixels>, scale: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(px(bounds.origin.x.0 / scale), px(bounds.origin.y.0 / scale)),
        size(
            px(bounds.size.width.0 / scale),
            px(bounds.size.height.0 / scale),
        ),
    )
}

/// The 8-bit RGBA colour a painted GPUI colour rounds to.
pub(crate) fn rgba8(color: Hsla) -> Color {
    let rgba = gpui::Rgba::from(color);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "channels are in 0..=1, so the rounded products fit in u8"
    )]
    let channel = |value: f32| (value * 255.0).round() as u8;
    Color::from([
        channel(rgba.r),
        channel(rgba.g),
        channel(rgba.b),
        channel(rgba.a),
    ])
}

/// The GPUI colour the renderer paints a protocol colour as.
pub(crate) fn hsla(value: Color) -> Hsla {
    crate::style::color(value)
}

/// Logical-pixel bounds at `(x, y)` of `width` by `height`.
pub(crate) fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// The node `node` of a published accessibility tree, which must be there.
pub(crate) fn node(consumer: &accesskit_consumer::Tree, node: u64) -> accesskit_consumer::Node<'_> {
    consumer
        .state()
        .node_by_tree_local_id(accesskit::NodeId(node), accesskit::TreeId::ROOT)
        .unwrap_or_else(|| unreachable!("node {node} is published"))
}

/// The list ranges `events` requested, in order.
pub(crate) fn ranges(events: &[Event]) -> Vec<dekto_core::ListRange> {
    events
        .iter()
        .filter_map(|event| match event.kind {
            dekto_core::EventKind::ListRange(range) => Some(range),
            _ => None,
        })
        .collect()
}

/// Runs the commands of the session whose channel `submissions` holds, as the process
/// does once the session's surface is in `window`.
pub(crate) fn receive_commands(
    cx: &gpui::App,
    window: gpui::WindowHandle<Surface>,
    submissions: crate::session::Submissions,
    alerts: crate::prompt::Controller,
    error: crate::application::CommandFailure,
    applied: Option<Box<dyn Fn(u64)>>,
) -> gpui::Task<()> {
    let commands = crate::session::Commands {
        window,
        receiver: submissions.receiver(),
        submissions,
        alerts,
        // Asks nobody: a test that asks runs the whole process.
        quits: crate::quit_driver::QuitDriver::new(super::quits().0, "Notes"),
        error,
        applied,
    };
    cx.spawn(async move |cx| commands.run(cx).await)
}

/// The WCAG 2 contrast ratio of `text` composited over the opaque `fill`, against `fill`.
pub(crate) fn contrast(text: Hsla, fill: Hsla) -> f32 {
    let fill_rgba = gpui::Rgba::from(fill);
    debug_assert!((fill_rgba.a - 1.0).abs() < f32::EPSILON, "an opaque fill");
    let ink = luminance(over(text, fill));
    let ground = luminance(fill_rgba);
    (ink.max(ground) + 0.05) / (ink.min(ground) + 0.05)
}

/// The relative luminance of an sRGB colour, by WCAG 2's formula.
fn luminance(color: gpui::Rgba) -> f32 {
    let linear = |channel: f32| {
        if channel <= 0.039_28 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

/// `top` over the opaque `bottom`.
fn over(top: Hsla, bottom: Hsla) -> gpui::Rgba {
    let (top, bottom) = (gpui::Rgba::from(top), gpui::Rgba::from(bottom));
    let mix = |above: f32, below: f32| above * top.a + below * (1.0 - top.a);
    gpui::Rgba {
        r: mix(top.r, bottom.r),
        g: mix(top.g, bottom.g),
        b: mix(top.b, bottom.b),
        a: 1.0,
    }
}

/// A style's margin with every edge in points, clockwise from the top.
pub(crate) fn margins(edges: [dekto_core::Finite; 4]) -> dekto_core::Edges<dekto_core::MarginEdge> {
    edges.map(dekto_core::MarginEdge::from).into()
}

/// b6's fake text system, shared by the font family, text emphasis and tabular number
/// tests. GPUI's test shaper advances every glyph the same in every font; this one gives
/// the system, monospace and italic faces different advances, and proportional digits
/// that turn equal when the font's features turn `tnum` on.
pub(crate) mod faces {
    use crate::style::MONOSPACE_FAMILY;
    use gpui::{
        Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, FontStyle, GlyphId, LineLayout,
        NoopTextSystem, PlatformTextSystem, RenderGlyphParams, ShapedGlyph, ShapedRun, Size,
        TestAppContext, TestDispatcher, TextRenderingMode, point, px, size,
    };
    use std::{
        borrow::Cow,
        sync::{Arc, Mutex},
    };

    /// `NoopTextSystem`'s units per em, which `FamilyAdvances` keeps.
    const EM: f32 = 1000.0;

    /// The upright system face.
    pub(crate) const SYSTEM: FontId = FontId(0);
    /// The upright monospace face.
    pub(crate) const MONOSPACE: FontId = FontId(1);
    /// The system family's italic face.
    pub(crate) const ITALIC: FontId = FontId(2);
    /// The monospace family's italic face.
    pub(crate) const MONOSPACE_ITALIC: FontId = FontId(3);

    /// How far each face's tabular variant sits from it in the id space.
    const TABULAR_OFFSET: usize = 4;

    /// The id of the first app face `add_fonts` learns; later ones follow in order.
    const FIRST_APP_FACE: usize = 2 * TABULAR_OFFSET;

    /// The `index`th app face [`FamilyAdvances`] learned. Its every glyph is
    /// [`app_face_units`] wide, whatever the font's features.
    pub(crate) const fn app_face(index: usize) -> FontId {
        FontId(FIRST_APP_FACE + index)
    }

    /// Advance in font units of every glyph of the `index`th app face: wider than any
    /// system or monospace glyph but `W`, and different for every face.
    pub(crate) fn app_face_units(index: usize) -> f32 {
        700.0 + 10.0 * f32::from(u16::try_from(index).unwrap())
    }

    /// `face` with `tnum` on: its own advances, except that every digit takes the
    /// advance of its `0`.
    pub(crate) const fn tabular(face: FontId) -> FontId {
        FontId(face.0 % TABULAR_OFFSET + TABULAR_OFFSET)
    }

    /// Logical width of one glyph at the protocol's default 14 pt.
    pub(crate) fn advance(font: FontId, glyph: char) -> f32 {
        14.0 * units(font, glyph) / EM
    }

    /// Advance in font units: proportional for the system faces, one width for every
    /// glyph of a monospace face. Each italic is wider than its upright face, so a width
    /// that follows the declared face proves the face reached GPUI. A system face's `1`
    /// is narrower than its other digits; its tabular variant gives every digit the `0`
    /// advance, so a width that follows the declared spacing proves the features did.
    fn units(font: FontId, glyph: char) -> f32 {
        if let Some(index) = font.0.checked_sub(FIRST_APP_FACE) {
            return app_face_units(index);
        }
        let face = FontId(font.0 % TABULAR_OFFSET);
        let glyph = if font == face || !glyph.is_ascii_digit() {
            glyph
        } else {
            '0'
        };
        match (face, glyph) {
            (MONOSPACE, _) => 600.0,
            (MONOSPACE_ITALIC, _) => 640.0,
            (ITALIC, 'i') => 300.0,
            (ITALIC, '1') => 350.0,
            (ITALIC, 'W') => 1000.0,
            (ITALIC, _) => 650.0,
            (_, 'i') => 250.0,
            (_, '1') => 300.0,
            (_, 'W') => 950.0,
            _ => 600.0,
        }
    }

    /// Whether `font` has no glyph of its own for `glyph`: each face has another choice of
    /// the characters a password bullet can be, and every face has every other character.
    /// The system and monospace faces lack what macOS's do. The first app face has Apple's
    /// private character, as an icon font may, and the second has no bullet at all.
    fn lacks(font: FontId, glyph: char) -> bool {
        let lacked: &[char] = match font.0.checked_sub(FIRST_APP_FACE) {
            Some(0) => &['\u{2981}'],
            Some(1) => &['\u{f79a}', '\u{2981}', '\u{2022}'],
            Some(_) => &['\u{f79a}'],
            None => match FontId(font.0 % TABULAR_OFFSET) {
                SYSTEM => &[],
                ITALIC => &['\u{f79a}'],
                _ => &['\u{f79a}', '\u{2981}'],
            },
        };
        lacked.contains(&glyph)
    }

    /// Every string [`FamilyAdvances`] laid out and no test has taken yet, in order.
    /// GPUI's line cache answers a string it still holds without asking again.
    #[derive(Clone, Default)]
    pub(crate) struct LaidOut(Arc<Mutex<Vec<String>>>);

    impl LaidOut {
        pub(crate) fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.0.lock().unwrap())
        }
    }

    /// A text system that tells the two families, their italics and their tabular
    /// variants apart by the family name, style and features GPUI is given. It also
    /// learns app faces: `add_fonts` reads each face's family name with dekto-assets'
    /// check, as a renamed face's family is its `DektoFace-…` name, and refuses bytes that
    /// fail it. A `DektoFace-…` family it never learned does not resolve, as on a real
    /// text system; every other family still resolves to the system face.
    #[derive(Default)]
    pub(crate) struct FamilyAdvances {
        /// The families `add_fonts` learned, in order; the `index`th is [`app_face`].
        app_faces: Mutex<Vec<String>>,
        laid_out: LaidOut,
    }

    impl PlatformTextSystem for FamilyAdvances {
        fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
            let mut app_faces = self.app_faces.lock().unwrap();
            for font in fonts {
                let face = dekto_assets::fonts::check(&font)?;
                app_faces.push(face.family().to_owned());
            }
            Ok(())
        }

        fn all_font_names(&self) -> Vec<String> {
            Vec::new()
        }

        fn font_id(&self, font: &Font) -> gpui::Result<FontId> {
            if font.family.starts_with("DektoFace-") {
                let app_faces = self.app_faces.lock().unwrap();
                let index = app_faces.iter().position(|face| *face == *font.family);
                return index.map(app_face).ok_or_else(|| {
                    std::io::Error::other(format!("no face {}", font.family)).into()
                });
            }
            let italic = font.style == FontStyle::Italic;
            let face = match (font.family.as_ref() == MONOSPACE_FAMILY, italic) {
                (true, false) => MONOSPACE,
                (true, true) => MONOSPACE_ITALIC,
                (false, false) => SYSTEM,
                (false, true) => ITALIC,
            };
            let tnum = font
                .features
                .tag_value_list()
                .iter()
                .any(|(tag, value)| tag == "tnum" && *value == 1);
            Ok(if tnum { tabular(face) } else { face })
        }

        fn font_metrics(&self, font: FontId) -> FontMetrics {
            NoopTextSystem.font_metrics(font)
        }

        fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> gpui::Result<Bounds<f32>> {
            NoopTextSystem.typographic_bounds(font, glyph)
        }

        fn advance(&self, font: FontId, glyph: GlyphId) -> gpui::Result<Size<f32>> {
            let glyph = char::from_u32(glyph.0).unwrap();
            Ok(size(units(font, glyph), 0.0))
        }

        fn glyph_for_char(&self, font: FontId, glyph: char) -> Option<GlyphId> {
            (!lacks(font, glyph)).then(|| GlyphId(u32::from(glyph)))
        }

        fn glyph_raster_bounds(
            &self,
            params: &RenderGlyphParams,
        ) -> gpui::Result<Bounds<DevicePixels>> {
            NoopTextSystem.glyph_raster_bounds(params)
        }

        fn rasterize_glyph(
            &self,
            params: &RenderGlyphParams,
            raster_bounds: Bounds<DevicePixels>,
        ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
            NoopTextSystem.rasterize_glyph(params, raster_bounds)
        }

        fn layout_line(&self, text: &str, font_size: gpui::Pixels, runs: &[FontRun]) -> LineLayout {
            self.laid_out.0.lock().unwrap().push(text.to_owned());
            let metrics = NoopTextSystem.font_metrics(SYSTEM);
            let mut x = px(0.0);
            let mut start = 0;
            let mut shaped = Vec::new();
            for run in runs {
                let end = start + run.len;
                let mut glyphs = Vec::new();
                for (offset, glyph) in text[start..end].char_indices() {
                    glyphs.push(ShapedGlyph {
                        id: GlyphId(u32::from(glyph)),
                        position: point(x, px(0.0)),
                        index: start + offset,
                        is_emoji: false,
                    });
                    x += font_size * (units(run.font_id, glyph) / EM);
                }
                shaped.push(ShapedRun {
                    font_id: run.font_id,
                    glyphs,
                });
                start = end;
            }
            LineLayout {
                font_size,
                width: x,
                ascent: font_size * (metrics.ascent / EM),
                descent: font_size * (metrics.descent / EM),
                runs: shaped,
                len: text.len(),
            }
        }

        fn recommended_rendering_mode(
            &self,
            font: FontId,
            size: gpui::Pixels,
        ) -> TextRenderingMode {
            NoopTextSystem.recommended_rendering_mode(font, size)
        }
    }

    // Font fixtures (fixtures/fonts/README.md): weight 400, weight 500, italic CFF.
    pub(crate) const INTER: &[u8] = include_bytes!("../../../../fixtures/fonts/Inter-Regular.ttf");
    pub(crate) const FIRA_MONO: &[u8] =
        include_bytes!("../../../../fixtures/fonts/FiraMono-Medium.ttf");
    pub(crate) const GARAMOND_ITALIC: &[u8] =
        include_bytes!("../../../../fixtures/fonts/EBGaramond12-Italic.otf");

    /// A face file in a family folder of an app's assets.
    pub(crate) struct FaceFile {
        pub(crate) family: &'static str,
        pub(crate) file: &'static str,
        pub(crate) bytes: &'static [u8],
    }

    /// The fonts a session loads from assets holding `files` under `fonts/`, read from a
    /// folder this call makes and removes.
    pub(crate) fn font_set(files: &[FaceFile]) -> dekto_assets::fonts::FontSet {
        static NEXT_ROOT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "dekto-gpui-fonts-{}-{}",
            std::process::id(),
            NEXT_ROOT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        for face in files {
            let folder = root.join("fonts").join(face.family);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(face.file), face.bytes).unwrap();
        }
        let set = dekto_assets::fonts::FontSet::from_directory(
            &dekto_assets::AssetRoot::new(&root).unwrap(),
        );
        std::fs::remove_dir_all(&root).unwrap();
        set
    }

    /// The declared family `name`, which must follow the family grammar.
    pub(crate) fn family(name: &str) -> dekto_core::FamilyName {
        dekto_core::FamilyName::new(name).unwrap()
    }

    /// Inter (400), Fira Mono (500) and EB Garamond italic (400) in one family, Inter alone
    /// in another.
    pub(crate) fn mixed_and_inter() -> dekto_assets::fonts::FontSet {
        font_set(&[
            FaceFile {
                family: "Mixed",
                file: "a.ttf",
                bytes: INTER,
            },
            FaceFile {
                family: "Mixed",
                file: "b.ttf",
                bytes: FIRA_MONO,
            },
            FaceFile {
                family: "Mixed",
                file: "c.otf",
                bytes: GARAMOND_ITALIC,
            },
            FaceFile {
                family: "Inter",
                file: "Inter-Regular.ttf",
                bytes: INTER,
            },
        ])
    }

    /// A test app whose text system is [`FamilyAdvances`].
    pub(crate) fn app() -> TestAppContext {
        recording_app().0
    }

    /// [`app`] and the strings its text system lays out.
    pub(crate) fn recording_app() -> (TestAppContext, LaidOut) {
        let text_system = FamilyAdvances::default();
        let laid_out = text_system.laid_out.clone();
        let app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            None,
            Arc::new(text_system),
        );
        (app, laid_out)
    }
}

#[cfg(test)]
mod tests;
