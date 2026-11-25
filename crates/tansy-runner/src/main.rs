//! Native classic-script runner command-line entry point.
use std::process::ExitCode;
use tansy_runner::{Command, Outcome, UsageError};

fn main() -> ExitCode {
    let command = match Command::parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(UsageError::Help) => {
            println!("{}", UsageError::Syntax);
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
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
