//! The lines the CLI writes to the runner, read and validated.
use crate::{Load, SessionNumber};
use serde::Deserialize;
use std::{
    io::{BufRead, ErrorKind},
    num::NonZeroU64,
    path::PathBuf,
};

/// Bytes a line may have before its `\n`; a longer one is skipped.
pub(crate) const MAX_LINE_BYTES: usize = 65_536;

/// Characters of an unknown `type` that are repeated.
const SHOWN_CHARACTERS: usize = 64;

/// What the CLI asks for.
#[derive(Debug)]
pub(crate) enum Request {
    Load(Load),
    Quit,
}

/// Why a line asks for nothing.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Problem {
    #[error("it is over {MAX_LINE_BYTES} bytes")]
    Length,
    #[error("{0}")]
    Utf8(#[from] std::str::Utf8Error),
    #[error("it is not a JSON object")]
    NotObject,
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("unknown type {0:?}")]
    UnknownType(String),
    #[error("session {session} is not greater than {last}, the last one")]
    Order { session: u64, last: u64 },
}

/// The requests in a byte stream, one per line.
pub(crate) struct Requests<Input> {
    input: Input,
    line: Vec<u8>,
    /// The session of the last well-formed load.
    last: Option<SessionNumber>,
}

impl<Input: BufRead> Requests<Input> {
    pub(crate) fn new(input: Input) -> Self {
        Self {
            input,
            line: Vec::new(),
            last: None,
        }
    }

    /// Waits for the next line; `None` at the end of the input, which ends an unfinished
    /// line too.
    pub(crate) fn next(&mut self) -> Option<Result<Request, Problem>> {
        match self.read_line()? {
            Read::Whole => Some(self.parse()),
            Read::Skipped => Some(Err(Problem::Length)),
        }
    }

    /// Reads one line into `line`, or past one that is too long, which is not buffered.
    /// An input that fails has ended.
    fn read_line(&mut self) -> Option<Read> {
        self.line.clear();
        let mut skipping = false;
        loop {
            let available = match self.input.fill_buf() {
                Ok([]) => return None,
                Ok(available) => available,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return None,
            };
            let newline = available.iter().position(|byte| *byte == b'\n');
            let length = newline.unwrap_or(available.len());
            let part = available.get(..length).unwrap_or(available);
            skipping = skipping || self.line.len() + part.len() > MAX_LINE_BYTES;
            if !skipping {
                self.line.extend_from_slice(part);
            }
            self.input.consume(length + usize::from(newline.is_some()));
            if newline.is_some() {
                return Some(if skipping { Read::Skipped } else { Read::Whole });
            }
        }
    }

    fn parse(&mut self) -> Result<Request, Problem> {
        let text = std::str::from_utf8(&self.line)?;
        // Serde also reads a struct from an array of its members.
        if !text.trim_ascii_start().starts_with('{') {
            return Err(Problem::NotObject);
        }
        let kind: Kind = serde_json::from_str(text)?;
        match kind.name.as_str() {
            "quit" => Ok(Request::Quit),
            "load" => {
                let LoadLine {
                    session,
                    bundle,
                    assets,
                } = serde_json::from_str(text)?;
                let session = SessionNumber::new(session);
                if let Some(last) = self.last
                    && session <= last
                {
                    return Err(Problem::Order {
                        session: session.get(),
                        last: last.get(),
                    });
                }
                self.last = Some(session);
                Ok(Request::Load(Load {
                    session,
                    bundle,
                    assets,
                }))
            }
            unknown => Err(Problem::UnknownType(
                unknown.chars().take(SHOWN_CHARACTERS).collect(),
            )),
        }
    }
}

enum Read {
    Whole,
    Skipped,
}

#[derive(Deserialize)]
struct Kind {
    #[serde(rename = "type")]
    name: String,
}

#[derive(Deserialize)]
struct LoadLine {
    session: NonZeroU64,
    bundle: PathBuf,
    assets: Option<PathBuf>,
}

#[cfg(test)]
mod tests;
