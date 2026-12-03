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

pub(crate) mod fixtures;

mod paragraphs;

mod rendering;

mod transport;

mod alert;

mod styles;

mod depth;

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

mod accessibility;

mod list;

mod list_scroll;
mod sticky_focus;
mod windowed_focus;
mod windowed_measured;

mod input;

mod typing;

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

mod flex_wrap;

mod flex_lines;

mod margin_auto;

mod aspect_ratio;

mod progress_bar;

mod cancel_press;

mod app_menu;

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

mod text_ink;

mod inactive_style;

mod input_caret;

mod font_family;

mod text_emphasis;

mod tabular_numbers;

mod borders;

mod shadows;

mod kerned_truncation;

mod session;
mod session_appearance;
mod session_held;
mod session_states;
mod session_support;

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
