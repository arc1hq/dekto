//! The registry, the reply endpoint, the event endpoint and the lane, without an engine.
use super::*;
use crate::lane::tests::connected;
use dekto_module::{
    Context, EmitError, Emitter, FunctionType, MAX_EVENT_BYTES, MAX_RESULT_BYTES, ModuleTypes,
    NameError, Type, TypeSet,
};
use std::sync::Mutex;

/// A module that is only a listing: its calls are never run here.
pub(crate) struct Listing {
    pub(crate) name: &'static str,
    pub(crate) version: u32,
    pub(crate) functions: &'static [&'static str],
}

impl Module for Listing {
    fn name(&self) -> &'static str {
        self.name
    }

    fn version(&self) -> u32 {
        self.version
    }

    fn functions(&self) -> &'static [&'static str] {
        self.functions
    }

    fn call(&mut self, _: &str, _: Arguments, _: &Context) -> Result<Value, ModuleError> {
        Err(ModuleError::unknown_function())
    }
}

/// A host that takes every call and keeps it.
#[derive(Default)]
pub(crate) struct Keeping(pub(crate) Mutex<Vec<ModuleCall>>);

impl ModuleHost for Keeping {
    fn submit(&self, call: ModuleCall) -> Result<(), Busy> {
        self.0.lock().unwrap().push(call);
        Ok(())
    }
}

fn registry(modules: &[Listing]) -> Result<NativeModules, RegistryError> {
    NativeModules::new(modules.iter().map(|module| {
        let host: Arc<dyn ModuleHost> = Arc::new(Keeping::default());
        (module as &dyn Module, host)
    }))
}

/// The emitter of module `probe`, whose events go to `lane`.
fn emitter(lane: &Arc<Lane>) -> Emitter {
    Emitter::new("probe", Arc::new(ModuleEvents(lane.clone())))
}

fn text(bytes: usize) -> Value {
    Value::String("x".repeat(bytes))
}

#[test]
fn a_registry_check_registry_refuses_is_refused_with_its_error() {
    let twice = [
        Listing {
            name: "files",
            version: 1,
            functions: &["read"],
        },
        Listing {
            name: "files",
            version: 2,
            functions: &[],
        },
    ];
    assert_eq!(
        registry(&twice).unwrap_err(),
        RegistryError::DuplicateModule { module: "files" }
    );
    let badly_named = [Listing {
        name: "files",
        version: 1,
        functions: &["9lives"],
    }];
    assert_eq!(
        registry(&badly_named).unwrap_err(),
        RegistryError::FunctionName {
            module: "files",
            function: "9lives",
            error: NameError::BadStart,
        }
    );
}

#[test]
fn the_registry_lists_in_order_and_finds_only_registered_pairs() {
    let modules = registry(&[
        Listing {
            name: "files",
            version: 3,
            functions: &["read", "write"],
        },
        Listing {
            name: "clock",
            version: 1,
            functions: &["now"],
        },
    ])
    .unwrap();
    let listed: Vec<_> = modules.listed().collect();
    assert_eq!(
        listed,
        [
            Listed {
                name: "files",
                version: 3,
                functions: &["read", "write"],
            },
            Listed {
                name: "clock",
                version: 1,
                functions: &["now"],
            },
        ]
    );
    let found = modules.find("clock", "now").unwrap();
    assert_eq!((found.module, found.function), ("clock", "now"));
    assert!(modules.find("clock", "read").is_none());
    assert!(modules.find("Clock", "now").is_none());
    assert!(modules.find("nothing", "now").is_none());
    assert_eq!(format!("{modules:?}"), r#"{"files": 3, "clock": 1}"#);
}

/// A module whose function list, and declarations if it has any, live in the module
/// itself, so [`Module::functions`] lends them only while the module is borrowed.
struct Owning {
    functions: Vec<&'static str>,
    types: Option<ModuleTypes>,
}

impl Module for Owning {
    fn name(&self) -> &'static str {
        "owning"
    }

    fn version(&self) -> u32 {
        2
    }

    fn functions(&self) -> &[&'static str] {
        &self.functions
    }

    fn types(&self) -> Option<&ModuleTypes> {
        self.types.as_ref()
    }

    fn call(&mut self, _: &str, _: Arguments, _: &Context) -> Result<Value, ModuleError> {
        Err(ModuleError::unknown_function())
    }
}

fn register(module: &Owning) -> Result<NativeModules, RegistryError> {
    let host: Arc<dyn ModuleHost> = Arc::new(Keeping::default());
    NativeModules::new([(module as &dyn Module, host)])
}

#[test]
fn the_registry_copies_a_borrowed_function_list_and_outlives_the_module() {
    let module = Owning {
        functions: vec!["open", "close"],
        types: None,
    };
    let modules = register(&module).unwrap();
    drop(module);
    let listed: Vec<_> = modules.listed().collect();
    assert_eq!(
        listed,
        [Listed {
            name: "owning",
            version: 2,
            functions: &["open", "close"],
        }]
    );
    let found = modules.find("owning", "close").unwrap();
    assert_eq!((found.module, found.function), ("owning", "close"));
}

#[test]
fn a_typed_module_whose_declarations_check_registry_refuses_is_refused() {
    let types = |functions: &[&'static str]| {
        let declared = functions
            .iter()
            .map(|&name| FunctionType {
                name,
                parameters: Vec::new(),
                result: Type::Null,
            })
            .collect();
        Some(ModuleTypes::new(declared, Vec::new(), TypeSet::new()))
    };
    let matching = Owning {
        functions: vec!["open"],
        types: types(&["open"]),
    };
    register(&matching).unwrap();
    let mismatched = Owning {
        functions: vec!["open"],
        types: types(&["close"]),
    };
    assert_eq!(
        register(&mismatched).unwrap_err(),
        RegistryError::FunctionTypesMismatch { module: "owning" }
    );
}

#[test]
fn no_modules_list_nothing_and_find_nothing() {
    let empty = registry(&[]).unwrap();
    for modules in [NativeModules::default(), empty] {
        assert_eq!(modules.listed().count(), 0);
        assert!(modules.find("files", "read").is_none());
    }
}

#[test]
fn replies_reach_the_lane_in_completion_order_and_each_wakes() {
    let (lane, wakes) = connected();
    let first = CallId::FIRST;
    let second = first.next().unwrap();
    let first_reply = ModuleReply::new(lane.clone(), first);
    let second_reply = ModuleReply::new(lane.clone(), second);
    assert!(!lane.ready());
    second_reply.complete(Ok(Value::Bool(true)));
    first_reply.complete(Err(ModuleError::new("io", "gone")));
    assert_eq!(wakes.try_iter().count(), 2);
    assert!(matches!(
        lane.take(),
        Some(Delivery::Completion(id, Outcome::Value(Value::Bool(true)))) if id == second
    ));
    assert!(matches!(
        lane.take(),
        Some(Delivery::Completion(id, Outcome::Failed(error))) if id == first && error.code() == "io"
    ));
    assert!(lane.take().is_none());
}

#[test]
fn a_reply_dropped_uncompleted_completes_as_crashed_and_a_disarmed_one_posts_nothing() {
    let (lane, _wakes) = connected();
    drop(ModuleReply::new(lane.clone(), CallId::FIRST));
    assert!(matches!(
        lane.take(),
        Some(Delivery::Completion(CallId::FIRST, Outcome::Crashed))
    ));
    ModuleReply::new(lane.clone(), CallId::FIRST).crashed();
    assert!(matches!(
        lane.take(),
        Some(Delivery::Completion(CallId::FIRST, Outcome::Crashed))
    ));
    ModuleReply::new(lane.clone(), CallId::FIRST).disarm();
    assert!(!lane.ready());
}

#[test]
fn a_result_over_the_result_budget_becomes_too_large_on_the_completing_thread() {
    let (lane, _wakes) = connected();
    ModuleReply::new(lane.clone(), CallId::FIRST).complete(Ok(text(MAX_RESULT_BYTES)));
    assert!(matches!(
        lane.take(),
        Some(Delivery::Completion(_, Outcome::Value(_)))
    ));
    ModuleReply::new(lane.clone(), CallId::FIRST).complete(Ok(text(MAX_RESULT_BYTES + 1)));
    assert!(matches!(
        lane.take(),
        Some(Delivery::Completion(_, Outcome::TooLarge))
    ));
}

#[test]
fn a_closed_lane_drops_what_waits_and_every_later_completion() {
    let (lane, wakes) = connected();
    ModuleReply::new(lane.clone(), CallId::FIRST).complete(Ok(Value::Null));
    lane.close();
    assert!(!lane.ready());
    ModuleReply::new(lane.clone(), CallId::FIRST).complete(Ok(Value::Null));
    drop(ModuleReply::new(lane.clone(), CallId::FIRST));
    assert!(!lane.ready());
    // Only the completion before the close woke JS.
    assert_eq!(wakes.try_iter().count(), 1);
}

/// What JS would take from `lane` next: an event's name, or a completion's token.
fn next(lane: &Lane) -> Option<String> {
    match lane.take()? {
        Delivery::Event(event) => Some(event.name().to_owned()),
        Delivery::Completion(id, _) => Some(format!("call {}", id.0)),
    }
}

#[test]
fn completions_and_events_leave_in_the_order_they_were_posted_and_each_wakes() {
    let (lane, wakes) = connected();
    let emitter = emitter(&lane);
    emitter.emit("first", Value::Null).unwrap();
    ModuleReply::new(lane.clone(), CallId::FIRST).complete(Ok(Value::Null));
    emitter.emit("second", Value::Null).unwrap();
    ModuleReply::new(lane.clone(), CallId(2)).complete(Ok(Value::Null));
    assert_eq!(wakes.try_iter().count(), 4);
    let taken: Vec<_> = std::iter::from_fn(|| next(&lane)).collect();
    assert_eq!(taken, ["first", "call 1", "second", "call 2"]);
}

#[test]
fn at_most_max_queued_events_wait_and_a_full_queue_still_takes_a_completion() {
    let (lane, _wakes) = connected();
    let emitter = emitter(&lane);
    for _ in 0..MAX_QUEUED_EVENTS {
        emitter.emit("tick", Value::Null).unwrap();
    }
    assert_eq!(emitter.emit("tick", Value::Null), Err(EmitError::Full));
    ModuleReply::new(lane.clone(), CallId::FIRST).complete(Ok(Value::Null));
    // Taking one event makes room for exactly one more.
    assert_eq!(next(&lane).as_deref(), Some("tick"));
    emitter.emit("last", Value::Null).unwrap();
    assert_eq!(emitter.emit("tick", Value::Null), Err(EmitError::Full));
    let taken: Vec<_> = std::iter::from_fn(|| next(&lane)).collect();
    assert_eq!(taken.len(), MAX_QUEUED_EVENTS + 1);
    assert_eq!(taken[MAX_QUEUED_EVENTS - 1..], ["call 1", "last"]);
}

#[test]
fn the_queued_event_bytes_may_reach_their_cap_and_not_pass_it() {
    let (lane, _wakes) = connected();
    let emitter = emitter(&lane);
    // Each event costs its value's bytes plus its name's: these cost MAX_EVENT_BYTES.
    let full = || text(MAX_EVENT_BYTES - 1);
    let fitting = MAX_QUEUED_EVENT_BYTES / MAX_EVENT_BYTES;
    assert_eq!(fitting * MAX_EVENT_BYTES, MAX_QUEUED_EVENT_BYTES);
    assert!(fitting < MAX_QUEUED_EVENTS);
    for _ in 1..fitting {
        emitter.emit("e", full()).unwrap();
    }
    // One byte more than what is left.
    assert_eq!(
        emitter.emit("e", text(MAX_EVENT_BYTES)),
        Err(EmitError::Full)
    );
    emitter.emit("e", full()).unwrap();
    assert_eq!(emitter.emit("e", Value::Null), Err(EmitError::Full));
    // Taking one frees its bytes, and the refused ones were never counted.
    assert_eq!(next(&lane).as_deref(), Some("e"));
    emitter.emit("e", full()).unwrap();
    assert_eq!(emitter.emit("e", Value::Null), Err(EmitError::Full));
    // A completion is never held to the event caps.
    ModuleReply::new(lane.clone(), CallId::FIRST).complete(Ok(text(MAX_RESULT_BYTES)));
    let taken: Vec<_> = std::iter::from_fn(|| next(&lane)).collect();
    assert_eq!(taken.len(), fitting + 1);
}

#[test]
fn a_closed_lane_refuses_events_as_no_session_and_drops_those_waiting() {
    let (lane, wakes) = connected();
    let emitter = emitter(&lane);
    for _ in 0..MAX_QUEUED_EVENTS {
        emitter.emit("tick", Value::Null).unwrap();
    }
    lane.close();
    assert!(!lane.ready());
    assert_eq!(wakes.try_iter().count(), 4);
    assert_eq!(emitter.emit("tick", Value::Null), Err(EmitError::NoSession));
    assert!(lane.take().is_none());
    assert_eq!(wakes.try_iter().count(), 0);
}

#[test]
fn tokens_never_wrap() {
    assert_eq!(CallId(u64::MAX).next(), None);
    assert_eq!(CallId::FIRST.next(), Some(CallId(2)));
}

#[test]
fn a_call_s_debug_names_its_function_but_never_its_arguments() {
    let lane = Arc::new(Lane::default());
    let call = ModuleCall::new(
        "files",
        "read",
        Arguments::new(vec![Value::String("secret".into())]),
        ModuleReply::new(lane, CallId::FIRST),
    );
    let shown = format!("{call:?}");
    assert!(shown.contains(r#"module: "files""#), "{shown}");
    assert!(shown.contains(r#"function: "read""#), "{shown}");
    assert!(shown.contains("arguments: 1"), "{shown}");
    assert!(!shown.contains("secret"), "{shown}");
    let parts = call.into_parts();
    assert_eq!((parts.module, parts.function), ("files", "read"));
    assert_eq!(parts.arguments.len(), 1);
    parts.reply.disarm();
}
