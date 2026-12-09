//! The runner's command-line entry point, which an app's own runner calls with its native
//! modules.
use crate::{Command, Modules, Outcome, UsageError, dev, modules::Registered, run, version};
use std::{ffi::OsString, io::Write, process::ExitCode};

/// Runs the runner as its command line and environment ask, with `modules` registered:
/// the stock runner's `main` is `dekto_runner::main(Modules::new())`, and an app with
/// native modules calls it with its own.
///
/// The registry is checked before anything else, the command line included. An invalid one
/// is the embedder's error, not the app's: it prints `[fatal]` and the problem on stderr
/// and exits with status 1 before any window opens or any JS runs. Otherwise the status is
/// 0 for success, 1 for a failed session or a fatal error, and 2 for a usage error.
#[must_use]
pub fn main(modules: Modules) -> ExitCode {
    let registered = match Registered::check(modules) {
        Ok(registered) => registered,
        Err(error) => {
            eprintln!("[fatal] {error}");
            return ExitCode::FAILURE;
        }
    };
    let command = match command(std::env::args_os().skip(1).collect()) {
        Ok(command) => command,
        Err(code) => return code,
    };
    let result = match command {
        Command::Run(arguments) => {
            let started = arguments.timings.then(std::time::Instant::now);
            run(arguments, started, registered)
        }
        Command::Dev(arguments) => dev(arguments, registered),
        Command::Version { json } => version(json, registered.versions()).map(|version| {
            println!("{version}");
            Outcome::Success
        }),
        Command::ModuleTypes => module_types(&registered),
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

/// Prints the registry's module types, before any window or JS: a write that fails (a pipe
/// whose reader is gone, a full disk) is an error, not a panic. A stdout descriptor that is
/// closed or not open for writing fails with `EBADF`, which std's stdout takes as written,
/// so the text is lost and the status is 0.
fn module_types(registered: &Registered) -> Result<Outcome, crate::Error> {
    let text = registered
        .types_json()
        .map_err(|error| crate::Error::ModuleTypes(error.into()))?;
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
        .map_err(crate::Error::ModuleTypes)?;
    Ok(Outcome::Success)
}

/// What to run: a packaged app's launch settings when it was started with no arguments,
/// otherwise the command line. `Err` is the status to exit with, once reported.
fn command(arguments: Vec<OsString>) -> Result<Command, ExitCode> {
    #[cfg(unix)]
    if let Some(packaged) =
        crate::Packaged::find(&arguments, std::env::current_exe().ok().as_deref())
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
