//! Native window moves from drag regions: `window_drag` Views and, in a transparent
//! titlebar, the implicit strip across the top of the window. Everything here runs on
//! the main thread from the latest frame's hit regions and the live tree; JS sees no
//! event, so a window moves while the JS thread is blocked or before its first commit.
//!
//! A primary press-down without Control claims a move when nothing on its hit path
//! takes the press (`press_interactive`) and no disabled node's box lies above it.
//! The claim arms only: it focuses, presses, selects and starts nothing. The move
//! starts on the first pointer move of `WINDOW_DRAG_THRESHOLD` with the button held,
//! through GPUI's `Window::start_window_move`, whose `AppKit` drag loop swallows the
//! release (so no state here ever waits for one). A release with no move after a
//! second click asks GPUI for the system's titlebar double-click action.
//!
//! The platform calls go through [`WindowControl`], made after the surface lease ends:
//! `AppKit`'s drag loop and a zoom can call back into the window.
use super::{Renderer, props};
use crate::application::Surface;
use dekto_core::{Kind, Layer, NodeId, NodeKind, NodeRef, Titlebar, TitlebarStyle, Tree};
use gpui::{App, Pixels, Point, Window};
use std::rc::Rc;

/// Distance in points from the press-down at which a claimed press starts a window
/// move. `AppKit` moves a titlebar on its first 1 pt step (TL-0), so a smaller slip
/// during a double-click still zooms and any larger one moves.
pub(super) const WINDOW_DRAG_THRESHOLD: f32 = 1.0;

/// The platform calls a claimed press makes. Production uses [`Native`]; tests
/// substitute a recorder, because GPUI's test window does not implement window moves.
pub(crate) trait WindowControl {
    /// Hands the current mouse-drag event to the platform, which moves the window
    /// until the button is released.
    fn start_move(&self, window: &Window);

    /// Applies the system's titlebar double-click action (zoom, minimize or nothing).
    fn double_click(&self, window: &Window);
}

/// GPUI's own window-move and titlebar double-click calls.
pub(crate) struct Native;

impl WindowControl for Native {
    fn start_move(&self, window: &Window) {
        window.start_window_move();
    }

    fn double_click(&self, window: &Window) {
        window.titlebar_double_click();
    }
}

/// Replaces [`Native`] for every surface of the app while installed.
pub(crate) struct Controls(pub(crate) Rc<dyn WindowControl>);

impl gpui::Global for Controls {}

/// A platform call a pointer event resolved to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowEffect {
    /// Start a window move with the current event.
    StartMove,
    /// The titlebar double-click action.
    DoubleClick,
}

impl WindowEffect {
    /// Makes the call through the installed [`Controls`], else [`Native`]. Call it
    /// with no surface lease held and while the event that resolved it is current.
    pub(crate) fn perform(self, window: &Window, cx: &App) {
        let control: Rc<dyn WindowControl> = match cx.try_global::<Controls>() {
            Some(Controls(control)) => control.clone(),
            None => Rc::new(Native),
        };
        match self {
            Self::StartMove => control.start_move(window),
            Self::DoubleClick => control.double_click(window),
        }
    }
}

/// Counts each platform call instead of making it.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Recorded {
    pub(crate) moves: std::cell::Cell<usize>,
    pub(crate) double_clicks: std::cell::Cell<usize>,
}

#[cfg(test)]
impl WindowControl for Recorded {
    fn start_move(&self, _: &Window) {
        self.moves.set(self.moves.get() + 1);
    }

    fn double_click(&self, _: &Window) {
        self.double_clicks.set(self.double_clicks.get() + 1);
    }
}

/// What a press-down knows about the window besides the tree and its regions.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Press {
    /// The titlebar the environment currently publishes.
    pub(crate) titlebar: Titlebar,
    /// The window is in native full screen, where no press claims a move.
    pub(crate) full_screen: bool,
    /// The press's click count, which a double-click is told by.
    pub(crate) click_count: usize,
    /// The press already closed the topmost popover, whose full-window region lies
    /// above the content it may move the window from.
    pub(crate) beneath_popover: bool,
}

impl Press {
    /// The press context of `surface`'s window. The strip height is the published
    /// environment `titlebar`, which native launch sets; a surface without an
    /// environment controller has the standard titlebar and so no strip.
    pub(crate) fn new(
        surface: &Surface,
        window: &Window,
        click_count: usize,
        beneath_popover: bool,
    ) -> Self {
        Self {
            titlebar: surface
                .environment
                .as_ref()
                .map_or_else(Titlebar::default, |environment| {
                    environment.state.published.titlebar
                }),
            full_screen: window.is_fullscreen(),
            click_count,
            beneath_popover,
        }
    }

    /// Whether `position` lies in the implicit titlebar strip.
    fn in_strip(&self, position: Point<Pixels>) -> bool {
        self.titlebar.style == TitlebarStyle::Transparent
            && f64::from(f32::from(position.y)) < self.titlebar.height
    }
}

/// What claimed a press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Claim {
    /// A `window_drag` View outside any layer.
    Region(NodeId),
    /// The implicit titlebar strip, reached at the root or on a blocking layer's
    /// backdrop.
    Strip,
}

/// A claimed press waiting for its first move or its release: the pointer claim of a
/// window move.
#[derive(Clone, Copy, Debug)]
pub(super) struct DragArm {
    origin: Point<Pixels>,
    click_count: usize,
    claim: Claim,
    /// The window was active at press-down, so a later deactivation disarms.
    active: bool,
}

#[cfg(test)]
thread_local! {
    // Thread-local counting isolates concurrent tests without timing or locks.
    pub(crate) static CLAIM_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether a primary press on `node`, or on a descendant whose walk reaches it,
/// is taken from the window: by an ordinary press step (the press, focus, input,
/// slider, stepper, text-selection and context-menu triggers, each the predicate
/// that step itself tests), or by a node whose accessibility state is `disabled`,
/// which takes it and does nothing, as `AppKit`'s disabled controls do. Divider and
/// disclosure bands, and disabled boxes above the topmost region, are not nodes on
/// the walk, so `HitIndex::drag_hit` reports them; list gestures resolve through
/// scroll containers too, so `list_takes_press` asks their own resolver.
fn press_interactive(node: NodeRef<'_>) -> bool {
    if matches!(
        node.kind(),
        NodeKind::Element(Kind::TextInput(_) | Kind::Slider(_) | Kind::Stepper(_))
    ) {
        return true;
    }
    let Some(declared) = props(node) else {
        return false;
    };
    declared.press
        || declared.context_menu
        || super::focus::can_focus(node)
        || (declared.selectable && matches!(node.kind(), NodeKind::Element(Kind::Text(_))))
        || super::nodes::declares_disabled(declared)
}

impl Renderer {
    /// Whether the list-selection or reorder step takes a press at `position`: the
    /// list their shared resolver finds selects, or reorders and a row lies there.
    /// Free without lists; else O(depth) plus one row lookup, as those steps.
    fn list_takes_press(&mut self, tree: &Tree, position: Point<Pixels>) -> bool {
        if self.lists.is_empty() {
            return false;
        }
        let Some((list, row)) = self.list_press_target(tree, position, false) else {
            return false;
        };
        tree.get(list)
            .and_then(props)
            .and_then(|declared| declared.list.as_deref())
            .is_some_and(|config| config.selection.is_some() || (config.reorder && row.is_some()))
    }

    /// A primary press-down without Control at `position`, after popover light
    /// dismiss and before every other press step. Claims and arms a window move when
    /// no node from the hit to the root is interactive or a layer, and a `window_drag`
    /// View lies on that path or the press is in the implicit strip; under a
    /// blocking sheet or modal only the strip outside its panel claims. A claim
    /// keeps focus and cancels a pending Tab traversal, as every press does. Returns
    /// whether it claimed, in which case the caller skips the other steps.
    /// O(depth): the walk visits ancestors only.
    pub(crate) fn claim_window_drag(
        &mut self,
        tree: &Tree,
        position: Point<Pixels>,
        press: Press,
    ) -> bool {
        self.disarm_window_drag();
        if press.full_screen {
            return false;
        }
        let Some(claim) = self.resolve_claim(tree, position, press) else {
            return false;
        };
        let arm = DragArm {
            origin: position,
            click_count: press.click_count,
            claim,
            active: !self.focus.inactive,
        };
        self.start_claim(tree, arm);
        self.focus.traversal = None;
        self.focus.cancel_reveal();
        // An earlier press whose release never arrived must not complete on this one.
        self.hits.cancel_presses();
        self.interaction.pointer = Some(position);
        true
    }

    /// What claims a press at `position`, if anything does.
    fn resolve_claim(
        &mut self,
        tree: &Tree,
        position: Point<Pixels>,
        press: Press,
    ) -> Option<Claim> {
        let strip = press.in_strip(position).then_some(Claim::Strip);
        let hit = match self.hits.drag_hit(position, press.beneath_popover) {
            super::hit::DragHit::Nothing if self.list_takes_press(tree, position) => return None,
            super::hit::DragHit::Nothing => return strip,
            super::hit::DragHit::Taken => return None,
            super::hit::DragHit::Backdrop(sheet) => {
                return strip.filter(|_| !self.painted_contains(sheet, position));
            }
            super::hit::DragHit::Node(hit) => hit,
        };
        // The whole path, not up to the first region: focus moves to any eligible
        // ancestor and a press marks every pressable region under the pointer, so an
        // interactive node above a region takes the press too.
        let mut region = None;
        let mut cursor = tree.get(hit);
        while let Some(node) = cursor {
            test_count!(CLAIM_VISITS);
            let declared = props(node);
            if let Some(layer) = declared.and_then(|declared| declared.layer.as_deref()) {
                // A press that hit a modal's own box hit nothing inside it: its backdrop.
                // Occlusion makes a hit modal the topmost one painted.
                let backdrop = node.id() == hit && matches!(layer, Layer::Modal(_));
                return strip.filter(|_| backdrop);
            }
            if press_interactive(node) {
                return None;
            }
            if region.is_none() && declared.is_some_and(dekto_core::Props::window_drag) {
                region = Some(Claim::Region(node.id()));
            }
            cursor = node.parent();
        }
        region
            .or(strip)
            .filter(|_| !self.list_takes_press(tree, position))
    }

    /// Whether the latest frame painted `id`'s border box over `position`.
    fn painted_contains(&self, id: NodeId, position: Point<Pixels>) -> bool {
        self.nodes
            .slot(id)
            .and_then(|slot| self.nodes.get(slot).painted)
            .is_some_and(|painted| painted.bounds.contains(&position))
    }

    /// A pointer move to `position`; `held` is whether the primary button is down.
    /// The first move of an armed press past the threshold disarms and returns the
    /// move to start. A move with the button up means `AppKit` or another window took
    /// the release, and a deactivation since press-down ends the gesture: both
    /// disarm. O(1).
    pub(crate) fn window_drag_moved(
        &mut self,
        position: Point<Pixels>,
        held: bool,
    ) -> Option<WindowEffect> {
        let arm = *self.pointer.get::<DragArm>()?;
        if !held || (arm.active && self.focus.inactive) {
            self.disarm_window_drag();
            return None;
        }
        let along = f32::from(position.x - arm.origin.x);
        let across = f32::from(position.y - arm.origin.y);
        if along * along + across * across < WINDOW_DRAG_THRESHOLD * WINDOW_DRAG_THRESHOLD {
            return None;
        }
        self.disarm_window_drag();
        Some(WindowEffect::StartMove)
    }

    /// A button release. Disarms; the primary release of an unmoved second click
    /// returns the double-click action.
    pub(crate) fn window_drag_released(&mut self, primary: bool) -> Option<WindowEffect> {
        let arm = self.pointer.take::<DragArm>()?;
        (primary && arm.click_count == 2 && !(arm.active && self.focus.inactive))
            .then_some(WindowEffect::DoubleClick)
    }

    /// Ends an armed press, for every press-down before it is resolved.
    pub(crate) fn disarm_window_drag(&mut self) {
        self.pointer.take::<DragArm>();
    }

    /// Disarms when a commit destroyed, detached or hid the claiming View or removed
    /// its `window_drag`. One `Option` test unless armed by a View; then O(depth).
    pub(super) fn commit_window_drag(&mut self, tree: &Tree) {
        let Some(&DragArm {
            claim: Claim::Region(region),
            ..
        }) = self.pointer.get::<DragArm>()
        else {
            return;
        };
        let declared = tree
            .get(region)
            .and_then(props)
            .is_some_and(dekto_core::Props::window_drag);
        if !declared || !self.shown(tree, region) {
            self.disarm_window_drag();
        }
    }

    /// Whether a claimed press is armed.
    #[cfg(test)]
    pub(crate) fn window_drag_armed(&self) -> bool {
        self.pointer.holds::<DragArm>()
    }

    /// How many disabled boxes the latest frame recorded.
    #[cfg(test)]
    pub(crate) fn disabled_boxes(&self) -> usize {
        self.hits.disabled_count()
    }
}
