//! Status items through the production commit path (TRAY-1): a commit's declaration is
//! synced to the platform from a task, at most once per `STATUS_SYNC_INTERVAL`; a chosen
//! item comes back through the bounded queue and posts `menu_select` on the main root,
//! only for the installed tables of the session that is the command target, activating
//! the app first when it `activates`. The `open` and `quit` roles act natively, and a
//! stop gives every item the stopped menu. Replacement is in
//! `tests/session_status_items.rs`.
use super::windows::{SECOND, second_window};
use super::{apply, id};
use crate::headless::{
    Headless, MenuEffects, StatusCall, StatusImage, StatusItemShown, StatusRow, StatusTag,
};
use crate::status_item::model::{SessionState, StatusModel};
use crate::status_item::{STATUS_SELECTION_QUEUE, recorded::Recorded};
use dekto_core::{
    Event, EventKind, MenuItemToken, MenuSeparator, Op, StatusIcon, StatusItem, StatusItems,
    StatusMenuItem, StatusRole,
};
use gpui::AppContext as _;
use std::{cell::RefCell, rc::Rc};

/// The sync interval in the fake clock's milliseconds.
const INTERVAL: u64 = 100;

/// An enabled command labelled `Item <value>` posting token `value`.
fn choice(value: u64) -> StatusMenuItem {
    StatusMenuItem::Command {
        item: MenuItemToken::new(value).unwrap(),
        label: format!("Item {value}"),
        checked: false,
        disabled: false,
        activates: false,
    }
}

/// An item showing `title` with `menu`.
fn titled_item(title: &str, menu: Vec<StatusMenuItem>) -> StatusItem {
    StatusItem {
        icon: None,
        title: Some(title.to_owned()),
        tooltip: None,
        label: None,
        menu,
    }
}

/// The main root's declaration of `items`.
pub(super) fn declare(items: Vec<StatusItem>) -> Op {
    Op::StatusItems {
        root: id(0),
        items: Box::new(StatusItems { items }),
    }
}

/// Runs the tasks that are due now: armed syncs and queued choices.
fn settle(native: &mut Headless) {
    native.advance_clock(0);
}

/// The tag of item `slot`'s menu row `row`, as the platform shows it now.
fn tag(native: &Headless, slot: usize, row: usize) -> StatusTag {
    match &native.status_items()[slot].menu[row] {
        StatusRow::Item { tag: Some(tag), .. } => *tag,
        other => panic!("row {row} of item {slot} is not choosable: {other:?}"),
    }
}

/// The `menu_select` tokens among `events`, each checked to be on the main root.
fn selections(events: Vec<Event>) -> Vec<MenuItemToken> {
    events
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::MenuSelect { item } => {
                assert_eq!(event.node, id(0));
                Some(item)
            }
            _ => None,
        })
        .collect()
}

/// The tokens of `values`, in order.
fn posted(values: &[u64]) -> Vec<MenuItemToken> {
    values
        .iter()
        .map(|value| MenuItemToken::new(*value).unwrap())
        .collect()
}

#[test]
fn a_commit_shows_its_declaration_from_a_task_after_the_commit() {
    let mut native = Headless::new().unwrap();
    let disabled = StatusMenuItem::Command {
        item: MenuItemToken::new(3).unwrap(),
        label: "Off".into(),
        checked: true,
        disabled: true,
        activates: false,
    };
    let menu = vec![
        choice(1),
        StatusMenuItem::Separator {
            separator: MenuSeparator,
        },
        StatusMenuItem::Submenu {
            label: "More".into(),
            items: vec![choice(2)],
        },
        disabled,
        StatusMenuItem::Role {
            role: StatusRole::Quit,
        },
    ];
    let icon_only = StatusItem {
        icon: Some(StatusIcon::Symbol {
            symbol: "star.fill".into(),
        }),
        title: None,
        tooltip: Some("Starred".into()),
        label: Some("Star".into()),
        menu: Vec::new(),
    };
    apply(
        &mut native,
        vec![declare(vec![titled_item("Sync", menu), icon_only])],
    )
    .unwrap();

    // The commit only arms the sync; the platform hears nothing inside it.
    assert!(native.status_items().is_empty());
    settle(&mut native);

    let shown = native.status_items();
    assert_eq!(
        native.take_status_calls(),
        [StatusCall::Create(0), StatusCall::Create(1)]
    );
    let rows: Vec<StatusRow> = shown[0]
        .menu
        .iter()
        .map(|row| match row {
            StatusRow::Item { label, checked, .. } => StatusRow::Item {
                label: label.clone(),
                checked: *checked,
                tag: None,
            },
            other => other.clone(),
        })
        .collect();
    let plain = |label: &str, checked| StatusRow::Item {
        label: label.into(),
        checked,
        tag: None,
    };
    assert_eq!(
        rows,
        [
            plain("Item 1", false),
            StatusRow::Separator,
            StatusRow::SubmenuStart {
                label: "More".into()
            },
            plain("Item 2", false),
            StatusRow::SubmenuEnd,
            plain("Off", true),
            plain("Quit Dekto", false),
        ]
    );
    assert!(matches!(
        shown[0].menu[5],
        StatusRow::Item { tag: None, .. }
    ));
    assert_eq!(shown[0].title.as_deref(), Some("Sync"));
    assert_eq!(
        shown[1],
        StatusItemShown {
            icon: Some(StatusIcon::Symbol {
                symbol: "star.fill".into()
            }),
            image: Some(StatusImage::Symbol("star.fill".into())),
            title: None,
            tooltip: Some("Starred".into()),
            label: Some("Star".into()),
            // The app's name, from the window menu's configuration.
            fallback_title: "Dekto".into(),
            menu: Vec::new(),
        }
    );
}

#[test]
fn changes_inside_the_interval_are_coalesced_into_one_sync_of_the_latest() {
    let mut native = Headless::new().unwrap();
    apply(
        &mut native,
        vec![declare(vec![titled_item("0", Vec::new())])],
    )
    .unwrap();
    settle(&mut native);
    assert_eq!(native.take_status_calls(), [StatusCall::Create(0)]);

    for count in 1..=10 {
        apply(
            &mut native,
            vec![declare(vec![titled_item(&count.to_string(), Vec::new())])],
        )
        .unwrap();
        native.advance_clock(5);
    }
    native.advance_clock(INTERVAL - 50 - 1);
    assert_eq!(native.take_status_calls(), []);
    assert_eq!(native.status_items()[0].title.as_deref(), Some("0"));

    native.advance_clock(1);
    assert_eq!(native.take_status_calls(), [StatusCall::Chrome(0)]);
    assert_eq!(native.status_items()[0].title.as_deref(), Some("10"));

    // Idle for the interval, the next change syncs at once.
    native.advance_clock(INTERVAL);
    apply(
        &mut native,
        vec![declare(vec![titled_item("11", Vec::new())])],
    )
    .unwrap();
    settle(&mut native);
    assert_eq!(native.take_status_calls(), [StatusCall::Chrome(0)]);
}

#[test]
fn a_choice_posts_menu_select_on_the_main_root_after_the_queue_is_drained() {
    let mut native = Headless::new().unwrap();
    apply(
        &mut native,
        vec![declare(vec![titled_item(
            "Sync",
            vec![choice(4), choice(9)],
        )])],
    )
    .unwrap();
    settle(&mut native);

    native.select_status(tag(&native, 0, 1));
    assert_eq!(selections(native.take_events()), posted(&[]));
    settle(&mut native);
    assert_eq!(selections(native.take_events()), posted(&[9]));
}

#[test]
fn the_same_shape_with_new_tokens_keeps_the_menu_and_its_rows_post_the_new_tokens() {
    let mut native = Headless::new().unwrap();
    let menu = |token| {
        vec![StatusMenuItem::Command {
            item: MenuItemToken::new(token).unwrap(),
            label: "Sync Now".into(),
            checked: false,
            disabled: false,
            activates: false,
        }]
    };
    apply(&mut native, vec![declare(vec![titled_item("S", menu(1))])]).unwrap();
    settle(&mut native);
    let kept = tag(&native, 0, 0);
    native.take_status_calls();

    apply(&mut native, vec![declare(vec![titled_item("S", menu(7))])]).unwrap();
    native.advance_clock(INTERVAL);
    assert_eq!(native.take_status_calls(), []);
    assert_eq!(tag(&native, 0, 0), kept);

    native.select_status(kept);
    settle(&mut native);
    assert_eq!(selections(native.take_events()), posted(&[7]));
}

#[test]
fn a_choice_in_a_replaced_menu_posts_nothing() {
    let mut native = Headless::new().unwrap();
    apply(
        &mut native,
        vec![declare(vec![titled_item("S", vec![choice(1)])])],
    )
    .unwrap();
    settle(&mut native);
    let stale = tag(&native, 0, 0);
    native.take_status_calls();

    apply(
        &mut native,
        vec![declare(vec![titled_item("S", vec![choice(2), choice(1)])])],
    )
    .unwrap();
    native.advance_clock(INTERVAL);
    assert_eq!(native.take_status_calls(), [StatusCall::Menu(0)]);

    native.select_status(stale);
    native.select_status(tag(&native, 0, 1));
    settle(&mut native);
    assert_eq!(selections(native.take_events()), posted(&[1]));
}

#[test]
fn a_full_selection_queue_drops_further_choices_without_waiting() {
    let mut native = Headless::new().unwrap();
    apply(
        &mut native,
        vec![declare(vec![titled_item("S", vec![choice(5)])])],
    )
    .unwrap();
    settle(&mut native);
    let chosen = tag(&native, 0, 0);

    for _ in 0..STATUS_SELECTION_QUEUE + 3 {
        native.select_status(chosen);
    }
    settle(&mut native);
    assert_eq!(
        selections(native.take_events()),
        posted(&[5; STATUS_SELECTION_QUEUE])
    );
}

#[test]
fn items_are_added_and_removed_at_the_end() {
    let mut native = Headless::new().unwrap();
    let items = |count: usize| {
        (0..count)
            .map(|index| titled_item(&index.to_string(), Vec::new()))
            .collect::<Vec<_>>()
    };
    apply(&mut native, vec![declare(items(3))]).unwrap();
    settle(&mut native);
    native.take_status_calls();

    apply(&mut native, vec![declare(items(1))]).unwrap();
    native.advance_clock(INTERVAL);
    assert_eq!(
        native.take_status_calls(),
        [StatusCall::Remove(2), StatusCall::Remove(1)]
    );
    assert_eq!(native.status_items().len(), 1);

    apply(&mut native, vec![declare(Vec::new())]).unwrap();
    native.advance_clock(INTERVAL);
    assert_eq!(native.take_status_calls(), [StatusCall::Remove(0)]);
    assert!(native.status_items().is_empty());
}

#[test]
fn a_declaration_made_while_a_window_is_open_still_syncs() {
    let mut native = Headless::new().unwrap();
    apply(&mut native, second_window()).unwrap();
    native.open_window(id(SECOND)).unwrap();

    apply(
        &mut native,
        vec![declare(vec![titled_item("Open", Vec::new())])],
    )
    .unwrap();
    settle(&mut native);
    assert_eq!(native.take_status_calls(), [StatusCall::Create(0)]);
    assert_eq!(native.status_items()[0].title.as_deref(), Some("Open"));
}

#[test]
fn a_session_that_fails_before_its_armed_sync_shows_nothing_more() {
    let mut native = Headless::new().unwrap();
    apply(
        &mut native,
        vec![declare(vec![titled_item("A", Vec::new())])],
    )
    .unwrap();
    settle(&mut native);
    native.take_status_calls();

    apply(
        &mut native,
        vec![declare(vec![titled_item("B", Vec::new())])],
    )
    .unwrap();
    // The session stops on a rejected batch while the sync waits for its interval.
    assert!(apply(&mut native, vec![Op::Destroy { id: id(999) }]).is_err());
    native.advance_clock(INTERVAL);
    assert_eq!(native.take_status_calls(), []);
    assert_eq!(native.status_items()[0].title.as_deref(), Some("A"));
}

#[test]
fn a_command_posts_only_while_its_session_is_the_command_target() {
    let mut app = gpui::TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::new(Recorded::default());
    let platform = recorded.clone();
    let main = app.add_window(|_, _| gpui::EmptyView);
    let (declaring, other) = app.update(|cx| {
        crate::status_item::install(|_| platform, main.into(), cx);
        (cx.new(|_| ()).entity_id(), cx.new(|_| ()).entity_id())
    });
    let target = |session| {
        let events = events.clone();
        crate::app_menu::CommandTarget {
            session,
            root: id(0),
            event: Rc::new(move |event| events.borrow_mut().push(event)),
        }
    };
    let model = StatusModel::new(
        &StatusItems {
            items: vec![titled_item("S", vec![choice(6)])],
        },
        "Dekto",
        SessionState::Running,
    );
    app.update(|cx| {
        cx.set_global(target(declaring));
        crate::status_item::sync(model, declaring, cx);
    });
    let StatusRow::Item {
        tag: Some(StatusTag(chosen)),
        ..
    } = recorded.shown()[0].menu[0]
    else {
        panic!("the command is choosable");
    };
    let offer = |app: &mut gpui::TestAppContext, tag: i64| {
        app.update(|cx| cx.global::<crate::status_item::StatusBar>().offer(tag));
        app.run_until_parked();
    };

    offer(&mut app, chosen);
    assert_eq!(selections(events.take()), posted(&[6]));
    // Tags no installed menu carries resolve nothing.
    offer(&mut app, -1);
    offer(&mut app, 0);
    offer(&mut app, chosen + 1);
    assert_eq!(selections(events.take()), posted(&[]));

    app.update(|cx| cx.set_global(target(other)));
    offer(&mut app, chosen);
    assert_eq!(selections(events.take()), posted(&[]));
}

/// A command labelled `Item <value>` posting token `value` that activates the app first.
fn activating(value: u64) -> StatusMenuItem {
    StatusMenuItem::Command {
        item: MenuItemToken::new(value).unwrap(),
        label: format!("Item {value}"),
        checked: false,
        disabled: false,
        activates: true,
    }
}

fn role(role: StatusRole) -> StatusMenuItem {
    StatusMenuItem::Role { role }
}

/// What the rows of `menu` read, without their tags.
fn labels(menu: &[StatusRow]) -> Vec<String> {
    menu.iter()
        .map(|row| match row {
            StatusRow::Item { label, .. } => label.clone(),
            StatusRow::Separator => "-".into(),
            StatusRow::SubmenuStart { label } => format!("{label} >"),
            StatusRow::SubmenuEnd => "<".into(),
        })
        .collect()
}

/// The rows of the stopped menu of an app named Dekto.
fn stopped_menu() -> Vec<String> {
    vec![
        crate::stopped::STOPPED_TEXT.to_owned(),
        "-".into(),
        "Open Dekto".into(),
        "Quit Dekto".into(),
    ]
}

/// Tells `native`'s session that its app stopped, as the JS thread does, and shows it.
fn stop(native: &mut Headless) {
    native.handle().try_show_stopped().unwrap();
    native.apply_pending().unwrap();
}

#[test]
fn a_command_that_activates_activates_the_app_before_it_posts() {
    let mut app = gpui::TestAppContext::single();
    let effects = Rc::new(crate::app_menu::Recorded::default());
    let recorded = Rc::new(Recorded::default());
    let platform = recorded.clone();
    let main = app.add_window(|_, _| gpui::EmptyView);
    // Each post records the activations made before it.
    let posts = Rc::new(RefCell::new(Vec::new()));
    let declaring = app.update(|cx| {
        crate::app_menu::install(cx, "Dekto", effects.clone()).unwrap();
        crate::status_item::install(|_| platform, main.into(), cx);
        let session = cx.new(|_| ()).entity_id();
        let (posts, effects) = (posts.clone(), effects.clone());
        cx.set_global(crate::app_menu::CommandTarget {
            session,
            root: id(0),
            event: Rc::new(move |event: Event| {
                posts.borrow_mut().push((event, effects.counts().activate));
            }),
        });
        session
    });
    let model = StatusModel::new(
        &StatusItems {
            items: vec![titled_item("S", vec![activating(3), choice(4)])],
        },
        "Dekto",
        SessionState::Running,
    );
    app.update(|cx| crate::status_item::sync(model, declaring, cx));
    let offer = |app: &mut gpui::TestAppContext, row: usize| {
        let StatusRow::Item {
            tag: Some(StatusTag(chosen)),
            ..
        } = recorded.shown()[0].menu[row]
        else {
            panic!("row {row} is choosable");
        };
        app.update(|cx| cx.global::<crate::status_item::StatusBar>().offer(chosen));
        app.run_until_parked();
    };

    offer(&mut app, 0);
    offer(&mut app, 1);
    let (events, activations): (Vec<Event>, Vec<usize>) = posts.take().into_iter().unzip();
    assert_eq!(selections(events), posted(&[3, 4]));
    // The first was posted after one activation, and the second made none.
    assert_eq!(activations, [1, 1]);
}

#[test]
fn quit_quits_as_the_app_menu_does_and_posts_nothing() {
    let mut native = Headless::new().unwrap();
    apply(
        &mut native,
        vec![declare(vec![titled_item(
            "S",
            vec![choice(1), role(StatusRole::Quit)],
        )])],
    )
    .unwrap();
    settle(&mut native);
    assert_eq!(labels(&native.status_items()[0].menu)[1], "Quit Dekto");

    native.select_status(tag(&native, 0, 1));
    settle(&mut native);
    assert_eq!(
        native.menu_effects(),
        MenuEffects {
            quit: 1,
            ..MenuEffects::default()
        }
    );
    assert_eq!(selections(native.take_events()), posted(&[]));
}

#[test]
fn open_activates_the_app_and_brings_the_main_window_to_the_front() {
    let mut native = Headless::new().unwrap();
    apply(
        &mut native,
        vec![declare(vec![titled_item(
            "S",
            vec![role(StatusRole::Open)],
        )])],
    )
    .unwrap();
    settle(&mut native);
    assert_eq!(labels(&native.status_items()[0].menu), ["Open Dekto"]);
    native.deactivate();
    assert!(!native.read_window(gpui::Window::is_window_active));

    native.select_status(tag(&native, 0, 0));
    settle(&mut native);
    assert_eq!(
        native.menu_effects(),
        MenuEffects {
            activate: 1,
            ..MenuEffects::default()
        }
    );
    assert!(native.read_window(gpui::Window::is_window_active));
    assert_eq!(selections(native.take_events()), posted(&[]));
}

#[test]
fn a_stop_gives_every_item_the_stopped_menu_and_keeps_its_chrome() {
    let mut native = Headless::new().unwrap();
    let starred = StatusItem {
        icon: Some(StatusIcon::Symbol {
            symbol: "star.fill".into(),
        }),
        ..titled_item("Star", Vec::new())
    };
    apply(
        &mut native,
        vec![declare(vec![titled_item("S", vec![choice(1)]), starred])],
    )
    .unwrap();
    settle(&mut native);
    let before = native.status_items();
    let stale = tag(&native, 0, 0);
    native.take_status_calls();

    stop(&mut native);
    // The stop arms the sync; the platform hears nothing inside it.
    assert_eq!(native.take_status_calls(), []);
    native.advance_clock(INTERVAL);
    assert_eq!(
        native.take_status_calls(),
        [StatusCall::Menu(0), StatusCall::Menu(1)]
    );
    for (shown, before) in native.status_items().iter().zip(&before) {
        assert_eq!(labels(&shown.menu), stopped_menu());
        assert_eq!((&shown.icon, &shown.title), (&before.icon, &before.title));
    }
    native.select_status(stale);
    native.select_status(tag(&native, 1, 3));
    settle(&mut native);
    assert_eq!(selections(native.take_events()), posted(&[]));
    assert_eq!(native.menu_effects().quit, 1);
}

#[test]
fn a_stop_after_a_rejected_batch_shows_the_stopped_menu_of_the_last_declaration() {
    let mut native = Headless::new().unwrap();
    apply(
        &mut native,
        vec![declare(vec![titled_item("S", vec![choice(1)])])],
    )
    .unwrap();
    settle(&mut native);
    native.advance_clock(INTERVAL);
    assert!(apply(&mut native, vec![Op::Destroy { id: id(999) }]).is_err());

    stop(&mut native);
    settle(&mut native);
    let shown = native.status_items();
    assert_eq!(shown[0].title.as_deref(), Some("S"));
    assert_eq!(labels(&shown[0].menu), stopped_menu());
}
