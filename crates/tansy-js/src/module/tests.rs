//! The registry, the reply endpoint and the lane, without an engine.
use super::*;
use std::sync::mpsc;
use tansy_module::{MAX_RESULT_BYTES, NameError};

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

    fn call(&mut self, _: &str, _: Arguments) -> Result<Value, ModuleError> {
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
    NativeModules::new(
        modules.iter().map(|module| module as &dyn Module),
        Arc::new(Keeping::default()),
    )
}

fn connected() -> (Arc<Lane>, mpsc::Receiver<Message>) {
    let (sender, receiver) = mpsc::sync_channel(4);
    let lane = Arc::new(Lane::default());
    lane.connect(&sender);
    (lane, receiver)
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
        Some((id, Outcome::Value(Value::Bool(true)))) if id == second
    ));
    assert!(matches!(
        lane.take(),
        Some((id, Outcome::Failed(error))) if id == first && error.code() == "io"
    ));
    assert!(lane.take().is_none());
}

#[test]
fn a_reply_dropped_uncompleted_completes_as_crashed_and_a_disarmed_one_posts_nothing() {
    let (lane, _wakes) = connected();
    drop(ModuleReply::new(lane.clone(), CallId::FIRST));
    assert!(matches!(
        lane.take(),
        Some((CallId::FIRST, Outcome::Crashed))
    ));
    ModuleReply::new(lane.clone(), CallId::FIRST).crashed();
    assert!(matches!(
        lane.take(),
        Some((CallId::FIRST, Outcome::Crashed))
    ));
    ModuleReply::new(lane.clone(), CallId::FIRST).disarm();
    assert!(!lane.ready());
}

#[test]
fn a_result_over_the_result_budget_becomes_too_large_on_the_completing_thread() {
    let (lane, _wakes) = connected();
    ModuleReply::new(lane.clone(), CallId::FIRST).complete(Ok(text(MAX_RESULT_BYTES)));
    assert!(matches!(lane.take(), Some((_, Outcome::Value(_)))));
    ModuleReply::new(lane.clone(), CallId::FIRST).complete(Ok(text(MAX_RESULT_BYTES + 1)));
    assert!(matches!(lane.take(), Some((_, Outcome::TooLarge))));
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
