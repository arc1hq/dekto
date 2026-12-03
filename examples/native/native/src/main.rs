//! The app's own runner: Dekto's runner with the app's native modules, which the app's
//! JavaScript calls through `NativeModules` from `dekto`.
use dekto_module::{Arguments, Context, Module, ModuleError, Value};
use dekto_runner::Modules;
use std::process::ExitCode;
use std::time::Duration;

mod ticker;

/// Greets by name: `hello(name)` resolves to a greeting, and refuses a blank name with
/// the module's own error code `empty_name`. `crash()` panics on purpose: that call and
/// every later call to this module reject with `module_crashed`.
struct Greeting;

impl Module for Greeting {
    fn name(&self) -> &'static str {
        "greeting"
    }

    fn version(&self) -> u32 {
        1
    }

    fn functions(&self) -> &'static [&'static str] {
        &["hello", "crash"]
    }

    fn call(
        &mut self,
        function: &str,
        arguments: Arguments,
        _context: &Context,
    ) -> Result<Value, ModuleError> {
        match function {
            "hello" => {
                let name = arguments.string(0)?.trim();
                if name.is_empty() {
                    return Err(ModuleError::new(
                        "empty_name",
                        "hello needs a name that is not blank",
                    ));
                }
                Ok(Value::String(format!("Hello, {name}!")))
            }
            "crash" => panic!("greeting.crash panics on purpose"),
            _ => Err(ModuleError::unknown_function()),
        }
    }
}

fn main() -> ExitCode {
    dekto_runner::main(
        Modules::new()
            .with(Greeting)
            .with(ticker::Ticker::every(Duration::from_secs(1))),
    )
}

#[cfg(test)]
mod tests {
    use super::Greeting;
    use dekto_module::{Arguments, Context, Emitter, Event, EventSink, Module, PostError, Value};
    use std::sync::Arc;

    struct NoEvents;

    impl EventSink for NoEvents {
        fn post(&self, _event: Event) -> Result<(), PostError> {
            Err(PostError::NoSession)
        }
    }

    fn call(function: &str, arguments: Vec<Value>) -> Result<Value, dekto_module::ModuleError> {
        let context = Context::new(Emitter::new("greeting", Arc::new(NoEvents)));
        Greeting.call(function, Arguments::new(arguments), &context)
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
            call("hello", vec![Value::Null]).unwrap_err().code(),
            "invalid_argument"
        );
        assert_eq!(
            call("hello", vec![]).unwrap_err().code(),
            "invalid_argument"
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
