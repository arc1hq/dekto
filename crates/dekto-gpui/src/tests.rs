use super::*;
use crate::retained::{
    DraggedPanes, FocusState, LogicalRowState, MeasuredRow, PaintOps, PreviewText, RecordedPath,
    Reveal, RowWork, TableAccessibility, TableRegistry,
};
use crate::{application::Surface, paragraph::paragraph};
use dekto_core::{Batch, Event, EventKind, Kind, NodeId, NodeKind, NodeRef, Tree};
use dekto_core::{Length, NonNegative, Op, PROTOCOL_VERSION, Props, Style};
use gpui::{
    AlignItems, FlexDirection, JustifyContent, Modifiers, TestAppContext, VisualTestContext, point,
};
use gpui::{Bounds, MouseButton, px, size};
use std::rc::Rc;
use std::{cell::RefCell, error::Error};

type TestResult = Result<(), Box<dyn Error>>;

pub(crate) fn id(value: u64) -> NodeId {
    NodeId::new(value).expect("test ID")
}

pub(crate) fn points(value: f64) -> Length {
    Length::Points(NonNegative::new(value).expect("test points"))
}

pub(crate) fn batch(ops: Vec<Op>) -> Batch {
    Batch {
        version: PROTOCOL_VERSION,
        ops,
    }
}

fn rooted_tree() -> Tree {
    let mut tree = Tree::default();
    tree.add_root(id(0)).expect("test root");
    tree
}

pub(crate) fn surface(
    event: Rc<dyn Fn(Event)>,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<Surface>,
) -> Surface {
    Surface::new(
        rooted_tree(),
        id(0),
        Options::default().background,
        event,
        window,
        cx,
    )
}

pub(crate) use crate::headless::activate;

/// Opens test windows active, as a frontmost app's window opens: each opener is GPUI's
/// own (`TestAppContext::add_window_view`, `add_window`, `open_window`) followed by
/// [`activate`], so the window is key before the caller commits or installs anything.
/// GPUI's test window opens inactive; a test about an inactive window uses GPUI's
/// opener directly and says so.
pub(crate) trait OpenActive {
    /// [`TestAppContext::add_window_view`], then [`activate`].
    fn add_active_window_view<V, F>(
        &mut self,
        build: F,
    ) -> (gpui::Entity<V>, &mut VisualTestContext)
    where
        F: FnOnce(&mut gpui::Window, &mut gpui::Context<V>) -> V,
        V: 'static + gpui::Render;

    /// [`TestAppContext::add_window`], then [`activate`].
    fn add_active_window<V, F>(&mut self, build: F) -> gpui::WindowHandle<V>
    where
        F: FnOnce(&mut gpui::Window, &mut gpui::Context<V>) -> V,
        V: 'static + gpui::Render;

    /// [`TestAppContext::open_window`], then [`activate`].
    fn open_active_window<V, F>(
        &mut self,
        window_size: gpui::Size<gpui::Pixels>,
        build: F,
    ) -> gpui::WindowHandle<V>
    where
        F: FnOnce(&mut gpui::Window, &mut gpui::Context<V>) -> V,
        V: 'static + gpui::Render;
}

impl OpenActive for TestAppContext {
    fn add_active_window_view<V, F>(
        &mut self,
        build: F,
    ) -> (gpui::Entity<V>, &mut VisualTestContext)
    where
        F: FnOnce(&mut gpui::Window, &mut gpui::Context<V>) -> V,
        V: 'static + gpui::Render,
    {
        let (view, cx) = self.add_window_view(build);
        activate(cx);
        (view, cx)
    }

    fn add_active_window<V, F>(&mut self, build: F) -> gpui::WindowHandle<V>
    where
        F: FnOnce(&mut gpui::Window, &mut gpui::Context<V>) -> V,
        V: 'static + gpui::Render,
    {
        let window = self.add_window(build);
        activate(&mut VisualTestContext::from_window(window.into(), self));
        window
    }

    fn open_active_window<V, F>(
        &mut self,
        window_size: gpui::Size<gpui::Pixels>,
        build: F,
    ) -> gpui::WindowHandle<V>
    where
        F: FnOnce(&mut gpui::Window, &mut gpui::Context<V>) -> V,
        V: 'static + gpui::Render,
    {
        let window = self.open_window(window_size, build);
        activate(&mut VisualTestContext::from_window(window.into(), self));
        window
    }
}

/// What a test saw happen, in order.
type Log = Rc<RefCell<Vec<&'static str>>>;

/// A runner exit whose platform quit appends "quit" to the returned log, because the
/// test platform's quit does nothing.
fn quits() -> (crate::application::Exit, Log) {
    let log: Log = Rc::default();
    let recorded = log.clone();
    let exit = crate::application::Exit::new(Rc::new(move |_: &mut gpui::App| {
        recorded.borrow_mut().push("quit");
    }));
    (exit, log)
}

/// Applies one batch through the production surface path; GPUI's test harness then
/// draws the window before the update returns.
pub(crate) fn commit(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    ops: Vec<Op>,
) -> Result<(), dekto_core::ApplyError> {
    cx.update(|_, cx| view.update(cx, |view, cx| view.apply(batch(ops), cx)))
}

/// Applies every batch of a fixture, failing on the first rejection.
fn mount(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    fixture: Vec<Vec<Op>>,
) -> Result<(), dekto_core::ApplyError> {
    fixture
        .into_iter()
        .try_for_each(|ops| commit(cx, view, ops))
}

/// Bounds the retained renderer painted `node` with in the window's latest frame.
pub(crate) fn painted(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    node: NodeId,
) -> Option<Bounds<gpui::Pixels>> {
    cx.update(|_, cx| view.read(cx).renderer.painted_bounds(node))
}

/// The renderer's focus target.
pub(crate) fn focus_target(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> Option<NodeId> {
    cx.update(|_, cx| entity.read(cx).renderer.focus_target())
}

/// How many frames the renderer has drawn.
pub(crate) fn frames(cx: &mut gpui::VisualTestContext, view: &gpui::Entity<Surface>) -> u64 {
    cx.update(|_, cx| view.read(cx).renderer.frames())
}

/// Performs an accessibility action through the production entry point, as assistive
/// technology does.
pub(crate) fn act(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    target: crate::retained::a11y::ActionTarget,
    action: crate::retained::a11y::AccessibilityAction,
) {
    let weak = entity.downgrade();
    cx.update(|window, cx| {
        crate::application::accessibility_action(&weak, target, action, window, cx);
    });
}

/// Runs the frame callbacks the last frame queued; returns how many there were.
pub(crate) fn next(cx: &mut gpui::VisualTestContext) -> usize {
    cx.update(gpui::Window::simulate_next_frame)
}

/// Simulates frames until none is requested, settling the executor after each; a
/// window still requesting frames after 64 is a broken invariant.
pub(crate) fn settle(cx: &mut gpui::VisualTestContext) {
    for _ in 0..64 {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            return;
        }
        cx.run_until_parked();
    }
    unreachable!("measurement frames must settle");
}

/// Advances the fake clock, runs every task it made ready, then settles the executor:
/// [`support::TestWindow::advance`] for a bare test context.
pub(crate) fn advance(cx: &mut gpui::VisualTestContext, milliseconds: u64) {
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(milliseconds));
    while cx.background_executor.tick() {}
    cx.run_until_parked();
}

/// A vertical wheel of `distance` points (positive scrolls content up) at `(x, y)`.
pub(crate) fn wheel_at(cx: &mut gpui::VisualTestContext, x: f32, y: f32, distance: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(x), px(y)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-distance))),
        ..Default::default()
    });
}

/// [`wheel_at`] the point `(50, 50)`.
pub(crate) fn wheel(cx: &mut gpui::VisualTestContext, distance: f32) {
    wheel_at(cx, 50.0, 50.0, distance);
}

/// Submits one batch to a headless session and applies it, without drawing.
pub(crate) fn apply(native: &mut crate::headless::Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    Ok(())
}

pub(crate) mod fixtures;

pub(crate) mod random;

mod paragraphs;

mod rendering;

mod transport;

mod alert;

#[path = "file_dialog/tests.rs"]
mod file_dialog;
#[cfg(target_os = "macos")]
#[path = "file_dialog/macos/tests.rs"]
mod file_dialog_macos;
#[path = "file_dialog/window_tests.rs"]
mod file_dialog_windows;

#[path = "notifications/tests.rs"]
mod notifications;
#[cfg(target_os = "macos")]
#[path = "notifications/center/tests.rs"]
mod notifications_center;

#[cfg(target_os = "macos")]
#[path = "prompt/alert/tests.rs"]
mod own_alert;
#[path = "prompt/quit_alert/tests.rs"]
mod quit_alert;

#[path = "quit_driver/tests.rs"]
mod quit_driver;

#[path = "quit_gate/tests.rs"]
mod quit_gate;

mod styles;

mod depth;
mod dev_notice;

mod lifecycle;

mod bounds;

mod hidden;

mod legacy;

mod oracle;

mod differential;

mod incremental;

mod scroll;

mod scroll_indicators;

mod hover;

pub(crate) mod probe;

pub(crate) mod support;

mod focus;
mod focus_requests;
mod keyboard_focusable;

mod default_button;

mod accessibility;

mod list;

mod list_end;

mod list_scroll;

mod commit_requests;

mod scroll_requests;

mod layout_events;

mod sticky_focus;
mod windowed_focus;
mod windowed_measured;

mod input;

mod input_clicks;

mod typing;

mod secure_input;

mod secure_event_input;

mod controlled;

mod composition;

mod text_input_a11y;

mod images;

mod image_loading;

mod image_layout;

mod diagnostics;

mod animation;

mod slider_events;

mod slider;

mod stepper;

mod stepper_paint;

mod chevron;

mod field_ring;

mod first_click;

mod focus_ring;

mod field_frame;

mod date_field;

mod date_keys;

mod date_a11y;

mod split_drag;

mod table_layout;

mod table_paint;

mod windowed_hostile;

mod windowed_accessibility;

mod modal;

mod layer_order;

mod modal_focus;
mod modal_motion;

mod modal_a11y;

mod popover_a11y;

mod context_menu;

mod position;

mod pressed_labels;

mod flex_wrap;

mod flex_lines;

mod margin_auto;

mod aspect_ratio;

mod progress_bar;

mod cancel_press;

mod app_menu;

#[path = "app_menu/develop/tests.rs"]
mod app_menu_develop;

mod app_menu_edit;

mod text_selection;

mod text_selection_keys;

mod app_menu_js;

mod environment;

mod selection_paint;

mod text_autoscroll;

mod clipboard;

mod linking;

mod file_drag;

mod reorder;
mod reorder_autoscroll;

mod selection_emphasis;

mod stepper_a11y;

mod table_a11y;

mod window_drag;

mod window_router;
mod windows;
mod windows_close;
mod windows_environment;

mod text_ink;

mod color_pairs;

mod system_colors;

mod inactive_style;
mod sheet_inactive;
mod sheet_titlebar;
mod titlebar_frames;

mod input_caret;

mod font_family;

mod declared_fonts;

mod text_emphasis;

mod tabular_numbers;

mod borders;

mod shadows;

mod kerned_truncation;

mod session;
mod session_appearance;
mod session_fonts;
mod session_held;
mod session_states;
mod session_support;

mod status_icons;
mod status_item_model;

mod hidden_app;
mod main_window;
mod menu_bar_front;
mod menu_bar_sheets;
mod status_items;

#[cfg(target_os = "macos")]
#[path = "status_item/native/tests.rs"]
mod status_item_native;

mod stopped;

mod toggle_label;

mod segmented_layout;

mod squeezed_labels;

mod toolbar_inert;

mod toolbar_overflow;

mod toolbar_overflow_activation;

mod toolbar_overflow_focus;

mod toolbar_overflow_passes;

mod toolbar_overflow_slack;

mod picker_layout;

mod custom_fonts;

mod font_matching;
