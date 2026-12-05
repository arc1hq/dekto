//! The pointer session: the ancestor press a held press marks, and the one gesture
//! that has claimed the pointer. A press-down walks the claimants of `press::PRESS`
//! in order; this module holds what they leave behind and how it ends.
//!
//! The press and the claim are separate because they coexist: an input caret, text
//! selection, slider or reorder press also presses the pressable ancestors under it,
//! and a Stepper hold presses its Stepper. The claims exclude one another, and
//! [`Claim`] makes two of them unrepresentable. Each fresh press starts at most one:
//! the walk ends at the window-move, divider and Stepper claimants, an input caret
//! press and a slider press need their own node under the pointer, selectable Text
//! needs a Text one, and the reorder step refuses a press on any of those
//! (`list_press_target`) or after an input or slider took it.
//!
//! The list-selection press (a deferred collapse, a combobox row press) is not a
//! claim. It lives with the selectable-list registry, which paint reads, and runs
//! beside an armed reorder until the reorder starts dragging.
use super::{
    Renderer, drag::ReorderSession, input_caret::InputDrag, selection::TextDrag, slider,
    split::SplitDrag, stepper::Hold, window_drag::DragArm,
};
use dekto_core::{NodeId, Tree};
use gpui::{Pixels, Point, WindowTextSystem};

mod press;

/// The pointer state of one surface that a press-down starts and a release ends.
#[derive(Default)]
pub(super) struct PointerSession {
    /// The pressable node a held press delivers to, pressed with its ancestors until
    /// the release: set by an ordinary primary press and by a Stepper hold, cleared by
    /// the release, `cancel_press`, a stopped Stepper, or a commit that hides it.
    pub(super) press: Option<NodeId>,
    claim: Option<Claim>,
}

/// The one gesture that owns the pointer's moves until its release. Every release
/// ends it: the window move and the reorder in the surface's release listener, the
/// others in `Renderer::release`. Each variant says what else does.
pub(super) enum Claim {
    /// A press on a `window_drag` View or the titlebar strip, armed until it moves past
    /// its threshold (which starts the platform move), its release or a disarm. Every
    /// press-down disarms it first, and a commit that removes its View does too.
    /// `cancel_press` leaves it: a deactivation since press-down disarms it at the next
    /// move or release instead.
    WindowMove(DragArm),
    /// A held divider drag. A press-down on a divider band restarts it, a move without
    /// the button ends it as a release does, and a commit that invalidates its panes
    /// ends it silently.
    Divider(SplitDrag),
    /// A Stepper arrow held, repeating until it stops at an endpoint, which keeps the
    /// pressed half drawn until the release. A press-down on a Stepper ends any held
    /// claim first (`cancel_press`), and a focus change, deactivation or a Stepper no
    /// longer shown, enabled or in scope stops it (`revalidate_stepper`).
    Stepper(Hold),
    /// A press that placed the caret in the focused input, extending the selection while
    /// the button is held. A move after focus left the input ends it.
    Input(InputDrag),
    /// A press on selectable Text, extending the window's text selection, which
    /// outlives it. Dropping the selection ends it; so does Select All, and a move
    /// without the button.
    Text(TextDrag),
    /// A press on a slider, moving its value with the pointer until the release, which
    /// posts `slide_end` when the press posted `slide_start`. A press-down's slider step
    /// ends it first, and a commit that hides the slider ends it silently.
    Slider(slider::Drag),
    /// A press in a row of a reorderable list, armed and then dragging. Every
    /// press-down cancels it first, and a move without the button cancels it.
    /// `cancel_press` leaves it, because starting a drag runs `cancel_press`; the
    /// callers that end it too (an alert sheet, a file drag) call `cancel_reorder`, and
    /// a deactivated window ends it at the next frame.
    Reorder(Box<ReorderSession>),
}

/// The gesture state one [`Claim`] variant holds, so the session can hand it out by
/// type.
pub(super) trait Claimed: Sized {
    fn of(claim: &Claim) -> Option<&Self>;
    fn of_mut(claim: &mut Claim) -> Option<&mut Self>;
    fn into_claim(self) -> Claim;
    /// The state when `claim` holds this kind, else `claim` back.
    fn from_claim(claim: Claim) -> Result<Self, Claim>;
}

macro_rules! claimed {
    ($($variant:ident($state:ty)),* $(,)?) => {$(
        impl Claimed for $state {
            fn of(claim: &Claim) -> Option<&Self> {
                match claim {
                    Claim::$variant(state) => Some(state),
                    _ => None,
                }
            }

            fn of_mut(claim: &mut Claim) -> Option<&mut Self> {
                match claim {
                    Claim::$variant(state) => Some(state),
                    _ => None,
                }
            }

            fn into_claim(self) -> Claim {
                Claim::$variant(self)
            }

            fn from_claim(claim: Claim) -> Result<Self, Claim> {
                match claim {
                    Claim::$variant(state) => Ok(state),
                    other => Err(other),
                }
            }
        }
    )*};
}

claimed!(
    WindowMove(DragArm),
    Divider(SplitDrag),
    Stepper(Hold),
    Input(InputDrag),
    Text(TextDrag),
    Slider(slider::Drag),
);

// Boxed in the claim, so the unboxed session is what its module reads and writes.
impl Claimed for ReorderSession {
    fn of(claim: &Claim) -> Option<&Self> {
        match claim {
            Claim::Reorder(session) => Some(session),
            _ => None,
        }
    }

    fn of_mut(claim: &mut Claim) -> Option<&mut Self> {
        match claim {
            Claim::Reorder(session) => Some(session),
            _ => None,
        }
    }

    fn into_claim(self) -> Claim {
        Claim::Reorder(Box::new(self))
    }

    fn from_claim(claim: Claim) -> Result<Self, Claim> {
        match claim {
            Claim::Reorder(session) => Ok(*session),
            other => Err(other),
        }
    }
}

impl PointerSession {
    /// The claim's state when it is a `T`.
    #[inline]
    pub(super) fn get<T: Claimed>(&self) -> Option<&T> {
        self.claim.as_ref().and_then(T::of)
    }

    /// The claim's state when it is a `T`, to update in place.
    #[inline]
    pub(super) fn get_mut<T: Claimed>(&mut self) -> Option<&mut T> {
        self.claim.as_mut().and_then(T::of_mut)
    }

    /// Whether the claim is a `T`.
    #[inline]
    pub(super) fn holds<T: Claimed>(&self) -> bool {
        self.get::<T>().is_some()
    }

    /// Ends the claim when it is a `T` and returns its state; any other claim stays.
    pub(super) fn take<T: Claimed>(&mut self) -> Option<T> {
        match self.claim.take().map(T::from_claim) {
            Some(Ok(state)) => Some(state),
            Some(Err(other)) => {
                self.claim = Some(other);
                None
            }
            None => None,
        }
    }
}

/// What a claim did with a pointer move.
#[derive(Clone, Copy, Default)]
pub(super) struct ClaimMove {
    /// A frame must be drawn.
    pub(super) repaint: bool,
    /// An input drag moved the caret, so the platform's character coordinates are stale.
    pub(super) caret_moved: bool,
}

impl Renderer {
    /// Makes `state` the claim. When the previous press ended in a release or
    /// `cancel_press`, as every platform path ends it, the slot is empty here or holds
    /// the armed reorder this drag replaces. A claim still held lost its release; it
    /// ends as [`Renderer::end_claim`] ends it, without touching the ancestor press
    /// this press-down set.
    pub(super) fn start_claim<T: Claimed>(&mut self, tree: &Tree, state: T) {
        if let Some(replaced) = self.pointer.claim.replace(state.into_claim()) {
            self.end_claim(tree, replaced);
        }
    }

    /// Ends the claim when it is one that every release and `cancel_press` end: an
    /// input, text, Stepper, slider or divider drag. A window move or a reorder stays
    /// (see their variants). Returns whether a frame must be drawn.
    pub(super) fn end_held_claim(&mut self, tree: &Tree) -> bool {
        match self.pointer.claim.take() {
            Some(kept @ (Claim::WindowMove(_) | Claim::Reorder(_))) => {
                self.pointer.claim = Some(kept);
                false
            }
            Some(claim) => self.end_claim(tree, claim),
            None => false,
        }
    }

    /// Ends `claim`, already out of the slot, without completing it: a slider owes its
    /// `slide_end` and a divider its final inactive snapshot. Returns whether a frame
    /// must be drawn: a Stepper's pressed half, a divider's cursor and a reorder drag's
    /// dimmed source and line go away. The caller resets the ancestor press it owns.
    fn end_claim(&mut self, tree: &Tree, claim: Claim) -> bool {
        match claim {
            Claim::WindowMove(_) | Claim::Input(_) => false,
            Claim::Text(TextDrag) => {
                self.end_text_autoscroll();
                false
            }
            Claim::Stepper(_) => true,
            Claim::Slider(drag) => {
                self.finish_slider_drag(tree, drag);
                false
            }
            Claim::Divider(drag) => {
                self.finish_split_drag(drag, true);
                true
            }
            Claim::Reorder(session) => matches!(*session, ReorderSession::Dragging { .. }),
        }
    }

    /// The claim's response to a pointer move to `position`, after hover followed it;
    /// `primary` is whether the primary button is held. A window move answers earlier,
    /// before a file drag can take the move, and a Stepper hold tracks the pointer when
    /// the move re-arms the Stepper timer (`revalidate_stepper`).
    pub(super) fn move_claim(
        &mut self,
        tree: &mut Tree,
        position: Point<Pixels>,
        primary: bool,
        text: &WindowTextSystem,
    ) -> ClaimMove {
        let mut moved = ClaimMove::default();
        match self.pointer.claim {
            Some(Claim::Divider(_)) => moved.repaint = self.drag_split(tree, position, primary),
            Some(Claim::Reorder(_)) => moved.repaint = self.reorder_moved(tree, position, primary),
            Some(Claim::Input(_)) if primary => {
                moved.caret_moved = self.drag_input(tree, position, text);
                moved.repaint = moved.caret_moved;
            }
            // A moved thumb needs a frame and no layout.
            Some(Claim::Slider(_)) if primary => moved.repaint = self.drag_slider(tree, position),
            Some(Claim::Text(_)) => moved.repaint = self.drag_text(tree, position, primary),
            Some(Claim::WindowMove(_) | Claim::Stepper(_) | Claim::Input(_) | Claim::Slider(_))
            | None => {}
        }
        moved
    }
}
