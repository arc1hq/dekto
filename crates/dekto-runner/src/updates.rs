//! Launching with update settings: the embedded package sets the floor, the store chooses
//! what runs, a trial is judged while it runs and its verdict recorded, and any other
//! launch installs a newer package from the update source for the next launch.
//!
//! The library reads no clock and starts no thread; this module does both. One thread,
//! the judge, owns the store for a trial launch: the sessions' reports reach it over a
//! channel, stamped with the runner's monotonic clock, and its one timer is a
//! `recv_timeout` for the monitor's next deadline. No GPUI or JS thread ever waits for it,
//! except the quit path, which waits for the verdict a clean quit gives to be written.
//!
//! When the judge rejects the trial, it replaces the trial's session in the window with the
//! package the store would launch next, once: the trial's stop notice is held until then,
//! so the window never says that the app stopped when a replacement follows. An applied
//! trial's session the window refuses never started, and its judge ends without a verdict.
//!
//! On a launch that is not a trial, a second kind of thread, the check, owns the store
//! instead: it installs the update source's newest package once, from a directory or over
//! HTTPS, and hands the store back. A trial launch checks nothing, and an apply takes the
//! store only once the check has handed it back, so the store has one owner at a time. Nothing waits for the check, the quit path included: a process
//! that exits mid-install leaves a staging directory, which the next open of the store
//! removes. All of an HTTPS check's network and TLS work happens on that thread.
//!
//! Each session's JS reads its update status (host interface 4) from a feed its bundle
//! carries: the launch fills it before the session starts, and the check and the judge
//! replace it, without waiting for JS, before they report what changed it.
//!
//! A launch that is not a trial and holds the store lets its first session apply the
//! pending package now ([`apply`]): a thread of its own takes the store, tries the package
//! as a launch would, replaces the session with it in the window and judges it like a
//! launched trial. At most one apply and one fallback happen per process.
use crate::{
    Error, Loader, Observation, Observer, Outcome, Report, SessionNumber,
    args::{HomeError, StoreLocation, UpdateSettings, UpdateSource},
    modules::ModuleVersions,
    notice::HeldNotice,
    refresh::RefreshTarget,
    sessions::{Bundle, Replaceable},
};
use dekto_assets::fonts::FontSet;
use dekto_js::{Apply, PackageKind, RunningPackage, UpdateCheck, UpdateFeed, UpdateStatus};
use dekto_updates::{
    ApplyError, DropReason, Launch, LaunchEvent, LaunchPackage, PackageDir, RejectReason, Role,
    SourceCheck, SourceError, Store, StoreError, TrialError, TrialMonitor, Trust, Verdict,
};
use std::{
    fmt,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

mod apply;

/// The session that replaces a rejected trial launched with the process, the first.
const FALLBACK: SessionNumber = SessionNumber::new(NonZeroU64::MIN.saturating_add(1));

// A package that verifies is never one `read_bundle` refuses for its size.
const _: () = assert!(dekto_updates::MAX_BUNDLE_BYTES == crate::MAX_BUNDLE_BYTES);

/// Why a launch has no update store.
#[derive(Debug, thiserror::Error)]
pub enum UnavailableStore {
    /// Opening it failed.
    #[error(transparent)]
    Open(StoreError),
    /// It is a packaged app's, under `HOME`, and `HOME` names no place for it.
    #[error(transparent)]
    Home(HomeError),
}

/// The time since the launch began, read by the runner: the library reads no clock.
pub(crate) type Clock = Arc<dyn Fn() -> Duration + Send + Sync>;

/// The monotonic clock of a launch that begins now.
pub(crate) fn monotonic() -> Clock {
    let launched = Instant::now();
    Arc::new(move || launched.elapsed())
}

/// What launching with update settings did or found. Reported as
/// [`Observation::Update`], never under `--dev`.
#[derive(Debug)]
pub enum Update {
    /// The store could not be opened: another instance holds its lock, a filesystem
    /// failure, or a packaged app's `HOME` names no place for it. The embedded package
    /// runs, and nothing is recorded this launch.
    StoreUnavailable(UnavailableStore),
    /// Something choosing the launch did or found.
    Launch(LaunchEvent),
    /// What this launch runs.
    Running(Running),
    /// The chosen package's bundle cannot be read as a classic script (it is not UTF-8,
    /// say), so the embedded package runs instead; a trial is rejected for it.
    Unreadable {
        /// The package's sequence.
        sequence: u64,
        /// Why.
        error: Error,
    },
    /// The trial was judged, and the verdict recorded in the store unless `recorded` says
    /// otherwise.
    Verdict {
        /// The trial's sequence.
        sequence: u64,
        /// The verdict; never [`Verdict::Pending`].
        verdict: Verdict,
        /// Whether the store took it.
        recorded: Result<(), TrialError>,
    },
    /// A verdict was recorded, but removing the packages it left unnamed failed; they go
    /// at the next launch.
    CollectFailed(StoreError),
    /// No thread could be started to judge the trial. Its launch stays counted, as one
    /// the process died during would.
    NotJudged {
        /// The trial's sequence.
        sequence: u64,
        /// Why.
        error: std::io::Error,
    },
    /// The update source's newest package was installed; the next launch tries it.
    Installed {
        /// Its signed sequence.
        sequence: u64,
    },
    /// The update source names nothing newer than what this runner has.
    NothingNewer {
        /// The sequence its `latest.json` states.
        latest: u64,
        /// What a package must exceed.
        floor: u64,
    },
    /// Nothing was installed from the update source, and the store is unchanged.
    SourceRefused(SourceError),
    /// No thread could be started to check the update source; nothing is installed this
    /// launch.
    NotChecked(std::io::Error),
    /// The rejected trial's session is being replaced in the window by `running`'s.
    Replaced {
        /// The trial's sequence.
        rejected: u64,
        /// Why it was rejected.
        reason: RejectReason,
        /// What replaces it: the current, previous or embedded package.
        running: Running,
    },
    /// `candidate` cannot replace the rejected trial's session; the next one is tried.
    CannotReplace {
        /// The package that cannot.
        candidate: Running,
        /// Why.
        error: Unusable,
    },
    /// Nothing can replace the rejected trial's session: it stays in the window, as a
    /// rejection left it before.
    NotReplaced {
        /// The trial's sequence.
        rejected: u64,
        /// Why it was rejected.
        reason: RejectReason,
    },
    /// A session's JS is not given this update status, since a sequence in it is too large
    /// for a JS number; it keeps the status it had, or starts with the one of a runner
    /// without update settings.
    StatusRefused(dekto_js::UpdateStatusError),
    /// The app asked to apply the pending package `sequence` now, and it is not applied:
    /// the running session goes on, and the app cannot ask again in this process.
    NotApplied {
        /// The pending package.
        sequence: u64,
        /// Why.
        error: Unapplied,
    },
}

/// Why the pending package was not applied when the app asked.
#[derive(Debug)]
pub enum Unapplied {
    /// The update source's check has not handed the store back.
    Busy,
    /// The store refused it: it is no longer the trial, its launch could not be counted,
    /// or it failed its launch check after it was counted.
    Store(ApplyError),
    /// Its bundle cannot be read as a classic script; it is rejected for it, as at a
    /// launch.
    Unreadable(Error),
    /// No thread could be started to apply it.
    NotStarted(std::io::Error),
    /// The window refused its session, so it never ran: nothing is judged, and the launch
    /// the apply counted is written back unless this says otherwise.
    Refused(Result<(), TrialError>),
}

impl fmt::Display for Unapplied {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => formatter.write_str("the update source's check still holds the store"),
            Self::Store(error) => write!(formatter, "{error}"),
            Self::Unreadable(error) => write!(formatter, "it cannot run: {error}"),
            Self::NotStarted(error) => write!(formatter, "no thread could apply it: {error}"),
            Self::Refused(Ok(())) => formatter.write_str("the window refused it"),
            Self::Refused(Err(error)) => write!(
                formatter,
                "the window refused it, but its launch stays counted: {error}"
            ),
        }
    }
}

/// Why a package cannot replace a rejected trial's session.
#[derive(Debug)]
pub enum Unusable {
    /// The stored package may not run, or its launch check failed.
    Dropped(DropReason),
    /// The package's bundle cannot be read as a classic script, or the embedded package
    /// failed its launch check.
    Unreadable(Error),
}

/// Which package a launch runs, by its signed sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Running {
    /// The package the runner was given.
    Embedded {
        /// Its sequence.
        sequence: u64,
    },
    /// The newest install, on trial.
    Trial {
        /// Its sequence.
        sequence: u64,
    },
    /// The package that last proved healthy.
    Current {
        /// Its sequence.
        sequence: u64,
    },
    /// The healthy package before it.
    Previous {
        /// Its sequence.
        sequence: u64,
    },
}

impl Running {
    /// The package as a report names it.
    fn name(self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Embedded { sequence } => write!(formatter, "the embedded package {sequence}"),
            Self::Trial { sequence } | Self::Current { sequence } => {
                write!(formatter, "package {sequence}")
            }
            Self::Previous { sequence } => write!(formatter, "the previous package {sequence}"),
        }
    }
}

impl Running {
    /// The package as a session's JS sees it.
    fn package(self) -> RunningPackage {
        match self {
            Self::Embedded { sequence } => RunningPackage {
                kind: PackageKind::Embedded,
                sequence,
                trial: false,
            },
            Self::Trial { sequence } => RunningPackage {
                kind: PackageKind::Stored,
                sequence,
                trial: true,
            },
            Self::Current { sequence } | Self::Previous { sequence } => RunningPackage {
                kind: PackageKind::Stored,
                sequence,
                trial: false,
            },
        }
    }
}

/// A session's update status and the feed its JS reads it from.
#[derive(Clone)]
struct Status {
    feed: UpdateFeed,
    running: RunningPackage,
    pending: Option<u64>,
    check: UpdateCheck,
}

impl Status {
    /// The status of a session that runs `running`, and the feed it starts with, whose
    /// requests to apply the pending package go to `apply`. A status JS cannot be given is
    /// reported, and the feed starts as a runner's without updates, which applies nothing.
    fn start(
        running: RunningPackage,
        pending: Option<u64>,
        check: UpdateCheck,
        apply: Option<Arc<dyn Apply>>,
        observer: &dyn Observer,
    ) -> Self {
        let feed = match UpdateStatus::new(running, pending, check) {
            Ok(status) => match apply {
                Some(apply) => UpdateFeed::applying(status, apply),
                None => UpdateFeed::new(status),
            },
            Err(error) => {
                observer.observe(Observation::Update(Update::StatusRefused(error)));
                UpdateFeed::default()
            }
        };
        Self {
            feed,
            running,
            pending,
            check,
        }
    }

    /// The status of a launch that runs `running` from `store`, which `checks` the update
    /// source when it is not a trial, and whose requests to apply go to `apply`.
    fn launched(
        running: Running,
        store: Option<&Store>,
        checks: bool,
        apply: Option<Arc<dyn Apply>>,
        observer: &dyn Observer,
    ) -> Self {
        let on_trial = matches!(running, Running::Trial { .. });
        // A trial that is not the one running (its launch could not be counted) is what the
        // next launch tries.
        let pending = store
            .filter(|_| !on_trial)
            .and_then(|store| store.state().ok())
            .and_then(|state| state.trial)
            .map(|trial| trial.sequence);
        let check = if store.is_some() && checks {
            UpdateCheck::Checking
        } else {
            UpdateCheck::None
        };
        Self::start(running.package(), pending, check, apply, observer)
    }

    /// Gives the session's JS this status, without waiting for it; a session that has
    /// stopped takes nothing.
    fn post(&self, observer: &dyn Observer) {
        match UpdateStatus::new(self.running, self.pending, self.check) {
            Ok(status) => drop(self.feed.post(status)),
            Err(error) => observer.observe(Observation::Update(Update::StatusRefused(error))),
        }
    }

    /// Replaces the check's state, and the package the next launch tries, and posts it.
    fn checked(&mut self, check: UpdateCheck, pending: Option<u64>, observer: &dyn Observer) {
        self.check = check;
        self.pending = pending;
        self.post(observer);
    }
}

impl fmt::Display for Running {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Trial { sequence } => write!(formatter, "trying package {sequence}"),
            Self::Embedded { .. } | Self::Current { .. } | Self::Previous { .. } => {
                formatter.write_str("running ")?;
                self.name(formatter)
            }
        }
    }
}

impl fmt::Display for Unusable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Dropped(reason) => drop_reason(reason, formatter),
            Self::Unreadable(error) => write!(formatter, "{error}"),
        }
    }
}

fn reject_reason(reason: RejectReason) -> &'static str {
    match reason {
        RejectReason::Stopped => "it stopped",
        RejectReason::NoFirstCommit => "no first commit in time",
    }
}

impl fmt::Display for Update {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StoreUnavailable(error) => write!(
                formatter,
                "the update store is unavailable, so the embedded package runs: {error}"
            ),
            Self::Launch(event) => launch_event(event, formatter),
            Self::Running(running) => write!(formatter, "{running}"),
            Self::Unreadable { sequence, error } => write!(
                formatter,
                "package {sequence} cannot run, so the embedded package runs: {error}"
            ),
            Self::Verdict {
                sequence,
                verdict,
                recorded,
            } => {
                write!(formatter, "package {sequence} ")?;
                match verdict {
                    Verdict::Commit => formatter.write_str("committed")?,
                    Verdict::Reject(reason) => {
                        write!(formatter, "rejected: {}", reject_reason(*reason))?;
                    }
                    Verdict::Inconclusive => {
                        formatter.write_str("not judged: the app quit before its first commit")?;
                    }
                    Verdict::Pending => formatter.write_str("pending")?,
                }
                match recorded {
                    Ok(()) => Ok(()),
                    Err(error) => write!(formatter, ", but recording it failed: {error}"),
                }
            }
            Self::CollectFailed(error) => {
                write!(formatter, "removing unused packages failed: {error}")
            }
            Self::NotJudged { sequence, error } => {
                write!(formatter, "package {sequence} is not judged: {error}")
            }
            Self::Installed { sequence } => write!(
                formatter,
                "installed package {sequence} from the update source; the next launch tries it"
            ),
            Self::NothingNewer { latest, floor } => write!(
                formatter,
                "the update source has nothing newer: it names {latest}, and packages must be above {floor}"
            ),
            Self::SourceRefused(error) => {
                write!(
                    formatter,
                    "nothing installed from the update source: {error}"
                )
            }
            Self::NotChecked(error) => {
                write!(formatter, "the update source is not checked: {error}")
            }
            Self::Replaced {
                rejected,
                reason,
                running,
            } => write!(
                formatter,
                "package {rejected} rejected ({}); {running}",
                reject_reason(*reason)
            ),
            Self::CannotReplace { candidate, error } => {
                candidate.name(formatter)?;
                write!(formatter, " cannot replace the rejected trial: {error}")
            }
            Self::NotReplaced { rejected, reason } => write!(
                formatter,
                "package {rejected} rejected ({}); nothing can replace it",
                reject_reason(*reason)
            ),
            Self::StatusRefused(error) => {
                write!(formatter, "the app is not told its update status: {error}")
            }
            Self::NotApplied { sequence, error } => {
                write!(formatter, "package {sequence} is not applied now: {error}")
            }
        }
    }
}

fn launch_event(event: &LaunchEvent, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    match event {
        LaunchEvent::Recovered { error, highest } => write!(
            formatter,
            "state.json was corrupt ({error}) and was replaced; highest sequence {highest}"
        ),
        LaunchEvent::RecoveryFailed { error } => write!(
            formatter,
            "state.json is corrupt and could not be replaced: {error}"
        ),
        LaunchEvent::TrialRejected { sequence, launches } => write!(
            formatter,
            "package {sequence} rejected: {launches} launches ended without a verdict"
        ),
        LaunchEvent::Dropped {
            role,
            sequence,
            reason,
        } => {
            let role = match role {
                Role::Trial => "trial",
                Role::Current => "current",
                Role::Previous => "previous",
            };
            write!(formatter, "{role} package {sequence} dropped: ")?;
            drop_reason(reason, formatter)
        }
        LaunchEvent::WriteFailed { error } => {
            write!(formatter, "the update state could not be written: {error}")
        }
        LaunchEvent::TrialNotCounted { sequence } => write!(
            formatter,
            "package {sequence} is not tried: its launch could not be counted"
        ),
        LaunchEvent::CollectFailed { error } => {
            write!(formatter, "removing unused packages failed: {error}")
        }
    }
}

fn drop_reason(reason: &DropReason, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    match reason {
        DropReason::NotAboveEmbedded { embedded } => {
            write!(formatter, "not above the embedded package {embedded}")
        }
        DropReason::Invalid(error) => write!(formatter, "{error}"),
    }
}

/// What a launch with update settings runs, and what ends with the process.
pub(crate) struct Launched {
    /// The bundle to run, read from the chosen package.
    pub(crate) bundle: Bundle,
    /// What the sessions report to: the given observer, or, for a trial, one that also
    /// tells the judge.
    pub(crate) observer: Arc<dyn Observer>,
    /// Run as the process exits.
    pub(crate) ending: Ending,
    /// For a judged trial: how its session is replaced in the window if it is rejected.
    pub(crate) replaceable: Option<Replaceable>,
}

/// Chooses and reads what a launch with `settings` runs. `package` is the embedded update
/// package's directory: its signed sequence is the floor no stored package may be at or
/// below, and it runs when nothing stored is usable. `modules` are the runner's native
/// modules, which every package that runs or installs must find at the versions it needs.
/// `clock` reads the time since the launch began.
///
/// # Errors
/// Returns why the embedded package does not verify, or cannot be read, when its sequence
/// is needed or it runs: without it the floor is unknown. Every store failure is reported
/// to `observer` instead, and the embedded package runs.
pub(crate) fn launch(
    package: &Path,
    settings: &UpdateSettings,
    modules: &ModuleVersions,
    observer: Arc<dyn Observer>,
    clock: Clock,
) -> Result<Launched, Error> {
    // The one trust of this launch: the floor, the store's choice, the source's install and
    // applying a pending package now all check with a clone of it.
    let trust = Trust {
        app: settings.app.clone(),
        key: settings.key,
        protocol: dekto_core::PROTOCOL_VERSION,
        host_interface: dekto_js::HOST_INTERFACE_VERSION,
        modules: modules
            .iter()
            .map(|(name, version)| (name.to_owned(), version))
            .collect(),
    };
    let report = |update| observer.observe(Observation::Update(update));
    // The signature and manifest only: the rest is checked when it runs.
    let embedded = PackageDir::open(package)
        .and_then(|directory| directory.read_manifest(&trust))
        .map_err(Error::Embedded)?
        .sequence();
    let mut store = open_store(&settings.store, &*observer);
    let chosen = match &mut store {
        Some(store) => {
            let choice = store.choose_launch(embedded, &trust);
            for event in choice.events {
                report(Update::Launch(event));
            }
            choice.launch
        }
        None => Launch::Embedded,
    };
    let running = match &chosen {
        Launch::Trial(package) => Running::Trial {
            sequence: package.sequence(),
        },
        Launch::Current(package) => Running::Current {
            sequence: package.sequence(),
        },
        Launch::Previous(package) => Running::Previous {
            sequence: package.sequence(),
        },
        Launch::Embedded => Running::Embedded { sequence: embedded },
    };
    let stored = match chosen {
        Launch::Trial(package) | Launch::Current(package) | Launch::Previous(package) => {
            Some(package)
        }
        Launch::Embedded => None,
    };
    report(Update::Running(running));
    let on_trial = matches!(running, Running::Trial { .. });
    let (bundle, trial, running) =
        match stored.map(|package| (package.sequence(), read(package, SessionNumber::FIRST))) {
            Some((sequence, Ok(bundle))) => (bundle, on_trial.then_some(sequence), running),
            Some((sequence, Err(error))) => {
                report(Update::Unreadable { sequence, error });
                if let (true, Some(store)) = (on_trial, &mut store) {
                    let failed = Verdict::Reject(RejectReason::Stopped);
                    record(store, sequence, failed, &*observer);
                }
                let bundle = read_embedded(package, &trust, SessionNumber::FIRST)?;
                (bundle, None, Running::Embedded { sequence: embedded })
            }
            None => (
                read_embedded(package, &trust, SessionNumber::FIRST)?,
                None,
                running,
            ),
        };
    let floor = Floor {
        package: package.to_path_buf(),
        trust,
        sequence: embedded,
    };
    Ok(match (store, trial) {
        (Some(store), Some(sequence)) => {
            let status = Status::launched(running, Some(&store), false, None, &*observer);
            let bundle = bundle.with_updates(status.feed.clone());
            judged(bundle, store, sequence, floor, observer, clock, status)
        }
        (Some(store), None) => {
            let launch = apply::Appliable {
                bundle,
                running,
                floor,
                source: settings.source.clone(),
                observer,
                clock,
            };
            launch.start(store)
        }
        (None, _) => {
            let status = Status::launched(running, None, false, None, &*observer);
            Launched {
                bundle: bundle.with_updates(status.feed),
                observer,
                ending: Ending::Hold(None),
                replaceable: None,
            }
        }
    })
}

/// The store at `location`, or `None` once why there is none is reported to `observer`:
/// the launch then runs the embedded package and records nothing.
fn open_store(location: &StoreLocation, observer: &dyn Observer) -> Option<Store> {
    let opened = match location {
        StoreLocation::Directory(root) => Store::open(root).map_err(UnavailableStore::Open),
        StoreLocation::Unavailable(error) => Err(UnavailableStore::Home(*error)),
    };
    match opened {
        Ok(store) => Some(store),
        Err(error) => {
            observer.observe(Observation::Update(Update::StoreUnavailable(error)));
            None
        }
    }
}

/// What the check of the update source needs besides the store.
struct Check {
    source: UpdateSource,
    trust: Trust,
    embedded: u64,
    /// The running session's status, whose check state the check replaces.
    status: Status,
}

/// Starts `check` on a thread of its own, which owns `store` until it has installed or
/// refused, and then hands it back to where the launch keeps it.
fn checked(store: Store, check: Check, observer: &Arc<dyn Observer>) -> apply::Keep {
    let (returning, returned) = mpsc::sync_channel::<Store>(1);
    let reporting = observer.clone();
    let mut status = check.status.clone();
    // The store moves to the thread only once it has started, so a failed start keeps it.
    let (handover, store_slot) = mpsc::sync_channel::<Store>(1);
    let started = std::thread::Builder::new()
        .name("dekto-updates".into())
        .spawn(move || {
            if let Ok(store) = store_slot.recv() {
                install(store, check, &returning, &*reporting);
            }
        });
    // The thread is detached: its handle is dropped here, and nothing joins it.
    if let Err(error) = started {
        let pending = status.pending;
        status.checked(UpdateCheck::Failed, pending, &**observer);
        observer.observe(Observation::Update(Update::NotChecked(error)));
        return apply::Keep::Held(store);
    }
    // A thread that ended before taking the store could only have panicked; the store
    // comes back in the error and is dropped.
    drop(handover.send(store));
    apply::Keep::Checking(returned)
}

/// Installs the update source's newest package if it is newer, hands the store back
/// through `returning`, gives the session's JS the check's result, and only then reports
/// what happened, so whoever sees the report can end the launch and find the store
/// released and the status posted.
fn install(
    mut store: Store,
    check: Check,
    returning: &mpsc::SyncSender<Store>,
    observer: &dyn Observer,
) {
    let Check {
        source,
        trust,
        embedded,
        mut status,
    } = check;
    let checked = match &source {
        UpdateSource::Directory(directory) => store.install_latest(directory, &trust, embedded),
        // Its HTTP client and TLS state are built and dropped inside, on this thread.
        UpdateSource::Https(https) => store.install_latest_https(https, &trust, embedded),
    };
    // An ending that has gone takes no store: the process is exiting, and the store drops
    // here instead.
    drop(returning.send(store));
    let report = |update| observer.observe(Observation::Update(update));
    let pending = status.pending;
    match checked {
        Ok(SourceCheck::Installed(installed)) => {
            status.checked(UpdateCheck::Installed, Some(installed.sequence), observer);
            report(Update::Installed {
                sequence: installed.sequence,
            });
            if let Err(error) = installed.collected {
                report(Update::CollectFailed(error));
            }
        }
        Ok(SourceCheck::NothingNewer { latest, floor }) => {
            status.checked(UpdateCheck::NothingNewer, pending, observer);
            report(Update::NothingNewer { latest, floor });
        }
        Err(error) => {
            status.checked(UpdateCheck::Failed, pending, observer);
            report(Update::SourceRefused(error));
        }
    }
}

/// The bundle of `session` from a package checked for launch, from the bytes the check
/// hashed: the file is not read again, so what runs is what was checked. Its fonts are
/// the face files its signed manifest lists under `assets/fonts/`; a file the manifest
/// does not list is never read, as for every other asset.
fn read(package: LaunchPackage, session: SessionNumber) -> Result<Bundle, Error> {
    let name = package.bundle_path();
    let roots = crate::image_roots(Some(package.assets_dir()))?;
    let fonts = listed_fonts(&roots, package.manifest().files());
    Bundle::from_bytes(session, &name, package.into_bundle(), roots, fonts)
}

/// The fonts among `files`, a manifest's asset entries, loaded from `roots`' assets
/// directory; none when the package has no assets directory.
fn listed_fonts(roots: &dekto_assets::Roots, files: &[dekto_updates::Entry]) -> FontSet {
    let Some(assets) = &roots.assets else {
        return FontSet::default();
    };
    // Manifest paths are package-relative; the asset root is the package's assets
    // directory. Every listed file is under it.
    let listed = files.iter().filter_map(|entry| {
        entry
            .path
            .as_str()
            .strip_prefix(dekto_updates::ASSETS_DIR)
            .and_then(|path| path.strip_prefix('/'))
    });
    FontSet::from_listed(assets, listed)
}

/// Checks the embedded package for launch, then makes the bundle of `session`.
fn read_embedded(package: &Path, trust: &Trust, session: SessionNumber) -> Result<Bundle, Error> {
    read(
        LaunchPackage::open_for_launch(package, trust).map_err(Error::Embedded)?,
        session,
    )
}

/// The embedded package, which runs when no stored one can.
#[derive(Clone)]
struct Floor {
    package: PathBuf,
    trust: Trust,
    sequence: u64,
}

/// A trial launch whose judge runs on a thread of its own, or, when none can be started,
/// one that is not judged.
fn judged(
    bundle: Bundle,
    store: Store,
    sequence: u64,
    floor: Floor,
    observer: Arc<dyn Observer>,
    clock: Clock,
    status: Status,
) -> Launched {
    let (signals, received) = mpsc::channel();
    let judging = observer.clone();
    let judge_clock = clock.clone();
    let (loader, requests) = Loader::pair(RefreshTarget::off(observer.clone()));
    let notice = HeldNotice::new();
    let fallback = Fallback {
        loader,
        notice: notice.clone(),
        floor,
        status,
        session: FALLBACK,
    };
    // The store moves to the thread only once it has started.
    let (handover, store_slot) = mpsc::sync_channel::<Store>(1);
    let started = std::thread::Builder::new()
        .name("dekto-trial".into())
        .spawn(move || {
            if let Ok(mut store) = store_slot.recv() {
                let judged = judge(
                    &mut store,
                    sequence,
                    fallback,
                    &received,
                    &judge_clock,
                    &*judging,
                );
                debug_assert_eq!(
                    judged,
                    Judged::Ended,
                    "a launched trial runs in the first session, which the window never refuses"
                );
            }
        });
    let thread = match started {
        Ok(thread) => thread,
        Err(error) => {
            observer.observe(Observation::Update(Update::NotJudged { sequence, error }));
            // Nothing can replace the trial: its session announces its stops itself.
            return Launched {
                bundle,
                observer,
                ending: Ending::Hold(Some(store)),
                replaceable: None,
            };
        }
    };
    // A thread that ended before taking the store could only have panicked; the store
    // comes back in the error and is dropped.
    drop(handover.send(store));
    let watching = Watching::new(observer);
    watching.watch(Watched {
        session: SessionNumber::FIRST,
        signals: signals.clone(),
        clock: clock.clone(),
    });
    Launched {
        bundle: bundle.holding(notice),
        observer: watching,
        ending: Ending::Judge(Judge {
            signals,
            thread: Some(thread),
            clock,
        }),
        replaceable: Some(Replaceable { requests }),
    }
}

/// What the judge is told, each at the time it happened.
enum Signal {
    Started(Duration),
    Applied(Duration),
    Stopped(Duration),
    /// The time is this: a deadline may have passed.
    Tick(Duration),
    /// The app quits cleanly: record the verdict that gives, then end.
    Quit(Duration),
    /// End without a verdict, as a process that died would.
    Abandon,
    /// The window refused the trial's session: it never started.
    Refused,
}

/// How a judge ended.
#[derive(Debug, PartialEq, Eq)]
enum Judged {
    /// The app quit or the process is going.
    Ended,
    /// The window refused the trial's session before a verdict, so the trial never ran;
    /// nothing was recorded, and the store is as the trial's start left it.
    Refused,
}

/// Judges the trial `sequence` until the app quits, records its verdict once, and then
/// either replaces the trial's session with `fallback` or releases its stop notice. Ends
/// early, judging nothing, when the window refuses the trial's session before a verdict.
fn judge(
    store: &mut Store,
    sequence: u64,
    fallback: Fallback,
    signals: &mpsc::Receiver<Signal>,
    clock: &Clock,
    observer: &dyn Observer,
) -> Judged {
    let mut fallback = Some(fallback);
    let judged = judging(store, sequence, &mut fallback, signals, clock, observer);
    // Ended without a verdict: the app is quitting, the process is going, or the trial's
    // session never started. The notice a stop owed, if any, is shown if the window still
    // takes it, without waiting for it.
    if let Some(fallback) = fallback {
        let _ = fallback.notice.release_now();
    }
    judged
}

fn judging(
    store: &mut Store,
    sequence: u64,
    fallback: &mut Option<Fallback>,
    signals: &mpsc::Receiver<Signal>,
    clock: &Clock,
    observer: &dyn Observer,
) -> Judged {
    let mut monitor = TrialMonitor::new();
    let mut recorded = false;
    loop {
        let signal = match monitor.next_deadline() {
            Some(deadline) => match signals.recv_timeout(deadline.saturating_sub(clock())) {
                Ok(signal) => signal,
                Err(mpsc::RecvTimeoutError::Timeout) => Signal::Tick(clock()),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Judged::Ended,
            },
            None => match signals.recv() {
                Ok(signal) => signal,
                Err(mpsc::RecvError) => return Judged::Ended,
            },
        };
        let (verdict, last) = match signal {
            Signal::Started(at) => (monitor.started(at), false),
            Signal::Applied(at) => (monitor.applied(at), false),
            Signal::Stopped(at) => (monitor.stopped(at), false),
            Signal::Tick(at) => (monitor.tick(at), false),
            Signal::Quit(at) => (monitor.quit(at), true),
            Signal::Abandon => return Judged::Ended,
            Signal::Refused if !recorded => return Judged::Refused,
            // Judged first, by a deadline the refusal came after: the verdict stands.
            Signal::Refused => continue,
        };
        if !recorded && verdict != Verdict::Pending {
            recorded = true;
            record(store, sequence, verdict, observer);
            if let Some(fallback) = fallback.as_mut() {
                // Judged: the trial session's JS no longer runs a trial.
                fallback.status.running.trial = false;
                fallback.status.post(observer);
            }
            if let Some(fallback) = fallback.take() {
                match verdict {
                    Verdict::Reject(reason) => fallback.replace(store, sequence, reason, observer),
                    // A committed trial is an ordinary app: a later stop shows its notice.
                    Verdict::Commit | Verdict::Inconclusive | Verdict::Pending => {
                        fallback.release();
                    }
                }
            }
        }
        if last {
            return Judged::Ended;
        }
    }
}

/// How the judge replaces a rejected trial's session in the window, once.
struct Fallback {
    loader: Loader,
    /// The trial session's stop notice, held until the judge decides.
    notice: Arc<HeldNotice>,
    floor: Floor,
    /// The trial session's update status.
    status: Status,
    /// The number of the session that replaces the trial's.
    session: SessionNumber,
}

impl Fallback {
    /// Requests the session of what the store would launch next instead of the rejected
    /// trial `rejected`: `current`, `previous` or the embedded package, the first that
    /// passes the launch check. The trial's notice stays held when the request is made;
    /// otherwise it is shown.
    fn replace(self, store: &Store, rejected: u64, reason: RejectReason, observer: &dyn Observer) {
        let report = |update| observer.observe(Observation::Update(update));
        let Some((running, bundle)) = self.next(store, observer) else {
            // Shown before it is reported, so whoever sees the report finds it queued.
            self.release();
            report(Update::NotReplaced { rejected, reason });
            return;
        };
        match self.loader.request(bundle) {
            Ok(_) => report(Update::Replaced {
                rejected,
                reason,
                running,
            }),
            // The window is closing: there is nothing to replace.
            Err(_) => self.release(),
        }
    }

    /// The first package after the trial that passes the launch check, and its bundle.
    /// What fails is reported, not written: the next launch's choice drops it.
    fn next(&self, store: &Store, observer: &dyn Observer) -> Option<(Running, Bundle)> {
        let report = |update| observer.observe(Observation::Update(update));
        let floor = &self.floor;
        // Never the trial, whether or not its rejection was recorded.
        let stored = store.state().map_or([None, None], |state| {
            [
                state
                    .current
                    .map(|sequence| (Running::Current { sequence }, sequence)),
                state
                    .previous
                    .map(|sequence| (Running::Previous { sequence }, sequence)),
            ]
        });
        for (candidate, sequence) in stored.into_iter().flatten() {
            let checked = if sequence <= floor.sequence {
                Err(DropReason::NotAboveEmbedded {
                    embedded: floor.sequence,
                })
            } else {
                store
                    .package_for_launch(sequence, &floor.trust)
                    .map_err(DropReason::Invalid)
            };
            match checked
                .map_err(Unusable::Dropped)
                .and_then(|package| read(package, self.session).map_err(Unusable::Unreadable))
            {
                Ok(bundle) => {
                    return Some((candidate, self.replacing(bundle, candidate, observer)));
                }
                Err(error) => report(Update::CannotReplace { candidate, error }),
            }
        }
        let candidate = Running::Embedded {
            sequence: floor.sequence,
        };
        match read_embedded(&floor.package, &floor.trust, self.session) {
            Ok(bundle) => Some((candidate, self.replacing(bundle, candidate, observer))),
            Err(error) => {
                report(Update::CannotReplace {
                    candidate,
                    error: Unusable::Unreadable(error),
                });
                None
            }
        }
    }

    /// Shows the notice the trial's stop owed, and lets its later stops show theirs. The
    /// judge may wait for queue space; the main thread drains it, and the quit path closes
    /// it before it waits for the judge.
    fn release(self) {
        // A closed window shows nothing more.
        let _ = self.notice.release_waiting();
    }

    /// `bundle`, which replaces the rejected trial's session, with the update status of
    /// what it runs: no trial, nothing pending, and the trial session's check, which is
    /// none for a trial launch (it checks no source) and this launch's for an applied
    /// trial. It applies nothing.
    fn replacing(&self, bundle: Bundle, running: Running, observer: &dyn Observer) -> Bundle {
        let check = self.status.check;
        let status = Status::start(running.package(), None, check, None, observer);
        bundle.with_updates(status.feed)
    }
}

/// Records `verdict` for the trial `sequence` and reports it.
fn record(store: &mut Store, sequence: u64, verdict: Verdict, observer: &dyn Observer) {
    let concluded = match verdict {
        Verdict::Commit => store.commit_trial(sequence),
        Verdict::Reject(_) => store.reject_trial(sequence),
        Verdict::Inconclusive => store.inconclusive_trial(sequence),
        Verdict::Pending => return,
    };
    let (recorded, collect_failed) = match concluded {
        Ok(concluded) => (Ok(()), concluded.collected.err()),
        Err(error) => (Err(error), None),
    };
    observer.observe(Observation::Update(Update::Verdict {
        sequence,
        verdict,
        recorded,
    }));
    if let Some(error) = collect_failed {
        observer.observe(Observation::Update(Update::CollectFailed(error)));
    }
}

/// Passes every report on, and tells the judge what the trial session did, once a trial
/// session is watched. Called on the main and JS threads; a send never waits. At most one
/// stop is sent, and a session reports one start and one first commit, so a bundle cannot
/// grow the channel.
struct Watching {
    inner: Arc<dyn Observer>,
    /// Set once, before the trial session can start: at a trial launch, or by an apply.
    watched: OnceLock<Watched>,
    stopped: AtomicBool,
}

/// The trial session a judge watches, and how it is told.
struct Watched {
    session: SessionNumber,
    signals: mpsc::Sender<Signal>,
    /// The time since the trial's launch, or since its apply began.
    clock: Clock,
}

impl Watching {
    fn new(inner: Arc<dyn Observer>) -> Arc<Self> {
        Arc::new(Self {
            inner,
            watched: OnceLock::new(),
            stopped: AtomicBool::new(false),
        })
    }

    /// Watches `watched`'s session from now on. A process judges one trial, so a second
    /// call changes nothing.
    fn watch(&self, watched: Watched) {
        let set = self.watched.set(watched);
        debug_assert!(set.is_ok(), "a process judges one trial");
    }

    /// What the trial session's `observation` tells its judge.
    fn signal(&self, watched: &Watched, observation: &Observation) -> Option<Signal> {
        let (session, report) = match observation {
            Observation::Session { session, report } => (session, report),
            Observation::Refused { session, .. } if *session == watched.session => {
                return Some(Signal::Refused);
            }
            Observation::Refused { .. }
            | Observation::Window
            | Observation::Refresh { .. }
            | Observation::Failed(_)
            | Observation::Update(_) => return None,
        };
        if *session != watched.session {
            return None;
        }
        let signal: fn(Duration) -> Signal = match report {
            Report::Started => Signal::Started,
            Report::Applied => Signal::Applied,
            // An uncaught exception stops the session; an unhandled rejection does not.
            Report::Stopped(_)
            | Report::Exception {
                rejection: false, ..
            } if !self.stopped.swap(true, Ordering::AcqRel) => Signal::Stopped,
            _ => return None,
        };
        Some(signal((watched.clock)()))
    }
}

impl Observer for Watching {
    fn observe(&self, observation: Observation) {
        if let Some(watched) = self.watched.get()
            && let Some(signal) = self.signal(watched, &observation)
        {
            // Sent before the report goes on, so whoever sees the report and then ticks the
            // clock is behind it on the channel. A judge that has ended needs nothing.
            let _ = watched.signals.send(signal);
        }
        self.inner.observe(observation);
    }
}

/// What a launch with update settings holds until the process exits.
pub(crate) enum Ending {
    /// The store, whose lock is held for the whole run so that no other instance changes
    /// the packages this one runs from; `None` when it could not be opened.
    Hold(Option<Store>),
    /// A trial's judge.
    Judge(Judge),
    /// A launch that is not a trial and holds the store, which the check of the update
    /// source may hold for a while, and an apply may take.
    Apply(apply::Applying),
}

/// The trial's judge thread, which owns the store.
pub(crate) struct Judge {
    signals: mpsc::Sender<Signal>,
    thread: Option<JoinHandle<()>>,
    clock: Clock,
}

impl Ending {
    /// The process exits with `outcome`. A trial is told that the app quit cleanly when
    /// `outcome` is a success, and its verdict is written before this returns; a failed
    /// outcome records nothing, so the launch stays counted. The store's lock is released.
    pub(crate) fn end(self, outcome: Outcome) {
        match self {
            Self::Hold(store) => drop(store),
            Self::Apply(applying) => applying.end(outcome),
            Self::Judge(judge) => judge.end(outcome),
        }
    }

    /// Whether the update source is being checked, or was, this launch, and no apply has
    /// taken the store since.
    #[cfg(test)]
    pub(crate) fn checks_source(&self) -> bool {
        match self {
            Self::Hold(_) | Self::Judge(_) => false,
            Self::Apply(applying) => applying.checks_source(),
        }
    }

    /// A handle that ticks a trial's judge, for tests whose clock is not the real one:
    /// a launched trial's, or an applied one's once the apply has started.
    #[cfg(test)]
    pub(crate) fn ticker(&self) -> Option<Ticker> {
        match self {
            Self::Hold(_) => None,
            Self::Judge(judge) => Some(judge.ticker()),
            Self::Apply(applying) => applying.ticker(),
        }
    }
}

impl Judge {
    /// The process exits with `outcome`: a success is a clean quit, whose verdict is
    /// written before this returns; a failure ends the judge without a verdict.
    fn end(mut self, outcome: Outcome) {
        let signal = if outcome == Outcome::Success {
            Signal::Quit((self.clock)())
        } else {
            Signal::Abandon
        };
        self.stop(signal);
    }

    #[cfg(test)]
    fn ticker(&self) -> Ticker {
        Ticker {
            signals: self.signals.clone(),
            clock: self.clock.clone(),
        }
    }

    /// Sends the judge its last signal and waits for it to end.
    fn stop(&mut self, signal: Signal) {
        if let Some(thread) = self.thread.take() {
            // A judge that has already ended takes no signal.
            let _ = self.signals.send(signal);
            // A judge that panicked leaves the state as it last wrote it.
            let _ = thread.join();
        }
    }
}

impl Drop for Judge {
    /// A judge never told that the app quit ends without a verdict.
    fn drop(&mut self) {
        self.stop(Signal::Abandon);
    }
}

/// Tells a trial's judge to read the clock, as its timer does.
#[cfg(test)]
pub(crate) struct Ticker {
    signals: mpsc::Sender<Signal>,
    clock: Clock,
}

#[cfg(test)]
impl Ticker {
    pub(crate) fn tick(&self) {
        let _ = self.signals.send(Signal::Tick((self.clock)()));
    }
}
