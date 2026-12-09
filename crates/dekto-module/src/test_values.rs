//! Helpers the crate's test modules share: values to build, a decode, and a context whose
//! events a test can read back.

use std::sync::{Arc, Mutex, MutexGuard};

use crate::{
    Context, DecodeError, Emitter, Event, EventSink, Finite, Map, Native, Path, PostError, Value,
};

/// An object holding `members` in order. Keys are the test's own, so they may be anything.
pub(crate) fn object(members: &[(&str, Value)]) -> Value {
    let mut map = Map::with_capacity(members.len());
    for (key, value) in members {
        map.insert((*key).to_owned(), value.clone()).unwrap();
    }
    Value::Object(map)
}

pub(crate) fn number(value: f64) -> Value {
    Value::Number(Finite::new(value).unwrap())
}

pub(crate) fn string(text: &str) -> Value {
    Value::String(text.to_owned())
}

/// `value` decoded as `T` from the root of a path.
pub(crate) fn decode<T: Native>(value: Value) -> Result<T, DecodeError> {
    T::from_value(value, &mut Path::new())
}

/// A sink that keeps every event posted to it and answers with `answer`.
pub(crate) struct Recording {
    posted: Mutex<Vec<Event>>,
    answer: Result<(), PostError>,
}

impl Recording {
    pub(crate) fn answering(answer: Result<(), PostError>) -> Arc<Self> {
        Arc::new(Self {
            posted: Mutex::default(),
            answer,
        })
    }

    pub(crate) fn posted(&self) -> MutexGuard<'_, Vec<Event>> {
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
pub(crate) fn context() -> (Context, Arc<Recording>) {
    let sink = Recording::answering(Ok(()));
    (Context::new(Emitter::new("probe", sink.clone())), sink)
}
