//! `dekto-runner --dev` without a window, for tests; see [`dekto_runner::headless`].
//!
//! `dekto-runner-headless [--heap-bytes <bytes>] --dev [<window flags>]`
use dekto_runner::{Command, UsageError};
use std::{
    ffi::{OsStr, OsString},
    process::ExitCode,
};

fn main() -> ExitCode {
    let mut arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let mut heap_bytes = None;
    if let [flag, bytes, ..] = arguments.as_slice()
        && flag == "--heap-bytes"
    {
        heap_bytes = parse(bytes);
        if heap_bytes.is_none() {
            eprintln!("--heap-bytes takes a number");
            return ExitCode::from(2);
        }
        arguments.drain(..2);
    }
    let arguments = match Command::parse(arguments) {
        Ok(Command::Dev(arguments)) => arguments,
        Ok(Command::Run(_) | Command::Version { .. } | Command::ModuleTypes)
        | Err(UsageError::Help) => {
            eprintln!("only --dev runs without a window");
            return ExitCode::from(2);
        }
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    match dekto_runner::headless::run(arguments, heap_bytes) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("[fatal] {error}");
            ExitCode::FAILURE
        }
    }
}

fn parse(bytes: &OsStr) -> Option<usize> {
    bytes.to_str()?.parse().ok()
}
