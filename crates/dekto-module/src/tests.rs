//! Tests of the crate's public API; none needs a private item, which is the surface the
//! engine and runner crates code against.

mod arguments;
mod budget;
mod error;
mod event;
mod names;
mod value;

use std::sync::{Arc, Mutex};

use crate::{Context, Emitter, Event, EventSink, Finite, Map, PostError, Value};

/// `depth` arrays, each holding the next; `nested(0)` is `null` and `nested(1)` is `[null]`.
fn nested(depth: usize) -> Value {
    (0..depth).fold(Value::Null, |inner, _| Value::Array(vec![inner]))
}

/// A string of `bytes` ASCII bytes.
fn text(bytes: usize) -> Value {
    Value::String("x".repeat(bytes))
}

fn number(value: f64) -> Value {
    Value::Number(Finite::new(value).unwrap())
}

fn object(members: &[(&str, Value)]) -> Value {
    let mut map = Map::new();
    for (key, value) in members {
        map.insert((*key).to_owned(), value.clone()).unwrap();
    }
    Value::Object(map)
}

/// A sink that keeps every event posted to it and answers with `answer`.
struct Recording {
    posted: Mutex<Vec<Event>>,
    answer: Result<(), PostError>,
}

impl Recording {
    fn answering(answer: Result<(), PostError>) -> Arc<Self> {
        Arc::new(Self {
            posted: Mutex::default(),
            answer,
        })
    }

    fn posted(&self) -> std::sync::MutexGuard<'_, Vec<Event>> {
        self.posted.lock().unwrap()
    }
}

impl EventSink for Recording {
    fn post(&self, event: Event) -> Result<(), PostError> {
        self.posted.lock().unwrap().push(event);
        self.answer
    }
}

/// A context for module `probe` whose events a [`Recording`] sink takes and accepts.
fn context() -> (Context, Arc<Recording>) {
    let sink = Recording::answering(Ok(()));
    (Context::new(Emitter::new("probe", sink.clone())), sink)
}
