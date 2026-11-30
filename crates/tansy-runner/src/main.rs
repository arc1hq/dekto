//! Native classic-script runner command-line entry point.
use std::{ffi::OsString, process::ExitCode};
use tansy_runner::{Command, Outcome, UsageError};

fn main() -> ExitCode {
    let command = match command(std::env::args_os().skip(1).collect()) {
        Ok(command) => command,
        Err(code) => return code,
    };
    let result = match command {
        Command::Run(arguments) => {
            let started = arguments.timings.then(std::time::Instant::now);
            tansy_runner::run(arguments, started)
        }
        Command::Dev(window) => tansy_runner::dev(window),
        Command::Version { json } => tansy_runner::version(json).map(|version| {
            println!("{version}");
            Outcome::Success
        }),
    };
    match result {
        Ok(Outcome::Success) => ExitCode::SUCCESS,
        Ok(Outcome::Failed) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("[fatal] {error}");
            ExitCode::FAILURE
        }
    }
}

/// What to run: a packaged app's launch settings when it was started with no arguments,
/// otherwise the command line. `Err` is the status to exit with, once reported.
fn command(arguments: Vec<OsString>) -> Result<Command, ExitCode> {
    #[cfg(unix)]
    if let Some(packaged) =
        tansy_runner::Packaged::find(&arguments, std::env::current_exe().ok().as_deref())
    {
        // Only the variable: the user database's home would give a store to a process whose
        // environment names none, which the launch instead reports as unavailable.
        let home = std::env::var_os("HOME");
        return packaged
            .arguments(home.as_deref())
            .map(Command::Run)
            .map_err(|error| {
                eprintln!("[fatal] {error}");
                ExitCode::FAILURE
            });
    }
    match Command::parse(arguments) {
        Ok(command) => Ok(command),
        Err(UsageError::Help) => {
            println!("{}", UsageError::Syntax);
            Err(ExitCode::SUCCESS)
        }
        Err(error) => {
            eprintln!("{error}");
            Err(ExitCode::from(2))
        }
    }
}
