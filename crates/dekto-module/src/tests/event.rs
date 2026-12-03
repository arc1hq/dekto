use std::fmt::Debug;

use super::{Recording, context, nested, object, text};
use crate::{
    BudgetKind, Context, EmitError, Emitter, LimitError, MAX_EVENT_BYTES, MAX_NAME_BYTES,
    MAX_VALUE_DEPTH, NameError, PostError, Value,
};

#[test]
fn an_event_reaches_the_sink_as_its_module_with_its_name_value_and_cost() {
    let (context, sink) = context();
    let value = object(&[("key", text(5)), ("list", Value::Array(vec![text(3)]))]);
    context.emitter().emit("changed", value.clone()).unwrap();
    let posted = sink.posted();
    let [event] = posted.as_slice() else {
        panic!("one event: {posted:?}")
    };
    assert_eq!(
        (event.module(), event.name(), event.value()),
        ("probe", "changed", &value)
    );
    // "key" 3 + "list" 4 + 5 + 3 value bytes, and "changed" 7 name bytes.
    assert_eq!(event.bytes(), 15 + 7);
}

#[test]
fn a_name_that_breaks_the_name_rule_is_refused_before_the_sink_sees_it() {
    let (context, sink) = context();
    let emitter = context.emitter();
    let too_long = "a".repeat(MAX_NAME_BYTES + 1);
    let cases = [
        ("", NameError::Empty),
        ("1st", NameError::BadStart),
        ("a-b", NameError::BadCharacter { index: 1 }),
        (
            too_long.as_str(),
            NameError::TooLong {
                bytes: MAX_NAME_BYTES + 1,
            },
        ),
    ];
    for (name, error) in cases {
        assert_eq!(
            emitter.emit(name, Value::Null),
            Err(EmitError::InvalidName(error)),
            "{name:?}"
        );
    }
    assert!(sink.posted().is_empty());
    let longest = "a".repeat(MAX_NAME_BYTES);
    emitter.emit(&longest, Value::Null).unwrap();
    assert_eq!(sink.posted().len(), 1);
}

#[test]
fn a_value_past_the_event_budget_is_refused_before_the_sink_sees_it() {
    let (context, sink) = context();
    let emitter = context.emitter();
    assert_eq!(
        emitter.emit("big", text(MAX_EVENT_BYTES + 1)),
        Err(EmitError::TooLarge(LimitError::TooManyBytes {
            kind: BudgetKind::Event,
            limit: MAX_EVENT_BYTES,
        }))
    );
    assert_eq!(
        emitter.emit("deep", nested(MAX_VALUE_DEPTH + 1)),
        Err(EmitError::TooLarge(LimitError::TooDeep {
            limit: MAX_VALUE_DEPTH
        }))
    );
    // The name is checked first.
    assert!(matches!(
        emitter.emit("", text(MAX_EVENT_BYTES + 1)),
        Err(EmitError::InvalidName(NameError::Empty))
    ));
    assert!(sink.posted().is_empty());
    emitter.emit("big", text(MAX_EVENT_BYTES)).unwrap();
    emitter.emit("deep", nested(MAX_VALUE_DEPTH)).unwrap();
    let posted = sink.posted();
    assert_eq!(posted.len(), 2);
    assert_eq!(posted[0].bytes(), MAX_EVENT_BYTES + 3);
    assert_eq!(posted[1].bytes(), 4);
}

#[test]
fn what_the_sink_refuses_is_full_or_no_session() {
    for (answer, error) in [
        (PostError::Full, EmitError::Full),
        (PostError::NoSession, EmitError::NoSession),
    ] {
        let sink = Recording::answering(Err(answer));
        let emitter = Emitter::new("probe", sink.clone());
        assert_eq!(emitter.emit("tick", Value::Null), Err(error));
        assert_eq!(sink.posted().len(), 1, "the sink decided");
    }
}

#[test]
fn every_clone_sends_as_the_same_module_to_the_same_sink_from_any_thread() {
    fn traits<T: Clone + Send + Sync + Debug + 'static>(_: &T) {}
    let (context, sink) = context();
    let emitter = context.emitter();
    traits(&emitter);
    traits(&context);
    let kept = emitter.clone();
    std::thread::spawn(move || kept.emit("later", Value::Bool(true)))
        .join()
        .unwrap()
        .unwrap();
    Context::new(emitter)
        .emitter()
        .emit("again", Value::Null)
        .unwrap();
    let posted = sink.posted();
    let names: Vec<_> = posted
        .iter()
        .map(|event| (event.module(), event.name()))
        .collect();
    assert_eq!(names, [("probe", "later"), ("probe", "again")]);
}

#[test]
fn debug_shows_names_and_never_a_value() {
    let (context, sink) = context();
    assert_eq!(
        format!("{:?}", context.emitter()),
        "Emitter { module: \"probe\", .. }"
    );
    context
        .emitter()
        .emit("secret", Value::String("hidden".into()))
        .unwrap();
    let shown = format!("{:?}", sink.posted()[0]);
    assert_eq!(
        shown,
        "Event { module: \"probe\", name: \"secret\", bytes: 12, .. }"
    );
}
