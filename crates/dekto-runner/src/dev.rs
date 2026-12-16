//! `dekto-runner --dev`: a window whose sessions `dekto dev` asks for over stdin, and
//! which reports what they do on stdout, one JSON object per line.
#[cfg(feature = "test-support")]
pub mod headless;
mod input;
mod loads;
mod message;
mod output;
mod report;

use crate::{
    Config, DevArguments, Error, Host, Loader, Outcome, StorageLocation, app_name,
    modules::{ModuleVersions, Registered, STOP_WAIT},
    sessions::{exit_process, refreshable_host},
    storage::{AppStorage, STORAGE_STOP_WAIT},
};
use input::{Request, Requests};
use loads::Loads;
use message::{Message, NOTICE_LINES, REFRESH_LINES, Versions};
use output::Lines;
use std::{
    io::{BufRead, BufReader, Write},
    sync::Arc,
};

/// The version of the line protocol, which `hello` names. `dekto-cli` speaks the same one.
pub const LINE_PROTOCOL: u32 = 1;

/// Runs the app until the CLI asks it to quit, its input or output ends, or its window
/// closes, with the native modules of `registered` and the app storage of `arguments`'
/// `--app`, which every session shares. It does not return where the platform does not
/// return from its event loop; the process then exits with the outcome's status.
///
/// # Errors
/// Returns an insufficient main-thread stack, or stdio or threads the process cannot
/// have, before opening the window.
pub(crate) fn dev(arguments: DevArguments, registered: Registered) -> Result<Outcome, Error> {
    crate::stack::check()?;
    let location = storage_location(&arguments);
    let mut window = arguments.window;
    window.app_name = app_name(std::env::current_exe().ok().as_deref(), &window.title);
    let output = claim_stdout().map_err(Error::Dev)?;
    let process = Process::start(
        BufReader::new(std::io::stdin()),
        output,
        window,
        registered.versions().clone(),
        || {},
    )?;
    let mut settings = process.host.settings();
    settings.modules = std::rc::Rc::new(registered.start(STOP_WAIT).map_err(Error::Modules)?);
    settings.storage = std::rc::Rc::new(storage(&location)?);
    let outcome = process
        .host
        .wiring(settings, ends(process.lines.clone(), exit_process))
        .run();
    process.lines.finish(None);
    Ok(outcome)
}

/// Where a `--dev` process keeps the app's stored data: `storage-dev` beside the packaged
/// app's, by the process's `HOME`.
fn storage_location(arguments: &DevArguments) -> StorageLocation {
    arguments.storage(std::env::var_os("HOME").as_deref())
}

/// The app storage at `location`, which every session of the process shares, so a reload
/// keeps it.
///
/// # Errors
/// The error of a writer thread that could not start.
fn storage(location: &StorageLocation) -> Result<AppStorage, Error> {
    AppStorage::launch(location, crate::storage::stderr(), STORAGE_STOP_WAIT)
        .map_err(Error::Storage)
}

/// The runner's versions, with the native modules it registers, for a person or as JSON.
/// The JSON also states, as `launch`, what this runner reads in a packaged app's
/// `launch.json`; `hello` does not, since `dekto dev` starts the runner with flags.
///
/// # Errors
/// Returns a JSON serialization failure.
pub(crate) fn version(json: bool, modules: &ModuleVersions) -> Result<String, Error> {
    let versions = Versions::of(modules.clone());
    if json {
        Ok(serde_json::to_string(&VersionReport {
            versions,
            launch: LaunchKeys {
                window: &crate::args::LAUNCH_WINDOW_KEYS,
                menu_bar_app: true,
            },
        })?)
    } else {
        Ok(versions.to_string())
    }
}

/// `--version --json`: the versions, then `launch`.
#[derive(serde::Serialize)]
struct VersionReport {
    #[serde(flatten)]
    versions: Versions,
    launch: LaunchKeys,
}

/// The `launch.json` keys this runner reads, so `dekto package` never writes one the runner
/// would refuse at start: `window`'s by name, then `menuBarApp`, which a runner from before
/// the key does not state. That runner knows no `--menu-bar-app` either, so `dekto dev`
/// asks for the same member.
#[derive(serde::Serialize)]
struct LaunchKeys {
    window: &'static [&'static str],
    #[serde(rename = "menuBarApp")]
    menu_bar_app: bool,
}

/// The process's stdout, which nothing else in the process writes to from here on: what
/// a library prints goes to stderr.
#[cfg(unix)]
fn claim_stdout() -> std::io::Result<impl Write + Send + 'static> {
    use std::os::fd::AsFd;
    let stdout = std::io::stdout().as_fd().try_clone_to_owned()?;
    rustix::stdio::dup2_stdout(std::io::stderr())?;
    Ok(std::fs::File::from(stdout))
}

#[cfg(not(unix))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the Unix one has the same signature and can fail"
)]
fn claim_stdout() -> std::io::Result<impl Write + Send + 'static> {
    Ok(std::io::stdout())
}

/// What ends the process once its last session has ended: the last line, then `end`.
fn ends(lines: Lines, end: impl FnOnce(Outcome) + 'static) -> Box<dyn FnOnce(Outcome)> {
    Box::new(move |outcome| {
        let bye = Message::Bye {
            code: outcome.exit_code(),
        };
        lines.finish((outcome == Outcome::Success).then_some(bye));
        end(outcome);
    })
}

/// A process that has said hello and reads and writes lines on threads of its own.
struct Process {
    lines: Lines,
    host: Host,
}

impl Process {
    /// `hello` names `modules`. `asked` is called after every request to the main thread,
    /// which a platform's event loop sees by itself. Only here does a window get the
    /// `Develop` menu, so no run but `--dev` has it.
    fn start(
        input: impl BufRead + Send + 'static,
        output: impl Write + Send + 'static,
        mut window: dekto_gpui::Options,
        modules: ModuleVersions,
        asked: impl Fn() + Clone + Send + 'static,
    ) -> Result<Self, Error> {
        let lines = Lines::new();
        lines.keep(Message::Hello {
            line_protocol: LINE_PROTOCOL,
            versions: Versions::of(modules),
            refresh: REFRESH_LINES,
            notice: NOTICE_LINES,
        });
        // The session numbers, the bundles and the error screen are the CLI's, so `Reload`
        // asks it. On the main thread, which here only queues a line.
        let reloads = lines.clone();
        window.develop_menu = Some(dekto_gpui::DevelopMenu::new(move || reloads.reload()));
        let (loader, host) = refreshable_host(Config {
            window,
            development: true,
            observer: Arc::new(report::Reports::new(lines.clone())),
        });
        let loads = Arc::new(Loads::default());
        let quit = {
            let loads = loads.clone();
            let loader = loader.clone();
            let asked = asked.clone();
            move || {
                loads.close();
                loader.quit();
                asked();
            }
        };
        let writing = lines.clone();
        let unread = quit.clone();
        thread("dekto-output", move || {
            // A CLI that has gone is an orderly quit; after the last line it changes nothing.
            let _ = writing.write_to(output);
            unread();
        })?;
        let loading = lines.clone();
        let served = loads.clone();
        let asking = loader.clone();
        thread("dekto-load", move || {
            served.serve(
                &loading,
                |load| {
                    let requested = loader.load(load);
                    asked();
                    // The superseded session, if any, is the CLI's to forget.
                    requested.map(|_| ())
                },
                |refresh| loader.serve_refresh(refresh),
            );
        })?;
        let refusing = lines.clone();
        thread("dekto-input", move || {
            receive(input, &loads, &asking, &refusing);
            quit();
        })?;
        Ok(Self { lines, host })
    }
}

/// Serves the CLI's lines until it asks to quit or they end. Opens no file they name.
fn receive(input: impl BufRead, loads: &Loads, loader: &Loader, lines: &Lines) {
    let mut requests = Requests::new(input);
    while let Some(request) = requests.next() {
        match request {
            Ok(Request::Load(load)) => loads.put(load),
            Ok(Request::Refresh(refresh)) => loads.refresh(loader.ask_refresh(refresh)),
            Ok(Request::Notice { session, notice }) => loader.show_notice(session, notice),
            Ok(Request::Quit) => return,
            Err(problem) => lines.offer(Message::diagnostic(format!(
                "an input line was ignored: {problem}"
            ))),
        }
    }
}

/// Starts a thread that ends with the process.
fn thread(name: &str, run: impl FnOnce() + Send + 'static) -> Result<(), Error> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(run)
        .map_err(Error::Dev)?;
    Ok(())
}

#[cfg(test)]
mod guard_tests;
#[cfg(test)]
mod tests;
