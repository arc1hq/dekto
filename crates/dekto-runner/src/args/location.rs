//! Where a launch keeps an app's own data: directories under
//! `$HOME/Library/Application Support/<app id>`, where macOS keeps an app's data, named by
//! the app id the launch states natively (`--app`, `--update-app` or a packaged app's
//! `launch.json`), never by the bundle, so an update cannot reach another app's data.

use super::HomeError;
use dekto_updates::AppId;
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

/// A directory of an app's own data under `<home>/Library/Application Support/<app id>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppDirectory {
    /// `updates`: the update store.
    Updates,
    /// `storage`: the app's stored data in a packaged app or a run with an app id.
    Storage,
    /// `storage-dev`: the app's stored data under `dekto dev`, apart from the installed
    /// app's, so a development run neither waits for nor writes into the data the app uses
    /// day to day.
    StorageDev,
}

impl AppDirectory {
    /// The directory's name under the app's own.
    fn name(self) -> &'static str {
        match self {
            Self::Updates => "updates",
            Self::Storage => "storage",
            Self::StorageDev => "storage-dev",
        }
    }
}

/// `<home>/Library/Application Support/<app>/<directory>`. A `home` that is missing,
/// empty, not UTF-8 or not absolute names no directory, so none is guessed: a relative one
/// would put it wherever the process was started. The app id rule allows no `/`, `.` label
/// or other path syntax, so the result is always inside the app's own directory.
pub(crate) fn app_directory(
    home: Option<&OsStr>,
    app: &AppId,
    directory: AppDirectory,
) -> Result<PathBuf, HomeError> {
    let home = match home {
        None => Err(HomeError::Unset),
        Some(home) if home.is_empty() => Err(HomeError::Empty),
        Some(home) => match home.to_str() {
            None => Err(HomeError::NotUtf8),
            Some(home) if !Path::new(home).is_absolute() => Err(HomeError::Relative),
            Some(home) => Ok(Path::new(home)),
        },
    }?;
    Ok(home
        .join("Library")
        .join("Application Support")
        .join(app.as_str())
        .join(directory.name()))
}

/// Where a launch keeps the app's stored data. Only the launch's native configuration
/// decides it, never the bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageLocation {
    /// This directory: `<home>/Library/Application Support/<app id>/storage`, or
    /// `storage-dev` under `dekto dev`. It may not exist yet.
    Directory(PathBuf),
    /// Nowhere, for this reason: the app's data cannot be kept past the process.
    Unavailable(StorageUnavailable),
}

impl StorageLocation {
    /// The location of `app`'s `directory` under `home`, or why there is none: no app id
    /// comes first, since a run without one needs no `HOME`.
    pub(crate) fn resolve(
        app: Option<&AppId>,
        directory: AppDirectory,
        home: Option<&OsStr>,
    ) -> Self {
        let Some(app) = app else {
            return Self::Unavailable(StorageUnavailable::NoAppId);
        };
        match app_directory(home, app, directory) {
            Ok(path) => Self::Directory(path),
            Err(error) => Self::Unavailable(StorageUnavailable::Home(error)),
        }
    }
}

/// Why a launch has no directory for the app's stored data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StorageUnavailable {
    /// Nothing names the app: no `--app`, no `--update-app` and no packaged `launch.json`.
    #[error(
        "the app has no app id; set \"dekto\".app in package.json, or start the runner with --app <id>"
    )]
    NoAppId,
    /// The app has an id, but `HOME` names no directory.
    #[error(transparent)]
    Home(HomeError),
}
