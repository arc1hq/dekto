//! Trying the installed trial in an app that is already running, as its next launch would:
//! the launch is counted on storage first, then the package gets the launch check.

use thiserror::Error;

use super::{InstalledError, Store, StoreError};
use crate::package::LaunchPackage;
use crate::state::{State, Trial};
use crate::store::MAX_TRIAL_LAUNCHES;
use crate::trust::Trust;

/// Why the trial was not tried now. Nothing runs; the store is as the variant says.
#[derive(Debug, Error)]
pub enum ApplyError {
    /// The state's trial is another package, or there is none. Nothing was written.
    #[error("package {sequence} is not on trial")]
    NotOnTrial {
        /// The sequence asked for.
        sequence: u64,
        /// The state's trial, if any.
        trial: Option<u64>,
    },
    /// The trial was already launched [`MAX_TRIAL_LAUNCHES`] times without a verdict; the
    /// next launch rejects it. Nothing was written.
    #[error("package {sequence} was already launched {launches} times without a verdict")]
    Exhausted {
        /// The trial's sequence.
        sequence: u64,
        /// Its counted launches.
        launches: u32,
    },
    /// The trial is not above the embedded bundle's sequence, so it may never run. Nothing
    /// was written.
    #[error("package {sequence} is not above the embedded package {embedded}")]
    NotAboveEmbedded {
        /// The trial's sequence.
        sequence: u64,
        /// The embedded bundle's sequence.
        embedded: u64,
    },
    /// The launch could not be counted, so a crash while it runs would not be seen. A
    /// [`super::Operation::SyncRoot`] failure comes after `state.json` was replaced, so the
    /// launch may still be counted, which only rejects the trial sooner.
    #[error("its launch could not be counted: {0}")]
    NotCounted(StoreError),
    /// The launch was counted, and then the package failed its launch check. The count
    /// stays, as for a launch that died; the next launch's choice drops the package.
    #[error(transparent)]
    Invalid(InstalledError),
    /// The state is corrupt ([`StoreError::StateUnreadable`]). Nothing was written.
    #[error(transparent)]
    Store(StoreError),
}

impl Store {
    /// Tries the trial `sequence` now, in a process that is already running another
    /// package, exactly as [`Store::choose_launch`] would try it at a launch: it must be the
    /// state's trial, launched fewer than [`MAX_TRIAL_LAUNCHES`] times and above
    /// `embedded_sequence`; its launch count is then raised by one on storage, and only then
    /// is it opened with the launch check ([`Store::package_for_launch`]).
    ///
    /// On success the package is the one this store runs: every collection keeps it while
    /// the store is open, whatever verdict is recorded, as for the package a launch chose.
    /// Run it under a [`crate::TrialMonitor`] and record its verdict.
    ///
    /// # Errors
    /// Returns why the trial was not tried; [`ApplyError`] says what was written.
    pub fn apply_trial(
        &mut self,
        sequence: u64,
        embedded_sequence: u64,
        trust: &Trust,
    ) -> Result<LaunchPackage, ApplyError> {
        let state = self
            .state()
            .map_err(|_| ApplyError::Store(StoreError::StateUnreadable))?;
        let trial = match state.trial {
            Some(trial) if trial.sequence == sequence => trial,
            other => {
                return Err(ApplyError::NotOnTrial {
                    sequence,
                    trial: other.map(|trial| trial.sequence),
                });
            }
        };
        if trial.launches >= MAX_TRIAL_LAUNCHES {
            return Err(ApplyError::Exhausted {
                sequence,
                launches: trial.launches,
            });
        }
        if sequence <= embedded_sequence {
            return Err(ApplyError::NotAboveEmbedded {
                sequence,
                embedded: embedded_sequence,
            });
        }
        self.write_state(State {
            trial: Some(Trial {
                launches: trial.launches + 1,
                ..trial
            }),
            ..state
        })
        .map_err(ApplyError::NotCounted)?;
        let package = self
            .package_for_launch(sequence, trust)
            .map_err(ApplyError::Invalid)?;
        self.running = Some(sequence);
        Ok(package)
    }
}

#[cfg(test)]
mod tests;
