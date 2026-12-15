//! A commit's range re-snaps reach the event callback through the production surface:
//! one `value_change` per subscribed slider per commit, never for an unchanged or
//! unsubscribed slider, and ahead of the focus events the same commit derives.
use super::{fixtures::*, *};
use dekto_core::{Patch, PropsPatch, SliderPatch, SliderProps, ValueChange};

const SLIDER: u64 = 65_536;

const QUIET: u64 = 65_537;

const FOCUSED: u64 = 65_538;

fn slider(node: u64, subscribed: bool) -> Op {
    let mut props = SliderProps {
        max: 10.0,
        step: 1.0,
        default_value: Some(7.0),
        value_change: subscribed,
        ..SliderProps::default()
    };
    *props.props.style = sized(100.0, 20.0);
    Op::Create {
        id: id(node),
        kind: Kind::Slider(Box::new(props)),
    }
}

fn max(node: u64, value: f64) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            slider: Some(Box::new(SliderPatch {
                max: Patch::Set(value),
                ..SliderPatch::default()
            })),
            ..PropsPatch::default()
        },
    }
}

/// Each posted event as (node, value, revision, sync) for a snapshot, or its label.
fn posted(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .map(|event| match &event.kind {
            EventKind::ValueChange(change) => format!(
                "value:{}={}@{}{}",
                event.node.get(),
                change.value(),
                change.revision(),
                if change.sync() { " sync" } else { "" }
            ),
            EventKind::Focus => format!("focus:{}", event.node.get()),
            EventKind::Blur => format!("blur:{}", event.node.get()),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn range_re_snaps_post_one_native_value_change_per_commit_before_focus_events() -> TestResult {
    let mut app = TestAppContext::single();
    let events: Rc<RefCell<Vec<Event>>> = Rc::default();
    let emitted = events.clone();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| emitted.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    let mut cx = cx.clone();
    commit(
        &mut cx,
        &entity,
        vec![
            slider(SLIDER, true),
            append(0, SLIDER),
            slider(QUIET, false),
            append(0, QUIET),
            view(
                FOCUSED,
                Props {
                    focusable: true.into(),
                    style: (sized(100.0, 40.0)).into(),
                    ..Props::default()
                },
            ),
            append(0, FOCUSED),
        ],
    )?;
    // Initialization is not a change.
    assert!(posted(&events.take()).is_empty());

    // Two range patches of one slider in one commit post its final value once, with the
    // revision of its second re-snap; the unsubscribed slider changes silently.
    commit(
        &mut cx,
        &entity,
        vec![max(SLIDER, 6.0), max(QUIET, 5.0), max(SLIDER, 5.0)],
    )?;
    let delivered = events.take();
    assert_eq!(posted(&delivered), ["value:65536=5@2"]);
    let expected = Event {
        node: id(SLIDER),
        kind: EventKind::ValueChange(ValueChange::new(5.0, 2)?),
    };
    assert_eq!(delivered, [expected]);

    // A range patch that keeps the value posts nothing, nor does a commit without one.
    commit(&mut cx, &entity, vec![max(SLIDER, 8.0)])?;
    commit(&mut cx, &entity, vec![max(QUIET, 4.0)])?;
    assert!(posted(&events.take()).is_empty());

    // The snapshot describes the batch's state, so it precedes the blur the same commit
    // causes by hiding the focused view.
    cx.simulate_keystrokes("tab tab tab");
    let focus = posted(&events.take());
    assert_eq!(focus.last().map(String::as_str), Some("focus:65538"));
    commit(
        &mut cx,
        &entity,
        vec![
            max(SLIDER, 3.0),
            Op::Patch {
                id: id(FOCUSED),
                props: PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            },
        ],
    )?;
    assert_eq!(posted(&events.take()), ["value:65536=3@3", "blur:65538"]);
    Ok(())
}
