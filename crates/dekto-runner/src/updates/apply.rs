//! Applying the pending package now, in the window, as the next launch would have tried it.
//!
//! A launch that is not a trial and holds the store keeps it here: held, or with the check
//! of the update source until the check hands it back. When the first session's JS asks
//! (`Updates.applyPending()`), the JS thread only starts a thread, `dekto-apply`, and hands
//! it the store: the JS thread never waits for the store, a disk or the window. That thread
//! counts the trial's launch, opens the package with the launch check, asks for its session
//! through the window's replacement machinery (and only then reports `trying package N`),
//! and then judges it as the judge of a trial
//! launch does, falling back in the window when it is rejected. A session the window
//! refuses never ran: nothing is judged, and the launch counted for it is written back.
//! One apply per process, so the store has one owner at a time: the launch, the check, or
//! the apply thread.
use super::{
    Arc, Bundle, Check, Clock, Ending, Fallback, Floor, HeldNotice, Judge, Judged, Launched,
    Loader, NonZeroU64, Observation, Observer, Outcome, RefreshTarget, RejectReason, Replaceable,
    Running, SessionNumber, Signal, Status, Store, Unapplied, Update, UpdateCheck, UpdateSource,
    Verdict, Watched, Watching, checked, judge, mpsc, read, record,
};
use std::sync::{
    Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, Ordering},
};

/// The session an applied trial runs in, which replaces the launch's first.
const APPLIED: SessionNumber = super::FALLBACK;

/// The session that replaces a rejected applied trial.
const APPLIED_FALLBACK: SessionNumber = SessionNumber::new(NonZeroU64::MIN.saturating_add(2));

/// Where the launch keeps the store until an apply takes it.
pub(super) enum Keep {
    /// The launch holds it.
    Held(Store),
    /// The check of the update source owns it, and hands it back here when it ends.
    Checking(mpsc::Receiver<Store>),
}

/// A launch that is not a trial, with the store it holds: what [`Self::start`] needs.
pub(super) struct Appliable {
    pub(super) bundle: Bundle,
    pub(super) running: Running,
    pub(super) floor: Floor,
    pub(super) source: Option<UpdateSource>,
    pub(super) observer: Arc<dyn Observer>,
    pub(super) clock: Clock,
}

impl Appliable {
    /// The launch, which checks the update source if it has one, and whose first session
    /// may apply the package pending in `store`.
    pub(super) fn start(self, store: Store) -> Launched {
        let Self {
            bundle,
            running,
            floor,
            source,
            observer,
            clock,
        } = self;
        let watching = Watching::new(observer.clone());
        let (loader, requests) = Loader::pair(RefreshTarget::off(observer.clone()));
        let applier = Arc::new(Applier {
            phase: Mutex::new(Phase::Starting),
            requested: AtomicBool::new(false),
            loader,
            floor: floor.clone(),
            watching: watching.clone(),
            observer: observer.clone(),
            clock,
        });
        let status = Status::launched(
            running,
            Some(&store),
            source.is_some(),
            Some(applier.clone()),
            &*observer,
        );
        let bundle = bundle.with_updates(status.feed.clone());
        // Never during a trial: an install would collect the running trial's files.
        let keep = match source {
            Some(source) => {
                let check = Check {
                    source,
                    trust: floor.trust,
                    embedded: floor.sequence,
                    status,
                };
                checked(store, check, &observer)
            }
            None => Keep::Held(store),
        };
        // No session has started, so no request can have come.
        *applier.phase() = Phase::Waiting(keep);
        Launched {
            bundle,
            observer: watching,
            ending: Ending::Apply(Applying(applier)),
            replaceable: Some(Replaceable { requests }),
        }
    }
}

/// Who owns the store, and whether an apply may still take it.
enum Phase {
    /// The launch is not set up yet.
    Starting,
    /// Kept for the launch, until an apply takes it.
    Waiting(Keep),
    /// An apply took it: its thread owns it, and judges the trial once it runs.
    Applying(Judge),
    /// The process is ending, or a request is starting an apply.
    Ended,
}

/// What a launch that may apply shares between the first session's JS thread, which asks,
/// and the main thread, which ends it.
struct Applier {
    phase: Mutex<Phase>,
    /// The app asked once; it may not ask again in this process.
    requested: AtomicBool,
    loader: Loader,
    floor: Floor,
    watching: Arc<Watching>,
    observer: Arc<dyn Observer>,
    /// The time since the launch began.
    clock: Clock,
}

impl Applier {
    /// The phase. Nothing panics while it is held, and nothing waits: a poisoned phase is
    /// still whole.
    fn phase(&self) -> MutexGuard<'_, Phase> {
        self.phase.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts the thread that applies `sequence`, and returns its judge and where to hand
    /// it the store. The store moves only once the thread has started, so a failed start
    /// keeps it where it was.
    fn spawn(
        &self,
        sequence: u64,
        check: UpdateCheck,
    ) -> std::io::Result<(Judge, mpsc::SyncSender<Keep>)> {
        let (signals, received) = mpsc::channel();
        let launched = self.clock.clone();
        // The trial's deadlines count from the apply, as a launched trial's count from its
        // launch.
        let since = launched();
        let clock: Clock = Arc::new(move || launched().saturating_sub(since));
        let request = Request {
            sequence,
            check,
            loader: self.loader.clone(),
            floor: self.floor.clone(),
            watching: self.watching.clone(),
            signals: signals.clone(),
            clock: clock.clone(),
            observer: self.observer.clone(),
        };
        let (handover, kept) = mpsc::sync_channel::<Keep>(1);
        let thread = std::thread::Builder::new()
            .name("dekto-apply".into())
            .spawn(move || {
                if let Ok(keep) = kept.recv() {
                    apply(keep, request, &received);
                }
            })?;
        let judge = Judge {
            signals,
            thread: Some(thread),
            clock,
        };
        Ok((judge, handover))
    }
}

impl dekto_js::Apply for Applier {
    /// Called on the first session's JS thread, which only starts the apply thread: the
    /// phase is held for that and for nothing that waits.
    fn request(&self, pending: u64, check: UpdateCheck) -> bool {
        if self.requested.swap(true, Ordering::AcqRel) {
            return false;
        }
        let mut phase = self.phase();
        let keep = match std::mem::replace(&mut *phase, Phase::Ended) {
            Phase::Waiting(keep) => keep,
            // Ending: the process takes no apply. (Starting cannot be seen: the session
            // that asks starts after the launch is set up.)
            other => {
                debug_assert!(matches!(other, Phase::Ended), "asked while not waiting");
                *phase = other;
                return false;
            }
        };
        match self.spawn(pending, check) {
            Ok((judge, handover)) => {
                // A thread that ended before taking the store could only have panicked;
                // the store comes back in the error and is dropped.
                drop(handover.send(keep));
                *phase = Phase::Applying(judge);
                true
            }
            Err(error) => {
                *phase = Phase::Waiting(keep);
                drop(phase);
                self.observer
                    .observe(Observation::Update(Update::NotApplied {
                        sequence: pending,
                        error: Unapplied::NotStarted(error),
                    }));
                false
            }
        }
    }
}

/// What the apply thread needs besides the store.
struct Request {
    sequence: u64,
    /// The launch's check of the update source, which the applied session's status keeps.
    check: UpdateCheck,
    loader: Loader,
    floor: Floor,
    watching: Arc<Watching>,
    signals: mpsc::Sender<Signal>,
    /// The time since the apply began.
    clock: Clock,
    observer: Arc<dyn Observer>,
}

/// Applies the pending package `request.sequence` with `keep`'s store, on the apply
/// thread: tries it as a launch would, asks for its session in the window, and judges it
/// until the app quits. When it cannot be tried, or the window refuses its session, the
/// running session goes on, and the thread keeps the store until the process ends.
fn apply(keep: Keep, request: Request, signals: &mpsc::Receiver<Signal>) {
    let observer = &*request.observer;
    let sequence = request.sequence;
    let not_applied = |error| {
        observer.observe(Observation::Update(Update::NotApplied { sequence, error }));
    };
    let mut store = match keep {
        Keep::Held(store) => store,
        Keep::Checking(returned) => {
            // The status says the check ended only after it handed the store back, so
            // this is never refused; never wait for a check, which may take minutes.
            let Ok(store) = returned.try_recv() else {
                not_applied(Unapplied::Busy);
                held_until_the_end(signals);
                return;
            };
            store
        }
    };
    let floor = &request.floor;
    let package = match store.apply_trial(sequence, floor.sequence, &floor.trust) {
        Ok(package) => package,
        Err(error) => {
            not_applied(Unapplied::Store(error));
            held_until_the_end(signals);
            return;
        }
    };
    let bundle = match read(package, APPLIED) {
        Ok(bundle) => bundle,
        Err(error) => {
            not_applied(Unapplied::Unreadable(error));
            // Counted and unusable, as a launched trial that cannot be read is.
            record(
                &mut store,
                sequence,
                Verdict::Reject(RejectReason::Stopped),
                observer,
            );
            held_until_the_end(signals);
            return;
        }
    };
    let running = Running::Trial { sequence };
    let status = Status::start(running.package(), None, request.check, None, observer);
    let notice = HeldNotice::new();
    let bundle = bundle
        .with_updates(status.feed.clone())
        .holding(notice.clone());
    // Before its session is asked for, so the judge hears its start.
    request.watching.watch(Watched {
        session: APPLIED,
        signals: request.signals,
        clock: request.clock.clone(),
    });
    let fallback = Fallback {
        loader: request.loader,
        notice,
        floor: request.floor.clone(),
        status,
        session: APPLIED_FALLBACK,
    };
    // Reported once asked for, so whoever sees the report finds the request made. A window
    // that is closing takes no session: the quit that follows is a clean quit before the
    // first commit, which does not count the launch.
    if fallback.loader.request(bundle).is_ok() {
        observer.observe(Observation::Update(Update::Running(running)));
    }
    let judged = judge(
        &mut store,
        sequence,
        fallback,
        signals,
        &request.clock,
        observer,
    );
    if judged == Judged::Refused {
        // The trial never ran, so the launch counted for it is written back, as for a
        // launch that showed nothing, and reported once written.
        let (uncounted, collect_failed) = match store.inconclusive_trial(sequence) {
            Ok(concluded) => (Ok(()), concluded.collected.err()),
            Err(error) => (Err(error), None),
        };
        not_applied(Unapplied::Refused(uncounted));
        if let Some(error) = collect_failed {
            observer.observe(Observation::Update(Update::CollectFailed(error)));
        }
        held_until_the_end(signals);
    }
}

/// Keeps the apply thread, and so the store, until the process ends.
fn held_until_the_end(signals: &mpsc::Receiver<Signal>) {
    while let Ok(signal) = signals.recv() {
        if matches!(signal, Signal::Quit(_) | Signal::Abandon) {
            return;
        }
    }
}

/// The store of a launch that may apply, from the launch until the process exits.
pub(crate) struct Applying(Arc<Applier>);

impl Applying {
    /// The process exits with `outcome`. Never waits for a check: a finished check's store
    /// is released here, an unfinished one keeps it until the process exit stops its
    /// thread. An applied trial is told that the app quit, cleanly when `outcome` is a
    /// success, and its verdict is written before this returns, as at a trial launch.
    pub(super) fn end(&self, outcome: Outcome) {
        // Taken out first, so nothing is joined or dropped while the phase is held.
        let phase = std::mem::replace(&mut *self.0.phase(), Phase::Ended);
        match phase {
            Phase::Waiting(Keep::Held(store)) => drop(store),
            Phase::Waiting(Keep::Checking(returned)) => drop(returned.try_recv()),
            Phase::Applying(judge) => judge.end(outcome),
            Phase::Starting | Phase::Ended => {}
        }
    }

    #[cfg(test)]
    pub(super) fn checks_source(&self) -> bool {
        matches!(&*self.0.phase(), Phase::Waiting(Keep::Checking(_)))
    }

    #[cfg(test)]
    pub(super) fn ticker(&self) -> Option<super::Ticker> {
        match &*self.0.phase() {
            Phase::Applying(judge) => Some(judge.ticker()),
            Phase::Starting | Phase::Waiting(_) | Phase::Ended => None,
        }
    }
}

impl Drop for Applying {
    /// A process that never exits, as one that died: an applied trial's judge ends without
    /// a verdict, and the store is released.
    fn drop(&mut self) {
        self.end(Outcome::Failed);
    }
}
