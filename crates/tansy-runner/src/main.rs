//! Native classic-script runner command-line entry point.
fn main() -> std::process::ExitCode {
    let arguments = match tansy_runner::Arguments::parse(std::env::args_os().skip(1)) {
        Ok(arguments) => arguments,
        Err(tansy_runner::UsageError::Help) => {
            println!("{}", tansy_runner::UsageError::Syntax);
            return std::process::ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("{error}");
            return std::process::ExitCode::from(2);
        }
    };
    let started = arguments.timings.then(std::time::Instant::now);
    match tansy_runner::run(arguments, started) {
        Ok(tansy_runner::Outcome::Success) => std::process::ExitCode::SUCCESS,
        Ok(tansy_runner::Outcome::Failed) => std::process::ExitCode::FAILURE,
        Err(error) => {
            eprintln!("[fatal] {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
