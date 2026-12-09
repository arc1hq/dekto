use super::Ticker;
use dekto_module::{
    Arguments, Context, Emitter, Event, EventSink, Finite, Module, PostError, Typed, Value,
};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Hands every event to the test, which waits for them on a channel: the tests wait for
/// events, never for time.
struct Events(Mutex<Sender<(String, Value)>>);

impl EventSink for Events {
    fn post(&self, event: Event) -> Result<(), PostError> {
        let sender = self.0.lock().unwrap();
        sender
            .send((event.name().to_owned(), event.value().clone()))
            .map_err(|_| PostError::NoSession)
    }
}

/// Each event the ticker sent, by name and value.
type Ticks = Receiver<(String, Value)>;

/// A ticker with a short period, the context its calls get, its events, and the sink, whose
/// count of owners tells whether the ticker's thread still holds an emitter.
fn ticker() -> (Typed<Ticker>, Context, Ticks, Arc<Events>) {
    let (sender, events) = mpsc::channel();
    let sink = Arc::new(Events(Mutex::new(sender)));
    let context = Context::new(Emitter::new("ticker", sink.clone()));
    (
        Typed::new(Ticker::every(Duration::from_millis(1))),
        context,
        events,
        sink,
    )
}

fn call(ticker: &mut Typed<Ticker>, context: &Context, function: &str) -> Value {
    ticker
        .call(function, Arguments::new(Vec::new()), context)
        .unwrap()
}

fn count(value: u32) -> Value {
    Value::Number(Finite::from(value))
}

#[test]
fn start_emits_ticks_counting_from_one() {
    let (mut ticker, context, events, _sink) = ticker();
    assert_eq!(call(&mut ticker, &context, "running"), Value::Bool(false));
    assert_eq!(call(&mut ticker, &context, "start"), Value::Null);
    assert_eq!(call(&mut ticker, &context, "running"), Value::Bool(true));
    for expected in 1..=3 {
        assert_eq!(events.recv().unwrap(), ("tick".to_owned(), count(expected)));
    }
}

#[test]
fn stop_ends_the_thread_before_it_returns() {
    let (mut ticker, context, events, sink) = ticker();
    let idle = Arc::strong_count(&sink);
    call(&mut ticker, &context, "start");
    assert_eq!(Arc::strong_count(&sink), idle + 1);
    events.recv().unwrap();
    assert_eq!(call(&mut ticker, &context, "stop"), Value::Null);
    // The thread's emitter is gone, so nothing can tick after stop.
    assert_eq!(Arc::strong_count(&sink), idle);
    assert_eq!(call(&mut ticker, &context, "running"), Value::Bool(false));
    assert_eq!(call(&mut ticker, &context, "stop"), Value::Null);
}

#[test]
fn dropping_the_module_ends_the_thread() {
    let (mut ticker, context, events, sink) = ticker();
    let idle = Arc::strong_count(&sink);
    call(&mut ticker, &context, "start");
    events.recv().unwrap();
    drop(ticker);
    assert_eq!(Arc::strong_count(&sink), idle);
}

#[test]
fn a_second_start_keeps_the_one_thread() {
    let (mut ticker, context, events, sink) = ticker();
    let idle = Arc::strong_count(&sink);
    call(&mut ticker, &context, "start");
    events.recv().unwrap();
    call(&mut ticker, &context, "start");
    assert_eq!(Arc::strong_count(&sink), idle + 1);
}

#[test]
fn a_start_after_stop_counts_from_one_again() {
    let (mut ticker, context, events, _sink) = ticker();
    call(&mut ticker, &context, "start");
    events.recv().unwrap();
    call(&mut ticker, &context, "stop");
    // Ticks sent before stop returned are still in the channel; skip to the new thread's.
    while events.try_recv().is_ok() {}
    call(&mut ticker, &context, "start");
    assert_eq!(events.recv().unwrap(), ("tick".to_owned(), count(1)));
}

#[test]
fn an_unlisted_function_is_unknown() {
    let (mut ticker, context, _events, _sink) = ticker();
    let error = ticker
        .call("pause", Arguments::new(Vec::new()), &context)
        .unwrap_err();
    assert_eq!(error.code(), "unknown_function");
}
