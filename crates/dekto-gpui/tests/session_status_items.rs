//! Status items belong to the process and outlive each session (TRAY-1). A replacement
//! keeps them shown and inert: the replaced session's commands post nothing and activate
//! nothing, while its roles still work. The new session takes them over in place after its
//! first applied batch, never removing and creating them again, and only then. A session
//! that stops gives them the stopped menu.
//!
//! A menu-bar-only app (TRAY-1 Stage B) always offers a way to open and quit it: a
//! fallback item while none is declared, and a Quit appended when no menu has one. Its
//! main window hides instead of closing, and the `open` role and re-opening the app show
//! it again.
// Marks every item as test code for clippy; integration tests always build with cfg(test).
#![cfg(test)]
use dekto_core::{
    Batch, EventKind, MenuItemToken, NodeId, Op, PROTOCOL_VERSION, StatusItem, StatusItems,
    StatusMenuItem, StatusRole,
};
use dekto_gpui::headless::{
    MainWindowCall, MenuEffects, Sessions, StatusCall, StatusRow, StatusTag,
};
use dekto_gpui::{
    Callbacks, Handle, Options, ProcessHooks, Replacer, Session, SessionSource, replacements,
};
use std::{cell::RefCell, rc::Rc};

/// The status sync interval in the fake clock's milliseconds.
const INTERVAL: u64 = 100;

/// How long a new session is held without a commit, in the fake clock's milliseconds.
const HOLD: u64 = 2_000;

/// How long a menu-bar-only app waits for a declared item before it shows the fallback,
/// in the fake clock's milliseconds.
const FALLBACK_WAIT: u64 = 1_000;

/// The fallback item of an app named Dekto: its title and menu.
const FALLBACK: (&str, [&str; 2]) = ("Dekto", ["Open Dekto", "Quit Dekto"]);

/// The stopped menu of an app named Dekto, without the notice's text.
const STOPPED_ROLES: [&str; 3] = ["-", "Open Dekto", "Quit Dekto"];

/// What every session of the process reported: its handle, in the order the sessions
/// were ready, and the menu choices posted to each.
#[derive(Default)]
struct Reports {
    handles: RefCell<Vec<Handle>>,
    selections: RefCell<Vec<(u32, u64)>>,
}

/// Session `number`, reporting to `reports`.
fn session(reports: &Rc<Reports>, number: u32) -> Session {
    let posted = reports.clone();
    let ready = reports.clone();
    Session {
        callbacks: Callbacks {
            event: Box::new(move |event| {
                if let EventKind::MenuSelect { item } = event.kind {
                    posted.selections.borrow_mut().push((number, item.get()));
                }
            }),
            retired: Box::new(|_| {}),
            error: Box::new(|_| {}),
            diagnostic: Box::new(|_| {}),
            alert: Box::new(|_, _| {}),
            quit: dekto_gpui::QuitQuestions::unheard(),
        },
        image_roots: None,
        files: dekto_core::files::SharedGrants::default(),
        fonts: dekto_gpui::Fonts::default(),
        environment: None,
        environment_error: None,
        applied: None,
        ready: Box::new(move |_, handle, _| ready.handles.borrow_mut().push(handle)),
    }
}

/// A command labelled `label` posting token `value`.
fn command(value: u64, label: &str, activates: bool) -> StatusMenuItem {
    StatusMenuItem::Command {
        item: MenuItemToken::new(value).unwrap(),
        label: label.to_owned(),
        checked: false,
        disabled: false,
        activates,
    }
}

fn role(role: StatusRole) -> StatusMenuItem {
    StatusMenuItem::Role { role }
}

/// An item titled `title` with `menu`.
fn item(title: &str, menu: Vec<StatusMenuItem>) -> StatusItem {
    StatusItem {
        icon: None,
        title: Some(title.to_owned()),
        tooltip: None,
        label: None,
        menu,
    }
}

/// The items every session of these tests declares first: a command that activates, and
/// both roles; and a second item without a menu.
fn declared(title: &str) -> Vec<StatusItem> {
    vec![
        item(
            title,
            vec![
                command(5, "Settings", true),
                role(StatusRole::Open),
                role(StatusRole::Quit),
            ],
        ),
        item("Second", Vec::new()),
    ]
}

/// A process whose sessions are numbered from 1 in the order they were requested.
struct Process {
    native: Sessions,
    replacer: Replacer<u32>,
    reports: Rc<Reports>,
    next: u32,
}

impl Process {
    /// Starts session 1 and shows `items` as its first commit's declaration.
    fn open(items: Vec<StatusItem>) -> Self {
        let mut process = Self::start(Options::default());
        process.declare(items);
        process.native.take_status_calls();
        process
    }

    /// Starts session 1 of a menu-bar-only app, which has committed nothing yet.
    fn menu_bar_app() -> Self {
        Self::start(Options {
            menu_bar_app: true,
            ..Options::default()
        })
    }

    /// Starts session 1 with `options`; it has committed nothing yet.
    fn start(options: Options) -> Self {
        let reports = Rc::new(Reports::default());
        let (replacer, requests) = replacements();
        let made = reports.clone();
        let native = Sessions::run(
            options,
            session(&reports, 1),
            ProcessHooks::default(),
            SessionSource {
                requests,
                next: Box::new(move |number| Some(session(&made, number))),
                refused: Box::new(|error| panic!("a test session was refused: {error}")),
            },
        )
        .unwrap();
        Self {
            native,
            replacer,
            reports,
            next: 2,
        }
    }

    /// The handle of the session that was ready last.
    fn handle(&self) -> Handle {
        self.reports.handles.borrow().last().unwrap().clone()
    }

    /// Submits `ops` from the session that was ready last, unsettled.
    fn submit(&self, ops: Vec<Op>) {
        self.handle()
            .submit(Batch {
                version: PROTOCOL_VERSION,
                ops,
            })
            .unwrap();
    }

    /// Commits `items` as the declaration of the session that was ready last, and
    /// settles.
    fn declare(&mut self, items: Vec<StatusItem>) {
        self.submit(vec![Op::StatusItems {
            root: NodeId::new(0).unwrap(),
            items: Box::new(StatusItems { items }),
        }]);
        self.native.settle();
    }

    /// Requests the next session and settles: it is ready and held behind the frame of
    /// the one it replaced.
    fn replace(&mut self) -> u32 {
        let number = self.next;
        self.next += 1;
        self.replacer.request(number).unwrap();
        self.native.settle();
        assert_eq!(self.reports.handles.borrow().len(), number as usize);
        number
    }

    /// Tells the session that was ready last that its app stopped, and settles.
    fn stop(&mut self) {
        self.handle().try_show_stopped().unwrap();
        self.native.settle();
    }

    /// The tag of item `slot`'s menu row `row`.
    fn tag(&self, slot: usize, row: usize) -> StatusTag {
        match &self.native.status_items()[slot].menu[row] {
            StatusRow::Item { tag: Some(tag), .. } => *tag,
            other => panic!("row {row} of item {slot} is not choosable: {other:?}"),
        }
    }

    /// Chooses item `slot`'s menu row `row` and settles.
    fn choose(&mut self, slot: usize, row: usize) {
        let tag = self.tag(slot, row);
        self.native.select_status(tag);
    }

    /// The menu choices posted since the last call, with the session each went to.
    fn take_selections(&self) -> Vec<(u32, u64)> {
        self.reports.selections.take()
    }

    /// What item `slot` shows: its title and its menu's labels.
    fn shown(&self, slot: usize) -> (String, Vec<String>) {
        let shown = &self.native.status_items()[slot];
        let labels = shown
            .menu
            .iter()
            .map(|row| match row {
                StatusRow::Item { label, .. } => label.clone(),
                StatusRow::Separator => "-".into(),
                other => panic!("no submenus here: {other:?}"),
            })
            .collect();
        (shown.title.clone().unwrap_or_default(), labels)
    }
}

/// `shown` as `(title, labels)` with borrowed text, to compare with literals.
fn spelled(shown: &(String, Vec<String>)) -> (&str, Vec<&str>) {
    (
        shown.0.as_str(),
        shown.1.iter().map(String::as_str).collect(),
    )
}

/// `labels` after the stop notice, which tests leave unspelled.
fn after_notice(labels: &[String]) -> Vec<&str> {
    labels.iter().skip(1).map(String::as_str).collect()
}

#[test]
fn a_session_that_declares_the_same_count_updates_the_items_in_place_after_its_first_batch() {
    let mut process = Process::open(declared("One"));
    process.replace();
    // Held: the items stay as they were, and the platform hears nothing.
    assert_eq!(process.native.take_status_calls(), []);
    assert_eq!(process.shown(0).0, "One");

    // The first batch applies inside the showing; the sync runs after it.
    process.declare(declared("Two"));
    assert_eq!(process.native.take_status_calls(), [StatusCall::Chrome(0)]);
    assert_eq!(process.shown(0).0, "Two");

    // Several replacements in a row keep the same items.
    for title in ["Three", "Four"] {
        process.replace();
        process.declare(declared(title));
        assert_eq!(process.native.take_status_calls(), [StatusCall::Chrome(0)]);
    }
    let session = process.replace();
    process.declare(declared("Four"));
    assert_eq!(process.native.take_status_calls(), []);
    process.choose(0, 0);
    assert_eq!(process.take_selections(), [(session, 5)]);
}

#[test]
fn items_the_new_session_does_not_declare_are_removed_from_the_end() {
    let mut process = Process::open(declared("One"));
    process.replace();
    process.declare(vec![item("Only", Vec::new())]);
    assert_eq!(
        process.native.take_status_calls(),
        [
            StatusCall::Chrome(0),
            StatusCall::Menu(0),
            StatusCall::Remove(1)
        ]
    );
}

#[test]
fn a_first_batch_that_declares_nothing_removes_the_items_it_took_over() {
    let mut process = Process::open(declared("One"));
    process.replace();
    // Its first batch, like the error screen's, declares no status items at all.
    process.submit(Vec::new());
    process.native.settle();
    assert_eq!(
        process.native.take_status_calls(),
        [StatusCall::Remove(1), StatusCall::Remove(0)]
    );
    assert_eq!(process.native.status_items(), []);
}

#[test]
fn a_session_shown_without_a_commit_takes_the_items_over_only_with_its_first() {
    let mut process = Process::open(declared("One"));
    process.replace();
    // The hold's bound shows the new session without a commit.
    process.native.advance_clock(HOLD);
    process.native.advance_clock(INTERVAL);
    assert_eq!(process.native.take_status_calls(), []);
    assert_eq!(process.shown(0).0, "One");

    process.submit(Vec::new());
    process.native.settle();
    assert_eq!(
        process.native.take_status_calls(),
        [StatusCall::Remove(1), StatusCall::Remove(0)]
    );
}

#[test]
fn the_old_items_are_inert_until_the_new_session_takes_them_over_and_their_roles_still_work() {
    let mut process = Process::open(declared("One"));
    // While session 1 runs, its command activates the app and posts.
    process.choose(0, 0);
    assert_eq!(process.take_selections(), [(1, 5)]);
    assert_eq!(process.native.menu_effects().activate, 1);

    let replacing = process.replace();
    process.choose(0, 0);
    assert_eq!(process.take_selections(), []);
    // An inert command activates nothing either.
    assert_eq!(process.native.menu_effects().activate, 1);

    process.native.deactivate();
    assert!(!process.native.window_active());
    process.choose(0, 1);
    assert!(process.native.window_active());
    assert_eq!(
        process.native.menu_effects(),
        MenuEffects {
            activate: 2,
            ..MenuEffects::default()
        }
    );

    // Shown by the hold's bound, the new session has not taken them over yet.
    process.native.advance_clock(HOLD);
    process.choose(0, 0);
    assert_eq!(process.take_selections(), []);
    assert_eq!(process.native.menu_effects().activate, 2);

    process.declare(declared("Two"));
    process.choose(0, 0);
    assert_eq!(process.take_selections(), [(replacing, 5)]);
    assert_eq!(process.native.menu_effects().activate, 3);

    // Quit ends the app, so in one of its own.
    let mut process = Process::open(declared("One"));
    process.replace();
    process.choose(0, 2);
    assert_eq!(process.native.menu_effects().quit, 1);
    assert!(process.native.stopped());
}

#[test]
fn a_session_that_stops_before_its_first_commit_gives_the_old_items_the_stopped_menu() {
    let mut process = Process::open(declared("One"));
    process.replace();
    process.stop();
    assert_eq!(
        process.native.take_status_calls(),
        [StatusCall::Menu(0), StatusCall::Menu(1)]
    );
    for (slot, title) in [(0, "One"), (1, "Second")] {
        let (shown, labels) = process.shown(slot);
        assert_eq!(shown, title);
        assert_eq!(after_notice(&labels), STOPPED_ROLES);
    }
    process.choose(1, 3);
    assert_eq!(process.native.menu_effects().quit, 1);
}

#[test]
fn a_session_that_commits_and_stops_in_one_turn_shows_its_own_items_stopped() {
    let mut process = Process::open(declared("One"));
    process.replace();
    process.submit(vec![Op::StatusItems {
        root: NodeId::new(0).unwrap(),
        items: Box::new(StatusItems {
            items: vec![item("Mine", Vec::new())],
        }),
    }]);
    process.stop();
    let (shown, labels) = process.shown(0);
    assert_eq!(shown, "Mine");
    assert_eq!(after_notice(&labels), STOPPED_ROLES);
    assert_eq!(process.native.status_items().len(), 1);
}

#[test]
fn a_replaced_session_s_armed_sync_is_dropped_with_it() {
    let mut process = Process::open(declared("One"));
    // Inside the interval, so the sync waits; the stop finds it armed.
    process.declare(declared("Later"));
    process.stop();
    process.replace();
    process.native.advance_clock(INTERVAL);
    assert_eq!(process.native.take_status_calls(), []);
    let (title, labels) = process.shown(0);
    assert_eq!(title, "One");
    assert_eq!(labels[0], "Settings");
}

#[test]
fn a_menu_bar_app_shows_the_fallback_item_a_second_after_launch_while_none_is_declared() {
    let mut process = Process::menu_bar_app();
    process.native.advance_clock(FALLBACK_WAIT - 1);
    assert_eq!(process.native.status_items(), []);
    process.native.advance_clock(1);
    assert_eq!(process.native.take_status_calls(), [StatusCall::Create(0)]);
    assert_eq!(process.native.status_items().len(), 1);
    assert_eq!(
        spelled(&process.shown(0)),
        (FALLBACK.0, FALLBACK.1.to_vec())
    );

    // Its roles act for whichever session runs.
    process.choose(0, 0);
    assert_eq!(
        process.native.take_main_window_calls(),
        [MainWindowCall::Show]
    );
    process.choose(0, 1);
    assert_eq!(
        process.native.menu_effects(),
        MenuEffects {
            quit: 1,
            activate: 1,
            ..MenuEffects::default()
        }
    );
}

#[test]
fn a_session_s_first_items_take_the_fallback_s_place() {
    let mut process = Process::menu_bar_app();
    // A first commit that declares nothing leaves the fallback to the wait.
    process.declare(Vec::new());
    assert_eq!(process.native.status_items(), []);
    process.native.advance_clock(FALLBACK_WAIT);
    assert_eq!(process.native.take_status_calls(), [StatusCall::Create(0)]);

    process.declare(declared("One"));
    assert_eq!(
        process.native.take_status_calls(),
        [
            StatusCall::Chrome(0),
            StatusCall::Menu(0),
            StatusCall::Create(1),
        ]
    );
    assert_eq!(process.shown(0).0, "One");
    process.choose(0, 0);
    assert_eq!(process.take_selections(), [(1, 5)]);
}

#[test]
fn a_menu_bar_app_that_declares_an_item_in_time_never_shows_the_fallback() {
    let mut process = Process::menu_bar_app();
    process.declare(declared("One"));
    process.native.advance_clock(FALLBACK_WAIT * 2);
    assert_eq!(
        process.native.take_status_calls(),
        [StatusCall::Create(0), StatusCall::Create(1)]
    );
    assert_eq!(process.shown(0).0, "One");
}

#[test]
fn a_menu_bar_app_whose_items_all_go_shows_the_fallback_in_the_first_one_s_place() {
    let mut process = Process::menu_bar_app();
    process.declare(declared("One"));
    process.native.take_status_calls();
    process.declare(Vec::new());
    process.native.advance_clock(INTERVAL);
    assert_eq!(
        process.native.take_status_calls(),
        [
            StatusCall::Chrome(0),
            StatusCall::Menu(0),
            StatusCall::Remove(1),
        ]
    );
    assert_eq!(
        spelled(&process.shown(0)),
        (FALLBACK.0, FALLBACK.1.to_vec())
    );
}

#[test]
fn a_menu_bar_app_without_a_declared_quit_gets_one_on_its_first_item() {
    let items = vec![
        item("Busy", vec![command(5, "Settings", false)]),
        item("Second", Vec::new()),
    ];
    let windowed = Process::open(items.clone());
    assert_eq!(windowed.shown(0).1, ["Settings"]);

    let mut process = Process::menu_bar_app();
    process.declare(items);
    assert_eq!(
        spelled(&process.shown(0)),
        ("Busy", vec!["Settings", "-", "Quit Dekto"])
    );
    assert_eq!(process.shown(1).1, Vec::<String>::new());
    process.choose(0, 0);
    assert_eq!(process.take_selections(), [(1, 5)]);
    process.choose(0, 2);
    assert_eq!(process.native.menu_effects().quit, 1);
}

#[test]
fn a_menu_bar_app_that_stops_before_declaring_shows_the_fallback_with_the_stopped_menu() {
    let mut process = Process::menu_bar_app();
    process.stop();
    assert_eq!(process.native.take_status_calls(), [StatusCall::Create(0)]);
    let (title, labels) = process.shown(0);
    assert_eq!(title, "Dekto");
    assert_eq!(after_notice(&labels), STOPPED_ROLES);
    // The wait then finds an item shown and adds nothing.
    process.native.advance_clock(FALLBACK_WAIT);
    assert_eq!(process.native.take_status_calls(), []);
}

#[test]
fn a_menu_bar_app_s_close_button_hides_the_main_window_and_the_session_keeps_running() {
    let mut process = Process::menu_bar_app();
    assert!(!process.native.press_close_button());
    process.native.settle();
    assert_eq!(
        process.native.take_main_window_calls(),
        [MainWindowCall::Hide, MainWindowCall::GiveFront]
    );
    assert!(!process.native.stopped());
    assert!(process.native.inspect(|_| ()).is_some());
    // The hidden window's session still applies its commits.
    process.declare(declared("One"));
    assert_eq!(process.shown(0).0, "One");

    // Open shows it again, activating the app first.
    process.choose(0, 1);
    assert_eq!(
        process.native.take_main_window_calls(),
        [MainWindowCall::Unhide, MainWindowCall::Show]
    );
    assert_eq!(process.native.menu_effects().activate, 1);
}

#[test]
fn a_command_that_activates_returns_a_menu_bar_app_that_gave_the_front_back() {
    let mut process = Process::menu_bar_app();
    process.declare(vec![item(
        "Busy",
        vec![command(5, "Sync", false), command(6, "Settings", true)],
    )]);
    process.native.choose_close_window();
    process.native.take_main_window_calls();
    // One that does not leaves the person where they are.
    process.choose(0, 0);
    assert_eq!(process.native.take_main_window_calls(), []);
    process.choose(0, 1);
    assert_eq!(
        process.native.take_main_window_calls(),
        [MainWindowCall::Unhide]
    );
    assert_eq!(process.native.menu_effects().activate, 1);
    assert_eq!(process.take_selections(), [(1, 5), (1, 6)]);
}

#[test]
fn a_windowed_app_s_main_window_asks_nothing_before_it_closes() {
    let mut process = Process::open(declared("One"));
    assert!(process.native.press_close_button());
    process.native.settle();
    assert_eq!(process.native.take_main_window_calls(), []);
}

#[test]
fn close_window_hides_a_menu_bar_app_s_main_window_and_closes_a_windowed_app_s() {
    let mut process = Process::menu_bar_app();
    process.native.choose_close_window();
    assert_eq!(
        process.native.take_main_window_calls(),
        [MainWindowCall::Hide, MainWindowCall::GiveFront]
    );
    assert!(!process.native.stopped());
    assert!(process.native.inspect(|_| ()).is_some());

    let mut windowed = Process::open(declared("One"));
    windowed.native.choose_close_window();
    assert_eq!(windowed.native.take_main_window_calls(), []);
    assert!(windowed.native.stopped());
}

#[test]
fn reopening_a_menu_bar_app_shows_its_main_window_and_a_windowed_app_s_changes_nothing() {
    let mut process = Process::menu_bar_app();
    process.native.choose_close_window();
    process.native.take_main_window_calls();
    process.native.deactivate();
    process.native.reopen();
    assert_eq!(
        process.native.take_main_window_calls(),
        [MainWindowCall::Unhide, MainWindowCall::Show]
    );
    assert_eq!(process.native.menu_effects().activate, 1);
    assert!(process.native.window_active());

    let mut windowed = Process::open(declared("One"));
    windowed.native.reopen();
    assert_eq!(windowed.native.take_main_window_calls(), []);
    assert_eq!(windowed.native.menu_effects(), MenuEffects::default());
}
