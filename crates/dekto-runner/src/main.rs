//! The stock runner: Dekto's runner with no native modules.
use std::process::ExitCode;

fn main() -> ExitCode {
    dekto_runner::main(dekto_runner::Modules::new())
}
