//! Every row of the bounded rule (QUIT-2), with the time passed in.

use crate::quit_gate::{
    AlertOutcome, AlertReason, Effect, QUIT_DELIVERY, QUIT_REFUSAL_WINDOW, QUIT_REFUSALS,
    QUIT_REFUSALS_TOTAL, QUIT_REPEAT, QuitGate, Withdrawal,
};
use dekto_core::QuitRequestId;
use std::time::{Duration, Instant};

const MILLISECOND: Duration = Duration::from_millis(1);
const HOUR: Duration = Duration::from_secs(3600);

const OUTCOMES: [AlertOutcome; 4] = [
    AlertOutcome::QuitAnyway,
    AlertOutcome::Cancelled,
    AlertOutcome::NotShown,
    AlertOutcome::Ended,
];

/// The gate, the time, and the one fact the gate has to ask for: whether JS has taken
/// the request it was posted last.
struct Scene {
    gate: QuitGate,
    now: Instant,
    /// The request JS has not taken yet.
    untaken: Option<QuitRequestId>,
}

impl Scene {
    /// A running session whose app has a handler.
    fn with_handler() -> Self {
        let mut scene = Self::without_handler();
        scene.gate.set_handler_mounted(true);
        scene
    }

    fn without_handler() -> Self {
        Self {
            gate: QuitGate::new(),
            now: Instant::now(),
            untaken: None,
        }
    }

    /// The person asks `pause` after the last thing that happened.
    fn ask_after(&mut self, pause: Duration) -> Effect {
        self.now += pause;
        let untaken = &mut self.untaken;
        let effect = self
            .gate
            .request(self.now, |request| take_back(untaken, request));
        if let Effect::Ask(request) = effect {
            self.untaken = Some(request);
        }
        effect
    }

    /// The person asks after a pause long enough to be a new press.
    fn ask(&mut self) -> Effect {
        self.ask_after(QUIT_REPEAT)
    }

    /// Asks and expects the question to go to the app.
    fn ask_app(&mut self) -> QuitRequestId {
        match self.ask() {
            Effect::Ask(request) => request,
            effect => panic!("the app is asked, not {effect:?}"),
        }
    }

    /// Asks and expects Dekto's alert, for `reason`.
    fn ask_for_alert(&mut self, reason: AlertReason) -> QuitRequestId {
        let effect = self.ask();
        alert_of(effect, reason)
    }

    fn js_takes(&mut self) {
        assert!(self.untaken.take().is_some(), "JS takes a waiting request");
    }

    /// The delivery time of `request` ends now.
    fn delivery_ends(&mut self, request: QuitRequestId) -> Effect {
        let untaken = &mut self.untaken;
        self.gate
            .delivery_ended(request, |request| take_back(untaken, request))
    }

    fn answer(&mut self, request: QuitRequestId, quit: bool) -> Effect {
        self.gate.answered(request, quit, self.now)
    }

    /// Asks the app, which takes the request and refuses it at once.
    fn refuse_once(&mut self) {
        let request = self.ask_app();
        self.js_takes();
        assert_eq!(self.answer(request, false), Effect::Nothing);
    }

    /// Opens Dekto's alert through an app that never answers.
    fn open_alert(&mut self) -> QuitRequestId {
        self.ask_app();
        self.js_takes();
        self.ask_for_alert(AlertReason::NotFinished)
    }
}

/// The lane's withdraw: JS either still has not taken `request`, or it has.
fn take_back(untaken: &mut Option<QuitRequestId>, request: QuitRequestId) -> Withdrawal {
    if *untaken == Some(request) {
        *untaken = None;
        Withdrawal::Withdrawn
    } else {
        Withdrawal::Taken
    }
}

#[track_caller]
fn alert_of(effect: Effect, expected: AlertReason) -> QuitRequestId {
    match effect {
        Effect::Alert { alert, reason } => {
            assert_eq!(reason, expected);
            alert
        }
        effect => panic!("Dekto's alert opens, not {effect:?}"),
    }
}

#[test]
fn with_no_handler_every_request_quits_at_once() {
    let mut scene = Scene::without_handler();
    assert_eq!(scene.ask(), Effect::Quit);
    // Should the platform not have quit, the next request does not count as a repeat.
    assert_eq!(scene.ask_after(MILLISECOND), Effect::Quit);
}

#[test]
fn a_handler_that_goes_away_leaves_nothing_to_ask() {
    let mut scene = Scene::with_handler();
    scene.gate.set_handler_mounted(false);
    assert_eq!(scene.ask(), Effect::Quit);
}

#[test]
fn an_untaken_request_is_withdrawn_when_its_delivery_time_ends() {
    let mut scene = Scene::with_handler();
    let request = scene.ask_app();
    let effect = scene.delivery_ends(request);
    alert_of(effect, AlertReason::NotResponding);
    assert_eq!(scene.untaken, None, "JS never sees the request");
}

#[test]
fn a_taken_request_stays_open_past_its_delivery_time() {
    let mut scene = Scene::with_handler();
    let request = scene.ask_app();
    scene.js_takes();
    assert_eq!(scene.delivery_ends(request), Effect::Nothing);
    scene.now += HOUR;
    assert_eq!(scene.answer(request, true), Effect::Quit);
}

#[test]
fn an_answer_inside_the_delivery_time_decides_and_ends_the_timer() {
    let mut scene = Scene::with_handler();
    let refused = scene.ask_app();
    scene.js_takes();
    assert_eq!(scene.answer(refused, false), Effect::Nothing);
    assert_eq!(scene.delivery_ends(refused), Effect::Nothing);

    let accepted = scene.ask_app();
    // The first request's timer says nothing about the second.
    assert_eq!(scene.delivery_ends(refused), Effect::Nothing);
    assert_eq!(scene.untaken, Some(accepted), "the second is not withdrawn");
    scene.js_takes();
    assert_eq!(scene.answer(accepted, true), Effect::Quit);
}

#[test]
fn a_refusal_keeps_the_app_open_and_the_next_request_asks_again() {
    let mut scene = Scene::with_handler();
    let first = scene.ask_app();
    scene.js_takes();
    assert_eq!(scene.delivery_ends(first), Effect::Nothing);
    assert_eq!(scene.answer(first, false), Effect::Nothing);
    assert_ne!(scene.ask_app(), first);
}

#[test]
fn asking_again_while_the_app_decides_opens_dektos_alert() {
    // Whether or not the delivery time ended first.
    for delivery_ended in [true, false] {
        let mut scene = Scene::with_handler();
        let request = scene.ask_app();
        scene.js_takes();
        if delivery_ended {
            assert_eq!(scene.delivery_ends(request), Effect::Nothing);
        }
        scene.ask_for_alert(AlertReason::NotFinished);
    }
}

#[test]
fn asking_again_before_js_takes_the_request_withdraws_it_at_once() {
    let mut scene = Scene::with_handler();
    let request = scene.ask_app();
    scene.ask_for_alert(AlertReason::NotResponding);
    assert_eq!(scene.untaken, None, "JS never sees the request");
    assert_eq!(scene.delivery_ends(request), Effect::Nothing);
}

#[test]
fn a_handler_that_goes_away_leaves_its_open_request_open() {
    let mut scene = Scene::with_handler();
    let request = scene.ask_app();
    scene.js_takes();
    scene.gate.set_handler_mounted(false);
    // The app may still be saving, so asking again does not quit under it.
    let alert = scene.ask_for_alert(AlertReason::NotFinished);
    assert_eq!(scene.answer(request, true), Effect::Nothing);
    assert_eq!(scene.ask(), Effect::BringForward);
    assert_eq!(
        scene.gate.alert_ended(alert, AlertOutcome::Cancelled),
        Effect::Nothing
    );
    assert_eq!(scene.ask(), Effect::Quit);
}

#[test]
fn refusals_within_the_window_make_the_next_request_dektos() {
    let mut scene = Scene::with_handler();
    scene.refuse_once();
    let first_refusal = scene.now;
    for _ in 1..QUIT_REFUSALS {
        scene.refuse_once();
    }
    // The last moment at which the first refusal still counts.
    scene.now = first_refusal + QUIT_REFUSAL_WINDOW;
    let effect = scene.ask_after(Duration::ZERO);
    alert_of(effect, AlertReason::AskedToStayOpen);
}

#[test]
fn refusals_older_than_the_window_leave_the_question_to_the_app() {
    let mut scene = Scene::with_handler();
    scene.refuse_once();
    let first_refusal = scene.now;
    for _ in 1..QUIT_REFUSALS {
        scene.refuse_once();
    }
    scene.now = first_refusal + QUIT_REFUSAL_WINDOW;
    assert!(matches!(scene.ask_after(MILLISECOND), Effect::Ask(_)));
}

#[test]
fn the_window_counts_the_newest_refusals() {
    let mut scene = Scene::with_handler();
    scene.refuse_once();
    scene.now += HOUR;
    for _ in 0..QUIT_REFUSALS {
        scene.refuse_once();
    }
    scene.ask_for_alert(AlertReason::AskedToStayOpen);
}

#[test]
fn refusals_however_far_apart_run_out() {
    let mut scene = Scene::with_handler();
    for _ in 0..QUIT_REFUSALS_TOTAL {
        scene.refuse_once();
        scene.now += HOUR;
    }
    scene.ask_for_alert(AlertReason::AskedToStayOpen);
}

#[test]
fn only_an_answer_of_the_open_request_counts() {
    let mut scene = Scene::with_handler();
    let spent = scene.ask_app();
    scene.js_takes();
    assert_eq!(scene.answer(spent, false), Effect::Nothing);
    // Idle: a second answer is neither a quit nor a refusal.
    for quit in [true, false] {
        assert_eq!(scene.answer(spent, quit), Effect::Nothing);
    }
    // While the next request is open: it stays open.
    let open = scene.ask_app();
    scene.js_takes();
    for quit in [true, false] {
        assert_eq!(scene.answer(spent, quit), Effect::Nothing);
    }
    assert_eq!(scene.answer(open, true), Effect::Quit);
}

#[test]
fn an_answer_after_its_request_was_withdrawn_is_ignored() {
    for quit in [true, false] {
        let mut scene = Scene::with_handler();
        let request = scene.ask_app();
        let effect = scene.delivery_ends(request);
        let alert = alert_of(effect, AlertReason::NotResponding);
        assert_eq!(scene.answer(request, quit), Effect::Nothing);
        assert_eq!(scene.ask(), Effect::BringForward, "the alert is still up");
        assert_eq!(
            scene.gate.alert_ended(alert, AlertOutcome::QuitAnyway),
            Effect::Quit
        );
    }
}

#[test]
fn while_dektos_alert_is_up_requests_only_bring_it_forward() {
    let mut scene = Scene::with_handler();
    scene.open_alert();
    for _ in 0..10 {
        assert_eq!(scene.ask(), Effect::BringForward);
    }
}

#[test]
fn each_outcome_of_dektos_alert_leaves_a_gate_that_asks_afresh() {
    for outcome in OUTCOMES {
        let mut scene = Scene::with_handler();
        let alert = scene.open_alert();
        let expected = match outcome {
            AlertOutcome::QuitAnyway | AlertOutcome::NotShown => Effect::Quit,
            AlertOutcome::Cancelled | AlertOutcome::Ended => Effect::Nothing,
        };
        assert_eq!(scene.gate.alert_ended(alert, outcome), expected);
        // Its outcome is spent too.
        for repeated in OUTCOMES {
            assert_eq!(scene.gate.alert_ended(alert, repeated), Effect::Nothing);
        }
        let request = scene.ask_app();
        assert_ne!(request, alert);
        scene.js_takes();
        assert_eq!(scene.answer(request, true), Effect::Quit);
    }
}

#[test]
fn dektos_alert_clears_the_refusals() {
    let mut scene = Scene::with_handler();
    for _ in 0..QUIT_REFUSALS {
        scene.refuse_once();
    }
    let alert = scene.ask_for_alert(AlertReason::AskedToStayOpen);
    assert_eq!(
        scene.gate.alert_ended(alert, AlertOutcome::Cancelled),
        Effect::Nothing
    );
    // As many refusals as before are the app's again, and then Dekto asks.
    for _ in 0..QUIT_REFUSALS {
        scene.refuse_once();
    }
    scene.ask_for_alert(AlertReason::AskedToStayOpen);
}

#[test]
fn a_late_outcome_of_an_earlier_alert_does_not_answer_the_one_that_is_up() {
    for outcome in OUTCOMES {
        let mut scene = Scene::with_handler();
        let earlier = scene.open_alert();
        scene.gate.reset();
        scene.gate.set_handler_mounted(true);
        let current = scene.open_alert();
        assert_eq!(scene.gate.alert_ended(earlier, outcome), Effect::Nothing);
        assert_eq!(scene.ask(), Effect::BringForward);
        assert_eq!(
            scene.gate.alert_ended(current, AlertOutcome::QuitAnyway),
            Effect::Quit
        );
    }
}

#[test]
fn a_held_key_is_one_press_until_it_pauses() {
    let almost = QUIT_REPEAT.checked_sub(MILLISECOND).unwrap();

    // While the app decides, each repeat restarts the second.
    let mut scene = Scene::with_handler();
    scene.ask_app();
    scene.js_takes();
    for _ in 0..100 {
        assert_eq!(scene.ask_after(almost), Effect::Nothing);
    }
    scene.ask_for_alert(AlertReason::NotFinished);

    // After an instant refusal, the same press does not ask again.
    let mut scene = Scene::with_handler();
    scene.refuse_once();
    for _ in 0..100 {
        assert_eq!(scene.ask_after(almost), Effect::Nothing);
    }
    scene.ask_app();

    // Nor does it quit past a refusal when the app then has nothing to ask.
    let mut scene = Scene::with_handler();
    scene.refuse_once();
    scene.gate.set_handler_mounted(false);
    assert_eq!(scene.ask_after(almost), Effect::Nothing);
    assert_eq!(scene.ask(), Effect::Quit);
}

#[test]
fn a_held_key_does_not_extend_the_delivery_time() {
    let mut scene = Scene::with_handler();
    let request = scene.ask_app();
    let asked = scene.now;
    let repeat = Duration::from_millis(50);
    while scene.now + repeat <= asked + QUIT_DELIVERY {
        assert_eq!(scene.ask_after(repeat), Effect::Nothing);
    }
    assert_eq!(scene.untaken, Some(request), "a repeat withdraws nothing");
    let effect = scene.delivery_ends(request);
    alert_of(effect, AlertReason::NotResponding);
}

#[test]
fn replacing_the_session_resets_the_gate_in_every_state() {
    type Reach = fn(&mut Scene) -> Option<QuitRequestId>;
    let states: [(&str, Reach); 5] = [
        ("idle", |_| None),
        ("idle after refusals", |scene| {
            for _ in 0..QUIT_REFUSALS {
                scene.refuse_once();
            }
            None
        }),
        ("asked", |scene| Some(scene.ask_app())),
        ("deciding", |scene| {
            let request = scene.ask_app();
            scene.js_takes();
            assert_eq!(scene.delivery_ends(request), Effect::Nothing);
            Some(request)
        }),
        ("alert up", |scene| Some(scene.open_alert())),
    ];
    for (state, reach) in states {
        let mut scene = Scene::with_handler();
        let old = reach(&mut scene);
        scene.gate.reset();

        // A session with no handler quits at once, even within the same second.
        assert_eq!(scene.ask_after(MILLISECOND), Effect::Quit, "{state}");

        // The next session's app is asked afresh, whatever the old one still sends.
        scene.gate.set_handler_mounted(true);
        for _ in 0..QUIT_REFUSALS {
            let request = scene.ask_app();
            if let Some(old) = old {
                assert_ne!(request, old, "{state}");
                assert_eq!(scene.delivery_ends(old), Effect::Nothing, "{state}");
                assert_eq!(scene.answer(old, true), Effect::Nothing, "{state}");
                for outcome in OUTCOMES {
                    let effect = scene.gate.alert_ended(old, outcome);
                    assert_eq!(effect, Effect::Nothing, "{state}");
                }
            }
            scene.js_takes();
            assert_eq!(scene.answer(request, false), Effect::Nothing, "{state}");
        }
        scene.ask_for_alert(AlertReason::AskedToStayOpen);
    }
}

/// What a bundle does with one request. It also answers every earlier request again,
/// which must never matter.
#[derive(Debug, Clone, Copy)]
enum Bundle {
    /// JS is blocked and never takes the request.
    Blocked,
    /// The handler never settles.
    NeverAnswers,
    RefusesAtOnce,
    /// The refusal comes just before the person asks again, and the handler is remounted.
    RefusesLateAndRemounts,
    /// Never answers, and mounts and unmounts its handler meanwhile.
    Toggles,
    /// Unmounts its handler and does not answer.
    Unmounts,
    Accepts,
}

const BUNDLES: [Bundle; 7] = [
    Bundle::Blocked,
    Bundle::NeverAnswers,
    Bundle::RefusesAtOnce,
    Bundle::RefusesLateAndRemounts,
    Bundle::Toggles,
    Bundle::Unmounts,
    Bundle::Accepts,
];

/// One request of the person: what the bundle does with it, and how long the person
/// then waits before asking again.
#[derive(Debug, Clone, Copy)]
struct Step {
    bundle: Bundle,
    pause: Duration,
}

/// Whether `effect` lets the person out: the app quits, or Quit Anyway is on screen.
fn lets_out(effect: Effect) -> bool {
    matches!(effect, Effect::Quit | Effect::Alert { .. })
}

/// Plays the person's requests, one per step, until one of them, or the bundle's
/// answer to it, lets the person out. True when that happened.
fn gets_out(scene: &mut Scene, steps: &[Step]) -> bool {
    let mut spent = Vec::new();
    for &Step { bundle, pause } in steps {
        let effect = scene.ask_after(Duration::ZERO);
        if lets_out(effect) {
            return true;
        }
        let Effect::Ask(request) = effect else {
            panic!("a new press of an idle gate asks, not {effect:?}");
        };
        let next = scene.now + pause;
        for &old in &spent {
            assert_eq!(scene.answer(old, true), Effect::Nothing);
            assert_eq!(scene.answer(old, false), Effect::Nothing);
        }
        spent.push(request);
        if !matches!(bundle, Bundle::Blocked) {
            scene.js_takes();
        }
        match bundle {
            Bundle::RefusesAtOnce => {
                assert_eq!(scene.answer(request, false), Effect::Nothing);
            }
            Bundle::Accepts => return lets_out(scene.answer(request, true)),
            Bundle::Toggles => {
                for mounted in [false, true, false, true] {
                    scene.gate.set_handler_mounted(mounted);
                }
            }
            Bundle::Unmounts => scene.gate.set_handler_mounted(false),
            Bundle::Blocked | Bundle::NeverAnswers | Bundle::RefusesLateAndRemounts => {}
        }
        if pause >= QUIT_DELIVERY && lets_out(scene.delivery_ends(request)) {
            return true;
        }
        scene.now = next.checked_sub(MILLISECOND).unwrap();
        if matches!(bundle, Bundle::RefusesLateAndRemounts) {
            assert_eq!(scene.answer(request, false), Effect::Nothing);
            scene.gate.set_handler_mounted(false);
            scene.gate.set_handler_mounted(true);
        }
        scene.now = next;
    }
    false
}

/// Starts a scene at each point from which a person may begin to ask: a fresh session,
/// a session that replaced another, and after Cancel in Dekto's alert.
fn starts() -> [Scene; 3] {
    let mut replaced = Scene::with_handler();
    replaced.refuse_once();
    replaced.ask_app();
    replaced.js_takes();
    replaced.gate.reset();
    replaced.gate.set_handler_mounted(true);

    let mut cancelled = Scene::with_handler();
    let alert = cancelled.open_alert();
    let effect = cancelled.gate.alert_ended(alert, AlertOutcome::Cancelled);
    assert_eq!(effect, Effect::Nothing);
    cancelled.now += QUIT_REPEAT;

    [Scene::with_handler(), replaced, cancelled]
}

/// Plays every sequence of `bound` steps that the bundle and the person can make from
/// `pauses`, and panics on one that keeps the person in. A sequence whose beginning
/// already lets the person out is not played further. Returns the most requests any
/// sequence needed.
fn worst_case(pauses: &[Duration], bound: usize) -> usize {
    let mut worst = 0;
    let mut open: Vec<Vec<Step>> = vec![Vec::new()];
    while let Some(steps) = open.pop() {
        for bundle in BUNDLES {
            for &pause in pauses {
                let mut steps = steps.clone();
                steps.push(Step { bundle, pause });
                if starts().iter_mut().all(|scene| gets_out(scene, &steps)) {
                    worst = worst.max(steps.len());
                } else {
                    assert!(steps.len() < bound, "kept in by {steps:?}");
                    open.push(steps);
                }
            }
        }
    }
    worst
}

/// The longest steady pause at which instant refusals stay within the window until the
/// next request.
fn longest_within_window() -> Duration {
    QUIT_REFUSAL_WINDOW / u32::try_from(QUIT_REFUSALS).unwrap()
}

/// The promise of the module: no bundle keeps in a person who asks again and again.
#[test]
fn whatever_the_bundle_does_a_person_who_keeps_asking_gets_out() {
    let bound = QUIT_REFUSALS_TOTAL + 1;
    // The middle one is the shortest at which the window alone never sees enough.
    let pauses = [QUIT_REPEAT, longest_within_window() + MILLISECOND, HOUR];
    assert_eq!(worst_case(&pauses, bound), bound);
}

/// Pauses that keep the refusals inside the window need only the fast rule.
#[test]
fn a_person_who_asks_quickly_gets_out_sooner() {
    let bound = QUIT_REFUSALS + 1;
    let pauses = [QUIT_REPEAT, longest_within_window()];
    assert_eq!(worst_case(&pauses, bound), bound);
}
