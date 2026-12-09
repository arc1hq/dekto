use super::context;
use crate::{
    Arguments, Context, EnumTextError, EventType, Field, FunctionType, MAX_DEFINITIONS, MAX_EVENTS,
    MAX_FUNCTIONS, MAX_MODULES, MAX_NAME_BYTES, MAX_PARAMETERS, MAX_SAFE_INTEGER, MAX_TYPE_NODES,
    MAX_VALUE_DEPTH, Module, ModuleError, ModuleTypes, NameError, Parameter, RegistryError, Type,
    TypeSet, Value, check_registry, validate_name,
};

#[test]
fn the_name_rule() {
    let longest = "a".repeat(MAX_NAME_BYTES);
    let too_long = "a".repeat(MAX_NAME_BYTES + 1);
    let cases: [(&str, Result<(), NameError>); 16] = [
        ("a", Ok(())),
        ("Z", Ok(())),
        ("files", Ok(())),
        ("readText", Ok(())),
        ("a_1_B", Ok(())),
        ("a__", Ok(())),
        (&longest, Ok(())),
        ("", Err(NameError::Empty)),
        (
            &too_long,
            Err(NameError::TooLong {
                bytes: MAX_NAME_BYTES + 1,
            }),
        ),
        ("1a", Err(NameError::BadStart)),
        ("_a", Err(NameError::BadStart)),
        ("é", Err(NameError::BadStart)),
        ("a-b", Err(NameError::BadCharacter { index: 1 })),
        ("ab c", Err(NameError::BadCharacter { index: 2 })),
        ("aé", Err(NameError::BadCharacter { index: 1 })),
        ("a\0", Err(NameError::BadCharacter { index: 1 })),
    ];
    for (name, expected) in cases {
        assert_eq!(validate_name(name), expected, "{name:?}");
    }
}

struct TestModule {
    name: &'static str,
    functions: &'static [&'static str],
}

impl Module for TestModule {
    fn name(&self) -> &'static str {
        self.name
    }

    fn version(&self) -> u32 {
        1
    }

    fn functions(&self) -> &'static [&'static str] {
        self.functions
    }

    fn call(
        &mut self,
        function: &str,
        arguments: Arguments,
        _: &Context,
    ) -> Result<Value, ModuleError> {
        match function {
            "echo" => Ok(arguments
                .into_values()
                .into_iter()
                .next()
                .unwrap_or(Value::Null)),
            _ => Err(ModuleError::unknown_function()),
        }
    }
}

const fn module(name: &'static str, functions: &'static [&'static str]) -> TestModule {
    TestModule { name, functions }
}

fn check(modules: &[TestModule]) -> Result<(), RegistryError> {
    check_registry(modules.iter().map(|module| module as &dyn Module))
}

#[test]
fn distinct_valid_modules_pass() {
    check(&[]).unwrap();
    // Names compare byte for byte, and one function name may appear in many modules.
    check(&[
        module("files", &["read", "write"]),
        module("Files", &["read"]),
        module("clock", &[]),
    ])
    .unwrap();
}

#[test]
fn a_duplicate_module_name_is_refused() {
    assert_eq!(
        check(&[
            module("files", &[]),
            module("clock", &[]),
            module("files", &[])
        ]),
        Err(RegistryError::DuplicateModule { module: "files" })
    );
}

#[test]
fn a_duplicate_function_name_is_refused() {
    assert_eq!(
        check(&[module("files", &["read", "write", "read"])]),
        Err(RegistryError::DuplicateFunction {
            module: "files",
            function: "read"
        })
    );
}

#[test]
fn invalid_module_and_function_names_are_refused() {
    assert_eq!(
        check(&[module("1files", &[])]),
        Err(RegistryError::ModuleName {
            module: "1files",
            error: NameError::BadStart
        })
    );
    assert_eq!(
        check(&[module("", &[])]),
        Err(RegistryError::ModuleName {
            module: "",
            error: NameError::Empty
        })
    );
    assert_eq!(
        check(&[module("files", &["read", "read-all"])]),
        Err(RegistryError::FunctionName {
            module: "files",
            function: "read-all",
            error: NameError::BadCharacter { index: 4 },
        })
    );
}

#[test]
fn modules_at_the_limit_and_one_past() {
    let modules: Vec<TestModule> = (0..=MAX_MODULES)
        .map(|index| module(String::leak(format!("module{index}")), &["run"]))
        .collect();
    check(&modules[..MAX_MODULES]).unwrap();
    assert_eq!(
        check(&modules),
        Err(RegistryError::TooManyModules { limit: MAX_MODULES })
    );
}

#[test]
fn functions_at_the_limit_and_one_past() {
    let names: Vec<&'static str> = (0..=MAX_FUNCTIONS)
        .map(|index| &*String::leak(format!("function{index}")))
        .collect();
    let names: &'static [&'static str] = Vec::leak(names);
    check(&[module("full", &names[..MAX_FUNCTIONS])]).unwrap();
    assert_eq!(
        check(&[module("over", names)]),
        Err(RegistryError::TooManyFunctions {
            module: "over",
            limit: MAX_FUNCTIONS
        })
    );
}

#[test]
fn registry_errors_name_the_module_and_function() {
    assert_eq!(
        RegistryError::FunctionName {
            module: "files",
            function: "read-all",
            error: NameError::BadCharacter { index: 4 },
        }
        .to_string(),
        "function name \"read-all\" of native module \"files\" is invalid: name has a character \
         other than an ASCII letter, digit or underscore at byte 4"
    );
}

#[test]
fn a_boxed_module_is_send_and_checks_and_calls_through_the_trait_object() {
    fn assert_send<T: Send + 'static>(_: &T) {}
    let mut modules: Vec<Box<dyn Module>> = vec![Box::new(module("echo", &["echo"]))];
    assert_send(&modules);
    check_registry(modules.iter().map(AsRef::as_ref)).unwrap();
    let (context, _) = context();
    let echoed = modules[0]
        .call("echo", Arguments::new(vec![Value::Bool(true)]), &context)
        .unwrap();
    assert_eq!(echoed, Value::Bool(true));
    let unknown = modules[0]
        .call("other", Arguments::default(), &context)
        .unwrap_err();
    assert_eq!(unknown.code(), "unknown_function");
    assert_eq!(modules[0].version(), 1);
}

#[test]
fn an_untyped_module_declares_no_types() {
    assert!(module("files", &["read"]).types().is_none());
}

/// A typed module whose function list is borrowed from its declarations, as a typed
/// adapter's is.
struct Declared {
    functions: Vec<&'static str>,
    types: ModuleTypes,
}

impl Module for Declared {
    fn name(&self) -> &'static str {
        "typed"
    }

    fn version(&self) -> u32 {
        1
    }

    fn functions(&self) -> &[&'static str] {
        &self.functions
    }

    fn types(&self) -> Option<&ModuleTypes> {
        Some(&self.types)
    }

    fn call(&mut self, _: &str, _: Arguments, _: &Context) -> Result<Value, ModuleError> {
        Err(ModuleError::unknown_function())
    }
}

/// A typed module that lists exactly the functions it declares.
fn declared(functions: Vec<FunctionType>, events: Vec<EventType>, types: TypeSet) -> Declared {
    Declared {
        functions: functions.iter().map(|function| function.name).collect(),
        types: ModuleTypes::new(functions, events, types),
    }
}

fn function(name: &'static str, parameters: &[(&'static str, Type)]) -> FunctionType {
    FunctionType {
        name,
        parameters: parameters
            .iter()
            .map(|(name, value_type)| Parameter {
                name,
                value_type: value_type.clone(),
            })
            .collect(),
        result: Type::Null,
    }
}

fn event(name: &'static str, payload: Type) -> EventType {
    EventType { name, payload }
}

fn field(key: &'static str, value_type: Type) -> Field {
    Field { key, value_type }
}

/// A type of exactly `nodes` nodes: `nodes - 1` arrays around a number.
fn chain(nodes: usize) -> Type {
    (1..nodes).fold(Type::Number, |inner, _| Type::Array {
        items: Box::new(inner),
    })
}

fn check_declared(module: &Declared) -> Result<(), RegistryError> {
    check_registry([module as &dyn Module])
}

/// Rust types standing for distinct records and enums; only their `TypeId`s matter.
struct First;
struct Second;

#[test]
fn a_typed_module_with_valid_declarations_passes() {
    let mut types = TypeSet::new();
    let options = types.record::<First>("Options", |types| {
        vec![
            field(
                "encoding",
                types.enumeration::<Second>("Encoding", &["utf8", "top-left", "é"]),
            ),
            field(
                "maxBytes",
                Type::Optional {
                    of: Box::new(Type::Integer { min: 0, max: 10 }),
                },
            ),
        ]
    });
    // A function, an event, a parameter, a field and a definition may share a name: each
    // kind of name has its own scope.
    let module = declared(
        vec![
            function("read", &[("path", Type::String), ("options", options)]),
            function("tick", &[("path", Type::Bytes)]),
        ],
        vec![event("tick", Type::Number), event("read", Type::Any)],
        types,
    );
    check_declared(&module).unwrap();
    let same_names = declared(
        vec![function("Options", &[("Options", Type::Null)])],
        vec![event("Options", Type::Null)],
        {
            let mut types = TypeSet::new();
            types.record::<First>("Options", |_| vec![field("Options", Type::Null)]);
            types
        },
    );
    check_declared(&same_names).unwrap();
}

#[test]
fn declared_functions_must_be_the_listed_functions_in_order() {
    let mut module = declared(
        vec![function("open", &[]), function("close", &[])],
        Vec::new(),
        TypeSet::new(),
    );
    check_declared(&module).unwrap();
    let mismatch = Err(RegistryError::FunctionTypesMismatch { module: "typed" });
    for listed in [
        vec!["close", "open"],
        vec!["open"],
        vec!["open", "close", "flush"],
        vec!["open", "flush"],
    ] {
        module.functions = listed;
        assert_eq!(check_declared(&module), mismatch, "{:?}", module.functions);
    }
}

#[test]
fn parameters_at_the_limit_and_one_past() {
    let names: Vec<&'static str> = (0..=MAX_PARAMETERS)
        .map(|index| &*String::leak(format!("parameter{index}")))
        .collect();
    let parameters: Vec<(&'static str, Type)> =
        names.iter().map(|&name| (name, Type::Null)).collect();
    check_declared(&declared(
        vec![function("full", &parameters[..MAX_PARAMETERS])],
        Vec::new(),
        TypeSet::new(),
    ))
    .unwrap();
    assert_eq!(
        check_declared(&declared(
            vec![function("full", &[]), function("over", &parameters)],
            Vec::new(),
            TypeSet::new(),
        )),
        Err(RegistryError::TooManyParameters {
            module: "typed",
            function: "over",
            limit: MAX_PARAMETERS,
        })
    );
}

#[test]
fn events_at_the_limit_and_one_past() {
    let events: Vec<EventType> = (0..=MAX_EVENTS)
        .map(|index| event(String::leak(format!("event{index}")), Type::Null))
        .collect();
    check_declared(&declared(
        Vec::new(),
        events[..MAX_EVENTS].to_vec(),
        TypeSet::new(),
    ))
    .unwrap();
    assert_eq!(
        check_declared(&declared(Vec::new(), events, TypeSet::new())),
        Err(RegistryError::TooManyEvents {
            module: "typed",
            limit: MAX_EVENTS,
        })
    );
}

/// A module of exactly `nodes` type nodes, `nodes` at least 14: each kind of node at least
/// once, then events whose payloads make up the rest, none deeper than `MAX_VALUE_DEPTH`.
fn module_of_nodes(nodes: usize) -> Declared {
    let mut types = TypeSet::new();
    let record = types.record::<First>("Options", |_| {
        vec![
            field("name", Type::String),
            field(
                "next",
                Type::Optional {
                    of: Box::new(Type::Ref { name: "Options" }),
                },
            ),
        ]
    });
    let enumeration = types.enumeration::<Second>("Mode", &["a", "b", "c"]);
    // The record: one per field and three for their types. The enum: one per text.
    let definitions = 2 + 3 + 3;
    // Two parameters, each a ref, and the result.
    let signatures = 1 + 1 + 1;
    // The map event's payload: the map and its values.
    let payloads = 2;
    let counted = definitions + signatures + payloads;
    let mut events = vec![event(
        "changed",
        Type::Map {
            values: Box::new(Type::Any),
        },
    )];
    let mut rest = nodes - counted;
    while rest > 0 {
        let length = rest.min(MAX_VALUE_DEPTH);
        events.push(event(String::leak(format!("rest{rest}")), chain(length)));
        rest -= length;
    }
    declared(
        vec![FunctionType {
            name: "run",
            parameters: vec![
                Parameter {
                    name: "options",
                    value_type: record,
                },
                Parameter {
                    name: "mode",
                    value_type: enumeration,
                },
            ],
            result: Type::Null,
        }],
        events,
        types,
    )
}

#[test]
fn type_nodes_at_the_limit_and_one_past() {
    check_declared(&module_of_nodes(MAX_TYPE_NODES)).unwrap();
    assert_eq!(
        check_declared(&module_of_nodes(MAX_TYPE_NODES + 1)),
        Err(RegistryError::TooManyTypeNodes {
            module: "typed",
            limit: MAX_TYPE_NODES,
        })
    );
    // Record fields and enum texts count by themselves, not only through their types.
    let mut types = TypeSet::new();
    types.enumeration::<First>(
        "Many",
        Vec::leak(
            (0..MAX_TYPE_NODES)
                .map(|index| &*String::leak(format!("text{index}")))
                .collect(),
        ),
    );
    assert_eq!(
        check_declared(&declared(Vec::new(), vec![event("one", Type::Null)], types)),
        Err(RegistryError::TooManyTypeNodes {
            module: "typed",
            limit: MAX_TYPE_NODES,
        })
    );
    let mut types = TypeSet::new();
    types.record::<First>("Wide", |_| {
        (0..MAX_TYPE_NODES / 2)
            .map(|index| field(String::leak(format!("field{index}")), Type::Null))
            .collect()
    });
    check_declared(&declared(Vec::new(), Vec::new(), types)).unwrap();
}

/// A typed module of `count` definitions, each an enum with no text, so they hold no type
/// node.
fn module_of_definitions(count: usize) -> Declared {
    let mut types = TypeSet::new();
    for index in 0..count {
        types.enumeration::<First>(String::leak(format!("Empty{index}")), &[]);
    }
    declared(Vec::new(), Vec::new(), types)
}

#[test]
fn definitions_at_the_limit_and_one_past() {
    check_declared(&module_of_definitions(MAX_DEFINITIONS)).unwrap();
    let error = RegistryError::TooManyDefinitions {
        module: "typed",
        limit: MAX_DEFINITIONS,
    };
    let over = Err(error);
    assert_eq!(
        check_declared(&module_of_definitions(MAX_DEFINITIONS + 1)),
        over
    );
    // Counted before the type nodes and the names, like the other counts.
    let mut types = TypeSet::new();
    for index in 0..=MAX_DEFINITIONS {
        types.record::<First>(String::leak(format!("bad name {index}")), |_| {
            vec![field("value", chain(MAX_VALUE_DEPTH + 1))]
        });
    }
    assert_eq!(
        check_declared(&declared(Vec::new(), Vec::new(), types)),
        over
    );
    assert_eq!(
        error.to_string(),
        "native module \"typed\" declares more than 1024 record and enum definitions"
    );
}

/// Four modules, each declaring `value_type` in one place: a parameter, a result, an event
/// payload and a record field, in that order. Every other place is null.
fn in_each_place(value_type: &Type) -> [Declared; 4] {
    [0, 1, 2, 3].map(|place| {
        let at = |position: usize| {
            if position == place {
                value_type.clone()
            } else {
                Type::Null
            }
        };
        let mut types = TypeSet::new();
        let record = types.record::<First>("Holder", |_| vec![field("value", at(3))]);
        declared(
            vec![FunctionType {
                name: "run",
                parameters: vec![
                    Parameter {
                        name: "value",
                        value_type: at(0),
                    },
                    Parameter {
                        name: "holder",
                        value_type: record,
                    },
                ],
                result: at(1),
            }],
            vec![event("changed", at(2))],
            types,
        )
    })
}

#[test]
fn inline_types_at_the_depth_limit_and_one_past() {
    for module in in_each_place(&chain(MAX_VALUE_DEPTH)) {
        check_declared(&module).unwrap();
    }
    let error = RegistryError::TypeTooDeep {
        module: "typed",
        limit: MAX_VALUE_DEPTH,
    };
    let too_deep = Err(error);
    for (position, module) in in_each_place(&chain(MAX_VALUE_DEPTH + 1))
        .into_iter()
        .enumerate()
    {
        assert_eq!(check_declared(&module), too_deep, "position {position}");
    }
    // Every kind of nesting counts a level, and a ref is one level however deep its
    // definition is.
    let mut types = TypeSet::new();
    let record = types.record::<First>("Deep", |_| vec![field("value", chain(MAX_VALUE_DEPTH))]);
    let nested = (2..MAX_VALUE_DEPTH).fold(record, |inner, level| match level % 3 {
        0 => Type::Array {
            items: Box::new(inner),
        },
        1 => Type::Optional {
            of: Box::new(inner),
        },
        _ => Type::Map {
            values: Box::new(inner),
        },
    });
    let wrap = |inner: Type| Type::Optional {
        of: Box::new(inner),
    };
    check_declared(&declared(
        vec![FunctionType {
            name: "run",
            parameters: Vec::new(),
            result: wrap(nested.clone()),
        }],
        Vec::new(),
        types,
    ))
    .unwrap();
    let mut types = TypeSet::new();
    types.record::<First>("Deep", |_| vec![field("value", chain(MAX_VALUE_DEPTH))]);
    let module = declared(
        vec![FunctionType {
            name: "run",
            parameters: Vec::new(),
            result: wrap(wrap(nested)),
        }],
        Vec::new(),
        types,
    );
    assert_eq!(check_declared(&module), too_deep);
    assert_eq!(
        error.to_string(),
        "native module \"typed\" declares a type nested deeper than 32 levels"
    );
}

/// `inner` inside an optional array, so a check must look past the nesting to find it.
fn nested(inner: Type) -> Type {
    Type::Optional {
        of: Box::new(Type::Array {
            items: Box::new(inner),
        }),
    }
}

#[test]
fn integer_ranges_within_the_safe_range_pass_and_others_are_refused() {
    let safe = MAX_SAFE_INTEGER;
    for (min, max) in [(-safe, safe), (0, 0), (-safe, -safe), (safe, safe), (-1, 1)] {
        for value_type in [
            Type::Integer { min, max },
            nested(Type::Integer { min, max }),
        ] {
            for module in in_each_place(&value_type) {
                check_declared(&module).unwrap();
            }
        }
    }
    for (min, max) in [
        (-safe - 1, 0),
        (0, safe + 1),
        (-safe - 1, safe + 1),
        (i64::MIN, 0),
        (0, i64::MAX),
        (i64::MIN, i64::MAX),
        (1, 0),
        (safe, -safe),
    ] {
        for value_type in [
            Type::Integer { min, max },
            nested(Type::Integer { min, max }),
        ] {
            for (place, module) in in_each_place(&value_type).into_iter().enumerate() {
                assert_eq!(
                    check_declared(&module),
                    Err(RegistryError::IntegerRange {
                        module: "typed",
                        min,
                        max
                    }),
                    "{min} to {max} in place {place}"
                );
            }
        }
    }
    assert_eq!(
        RegistryError::IntegerRange {
            module: "typed",
            min: 1,
            max: 0,
        }
        .to_string(),
        "native module \"typed\" declares integers from 1 to 0; a range must run upward within \
         -9007199254740991 to 9007199254740991"
    );
}

#[test]
fn a_ref_to_no_definition_is_refused() {
    // A record may refer to itself, and a type to a definition described after it.
    let mut types = TypeSet::new();
    let later = Type::Ref { name: "Later" };
    types.record::<First>("Node", |_| {
        vec![
            field("next", nested(Type::Ref { name: "Node" })),
            field("later", later.clone()),
        ]
    });
    types.enumeration::<Second>("Later", &["a"]);
    check_declared(&declared(
        vec![function("run", &[("later", later)])],
        Vec::new(),
        types,
    ))
    .unwrap();
    // `Holder` is the one definition each module of `in_each_place` has; names compare byte
    // for byte.
    for definition in ["Nowhere", "holder", "Holder "] {
        for value_type in [
            Type::Ref { name: definition },
            nested(Type::Ref { name: definition }),
        ] {
            for (place, module) in in_each_place(&value_type).into_iter().enumerate() {
                assert_eq!(
                    check_declared(&module),
                    Err(RegistryError::UnknownDefinition {
                        module: "typed",
                        definition,
                    }),
                    "{definition:?} in place {place}"
                );
            }
        }
    }
    for module in in_each_place(&nested(Type::Ref { name: "Holder" })) {
        check_declared(&module).unwrap();
    }
    assert_eq!(
        RegistryError::UnknownDefinition {
            module: "typed",
            definition: "Nowhere",
        }
        .to_string(),
        "native module \"typed\" refers to \"Nowhere\", which is not one of its definitions"
    );
}

#[test]
fn integer_ranges_and_refs_are_checked_after_the_counts_and_before_the_names() {
    let wide = Type::Integer { min: 1, max: 0 };
    let dangling = Type::Ref { name: "Nowhere" };
    let module = |events: Vec<EventType>| declared(Vec::new(), events, TypeSet::new());
    // The node count first: full-depth chains take the module past it.
    let mut over = vec![
        event("wide", wide.clone()),
        event("dangling", dangling.clone()),
    ];
    over.extend(
        (0..=MAX_TYPE_NODES / MAX_VALUE_DEPTH)
            .map(|index| event(String::leak(format!("deep{index}")), chain(MAX_VALUE_DEPTH))),
    );
    assert_eq!(
        check_declared(&module(over)),
        Err(RegistryError::TooManyTypeNodes {
            module: "typed",
            limit: MAX_TYPE_NODES,
        })
    );
    // Then the depth, then the integer ranges, then the refs.
    assert_eq!(
        check_declared(&module(vec![
            event("wide", wide.clone()),
            event("dangling", dangling.clone()),
            event("deep", chain(MAX_VALUE_DEPTH + 1)),
        ])),
        Err(RegistryError::TypeTooDeep {
            module: "typed",
            limit: MAX_VALUE_DEPTH,
        })
    );
    assert_eq!(
        check_declared(&module(vec![
            event("dangling", dangling.clone()),
            event("wide", wide.clone()),
        ])),
        Err(RegistryError::IntegerRange {
            module: "typed",
            min: 1,
            max: 0,
        })
    );
    // Both before any name: an invalid event name and a duplicate event.
    let unknown = Err(RegistryError::UnknownDefinition {
        module: "typed",
        definition: "Nowhere",
    });
    assert_eq!(
        check_declared(&module(vec![
            event("bad name", Type::Null),
            event("dangling", dangling.clone()),
        ])),
        unknown
    );
    assert_eq!(
        check_declared(&module(vec![
            event("twice", Type::Null),
            event("twice", wide),
        ])),
        Err(RegistryError::IntegerRange {
            module: "typed",
            min: 1,
            max: 0,
        })
    );
}

#[test]
fn an_invalid_parameter_name_is_refused() {
    assert_eq!(
        check_declared(&declared(
            vec![function(
                "read",
                &[("path", Type::String), ("max-bytes", Type::Number)]
            )],
            Vec::new(),
            TypeSet::new(),
        )),
        Err(RegistryError::ParameterName {
            module: "typed",
            function: "read",
            parameter: "max-bytes",
            error: NameError::BadCharacter { index: 3 },
        })
    );
}

#[test]
fn a_duplicate_parameter_name_is_refused() {
    assert_eq!(
        check_declared(&declared(
            vec![
                function("read", &[("path", Type::String)]),
                function("copy", &[("path", Type::String), ("path", Type::String)]),
            ],
            Vec::new(),
            TypeSet::new(),
        )),
        Err(RegistryError::DuplicateParameter {
            module: "typed",
            function: "copy",
            parameter: "path",
        })
    );
}

#[test]
fn an_invalid_event_name_is_refused() {
    assert_eq!(
        check_declared(&declared(
            Vec::new(),
            vec![event("tick", Type::Null), event("", Type::Null)],
            TypeSet::new(),
        )),
        Err(RegistryError::EventName {
            module: "typed",
            event: "",
            error: NameError::Empty,
        })
    );
}

#[test]
fn a_duplicate_event_name_is_refused() {
    assert_eq!(
        check_declared(&declared(
            Vec::new(),
            vec![event("tick", Type::Null), event("tick", Type::Number)],
            TypeSet::new(),
        )),
        Err(RegistryError::DuplicateEvent {
            module: "typed",
            event: "tick",
        })
    );
}

#[test]
fn two_types_defined_under_one_name_are_refused() {
    let mut types = TypeSet::new();
    let first = types.record::<First>("Options", |_| Vec::new());
    let second = types.enumeration::<Second>("Options", &["a"]);
    assert_eq!(
        check_declared(&declared(
            vec![function("run", &[("first", first), ("second", second)])],
            Vec::new(),
            types,
        )),
        Err(RegistryError::DefinitionClash {
            module: "typed",
            definition: "Options",
        })
    );
}

#[test]
fn an_invalid_definition_name_is_refused() {
    let mut types = TypeSet::new();
    types.record::<First>("Read_Options", |_| Vec::new());
    types.enumeration::<Second>("2Mode", &["a"]);
    assert_eq!(
        check_declared(&declared(Vec::new(), Vec::new(), types)),
        Err(RegistryError::DefinitionName {
            module: "typed",
            definition: "2Mode",
            error: NameError::BadStart,
        })
    );
}

#[test]
fn an_invalid_field_name_is_refused() {
    let too_long: &'static str = String::leak("k".repeat(MAX_NAME_BYTES + 1));
    let mut types = TypeSet::new();
    types.record::<First>("Options", |_| {
        vec![
            field(String::leak("k".repeat(MAX_NAME_BYTES)), Type::Null),
            field(too_long, Type::Null),
        ]
    });
    assert_eq!(
        check_declared(&declared(Vec::new(), Vec::new(), types)),
        Err(RegistryError::FieldName {
            module: "typed",
            definition: "Options",
            field: too_long,
            error: NameError::TooLong {
                bytes: MAX_NAME_BYTES + 1
            },
        })
    );
}

#[test]
fn a_duplicate_field_name_is_refused() {
    let mut types = TypeSet::new();
    types.record::<First>("Options", |_| {
        vec![
            field("path", Type::String),
            field("size", Type::Number),
            field("path", Type::Null),
        ]
    });
    assert_eq!(
        check_declared(&declared(Vec::new(), Vec::new(), types)),
        Err(RegistryError::DuplicateField {
            module: "typed",
            definition: "Options",
            field: "path",
        })
    );
}

fn check_enum(texts: &'static [&'static str]) -> Result<(), RegistryError> {
    let mut types = TypeSet::new();
    types.enumeration::<First>("Mode", texts);
    check_declared(&declared(Vec::new(), Vec::new(), types))
}

#[test]
fn enum_texts_at_the_length_limit_and_one_past() {
    // "é" is two bytes, so the limit falls on a character boundary either way.
    let longest: &'static str = String::leak("é".repeat(MAX_NAME_BYTES / 2));
    let too_long: &'static str = String::leak(format!("x{longest}"));
    check_enum(Vec::leak(vec![longest, "top-left", "a b", "-"])).unwrap();
    assert_eq!(
        check_enum(Vec::leak(vec!["a", too_long])),
        Err(RegistryError::EnumText {
            module: "typed",
            definition: "Mode",
            text: too_long,
            error: EnumTextError::TooLong {
                bytes: MAX_NAME_BYTES + 1
            },
        })
    );
}

#[test]
fn an_empty_enum_text_or_one_with_a_control_character_is_refused() {
    let refused = |text: &'static str, error: EnumTextError| {
        Err(RegistryError::EnumText {
            module: "typed",
            definition: "Mode",
            text,
            error,
        })
    };
    assert_eq!(check_enum(&["a", ""]), refused("", EnumTextError::Empty));
    assert_eq!(
        check_enum(&["éa\nb"]),
        refused("éa\nb", EnumTextError::ControlCharacter { index: 3 })
    );
    assert_eq!(
        check_enum(&["a\u{7f}"]),
        refused("a\u{7f}", EnumTextError::ControlCharacter { index: 1 })
    );
    assert_eq!(
        check_enum(&["\u{85}"]),
        refused("\u{85}", EnumTextError::ControlCharacter { index: 0 })
    );
}

#[test]
fn a_duplicate_enum_text_is_refused() {
    assert_eq!(
        check_enum(&["utf8", "latin1", "utf8"]),
        Err(RegistryError::DuplicateEnumText {
            module: "typed",
            definition: "Mode",
            text: "utf8",
        })
    );
}

#[test]
fn typed_registry_errors_name_where_the_problem_is() {
    assert_eq!(
        RegistryError::FieldName {
            module: "files",
            definition: "Options",
            field: "max-bytes",
            error: NameError::BadCharacter { index: 3 },
        }
        .to_string(),
        "field name \"max-bytes\" of record \"Options\" of native module \"files\" is invalid: \
         name has a character other than an ASCII letter, digit or underscore at byte 3"
    );
    assert_eq!(
        RegistryError::EnumText {
            module: "files",
            definition: "Mode",
            text: "a\nb",
            error: EnumTextError::ControlCharacter { index: 1 },
        }
        .to_string(),
        "text \"a\\nb\" of enum \"Mode\" of native module \"files\" is invalid: text has a \
         control character at byte 1"
    );
    assert_eq!(
        RegistryError::TooManyTypeNodes {
            module: "files",
            limit: MAX_TYPE_NODES,
        }
        .to_string(),
        "native module \"files\" declares more than 1024 type nodes"
    );
}

#[test]
fn a_typed_module_is_checked_after_the_modules_before_it() {
    let bad = declared(
        Vec::new(),
        vec![event("tick", Type::Null), event("tick", Type::Null)],
        TypeSet::new(),
    );
    let duplicate = module("typed", &[]);
    // The untyped module of the same name comes first, so the duplicate name is found first.
    assert_eq!(
        check_registry([&duplicate as &dyn Module, &bad]),
        Err(RegistryError::DuplicateModule { module: "typed" })
    );
    assert_eq!(
        check_registry([&module("first", &[]) as &dyn Module, &bad]),
        Err(RegistryError::DuplicateEvent {
            module: "typed",
            event: "tick",
        })
    );
}
