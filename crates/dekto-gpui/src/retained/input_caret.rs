//! The insertion point of an editable `TextInput` (CARET-1): its ink and its blink.
//!
//! `AppKit` (macOS 26, `NSTextInsertionIndicator`) draws the caret in
//! `NSColor.textInsertionPointColor`, the accent, whatever colour the text declares, and
//! blinks it with one repeating animation group: an on segment
//! (`NSTextInsertionPointBlinkPeriodOn`, 650 ms when unset) that ramps opacity 0 → 1 in
//! four 37.5 ms steps and holds it, then an off segment (`…Off`, 350 ms) that ramps
//! 1 → 0 the same way and holds it. An edit, a caret move or regaining key stops the
//! animation, shows the caret solid for one on segment and starts the cycle at the off
//! segment; a window that is not key hides the caret, and so does a non-empty selection.
//!
//! Native draws the caret either shown or not, switching where `AppKit`'s ramp crosses half
//! opacity, two steps into each segment, so each blink is one repaint, never a fade of
//! frames. With the defaults, from a restart (focus gain, edit, caret or selection move,
//! input-method update, window becoming key) the caret is shown for 725 ms (the 650 ms
//! hold plus half the ramp out), hidden for 350 ms and shown for 650 ms from then on.
//! With "Prefer non-blinking text insertion indicator" (macOS 15+) the caret stays shown.
//!
//! Everything here runs in Rust from the frame's own state. Paint reads the phase once
//! per frame, after the recording pass; the surface then owns at most one timer, armed
//! from that frame for the next toggle, whose wake only requests a frame: no layout
//! work, no op batch and no JS, so a caret blinks while JS is blocked. Without a focused
//! editable input that drew an empty-range caret in a key window there is no timer. The
//! settings are read only where the palette is (`selection_colors`), never per frame.

use super::{Renderer, Slot};
use dekto_core::{Kind, NodeId, NodeKind, NodeSet, Tree, editing::ByteOffset};
use gpui::Hsla;
use std::time::{Duration, Instant};

/// `AppKit`'s default on segment (`NSTextInsertionPointBlinkPeriodOn` unset): the ramp
/// in plus the hold.
const ON: Duration = Duration::from_millis(650);

/// `AppKit`'s default off segment (`NSTextInsertionPointBlinkPeriodOff` unset): the
/// ramp out plus the hidden hold.
const OFF: Duration = Duration::from_millis(350);

/// Where `AppKit`'s four 37.5 ms opacity steps reach one half: two steps into a ramp.
const HALF_RAMP: Duration = Duration::from_millis(75);

/// The shortest segment native keeps, in milliseconds. `AppKit` honoured every positive
/// value probed, down to 0.01 ms, where its render server flickers below one display
/// frame; native toggles by repainting the window, so it stops at 1 ms, which keeps the
/// cycle non-zero and already toggles faster than any display shows.
const MIN_SEGMENT_MILLISECONDS: f64 = 1.0;

/// The longest segment native keeps, in milliseconds: 10^8 (about 28 hours), the largest
/// value probed, which `AppKit` honoured (an off segment of 100 000 s; an on segment that
/// long shows the caret solid). Longer settings clamp to it, which keeps every deadline
/// representable and looks the same.
const MAX_SEGMENT_MILLISECONDS: f64 = 100_000_000.0;

/// The on and off segments of one blink cycle. Each lies in
/// [`MIN_SEGMENT_MILLISECONDS`, `MAX_SEGMENT_MILLISECONDS`], so the cycle is never zero
/// and every sum below stays far inside `Duration`'s range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BlinkPeriods {
    on: Duration,
    off: Duration,
}

impl BlinkPeriods {
    /// `AppKit`'s periods with neither default set: 650 ms on, 350 ms off.
    pub(crate) const DEFAULT: Self = Self { on: ON, off: OFF };

    /// The periods from `NSTextInsertionPointBlinkPeriodOn` and `…Off` as
    /// `NSUserDefaults.doubleForKey:` reads them, in milliseconds: 0 when a key is unset
    /// or holds no number, and a numeric string's value. Each key falls back alone, as
    /// `AppKit` does (CARET-1b probe): zero, a negative value or one that is not finite
    /// takes that key's default (650 or 350), and any positive value is honoured, clamped
    /// to the segment bounds.
    pub(crate) fn from_milliseconds(on: f64, off: f64) -> Self {
        Self {
            on: segment(on, ON),
            off: segment(off, OFF),
        }
    }

    /// Where a ramp in a segment this long crosses half opacity: two of its four steps.
    /// `AppKit` keeps 37.5 ms steps and spreads the ramp over the whole segment when the
    /// segment is shorter than the 150 ms ramp (probe: 25 ms steps in a 100 ms segment).
    fn half_ramp(segment: Duration) -> Duration {
        HALF_RAMP.min(segment / 2)
    }
}

/// One segment from its setting in milliseconds, or `default` when the setting is not a
/// positive finite number.
fn segment(milliseconds: f64, default: Duration) -> Duration {
    if !milliseconds.is_finite() || milliseconds <= 0.0 {
        return default;
    }
    let clamped = milliseconds.clamp(MIN_SEGMENT_MILLISECONDS, MAX_SEGMENT_MILLISECONDS);
    // The clamp keeps the value positive, finite and small; the fallback is unreachable.
    Duration::try_from_secs_f64(clamped / 1000.0).unwrap_or(default)
}

/// How the insertion point blinks, from the user's settings. Read only where the
/// palette is read: when a surface installs, on appearance and activation changes, and
/// when the system reports a change of the non-blinking preference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CaretSettings {
    /// The blink cycle.
    pub(crate) periods: BlinkPeriods,
    /// Accessibility's "Prefer non-blinking text insertion indicator"
    /// (`AXPrefersNonBlinkingTextInsertionIndicator`, macOS 15+): the caret stays shown
    /// and nothing wakes for it.
    pub(crate) steady: bool,
}

impl CaretSettings {
    /// `AppKit`'s defaults: 650 / 350 ms, blinking.
    pub(crate) const DEFAULT: Self = Self {
        periods: BlinkPeriods::DEFAULT,
        steady: false,
    };
}

impl Default for CaretSettings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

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

/// The phase `elapsed` after a restart with `periods`. A boundary belongs to the phase
/// it starts. The caret is shown through the first on segment and the off ramp's first
/// half, hidden until the next on ramp is half way, and so on each cycle.
pub(crate) fn phase(elapsed: Duration, periods: BlinkPeriods) -> Phase {
    let BlinkPeriods { on, off } = periods;
    let first_off = on + BlinkPeriods::half_ramp(off);
    if elapsed < first_off {
        return Phase {
            shown: true,
            next: Some(first_off),
        };
    }
    // Never saturates: half the off ramp is at most half the off segment.
    let hidden_for =
        (off.saturating_sub(BlinkPeriods::half_ramp(off)) + BlinkPeriods::half_ramp(on)).as_nanos();
    let (elapsed, first_off) = (elapsed.as_nanos(), first_off.as_nanos());
    // Non-zero: each segment is at least one millisecond.
    let cycle = (on + off).as_nanos();
    // The start of the hidden segment `elapsed` lies in or after.
    let hidden_at = first_off + (elapsed - first_off) / cycle * cycle;
    let shown_at = hidden_at + hidden_for;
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

/// The pointer claim of a press in the focused input, which extends the input's selection
/// while the press is held.
#[derive(Clone, Copy)]
pub(super) struct InputDrag {
    pub(super) input: NodeId,
    /// Set by a press that left the caret and the selection as they were, until a move to
    /// another place selects from there.
    pub(super) origin: Option<PressOrigin>,
}

/// Where in an input's text a press came down.
#[derive(Clone, Copy)]
pub(super) struct PressOrigin {
    pub(super) offset: ByteOffset,
    /// The edit revision `offset` is of; in any other text it may name no boundary.
    pub(super) revision: u64,
}

/// The renderer's text input state that outlives one event: the multiline inputs and
/// the focused input's caret blink. A window without inputs never fills `multiline`.
#[derive(Default)]
pub(super) struct Inputs {
    /// Inputs realized with a `multiline` declaration; `sync_multiline` drops those no
    /// longer realized.
    pub(super) multiline: NodeSet,
    /// The focused editable input's caret blink, written once per frame.
    blink: Blink,
}

impl Inputs {
    /// Drops every multiline input that is no longer realized in `nodes`.
    pub(super) fn retain_realized(&mut self, nodes: &super::Nodes) {
        self.multiline.retain(|id| nodes.slot(*id).is_some());
    }
}

/// The blink between frames. Only `Renderer::caret_frame` writes the phase, and only
/// `Renderer::set_caret_settings` the settings.
#[derive(Debug, Default)]
pub(super) struct Blink {
    settings: CaretSettings,
    restart: Option<Restart>,
    /// The next toggle of the latest frame's blinking caret.
    deadline: Option<Instant>,
}

impl Blink {
    /// No caret blinks: the next one restarts solid, and no toggle is due.
    fn stop(&mut self) {
        self.restart = None;
        self.deadline = None;
    }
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
                    tree.get(id).map(dekto_core::NodeRef::kind),
                    Some(NodeKind::Element(Kind::TextInput(input)))
                        if input.editable && !super::nodes::declares_disabled(&input.props)
                )
        });
        let slot = editable.and_then(|id| self.nodes.slot(id));
        let color = self.selection_look.colors.insertion_point;
        let edit = editable.and_then(|id| Some((id, tree.edit_state(id)?)));
        // `AppKit` hides the insertion point while a range is selected (CARET-1 probe);
        // the geometry stays, so input-method rectangles do not move.
        let ranged = edit.is_some_and(|(_, edit)| edit.selection().anchor != edit.selection().head);
        // A blink needs a caret drawn this frame at an empty selection, blinking allowed
        // by the settings, and a clock, which is read only then.
        let blinking = edit.zip(slot).and_then(|((id, edit), slot)| {
            let input = self.nodes.get(slot).input_ref()?;
            if ranged || self.inputs.blink.settings.steady || !input.drew_caret(self.frame) {
                return None;
            }
            let now = self.tooltip_clock.as_ref()?.now();
            Some((id, edit.revision(), now))
        });
        let Some((input, revision, now)) = blinking else {
            self.inputs.blink.stop();
            return Caret {
                slot,
                ink: CaretInk {
                    color,
                    shown: !ranged,
                },
            };
        };
        let restart = match self.inputs.blink.restart {
            Some(restart) if restart.input == input && restart.revision == revision => restart,
            _ => Restart {
                input,
                revision,
                at: now,
            },
        };
        let phase = phase(
            now.saturating_duration_since(restart.at),
            self.inputs.blink.settings.periods,
        );
        self.inputs.blink.restart = Some(restart);
        self.inputs.blink.deadline = phase.next.and_then(|next| restart.at.checked_add(next));
        Caret {
            slot,
            ink: CaretInk {
                color,
                shown: phase.shown,
            },
        }
    }

    /// Replaces the blink settings. True when they changed, so a frame must redraw; the
    /// blinking caret then restarts solid under the new settings.
    pub(crate) fn set_caret_settings(&mut self, settings: CaretSettings) -> bool {
        if self.inputs.blink.settings == settings {
            return false;
        }
        self.inputs.blink.settings = settings;
        self.inputs.blink.stop();
        true
    }

    /// The next caret toggle the latest frame scheduled, if its caret blinks.
    pub(crate) fn caret_deadline(&self) -> Option<Instant> {
        self.inputs.blink.deadline
    }
}

#[cfg(test)]
mod tests {
    use super::{BlinkPeriods, Duration, Phase, phase};

    fn at(milliseconds: u64) -> Phase {
        phase(Duration::from_millis(milliseconds), BlinkPeriods::DEFAULT)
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

    fn periods(on: u64, off: u64) -> BlinkPeriods {
        BlinkPeriods {
            on: Duration::from_millis(on),
            off: Duration::from_millis(off),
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
    fn the_user_periods_set_the_segments_and_keep_the_37_5_ms_steps() {
        // CARET-1's probe: 200 / 800 ms, the steps unchanged, so each switch is still
        // 75 ms into its segment.
        let custom = periods(200, 800);
        let at = |milliseconds| phase(Duration::from_millis(milliseconds), custom);
        assert_eq!(at(0), shown_until(275));
        assert_eq!(at(275), hidden_until(1075));
        assert_eq!(at(1075), shown_until(1275));
        assert_eq!(at(1275), hidden_until(2075));
    }

    #[test]
    fn a_segment_shorter_than_the_ramp_switches_half_way_through_it() {
        // `AppKit` spreads the four steps over a 100 ms segment (25 ms each), so half
        // opacity is 50 ms in; a 350 ms off segment keeps its 75 ms.
        let short = periods(100, 350);
        let at = |milliseconds| phase(Duration::from_millis(milliseconds), short);
        assert_eq!(at(0), shown_until(175));
        // Hidden from 75 ms into the off segment to 50 ms into the next on segment.
        assert_eq!(at(175), hidden_until(500));
        assert_eq!(at(500), shown_until(625));
        assert_eq!(at(625), hidden_until(950));
    }

    #[test]
    fn every_next_toggle_is_strictly_later() {
        for custom in [
            BlinkPeriods::DEFAULT,
            periods(1, 1),
            periods(100, 30),
            periods(5, 900),
        ] {
            for milliseconds in (0..5_000).step_by(5) {
                let elapsed = Duration::from_millis(milliseconds);
                let next = phase(elapsed, custom).next;
                assert!(
                    next.is_some_and(|next| next > elapsed),
                    "{custom:?} {milliseconds} ms"
                );
            }
        }
    }

    #[test]
    fn the_last_representable_toggle_ends_the_schedule() {
        let late = phase(Duration::MAX, BlinkPeriods::DEFAULT);
        assert_eq!(late.next, None);
        let longest = BlinkPeriods::from_milliseconds(f64::MAX, f64::MAX);
        assert_eq!(phase(Duration::MAX, longest).next, None);
    }

    #[test]
    fn each_setting_falls_back_alone_and_positive_values_are_honoured() {
        // Unset (0), zero, negative and non-numbers take that key's default (probe).
        assert_eq!(
            BlinkPeriods::from_milliseconds(0.0, 0.0),
            BlinkPeriods::DEFAULT
        );
        for invalid in [0.0, -100.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                BlinkPeriods::from_milliseconds(invalid, 800.0),
                periods(650, 800),
                "{invalid}"
            );
            assert_eq!(
                BlinkPeriods::from_milliseconds(200.0, invalid),
                periods(200, 350),
                "{invalid}"
            );
        }
        assert_eq!(
            BlinkPeriods::from_milliseconds(300.7, 400.0),
            BlinkPeriods {
                on: Duration::from_micros(300_700),
                off: Duration::from_millis(400),
            }
        );
    }

    #[test]
    fn extreme_settings_clamp_to_a_bounded_non_zero_cycle() {
        assert_eq!(BlinkPeriods::from_milliseconds(1e-9, 0.01), periods(1, 1));
        assert_eq!(
            BlinkPeriods::from_milliseconds(1e300, f64::MAX),
            periods(100_000_000, 100_000_000)
        );
        // The floor keeps a toggle at least half a millisecond away.
        let tiny = BlinkPeriods::from_milliseconds(1e-9, 1e-9);
        assert_eq!(
            phase(Duration::ZERO, tiny),
            Phase {
                shown: true,
                next: Some(Duration::from_micros(1_500)),
            }
        );
        // A huge on segment shows the caret solid for it, as `AppKit` does.
        let solid = BlinkPeriods::from_milliseconds(1e300, 350.0);
        assert!(phase(Duration::from_secs(3_600), solid).shown);
    }
}
