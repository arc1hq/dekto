use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::test_values::{context, number, object, string};
use crate::{
    Arguments, Bytes, Context, DefinitionKind, EventName, EventType, Events, Field, Functions,
    MAX_PARAMETERS, MAX_SAFE_INTEGER, Module, ModuleError, ModuleTypes, Parameter, RegistryError,
    Type, Typed, TypedModule, Value, check_registry,
};

crate::string_enum! {
    pub enum Mode { Fast = "fast", Slow = "slow" }
}

crate::record! {
    #[derive(Debug, Clone, PartialEq)]
    pub struct Options {
        pub mode: Mode,
        pub max_bytes: Option<u32> = "maxBytes",
    }
}

const TICK: EventName<u32> = EventName::new("tick");
const CHANGED: EventName<Vec<Options>> = EventName::new("changed");

/// What the test reads back from a module once [`Typed`] owns it.
#[derive(Default)]
struct Seen {
    /// How many times a handler ran.
    runs: AtomicUsize,
    /// The address of the last string argument `measure` got.
    buffer: AtomicUsize,
}

/// A typed module with one function per behaviour under test.
struct Probe {
    seen: Arc<Seen>,
}

#[expect(
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps,
    reason = "Handler fixes a handler's shape: owned arguments and a Result, which some of \
              these handlers do not need"
)]
impl Probe {
    fn ran(&self) {
        self.seen.runs.fetch_add(1, Ordering::SeqCst);
    }

    fn greet(&mut self, _: &Context, name: String) -> Result<String, ModuleError> {
        self.ran();
        Ok(format!("hello {name}"))
    }

    fn read(
        &mut self,
        _: &Context,
        path: String,
        options: Option<Options>,
    ) -> Result<Options, ModuleError> {
        self.ran();
        Ok(options.unwrap_or(Options {
            mode: Mode::Slow,
            max_bytes: u32::try_from(path.len()).ok(),
        }))
    }

    fn pad(
        &mut self,
        _: &Context,
        width: Option<u32>,
        text: String,
    ) -> Result<String, ModuleError> {
        self.ran();
        Ok(format!("{text}:{width:?}"))
    }

    fn tick(&mut self, context: &Context, count: u32) -> Result<(), ModuleError> {
        self.ran();
        context
            .emitter()
            .send(TICK, count)
            .map_err(|error| ModuleError::new("not_sent", error.to_string()))
    }

    fn fail(&mut self, _: &Context) -> Result<u32, ModuleError> {
        self.ran();
        Err(ModuleError::new("busy", "try again later"))
    }

    fn not_a_number(&mut self, _: &Context) -> Result<f64, ModuleError> {
        self.ran();
        Ok(f64::NAN)
    }

    fn past_safe(&mut self, _: &Context) -> Result<Vec<i64>, ModuleError> {
        self.ran();
        Ok(vec![1, MAX_SAFE_INTEGER + 1])
    }

    fn measure(&mut self, _: &Context, text: String) -> Result<u32, ModuleError> {
        self.ran();
        self.seen
            .buffer
            .store(text.as_ptr() as usize, Ordering::SeqCst);
        Ok(u32::try_from(text.len()).unwrap())
    }

    fn keys(&mut self, _: &Context, map: BTreeMap<String, Bytes>) -> Result<u32, ModuleError> {
        self.ran();
        Ok(u32::try_from(map.len()).unwrap())
    }
}

impl TypedModule for Probe {
    const NAME: &'static str = "probe";
    const VERSION: u32 = 3;

    fn declare(functions: &mut Functions<Self>, events: &mut Events) {
        functions
            .add("greet", ["name"], Self::greet)
            .add("read", ["path", "options"], Self::read)
            .add("pad", ["width", "text"], Self::pad)
            .add("tick", ["count"], Self::tick)
            .add("fail", [], Self::fail)
            .add("notANumber", [], Self::not_a_number)
            .add("pastSafe", [], Self::past_safe)
            .add("measure", ["text"], Self::measure)
            .add("keys", ["map"], Self::keys);
        events.add(TICK).add(CHANGED);
    }
}

/// A probe module wrapped in [`Typed`], and what its handlers record.
fn probe() -> (Typed<Probe>, Arc<Seen>) {
    let seen = Arc::new(Seen::default());
    (
        Typed::new(Probe {
            seen: Arc::clone(&seen),
        }),
        seen,
    )
}

fn runs(seen: &Seen) -> usize {
    seen.runs.load(Ordering::SeqCst)
}

fn call(module: &mut dyn Module, function: &str, values: Vec<Value>) -> Result<Value, ModuleError> {
    module.call(function, Arguments::new(values), &context().0)
}

/// The code and message of the error `function` refuses `values` with.
fn refusal(module: &mut dyn Module, function: &str, values: Vec<Value>) -> (String, String) {
    let error = call(module, function, values).unwrap_err();
    (error.code().to_owned(), error.message().to_owned())
}

fn invalid(message: &str) -> (String, String) {
    ("invalid_argument".to_owned(), message.to_owned())
}

fn types(module: &dyn Module) -> &ModuleTypes {
    module.types().unwrap()
}

#[test]
fn a_typed_module_lists_and_describes_what_it_declares() {
    let (module, _) = probe();
    assert_eq!((module.name(), module.version()), ("probe", 3));
    let names = [
        "greet",
        "read",
        "pad",
        "tick",
        "fail",
        "notANumber",
        "pastSafe",
        "measure",
        "keys",
    ];
    assert_eq!(module.functions(), names);
    let declared = types(&module);
    let declared_names: Vec<_> = declared.functions().iter().map(|f| f.name).collect();
    assert_eq!(declared_names, names);
    let read = &declared.functions()[1];
    assert_eq!(
        read.parameters,
        [
            Parameter {
                name: "path",
                value_type: Type::String
            },
            Parameter {
                name: "options",
                value_type: Type::Optional {
                    of: Box::new(Type::Ref { name: "Options" })
                }
            },
        ]
    );
    assert_eq!(read.result, Type::Ref { name: "Options" });
    assert_eq!(declared.functions()[4].parameters, []);
    assert_eq!(
        declared.events(),
        [
            EventType {
                name: "tick",
                payload: Type::Integer {
                    min: 0,
                    max: i64::from(u32::MAX)
                }
            },
            EventType {
                name: "changed",
                payload: Type::Array {
                    items: Box::new(Type::Ref { name: "Options" })
                }
            },
        ]
    );
    // Functions are described first, and their types first name the definitions.
    let definitions: Vec<_> = declared.definitions().iter().map(|d| d.name).collect();
    assert_eq!(definitions, ["Options", "Mode"]);
    assert_eq!(
        declared.definitions()[0].kind,
        DefinitionKind::Record {
            fields: vec![
                Field {
                    key: "mode",
                    value_type: Type::Ref { name: "Mode" }
                },
                Field {
                    key: "maxBytes",
                    value_type: Type::Optional {
                        of: Box::new(Type::Integer {
                            min: 0,
                            max: i64::from(u32::MAX)
                        })
                    }
                },
            ]
        }
    );
}

/// A plain module that decodes its own arguments.
struct Untyped;

impl Module for Untyped {
    fn name(&self) -> &'static str {
        "untyped"
    }

    fn version(&self) -> u32 {
        1
    }

    fn functions(&self) -> &[&'static str] {
        &["echo"]
    }

    fn call(&mut self, _: &str, arguments: Arguments, _: &Context) -> Result<Value, ModuleError> {
        Ok(string(arguments.string(0)?))
    }
}

#[test]
fn a_typed_module_registers_and_runs_next_to_an_untyped_one() {
    let (mut typed, _) = probe();
    let mut untyped = Untyped;
    assert_eq!(
        check_registry([&typed as &dyn Module, &untyped as &dyn Module]),
        Ok(())
    );
    assert!(untyped.types().is_none());
    let modules: [&mut dyn Module; 2] = [&mut untyped, &mut typed];
    assert_eq!(call(modules[0], "echo", vec![string("a")]), Ok(string("a")));
    assert_eq!(
        call(modules[1], "greet", vec![string("b")]),
        Ok(string("hello b"))
    );
    // The untyped one ignores an extra argument; the typed one refuses it.
    assert_eq!(
        call(modules[0], "echo", vec![string("a"), Value::Null]),
        Ok(string("a"))
    );
    assert_eq!(
        refusal(modules[1], "greet", vec![string("b"), Value::Null]),
        invalid("expected at most 1 argument, found 2")
    );
}

#[test]
fn a_function_the_module_does_not_declare_is_unknown_and_nothing_runs() {
    let (mut module, seen) = probe();
    assert_eq!(
        call(&mut module, "missing", vec![]),
        Err(ModuleError::unknown_function())
    );
    assert_eq!(runs(&seen), 0);
}

#[test]
fn too_many_arguments_are_refused_before_any_is_decoded() {
    let (mut module, seen) = probe();
    // The first argument would not decode either; the count is checked first.
    let cases = [
        ("fail", 1, "expected no arguments, found 1"),
        ("greet", 2, "expected at most 1 argument, found 2"),
        ("read", 3, "expected at most 2 arguments, found 3"),
    ];
    for (function, count, message) in cases {
        assert_eq!(
            refusal(&mut module, function, vec![number(0.5); count]),
            invalid(message),
            "{function}"
        );
    }
    assert_eq!(runs(&seen), 0);
}

#[test]
fn a_missing_required_argument_names_what_it_expected_and_the_count() {
    let (mut module, seen) = probe();
    assert_eq!(
        refusal(&mut module, "greet", vec![]),
        invalid("argument 0 (name): expected a string, but the call has 0 arguments")
    );
    assert_eq!(
        refusal(&mut module, "pad", vec![Value::Null]),
        invalid("argument 1 (text): expected a string, but the call has 1 argument")
    );
    assert_eq!(
        refusal(&mut module, "tick", vec![]),
        invalid(
            "argument 0 (count): expected an integer from 0 to 4294967295, but the call has 0 \
             arguments"
        )
    );
    assert_eq!(runs(&seen), 0);
}

#[test]
fn a_trailing_option_may_be_left_out_or_null_and_an_earlier_one_may_be_null() {
    let (mut module, seen) = probe();
    let derived = object(&[("mode", string("slow")), ("maxBytes", number(5.0))]);
    assert_eq!(
        call(&mut module, "read", vec![string("a.txt")]),
        Ok(derived.clone())
    );
    assert_eq!(
        call(&mut module, "read", vec![string("a.txt"), Value::Null]),
        Ok(derived)
    );
    let given = object(&[("mode", string("fast")), ("maxBytes", Value::Null)]);
    assert_eq!(
        call(
            &mut module,
            "read",
            vec![string("a.txt"), object(&[("mode", string("fast"))])]
        ),
        Ok(given)
    );
    assert_eq!(
        call(&mut module, "pad", vec![Value::Null, string("x")]),
        Ok(string("x:None"))
    );
    assert_eq!(
        call(&mut module, "pad", vec![number(4.0), string("x")]),
        Ok(string("x:Some(4)"))
    );
    assert_eq!(runs(&seen), 5);
}

#[test]
fn an_argument_that_does_not_fit_names_its_path_never_its_value_and_nothing_runs() {
    let (mut module, seen) = probe();
    let secret = "hunter2-secret";
    let options = object(&[("mode", string("fast")), ("maxBytes", string(secret))]);
    let (code, message) = refusal(&mut module, "read", vec![string("a"), options]);
    assert_eq!(
        (code.as_str(), message.as_str()),
        (
            "invalid_argument",
            "argument 1 (options).maxBytes: expected an integer from 0 to 4294967295, found a \
             string"
        )
    );
    let unknown = object(&[("mode", string(secret)), (secret, Value::Null)]);
    let (_, message) = refusal(&mut module, "read", vec![string("a"), unknown]);
    assert_eq!(
        message,
        "argument 1 (options).mode: expected one of \"fast\", \"slow\", found a string"
    );
    let extra = object(&[("mode", string("fast")), (secret, Value::Null)]);
    let (_, message) = refusal(&mut module, "read", vec![string("a"), extra]);
    assert_eq!(
        message,
        "argument 1 (options): has 1 member that is not a field of Options"
    );
    let (_, message) = refusal(
        &mut module,
        "keys",
        vec![object(&[
            (secret, Value::Bytes(vec![1])),
            ("b", string(secret)),
        ])],
    );
    assert_eq!(
        message,
        "argument 0 (map){member 1}: expected bytes, found a string"
    );
    assert_eq!(runs(&seen), 0);
}

#[test]
fn the_first_argument_that_does_not_fit_is_the_one_reported() {
    let (mut module, seen) = probe();
    assert_eq!(
        refusal(&mut module, "read", vec![Value::Bool(true), number(1.0)]),
        invalid("argument 0 (path): expected a string, found a boolean")
    );
    assert_eq!(runs(&seen), 0);
}

#[test]
fn a_string_argument_reaches_the_handler_without_a_copy() {
    let (mut module, seen) = probe();
    let text = "x".repeat(64);
    let buffer = text.as_ptr() as usize;
    assert_eq!(
        call(&mut module, "measure", vec![Value::String(text)]),
        Ok(number(64.0))
    );
    assert_eq!(seen.buffer.load(Ordering::SeqCst), buffer);
}

#[test]
fn the_handlers_own_error_is_the_calls() {
    let (mut module, seen) = probe();
    assert_eq!(
        call(&mut module, "fail", vec![]),
        Err(ModuleError::new("busy", "try again later"))
    );
    assert_eq!(runs(&seen), 1);
}

#[test]
fn a_result_with_no_javascript_form_is_invalid_result_with_its_path() {
    let (mut module, seen) = probe();
    assert_eq!(
        refusal(&mut module, "notANumber", vec![]),
        (
            "invalid_result".to_owned(),
            "the result has no JavaScript form: value: the number is NaN or infinite".to_owned()
        )
    );
    assert_eq!(
        refusal(&mut module, "pastSafe", vec![]),
        (
            "invalid_result".to_owned(),
            "the result has no JavaScript form: value[1]: the integer is outside \
             -9007199254740991 to 9007199254740991"
                .to_owned()
        )
    );
    assert_eq!(runs(&seen), 2);
}

#[test]
fn a_handler_sends_its_declared_event_through_the_calls_emitter() {
    let (mut module, _) = probe();
    let (context, sink) = context();
    module
        .call("tick", Arguments::new(vec![number(7.0)]), &context)
        .unwrap();
    let posted = sink.posted();
    let [event] = posted.as_slice() else {
        panic!("one event: {posted:?}")
    };
    assert_eq!(
        (event.module(), event.name(), event.value()),
        ("probe", "tick", &number(7.0))
    );
}

/// One function per arity, each returning its arguments in order.
struct Arity;

type Echo = Result<Vec<u32>, ModuleError>;

#[expect(
    clippy::unused_self,
    clippy::unnecessary_wraps,
    reason = "Handler fixes a handler's shape: `&mut self` and a Result, which these handlers \
              do not need"
)]
impl Arity {
    fn zero(&mut self, _: &Context) -> Echo {
        Ok(vec![])
    }

    fn one(&mut self, _: &Context, first: u32) -> Echo {
        Ok(vec![first])
    }

    fn two(&mut self, _: &Context, first: u32, second: u32) -> Echo {
        Ok(vec![first, second])
    }

    fn three(&mut self, _: &Context, first: u32, second: u32, third: u32) -> Echo {
        Ok(vec![first, second, third])
    }

    fn four(&mut self, _: &Context, first: u32, second: u32, third: u32, fourth: u32) -> Echo {
        Ok(vec![first, second, third, fourth])
    }

    fn five(
        &mut self,
        _: &Context,
        first: u32,
        second: u32,
        third: u32,
        fourth: u32,
        fifth: u32,
    ) -> Echo {
        Ok(vec![first, second, third, fourth, fifth])
    }
}

const ARITY_NAMES: [&str; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"];

impl TypedModule for Arity {
    const NAME: &'static str = "arity";
    const VERSION: u32 = 1;

    fn declare(functions: &mut Functions<Self>, _: &mut Events) {
        // Past five parameters first method would take more than seven arguments, which clippy
        // refuses; first closure with its parameter types written out is first handler too.
        functions
            .add("zero", [], Self::zero)
            .add("one", ["a"], Self::one)
            .add("two", ["a", "b"], Self::two)
            .add("three", ["a", "b", "c"], Self::three)
            .add("four", ["a", "b", "c", "d"], Self::four)
            .add("five", ["a", "b", "c", "d", "e"], Self::five)
            .add(
                "six",
                ["a", "b", "c", "d", "e", "f"],
                |_: &mut Self,
                 _: &Context,
                 first: u32,
                 second: u32,
                 third: u32,
                 fourth: u32,
                 fifth: u32,
                 sixth: u32|
                 -> Echo { Ok(vec![first, second, third, fourth, fifth, sixth]) },
            )
            .add(
                "seven",
                ["a", "b", "c", "d", "e", "f", "g"],
                |_: &mut Self,
                 _: &Context,
                 first: u32,
                 second: u32,
                 third: u32,
                 fourth: u32,
                 fifth: u32,
                 sixth: u32,
                 seventh: u32|
                 -> Echo {
                    Ok(vec![first, second, third, fourth, fifth, sixth, seventh])
                },
            )
            .add(
                "eight",
                ARITY_NAMES,
                |_: &mut Self,
                 _: &Context,
                 first: u32,
                 second: u32,
                 third: u32,
                 fourth: u32,
                 fifth: u32,
                 sixth: u32,
                 seventh: u32,
                 eighth: u32|
                 -> Echo {
                    Ok(vec![
                        first, second, third, fourth, fifth, sixth, seventh, eighth,
                    ])
                },
            )
            .add(
                "mixed",
                ARITY_NAMES,
                |_: &mut Self,
                 _: &Context,
                 first: u8,
                 second: i8,
                 third: u16,
                 fourth: i16,
                 fifth: Bytes,
                 sixth: Mode,
                 seventh: String,
                 eighth: bool|
                 -> Result<String, ModuleError> {
                    Ok(format!(
                        "{first} {second} {third} {fourth} {:?} {sixth:?} {seventh} {eighth}",
                        fifth.0
                    ))
                },
            );
    }
}

const ARITIES: [&str; 9] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight",
];

#[test]
fn every_arity_up_to_the_parameter_limit_decodes_its_arguments_in_order() {
    let mut module = Typed::new(Arity);
    assert_eq!(check_registry([&module as &dyn Module]), Ok(()));
    for (count, function) in ARITIES.into_iter().enumerate() {
        let arguments: Vec<u32> = (0..count)
            .map(|index| 10 + u32::try_from(index).unwrap())
            .collect();
        let values = arguments
            .iter()
            .map(|argument| number(f64::from(*argument)))
            .collect();
        let expected = arguments
            .iter()
            .map(|argument| number(f64::from(*argument)))
            .collect();
        assert_eq!(
            call(&mut module, function, values),
            Ok(Value::Array(expected)),
            "{function}"
        );
        let signature = &types(&module).functions()[count];
        let names: Vec<_> = signature.parameters.iter().map(|p| p.name).collect();
        assert_eq!(names, ARITY_NAMES[..count], "{function}");
    }
    // The largest arity is the registry's parameter limit.
    assert_eq!(
        types(&module).functions()[8].parameters.len(),
        MAX_PARAMETERS
    );
}

#[test]
fn every_arity_refuses_one_argument_too_many_and_its_last_argument_missing() {
    let mut module = Typed::new(Arity);
    for (count, function) in ARITIES.into_iter().enumerate() {
        let too_many = refusal(&mut module, function, vec![number(1.0); count + 1]);
        let expected = match count {
            0 => "expected no arguments, found 1".to_owned(),
            1 => "expected at most 1 argument, found 2".to_owned(),
            _ => format!("expected at most {count} arguments, found {}", count + 1),
        };
        assert_eq!(too_many, invalid(&expected), "{function}");
        if count > 0 {
            let last = count - 1;
            let noun = if last == 1 { "argument" } else { "arguments" };
            assert_eq!(
                refusal(&mut module, function, vec![number(1.0); last]),
                invalid(&format!(
                    "argument {last} ({}): expected an integer from 0 to 4294967295, but the \
                     call has {last} {noun}",
                    ARITY_NAMES[last]
                )),
                "{function}"
            );
        }
    }
}

#[test]
fn eight_parameters_of_different_types_each_decode_as_their_own_type() {
    let mut module = Typed::new(Arity);
    let arguments = vec![
        number(255.0),
        number(-128.0),
        number(65535.0),
        number(-32768.0),
        Value::Bytes(vec![1, 2]),
        string("fast"),
        string("g"),
        Value::Bool(true),
    ];
    assert_eq!(
        call(&mut module, "mixed", arguments.clone()),
        Ok(string("255 -128 65535 -32768 [1, 2] Fast g true"))
    );
    let mut wrong = arguments;
    wrong[6] = number(1.0);
    assert_eq!(
        refusal(&mut module, "mixed", wrong),
        invalid("argument 6 (g): expected a string, found a number")
    );
    let signature = &types(&module).functions()[9];
    assert_eq!(
        signature.parameters[1].value_type,
        Type::Integer {
            min: -128,
            max: 127
        }
    );
    assert_eq!(signature.parameters[4].value_type, Type::Bytes);
    assert_eq!(signature.result, Type::String);
}

mod first {
    crate::record! {
        pub struct Shared { pub size: u32 }
    }
}

mod second {
    crate::record! {
        pub struct Shared { pub name: String }
    }
}

/// A module that declares one function name twice.
struct Twice;

impl TypedModule for Twice {
    const NAME: &'static str = "twice";
    const VERSION: u32 = 1;

    fn declare(functions: &mut Functions<Self>, _: &mut Events) {
        functions
            .add(
                "take",
                ["shared"],
                |_: &mut Self, _: &Context, shared: first::Shared| -> Result<u32, ModuleError> {
                    Ok(shared.size)
                },
            )
            .add("take", [], |_: &mut Self, _: &Context| -> Echo {
                Ok(vec![])
            });
    }
}

/// A module whose function and event name two Rust types under one definition name.
struct Clashing;

impl TypedModule for Clashing {
    const NAME: &'static str = "clashing";
    const VERSION: u32 = 1;

    fn declare(functions: &mut Functions<Self>, events: &mut Events) {
        functions.add(
            "take",
            ["shared"],
            |_: &mut Self, _: &Context, shared: first::Shared| -> Result<u32, ModuleError> {
                Ok(shared.size)
            },
        );
        events.add(EventName::<second::Shared>::new("shared"));
    }
}

#[test]
fn a_name_declared_twice_reaches_the_registry_check_and_the_first_handler_keeps_it() {
    let mut twice = Typed::new(Twice);
    assert_eq!(twice.functions(), ["take", "take"]);
    assert_eq!(
        check_registry([&twice as &dyn Module]),
        Err(RegistryError::DuplicateFunction {
            module: "twice",
            function: "take"
        })
    );
    assert_eq!(
        call(&mut twice, "take", vec![object(&[("size", number(4.0))])]),
        Ok(number(4.0))
    );
}

#[test]
fn functions_and_events_describe_into_one_set_so_a_clash_between_them_is_refused() {
    let clashing = Typed::new(Clashing);
    assert_eq!(types(&clashing).clash(), Some("Shared"));
    assert_eq!(
        check_registry([&clashing as &dyn Module]),
        Err(RegistryError::DefinitionClash {
            module: "clashing",
            definition: "Shared"
        })
    );
}
