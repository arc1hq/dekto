//! The app's own runner: Dekto's runner with the app's native modules, which the app's
//! JavaScript calls through `NativeModules` from `@dekto/core`.
use dekto_module::{Context, Events, Functions, ModuleError, Typed, TypedModule};
use dekto_runner::Modules;
use std::process::ExitCode;
use std::time::Duration;

mod ticker;

/// Greets by name: `hello(name)` resolves to a greeting, and refuses a blank name with
/// the module's own error code `empty_name`. `crash()` panics on purpose: that call and
/// every later call to this module reject with `module_crashed`.
struct Greeting;

impl Greeting {
    fn hello(&mut self, _context: &Context, name: String) -> Result<String, ModuleError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ModuleError::new(
                "empty_name",
                "hello needs a name that is not blank",
            ));
        }
        Ok(format!("Hello, {name}!"))
    }

    fn crash(&mut self, _context: &Context) -> Result<(), ModuleError> {
        panic!("greeting.crash panics on purpose")
    }
}

impl TypedModule for Greeting {
    const NAME: &'static str = "greeting";
    const VERSION: u32 = 1;

    fn declare(functions: &mut Functions<Self>, _events: &mut Events) {
        functions
            .add("hello", ["name"], Self::hello)
            .add("crash", [], Self::crash);
    }
}

/// The modules this runner registers, in the order JavaScript lists them.
fn modules() -> Modules {
    Modules::new()
        .with(Typed::new(Greeting))
        .with(Typed::new(ticker::Ticker::every(Duration::from_secs(1))))
}

fn main() -> ExitCode {
    dekto_runner::main(modules())
}

#[cfg(test)]
mod tests {
    use super::{Greeting, modules};
    use dekto_module::{
        Arguments, Context, Emitter, Event, EventSink, Module, ModuleError, PostError, Typed, Value,
    };
    use std::sync::Arc;

    struct NoEvents;

    impl EventSink for NoEvents {
        fn post(&self, _event: Event) -> Result<(), PostError> {
            Err(PostError::NoSession)
        }
    }

    fn call(function: &str, arguments: Vec<Value>) -> Result<Value, ModuleError> {
        let context = Context::new(Emitter::new("greeting", Arc::new(NoEvents)));
        Typed::new(Greeting).call(function, Arguments::new(arguments), &context)
    }

    /// `json` without the whitespace between its tokens: the one line the runner prints
    /// for a file biome laid out over many.
    fn compact(json: &str) -> String {
        let mut compact = String::with_capacity(json.len());
        let mut in_string = false;
        let mut escaped = false;
        for character in json.chars() {
            if in_string {
                compact.push(character);
                if escaped {
                    escaped = false;
                } else if character == '\\' {
                    escaped = true;
                } else if character == '"' {
                    in_string = false;
                }
            } else if !character.is_ascii_whitespace() {
                in_string = character == '"';
                compact.push(character);
            }
        }
        compact
    }

    /// `module-types.json` is what `--module-types` prints for this runner, laid out by
    /// biome; the header of `src/native-modules.d.ts` states the sha256 of the printed
    /// line, which `packages/dekto-cli/src/examples.test.ts` checks against this file.
    #[test]
    fn the_module_types_are_the_committed_ones() {
        let printed = dekto_runner::module_types_json(&modules()).unwrap();
        let committed = compact(include_str!("../module-types.json"));
        assert_eq!(printed, format!("{committed}\n"));
    }

    #[test]
    fn hello_greets_the_trimmed_name() {
        let greeting = call("hello", vec![Value::String("  Ada ".to_owned())]).unwrap();
        assert_eq!(greeting, Value::String("Hello, Ada!".to_owned()));
    }

    #[test]
    fn a_blank_name_is_the_modules_own_error() {
        let error = call("hello", vec![Value::String(" \t".to_owned())]).unwrap_err();
        assert_eq!(error.code(), "empty_name");
        assert_eq!(error.message(), "hello needs a name that is not blank");
    }

    #[test]
    fn a_name_that_is_not_a_string_is_an_invalid_argument() {
        assert_eq!(
            call("hello", vec![Value::Null]),
            Err(ModuleError::invalid_argument(
                "argument 0 (name): expected a string, found null"
            ))
        );
        assert_eq!(
            call("hello", vec![]),
            Err(ModuleError::invalid_argument(
                "argument 0 (name): expected a string, but the call has 0 arguments"
            ))
        );
    }

    #[test]
    fn an_extra_argument_is_an_invalid_argument() {
        let name = Value::String("Ada".to_owned());
        assert_eq!(
            call("hello", vec![name.clone(), name]),
            Err(ModuleError::invalid_argument(
                "expected at most 1 argument, found 2"
            ))
        );
        assert_eq!(
            call("crash", vec![Value::Null]),
            Err(ModuleError::invalid_argument(
                "expected no arguments, found 1"
            ))
        );
    }

    #[test]
    fn an_unlisted_function_is_unknown() {
        assert_eq!(call("bye", vec![]).unwrap_err().code(), "unknown_function");
    }

    #[test]
    #[should_panic(expected = "greeting.crash panics on purpose")]
    fn crash_panics() {
        let _ = call("crash", vec![]);
    }
}
