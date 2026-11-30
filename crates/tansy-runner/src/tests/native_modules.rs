//! Native modules in a whole process: modules registered through [`Modules`], their
//! workers, and bundles that call them with `__tansy.module`. Nothing waits on time: a
//! module's `wait` holds its worker until the test releases it.
use super::{
    TestResult,
    stage::{Stage, WATCHDOG},
};
use crate::{
    Modules, Outcome,
    modules::{Registered, Running, STOP_WAIT, Stopped},
};
use std::{
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};
use tansy_core::NodeId;
use tansy_module::{
    Arguments, Context, EmitError, Finite, MAX_QUEUED_CALLS, MAX_VALUE_DEPTH, Map, Module,
    ModuleError, Value,
};

/// Calls a module from JS: `call(module, function, ...arguments)`.
const CALL: &str =
    "const call=(module,fn,...args)=>__tansy.module({module,function:fn,arguments:args});";

/// Describes a value as text that tells every kind apart: bytes, `-0` and keys included.
const SHOW: &str = "const show=(v)=>v===null?'null'
    :typeof v==='boolean'||typeof v==='string'?JSON.stringify(v)
    :typeof v==='number'?(Object.is(v,-0)?'-0':String(v))
    :v instanceof Uint8Array?'bytes['+Array.from(v)+']'
    :Array.isArray(v)?'['+v.map(show)+']'
    :'{'+Object.keys(v).map((k)=>JSON.stringify(k)+':'+show(v[k]))+'}';";

/// Logs each module event as `event <module>.<event> <value as JSON>`.
const LISTEN: &str = "__tansy.listenModules((e)=>console.log('event '+e.module+'.'+e.event+' '+JSON.stringify(e.value)));";

/// A 100 × 100 pressable box, node 65,536, and a listener that runs `pressed()` on press.
const PRESS: &str = "__tansy.commit({version:__tansy.startup.version,ops:[
    {op:'create',id:65536,kind:{view:{press:true,style:{width:{points:100},height:{points:100}}}}},
    {op:'append',parent:0,child:65536}]});
    __tansy.listen({event(e){if(e.kind==='press')pressed();},fatal(){}});";

/// What the test sees of one [`Probe`].
#[derive(Default)]
struct Watched {
    /// Calls the module's `call` was entered for.
    calls: AtomicUsize,
    /// The arguments of the last `echo`.
    echoed: Mutex<Option<Vec<Value>>>,
    /// The name of the thread the last `echo` ran on.
    thread: Mutex<Option<String>>,
    /// Whether the module was dropped.
    dropped: AtomicBool,
}

/// An event the test asks a [`Probe`]'s own thread to emit, and where its result goes.
type EmitRequest = (&'static str, mpsc::Sender<Result<(), EmitError>>);

/// A test module. `echo` returns its arguments as an array, `fail` fails with
/// `disk_full`, `crash` panics, `nest(n)` returns `null` inside `n` arrays, and `wait`
/// holds the worker until the test's [`Gate`] releases it. `emit(name, ...values)` emits
/// the event `name` with the array of its arguments during the call, and `keep` keeps its
/// emitter on a thread of the module's own, which emits what the test's [`Gate::emit`]
/// asks for, after the call has returned.
struct Probe {
    name: &'static str,
    watched: Arc<Watched>,
    entered: mpsc::Sender<()>,
    released: mpsc::Receiver<()>,
    /// Taken by the first `keep`.
    requests: Option<mpsc::Receiver<EmitRequest>>,
}

/// The test's end of a [`Probe`]'s `wait` and of its kept emitter.
struct Gate {
    entered: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
    requests: mpsc::Sender<EmitRequest>,
}

impl Gate {
    /// Waits until a `wait` call holds the worker.
    fn entered(&self) {
        self.entered
            .recv_timeout(WATCHDOG)
            .expect("the module enters its wait");
    }

    /// Lets one `wait` call return.
    fn release(&self) {
        self.release.send(()).expect("the module waits");
    }

    /// Has the module's own thread emit `event`, with the event's name as its value, from
    /// the emitter a `keep` call kept, and returns what the emit returned.
    fn emit(&self, event: &'static str) -> Result<(), EmitError> {
        let (answer, answered) = mpsc::channel();
        self.requests
            .send((event, answer))
            .expect("the module keeps its thread");
        answered
            .recv_timeout(WATCHDOG)
            .expect("a kept emitter emits once `keep` has run")
    }
}

fn module(name: &'static str) -> (Probe, Gate, Arc<Watched>) {
    let (entered, entry) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let (requests, requested) = mpsc::channel();
    let watched = Arc::new(Watched::default());
    (
        Probe {
            name,
            watched: watched.clone(),
            entered,
            released,
            requests: Some(requested),
        },
        Gate {
            entered: entry,
            release,
            requests,
        },
        watched,
    )
}

impl Module for Probe {
    fn name(&self) -> &'static str {
        self.name
    }

    fn version(&self) -> u32 {
        3
    }

    fn functions(&self) -> &'static [&'static str] {
        &["echo", "fail", "crash", "nest", "wait", "emit", "keep"]
    }

    fn call(
        &mut self,
        function: &str,
        arguments: Arguments,
        context: &Context,
    ) -> Result<Value, ModuleError> {
        self.watched.calls.fetch_add(1, Ordering::SeqCst);
        match function {
            "echo" => {
                let values = arguments.into_values();
                *self.watched.echoed.lock().unwrap() = Some(values.clone());
                *self.watched.thread.lock().unwrap() =
                    std::thread::current().name().map(str::to_owned);
                Ok(Value::Array(values))
            }
            "fail" => Err(ModuleError::new("disk_full", "no room left")),
            "crash" => panic!("the probe crashes on purpose"),
            "nest" => {
                let depth = arguments.number(0)?;
                let mut value = Value::Null;
                let mut levels = 0.0;
                while levels < depth {
                    value = Value::Array(vec![value]);
                    levels += 1.0;
                }
                Ok(value)
            }
            "wait" => {
                self.entered.send(()).unwrap();
                // A gate the test never releases still lets a broken quit end the test.
                let _ = self.released.recv_timeout(WATCHDOG);
                Ok(Value::String("waited".into()))
            }
            "emit" => {
                let name = arguments.string(0)?.to_owned();
                context
                    .emitter()
                    .emit(&name, Value::Array(arguments.into_values()))
                    .map_err(|error| ModuleError::new("emit_failed", error.to_string()))?;
                Ok(Value::String("emitted".into()))
            }
            "keep" => {
                let requests = self.requests.take().expect("one keep per probe");
                let emitter = context.emitter();
                std::thread::spawn(move || {
                    for (event, answer) in requests {
                        let _ = answer.send(emitter.emit(event, Value::String(event.into())));
                    }
                });
                Ok(Value::String("kept".into()))
            }
            _ => Err(ModuleError::unknown_function()),
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.watched.dropped.store(true, Ordering::SeqCst);
    }
}

/// The modules of `probes`, started, whose stop waits `wait`.
fn running(probes: Vec<Probe>, wait: Duration) -> Rc<Running> {
    let modules = probes.into_iter().fold(Modules::new(), Modules::with);
    let registered = Registered::check(modules).expect("a valid registry");
    Rc::new(registered.start(wait).expect("the workers start"))
}

/// A process whose sessions call `probes`.
fn process(
    probes: Vec<Probe>,
    wait: Duration,
) -> Result<(Stage, Rc<Running>), Box<dyn std::error::Error>> {
    let modules = running(probes, wait);
    Ok((Stage::open_modules(modules.clone())?, modules))
}

/// What `session` logged so far, in order.
fn logs(stage: &Stage, session: u64) -> Vec<String> {
    stage
        .of(session)
        .into_iter()
        .filter(|what| what.starts_with("log: "))
        .collect()
}

fn number(number: f64) -> Value {
    Value::Number(Finite::new(number).unwrap())
}

#[test]
fn every_kind_of_value_goes_to_a_module_and_back() -> TestResult {
    let (probe, _gate, watched) = module("probe");
    let (mut stage, _modules) = process(vec![probe], WATCHDOG)?;
    let session = stage.load(&format!(
        "{CALL}{SHOW}call('probe','echo',null,true,1.5,-0,'text \u{e9}',
            new Uint8Array([1,2,255]),[1,[2,[]]],{{a:{{b:'c'}},'':null}})
            .then((v)=>console.log('echoed '+show(v)),(e)=>console.log('refused '+e.code));"
    ));
    stage.wait(
        session,
        "log: echoed [null,true,1.5,-0,\"text \u{e9}\",bytes[1,2,255],[1,[2,[]]],{\"a\":{\"b\":\"c\"},\"\":null}]",
    );
    let mut inner = Map::new();
    inner.insert("b".into(), Value::String("c".into()))?;
    let mut object = Map::new();
    object.insert("a".into(), Value::Object(inner))?;
    object.insert(String::new(), Value::Null)?;
    let expected = vec![
        Value::Null,
        Value::Bool(true),
        number(1.5),
        number(-0.0),
        Value::String("text \u{e9}".into()),
        Value::Bytes(vec![1, 2, 255]),
        Value::Array(vec![
            number(1.0),
            Value::Array(vec![number(2.0), Value::Array(vec![])]),
        ]),
        Value::Object(object),
    ];
    let echoed = watched.echoed.lock().unwrap().take().expect("echo ran");
    assert_eq!(echoed, expected);
    let Value::Number(zero) = &echoed[3] else {
        panic!("a number")
    };
    assert!(zero.get().is_sign_negative(), "-0 keeps its sign");
    assert_eq!(watched.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        watched.thread.lock().unwrap().as_deref(),
        Some("tansy-module-probe")
    );
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_module_error_rejects_module_failed_with_its_code_and_message() -> TestResult {
    let (probe, _gate, _watched) = module("probe");
    let (mut stage, _modules) = process(vec![probe], WATCHDOG)?;
    let session = stage.load(&format!(
        "{CALL}call('probe','fail').then(()=>console.log('resolved'),
            (e)=>console.log(e.code+' '+e.reason+' '+e.message));"
    ));
    stage.wait(session, "log: module_failed disk_full no room left");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_panic_crashes_its_call_and_every_later_one_without_running_them() -> TestResult {
    let (crashing, _gate, crashed) = module("crashing");
    let (other, _other_gate, untouched) = module("other");
    let (mut stage, _modules) = process(vec![crashing, other], WATCHDOG)?;
    let session = stage.load(&format!(
        "{CALL}call('crashing','crash').then(()=>console.log('resolved'),(e)=>{{
            console.log('crash '+e.code);
            return call('crashing','echo',1).then(()=>console.log('ran'),
                (e)=>console.log('after '+e.code));
        }}).then(()=>call('other','echo',2)).then((v)=>console.log('other '+v[0]));"
    ));
    stage.wait(session, "log: other 2");
    assert_eq!(
        logs(&stage, session),
        [
            "log: crash module_crashed",
            "log: after module_crashed",
            "log: other 2"
        ]
    );
    assert_eq!(
        crashed.calls.load(Ordering::SeqCst),
        1,
        "the poisoned module ran once"
    );
    assert_eq!(untouched.calls.load(Ordering::SeqCst), 1);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_result_at_the_depth_limit_arrives_and_one_deeper_is_too_large() -> TestResult {
    let (probe, _gate, _watched) = module("probe");
    let (mut stage, _modules) = process(vec![probe], WATCHDOG)?;
    let session = stage.load(&format!(
        "{CALL}const depth=(v)=>{{let d=0;while(Array.isArray(v)){{d++;v=v[0];}}return d;}};
        call('probe','nest',{MAX_VALUE_DEPTH}).then((v)=>console.log('depth '+depth(v)))
            .then(()=>call('probe','nest',{deeper}))
            .then(()=>console.log('resolved'),(e)=>console.log('deeper '+e.code));",
        deeper = MAX_VALUE_DEPTH + 1
    ));
    stage.wait(session, "log: deeper too_large");
    assert!(
        stage
            .of(session)
            .contains(&format!("log: depth {MAX_VALUE_DEPTH}"))
    );
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_full_queue_refuses_the_next_call_busy() -> TestResult {
    let (probe, gate, watched) = module("probe");
    let (mut stage, _modules) = process(vec![probe], WATCHDOG)?;
    let session = stage.load(&format!(
        "{CALL}call('probe','wait').then((v)=>console.log('first '+v));
        let accepted=0;
        let ran=0;
        const pressed=()=>{{
            try{{
                for(let n=0;n<={MAX_QUEUED_CALLS};n++){{
                    call('probe','echo',n).then(()=>{{if(++ran===accepted)console.log('all ran');}});
                    accepted++;
                }}
            }}catch(e){{console.log('refused '+e.code+' after '+accepted);}}
        }};
        {PRESS}"
    ));
    stage.wait(session, "applied");
    // The worker holds the first call, so the queue has room for MAX_QUEUED_CALLS more.
    gate.entered();
    assert!(stage.native.click_node(NodeId::new(65_536)?));
    stage.wait(
        session,
        &format!("log: refused busy after {MAX_QUEUED_CALLS}"),
    );
    gate.release();
    stage.wait(session, "log: first waited");
    stage.wait(session, "log: all ran");
    assert_eq!(watched.calls.load(Ordering::SeqCst), 1 + MAX_QUEUED_CALLS);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn one_module_s_calls_run_one_at_a_time_and_two_modules_at_once() -> TestResult {
    let (first, first_gate, _first) = module("first");
    let (second, _second_gate, _second) = module("second");
    let (mut stage, _modules) = process(vec![first, second], WATCHDOG)?;
    let session = stage.load(&format!(
        "{CALL}call('first','wait').then((v)=>console.log('first one '+v));
        call('first','wait').then((v)=>console.log('first two '+v));
        call('second','echo','x').then((v)=>console.log('second '+v[0]));"
    ));
    first_gate.entered();
    // The other module's worker runs while this one's is held.
    stage.wait(session, "log: second x");
    assert!(
        first_gate.entered.try_recv().is_err(),
        "the second call waits for the first"
    );
    first_gate.release();
    stage.wait(session, "log: first one waited");
    first_gate.entered();
    first_gate.release();
    stage.wait(session, "log: first two waited");
    assert_eq!(
        logs(&stage, session),
        [
            "log: second x",
            "log: first one waited",
            "log: first two waited"
        ]
    );
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_replaced_session_s_reply_is_dropped_and_the_module_serves_the_next() -> TestResult {
    let (probe, gate, watched) = module("probe");
    let (mut stage, _modules) = process(vec![probe], WATCHDOG)?;
    let old = stage.load(&format!(
        "{CALL}call('probe','wait').then((v)=>console.log('old '+v),(e)=>console.log('old '+e.code));"
    ));
    gate.entered();
    let new = stage.load(&format!(
        "{CALL}call('probe','echo','new').then((v)=>console.log('new '+v[0]),
            (e)=>console.log('new '+e.code));"
    ));
    stage.wait(new, "started");
    // The old session's JS thread has ended, so its reply queue is closed.
    stage.join_replaced();
    gate.release();
    stage.wait(new, "log: new new");
    assert!(
        stage
            .of(old)
            .iter()
            .all(|what| !what.starts_with("log: old")),
        "{:?}",
        stage.of(old)
    );
    assert_eq!(watched.calls.load(Ordering::SeqCst), 2);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_stop_drops_queued_calls_refuses_later_ones_and_leaves_a_held_worker() -> TestResult {
    let (probe, gate, watched) = module("probe");
    let (mut stage, modules) = process(vec![probe], Duration::ZERO)?;
    let session = stage.load(&format!(
        "{CALL}call('probe','wait');
        call('probe','echo').then(()=>console.log('queued ran'),(e)=>console.log('queued '+e.code));
        const pressed=()=>{{try{{call('probe','echo');}}catch(e){{console.log('later '+e.code);}}}};
        {PRESS}"
    ));
    stage.wait(session, "applied");
    gate.entered();
    assert_eq!(
        modules.stop(),
        Some(Stopped {
            joined: 0,
            detached: 1
        })
    );
    stage.wait(session, "log: queued module_crashed");
    assert!(stage.native.click_node(NodeId::new(65_536)?));
    stage.wait(session, "log: later busy");
    assert_eq!(watched.calls.load(Ordering::SeqCst), 1);
    assert_eq!(stage.quit(), Outcome::Success);
    assert_eq!(modules.stop(), None, "a stop happens once");
    gate.release();
    Ok(())
}

#[test]
fn quit_joins_idle_workers_after_dropping_their_modules() -> TestResult {
    let (first_module, _first_gate, first) = module("first");
    let (second_module, _second_gate, second) = module("second");
    let (mut stage, modules) = process(vec![first_module, second_module], WATCHDOG)?;
    let session = stage.load(&format!(
        "{CALL}call('first','echo',1).then(()=>call('second','echo',2))
            .then(()=>console.log('both'));"
    ));
    stage.wait(session, "log: both");
    assert_eq!(stage.quit(), Outcome::Success);
    assert!(first.dropped.load(Ordering::SeqCst));
    assert!(second.dropped.load(Ordering::SeqCst));
    assert_eq!(modules.stop(), None, "the quit stopped the modules");
    Ok(())
}

#[test]
fn a_stop_waits_for_idle_workers_to_end() -> TestResult {
    let (first_module, _first_gate, first) = module("first");
    let (second_module, _second_gate, second) = module("second");
    let (mut stage, modules) = process(vec![first_module, second_module], WATCHDOG)?;
    let session = stage.load(&format!(
        "{CALL}call('first','echo',1).then(()=>call('second','echo',2))
            .then(()=>console.log('both'));"
    ));
    stage.wait(session, "log: both");
    // Each worker is told to stop only here, and has ended when the stop returns.
    assert_eq!(
        modules.stop(),
        Some(Stopped {
            joined: 2,
            detached: 0
        })
    );
    assert!(first.dropped.load(Ordering::SeqCst));
    assert!(second.dropped.load(Ordering::SeqCst));
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_module_held_in_a_call_does_not_hold_up_quit() -> TestResult {
    let (probe, gate, watched) = module("probe");
    let (mut stage, modules) = process(vec![probe], STOP_WAIT)?;
    let session = stage.load(&format!(
        "{CALL}call('probe','wait');console.log('called');"
    ));
    stage.wait(session, "log: called");
    gate.entered();
    assert_eq!(stage.quit(), Outcome::Success);
    assert!(
        !watched.dropped.load(Ordering::SeqCst),
        "the quit ended while the call still ran"
    );
    assert_eq!(modules.stop(), None, "the quit stopped the modules");
    drop(gate);
    Ok(())
}

#[test]
fn a_registry_is_checked_before_any_worker_starts() {
    let (first_module, _first_gate, first) = module("probe");
    let (second_module, _second_gate, _second) = module("probe");
    let modules = Modules::new().with(first_module).with(second_module);
    let Err(error) = Registered::check(modules) else {
        panic!("two modules named probe")
    };
    assert_eq!(error.to_string(), "two native modules are named \"probe\"");
    assert!(
        first.dropped.load(Ordering::SeqCst),
        "the modules are dropped, never run"
    );
    assert_eq!(first.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn an_event_emitted_during_a_call_arrives_before_the_call_settles() -> TestResult {
    let (probe, _gate, _watched) = module("probe");
    let (mut stage, _modules) = process(vec![probe], WATCHDOG)?;
    let session = stage.load(&format!(
        "{CALL}{LISTEN}call('probe','emit','during',1).then((v)=>console.log('result '+v))
            .then(()=>call('probe','emit','bad name'))
            .then(()=>console.log('emitted'),(e)=>console.log(e.code+' '+e.reason+': '+e.message));"
    ));
    stage.wait(session, "log: module_failed emit_failed: event name is invalid: name has a character other than an ASCII letter, digit or underscore at byte 3");
    assert_eq!(
        logs(&stage, session),
        [
            "log: event probe.during [\"during\",1]",
            "log: result emitted",
            "log: module_failed emit_failed: event name is invalid: name has a character other than an ASCII letter, digit or underscore at byte 3",
        ]
    );
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_kept_emitter_emits_from_the_module_s_own_thread_after_its_call_returned() -> TestResult {
    let (probe, gate, _watched) = module("probe");
    let (mut stage, _modules) = process(vec![probe], WATCHDOG)?;
    let session = stage.load(&format!(
        "{CALL}{LISTEN}call('probe','keep').then((v)=>console.log(v));"
    ));
    stage.wait(session, "log: kept");
    assert_eq!(gate.emit("later"), Ok(()));
    stage.wait(session, "log: event probe.later \"later\"");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn events_are_refused_no_session_before_the_first_session_and_after_quit() -> TestResult {
    let (probe, gate, _watched) = module("probe");
    let (mut stage, modules) = process(vec![probe], WATCHDOG)?;
    assert_eq!(
        modules.emitter("probe").emit("early", Value::Null),
        Err(EmitError::NoSession)
    );
    let session = stage.load(&format!(
        "{CALL}{LISTEN}call('probe','keep').then((v)=>console.log(v));"
    ));
    stage.wait(session, "log: kept");
    assert_eq!(gate.emit("running"), Ok(()));
    stage.wait(session, "log: event probe.running \"running\"");
    assert_eq!(stage.quit(), Outcome::Success);
    assert_eq!(gate.emit("late"), Err(EmitError::NoSession));
    Ok(())
}

#[test]
fn a_kept_emitter_follows_a_replacement_and_the_replaced_session_s_events_are_dropped() -> TestResult
{
    let (probe, gate, _watched) = module("probe");
    let (mut stage, _modules) = process(vec![probe], WATCHDOG)?;
    let held = stage.engines.hold_next();
    let old = stage.load(&format!(
        "{CALL}__tansy.listenModules((e)=>console.log(e.event==='hold'?'hold':'old '+e.event));
        call('probe','keep').then((v)=>console.log(v));"
    ));
    stage.wait(old, "log: kept");
    assert_eq!(gate.emit("hold"), Ok(()));
    // The old session's JS is held inside its listener, so this one waits in its queue.
    held.wait();
    assert_eq!(gate.emit("stale"), Ok(()));
    let new = stage.load(&format!("{CALL}{LISTEN}console.log('listening');"));
    stage.wait(new, "log: listening");
    assert_eq!(gate.emit("fresh"), Ok(()));
    stage.wait(new, "log: event probe.fresh \"fresh\"");
    held.release();
    stage.join_replaced();
    assert_eq!(
        logs(&stage, new),
        ["log: listening", "log: event probe.fresh \"fresh\""]
    );
    assert_eq!(logs(&stage, old), ["log: kept"]);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_kept_emitter_stays_with_the_running_session_when_the_window_refuses_a_replacement()
-> TestResult {
    let (probe, gate, _watched) = module("probe");
    let (mut stage, _modules) = process(vec![probe], WATCHDOG)?;
    let running = stage.load(&format!(
        "{CALL}{LISTEN}call('probe','keep').then((v)=>console.log(v));"
    ));
    stage.wait(running, "log: kept");
    stage.native.set_scale(0.0);
    let refused = stage.load(&format!("{CALL}{LISTEN}"));
    let reports = stage.of(refused);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].starts_with("refused: "), "{reports:?}");
    stage.native.set_scale(2.0);
    assert_eq!(gate.emit("after"), Ok(()));
    stage.wait(running, "log: event probe.after \"after\"");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
#[test]
fn a_kept_emitter_reaches_the_session_a_rejected_trial_rolls_back_to() {
    use super::{
        stage::{HELLO, Single, Watch},
        uncaught::MOUNT,
        updates::Launcher,
    };
    let (probe, gate, _watched) = module("probe");
    let modules = running(vec![probe], WATCHDOG);
    let launcher = Launcher::new();
    launcher.commit_source(
        4,
        &format!("{HELLO}{CALL}{LISTEN}console.log('package 4');{MOUNT}"),
    );
    // The trial keeps the emitter, then throws as it starts, so the judge rolls it back.
    launcher.install(
        5,
        &format!("{HELLO}{CALL}call('probe','keep');throw Error('bad update')"),
    );
    let watch = Watch::new();
    let launch = launcher.launch_to(watch.recorder.clone()).unwrap();
    let mut single = Single::launched_with_modules(launch, modules).unwrap();
    watch.wait(&mut single.native, "log: package 4");
    assert_eq!(gate.emit("after"), Ok(()));
    watch.wait(&mut single.native, "log: event probe.after \"after\"");
    assert_eq!(single.close(), Outcome::Success);
}
