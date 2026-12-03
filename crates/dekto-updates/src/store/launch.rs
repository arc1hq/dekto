//! Choosing which package a launch runs: the trial, `current`, `previous` or the embedded
//! bundle, re-checking each candidate for launch and counting trial launches before they
//! run.

use super::{InstalledError, LoadedState, Operation, Store, StoreError, failed, remove};
use crate::package::LaunchPackage;
use crate::state::{State, StateError, Trial};
use crate::trust::Trust;

/// Trial launches that may start without a verdict. A trial already launched this many
/// times is rejected before anything runs: the process died during each of them. One power
/// loss or force quit therefore does not reject a good update.
pub const MAX_TRIAL_LAUNCHES: u32 = 2;

/// A package the state names, by the field that names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// `trial`.
    Trial,
    /// `current`.
    Current,
    /// `previous`.
    Previous,
}

/// What a launch runs. A stored package comes checked for launch
/// ([`Store::package_for_launch`]), with its bundle's verified bytes in memory.
#[derive(Debug)]
pub enum Launch {
    /// The package on trial, checked, with this launch already counted on storage. Run
    /// it under a [`crate::TrialMonitor`] and record the verdict.
    Trial(LaunchPackage),
    /// The package that last proved healthy, checked.
    Current(LaunchPackage),
    /// The healthy package before it, checked; `current` was not usable.
    Previous(LaunchPackage),
    /// The bundle shipped in the runner binary: nothing stored is usable.
    Embedded,
}

/// Why a named package was not run.
#[derive(Debug)]
pub enum DropReason {
    /// Its sequence is not above the embedded bundle's, so it is older than what the runner
    /// binary ships (a new binary with a stale store).
    NotAboveEmbedded {
        /// The embedded bundle's sequence.
        embedded: u64,
    },
    /// It is missing, a symlink, fails the launch check (a changed bundle, a missing or
    /// resized asset), or is not for this runner's trust (another app, key, protocol or
    /// host interface, or a native module the runner lacks or has at an older version).
    Invalid(InstalledError),
}

/// Something [`Store::choose_launch`] did or found, for the runner to report.
#[derive(Debug)]
pub enum LaunchEvent {
    /// `state.json` was corrupt. A fresh state naming no package was written, with
    /// `highest` the largest of the embedded sequence and every sequence-named directory in
    /// `packages/`, so a replayed older update is still refused; the packages were then
    /// collected.
    Recovered {
        /// Why the state was corrupt.
        error: StateError,
        /// The fresh state's `highest`.
        highest: u64,
    },
    /// `state.json` is corrupt and could not be replaced; the store stays as it was
    /// ([`Store::loaded`] says why it is corrupt) and installs nothing until a state is
    /// written.
    RecoveryFailed {
        /// Why it could not be replaced.
        error: StoreError,
    },
    /// The trial had already been launched [`MAX_TRIAL_LAUNCHES`] times without a verdict,
    /// so it was rejected without running.
    TrialRejected {
        /// The trial's sequence.
        sequence: u64,
        /// Its counted launches.
        launches: u32,
    },
    /// A named package was not run and was removed from the state (unless a later
    /// [`LaunchEvent::WriteFailed`] says the state could not be written).
    Dropped {
        /// The field that named it.
        role: Role,
        /// Its sequence.
        sequence: u64,
        /// Why.
        reason: DropReason,
    },
    /// The new state could not be written. Nothing dropped was run, and the trial is not run
    /// either (see [`LaunchEvent::TrialNotCounted`]).
    WriteFailed {
        /// The failure. A [`Operation::SyncRoot`] failure comes after `state.json` was
        /// replaced.
        error: StoreError,
    },
    /// The trial was not run because its launch could not be counted, so a crash during it
    /// would not be seen; the launch fell back to `current`, `previous` or the embedded
    /// bundle.
    TrialNotCounted {
        /// The trial's sequence.
        sequence: u64,
    },
    /// The state was written, but the garbage collection after it failed; unnamed packages
    /// stay until the next open or collection.
    CollectFailed {
        /// The failure.
        error: StoreError,
    },
}

/// The result of [`Store::choose_launch`].
#[derive(Debug)]
pub struct LaunchChoice {
    /// What to run.
    pub launch: Launch,
    /// What was skipped, dropped, rejected or failed on the way, in order.
    pub events: Vec<LaunchEvent>,
}

impl Role {
    fn sequence(self, state: &State) -> Option<u64> {
        match self {
            Self::Trial => state.trial.map(|trial| trial.sequence),
            Self::Current => state.current,
            Self::Previous => state.previous,
        }
    }

    fn clear(self, state: &mut State) {
        match self {
            Self::Trial => state.trial = None,
            Self::Current => state.current = None,
            Self::Previous => state.previous = None,
        }
    }

    fn launch(self, package: LaunchPackage) -> Launch {
        match self {
            Self::Trial => Launch::Trial(package),
            Self::Current => Launch::Current(package),
            Self::Previous => Launch::Previous(package),
        }
    }
}

impl Launch {
    /// The stored package's sequence; `None` for the embedded bundle.
    fn sequence(&self) -> Option<u64> {
        match self {
            Self::Trial(package) | Self::Current(package) | Self::Previous(package) => {
                Some(package.sequence())
            }
            Self::Embedded => None,
        }
    }
}

impl Store {
    /// Chooses what this launch runs, given the sequence of the bundle embedded in the
    /// runner binary and the runner's trust.
    ///
    /// In order:
    /// 1. A corrupt state is replaced by a fresh one ([`LaunchEvent::Recovered`]) and the
    ///    launch runs the embedded bundle.
    /// 2. A trial launched [`MAX_TRIAL_LAUNCHES`] times is rejected. Otherwise it runs if it
    ///    is above `embedded_sequence` and passes the launch check
    ///    ([`Store::package_for_launch`]), after its launch count is raised by one on
    ///    storage, so a crash during the run is counted.
    /// 3. Otherwise `current`, then `previous`, runs if it is above `embedded_sequence` and
    ///    passes the launch check. Packages after the chosen one are checked to be above the
    ///    embedded sequence and present (not opened: they are not run).
    /// 4. Otherwise the embedded bundle runs.
    ///
    /// Every package that fails is dropped from the state; a dropped `current` is replaced
    /// by `previous`, so the next commit keeps it as the fallback. When anything changed,
    /// the state is written once and garbage is collected. A launch of `current` or
    /// `previous` with nothing dropped writes and removes nothing.
    ///
    /// The chosen package is then kept by every collection for this store's life (see
    /// [`Store`]), whatever verdict is recorded.
    ///
    /// Never fails: every failure is an event and the embedded bundle is the floor.
    pub fn choose_launch(&mut self, embedded_sequence: u64, trust: &Trust) -> LaunchChoice {
        let mut events = Vec::new();
        let launch = match std::mem::replace(&mut self.loaded, LoadedState::Absent) {
            LoadedState::Corrupt(error) => {
                self.recover(error, embedded_sequence, &mut events);
                Launch::Embedded
            }
            LoadedState::Absent => {
                self.choose_from(State::EMPTY, embedded_sequence, trust, &mut events)
            }
            LoadedState::Read(state) => {
                self.loaded = LoadedState::Read(state);
                self.choose_from(state, embedded_sequence, trust, &mut events)
            }
        };
        self.running = launch.sequence();
        LaunchChoice { launch, events }
    }

    /// [`Self::choose_launch`] for a readable state.
    fn choose_from(
        &mut self,
        state: State,
        embedded: u64,
        trust: &Trust,
        events: &mut Vec<LaunchEvent>,
    ) -> Launch {
        let mut next = state;
        let mut chosen = None;
        if let Some(trial) = state.trial {
            if trial.launches >= MAX_TRIAL_LAUNCHES {
                next.trial = None;
                events.push(LaunchEvent::TrialRejected {
                    sequence: trial.sequence,
                    launches: trial.launches,
                });
            } else {
                match self.candidate(trial.sequence, embedded, trust) {
                    Ok(package) => {
                        next.trial = Some(Trial {
                            launches: trial.launches + 1,
                            ..trial
                        });
                        chosen = Some(Launch::Trial(package));
                    }
                    Err(reason) => {
                        drop_role(&mut next, Role::Trial, trial.sequence, reason, events);
                    }
                }
            }
        }
        for role in [Role::Current, Role::Previous] {
            let Some(sequence) = role.sequence(&state) else {
                continue;
            };
            let checked = if chosen.is_some() {
                self.present(sequence, embedded)
            } else {
                self.candidate(sequence, embedded, trust)
                    .map(|package| chosen = Some(role.launch(package)))
            };
            if let Err(reason) = checked {
                drop_role(&mut next, role, sequence, reason, events);
            }
        }
        if state.current.is_some() && next.current.is_none() {
            next.current = next.previous.take();
        }
        if next != state {
            match self.write_checked_state(next) {
                Ok(()) => {
                    if let Err(error) = self.gc() {
                        events.push(LaunchEvent::CollectFailed { error });
                    }
                }
                Err(failure) => {
                    events.push(LaunchEvent::WriteFailed {
                        error: failure.error,
                    });
                    if let Some(Launch::Trial(package)) = &chosen {
                        events.push(LaunchEvent::TrialNotCounted {
                            sequence: package.sequence(),
                        });
                        let fallback = State {
                            trial: None,
                            ..next
                        };
                        chosen = self.first_verified(&fallback, embedded, trust, events);
                    }
                }
            }
        }
        chosen.unwrap_or(Launch::Embedded)
    }

    /// `current`, then `previous`, of `state`: the first that is above `embedded` and
    /// passes the launch check. Failures are reported, not written.
    fn first_verified(
        &self,
        state: &State,
        embedded: u64,
        trust: &Trust,
        events: &mut Vec<LaunchEvent>,
    ) -> Option<Launch> {
        for role in [Role::Current, Role::Previous] {
            let Some(sequence) = role.sequence(state) else {
                continue;
            };
            match self.candidate(sequence, embedded, trust) {
                Ok(package) => return Some(role.launch(package)),
                Err(reason) => events.push(LaunchEvent::Dropped {
                    role,
                    sequence,
                    reason,
                }),
            }
        }
        None
    }

    /// The package `sequence`, checked for launch, if it may run with this embedded
    /// sequence.
    fn candidate(
        &self,
        sequence: u64,
        embedded: u64,
        trust: &Trust,
    ) -> Result<LaunchPackage, DropReason> {
        if sequence <= embedded {
            return Err(DropReason::NotAboveEmbedded { embedded });
        }
        self.package_for_launch(sequence, trust)
            .map_err(DropReason::Invalid)
    }

    /// Whether the package `sequence` could be a fallback: above `embedded`, and a
    /// directory (not a symlink) in `packages/`, which is what a state write requires.
    fn present(&self, sequence: u64, embedded: u64) -> Result<(), DropReason> {
        if sequence <= embedded {
            return Err(DropReason::NotAboveEmbedded { embedded });
        }
        self.packages
            .open_directory(&sequence.to_string())
            .map(drop)
            .map_err(|error| DropReason::Invalid(InstalledError::Open { sequence, error }))
    }

    /// Replaces the corrupt state with a fresh one whose `highest` is the largest sequence
    /// still evidenced: the embedded one and every directory in `packages/` named by a
    /// canonical sequence. Then collects garbage, which removes every package.
    fn recover(&mut self, error: StateError, embedded: u64, events: &mut Vec<LaunchEvent>) {
        let highest = match self.highest_installed() {
            Ok(installed) => installed.max(embedded),
            Err(failure) => {
                self.loaded = LoadedState::Corrupt(error);
                events.push(LaunchEvent::RecoveryFailed { error: failure });
                return;
            }
        };
        let fresh = State {
            highest,
            ..State::EMPTY
        };
        match self.write_checked_state(fresh) {
            Ok(()) => events.push(LaunchEvent::Recovered { error, highest }),
            Err(failure) if failure.renamed => {
                events.push(LaunchEvent::Recovered { error, highest });
                events.push(LaunchEvent::WriteFailed {
                    error: failure.error,
                });
            }
            Err(failure) => {
                // Nothing was replaced, so the store is as corrupt as before.
                self.loaded = LoadedState::Corrupt(error);
                events.push(LaunchEvent::RecoveryFailed {
                    error: failure.error,
                });
                return;
            }
        }
        if let Err(error) = self.gc() {
            events.push(LaunchEvent::CollectFailed { error });
        }
    }

    /// The largest sequence that names a directory in `packages/` (0 if none). Only the
    /// canonical decimal name counts (`7`, not `07` or `+7`), as only it is ever installed.
    fn highest_installed(&self) -> Result<u64, StoreError> {
        let listed = remove::list(self.packages.handle()).map_err(failed(Operation::List))?;
        Ok(listed
            .iter()
            .filter(|entry| entry.is_directory())
            .filter_map(|entry| sequence_name(entry.name.to_bytes()))
            .max()
            .unwrap_or(0))
    }
}

/// Clears `role` in `next` and reports the drop.
fn drop_role(
    next: &mut State,
    role: Role,
    sequence: u64,
    reason: DropReason,
    events: &mut Vec<LaunchEvent>,
) {
    role.clear(next);
    events.push(LaunchEvent::Dropped {
        role,
        sequence,
        reason,
    });
}

/// The sequence `name` is the canonical decimal name of, if any.
fn sequence_name(name: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(name).ok()?;
    let sequence: u64 = text.parse().ok()?;
    (sequence.to_string() == text).then_some(sequence)
}

#[cfg(test)]
mod tests;
