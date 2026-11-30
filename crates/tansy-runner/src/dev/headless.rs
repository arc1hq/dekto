//! `--dev` on the headless renderer, with real engines and real pipes but no window: what
//! this crate's and the CLI's tests start as the runner's process.
use super::{Process, ends};
use crate::{Error, modules::ModuleVersions};
use std::{
    io::{BufReader, Write},
    rc::Rc,
    sync::mpsc,
};
use tansy_js::Output;

/// Why the headless process could not run.
#[derive(Debug, thiserror::Error)]
pub enum HeadlessError {
    /// It could not start.
    #[error(transparent)]
    Start(#[from] Error),
    /// The renderer could not.
    #[error(transparent)]
    Renderer(#[from] tansy_gpui::RunError),
}

/// Runs `--dev` without a window and without native modules, with engines of
/// `heap_bytes` if given. The
/// renderer's clock stands still. Prints `loaded` whenever a script has completed, whether
/// or not anyone reads the process's lines.
///
/// # Errors
/// Returns what keeps the process from starting; otherwise the process exits.
pub fn run(window: tansy_gpui::Options, heap_bytes: Option<usize>) -> Result<(), HeadlessError> {
    crate::stack::check().map_err(Error::from)?;
    // One slot: a full one already makes the main thread look again.
    let (nudge, nudged) = mpsc::sync_channel(1);
    let wake = move || {
        let _ = nudge.try_send(());
    };
    let output = super::claim_stdout().map_err(Error::Dev)?;
    let input = BufReader::new(std::io::stdin());
    let Process { lines, host } = Process::start(
        input,
        output,
        window,
        ModuleVersions::default(),
        wake.clone(),
    )?;
    let mut settings = host.settings();
    if let Some(bytes) = heap_bytes {
        settings.limits.memory_bytes = bytes;
    }
    settings.spawn = Rc::new(move |options, sink| {
        let wake = wake.clone();
        tansy_js::spawn(options, move |output| {
            let loaded = matches!(output, Output::Ready);
            sink(output);
            if loaded {
                // Whoever started the process may not read this either.
                let _ = writeln!(std::io::stdout(), "loaded");
            }
            wake();
        })
    });
    let wiring = host.wiring(
        settings,
        ends(lines, |outcome| std::process::exit(outcome.exit_code())),
    );
    let mut native = tansy_gpui::headless::Sessions::run(
        wiring.window,
        wiring.first,
        wiring.hooks,
        wiring.source,
    )?;
    loop {
        native.settle();
        // The sender is held by every thread that has something for this one.
        if native.stopped() || nudged.recv().is_err() {
            return Ok(());
        }
    }
}
