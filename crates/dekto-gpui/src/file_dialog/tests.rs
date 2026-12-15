//! Open and save panels on the main window (dlg-4): a request rides the commit FIFO,
//! the session's one native sheet refuses a panel while an alert or About is up and the
//! reverse, a panel is shown from a task outside every update, its answer becomes
//! handles with the rights DLG-1 gives their origin, and quit, window closure and
//! replacement resolve it `window_closed` and end its sheet. Panels on the windows a
//! session opens beside its main one are in `window_tests.rs`.
use super::session_support::{RecordingPanel, Stage, first_batch};
use super::*;
use crate::file_dialog::{Outcome, Pending, resolve};
use crate::prompt::Controller;
use dekto_core::HostApiError;
use dekto_core::files::{
    Choose, DialogKind, DialogRequest, DialogResult, EntryKind, Grants, OpenDialog, PickedEntry,
    PickedFile, Right, SaveDialog, SaveTarget,
};
use gpui::WindowHandle;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, atomic::AtomicBool};

pub(super) type Results = Arc<Mutex<Vec<Result<DialogResult, HostApiError>>>>;

/// A host node's identity.
const NODE: u64 = 65_536;

pub(super) fn open_dialog(multiple: bool, writable: bool) -> DialogKind {
    DialogKind::Open(OpenDialog {
        choose: Choose::Files,
        multiple,
        types: vec!["txt".into()],
        message: None,
        button_label: None,
        writable,
    })
}

pub(super) fn save_dialog() -> DialogKind {
    DialogKind::Save(SaveDialog {
        default_name: Some("Untitled.txt".into()),
        types: vec!["txt".into()],
        message: None,
        button_label: None,
    })
}

pub(super) fn on_main(kind: DialogKind) -> DialogRequest {
    DialogRequest { root: id(0), kind }
}

pub(super) fn file(path: &str) -> PickedEntry {
    PickedEntry {
        path: PathBuf::from(path),
        kind: EntryKind::File,
    }
}

fn folder(path: &str) -> PickedEntry {
    PickedEntry {
        path: PathBuf::from(path),
        kind: EntryKind::Directory,
    }
}

/// A queued request whose completion lands in `results`, with its JS session running.
pub(super) fn pending(request: DialogRequest, results: &Results) -> Pending {
    stopped_pending(request, results, false)
}

pub(super) fn stopped_pending(request: DialogRequest, results: &Results, stopped: bool) -> Pending {
    let results = results.clone();
    Pending {
        request,
        stopped: Arc::new(AtomicBool::new(stopped)),
        complete: Box::new(move |result| results.lock().unwrap().push(result)),
    }
}

pub(super) fn taken(results: &Results) -> Vec<Result<DialogResult, HostApiError>> {
    std::mem::take(&mut *results.lock().unwrap())
}

#[test]
fn an_open_choice_is_admitted_read_only_unless_the_request_said_writable() {
    let mut grants = Grants::default();
    let chosen = Outcome::Chosen(vec![file("/notes/a.txt"), file("/notes/b.txt")]);
    let read = resolve(&open_dialog(true, false), chosen, &mut grants, false);
    let Ok(DialogResult::Opened(picks)) = read else {
        panic!("{read:?}")
    };
    assert_eq!(
        picks
            .iter()
            .map(|pick| pick.name.as_str())
            .collect::<Vec<_>>(),
        ["a.txt", "b.txt"]
    );
    assert!(picks.iter().all(|pick| pick.path.is_none()));
    for pick in &picks {
        assert_eq!(grants.check(pick.handle, Right::Read), Ok(()));
        assert_eq!(
            grants.check(pick.handle, Right::Write),
            Err(HostApiError::PermissionDenied)
        );
    }
    let chosen = Outcome::Chosen(vec![file("/notes/c.txt")]);
    let Ok(DialogResult::Opened(writable)) =
        resolve(&open_dialog(false, true), chosen, &mut grants, true)
    else {
        panic!("a writable pick is admitted")
    };
    assert_eq!(writable[0].path.as_deref(), Some("/notes/c.txt"));
    assert_eq!(grants.check(writable[0].handle, Right::Write), Ok(()));
    assert_eq!(grants.check(writable[0].handle, Right::Read), Ok(()));
}

#[test]
fn an_open_choice_keeps_one_entry_without_multiple_and_ends_at_a_kind_not_offered() {
    let mut grants = Grants::default();
    let chosen = Outcome::Chosen(vec![file("/a.txt"), file("/b.txt")]);
    let Ok(DialogResult::Opened(one)) =
        resolve(&open_dialog(false, false), chosen, &mut grants, false)
    else {
        panic!("the first pick is admitted")
    };
    assert_eq!(one.len(), 1);
    assert_eq!(grants.len(), 1);
    let chosen = Outcome::Chosen(vec![file("/c.txt"), folder("/d"), file("/e.txt")]);
    let Ok(DialogResult::Opened(prefix)) =
        resolve(&open_dialog(true, false), chosen, &mut grants, false)
    else {
        panic!("the prefix is admitted")
    };
    assert_eq!(prefix.len(), 1);
    assert_eq!(prefix[0].name, "c.txt");
    assert_eq!(grants.len(), 2);
    let folders = DialogKind::Open(OpenDialog {
        choose: Choose::FilesAndFolders,
        multiple: true,
        types: Vec::new(),
        message: None,
        button_label: None,
        writable: false,
    });
    let chosen = Outcome::Chosen(vec![folder("/f"), file("/g.txt")]);
    let Ok(DialogResult::Opened(both)) = resolve(&folders, chosen, &mut grants, false) else {
        panic!("files and folders are admitted")
    };
    assert_eq!(
        both.iter().map(|pick| pick.kind).collect::<Vec<_>>(),
        [EntryKind::Directory, EntryKind::File]
    );
    assert_eq!(grants.check(both[0].handle, Right::List), Ok(()));
}

#[test]
fn a_save_target_writes_and_reads_only_after_a_write() {
    let mut grants = Grants::default();
    let chosen = Outcome::Chosen(vec![file("/notes/out.txt")]);
    let Ok(DialogResult::Saved(target)) = resolve(&save_dialog(), chosen, &mut grants, false)
    else {
        panic!("the target is admitted")
    };
    assert_eq!(target.name, "out.txt");
    assert_eq!(target.path, None);
    assert_eq!(grants.check(target.handle, Right::Write), Ok(()));
    assert_eq!(
        grants.check(target.handle, Right::Read),
        Err(HostApiError::PermissionDenied)
    );
}

#[test]
fn a_cancel_an_empty_choice_and_an_unshowable_panel_admit_nothing() {
    let mut grants = Grants::default();
    for kind in [open_dialog(true, false), save_dialog()] {
        for (outcome, expected) in [
            (Outcome::Cancelled, Ok(DialogResult::Cancelled)),
            (Outcome::Chosen(Vec::new()), Ok(DialogResult::Cancelled)),
            (Outcome::Unavailable, Err(HostApiError::Unavailable)),
            // A path the table cannot hold is the platform's fault, not the person's.
            (
                Outcome::Chosen(vec![file("relative.txt")]),
                Err(HostApiError::Unavailable),
            ),
        ] {
            assert_eq!(resolve(&kind, outcome, &mut grants, false), expected);
        }
    }
    assert!(grants.is_empty());
}

/// A main window whose controller shows panels through a recording fake, and whose quit
/// is logged with the panel's work.
struct Panelled {
    window: WindowHandle<Surface>,
    controller: Controller,
    panel: RecordingPanel,
    alerts: Rc<RefCell<Vec<crate::headless::AlertCompletion>>>,
    results: Results,
    exit: crate::application::Exit,
    log: Log,
}

impl Panelled {
    fn new(cx: &mut TestAppContext) -> Self {
        let (exit, log) = quits();
        let panel = RecordingPanel::default().logging(&log);
        let window = cx.add_active_window(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let alerts: Rc<RefCell<Vec<_>>> = Rc::default();
        let recorded = alerts.clone();
        let controller = cx.update(|cx| {
            Controller::install_with(
                cx,
                window,
                id(0),
                crate::prompt::native(),
                panel.seam(),
                Rc::new(move |token, result| recorded.borrow_mut().push((token, result))),
            )
        });
        exit.attach(controller.clone());
        Self {
            window,
            controller,
            panel,
            alerts,
            results: Results::default(),
            exit,
            log,
        }
    }

    /// Hands `request` to the controller, unsettled.
    fn request(&self, cx: &mut TestAppContext, request: DialogRequest) {
        let pending = pending(request, &self.results);
        cx.update(|cx| self.controller.open_dialog(pending, cx));
    }

    /// Hands `request` to the controller and settles.
    fn show(&self, cx: &mut TestAppContext, request: DialogRequest) {
        self.request(cx, request);
        cx.run_until_parked();
    }

    fn sheet_open(&self, cx: &mut TestAppContext) -> bool {
        self.window
            .read_with(cx, |surface, cx| surface.core.read(cx).sheet_open.get())
            .unwrap()
    }

    fn grants(&self, cx: &mut TestAppContext) -> dekto_core::files::SharedGrants {
        self.window
            .read_with(cx, |surface, cx| {
                surface.core.read(cx).dropped_files.clone()
            })
            .unwrap()
    }

    fn quit(&self, cx: &mut TestAppContext) {
        cx.update(|cx| self.exit.quit(cx));
    }
}

#[gpui::test]
fn a_panel_shows_from_a_later_task_and_a_cancel_resolves_null(cx: &mut TestAppContext) {
    let shown = Panelled::new(cx);
    shown.request(cx, on_main(open_dialog(false, false)));
    // Nothing is shown inside the update that accepted the request.
    assert!(shown.panel.shown.borrow().is_empty());
    assert!(shown.sheet_open(cx));
    cx.run_until_parked();
    assert_eq!(*shown.panel.shown.borrow(), [open_dialog(false, false)]);
    assert!(taken(&shown.results).is_empty());
    assert!(shown.panel.answer(0, Outcome::Cancelled));
    cx.run_until_parked();
    assert_eq!(taken(&shown.results), [Ok(DialogResult::Cancelled)]);
    assert!(!shown.sheet_open(cx));
    // The platform ended its own sheet by answering.
    assert_eq!(*shown.log.borrow(), ["show panel"]);
    assert!(shown.grants(cx).read().unwrap().is_empty());
}

#[gpui::test]
fn a_choice_is_admitted_to_the_session_s_handles(cx: &mut TestAppContext) {
    let shown = Panelled::new(cx);
    shown.show(cx, on_main(open_dialog(true, false)));
    assert!(
        shown
            .panel
            .answer(0, Outcome::Chosen(vec![file("/notes/a.txt")]))
    );
    cx.run_until_parked();
    let grants = shown.grants(cx);
    let handle = grants
        .read()
        .unwrap()
        .resolve_for(dekto_core::files::FileHandle::new(1).unwrap(), Right::Read);
    assert_eq!(handle, Ok(PathBuf::from("/notes/a.txt")));
    assert_eq!(
        taken(&shown.results),
        [Ok(DialogResult::Opened(vec![PickedFile {
            handle: dekto_core::files::FileHandle::new(1).unwrap(),
            name: "a.txt".into(),
            kind: EntryKind::File,
            path: None,
        }]))]
    );
    shown
        .window
        .update(cx, |surface, _, cx| {
            surface.core.update(cx, |core, _| {
                core.clipboard.policy.reveal_picked_paths = true;
            });
        })
        .unwrap();
    shown.show(cx, on_main(save_dialog()));
    assert!(
        shown
            .panel
            .answer(1, Outcome::Chosen(vec![file("/notes/out.txt")]))
    );
    cx.run_until_parked();
    let target = dekto_core::files::FileHandle::new(2).unwrap();
    assert_eq!(
        taken(&shown.results),
        [Ok(DialogResult::Saved(SaveTarget {
            handle: target,
            name: "out.txt".into(),
            path: Some("/notes/out.txt".into()),
        }))]
    );
    assert_eq!(
        grants.read().unwrap().check(target, Right::Read),
        Err(HostApiError::PermissionDenied)
    );
}

#[gpui::test]
fn a_panel_is_busy_while_an_alert_or_about_is_up(cx: &mut TestAppContext) {
    let shown = Panelled::new(cx);
    cx.update(|cx| shown.controller.open(super::alert::menu_request(), cx));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    shown.show(cx, on_main(open_dialog(false, false)));
    assert_eq!(taken(&shown.results), [Err(HostApiError::Busy)]);
    cx.simulate_prompt_answer("Keep");
    cx.run_until_parked();
    assert!(!shown.sheet_open(cx));
    cx.update(|cx| shown.controller.about("Notes", cx));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    shown.show(cx, on_main(save_dialog()));
    assert_eq!(taken(&shown.results), [Err(HostApiError::Busy)]);
    assert!(shown.panel.shown.borrow().is_empty());
    cx.simulate_prompt_answer("OK");
    cx.run_until_parked();
    // Neither refusal ended the sheet that was up: each was answered by the person.
    assert_eq!(shown.alerts.borrow().len(), 1);
    assert!(!shown.sheet_open(cx));
}

#[gpui::test]
fn an_alert_about_and_a_second_panel_are_refused_while_a_panel_is_up(cx: &mut TestAppContext) {
    let shown = Panelled::new(cx);
    shown.show(cx, on_main(open_dialog(false, false)));
    cx.update(|cx| shown.controller.open(super::alert::menu_request(), cx));
    cx.update(|cx| shown.controller.about("Notes", cx));
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert_eq!(
        shown.alerts.borrow().as_slice(),
        [(
            dekto_core::AlertRequestId::FIRST,
            Err(dekto_core::AlertServiceError::Submission)
        )]
    );
    shown.show(cx, on_main(save_dialog()));
    assert_eq!(taken(&shown.results), [Err(HostApiError::Busy)]);
    assert_eq!(shown.panel.shown.borrow().len(), 1);
    assert!(shown.sheet_open(cx));
    assert!(shown.panel.answer(0, Outcome::Cancelled));
    cx.run_until_parked();
    assert_eq!(taken(&shown.results), [Ok(DialogResult::Cancelled)]);
}

#[gpui::test]
fn a_request_its_session_does_not_allow_is_refused_before_any_panel(cx: &mut TestAppContext) {
    let shown = Panelled::new(cx);
    let invalid = DialogRequest {
        root: id(0),
        kind: DialogKind::Open(OpenDialog {
            types: vec![".txt".into()],
            ..match open_dialog(false, false) {
                DialogKind::Open(open) => open,
                DialogKind::Save(_) => unreachable!(),
            }
        }),
    };
    let refused = [
        (invalid, false, HostApiError::InvalidArgument),
        (
            DialogRequest {
                root: id(dekto_core::FIRST_NODE_ID),
                kind: save_dialog(),
            },
            false,
            HostApiError::InvalidRoot,
        ),
        (
            DialogRequest {
                root: id(5),
                kind: save_dialog(),
            },
            false,
            HostApiError::WindowClosed,
        ),
        (on_main(save_dialog()), true, HostApiError::Stopped),
    ];
    for (request, stopped, error) in refused {
        let pending = stopped_pending(request, &shown.results, stopped);
        cx.update(|cx| shown.controller.open_dialog(pending, cx));
        cx.run_until_parked();
        assert_eq!(taken(&shown.results), [Err(error)]);
    }
    let set = |cx: &mut TestAppContext, change: fn(&mut crate::session_core::SessionCore)| {
        shown
            .window
            .update(cx, |surface, _, cx| {
                surface.core.update(cx, |core, _| change(core));
            })
            .unwrap();
    };
    set(cx, |core| core.clipboard.policy.file_dialogs = false);
    shown.show(cx, on_main(open_dialog(false, false)));
    assert_eq!(taken(&shown.results), [Err(HostApiError::PermissionDenied)]);
    set(cx, |core| core.failed = true);
    shown.show(cx, on_main(open_dialog(false, false)));
    assert_eq!(taken(&shown.results), [Err(HostApiError::Stopped)]);
    assert!(shown.panel.shown.borrow().is_empty());
    assert!(!shown.sheet_open(cx));
    assert!(shown.log.borrow().is_empty());
}

#[gpui::test]
fn an_answer_after_the_session_failed_admits_nothing(cx: &mut TestAppContext) {
    let shown = Panelled::new(cx);
    shown.show(cx, on_main(open_dialog(false, false)));
    shown
        .window
        .update(cx, |surface, _, cx| {
            surface.core.update(cx, |core, _| core.failed = true);
        })
        .unwrap();
    assert!(shown.panel.answer(0, Outcome::Chosen(vec![file("/a.txt")])));
    cx.run_until_parked();
    assert_eq!(taken(&shown.results), [Err(HostApiError::Stopped)]);
    assert!(shown.grants(cx).read().unwrap().is_empty());
}

#[gpui::test]
fn quit_resolves_the_panel_once_then_ends_its_sheet_then_quits(cx: &mut TestAppContext) {
    let shown = Panelled::new(cx);
    shown.show(cx, on_main(open_dialog(false, false)));
    shown.quit(cx);
    assert_eq!(taken(&shown.results), [Err(HostApiError::WindowClosed)]);
    assert!(!shown.sheet_open(cx));
    cx.run_until_parked();
    assert_eq!(*shown.log.borrow(), ["show panel", "end panel", "quit"]);
    // Its wait was dropped with the request, so a late answer finds nobody.
    assert!(!shown.panel.answer(0, Outcome::Chosen(vec![file("/a.txt")])));
    cx.run_until_parked();
    assert!(taken(&shown.results).is_empty());
    shown.show(cx, on_main(save_dialog()));
    assert_eq!(taken(&shown.results), [Err(HostApiError::WindowClosed)]);
    assert_eq!(shown.panel.shown.borrow().len(), 1);
}

#[gpui::test]
fn a_quit_before_the_panel_shows_never_shows_it(cx: &mut TestAppContext) {
    let shown = Panelled::new(cx);
    shown.request(cx, on_main(open_dialog(false, false)));
    shown.quit(cx);
    cx.run_until_parked();
    assert_eq!(taken(&shown.results), [Err(HostApiError::WindowClosed)]);
    assert!(shown.panel.shown.borrow().is_empty());
    assert_eq!(*shown.log.borrow(), ["end panel", "quit"]);
}

#[gpui::test]
fn closing_the_main_window_resolves_the_panel_and_ends_its_sheet_before_quitting(
    cx: &mut TestAppContext,
) {
    let shown = Panelled::new(cx);
    let (_, receiver) = async_channel::bounded(1);
    let exit = shown.exit.clone();
    cx.update(|cx| {
        let main = shown.window.window_id();
        crate::application::close_on_window_exit(
            cx,
            main,
            crate::session::Submissions::of(receiver),
            exit,
        );
    });
    shown.show(cx, on_main(open_dialog(false, false)));
    shown
        .window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(taken(&shown.results), [Err(HostApiError::WindowClosed)]);
    assert_eq!(*shown.log.borrow(), ["show panel", "end panel", "quit"]);
}

#[gpui::test]
fn closing_the_window_without_a_quit_resolves_the_panel(cx: &mut TestAppContext) {
    let shown = Panelled::new(cx);
    shown.show(cx, on_main(open_dialog(false, false)));
    shown
        .window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(taken(&shown.results), [Err(HostApiError::WindowClosed)]);
    // Its wait was dropped with the request, so the panel's answer finds nobody.
    assert!(!shown.panel.answer(0, Outcome::Chosen(vec![file("/a.txt")])));
    cx.run_until_parked();
    assert!(taken(&shown.results).is_empty());
    assert_eq!(*shown.log.borrow(), ["show panel"]);
}

pub(super) fn dialog(stage: &Stage, request: DialogRequest, results: &Results) {
    let results = results.clone();
    stage
        .handle()
        .dialog(request, Arc::default(), move |result| {
            results.lock().unwrap().push(result);
        });
}

#[test]
fn a_panel_request_waits_for_the_commits_before_it() -> TestResult {
    let mut stage = Stage::open()?;
    let results = Results::default();
    let second = || DialogRequest {
        root: id(super::windows::SECOND),
        kind: save_dialog(),
    };
    dialog(&stage, second(), &results);
    stage
        .handle()
        .submit(batch(super::windows::second_window()))?;
    // Behind the commit that opened the window it names, so it finds that window open.
    dialog(&stage, second(), &results);
    stage.park();
    assert_eq!(taken(&results), [Err(HostApiError::WindowClosed)]);
    assert_eq!(*stage.shared.panel.shown.borrow(), [save_dialog()]);
    assert!(stage.shared.panel.answer(0, Outcome::Cancelled));
    stage.park();
    assert_eq!(taken(&results), [Ok(DialogResult::Cancelled)]);
    Ok(())
}

#[test]
fn a_panel_withdraws_close_window_and_about_until_it_is_answered() -> TestResult {
    use crate::app_menu::{About, CloseWindow, Quit};
    let mut stage = Stage::open()?;
    stage.commit(first_batch().ops);
    let available = |stage: &mut Stage| {
        stage.redraw();
        stage.park();
        // Outside the window's update, which hides its listeners.
        stage.cx.cx.update(|cx| {
            [&CloseWindow as &dyn gpui::Action, &About, &Quit]
                .map(|action| cx.is_action_available(action))
        })
    };
    assert_eq!(available(&mut stage), [true, true, true]);
    let results = Results::default();
    dialog(&stage, on_main(open_dialog(false, false)), &results);
    stage.park();
    assert!(stage.read_with(|surface, cx| surface.core.read(cx).sheet_open.get()));
    assert_eq!(available(&mut stage), [false, false, true]);
    assert!(stage.shared.panel.answer(0, Outcome::Cancelled));
    stage.park();
    assert_eq!(taken(&results), [Ok(DialogResult::Cancelled)]);
    assert_eq!(available(&mut stage), [true, true, true]);
    Ok(())
}

#[test]
fn a_panel_request_shows_a_held_session_first() -> TestResult {
    let mut stage = Stage::open()?;
    stage.commit(first_batch().ops);
    stage.replace();
    assert!(stage.held().is_some());
    let results = Results::default();
    dialog(&stage, on_main(open_dialog(false, false)), &results);
    stage.park();
    assert!(stage.held().is_none());
    assert_eq!(stage.shared.panel.shown.borrow().len(), 1);
    assert!(stage.shared.panel.answer(0, Outcome::Cancelled));
    stage.park();
    assert_eq!(taken(&results), [Ok(DialogResult::Cancelled)]);
    Ok(())
}

#[test]
fn a_panel_request_of_a_stopped_session_is_refused_and_leaves_the_held_frame() -> TestResult {
    let mut stage = Stage::open()?;
    stage.commit(first_batch().ops);
    stage.replace();
    let results = Results::default();
    let pushed = results.clone();
    stage.handle().dialog(
        on_main(open_dialog(false, false)),
        Arc::new(AtomicBool::new(true)),
        move |result| pushed.lock().unwrap().push(result),
    );
    stage.park();
    assert_eq!(taken(&results), [Err(HostApiError::Stopped)]);
    // The window still shows the previous session's last frame, not the empty one of a
    // session that failed before its first commit.
    assert!(stage.held().is_some());
    assert!(stage.shared.panel.shown.borrow().is_empty());
    stage.commit(first_batch().ops);
    assert!(stage.held().is_none());
    Ok(())
}

#[test]
fn a_held_stopped_session_s_panel_request_answers_window_closed_once_the_window_went() -> TestResult
{
    let mut stage = Stage::open()?;
    stage.commit(first_batch().ops);
    stage.replace();
    let results = Results::default();
    let pushed = results.clone();
    stage.handle().dialog(
        on_main(open_dialog(false, false)),
        Arc::new(AtomicBool::new(true)),
        move |result| pushed.lock().unwrap().push(result),
    );
    // Queued before the window closed, taken after: as a shown session would answer.
    stage.close_window();
    assert_eq!(taken(&results), [Err(HostApiError::WindowClosed)]);
    Ok(())
}

#[test]
fn replacement_resolves_the_panel_and_the_next_session_ends_its_sheet() -> TestResult {
    let mut stage = Stage::open()?;
    stage.commit(first_batch().ops);
    let results = Results::default();
    dialog(&stage, on_main(open_dialog(false, false)), &results);
    stage.park();
    let queued = Results::default();
    dialog(&stage, on_main(save_dialog()), &queued);
    stage.replace_now()?;
    assert_eq!(taken(&results), [Err(HostApiError::WindowClosed)]);
    assert_eq!(taken(&queued), [Err(HostApiError::Stopped)]);
    stage.park();
    assert_eq!(*stage.shared.log.borrow(), ["show panel", "end panel"]);
    assert!(!stage.shared.panel.answer(0, Outcome::Cancelled));
    stage.show();
    assert!(!stage.read_with(|surface, cx| surface.core.read(cx).sheet_open.get()));
    assert!(taken(&results).is_empty());
    Ok(())
}

#[test]
fn headless_opens_queued_panels_in_order_through_the_platform_panel() -> TestResult {
    let mut native = crate::headless::Headless::new()?;
    let results = Results::default();
    let push = |results: &Results| {
        let results = results.clone();
        move |result| results.lock().unwrap().push(result)
    };
    let handle = native.handle();
    handle.submit(batch(vec![
        fixtures::view(NODE, Props::default()),
        fixtures::append(0, NODE),
    ]))?;
    handle.dialog(on_main(save_dialog()), Arc::default(), push(&results));
    native.apply_pending()?;
    // The platform panel of this version shows nothing anywhere.
    assert_eq!(taken(&results), [Err(HostApiError::Unavailable)]);
    assert!(native.inspect(|tree| tree.get(id(NODE)).is_some()));
    handle.dialog(on_main(save_dialog()), Arc::default(), push(&results));
    handle.submit(batch(vec![]))?;
    native.apply_next()?;
    assert_eq!(taken(&results), [Err(HostApiError::Unavailable)]);
    while handle.submit(batch(vec![])).is_ok() {}
    handle.dialog(on_main(save_dialog()), Arc::default(), push(&results));
    assert_eq!(taken(&results), [Err(HostApiError::Submission)]);
    handle.close_submissions();
    handle.dialog(on_main(save_dialog()), Arc::default(), push(&results));
    assert_eq!(taken(&results), [Err(HostApiError::Stopped)]);
    Ok(())
}

#[test]
fn a_panel_request_queued_before_its_session_stopped_is_refused_without_a_panel() -> TestResult {
    let mut stage = Stage::open()?;
    stage.commit(first_batch().ops);
    let results = Results::default();
    dialog(&stage, on_main(open_dialog(false, false)), &results);
    stage.handle().close_submissions();
    stage.park();
    assert_eq!(taken(&results), [Err(HostApiError::Stopped)]);
    assert!(stage.shared.panel.shown.borrow().is_empty());
    assert!(!stage.read_with(|surface, cx| surface.core.read(cx).sheet_open.get()));
    Ok(())
}

#[test]
fn showing_a_panel_dismisses_a_shown_tooltip() -> TestResult {
    let mut native = crate::headless::Headless::new()?;
    native.handle().submit(batch(vec![
        fixtures::view(
            NODE,
            Props {
                style: fixtures::sized(100.0, 40.0).into(),
                accessibility: Some(Box::new(dekto_core::Accessibility {
                    tooltip: dekto_core::AccessibilityText::new("native text".to_owned())?,
                    ..dekto_core::Accessibility::default()
                })),
                ..Props::default()
            },
        ),
        fixtures::append(0, NODE),
    ]))?;
    native.apply_next()?;
    native.move_pointer((10.0, 10.0));
    native.advance_clock(500);
    assert_eq!(native.tooltip(), Some((id(NODE), "native text".to_owned())));
    let results = Results::default();
    let pushed = results.clone();
    native
        .handle()
        .dialog(on_main(save_dialog()), Arc::default(), move |result| {
            pushed.lock().unwrap().push(result);
        });
    native.apply_pending()?;
    assert_eq!(taken(&results), [Err(HostApiError::Unavailable)]);
    assert_eq!(native.tooltip(), None);
    Ok(())
}
