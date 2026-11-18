//! The insertion point of an editable `TextInput` (CARET-1): its ink and its blink.
//!
//! `AppKit` (macOS 26, `NSTextInsertionIndicator`) draws the caret in
//! `NSColor.textInsertionPointColor`, the accent, whatever colour the text declares, and
//! blinks it with one repeating 1 s animation group: a 650 ms segment that ramps opacity
//! 0 → 1 in four 37.5 ms steps and holds it, then a 350 ms segment that ramps 1 → 0 the
//! same way and holds it. An edit, a caret move or regaining key stops the animation, shows
//! the caret solid and starts the cycle again; a window that is not key hides the caret.
//!
//! Native draws the caret either shown or not, switching where `AppKit`'s ramp crosses half
//! opacity, 75 ms into each segment, so each blink is one repaint, never a fade of
//! frames. From a restart (focus gain, edit, caret or selection move, input-method update,
//! window becoming key) the caret is shown for 725 ms (the 650 ms hold plus half the
//! ramp out), hidden for 350 ms and shown for 650 ms from then on.
//!
//! Everything here runs in Rust from the frame's own state. Paint reads the phase once
//! per frame, after the recording pass; the surface then owns at most one timer, armed
//! from that frame for the next toggle, whose wake only requests a frame: no layout
//! work, no op batch and no JS, so a caret blinks while JS is blocked. Without a focused
//! editable input that drew an empty-range caret in a key window there is no timer.

use super::{Renderer, Slot};
use gpui::Hsla;
use std::time::{Duration, Instant};
use tansy_core::{Kind, NodeId, NodeKind, Tree};

/// `AppKit`'s default on segment (`NSTextInsertionPointBlinkPeriodOn` unset): the ramp
/// in plus the hold.
const ON: Duration = Duration::from_millis(650);

/// `AppKit`'s default off segment (`NSTextInsertionPointBlinkPeriodOff` unset): the
/// ramp out plus the hidden hold.
const OFF: Duration = Duration::from_millis(350);

/// Where `AppKit`'s four 37.5 ms opacity steps reach one half: two steps into a ramp.
const HALF_RAMP: Duration = Duration::from_millis(75);

/// The caret's phase at one instant after its last restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Phase {
    /// Whether the caret is drawn.
    pub(crate) shown: bool,
    /// Time from the restart to the next toggle, strictly later than the instant asked
    /// about, so a wake at exactly a boundary always moves on to the next one. `None`
    /// only past `Duration`'s range.
    pub(crate) next: Option<Duration>,
}

/// The phase `elapsed` after a restart. A boundary belongs to the phase it starts.
pub(crate) fn phase(elapsed: Duration) -> Phase {
    let first_off = ON + HALF_RAMP;
    if elapsed < first_off {
        return Phase {
            shown: true,
            next: Some(first_off),
        };
    }
    let (elapsed, first_off) = (elapsed.as_nanos(), first_off.as_nanos());
    let cycle = (ON + OFF).as_nanos();
    // The start of the hidden segment `elapsed` lies in or after.
    let hidden_at = first_off + (elapsed - first_off) / cycle * cycle;
    let shown_at = hidden_at + OFF.as_nanos();
    let (shown, next) = if elapsed < shown_at {
        (false, shown_at)
    } else {
        (true, hidden_at + cycle)
    };
    Phase {
        shown,
        next: u64::try_from(next).ok().map(Duration::from_nanos),
    }
}

/// What restarted the phase: the input and the edit revision it showed. Core bumps the
/// revision on every text, selection and marked-text change, so a new revision is an
/// edit, a caret move or an input-method update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Restart {
    input: NodeId,
    revision: u64,
    at: Instant,
}

/// The blink between frames. Only `Renderer::caret_frame` writes it.
#[derive(Debug, Default)]
pub(super) struct Blink {
    restart: Option<Restart>,
    /// The next toggle of the latest frame's blinking caret.
    deadline: Option<Instant>,
}

/// The caret one frame paints: which input owns it and in what ink, and whether it shows.
#[derive(Clone, Copy, Debug)]
pub(super) struct Caret {
    /// The focused editable input; a read-only input, or one whose accessibility state
    /// declares it disabled, keeps its value ink and never blinks.
    slot: Option<Slot>,
    ink: CaretInk,
}

/// How an editable input paints its caret this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CaretInk {
    /// The palette's insertion point colour, before ancestor opacity.
    pub(super) color: Hsla,
    /// False in a hidden blink phase: the caret quad is not drawn. Its geometry, and so
    /// every input-method rectangle, is unchanged.
    pub(super) shown: bool,
}

impl Caret {
    /// No input owns the caret ink: a reorder preview, which draws no caret.
    pub(super) const NONE: Self = Self {
        slot: None,
        ink: CaretInk {
            color: Hsla {
                h: 0.0,
                s: 0.0,
                l: 0.0,
                a: 0.0,
            },
            shown: true,
        },
    };

    /// The ink the input in `slot` paints its caret with, or `None` for today's value ink.
    pub(super) fn of(&self, slot: Slot) -> Option<CaretInk> {
        (self.slot == Some(slot)).then_some(self.ink)
    }
}

impl Renderer {
    /// The frame's caret, read once after the recording pass and before paint ops are
    /// emitted. Restarts the phase when the blinking input or its edit revision changed
    /// since the frame before, and stores the next toggle for `caret_deadline`. Out of
    /// line, so the paint loops carry one call per frame.
    #[inline(never)]
    pub(super) fn caret_frame(&mut self, tree: &Tree) -> Caret {
        // An input whose accessibility state declares it disabled keeps the read-only
        // caret.
        let editable = self.focused_input(tree).filter(|&id| {
            !self.focus.inactive
                && matches!(
                    tree.get(id).map(tansy_core::NodeRef::kind),
                    Some(NodeKind::Element(Kind::TextInput(input)))
                        if input.editable && !super::nodes::declares_disabled(&input.props)
                )
        });
        let slot = editable.and_then(|id| self.nodes.slot(id));
        let color = self.selection_look.colors.insertion_point;
        // A blink needs a caret drawn this frame at an empty selection, and a clock, which
        // is read only then.
        let blinking = editable.zip(slot).and_then(|(id, slot)| {
            let edit = tree.edit_state(id)?;
            let input = self.nodes.get(slot).input_ref()?;
            let now = self.tooltip_clock.as_ref()?.now();
            (edit.selection().anchor == edit.selection().head && input.drew_caret(self.frame))
                .then_some((id, edit.revision(), now))
        });
        let Some((input, revision, now)) = blinking else {
            self.blink = Blink::default();
            return Caret {
                slot,
                ink: CaretInk { color, shown: true },
            };
        };
        let restart = match self.blink.restart {
            Some(restart) if restart.input == input && restart.revision == revision => restart,
            _ => Restart {
                input,
                revision,
                at: now,
            },
        };
        let phase = phase(now.saturating_duration_since(restart.at));
        self.blink = Blink {
            restart: Some(restart),
            deadline: phase.next.and_then(|next| restart.at.checked_add(next)),
        };
        Caret {
            slot,
            ink: CaretInk {
                color,
                shown: phase.shown,
            },
        }
    }

    /// The next caret toggle the latest frame scheduled, if its caret blinks.
    pub(crate) fn caret_deadline(&self) -> Option<Instant> {
        self.blink.deadline
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Phase, phase};

    fn at(milliseconds: u64) -> Phase {
        phase(Duration::from_millis(milliseconds))
    }

    fn shown_until(milliseconds: u64) -> Phase {
        Phase {
            shown: true,
            next: Some(Duration::from_millis(milliseconds)),
        }
    }

    fn hidden_until(milliseconds: u64) -> Phase {
        Phase {
            shown: false,
            next: Some(Duration::from_millis(milliseconds)),
        }
    }

    #[test]
    fn a_restart_shows_the_caret_then_blinks_at_the_measured_boundaries() {
        assert_eq!(at(0), shown_until(725));
        assert_eq!(at(724), shown_until(725));
        // A boundary starts the phase after it, and the next one is strictly later.
        assert_eq!(at(725), hidden_until(1075));
        assert_eq!(at(1074), hidden_until(1075));
        assert_eq!(at(1075), shown_until(1725));
        assert_eq!(at(1724), shown_until(1725));
        assert_eq!(at(1725), hidden_until(2075));
        assert_eq!(at(10_725), hidden_until(11_075));
        assert_eq!(at(11_075), shown_until(11_725));
    }

    #[test]
    fn every_next_toggle_is_strictly_later() {
        for milliseconds in (0..5_000).step_by(5) {
            let elapsed = Duration::from_millis(milliseconds);
            let next = phase(elapsed).next;
            assert!(next.is_some_and(|next| next > elapsed), "{milliseconds} ms");
        }
    }

    #[test]
    fn the_last_representable_toggle_ends_the_schedule() {
        let late = phase(Duration::MAX);
        assert_eq!(late.next, None);
    }
}
