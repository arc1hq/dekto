//! Recording a trial launch's verdict: commit, reject, or not count the launch.

use thiserror::Error;

use super::{Store, StoreError};
use crate::state::{State, Trial};

/// Why a trial's verdict was not recorded. Nothing was written.
#[derive(Debug, Error)]
pub enum TrialError {
    /// The state's trial is another package, or there is none.
    #[error("package {sequence} is not on trial")]
    NotOnTrial {
        /// The sequence the verdict is for.
        sequence: u64,
        /// The state's trial, if any.
        trial: Option<u64>,
    },
    /// The trial has no launch counted, so no launch of it can have a verdict.
    #[error("package {sequence} is on trial but no launch of it is counted")]
    NotLaunched {
        /// The sequence.
        sequence: u64,
    },
    /// The state is corrupt ([`StoreError::StateUnreadable`]) or could not be written. A
    /// [`super::Operation::SyncRoot`] failure comes after `state.json` was replaced.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// A verdict that was recorded.
#[derive(Debug)]
pub struct Concluded {
    /// The state written.
    pub state: State,
    /// Whether the garbage collection after the write succeeded; when it did not, unnamed
    /// packages stay until the next [`Store::gc`] or open.
    pub collected: Result<(), StoreError>,
}

impl Store {
    /// The trial `sequence` proved healthy: it becomes `current`, the old `current` becomes
    /// `previous`, and the trial ends. The old `previous` is collected.
    ///
    /// # Errors
    /// Returns [`TrialError::NotOnTrial`] or [`TrialError::NotLaunched`] (nothing written),
    /// or a store failure.
    pub fn commit_trial(&mut self, sequence: u64) -> Result<Concluded, TrialError> {
        self.conclude(sequence, |state, _| State {
            current: Some(sequence),
            previous: state.current,
            trial: None,
            highest: state.highest,
        })
    }

    /// The trial `sequence` proved bad: the trial ends and its package is collected.
    /// `highest` stays at or above `sequence` (every named sequence is at most `highest`),
    /// so it is never installed again.
    ///
    /// # Errors
    /// As [`Self::commit_trial`].
    pub fn reject_trial(&mut self, sequence: u64) -> Result<Concluded, TrialError> {
        self.conclude(sequence, |state, _| State {
            trial: None,
            ..state
        })
    }

    /// The trial `sequence`'s launch showed nothing (a clean quit before its first commit):
    /// the launch is not counted, and the trial stays for the next launch.
    ///
    /// # Errors
    /// As [`Self::commit_trial`].
    pub fn inconclusive_trial(&mut self, sequence: u64) -> Result<Concluded, TrialError> {
        self.conclude(sequence, |state, trial| State {
            trial: Some(Trial {
                // `conclude` refuses a trial with no launch counted.
                launches: trial.launches.saturating_sub(1),
                ..trial
            }),
            ..state
        })
    }

    /// Checks that `sequence` is the trial and has a launch counted, writes `next` of the
    /// state once, then collects garbage.
    fn conclude(
        &mut self,
        sequence: u64,
        next: impl FnOnce(State, Trial) -> State,
    ) -> Result<Concluded, TrialError> {
        let state = self.state().map_err(|_| StoreError::StateUnreadable)?;
        let trial = match state.trial {
            Some(trial) if trial.sequence == sequence => trial,
            other => {
                return Err(TrialError::NotOnTrial {
                    sequence,
                    trial: other.map(|trial| trial.sequence),
                });
            }
        };
        if trial.launches == 0 {
            return Err(TrialError::NotLaunched { sequence });
        }
        let written = next(state, trial);
        self.write_state(written)?;
        Ok(Concluded {
            state: written,
            collected: self.gc(),
        })
    }
}

#[cfg(test)]
mod tests;
