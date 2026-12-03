//! The store's `state.json`: which installed packages are current, previous and on trial,
//! and the sequence floor. Strict, bounded decoding with errors that name the field.

use std::fmt;
use std::io;

use thiserror::Error;

use crate::json::{self, Json, KeyProblem, keys};
use crate::manifest::Expected;
use crate::package::OpenError;

/// The only state format this crate reads or writes; any other value rejects.
pub const STATE_FORMAT: u64 = 1;

/// Largest `state.json` accepted. The longest state this crate writes (every sequence at
/// `u64::MAX`) is under 200 bytes; anything larger was not written by it.
pub const MAX_STATE_BYTES: u64 = 1024;

/// A package on trial: installed, not yet known to be healthy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trial {
    /// The installed package's signed sequence.
    pub sequence: u64,
    /// Launches of this package that started and did not end in a verdict.
    pub launches: u32,
}

/// What the store records between launches.
///
/// Every sequence it names (`current`, `previous`, `trial`) is at most `highest`, and no two
/// name the same sequence; [`State::check`] enforces both, on read and before every write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct State {
    /// The package that last proved healthy.
    pub current: Option<u64>,
    /// The healthy package before `current`, kept as a fallback.
    pub previous: Option<u64>,
    /// The newest installed package, until it proves healthy or bad.
    pub trial: Option<Trial>,
    /// The highest sequence ever installed or rejected; a new package must exceed it, so
    /// an old or replayed package is never installed again. `0` in an empty store, so a
    /// published sequence starts at 1.
    pub highest: u64,
}

/// A `state.json` field, named the way it is spelled there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateField {
    /// The top-level object.
    Root,
    /// `format`.
    Format,
    /// `current`.
    Current,
    /// `previous`.
    Previous,
    /// `trial`.
    Trial,
    /// `trial.sequence`.
    TrialSequence,
    /// `trial.launches`.
    TrialLaunches,
    /// `highest`.
    Highest,
}

impl fmt::Display for StateField {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Root => "the state",
            Self::Format => "format",
            Self::Current => "current",
            Self::Previous => "previous",
            Self::Trial => "trial",
            Self::TrialSequence => "trial.sequence",
            Self::TrialLaunches => "trial.launches",
            Self::Highest => "highest",
        })
    }
}

/// Why `state.json` could not be read as a format 1 state. File text is never echoed.
#[derive(Debug, Error)]
pub enum StateError {
    /// `state.json` is a symlink, a directory or another non-regular file, or failed to open.
    #[error("state.json could not be opened: {0}")]
    Open(OpenError),
    /// `state.json` exceeds [`MAX_STATE_BYTES`].
    #[error("state.json exceeds {MAX_STATE_BYTES} bytes")]
    TooLarge,
    /// Reading `state.json` failed.
    #[error("state.json could not be read: {0}")]
    Read(io::Error),
    /// The bytes are not one UTF-8 JSON document.
    #[error("state.json is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// An object names the same key twice.
    #[error("{object} has a duplicate key")]
    DuplicateKey {
        /// The object with the duplicate.
        object: StateField,
    },
    /// An object has a key format 1 does not define.
    #[error("{object} has an unknown key")]
    UnknownKey {
        /// The object with the unknown key.
        object: StateField,
    },
    /// A required key is absent (`null` must be written, not omitted).
    #[error("{field} is missing")]
    Missing {
        /// The absent field.
        field: StateField,
    },
    /// A field has the wrong JSON type.
    #[error("{field} must be {expected}")]
    WrongType {
        /// The mistyped field.
        field: StateField,
        /// The type it must have.
        expected: Expected,
    },
    /// `format` is not [`STATE_FORMAT`].
    #[error("state format {found} is not supported")]
    UnsupportedFormat {
        /// The format the file states.
        found: u64,
    },
    /// `trial.launches` does not fit a `u32`.
    #[error("{field} is out of range")]
    OutOfRange {
        /// The field.
        field: StateField,
    },
    /// A named sequence exceeds `highest`.
    #[error("{field} is above highest")]
    AboveHighest {
        /// `current`, `previous` or `trial.sequence`.
        field: StateField,
    },
    /// Two fields name the same sequence.
    #[error("{field} repeats a sequence named before it")]
    Repeated {
        /// The later of the two fields, in `current`, `previous`, `trial` order.
        field: StateField,
    },
}

impl From<KeyProblem<StateField>> for StateError {
    fn from(problem: KeyProblem<StateField>) -> Self {
        match problem {
            KeyProblem::Duplicate { object } => Self::DuplicateKey { object },
            KeyProblem::Unknown { object } => Self::UnknownKey { object },
            KeyProblem::Missing { field } => Self::Missing { field },
        }
    }
}

impl State {
    /// The state of a store with nothing installed.
    pub const EMPTY: Self = Self {
        current: None,
        previous: None,
        trial: None,
        highest: 0,
    };

    /// The sequences this state keeps a package for, in `current`, `previous`, `trial` order.
    pub fn named(&self) -> impl Iterator<Item = u64> {
        [
            self.current,
            self.previous,
            self.trial.map(|trial| trial.sequence),
        ]
        .into_iter()
        .flatten()
    }

    /// Whether this state keeps the package with `sequence`.
    #[must_use]
    pub fn names(&self, sequence: u64) -> bool {
        self.named().any(|named| named == sequence)
    }

    /// Checks that every named sequence is at most `highest` and none repeats.
    ///
    /// # Errors
    /// Returns [`StateError::AboveHighest`] or [`StateError::Repeated`] for the first field
    /// that breaks a rule.
    pub fn check(&self) -> Result<(), StateError> {
        let fields = [
            (StateField::Current, self.current),
            (StateField::Previous, self.previous),
            (
                StateField::TrialSequence,
                self.trial.map(|trial| trial.sequence),
            ),
        ];
        for (index, (field, sequence)) in fields.iter().enumerate() {
            let Some(sequence) = sequence else { continue };
            if *sequence > self.highest {
                return Err(StateError::AboveHighest { field: *field });
            }
            if fields
                .iter()
                .take(index)
                .any(|(_, earlier)| *earlier == Some(*sequence))
            {
                return Err(StateError::Repeated { field: *field });
            }
        }
        Ok(())
    }

    /// Decodes `state.json` bytes, enforcing every format rule and [`Self::check`].
    ///
    /// # Errors
    /// Returns the first rule the bytes break.
    pub fn decode(bytes: &[u8]) -> Result<Self, StateError> {
        if bytes.len() as u64 > MAX_STATE_BYTES {
            return Err(StateError::TooLarge);
        }
        let root = object(json::parse(bytes)?, StateField::Root)?;
        let [format, current, previous, trial, highest] = keys(
            root,
            ["format", "current", "previous", "trial", "highest"],
            StateField::Root,
        )?;
        // Format first, so a newer format with new keys reports itself rather than a key.
        let format = unsigned(&format.take(StateField::Format)?, StateField::Format)?;
        if format != STATE_FORMAT {
            return Err(StateError::UnsupportedFormat { found: format });
        }
        let current = nullable_unsigned(&current.value(StateField::Current)?, StateField::Current)?;
        let previous =
            nullable_unsigned(&previous.value(StateField::Previous)?, StateField::Previous)?;
        let trial = match trial.value(StateField::Trial)? {
            Json::Null => None,
            Json::Object(entries) => {
                let [sequence, launches] =
                    keys(entries, ["sequence", "launches"], StateField::Trial)?;
                let sequence = unsigned(
                    &sequence.value(StateField::TrialSequence)?,
                    StateField::TrialSequence,
                )?;
                let launches = unsigned(
                    &launches.value(StateField::TrialLaunches)?,
                    StateField::TrialLaunches,
                )?;
                let launches = u32::try_from(launches).map_err(|_| StateError::OutOfRange {
                    field: StateField::TrialLaunches,
                })?;
                Some(Trial { sequence, launches })
            }
            _ => {
                return Err(StateError::WrongType {
                    field: StateField::Trial,
                    expected: Expected::ObjectOrNull,
                });
            }
        };
        let highest = unsigned(&highest.value(StateField::Highest)?, StateField::Highest)?;
        let state = Self {
            current,
            previous,
            trial,
            highest,
        };
        state.check()?;
        Ok(state)
    }

    /// The exact bytes this state is written as: one line of JSON with every key present.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let sequence = |value: Option<u64>| {
            value.map_or_else(|| "null".to_owned(), |sequence| sequence.to_string())
        };
        let trial = self.trial.map_or_else(
            || "null".to_owned(),
            |trial| {
                format!(
                    "{{\"sequence\":{},\"launches\":{}}}",
                    trial.sequence, trial.launches
                )
            },
        );
        format!(
            "{{\"format\":{STATE_FORMAT},\"current\":{},\"previous\":{},\"trial\":{trial},\"highest\":{}}}\n",
            sequence(self.current),
            sequence(self.previous),
            self.highest
        )
        .into_bytes()
    }
}

fn object(value: Json, field: StateField) -> Result<Vec<(String, Json)>, StateError> {
    match value {
        Json::Object(entries) => Ok(entries),
        _ => Err(StateError::WrongType {
            field,
            expected: Expected::Object,
        }),
    }
}

fn unsigned(value: &Json, field: StateField) -> Result<u64, StateError> {
    match value {
        Json::Unsigned(number) => Ok(*number),
        _ => Err(StateError::WrongType {
            field,
            expected: Expected::UnsignedInteger,
        }),
    }
}

fn nullable_unsigned(value: &Json, field: StateField) -> Result<Option<u64>, StateError> {
    match value {
        Json::Null => Ok(None),
        Json::Unsigned(number) => Ok(Some(*number)),
        _ => Err(StateError::WrongType {
            field,
            expected: Expected::UnsignedIntegerOrNull,
        }),
    }
}

#[cfg(test)]
mod tests;
