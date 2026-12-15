//! A packaged app's launch: started with no arguments from inside `<X>.app`, as Finder
//! starts it, the runner takes its native launch settings from
//! `<X>.app/Contents/Resources/dekto/launch.json`, which the code signature seals with the
//! executable, and runs `Resources/dekto/package/bundle.js`. With an `updates` member,
//! `Resources/dekto/package` is the embedded update package instead, and the update store
//! is `$HOME/Library/Application Support/<app id>/updates`, outside the bundle the
//! signature seals. An update therefore never changes the key or the source it is checked
//! against.
//!
//! The file is decoded strictly, with the rules of an update source's `latest.json`: an
//! unknown, missing or duplicate key is refused, every type is checked, `format` is checked
//! first, and errors name the field without echoing the file's text.

use crate::args::{
    AppDirectory, Dimension, LAUNCH_WINDOW_KEYS, SourceError, StoreLocation, UpdateSettings,
    UpdateSource, UsageError, app_directory, parse_dimension, parse_titlebar, parse_update_key,
    parse_update_source,
};
use crate::{Arguments, app_bundle};
use dekto_fs::OpenRegularError;
use json::{Json, Keys};
use std::{
    ffi::{OsStr, OsString},
    fmt, io,
    path::{Path, PathBuf},
};

mod json;

/// The only `launch.json` format this runner reads. A file states it first, so one written
/// by a newer `dekto` reports itself as that rather than as an unknown key. A new optional
/// member keeps the format: a runner that does not know it refuses the file as having an
/// unknown key, so it never runs without what the member says.
pub const LAUNCH_SETTINGS_FORMAT: u64 = 1;

/// Largest `launch.json` accepted, in bytes (16 KiB): the runner reads at most one byte
/// more, so a larger file is refused without being read in full.
pub const MAX_LAUNCH_SETTINGS_BYTES: u64 = 16 * 1024;

/// The launch settings' name in a packaged app's `Resources/dekto`.
const LAUNCH_SETTINGS_FILE: &str = "launch.json";

/// Most UTF-8 bytes `name` may have: the bound `dekto package` puts on an app's name.
pub const MAX_APP_NAME_BYTES: usize = 128;

/// A packaged app found from its executable: `<X>.app/Contents/Resources/dekto`, which holds
/// `launch.json` and `package/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packaged {
    resources: PathBuf,
}

impl Packaged {
    /// The packaged app to run when `arguments` (without the executable's name) are empty,
    /// `executable` is `<X>.app/Contents/MacOS/<file>`, and
    /// `<X>.app/Contents/Resources/dekto/launch.json` exists in any form, not followed if a
    /// symlink: one that is not a regular file is then refused by [`Self::arguments`], so a
    /// broken bundle reports itself instead of printing the usage. Otherwise `None`: the
    /// arguments are parsed as they always are.
    #[must_use]
    pub fn find(arguments: &[OsString], executable: Option<&Path>) -> Option<Self> {
        if !arguments.is_empty() {
            return None;
        }
        let (bundle, _) = app_bundle(executable?)?;
        let resources = bundle.join("Contents").join("Resources").join("dekto");
        std::fs::symlink_metadata(resources.join(LAUNCH_SETTINGS_FILE)).ok()?;
        Some(Self { resources })
    }

    /// The run `launch.json` describes: its window has the settings' title, size, minimum
    /// size and titlebar, it is a menu-bar-only app when the settings' `menuBarApp` is true,
    /// the app's name in the menu bar is the settings' `name` when they state one, its app
    /// id ([`Arguments::app()`]) is the settings' `app`, with or without `updates`, and
    /// everything else is as a run with no flags. Without `updates` the bundle is
    /// `package/bundle.js` beside it. With `updates`, `package` is the embedded update
    /// package, trusted for the settings' app and key, and the store is
    /// `<home>/Library/Application Support/<app>/updates`, where `home` is the process's
    /// `HOME`.
    ///
    /// # Errors
    /// Returns why `launch.json` could not be read or decoded. A `home` that names no
    /// store is not an error here: the launch reports it and runs the embedded package.
    pub fn arguments(&self, home: Option<&OsStr>) -> Result<Arguments, LaunchError> {
        let LaunchSettings {
            app,
            name,
            window,
            updates,
        } = LaunchSettings::read(&self.resources.join(LAUNCH_SETTINGS_FILE))?;
        let package = self.resources.join("package");
        let (bundle, updates, app_without_updates) = match updates {
            None => (package.join("bundle.js"), None, Some(app)),
            Some(LaunchUpdates { key, source }) => {
                let store = store_location(home, &app);
                let settings = UpdateSettings {
                    app,
                    key,
                    store,
                    source,
                };
                (package, Some(Box::new(settings)), None)
            }
        };
        Ok(Arguments {
            bundle,
            window,
            app_name: name,
            timings: false,
            development: false,
            updates,
            app_without_updates,
        })
    }
}

/// A packaged app's update store: `<home>/Library/Application Support/<app>/updates`, where
/// macOS keeps an app's own data, by the `HOME` rule of [`app_directory`].
fn store_location(home: Option<&OsStr>, app: &dekto_updates::AppId) -> StoreLocation {
    match app_directory(home, app, AppDirectory::Updates) {
        Ok(store) => StoreLocation::Directory(store),
        Err(error) => StoreLocation::Unavailable(error),
    }
}

/// What a format 1 `launch.json` says.
#[derive(Debug)]
pub struct LaunchSettings {
    /// The app's id, by the rule of `--update-app`.
    pub app: dekto_updates::AppId,
    /// The app's name as `dekto package` wrote it, its `CFBundleName`, by [`app_name_rule`];
    /// `None` when the file states none.
    pub name: Option<String>,
    /// The window: the defaults, with each member `window` states, validated as the
    /// `--title`, `--width`, `--height`, `--titlebar`, `--min-width` and `--min-height` flags
    /// are, a minimum no larger than the initial size on its axis. Its `menu_bar_app` is
    /// what `menuBarApp` says, and false when the file states none: a file from before the
    /// key is a normal app's.
    pub window: dekto_gpui::Options,
    /// What `updates` says, if it is present.
    pub updates: Option<LaunchUpdates>,
}

/// A format 1 `launch.json`'s `updates`: the app has update settings, with its `app` as
/// their app id.
#[derive(Debug)]
pub struct LaunchUpdates {
    /// `updates.key`, by the rule of `--update-key`.
    pub key: dekto_updates::PublicKey,
    /// `updates.source`, by the rule of `--update-source`, and a directory must be
    /// absolute; `None` installs nothing.
    pub source: Option<UpdateSource>,
}

/// A `launch.json` object, named the way it is spelled there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchObject {
    /// The top-level object.
    Root,
    /// `window`.
    Window,
    /// `updates`.
    Updates,
}

impl LaunchObject {
    /// The keys format 1 defines in this object, for an error message.
    fn keys(self) -> &'static str {
        match self {
            Self::Root => "format, app, name, menuBarApp, window and updates",
            Self::Window => "title, width, height, titlebar, minWidth and minHeight",
            Self::Updates => "key and source",
        }
    }
}

impl fmt::Display for LaunchObject {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Root => "the object",
            Self::Window => "window",
            Self::Updates => "updates",
        })
    }
}

/// A `launch.json` value, named the way it is spelled there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchField {
    /// The whole document.
    Root,
    /// `format`.
    Format,
    /// `app`.
    App,
    /// `name`.
    Name,
    /// `menuBarApp`.
    MenuBarApp,
    /// `window`.
    Window,
    /// `window.title`.
    Title,
    /// `window.width`.
    Width,
    /// `window.height`.
    Height,
    /// `window.titlebar`.
    Titlebar,
    /// `window.minWidth`.
    MinWidth,
    /// `window.minHeight`.
    MinHeight,
    /// `updates`.
    Updates,
    /// `updates.key`.
    UpdatesKey,
    /// `updates.source`.
    UpdatesSource,
}

impl fmt::Display for LaunchField {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Root => "the document",
            Self::Format => "format",
            Self::App => "app",
            Self::Name => "name",
            Self::MenuBarApp => "menuBarApp",
            Self::Window => "window",
            Self::Title => "window.title",
            Self::Width => "window.width",
            Self::Height => "window.height",
            Self::Titlebar => "window.titlebar",
            Self::MinWidth => "window.minWidth",
            Self::MinHeight => "window.minHeight",
            Self::Updates => "updates",
            Self::UpdatesKey => "updates.key",
            Self::UpdatesSource => "updates.source",
        })
    }
}

/// The JSON type a `launch.json` value must have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonType {
    /// An object.
    Object,
    /// A string.
    String,
    /// A non-negative integer.
    UnsignedInteger,
    /// A number.
    Number,
    /// `true` or `false`.
    Boolean,
}

impl fmt::Display for JsonType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Object => "an object",
            Self::String => "a string",
            Self::UnsignedInteger => "a non-negative integer",
            Self::Number => "a number",
            Self::Boolean => "a boolean",
        })
    }
}

/// Why `launch.json` could not be used. File text is never echoed.
#[derive(Debug, thiserror::Error)]
pub enum LaunchError {
    /// Opening `launch.json` failed.
    #[error("{LAUNCH_SETTINGS_FILE} could not be opened: {0}")]
    Open(io::Error),
    /// `launch.json` is a symlink, a directory, a FIFO or another file that is not regular.
    #[error("{LAUNCH_SETTINGS_FILE} is not a regular file")]
    NotAFile,
    /// Reading `launch.json` failed.
    #[error("{LAUNCH_SETTINGS_FILE} could not be read: {0}")]
    Read(io::Error),
    /// `launch.json` exceeds [`MAX_LAUNCH_SETTINGS_BYTES`].
    #[error("{LAUNCH_SETTINGS_FILE} exceeds {MAX_LAUNCH_SETTINGS_BYTES} bytes")]
    TooLarge,
    /// The bytes are not UTF-8.
    #[error("{LAUNCH_SETTINGS_FILE} is not UTF-8")]
    Utf8,
    /// The text is not one JSON document.
    #[error("{LAUNCH_SETTINGS_FILE} is not valid JSON: {0}")]
    Json(serde_json::Error),
    /// An object names the same key twice.
    #[error("{LAUNCH_SETTINGS_FILE}: {object} has a duplicate key")]
    DuplicateKey {
        /// The object with the duplicate.
        object: LaunchObject,
    },
    /// An object has a key format 1 does not define.
    #[error(
        "{LAUNCH_SETTINGS_FILE}: {object} has an unknown key; format 1 defines {}",
        .object.keys()
    )]
    UnknownKey {
        /// The object with the unknown key.
        object: LaunchObject,
    },
    /// A required key is absent.
    #[error("{LAUNCH_SETTINGS_FILE}: {field} is missing")]
    Missing {
        /// The absent field.
        field: LaunchField,
    },
    /// A value has the wrong JSON type.
    #[error("{LAUNCH_SETTINGS_FILE}: {field} must be {expected}")]
    WrongType {
        /// The mistyped field.
        field: LaunchField,
        /// The type it must have.
        expected: JsonType,
    },
    /// `format` is above [`LAUNCH_SETTINGS_FORMAT`].
    #[error(
        "{LAUNCH_SETTINGS_FILE} format {found} was written by a newer dekto; this runner reads format {LAUNCH_SETTINGS_FORMAT}"
    )]
    NewerFormat {
        /// The format the file states.
        found: u64,
    },
    /// `format` is below [`LAUNCH_SETTINGS_FORMAT`].
    #[error(
        "{LAUNCH_SETTINGS_FILE} format {found} is not supported; this runner reads format {LAUNCH_SETTINGS_FORMAT}"
    )]
    UnsupportedFormat {
        /// The format the file states.
        found: u64,
    },
    /// `app` breaks the app id rule.
    #[error("{LAUNCH_SETTINGS_FILE}: app: {0}")]
    App(dekto_updates::AppIdError),
    /// `name` breaks [`app_name_rule`].
    #[error("{LAUNCH_SETTINGS_FILE}: name {0}")]
    Name(AppNameError),
    /// A `window` member breaks the rule of its command-line flag.
    #[error("{LAUNCH_SETTINGS_FILE}: {field}: {error}")]
    Window {
        /// The member.
        field: LaunchField,
        /// The flag's error.
        error: UsageError,
    },
    /// `updates.key` is not a usable Ed25519 public key, by the rule of `--update-key`.
    #[error("{LAUNCH_SETTINGS_FILE}: updates.key: {0}")]
    Key(dekto_updates::KeyError),
    /// `updates.source` is empty.
    #[error(
        "{LAUNCH_SETTINGS_FILE}: updates.source is empty; it needs an absolute directory or an https:// URL"
    )]
    EmptySource,
    /// `updates.source` names a relative directory, which would depend on where the process
    /// was started.
    #[error(
        "{LAUNCH_SETTINGS_FILE}: updates.source must be an absolute directory or an https:// URL"
    )]
    RelativeSource,
    /// `updates.source` is a URL whose scheme is not `https`.
    #[error(
        "{LAUNCH_SETTINGS_FILE}: updates.source takes an absolute directory or an https:// URL; no other URL scheme is supported"
    )]
    SourceScheme,
    /// `updates.source` is an `https://` URL that breaks a rule of
    /// [`dekto_updates::HttpsSource::new`].
    #[error("{LAUNCH_SETTINGS_FILE}: updates.source: {0}")]
    SourceUrl(dekto_updates::UrlError),
}

impl LaunchSettings {
    /// Reads `path` within [`MAX_LAUNCH_SETTINGS_BYTES`], without following a symlink or
    /// blocking on a FIFO, and decodes it.
    ///
    /// # Errors
    /// Returns why the file could not be opened, read or decoded.
    pub fn read(path: &Path) -> Result<Self, LaunchError> {
        let file = match dekto_fs::open_regular(path, dekto_fs::Access::Read) {
            Ok(opened) => opened.file,
            Err(OpenRegularError::Symlink(_) | OpenRegularError::NotRegularFile) => {
                return Err(LaunchError::NotAFile);
            }
            Err(
                OpenRegularError::Missing(error)
                | OpenRegularError::Directory(error)
                | OpenRegularError::Other(error)
                | OpenRegularError::Metadata(error),
            ) => return Err(LaunchError::Open(error)),
        };
        // Decoding refuses more than the limit, so the read keeps one byte past it.
        let bytes =
            dekto_fs::read_capped(file, MAX_LAUNCH_SETTINGS_BYTES, 0).map_err(LaunchError::Read)?;
        Self::decode(&bytes)
    }

    /// Decodes `launch.json` bytes, enforcing every format 1 rule.
    ///
    /// # Errors
    /// Returns the first rule the bytes break.
    pub fn decode(bytes: &[u8]) -> Result<Self, LaunchError> {
        if bytes.len() as u64 > MAX_LAUNCH_SETTINGS_BYTES {
            return Err(LaunchError::TooLarge);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| LaunchError::Utf8)?;
        let Json::Object(root) = json::parse(text).map_err(LaunchError::Json)? else {
            return Err(LaunchError::WrongType {
                field: LaunchField::Root,
                expected: JsonType::Object,
            });
        };
        let Keys {
            values: [format, app, name, menu_bar_app, window, updates],
            unknown,
        } = json::keys(
            root,
            ["format", "app", "name", "menuBarApp", "window", "updates"],
            LaunchObject::Root,
        )?;
        // Format first, so a newer format with new keys reports itself rather than a key.
        let format = unsigned(
            format.ok_or(LaunchError::Missing {
                field: LaunchField::Format,
            })?,
            LaunchField::Format,
        )?;
        if format > LAUNCH_SETTINGS_FORMAT {
            return Err(LaunchError::NewerFormat { found: format });
        }
        if format < LAUNCH_SETTINGS_FORMAT {
            return Err(LaunchError::UnsupportedFormat { found: format });
        }
        if unknown {
            return Err(LaunchError::UnknownKey {
                object: LaunchObject::Root,
            });
        }
        let app = string(
            app.ok_or(LaunchError::Missing {
                field: LaunchField::App,
            })?,
            LaunchField::App,
        )?;
        let app = dekto_updates::AppId::new(&app).map_err(LaunchError::App)?;
        let name = name
            .map(|name| {
                let name = string(name, LaunchField::Name)?;
                app_name_rule(&name).map_err(LaunchError::Name)?;
                Ok(name)
            })
            .transpose()?;
        let mut window = match window {
            None => dekto_gpui::Options::default(),
            Some(window) => decode_window(window)?,
        };
        if let Some(menu_bar_app) = menu_bar_app {
            window.menu_bar_app = boolean(&menu_bar_app, LaunchField::MenuBarApp)?;
        }
        let updates = updates.map(decode_updates).transpose()?;
        Ok(Self {
            app,
            name,
            window,
            updates,
        })
    }
}

/// Why `name` breaks [`app_name_rule`], worded as `dekto package` words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AppNameError {
    /// The name is empty.
    #[error("is empty")]
    Empty,
    /// The name is longer than [`MAX_APP_NAME_BYTES`].
    #[error("is {bytes} UTF-8 bytes, more than {MAX_APP_NAME_BYTES}")]
    TooLong {
        /// Its length in UTF-8 bytes.
        bytes: usize,
    },
    /// The name holds `/` or `:`.
    #[error("holds \"/\" or \":\"")]
    Separator,
    /// The name holds a control character (Unicode general category Cc).
    #[error("holds a control character")]
    Control,
    /// The name holds U+FFFE or U+FFFF, which XML, and so Info.plist, forbids.
    #[error("holds U+FFFE or U+FFFF")]
    Noncharacter,
    /// The name starts with `.`, which hides a file.
    #[error("starts with \".\"")]
    Dot,
    /// The name starts or ends with whitespace.
    #[error("starts or ends with a space")]
    Space,
}

/// The app name rule `dekto package` applies (`appNameProblem` in the CLI's
/// `macos-bundle.ts`), less one part: the CLI also bounds the name's length decomposed
/// (NFD), as its executable is named, which needs Unicode normalisation; the runner only
/// shows the name, so it does not. Every name the CLI writes is accepted, and every name it
/// refuses is refused here too, except one refused only for its decomposed length.
///
/// # Errors
/// Returns the first part of the rule `name` breaks, in the CLI's order.
pub fn app_name_rule(name: &str) -> Result<(), AppNameError> {
    if name.is_empty() {
        return Err(AppNameError::Empty);
    }
    if name.len() > MAX_APP_NAME_BYTES {
        return Err(AppNameError::TooLong { bytes: name.len() });
    }
    if name.contains(['/', ':']) {
        return Err(AppNameError::Separator);
    }
    if name.chars().any(char::is_control) {
        return Err(AppNameError::Control);
    }
    if name.contains(['\u{fffe}', '\u{ffff}']) {
        return Err(AppNameError::Noncharacter);
    }
    if name.starts_with('.') {
        return Err(AppNameError::Dot);
    }
    // JavaScript's `\s`: Rust's White_Space and U+FEFF, less U+0085, a control character
    // refused above.
    let space = |character: char| character.is_whitespace() || character == '\u{feff}';
    if name.starts_with(space) || name.ends_with(space) {
        return Err(AppNameError::Space);
    }
    Ok(())
}

fn decode_updates(updates: Json) -> Result<LaunchUpdates, LaunchError> {
    let Json::Object(entries) = updates else {
        return Err(LaunchError::WrongType {
            field: LaunchField::Updates,
            expected: JsonType::Object,
        });
    };
    let Keys {
        values: [key, source],
        unknown,
    } = json::keys(entries, ["key", "source"], LaunchObject::Updates)?;
    if unknown {
        return Err(LaunchError::UnknownKey {
            object: LaunchObject::Updates,
        });
    }
    let key = string(
        key.ok_or(LaunchError::Missing {
            field: LaunchField::UpdatesKey,
        })?,
        LaunchField::UpdatesKey,
    )?;
    let key = parse_update_key(&key).map_err(LaunchError::Key)?;
    let source = match source {
        None => None,
        Some(source) => Some(decode_source(string(source, LaunchField::UpdatesSource)?)?),
    };
    Ok(LaunchUpdates { key, source })
}

/// `updates.source`, read as `--update-source` reads its value, except that a directory
/// must be absolute: a packaged app started from Finder has `/` as its working directory,
/// and from a terminal any other, so a relative one names no fixed place.
fn decode_source(text: String) -> Result<UpdateSource, LaunchError> {
    let source = parse_update_source(text.into()).map_err(|error| match error {
        SourceError::Empty => LaunchError::EmptySource,
        SourceError::Scheme => LaunchError::SourceScheme,
        SourceError::Url(error) => LaunchError::SourceUrl(error),
    })?;
    match &source {
        UpdateSource::Directory(directory) if !directory.is_absolute() => {
            Err(LaunchError::RelativeSource)
        }
        UpdateSource::Directory(_) | UpdateSource::Https(_) => Ok(source),
    }
}

fn decode_window(window: Json) -> Result<dekto_gpui::Options, LaunchError> {
    let Json::Object(entries) = window else {
        return Err(LaunchError::WrongType {
            field: LaunchField::Window,
            expected: JsonType::Object,
        });
    };
    let Keys {
        values: [title, width, height, titlebar, min_width, min_height],
        unknown,
    } = json::keys(entries, LAUNCH_WINDOW_KEYS, LaunchObject::Window)?;
    if unknown {
        return Err(LaunchError::UnknownKey {
            object: LaunchObject::Window,
        });
    }
    let mut options = dekto_gpui::Options::default();
    if let Some(title) = title {
        options.title = string(title, LaunchField::Title)?;
    }
    if let Some(width) = width {
        options.width = dimension(width, LaunchField::Width, Dimension::Width)?;
    }
    if let Some(height) = height {
        options.height = dimension(height, LaunchField::Height, Dimension::Height)?;
    }
    if let Some(titlebar) = titlebar {
        let titlebar = string(titlebar, LaunchField::Titlebar)?;
        options.titlebar = parse_titlebar(&titlebar).map_err(|error| LaunchError::Window {
            field: LaunchField::Titlebar,
            error,
        })?;
    }
    if let Some(min_width) = min_width {
        options.min_width = Some(dimension(
            min_width,
            LaunchField::MinWidth,
            Dimension::MinWidth,
        )?);
    }
    if let Some(min_height) = min_height {
        options.min_height = Some(dimension(
            min_height,
            LaunchField::MinHeight,
            Dimension::MinHeight,
        )?);
    }
    options
        .validate_minimum()
        .map_err(|error| LaunchError::Window {
            field: match error.axis() {
                dekto_gpui::WindowAxis::Width => LaunchField::MinWidth,
                dekto_gpui::WindowAxis::Height => LaunchField::MinHeight,
            },
            error: UsageError::Minimum(error),
        })?;
    Ok(options)
}

fn unsigned(value: Json, field: LaunchField) -> Result<u64, LaunchError> {
    match value {
        Json::Number(number) => number.as_u64(),
        _ => None,
    }
    .ok_or(LaunchError::WrongType {
        field,
        expected: JsonType::UnsignedInteger,
    })
}

fn string(value: Json, field: LaunchField) -> Result<String, LaunchError> {
    match value {
        Json::String(text) => Ok(text),
        _ => Err(LaunchError::WrongType {
            field,
            expected: JsonType::String,
        }),
    }
}

fn boolean(value: &Json, field: LaunchField) -> Result<bool, LaunchError> {
    match value {
        Json::Bool(value) => Ok(*value),
        _ => Err(LaunchError::WrongType {
            field,
            expected: JsonType::Boolean,
        }),
    }
}

/// A number, given to the `--width` / `--height` rule as the text the flag would take; the
/// minimums share the rule.
fn dimension(value: Json, field: LaunchField, dimension: Dimension) -> Result<f32, LaunchError> {
    let Json::Number(number) = value else {
        return Err(LaunchError::WrongType {
            field,
            expected: JsonType::Number,
        });
    };
    parse_dimension(&number.to_string(), dimension)
        .map_err(|error| LaunchError::Window { field, error })
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod source_tests;
