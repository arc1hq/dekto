use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
};

mod location;
pub(crate) use location::{AppDirectory, app_directory};
pub use location::{StorageLocation, StorageUnavailable};

/// What a command line asks for.
#[derive(Debug)]
pub enum Command {
    /// Run one bundle.
    Run(Arguments),
    /// Run the bundles that `dekto dev` names on stdin, one after another in this window.
    Dev(DevArguments),
    /// Print the runner's versions.
    Version {
        /// As one line of JSON.
        json: bool,
    },
    /// Print what the registered native modules declare, as one line of JSON (format 1 of
    /// docs/dev.md "Module types"), and open no window.
    ModuleTypes,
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
            return Ok(Self::Dev(DevArguments {
                window: dekto_gpui::Options {
                    // A click on a notification a dev run left would start the dev app's
                    // bundle with no arguments, which only prints the usage (ntf-6).
                    remove_delivered_notifications_at_quit: true,
                    ..flags.window
                },
                app: flags.app,
            }));
        }
        if first == "--version" {
            let rest: Vec<_> = arguments.skip(1).collect();
            return match rest.as_slice() {
                [] => Ok(Self::Version { json: false }),
                [flag] if flag == "--json" => Ok(Self::Version { json: true }),
                _ => Err(UsageError::Syntax),
            };
        }
        if first == "--module-types" {
            return match arguments.nth(1) {
                None => Ok(Self::ModuleTypes),
                Some(_) => Err(UsageError::Syntax),
            };
        }
        Arguments::parse(arguments).map(Self::Run)
    }
}

/// Validated command-line configuration.
#[derive(Debug)]
pub struct Arguments {
    /// Classic-script bundle path; with [`Arguments::updates`], the embedded update
    /// package's directory.
    pub bundle: PathBuf,
    /// Native window configuration. Its `app_name` is not read: the run names the app as
    /// [`Arguments::app_name`] says.
    pub window: dekto_gpui::Options,
    /// The app's name in the default menu bar, as a packaged app's `launch.json` states it;
    /// `None`, as on the command line, names it from the executable's `<Name>.app`
    /// directory, else the window title, else `Dekto`.
    pub app_name: Option<String>,
    /// Enable commit latency measurement.
    pub timings: bool,
    /// Use the larger development heap for React debug bundles.
    pub development: bool,
    /// Where updates come from and what they must match; `None` runs the bundle as given.
    /// Boxed: most runs have none, and the key is large.
    pub updates: Option<Box<UpdateSettings>>,
    /// The app id stated apart from the update settings: `--app`'s, or a packaged app's
    /// `launch.json` `app` when it has no `updates`. With update settings it is `None` and
    /// their `app` is the run's id, so a run has one id; [`Arguments::app()`] reads either.
    pub(crate) app_without_updates: Option<dekto_updates::AppId>,
}

/// What `--dev` asks for: the window, and the app the bundles `dekto dev` loads belong to.
#[derive(Debug)]
pub struct DevArguments {
    /// Native window configuration. Its quit removes the app's delivered notifications
    /// ([`dekto_gpui::Options::remove_delivered_notifications_at_quit`]).
    pub window: dekto_gpui::Options,
    /// `--app`'s id, which `dekto dev` passes from package.json `"dekto".app`; `None` when
    /// it is not given.
    pub app: Option<dekto_updates::AppId>,
}

impl DevArguments {
    /// Where the bundles `dekto dev` loads keep the app's stored data, given the process's
    /// `HOME`: `<home>/Library/Application Support/<app id>/storage-dev`, apart from the
    /// packaged app's `storage`. Without `--app` there is none, whatever `home` is; with
    /// it, a `home` that is missing, empty, not UTF-8 or not absolute names none either.
    #[must_use]
    pub fn storage(&self, home: Option<&OsStr>) -> StorageLocation {
        StorageLocation::resolve(self.app.as_ref(), AppDirectory::StorageDev, home)
    }
}

/// The native update settings, given all together or not at all, and never by a bundle:
/// which app's packages to trust, the key they must be signed with, and the store.
#[derive(Debug, Clone)]
pub struct UpdateSettings {
    /// The app id every package's manifest must name.
    pub app: dekto_updates::AppId,
    /// The Ed25519 public key every package must be signed with.
    pub key: dekto_updates::PublicKey,
    /// Where the update store is.
    pub store: StoreLocation,
    /// Where to install newer packages from, checked once per launch that is not a trial;
    /// `None` installs nothing.
    pub source: Option<UpdateSource>,
}

/// Where a launch's update store is.
#[derive(Debug, Clone)]
pub enum StoreLocation {
    /// This directory, created when missing: `--update-store`'s, or a packaged app's under
    /// `HOME`.
    Directory(PathBuf),
    /// Nowhere: a packaged app's store is under `HOME`, which cannot name it. The launch
    /// treats it as a store that cannot be opened: the embedded package runs, and the
    /// reason is reported.
    Unavailable(HomeError),
}

/// Why `HOME` cannot name a directory of an app's own data: a packaged app's update store,
/// or the app's stored data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HomeError {
    /// `HOME` is not in the environment.
    #[error("HOME is not set")]
    Unset,
    /// `HOME` is the empty string.
    #[error("HOME is empty")]
    Empty,
    /// `HOME` is not UTF-8.
    #[error("HOME is not UTF-8")]
    NotUtf8,
    /// `HOME` does not start with `/`.
    #[error("HOME is not an absolute path")]
    Relative,
}

/// An update source: a local directory, or an `https://` URL serving the same layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateSource {
    /// A local directory, read as `dekto publish` writes it.
    Directory(PathBuf),
    /// An `https://` URL, parsed by [`dekto_updates::HttpsSource::new`]; from the command
    /// line always with [`dekto_updates::HttpsConfig::default`]'s timeouts and Mozilla's
    /// roots.
    Https(dekto_updates::HttpsSource),
}

/// Selects only the explicitly requested heap budget.
pub(crate) fn limits(development: bool) -> dekto_js::Limits {
    if development {
        dekto_js::Limits::development()
    } else {
        dekto_js::Limits::default()
    }
}

/// Parse failures and help requests, distinguished for conventional exit statuses.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum UsageError {
    /// Missing bundle, unknown flag, or missing option value.
    #[error(
        "usage: dekto-runner <bundle.js> [--app <id>] [--title <text>] [--width <points>] [--height <points>] [--min-width <points>] [--min-height <points>] [--titlebar standard|transparent|transparent:<points>] [--menu-bar-app] [--timings] [--development]\n       dekto-runner <package dir> --update-app <id> --update-key <base64> --update-store <dir> [--update-source <dir>|<https://url>] [the flags above but --app]\n       dekto-runner --dev [--app <id>] [--title <text>] [--width <points>] [--height <points>] [--min-width <points>] [--min-height <points>] [--titlebar standard|transparent|transparent:<points>] [--menu-bar-app]\n       dekto-runner --version [--json]\n       dekto-runner --module-types"
    )]
    Syntax,
    /// A dimension must be positive and finite.
    #[error("{0} must be finite positive points")]
    Dimension(Dimension),
    /// A minimum size is larger than the initial size on its axis, whichever order the
    /// flags came in.
    #[error("{0}")]
    Minimum(dekto_gpui::MinimumSizeError),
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
    /// A bundle `dekto dev` loads replaces the session; it is not an update.
    #[error(
        "--update-app, --update-key, --update-store and --update-source cannot be used with --dev"
    )]
    DevUpdates,
    /// Only some of the update flags were given.
    #[error("--update-app, --update-key and --update-store are given together or not at all")]
    PartialUpdates,
    /// The `--update-app` value is not an app id.
    #[error("--update-app: {0}")]
    UpdateApp(dekto_updates::AppIdError),
    /// The `--app` value is not an app id, by the rule of `--update-app`.
    #[error("--app: {0}")]
    App(dekto_updates::AppIdError),
    /// `--app` was given with update settings, whose `--update-app` already names the app.
    #[error("--app cannot be used with --update-app, which names the app already")]
    AppWithUpdates,
    /// The `--update-key` value is not a usable Ed25519 public key.
    #[error("--update-key: {0}")]
    UpdateKey(dekto_updates::KeyError),
    /// The `--update-store` value is empty.
    #[error("--update-store needs a directory")]
    UpdateStore,
    /// `--update-source` was given without the update settings it installs under.
    #[error("--update-source needs --update-app, --update-key and --update-store")]
    SourceWithoutUpdates,
    /// The `--update-source` value is empty.
    #[error("--update-source needs a directory or an https:// URL")]
    UpdateSource,
    /// The `--update-source` value is a URL whose scheme is not `https` (`http://`,
    /// `file://`, any other `<scheme>://`).
    #[error(
        "--update-source takes a local directory or an https:// URL; no other URL scheme is supported"
    )]
    SourceScheme,
    /// The `--update-source` value is an `https://` URL that breaks a rule of
    /// [`dekto_updates::HttpsSource::new`].
    #[error("--update-source: {0}")]
    SourceUrl(dekto_updates::UrlError),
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
        if flags.app.is_some() && flags.update_app.is_some() {
            return Err(UsageError::AppWithUpdates);
        }
        let updates = match (flags.update_app, flags.update_key, flags.update_store) {
            (None, None, None) if flags.update_source.is_some() => {
                return Err(UsageError::SourceWithoutUpdates);
            }
            (None, None, None) => None,
            (Some(app), Some(key), Some(store)) => Some(Box::new(UpdateSettings {
                app,
                key,
                store: StoreLocation::Directory(store),
                source: flags.update_source,
            })),
            _ => return Err(UsageError::PartialUpdates),
        };
        Ok(Self {
            bundle: bundle.into(),
            window: flags.window,
            app_name: None,
            timings: flags.timings,
            development: flags.development,
            updates,
            app_without_updates: flags.app,
        })
    }

    /// The app the run is: the update settings' app id when there are some, otherwise
    /// `--app`'s or a packaged app's `launch.json` `app`; `None` when nothing states one,
    /// as for `dekto-runner <bundle.js>` alone.
    #[must_use]
    pub fn app(&self) -> Option<&dekto_updates::AppId> {
        match &self.updates {
            Some(updates) => Some(&updates.app),
            None => self.app_without_updates.as_ref(),
        }
    }

    /// Where the run keeps the app's stored data, given the process's `HOME`:
    /// `<home>/Library/Application Support/<app id>/storage` for a run with an app id (a
    /// packaged app, `--app` or `--update-app`). Without an app id there is none, whatever
    /// `home` is; with one, a `home` that is missing, empty, not UTF-8 or not absolute
    /// names none either.
    #[must_use]
    pub fn storage(&self, home: Option<&OsStr>) -> StorageLocation {
        StorageLocation::resolve(self.app(), AppDirectory::Storage, home)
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
    window: dekto_gpui::Options,
    timings: bool,
    development: bool,
    app: Option<dekto_updates::AppId>,
    update_app: Option<dekto_updates::AppId>,
    update_key: Option<dekto_updates::PublicKey>,
    update_store: Option<PathBuf>,
    update_source: Option<UpdateSource>,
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
                "--update-app" | "--update-key" | "--update-store" | "--update-source"
                    if mode == Mode::Dev =>
                {
                    return Err(UsageError::DevUpdates);
                }
                "--app" => {
                    let value = arguments.next().ok_or(UsageError::Syntax)?;
                    result.app = Some(parse_app(&value).map_err(UsageError::App)?);
                }
                "--update-app" => {
                    let value = arguments.next().ok_or(UsageError::Syntax)?;
                    result.update_app = Some(parse_app(&value).map_err(UsageError::UpdateApp)?);
                }
                "--update-key" => {
                    let value = arguments.next().ok_or(UsageError::Syntax)?;
                    let text = value
                        .to_str()
                        .ok_or(UsageError::UpdateKey(dekto_updates::KeyError::Encoding))?;
                    result.update_key =
                        Some(parse_update_key(text).map_err(UsageError::UpdateKey)?);
                }
                "--update-store" => {
                    let value = arguments.next().ok_or(UsageError::Syntax)?;
                    if value.is_empty() {
                        return Err(UsageError::UpdateStore);
                    }
                    result.update_store = Some(value.into());
                }
                "--update-source" => {
                    let value = arguments.next().ok_or(UsageError::Syntax)?;
                    result.update_source =
                        Some(parse_update_source(value).map_err(|error| match error {
                            SourceError::Empty => UsageError::UpdateSource,
                            SourceError::Scheme => UsageError::SourceScheme,
                            SourceError::Url(error) => UsageError::SourceUrl(error),
                        })?);
                }
                "--menu-bar-app" => result.window.menu_bar_app = true,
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
                "--width" | "--height" | "--min-width" | "--min-height" => {
                    let dimension = match flag {
                        "--width" => Dimension::Width,
                        "--height" => Dimension::Height,
                        "--min-width" => Dimension::MinWidth,
                        _ => Dimension::MinHeight,
                    };
                    let value = arguments
                        .next()
                        .and_then(|value| value.into_string().ok())
                        .ok_or(UsageError::Dimension(dimension))?;
                    let value = parse_dimension(&value, dimension)?;
                    match dimension {
                        Dimension::Width => result.window.width = value,
                        Dimension::Height => result.window.height = value,
                        Dimension::MinWidth => result.window.min_width = Some(value),
                        Dimension::MinHeight => result.window.min_height = Some(value),
                    }
                }
                _ => return Err(UsageError::Syntax),
            }
        }
        // After every flag: a minimum is checked against the size whichever comes first.
        result
            .window
            .validate_minimum()
            .map_err(UsageError::Minimum)?;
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
    /// The narrowest the window's content may be made.
    MinWidth,
    /// The shortest the window's content may be made.
    MinHeight,
}

impl std::fmt::Display for Dimension {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Width => "width",
            Self::Height => "height",
            Self::MinWidth => "minimum width",
            Self::MinHeight => "minimum height",
        })
    }
}

/// Why an update source value names no source; `--update-source` and a packaged app's
/// `updates.source` each say it in their own words.
#[derive(Debug)]
pub(crate) enum SourceError {
    /// The value is empty.
    Empty,
    /// The value is a URL whose scheme is not `https`.
    Scheme,
    /// The value is an `https://` URL that breaks a rule of
    /// [`dekto_updates::HttpsSource::new`].
    Url(dekto_updates::UrlError),
}

/// The app id `value` names, as `--app` and `--update-app` take it. Text that is not UTF-8
/// has a byte no label allows.
fn parse_app(value: &OsStr) -> Result<dekto_updates::AppId, dekto_updates::AppIdError> {
    let text = value.to_str().ok_or(dekto_updates::AppIdError::Label)?;
    dekto_updates::AppId::new(text)
}

/// The update key `text` names, as `--update-key` and a packaged app's `updates.key` take
/// it: an Ed25519 public key in canonical padded standard base64.
pub(crate) fn parse_update_key(
    text: &str,
) -> Result<dekto_updates::PublicKey, dekto_updates::KeyError> {
    dekto_updates::PublicKey::from_base64(text)
}

/// The source `value` names, as `--update-source` and a packaged app's `updates.source`
/// take it: a URL when it starts like one, parsed as an HTTPS source with the production
/// configuration, and otherwise a local directory. An empty value names none.
pub(crate) fn parse_update_source(value: OsString) -> Result<UpdateSource, SourceError> {
    if value.is_empty() {
        return Err(SourceError::Empty);
    }
    if !is_url(&value) {
        return Ok(UpdateSource::Directory(value.into()));
    }
    // A byte that is not UTF-8 becomes U+FFFD, which no part of an accepted URL allows, so
    // the parser names the part it is in.
    dekto_updates::HttpsSource::new(
        &value.to_string_lossy(),
        dekto_updates::HttpsConfig::default(),
    )
    .map(UpdateSource::Https)
    .map_err(|error| match error {
        dekto_updates::UrlError::Scheme => SourceError::Scheme,
        other => SourceError::Url(other),
    })
}

/// Whether `value` starts like a URL, `<scheme>://` (RFC 3986: a letter, then letters,
/// digits, `+`, `-` or `.`), so a source meant for the network is never read as a
/// directory of that name.
fn is_url(value: &std::ffi::OsStr) -> bool {
    let bytes = value.as_encoded_bytes();
    let scheme_length = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
        .count();
    bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes
            .get(scheme_length..)
            .is_some_and(|rest| rest.starts_with(b"://"))
}

/// The keys `launch.json` format 1 defines in `window`, in the order `dekto package` writes
/// them: the members a packaged app states in place of the window flags. `--version --json`
/// states them as `launch.window`, so `dekto package` writes none this runner would refuse;
/// the last two came after the first runners that read format 1.
pub(crate) const LAUNCH_WINDOW_KEYS: [&str; 6] = [
    "title",
    "width",
    "height",
    "titlebar",
    "minWidth",
    "minHeight",
];

/// A window dimension as `--width`, `--height`, `--min-width` and `--min-height` take it,
/// and a packaged app's launch settings too: text that parses as finite positive points.
pub(crate) fn parse_dimension(text: &str, dimension: Dimension) -> Result<f32, UsageError> {
    text.parse::<f32>()
        .ok()
        .filter(|value| value.is_finite() && *value > 0.0)
        .ok_or(UsageError::Dimension(dimension))
}

/// A titlebar as `--titlebar` takes it, and a packaged app's launch settings too.
pub(crate) fn parse_titlebar(value: &str) -> Result<dekto_gpui::Titlebar, UsageError> {
    let titlebar = match value {
        "standard" => dekto_gpui::Titlebar::Standard,
        "transparent" => dekto_gpui::Titlebar::Transparent { height: 52.0 },
        _ => dekto_gpui::Titlebar::Transparent {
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
