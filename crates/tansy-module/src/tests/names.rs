use super::context;
use crate::{
    Arguments, Context, MAX_FUNCTIONS, MAX_MODULES, MAX_NAME_BYTES, Module, ModuleError, NameError,
    RegistryError, Value, check_registry, validate_name,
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
