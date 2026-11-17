use super::*;
use crate::{application::Surface, paragraph::paragraph};
use gpui::{AlignItems, FlexDirection, JustifyContent, Modifiers, TestAppContext, point};
use gpui::{Bounds, MouseButton, px, size};
use std::rc::Rc;
use std::{cell::RefCell, error::Error};
use tansy_core::{Batch, Event, EventKind, Kind, NodeId, NodeKind, NodeRef, Tree};
use tansy_core::{Length, NonNegative, Op, PROTOCOL_VERSION, Props, Style};

type TestResult = Result<(), Box<dyn Error>>;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("test ID: {error}"))
}

fn points(value: f64) -> Length {
    Length::Points(
        NonNegative::new(value).unwrap_or_else(|error| unreachable!("test points: {error}")),
    )
}

fn batch(ops: Vec<Op>) -> Batch {
    Batch {
        version: PROTOCOL_VERSION,
        ops,
    }
}

fn rooted_tree() -> Tree {
    let mut tree = Tree::default();
    tree.add_root(id(0))
        .unwrap_or_else(|error| unreachable!("test root: {error}"));
    tree
}

fn surface(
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
fn commit(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    ops: Vec<Op>,
) -> Result<(), tansy_core::ApplyError> {
    cx.update(|_, cx| view.update(cx, |view, cx| view.apply(batch(ops), cx)))
}

/// Applies every batch of a fixture, failing on the first rejection.
fn mount(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    fixture: Vec<Vec<Op>>,
) -> Result<(), tansy_core::ApplyError> {
    fixture
        .into_iter()
        .try_for_each(|ops| commit(cx, view, ops))
}

/// Bounds the retained renderer painted `node` with in the window's latest frame.
fn painted(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    node: NodeId,
) -> Option<Bounds<gpui::Pixels>> {
    cx.update(|_, cx| view.read(cx).renderer.painted_bounds(node))
}

mod fixtures;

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
