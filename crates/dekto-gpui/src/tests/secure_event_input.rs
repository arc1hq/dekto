//! The system's protection of a focused password field (PWD-1) over a recorder: when
//! secure event input and the Roman input sources are taken, and that everything that ends
//! the need for them gives them up, without asking JS. `random` mixes all of it.
//!
//! Only the recorder is ever installed here: `NATIVE` is absent under `cfg(test)`.
use super::session_support::Stage;
use super::support::TestWindow;
use super::windows::{SECOND, spec};
use super::{fixtures::*, *};
use crate::secure_input::{self, Claim, EventInput, InputSources, Offer};
use dekto_core::{
    ApplyError, Patch, PropsPatch, Scroll, ScrollTarget, TextInputPatch, TextInputProps,
};
use gpui::{AnyWindowHandle, AsyncApp};
use std::cell::Cell;

mod random;

/// The view the form's three nodes sit in.
const FORM: u64 = 65_700;
const PASSWORD: u64 = 65_701;
const PLAIN: u64 = 65_702;
const CONTROL: u64 = 65_703;
const MODAL: u64 = 65_704;
/// What the window beside holds is numbered this much higher.
const BESIDE: u64 = 100;

/// The middle of the password field and of the plain field of [`form`].
const ON_PASSWORD: (f32, f32) = (40.0, 15.0);
const ON_PLAIN: (f32, f32) = (40.0, 45.0);

/// What the system would hold for this app. It fails the test at a call that would make
/// the system's count of secure event input anything but 0 or 1.
struct Recorder {
    on: Cell<bool>,
    refusing: Cell<bool>,
    calls: RefCell<Vec<&'static str>>,
    offers: Rc<RefCell<Vec<(AnyWindowHandle, InputSources)>>>,
    app: AsyncApp,
}

impl Recorder {
    /// Has every window opened in `app` from now on claim from a new recorder.
    fn install(app: &mut TestAppContext) -> Rc<Self> {
        let recorder = Rc::new(Self {
            on: Cell::default(),
            refusing: Cell::default(),
            calls: RefCell::default(),
            offers: Rc::default(),
            app: app.to_async(),
        });
        let platform = recorder.clone();
        app.update(|cx| secure_input::install(platform, cx));
        recorder
    }

    /// The calls since the last take, each "on", "off" or "refused".
    fn take(&self) -> Vec<&'static str> {
        self.calls.take()
    }

    /// The windows that offer Roman input sources only.
    fn roman(&self) -> Vec<AnyWindowHandle> {
        let mut roman = Vec::new();
        for (window, sources) in self.offers.borrow().iter() {
            roman.retain(|held| held != window);
            if *sources == InputSources::Roman {
                roman.push(*window);
            }
        }
        roman
    }
}

impl EventInput for Recorder {
    fn enable(&self) -> bool {
        assert!(!self.on.get(), "a second enable");
        if self.refusing.get() {
            self.calls.borrow_mut().push("refused");
            return false;
        }
        self.on.set(true);
        self.calls.borrow_mut().push("on");
        true
    }

    fn disable(&self) {
        assert!(self.on.replace(false), "a disable without an enable");
        self.calls.borrow_mut().push("off");
    }

    fn offer(&self, window: &gpui::Window, sources: InputSources) -> Option<Offer> {
        let window = window.window_handle();
        let (offers, app) = (self.offers.clone(), self.app.clone());
        Some(Box::new(move || {
            // Borrowing the app panics inside an update, as AppKit's call back would.
            app.update(|_| ());
            offers.borrow_mut().push((window, sources));
        }))
    }
}

fn plain_input(node: u64) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::TextInput(Box::new(TextInputProps {
            props: field_props(),
            ..TextInputProps::default()
        })),
    }
}

fn field_props() -> Props {
    Props {
        focusable: true.into(),
        ..styled(sized(80.0, 30.0))
    }
}

/// A password field, a plain field and a control, one below the other, in a window whose
/// root is `root`; every node's number is `offset` above its constant.
fn form_in(root: u64, offset: u64) -> Vec<Op> {
    let form = offset + FORM;
    vec![
        view(form, Props::default()),
        Op::Create {
            id: id(offset + PASSWORD),
            kind: secure_input("s3cret", field_props()),
        },
        append(form, offset + PASSWORD),
        plain_input(offset + PLAIN),
        append(form, offset + PLAIN),
        view(offset + CONTROL, control()),
        append(form, offset + CONTROL),
        append(root, form),
    ]
}

fn form() -> Vec<Op> {
    form_in(0, 0)
}

/// Opens window `root` with a form in it.
fn form_beside(root: u64, offset: u64) -> Vec<Op> {
    let mut ops = vec![Op::OpenWindow {
        root: id(root),
        window: spec(),
    }];
    ops.extend(form_in(root, offset));
    ops
}

/// Empties and closes a window [`form_beside`] opened.
fn close_beside(root: u64, offset: u64) -> Vec<Op> {
    let form = offset + FORM;
    let mut ops = Vec::new();
    for node in [PASSWORD, PLAIN, CONTROL].map(|node| offset + node) {
        ops.extend([remove(form, node), Op::Destroy { id: id(node) }]);
    }
    ops.extend([
        remove(root, form),
        Op::Destroy { id: id(form) },
        Op::CloseWindow { root: id(root) },
    ]);
    ops
}

/// A batch the tree refuses: no node has this number.
fn refused() -> Op {
    append(0, 1 << 40)
}

fn input_patch(node: u64, input: TextInputPatch) -> Op {
    patch(
        node,
        PropsPatch {
            input: Some(Box::new(input)),
            ..PropsPatch::default()
        },
    )
}

fn secure(node: u64, secure: bool) -> Op {
    input_patch(
        node,
        TextInputPatch {
            secure: Patch::Set(secure),
            ..TextInputPatch::default()
        },
    )
}

fn editable(node: u64, editable: bool) -> Op {
    input_patch(
        node,
        TextInputPatch {
            editable: Patch::Set(editable),
            ..TextInputPatch::default()
        },
    )
}

/// A key window showing [`form`], nothing focused, and the recorder its app reports to.
fn opened(app: &mut TestAppContext) -> (Rc<Recorder>, TestWindow) {
    let recorder = Recorder::install(app);
    let mut window = TestWindow::open(app).parking();
    window.commit(form()).unwrap();
    assert!(recorder.take().is_empty());
    (recorder, window)
}

/// [`opened`] with the password field clicked.
fn holding(app: &mut TestAppContext) -> (Rc<Recorder>, TestWindow) {
    let (recorder, mut window) = opened(app);
    window.click(ON_PASSWORD);
    assert_eq!(recorder.take(), ["on"]);
    (recorder, window)
}

/// [`opened`] with a window beside, whose password field has that window's focus. The
/// main window stays key.
fn opened_beside(app: &mut TestAppContext) -> (Rc<Recorder>, TestWindow, TestWindow) {
    let (recorder, mut main) = opened(app);
    main.commit(form_beside(SECOND, BESIDE)).unwrap();
    main.commit(vec![focus(BESIDE + PASSWORD, true)]).unwrap();
    let beside = main.beside(SECOND).parking();
    assert!(recorder.take().is_empty(), "the window beside is not key");
    (recorder, main, beside)
}

fn handle(window: &mut TestWindow) -> AnyWindowHandle {
    window.cx.update(|window, _| window.window_handle())
}

fn deactivate(window: &mut TestWindow) {
    window.cx.deactivate_window();
}

#[gpui::test]
fn focus_takes_the_protection_and_blur_gives_it_up_while_js_is_blocked(app: &mut TestAppContext) {
    let (recorder, mut window) = opened(app);
    let this = handle(&mut window);

    // From here on nothing is committed: JS answers none of it.
    window.click(ON_PASSWORD);
    assert_eq!(recorder.take(), ["on"]);
    assert_eq!(recorder.roman(), [this]);
    window.cx.simulate_input("more");
    window.click(ON_PASSWORD);
    assert!(recorder.take().is_empty(), "typing and clicking keep it");

    window.click(ON_PLAIN);
    assert_eq!(recorder.take(), ["off"]);
    assert!(recorder.roman().is_empty());

    window.key_with("tab", gpui::Modifiers::shift());
    assert_eq!(window.focus_target(), Some(id(PASSWORD)));
    assert_eq!(recorder.take(), ["on"]);
    window.key("tab");
    assert_eq!(recorder.take(), ["off"]);
}

#[gpui::test]
fn a_plain_field_takes_nothing(app: &mut TestAppContext) {
    let (recorder, mut window) = opened(app);
    window.click(ON_PLAIN);
    assert_eq!(window.focus_target(), Some(id(PLAIN)));
    assert!(recorder.take().is_empty());
    assert!(recorder.offers.borrow().is_empty());
}

#[gpui::test]
fn a_commit_that_leaves_no_editable_password_field_focused_gives_it_up(app: &mut TestAppContext) {
    let (recorder, mut window) = holding(app);
    let rows = [
        ("hidden", hide(PASSWORD, true), hide(PASSWORD, false)),
        ("hidden parent", hide(FORM, true), hide(FORM, false)),
        (
            "read-only",
            editable(PASSWORD, false),
            editable(PASSWORD, true),
        ),
        (
            "Show password",
            secure(PASSWORD, false),
            secure(PASSWORD, true),
        ),
        ("detached", remove(0, FORM), append(0, FORM)),
        ("blurred", focus(PASSWORD, false), focus(PASSWORD, true)),
    ];
    for (row, end, undo) in rows {
        window.commit(vec![end]).unwrap();
        assert_eq!(recorder.take(), ["off"], "{row}");
        assert!(recorder.roman().is_empty(), "{row}");
        window.commit(vec![undo, focus(PASSWORD, true)]).unwrap();
        assert_eq!(recorder.take(), ["on"], "{row} undone");
        assert_eq!(recorder.roman().len(), 1, "{row} undone");
    }
    window
        .commit(vec![
            remove(FORM, PASSWORD),
            Op::Destroy { id: id(PASSWORD) },
        ])
        .unwrap();
    assert_eq!(recorder.take(), ["off"], "unmounted");
}

/// "Show password" and back without a focus change: the field keeps focus throughout.
#[gpui::test]
fn a_focused_field_that_becomes_secure_takes_it(app: &mut TestAppContext) {
    let (recorder, mut window) = holding(app);
    window.commit(vec![secure(PASSWORD, false)]).unwrap();
    window.commit(vec![secure(PASSWORD, true)]).unwrap();
    assert_eq!(recorder.take(), ["off", "on"]);
    window.commit(vec![editable(PASSWORD, false)]).unwrap();
    window.commit(vec![editable(PASSWORD, true)]).unwrap();
    assert_eq!(recorder.take(), ["off", "on"]);
    assert_eq!(window.focus_target(), Some(id(PASSWORD)));
}

/// Another app or window in front, Cmd-H, minimising and a native sheet all reach the
/// surface as one thing: its window is no longer key.
#[gpui::test]
fn a_window_that_is_not_key_holds_nothing(app: &mut TestAppContext) {
    let (recorder, mut window) = holding(app);
    deactivate(&mut window);
    assert_eq!(recorder.take(), ["off"]);
    assert!(recorder.roman().is_empty());
    assert_eq!(window.focus_target(), Some(id(PASSWORD)));

    // Focus changes in the background take nothing either.
    window.commit(vec![focus(PLAIN, true)]).unwrap();
    window.commit(vec![focus(PASSWORD, true)]).unwrap();
    assert!(recorder.take().is_empty());

    window.activate();
    assert_eq!(recorder.take(), ["on"]);
    assert_eq!(recorder.roman().len(), 1);
}

#[gpui::test]
fn a_window_that_opens_in_the_background_takes_it_when_it_becomes_key(app: &mut TestAppContext) {
    let recorder = Recorder::install(app);
    let mut window = TestWindow::open_inactive(app).parking();
    let mut ops = form();
    ops.push(focus(PASSWORD, true));
    window.commit(ops).unwrap();
    assert!(recorder.take().is_empty());
    window.activate();
    assert_eq!(recorder.take(), ["on"]);
}

#[gpui::test]
fn it_follows_the_key_window_between_two_windows(app: &mut TestAppContext) {
    let (recorder, mut main, mut beside) = opened_beside(app);
    let (first, second) = (handle(&mut main), handle(&mut beside));
    main.click(ON_PASSWORD);
    assert_eq!(recorder.take(), ["on"]);
    assert_eq!(recorder.roman(), [first]);

    // GPUI tells the window that was key first, so the two do not overlap.
    beside.activate();
    assert_eq!(recorder.take(), ["off", "on"]);
    assert_eq!(recorder.roman(), [second]);

    // What the window in the background does is not the key window's.
    main.commit(vec![focus(PLAIN, true)]).unwrap();
    main.commit(vec![focus(PASSWORD, true)]).unwrap();
    main.commit(vec![secure(PASSWORD, false)]).unwrap();
    assert!(recorder.take().is_empty());

    main.activate();
    assert_eq!(recorder.take(), ["off"]);
    assert!(recorder.roman().is_empty());
}

#[gpui::test]
fn a_window_the_system_closes_gives_it_up_while_its_surface_lives(app: &mut TestAppContext) {
    let (recorder, mut main, mut beside) = opened_beside(app);
    beside.activate();
    assert_eq!(recorder.take(), ["on"]);
    // `beside.entity` keeps the surface, so its drop is not what releases.
    beside.cx.update(|window, _| window.remove_window());
    app.run_until_parked();
    assert_eq!(recorder.take(), ["off"]);

    main.activate();
    main.click(ON_PASSWORD);
    assert_eq!(recorder.take(), ["on"]);
    main.cx.update(|window, _| window.remove_window());
    app.run_until_parked();
    assert_eq!(recorder.take(), ["off"]);
}

#[gpui::test]
fn a_window_a_commit_closes_gives_it_up(app: &mut TestAppContext) {
    let (recorder, mut main, mut beside) = opened_beside(app);
    beside.activate();
    assert_eq!(recorder.take(), ["on"]);
    main.commit(close_beside(SECOND, BESIDE)).unwrap();
    assert_eq!(recorder.take(), ["off"]);
}

/// A failed session shows its last frame, which still takes clicks and Tab.
#[gpui::test]
fn a_failed_commit_gives_it_up_for_good(app: &mut TestAppContext) {
    let (recorder, mut window) = holding(app);
    window.commit(vec![refused()]).unwrap_err();
    app.run_until_parked();
    assert_eq!(recorder.take(), ["off"]);
    assert!(recorder.roman().is_empty());

    window.click(ON_PLAIN);
    window.click(ON_PASSWORD);
    assert_eq!(window.focus_target(), Some(id(PASSWORD)));
    deactivate(&mut window);
    window.activate();
    assert!(recorder.take().is_empty());
}

#[gpui::test]
fn a_session_that_fails_in_the_commit_that_focuses_the_field_takes_nothing(
    app: &mut TestAppContext,
) {
    let (recorder, mut window) = opened(app);
    let error = window
        .commit(vec![focus(PASSWORD, true), refused()])
        .unwrap_err();
    assert!(matches!(error, ApplyError::Op { op: 1, .. }), "{error:?}");
    app.run_until_parked();
    assert!(recorder.take().is_empty());
    assert!(recorder.offers.borrow().is_empty());
}

#[gpui::test]
fn a_failed_commit_gives_up_what_the_window_beside_holds(app: &mut TestAppContext) {
    let (recorder, mut main, mut beside) = opened_beside(app);
    beside.activate();
    assert_eq!(recorder.take(), ["on"]);
    main.commit(vec![refused()]).unwrap_err();
    assert_eq!(recorder.take(), ["off"]);
    beside.click(ON_PLAIN);
    beside.click(ON_PASSWORD);
    assert!(recorder.take().is_empty());
}

#[gpui::test]
fn the_stop_notice_gives_it_up_in_every_window(app: &mut TestAppContext) {
    let (recorder, mut main, mut beside) = opened_beside(app);
    beside.activate();
    assert_eq!(recorder.take(), ["on"]);
    main.handler(|surface, _, cx| surface.show_stopped(cx));
    assert_eq!(recorder.take(), ["off"]);
    main.activate();
    main.click(ON_PASSWORD);
    assert!(recorder.take().is_empty());
}

/// Commits already sent still apply after the stop, and one may open a window.
#[gpui::test]
fn a_window_opened_after_the_stop_notice_takes_nothing(app: &mut TestAppContext) {
    let (recorder, mut main) = opened(app);
    main.handler(|surface, _, cx| surface.show_stopped(cx));
    main.commit(form_beside(SECOND, BESIDE)).unwrap();
    let mut beside = main.beside(SECOND);
    beside.activate();
    beside.click(ON_PASSWORD);
    assert_eq!(beside.focus_target(), Some(id(BESIDE + PASSWORD)));
    assert!(recorder.take().is_empty());
}

/// A reload and an applied update both replace the session in the same window.
#[test]
fn a_replaced_session_gives_it_up_and_the_next_takes_its_own() -> TestResult {
    let mut app = TestAppContext::single();
    let recorder = Recorder::install(&mut app);
    let mut stage = Stage::open_in(app)?;
    let mut focused = form();
    focused.push(focus(PASSWORD, true));
    stage.commit(focused.clone());
    assert_eq!(recorder.take(), ["on"]);

    // A replacement that is refused leaves the running session what it holds.
    stage.cx.update(|window, _| window.set_scale_factor(0.0));
    stage.replace();
    assert_eq!(stage.running(), 1);
    assert!(recorder.take().is_empty());
    stage.cx.update(|window, _| window.set_scale_factor(2.0));

    stage.replace_now()?;
    assert_eq!(recorder.take(), ["off"]);
    // The old frame is still shown until the next session commits.
    stage.cx.simulate_keystrokes("tab shift-tab");
    stage.park();
    assert!(recorder.take().is_empty());
    assert!(recorder.roman().is_empty());

    // The old surface goes after the new one took it, and releases nothing of its.
    stage.commit(focused);
    stage.show();
    assert_eq!(recorder.take(), ["on"]);
    assert_eq!(recorder.roman().len(), 1);
    Ok(())
}

/// The windows beside close with the session that opened them.
#[test]
fn a_replaced_session_gives_up_what_the_window_beside_holds() -> TestResult {
    let mut app = TestAppContext::single();
    let recorder = Recorder::install(&mut app);
    let mut stage = Stage::open_in(app)?;
    stage.commit(form());
    let mut ops = form_beside(SECOND, BESIDE);
    ops.push(focus(BESIDE + PASSWORD, true));
    stage.commit(ops);
    TestWindow::from_parts(stage.surface(), stage.cx.clone(), Rc::default())
        .beside(SECOND)
        .activate();
    assert_eq!(recorder.take(), ["on"]);
    stage.replace_now()?;
    assert_eq!(recorder.take(), ["off"]);
    Ok(())
}

#[gpui::test]
fn a_quit_gives_it_up_before_later_hooks_and_for_good(app: &mut TestAppContext) {
    let (recorder, mut window) = holding(app);
    let this = handle(&mut window);
    let at_shutdown = Rc::new(RefCell::new(None));
    let (seen, hooked) = (at_shutdown.clone(), recorder.clone());
    let late = app.update(|cx| {
        cx.on_app_quit(move |_| {
            // The runner's own hook may end the process here.
            *seen.borrow_mut() = Some(hooked.on.get());
            async {}
        })
        .detach();
        Claim::new(this, cx)
    });
    let late = late.expect("the recorder is installed");
    app.update(gpui::App::shutdown);
    assert_eq!(*at_shutdown.borrow(), Some(false));
    assert_eq!(recorder.take(), ["off"]);
    late.set(true);
    assert!(recorder.take().is_empty());
}

#[gpui::test]
fn a_refused_enable_is_not_repeated_or_turned_off(app: &mut TestAppContext) {
    let (recorder, mut window) = opened(app);
    recorder.refusing.set(true);
    window.click(ON_PASSWORD);
    assert_eq!(recorder.take(), ["refused"]);
    assert_eq!(recorder.roman().len(), 1, "the sources do not depend on it");

    recorder.refusing.set(false);
    window.commit(vec![hide(CONTROL, true)]).unwrap();
    window.cx.simulate_input("more");
    assert!(recorder.take().is_empty(), "no retry while it is held");

    window.click(ON_PLAIN);
    assert!(recorder.take().is_empty(), "nothing is owed");
    window.click(ON_PASSWORD);
    assert_eq!(recorder.take(), ["on"]);
}

#[gpui::test]
fn a_focus_request_beside_a_scroll_request_takes_it(app: &mut TestAppContext) {
    let (recorder, mut window) = opened(app);
    let (scroller, tall) = (BESIDE + FORM, BESIDE + CONTROL);
    let scrolling = Props {
        scroll: Scroll::Vertical,
        ..styled(sized(50.0, 20.0))
    };
    window
        .commit(vec![
            view(scroller, scrolling),
            view(tall, styled(sized(50.0, 200.0))),
            append(scroller, tall),
            append(0, scroller),
        ])
        .unwrap();
    let scroll = super::commit_requests::scroll(scroller, ScrollTarget::End, false);
    window
        .commit(vec![focus(PASSWORD, true), scroll.clone()])
        .unwrap();
    assert_eq!(recorder.take(), ["on"]);
    window.commit(vec![scroll, focus(PLAIN, true)]).unwrap();
    assert_eq!(recorder.take(), ["off"]);
    // Requests of one commit fold into one focus change.
    window
        .commit(vec![focus(PASSWORD, true), focus(PLAIN, true)])
        .unwrap();
    assert!(recorder.take().is_empty());
}

/// A modal focuses its first field as it opens and gives focus back as it closes.
#[gpui::test]
fn a_modal_that_opens_on_a_password_field_takes_it(app: &mut TestAppContext) {
    let (recorder, mut window) = opened(app);
    window.click(ON_PLAIN);
    window
        .commit(vec![
            view(MODAL, modal(true)),
            Op::Create {
                id: id(BESIDE + PASSWORD),
                kind: secure_input("", field_props()),
            },
            append(MODAL, BESIDE + PASSWORD),
            append(0, MODAL),
        ])
        .unwrap();
    assert_eq!(window.focus_target(), Some(id(BESIDE + PASSWORD)));
    assert_eq!(recorder.take(), ["on"]);
    window
        .commit(vec![patch(
            MODAL,
            PropsPatch {
                view: Patch::Set(dekto_core::Layer::Modal(dekto_core::ModalLayer {
                    open: false,
                    ..dekto_core::ModalLayer::default()
                }))
                .into(),
                ..PropsPatch::default()
            },
        )])
        .unwrap();
    assert_eq!(recorder.take(), ["off"]);
}

/// The input sources follow in a task, which brings a window in line with the latest
/// state, not with each one before it.
#[gpui::test]
fn the_input_sources_settle_once_for_changes_made_together(app: &mut TestAppContext) {
    let recorder = Recorder::install(app);
    let mut window = TestWindow::open(app);
    window.commit(form()).unwrap();
    let this = handle(&mut window);
    app.run_until_parked();

    window.commit(vec![focus(PASSWORD, true)]).unwrap();
    window.commit(vec![focus(PLAIN, true)]).unwrap();
    assert_eq!(recorder.take(), ["on", "off"], "each inside its commit");
    app.run_until_parked();
    assert!(recorder.offers.borrow().is_empty());

    window.commit(vec![focus(PASSWORD, true)]).unwrap();
    window.commit(vec![focus(PLAIN, true)]).unwrap();
    window.commit(vec![focus(PASSWORD, true)]).unwrap();
    app.run_until_parked();
    assert_eq!(*recorder.offers.borrow(), [(this, InputSources::Roman)]);
}

/// A window's next surface takes over before the last one drops, whose late release is
/// not its successor's.
#[gpui::test]
fn only_the_claim_that_holds_it_releases_it(app: &mut TestAppContext) {
    let (recorder, mut window) = opened(app);
    let this = handle(&mut window);
    let claims = app.update(|cx| [Claim::new(this, cx), Claim::new(this, cx)]);
    let [Some(old), Some(new)] = claims else {
        panic!("the recorder is installed")
    };
    old.set(true);
    old.set(true);
    new.set(true);
    assert_eq!(recorder.take(), ["on"], "a handover calls nothing");
    old.set(false);
    drop(old);
    assert!(recorder.take().is_empty());
    drop(new);
    assert_eq!(recorder.take(), ["off"]);
}

/// Every other test, and every app session a test opens, runs like this one.
#[gpui::test]
fn without_an_owner_nothing_is_claimed_and_tests_have_no_native_one(app: &mut TestAppContext) {
    assert!(secure_input::NATIVE.is_none());
    let mut window = TestWindow::open(app).parking();
    window.commit(form()).unwrap();
    window.click(ON_PASSWORD);
    let this = handle(&mut window);
    assert!(app.update(|cx| Claim::new(this, cx)).is_none());
}
