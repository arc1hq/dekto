//! Main-thread application lifecycle and bounded, engine-independent runner wiring.
mod args;
mod dev;
mod entry;
mod files;
mod modules;
mod net;
mod notice;
mod notifications;
mod observer;
// Reading launch settings without following a symlink uses dekto-fs, which is unix only.
#[cfg(unix)]
mod packaged;
mod refresh;
mod session;
mod sessions;
mod stack;
mod storage;
mod timings;
// The update store needs a no-replace rename, which macOS and Linux have.
#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod updates;
pub use args::{
    Arguments, Command, DevArguments, Dimension, HomeError, StorageLocation, StorageUnavailable,
    StoreLocation, UpdateSettings, UpdateSource, UsageError,
};
pub use dev::LINE_PROTOCOL;
#[cfg(feature = "test-support")]
pub use dev::headless;
use dev::{dev, version};
pub use entry::main;
pub use modules::{ModuleTypesError, Modules, module_types_json};
use modules::{Registered, STOP_WAIT};
pub use observer::{JoinError, Observation, Observer, Report, SessionNumber, Stop, Terminal};
#[cfg(unix)]
pub use packaged::{
    AppNameError, JsonType, LAUNCH_SETTINGS_FORMAT, LaunchError, LaunchField, LaunchObject,
    LaunchSettings, MAX_APP_NAME_BYTES, MAX_LAUNCH_SETTINGS_BYTES, Packaged, app_name_rule,
};
pub use refresh::{Refresh, RefreshEnd, RefreshNumber, RefreshRefusal};
use session::{Scope, Settings};
use sessions::{Bundle, Wiring, exit_process};
pub use sessions::{Config, Host, Load, LoadError, Loader, host};
use std::{io::Read, sync::Arc, time::Instant};
#[cfg(any(target_vendor = "apple", target_os = "linux"))]
pub use updates::{Running, Unapplied, UnavailableStore, Unusable, Update};

/// Maximum UTF-8 bundle size (32 MiB), checked again while reading growing files.
pub const MAX_BUNDLE_BYTES: u64 = 32 * 1024 * 1024;

/// Runner failures retain their underlying typed cause.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Native image root could not be opened.
    #[error(transparent)]
    ImageRoot(#[from] dekto_assets::LoadError),
    /// Main-thread stack cannot support the renderer depth budget.
    #[error(transparent)]
    Stack(#[from] stack::StackError),
    /// Reading the bundle failed.
    #[error("could not read bundle: {0}")]
    Read(#[from] std::io::Error),
    /// Bundle exceeded the allocation budget.
    #[error("bundle exceeds 32 MiB")]
    Size,
    /// Bundle is not a UTF-8 classic script.
    #[error("bundle is not UTF-8: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),
    /// The streams or threads of the line protocol could not be set up.
    #[error("could not start the line protocol: {0}")]
    Dev(std::io::Error),
    /// A native module's worker thread could not be started.
    #[error("could not start a native module's thread: {0}")]
    Modules(std::io::Error),
    /// The thread that writes the app's stored data could not be started.
    #[error("could not start the storage writer's thread: {0}")]
    Storage(std::io::Error),
    /// The versions could not be written as JSON.
    #[error("could not write the versions: {0}")]
    Version(#[from] serde_json::Error),
    /// The module types could not be written as JSON, or to stdout.
    #[error("could not write the module types: {0}")]
    ModuleTypes(std::io::Error),
    /// With update settings, the bundle argument is not an update package that verifies
    /// under them, so the floor for stored packages is unknown.
    #[error("the embedded update package: {0}")]
    Embedded(dekto_updates::PackageError),
    /// This platform has no update store.
    #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
    #[error("updates need macOS or Linux")]
    UpdatesUnsupported,
}

/// Reads bounded UTF-8 source without trusting file metadata alone.
///
/// # Errors
/// Returns read, size or UTF-8 errors before opening a window.
pub fn read_bundle(path: &std::path::Path) -> Result<String, Error> {
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() > MAX_BUNDLE_BYTES {
        return Err(Error::Size);
    }
    let mut bytes = Vec::new();
    file.take(MAX_BUNDLE_BYTES + 1).read_to_end(&mut bytes)?;
    bundle_source(bytes)
}

/// The rules [`read_bundle`] applies to what it read, for bytes read elsewhere: at most
/// [`MAX_BUNDLE_BYTES`], and UTF-8.
fn bundle_source(bytes: Vec<u8>) -> Result<String, Error> {
    if bytes.len() as u64 > MAX_BUNDLE_BYTES {
        return Err(Error::Size);
    }
    Ok(String::from_utf8(bytes)?)
}

/// Final session status, including asynchronous JavaScript failures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// No runtime or renderer failure occurred.
    Success,
    /// At least one runtime or renderer failure occurred.
    Failed,
}

impl Outcome {
    /// Returns the conventional process status for this outcome.
    #[must_use]
    pub fn exit_code(self) -> i32 {
        i32::from(self == Self::Failed)
    }
}

fn bundle_image_roots(
    bundle: &std::path::Path,
) -> Result<Arc<dekto_assets::Roots>, dekto_assets::LoadError> {
    let directory = bundle
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("assets");
    image_roots(Some(directory))
}

/// Bundle images come from `assets`; without one, or if it does not exist, they are denied.
fn image_roots(
    assets: Option<std::path::PathBuf>,
) -> Result<Arc<dekto_assets::Roots>, dekto_assets::LoadError> {
    let assets = match assets.map(dekto_assets::AssetRoot::new).transpose() {
        Ok(root) => root,
        Err(dekto_assets::LoadError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            None
        }
        Err(error) => return Err(error),
    };
    Ok(Arc::new(dekto_assets::Roots {
        assets,
        files: None,
    }))
}

/// The app's name for the default menu bar of a run of `arguments` whose executable is
/// `executable`: the name `arguments` states, else [`app_name`]'s. A packaged app states the
/// name `dekto package` wrote, because the path can spell it differently: started with
/// `open`, an app whose `.app` directory is named with "é" as one code point (U+00E9) is
/// reported with the directory decomposed, "e" and U+0301 (seen on macOS 26), while its menu
/// bar title, `CFBundleName`, keeps the name as written.
fn menu_name(arguments: &Arguments, executable: Option<&std::path::Path>) -> String {
    match &arguments.app_name {
        Some(name) => name.clone(),
        None => app_name(executable, &arguments.window.title),
    }
}

/// The app's name for the default menu bar when none is stated: the `<Name>` of an
/// executable inside `<Name>.app/Contents/MacOS/`, spelled as the path spells it, which
/// can be another Unicode form than the bundle's `CFBundleName` (see [`menu_name`]);
/// otherwise the window title; otherwise `"Dekto"`.
fn app_name(executable: Option<&std::path::Path>, title: &str) -> String {
    if let Some(name) = executable.and_then(bundle_name) {
        return name.to_owned();
    }
    if title.trim().is_empty() {
        "Dekto".to_owned()
    } else {
        title.to_owned()
    }
}

/// `<Name>` when `executable` is `…/<Name>.app/Contents/MacOS/<file>`.
fn bundle_name(executable: &std::path::Path) -> Option<&str> {
    app_bundle(executable).map(|(_, name)| name)
}

/// The `<Name>.app` directory and its `<Name>` when `executable` is
/// `…/<Name>.app/Contents/MacOS/<file>` and `<Name>` is UTF-8 and not blank.
fn app_bundle(executable: &std::path::Path) -> Option<(&std::path::Path, &str)> {
    executable.file_name()?;
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    if macos.file_name()? != "MacOS" || contents.file_name()? != "Contents" {
        return None;
    }
    let bundle = contents.parent()?;
    let name = bundle.file_name()?.to_str()?.strip_suffix(".app")?;
    (!name.trim().is_empty()).then_some((bundle, name))
}

/// Runs a desktop session with the native modules of `registered`, preserving the last
/// published frame after failure. On macOS `AppKit` terminates without returning; the
/// runner finishes synchronously in the quit callback and exits with the joined session's
/// status.
///
/// # Errors
/// Returns bundle, stack or module thread errors. Native and JS failures produce
/// `Outcome::Failed`. `started` selects the timing reference when enabled;
/// absent timestamps are acquired only on the enabled path.
fn run(
    mut arguments: Arguments,
    started: Option<Instant>,
    registered: Registered,
) -> Result<Outcome, Error> {
    let observer: Arc<dyn Observer> = Arc::new(Terminal);
    // Before the update settings are taken: their app id names the directory.
    let location = arguments.storage(std::env::var_os("HOME").as_deref());
    // Before the bundle, which marks when it and its fonts are read.
    let measurement = arguments
        .timings
        .then(|| timings::Timings::new(started.unwrap_or_else(Instant::now)));
    let (bundle, observer, ending, replaceable) = match arguments.updates.take() {
        None => (
            Bundle::beside_assets(&arguments.bundle, measurement.as_ref())?,
            observer,
            None,
            None,
        ),
        #[cfg(any(target_vendor = "apple", target_os = "linux"))]
        Some(settings) => {
            let launched = updates::launch(
                &arguments.bundle,
                &settings,
                registered.versions(),
                observer,
                updates::monotonic(),
            )?;
            (
                launched.bundle,
                launched.observer,
                Some(launched.ending),
                launched.replaceable,
            )
        }
        #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
        Some(_) => return Err(Error::UpdatesUnsupported),
    };
    arguments.window.app_name = menu_name(&arguments, std::env::current_exe().ok().as_deref());
    stack::check()?;
    let mut settings = Settings::of(observer, arguments.development, Scope::Single);
    settings.modules = std::rc::Rc::new(registered.start(STOP_WAIT).map_err(Error::Modules)?);
    // After the bundle and the update launch, so a run they end touches no store.
    settings.storage = std::rc::Rc::new(
        storage::AppStorage::launch(&location, storage::stderr(), storage::STORAGE_STOP_WAIT)
            .map_err(Error::Storage)?,
    );
    let exit: sessions::Exit = match ending {
        None => Box::new(exit_process),
        // The verdict a clean quit gives is written before the process exits.
        Some(ending) => Box::new(move |outcome| {
            ending.end(outcome);
            exit_process(outcome);
        }),
    };
    let wiring = Wiring::single(
        settings,
        arguments.window,
        bundle,
        measurement,
        exit,
        replaceable,
    );
    Ok(wiring.run())
}

#[cfg(test)]
mod tests;

// Test fixtures do not open a native window. Production captures through GPUI.
#[cfg(test)]
fn initial_environment(
    root: dekto_core::NodeId,
    width: f64,
    height: f64,
) -> dekto_core::EnvironmentSnapshot {
    dekto_core::EnvironmentSnapshot {
        root,
        revision: 0,
        color_scheme: None,
        titlebar: dekto_core::Titlebar::default(),
        locale: std::sync::Arc::new(dekto_core::Locale::en_us()),
        window: dekto_core::WindowDimensions {
            width,
            height,
            scale: 1.0,
            font_scale: 1.0,
        },
    }
}
