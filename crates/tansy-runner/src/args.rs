use std::{ffi::OsString, path::PathBuf};

/// What a command line asks for.
#[derive(Debug)]
pub enum Command {
    /// Run one bundle.
    Run(Arguments),
    /// Run the bundles that `tansy dev` names on stdin, one after another in this window.
    Dev(tansy_gpui::Options),
    /// Print the runner's versions.
    Version {
        /// As one line of JSON.
        json: bool,
    },
}

impl Command {
    /// Parses arguments excluding the executable name, preserving non-UTF-8 bundle paths.
    ///
    /// # Errors
    /// Returns a typed usage error for missing, repeated or invalid options.
    pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Self, UsageError> {
        let mut arguments = arguments.into_iter().peekable();
        let first = arguments.peek().ok_or(UsageError::Syntax)?;
        if first == "--dev" {
            let flags = Flags::parse(arguments.skip(1), Mode::Dev)?;
            return Ok(Self::Dev(flags.window));
        }
        if first == "--version" {
            let rest: Vec<_> = arguments.skip(1).collect();
            return match rest.as_slice() {
                [] => Ok(Self::Version { json: false }),
                [flag] if flag == "--json" => Ok(Self::Version { json: true }),
                _ => Err(UsageError::Syntax),
            };
        }
        Arguments::parse(arguments).map(Self::Run)
    }
}

/// Validated command-line configuration.
#[derive(Debug)]
pub struct Arguments {
    /// Classic-script bundle path.
    pub bundle: PathBuf,
    /// Native window configuration.
    pub window: tansy_gpui::Options,
    /// Enable commit latency measurement.
    pub timings: bool,
    /// Use the larger development heap for React debug bundles.
    pub development: bool,
}

/// Selects only the explicitly requested heap budget.
pub(crate) fn limits(development: bool) -> tansy_js::Limits {
    if development {
        tansy_js::Limits::development()
    } else {
        tansy_js::Limits::default()
    }
}

/// Parse failures and help requests, distinguished for conventional exit statuses.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum UsageError {
    /// Missing bundle, unknown flag, or missing option value.
    #[error(
        "usage: tansy-runner <bundle.js> [--title <text>] [--width <points>] [--height <points>] [--titlebar standard|transparent|transparent:<points>] [--timings] [--development]\n       tansy-runner --dev [--title <text>] [--width <points>] [--height <points>] [--titlebar standard|transparent|transparent:<points>]\n       tansy-runner --version [--json]"
    )]
    Syntax,
    /// A dimension must be positive and finite.
    #[error("{0} must be finite positive points")]
    Dimension(Dimension),
    /// Invalid native titlebar style or height.
    #[error(
        "titlebar must be standard, transparent, or transparent:<points> (28..=96; default 52)"
    )]
    Titlebar,
    /// Explicit help request; the binary prints usage and succeeds.
    #[error("help requested")]
    Help,
    /// A measurement counts one session's batches, and `--dev` runs many.
    #[error("--timings cannot be used with --dev")]
    DevTimings,
}

impl Arguments {
    /// Parses arguments excluding the executable name, preserving non-UTF-8 bundle paths.
    ///
    /// # Errors
    /// Returns a typed usage error for missing, repeated or invalid options.
    pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Self, UsageError> {
        let mut arguments = arguments.into_iter();
        let bundle = arguments.next().ok_or(UsageError::Syntax)?;
        if bundle == "--help" {
            return Err(UsageError::Help);
        }
        if bundle.to_string_lossy().starts_with('-') {
            return Err(UsageError::Syntax);
        }
        let flags = Flags::parse(arguments, Mode::Run)?;
        Ok(Self {
            bundle: bundle.into(),
            window: flags.window,
            timings: flags.timings,
            development: flags.development,
        })
    }
}

/// Which command the flags belong to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Run,
    Dev,
}

#[derive(Default)]
struct Flags {
    window: tansy_gpui::Options,
    timings: bool,
    development: bool,
}

impl Flags {
    fn parse(
        mut arguments: impl Iterator<Item = OsString>,
        mode: Mode,
    ) -> Result<Self, UsageError> {
        let mut result = Self::default();
        let mut seen = std::collections::HashSet::new();
        while let Some(argument) = arguments.next() {
            if !seen.insert(argument.clone()) {
                return Err(UsageError::Syntax);
            }
            let flag = argument.to_str().ok_or(UsageError::Syntax)?;
            match flag {
                "--help" => return Err(UsageError::Help),
                "--timings" if mode == Mode::Dev => return Err(UsageError::DevTimings),
                "--timings" => result.timings = true,
                "--development" if mode == Mode::Run => result.development = true,
                "--title" => {
                    result.window.title = arguments
                        .next()
                        .and_then(|value| value.into_string().ok())
                        .ok_or(UsageError::Syntax)?;
                }
                "--titlebar" => {
                    let value = arguments.next().ok_or(UsageError::Titlebar)?;
                    result.window.titlebar =
                        parse_titlebar(value.to_str().ok_or(UsageError::Titlebar)?)?;
                }
                "--width" | "--height" => {
                    let value = arguments
                        .next()
                        .and_then(|value| value.into_string().ok())
                        .and_then(|value| value.parse::<f32>().ok())
                        .filter(|value| value.is_finite() && *value > 0.0)
                        .ok_or_else(|| {
                            UsageError::Dimension(if flag == "--width" {
                                Dimension::Width
                            } else {
                                Dimension::Height
                            })
                        })?;
                    if flag == "--width" {
                        result.window.width = value;
                    } else {
                        result.window.height = value;
                    }
                }
                _ => return Err(UsageError::Syntax),
            }
        }
        Ok(result)
    }
}

/// Logical window dimension named in a usage error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dimension {
    /// Horizontal extent.
    Width,
    /// Vertical extent.
    Height,
}

impl std::fmt::Display for Dimension {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Width => "width",
            Self::Height => "height",
        })
    }
}

fn parse_titlebar(value: &str) -> Result<tansy_gpui::Titlebar, UsageError> {
    let titlebar = match value {
        "standard" => tansy_gpui::Titlebar::Standard,
        "transparent" => tansy_gpui::Titlebar::Transparent { height: 52.0 },
        _ => tansy_gpui::Titlebar::Transparent {
            height: value
                .strip_prefix("transparent:")
                .and_then(|height| height.parse().ok())
                .ok_or(UsageError::Titlebar)?,
        },
    };
    titlebar.validate().map_err(|_| UsageError::Titlebar)?;
    Ok(titlebar)
}

#[cfg(test)]
mod tests;
