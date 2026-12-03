//! `dekto-runner` with native modules, for tests of the whole process: an app's own runner,
//! as `dekto_runner::main` runs it.
//!
//! `DEKTO_TEST_MODULES=listed` registers `files` 1 and `clock` 7, `invalid` registers
//! `files` and a module whose name breaks the name rule, and anything else none.
use dekto_module::{Arguments, Context, Module, ModuleError, Value};
use dekto_runner::Modules;
use std::process::ExitCode;

/// A module whose one function, `echo`, returns its arguments.
struct Listed {
    name: &'static str,
    version: u32,
}

impl Module for Listed {
    fn name(&self) -> &'static str {
        self.name
    }

    fn version(&self) -> u32 {
        self.version
    }

    fn functions(&self) -> &'static [&'static str] {
        &["echo"]
    }

    fn call(
        &mut self,
        _function: &str,
        arguments: Arguments,
        _context: &Context,
    ) -> Result<Value, ModuleError> {
        Ok(Value::Array(arguments.into_values()))
    }
}

fn main() -> ExitCode {
    let files = Listed {
        name: "files",
        version: 1,
    };
    let modules = match std::env::var("DEKTO_TEST_MODULES").as_deref() {
        Ok("listed") => Modules::new().with(files).with(Listed {
            name: "clock",
            version: 7,
        }),
        Ok("invalid") => Modules::new().with(files).with(Listed {
            name: "bad name",
            version: 1,
        }),
        _ => Modules::new(),
    };
    dekto_runner::main(modules)
}
