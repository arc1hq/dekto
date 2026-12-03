//! Host interface 5 events: what a module emits reaches `__dekto.listenModules`'s listener,
//! in the session's module queue, through a fake module host and the runtime's own
//! [`ModuleEvents`].
use super::*;
use crate::module::tests::{Keeping, Listing};
use dekto_module::{EmitError, Emitter, Finite, MAX_QUEUED_EVENTS, Map, Module, Value as Native};

const ACK: &str = "__dekto.acknowledge({version:__dekto.startup.version});";

const FILES: Listing = Listing {
    name: "files",
    version: 1,
    functions: &["read"],
};

/// `read(...values)`: a call to `files.read` with `values` as its arguments.
const READ: &str = "const read = (...values) => __dekto.module({module:'files',function:'read',arguments:values});";

/// Describes a value as text that tells every kind apart: bytes, `-0` and keys included.
const SHOW: &str = "const show = (v) => v === null ? 'null'
    : typeof v === 'boolean' || typeof v === 'string' ? JSON.stringify(v)
    : typeof v === 'number' ? (Object.is(v, -0) ? '-0' : String(v))
    : v instanceof Uint8Array ? 'bytes[' + Array.from(v) + ']'
    : Array.isArray(v) ? '[' + v.map(show) + ']'
    : '{' + Object.keys(v).map((k) => JSON.stringify(k) + ':' + show(v[k])) + '}';";

/// Logs each event as `<module>.<event> <value>`.
const LOGS_EVENTS: &str =
    "__dekto.listenModules((e) => console.log(e.module + '.' + e.event + ' ' + show(e.value)));";

fn with_host(body: &str, host: Arc<dyn ModuleHost>) -> Options {
    Options {
        modules: NativeModules::new([(&FILES as &dyn Module, host)]).unwrap(),
        ..options(&format!("{ACK}{READ}{SHOW}{body}"))
    }
}

/// `body` after acknowledging, with `read` and `show` defined and a host that keeps every
/// call.
fn keeping(body: &str) -> (Options, Arc<Keeping>) {
    let host = Arc::new(Keeping::default());
    (with_host(body, host.clone()), host)
}

/// Module `files`'s emitter into `running`'s session.
fn emitter(running: &Running) -> Emitter {
    Emitter::new("files", Arc::new(running.handle.module_events()))
}

fn number(value: f64) -> Native {
    Native::Number(Finite::new(value).unwrap())
}

/// Every output the runtime sent by the time it is quiescent again.
fn quiescent(running: &Running) -> Vec<Output> {
    running.handle.collected_heap().unwrap().recv().unwrap();
    running.outputs.try_iter().collect()
}

#[test]
fn an_event_reaches_the_listener_as_own_data_with_every_kind_of_value() {
    let (options, _) = keeping(
        r"
        const setter = {set() { console.log('setter'); }, configurable: true};
        Object.defineProperty(Object.prototype, 'value', setter);
        __dekto.listenModules((e) => {
            delete Object.prototype.value;
            console.log(Object.keys(e).join(), e.module, e.event,
                Object.getPrototypeOf(e) === Object.prototype);
            console.log(show(e.value), Object.hasOwn(e.value[6], '__proto__'));
        });
        ",
    );
    let mut running = Running::start(options);
    let mut members = Map::new();
    members
        .insert("text".into(), Native::String("é😀".into()))
        .unwrap();
    members.insert("__proto__".into(), number(1.0)).unwrap();
    let value = Native::Array(vec![
        Native::Null,
        Native::Bool(true),
        number(-0.0),
        number(1.5),
        Native::Bytes(vec![0, 7, 255]),
        Native::Array(vec![Native::Array(vec![])]),
        Native::Object(members),
    ]);
    emitter(&running).emit("changed", value).unwrap();
    assert_eq!(
        running.settled(),
        [
            "module,event,value files changed true",
            r#"[null,true,-0,1.5,bytes[0,7,255],[[]],{"text":"é😀","__proto__":1}] true"#,
        ]
    );
    running.stop();
}

#[test]
fn an_event_without_a_listener_is_dropped_and_leaves_the_queue() {
    let (options, host) = keeping(&format!(
        "read().then(() => {{ {LOGS_EVENTS} console.log('listening'); }});"
    ));
    let mut running = Running::start(options);
    let emitter = emitter(&running);
    for _ in 0..MAX_QUEUED_EVENTS {
        emitter.emit("unheard", Native::Null).unwrap();
    }
    assert_eq!(running.settled(), Vec::<String>::new());
    // JS took every one, so the queue has room again.
    for _ in 0..MAX_QUEUED_EVENTS {
        emitter.emit("unheard", Native::Null).unwrap();
    }
    // And it takes these too, before the listener is set.
    assert_eq!(running.settled(), Vec::<String>::new());
    let call = host.0.lock().unwrap().pop().unwrap();
    call.into_parts().reply.complete(Ok(Native::Null));
    emitter.emit("heard", Native::Bool(true)).unwrap();
    assert_eq!(running.settled(), ["listening", "files.heard true"]);
    running.stop();
}

#[test]
fn listen_modules_replaces_one_listener_and_a_non_function_keeps_the_previous_one() {
    let (options, _) = keeping(
        r"
        const second = (e) => console.log('second ' + e.event);
        __dekto.listenModules((e) => {
            console.log('first ' + e.event);
            __dekto.listenModules(second);
        });
        for (const listener of [undefined, null, 1, 'f', {}]) {
            try { __dekto.listenModules(listener); }
            catch (error) { console.log(error instanceof TypeError, error.message); }
        }
        console.log(Object.getOwnPropertyDescriptor(__dekto, 'listenModules').writable);
        ",
    );
    let mut running = Running::start(options);
    let emitter = emitter(&running);
    emitter.emit("one", Native::Null).unwrap();
    emitter.emit("two", Native::Null).unwrap();
    let mut expected = vec!["true listenModules requires a function"; 5];
    expected.extend(["false", "first one", "second two"]);
    assert_eq!(running.settled(), expected);
    running.stop();
}

/// A host that, on the JS thread, emits `called` with the call's first argument and
/// completes the call with it: the event first when the argument is `"emit first"`,
/// otherwise the completion first.
struct Emitting(Emitter);

impl ModuleHost for Emitting {
    fn submit(&self, call: ModuleCall) -> Result<(), Busy> {
        let parts = call.into_parts();
        let first = parts.arguments.into_values().remove(0);
        if first == Native::String("emit first".into()) {
            self.0.emit("called", first.clone()).unwrap();
            parts.reply.complete(Ok(first));
        } else {
            parts.reply.complete(Ok(first.clone()));
            self.0.emit("called", first).unwrap();
        }
        Ok(())
    }
}

#[test]
fn events_and_completions_are_delivered_in_the_order_they_were_posted() {
    let inbox = transport::Inbox::new(1024);
    let events = ModuleEvents(inbox.modules.clone());
    let host = Arc::new(Emitting(Emitter::new("files", Arc::new(events))));
    let options = with_host(
        &format!(
            "{LOGS_EVENTS}
            read('emit first').then((v) => console.log('result ' + v));
            read('complete first').then((v) => console.log('result ' + v));"
        ),
        host,
    );
    let (outputs, _) = manual_inbox(options, inbox, Vec::new()).unwrap();
    assert_eq!(
        console_text(&outputs),
        [
            r#"files.called "emit first""#,
            "result emit first",
            "result complete first",
            r#"files.called "complete first""#,
        ]
    );
}

#[test]
fn a_held_session_queues_max_queued_events_and_still_takes_a_completion() {
    let host = Arc::new(Keeping::default());
    let options = with_host(
        r"
        let heard = 0;
        __dekto.listenModules((e) => { heard++; if (e.event === 'first') console.log('hold'); });
        read().then((v) => console.log('resolved ' + v + ' after ' + heard));
        ",
        host.clone(),
    );
    let (mut running, release) = Running::holding(
        options,
        |output| matches!(output, Output::Console { text, .. } if text == "hold"),
    );
    let emitter = emitter(&running);
    emitter.emit("first", Native::Null).unwrap();
    loop {
        if let Output::Console { text, .. } = running.outputs.recv().unwrap() {
            assert_eq!(text, "hold");
            break;
        }
    }
    // JS took `first` and is held inside its listener.
    for _ in 0..MAX_QUEUED_EVENTS {
        emitter.emit("tick", Native::Null).unwrap();
    }
    assert_eq!(emitter.emit("tick", Native::Null), Err(EmitError::Full));
    let call = host.0.lock().unwrap().pop().unwrap();
    call.into_parts().reply.complete(Ok(Native::Bool(true)));
    release.send(()).unwrap();
    assert_eq!(
        running.settled(),
        [format!("resolved true after {}", 1 + MAX_QUEUED_EVENTS)]
    );
    emitter.emit("tick", Native::Null).unwrap();
    running.stop();
}

#[test]
fn a_shutdown_refuses_later_events_as_no_session_at_once() {
    let (options, _) = keeping(LOGS_EVENTS);
    let running = Running::start(options);
    let emitter = emitter(&running);
    running.handle.shutdown();
    assert_eq!(
        emitter.emit("late", Native::Null),
        Err(EmitError::NoSession)
    );
    running.handle.join().unwrap();
    assert_eq!(
        emitter.emit("late", Native::Null),
        Err(EmitError::NoSession)
    );
}

#[test]
fn a_fatal_refuses_later_events_as_no_session_at_once() {
    let (options, _) = keeping(LOGS_EVENTS);
    let running = Running::start(options);
    let emitter = emitter(&running);
    running
        .handle
        .apply_error(ApplyError::Batch {
            reason: dekto_core::Reason::Revision,
        })
        .unwrap();
    assert_eq!(
        emitter.emit("late", Native::Null),
        Err(EmitError::NoSession)
    );
    running.stop();
}

#[test]
fn a_session_js_stopped_refuses_events_as_no_session() {
    let (options, _) = keeping(&format!(
        "{LOGS_EVENTS} __dekto.commit({{version: 0, ops: 7}});"
    ));
    let running = Running::start(options);
    let emitter = emitter(&running);
    loop {
        if let Output::Stopped(reason) = running.outputs.recv().unwrap() {
            assert!(matches!(reason, StopReason::Decode { .. }), "{reason:?}");
            break;
        }
    }
    assert_eq!(
        emitter.emit("late", Native::Null),
        Err(EmitError::NoSession)
    );
    running.stop();
}

#[test]
fn a_throwing_listener_is_reported_and_the_session_goes_on() {
    let (options, _) = keeping(
        r"
        __dekto.listenModules((e) => {
            if (e.event === 'boom') throw new Error('boom');
            console.log('after ' + e.event);
        });
        ",
    );
    let running = Running::start(options);
    let emitter = emitter(&running);
    emitter.emit("boom", Native::Null).unwrap();
    emitter.emit("next", Native::Null).unwrap();
    let outputs = quiescent(&running);
    let seen: Vec<String> = outputs
        .iter()
        .filter_map(|output| match output {
            Output::Exception {
                message, rejection, ..
            } => Some(format!("exception {message} {rejection}")),
            Output::Console { text, .. } => Some(text.clone()),
            Output::Stopped(reason) => Some(format!("stopped {reason:?}")),
            _ => None,
        })
        .collect();
    assert_eq!(seen, ["exception boom false", "after next"]);
    emitter.emit("still", Native::Null).unwrap();
    running.stop();
}
