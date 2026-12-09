use std::collections::BTreeMap;
use std::fmt::Debug;

use super::{Recording, context, nested, number, object, text};
use crate::{
    BudgetKind, Context, EmitError, Emitter, EncodeProblem, EventName, LimitError, MAX_EVENT_BYTES,
    MAX_KEY_BYTES, MAX_NAME_BYTES, MAX_VALUE_DEPTH, NameError, PostError, SendError, Value,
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

const COUNT: EventName<u32> = EventName::new("count");
const NAMES: EventName<Vec<String>> = EventName::new("names");

#[test]
fn a_typed_event_is_encoded_and_emitted_as_its_name() {
    let (context, sink) = context();
    let emitter = context.emitter();
    emitter.send(COUNT, 7).unwrap();
    emitter
        .send(NAMES, vec!["a".to_owned(), "bc".to_owned()])
        .unwrap();
    let posted = sink.posted();
    let sent: Vec<_> = posted
        .iter()
        .map(|event| (event.module(), event.name(), event.value().clone()))
        .collect();
    assert_eq!(
        sent,
        [
            ("probe", "count", number(7.0)),
            (
                "probe",
                "names",
                Value::Array(vec![Value::String("a".into()), Value::String("bc".into())])
            ),
        ]
    );
    // Charged as `emit` charges it: 3 value bytes and 5 name bytes.
    assert_eq!(posted[1].bytes(), 3 + 5);
}

#[test]
fn a_payload_with_no_javascript_form_is_refused_before_the_sink_sees_it() {
    let (context, sink) = context();
    let emitter = context.emitter();
    let ratio = EventName::<Vec<f64>>::new("ratio");
    let error = emitter.send(ratio, vec![0.5, f64::NAN]).unwrap_err();
    let SendError::Encode(encode) = &error else {
        panic!("an encode error: {error:?}")
    };
    assert_eq!(encode.problem(), EncodeProblem::NotFinite);
    assert_eq!(
        error.to_string(),
        "event value has no JavaScript form: value[1]: the number is NaN or infinite"
    );
    let long_key = "k".repeat(MAX_KEY_BYTES + 1);
    let headers = EventName::<BTreeMap<String, u32>>::new("headers");
    let error = emitter
        .send(headers, BTreeMap::from([(long_key.clone(), 1)]))
        .unwrap_err();
    assert!(!error.to_string().contains(&long_key), "{error}");
    assert!(sink.posted().is_empty());
}

#[test]
fn what_emit_refuses_send_refuses_as_emit() {
    let (context, sink) = context();
    assert_eq!(
        context.emitter().send(EventName::<()>::new("bad-name"), ()),
        Err(SendError::Emit(EmitError::InvalidName(
            NameError::BadCharacter { index: 3 }
        )))
    );
    let huge = EventName::<String>::new("huge");
    assert_eq!(
        context
            .emitter()
            .send(huge, "x".repeat(MAX_EVENT_BYTES + 1)),
        Err(SendError::Emit(EmitError::TooLarge(
            LimitError::TooManyBytes {
                kind: BudgetKind::Event,
                limit: MAX_EVENT_BYTES,
            }
        )))
    );
    assert!(sink.posted().is_empty());
    let full = Recording::answering(Err(PostError::Full));
    let error = Emitter::new("probe", full.clone())
        .send(COUNT, 1)
        .unwrap_err();
    assert_eq!(error, SendError::Emit(EmitError::Full));
    assert_eq!(error.to_string(), EmitError::Full.to_string());
    assert_eq!(full.posted().len(), 1, "the sink decided");
}

#[test]
fn an_event_name_is_copy_whatever_its_payload_and_shows_its_name() {
    let names = NAMES;
    let again = names;
    assert_eq!((names.name(), again.name()), ("names", "names"));
    assert_eq!(format!("{NAMES:?}"), "EventName(\"names\")");
}
