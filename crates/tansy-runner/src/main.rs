//! The stock runner: Tansy's runner with no native modules.
use std::process::ExitCode;

fn main() -> ExitCode {
    tansy_runner::main(tansy_runner::Modules::new())
}
