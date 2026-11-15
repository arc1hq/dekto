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
        "usage: tansy-runner <bundle.js> [--title <text>] [--width <points>] [--height <points>] [--titlebar standard|transparent|transparent:<points>] [--timings] [--development]"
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
mod tests {
    use super::*;

    #[test]
    fn titlebar_accepted_forms_and_default() -> Result<(), UsageError> {
        use tansy_gpui::Titlebar;
        assert_eq!(
            Arguments::parse(["bundle"].map(Into::into))?
                .window
                .titlebar,
            Titlebar::Standard
        );
        for (value, expected) in [
            ("standard", Titlebar::Standard),
            ("transparent", Titlebar::Transparent { height: 52.0 }),
            ("transparent:28", Titlebar::Transparent { height: 28.0 }),
            ("transparent:96", Titlebar::Transparent { height: 96.0 }),
            ("transparent:40.5", Titlebar::Transparent { height: 40.5 }),
        ] {
            assert_eq!(
                Arguments::parse(["bundle", "--titlebar", value].map(Into::into))?
                    .window
                    .titlebar,
                expected
            );
        }
        Ok(())
    }

    #[test]
    fn titlebar_bad_values_and_repeated_flag() {
        for value in [
            "",
            "other",
            "standard:52",
            "transparent:",
            "transparent:52pt",
            "transparent:NaN",
            "transparent:inf",
            "transparent:-inf",
            "transparent:27.99",
            "transparent:96.01",
            "transparent:0",
            "transparent:52:52",
        ] {
            assert_eq!(
                Arguments::parse(["bundle", "--titlebar", value].map(Into::into)).err(),
                Some(UsageError::Titlebar)
            );
        }
        assert_eq!(
            Arguments::parse(["bundle", "--titlebar"].map(Into::into)).err(),
            Some(UsageError::Titlebar)
        );
        assert_eq!(
            Arguments::parse(
                [
                    "bundle",
                    "--titlebar",
                    "standard",
                    "--titlebar",
                    "transparent"
                ]
                .map(Into::into)
            )
            .err(),
            Some(UsageError::Syntax)
        );
        assert!(UsageError::Syntax.to_string().contains("--titlebar"));
    }
}
