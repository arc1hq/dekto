use std::path::PathBuf;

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

/// Parse failures and help requests, distinguished for conventional exit statuses.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum UsageError {
    /// Missing bundle, unknown flag, or missing option value.
    #[error(
        "usage: tansy-runner <bundle.js> [--title <text>] [--width <points>] [--height <points>] [--timings] [--development]"
    )]
    Syntax,
    /// A dimension must be positive and finite.
    #[error("{0} must be finite positive points")]
    Dimension(Dimension),
    /// Explicit help request; the binary prints usage and succeeds.
    #[error("help requested")]
    Help,
}

impl Arguments {
    /// Selects only the explicitly requested heap budget.
    pub(crate) fn limits(&self) -> tansy_js::Limits {
        if self.development {
            tansy_js::Limits::development()
        } else {
            tansy_js::Limits::default()
        }
    }

    /// Parses arguments excluding the executable name, preserving non-UTF-8 bundle paths.
    ///
    /// # Errors
    /// Returns a typed usage error for missing, repeated or invalid options.
    pub fn parse(
        arguments: impl IntoIterator<Item = std::ffi::OsString>,
    ) -> Result<Self, UsageError> {
        let mut arguments = arguments.into_iter();
        let bundle = arguments.next().ok_or(UsageError::Syntax)?;
        if bundle == "--help" {
            return Err(UsageError::Help);
        }
        if bundle.to_string_lossy().starts_with('-') {
            return Err(UsageError::Syntax);
        }
        let mut result = Self {
            bundle: bundle.into(),
            window: tansy_gpui::Options::default(),
            timings: false,
            development: false,
        };
        let mut seen = std::collections::HashSet::new();
        while let Some(argument) = arguments.next() {
            if !seen.insert(argument.clone()) {
                return Err(UsageError::Syntax);
            }
            let flag = argument.to_str().ok_or(UsageError::Syntax)?;
            match flag {
                "--help" => return Err(UsageError::Help),
                "--timings" => result.timings = true,
                "--development" => result.development = true,
                "--title" => {
                    result.window.title = arguments
                        .next()
                        .and_then(|value| value.into_string().ok())
                        .ok_or(UsageError::Syntax)?;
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
