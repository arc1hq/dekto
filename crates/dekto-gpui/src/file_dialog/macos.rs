//! The `AppKit` open and save panels (DLG-1): `NSOpenPanel` and `NSSavePanel` shown as a
//! sheet on the request's window.
//!
//! [`AppKitPanel::prepare`] runs inside the window's update and only finds the window's
//! `NSWindow`. The panel is created, configured and begun by [`Prepared::begin`], which
//! the controller calls from a main-thread task of its own, outside every GPUI update,
//! because `AppKit` may call GPUI's window callbacks back from inside
//! `beginSheetModalForWindow:completionHandler:`.
//!
//! The completion handler does one thing: it posts the response code on a bounded
//! channel. The answer future, polled by the controller's foreground task, takes the code
//! and only then reads the panel's URLs into owned paths, so no `AppKit` callback runs
//! Dekto work. The controller's teardown ends the sheet with `endSheet:returnCode:`
//! ([`crate::prompt::end_sheet`]); by then the request is resolved and its wait dropped,
//! so the handler's post finds no receiver.
//!
//! Everything a panel is told and everything it answers passes through the plain
//! functions below ([`open_settings`], [`save_settings`], [`answered`], [`opened`], [`saved`],
//! [`undoubled`]), which hold every rule and are tested without a panel. Paths stay
//! untrusted: [`dekto_core::files::Grants`] checks each one again on admission.

#![expect(
    unsafe_code,
    reason = "openPanel and savePanel can return nil although objc2-app-kit 0.3.2 types them non-null; only a nullable msg_send! avoids objc2's panic"
)]

use super::{Answer, Outcome, Panel, Prepared};
use crate::appkit::native_window;
use block2::RcBlock;
use dekto_core::files::{
    Choose, DialogKind, EntryKind, MAX_PICKED_FILES, OpenDialog, PickedEntry, SaveDialog,
};
use gpui::Window;
use objc2::{MainThreadMarker, class, msg_send, rc::Retained};
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel, NSSavePanel, NSWindow};
use objc2_foundation::{NSArray, NSOperatingSystemVersion, NSProcessInfo, NSString, NSURL};
use objc2_uniform_type_identifiers::UTType;
use std::{os::unix::ffi::OsStrExt, path::PathBuf};

/// Shows open and save panels as `AppKit` sheets. A window without an `AppKit` view,
/// such as GPUI's test window, answers `unavailable`.
pub(super) struct AppKitPanel;

impl Panel for AppKitPanel {
    fn prepare(&self, window: &mut Window) -> Prepared {
        let Some(native) = native_window(window) else {
            return super::unavailable();
        };
        let target = native.window;
        Prepared {
            begin: Box::new(move |kind, _| show(kind, &target)),
            end_sheet: crate::prompt::end_sheet(window),
        }
    }
}

/// One setting of an open panel only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenSetting {
    /// `canChooseFiles`.
    ChooseFiles(bool),
    /// `canChooseDirectories`.
    ChooseDirectories(bool),
    /// `allowsMultipleSelection`.
    MultipleSelection(bool),
    /// `resolvesAliases`: Finder's behaviour, an alias opens its target.
    ResolvesAliases(bool),
}

/// One setting of a save panel only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SaveSetting {
    /// `nameFieldStringValue`: the name filled in.
    Name(String),
    /// `allowsOtherFileTypes`: false keeps a saved name within the request's types.
    OtherFileTypes(bool),
}

/// One setting both panels take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SharedSetting {
    /// `canCreateDirectories`: the panel's New Folder button.
    CreateDirectories(bool),
    /// `allowedContentTypes` from these file extensions; never empty.
    Types(Vec<String>),
    /// `message`: text above the file list or the name field.
    Message(String),
    /// `prompt`: the default button's label.
    Prompt(String),
}

/// Everything one panel is set to before it shows, in the order it is applied: its own
/// settings, then those both panels take. The type parameter keeps an open panel's own
/// settings off a save panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Settings<Own> {
    /// This panel's own settings.
    pub(crate) own: Vec<Own>,
    /// The settings both panels take.
    pub(crate) shared: Vec<SharedSetting>,
}

/// The settings both panels take. Both may create folders (the save panel's New Folder
/// is expected); an empty `types` sets no filter, which allows every file.
fn shared_settings(
    types: &[String],
    message: Option<&String>,
    prompt: Option<&String>,
) -> Vec<SharedSetting> {
    let mut shared = vec![SharedSetting::CreateDirectories(true)];
    if !types.is_empty() {
        shared.push(SharedSetting::Types(types.to_vec()));
    }
    shared.extend(message.cloned().map(SharedSetting::Message));
    shared.extend(prompt.cloned().map(SharedSetting::Prompt));
    shared
}

/// The open panel an open request asks for. It resolves aliases, as Finder does: an
/// alias opens its target.
pub(crate) fn open_settings(open: &OpenDialog) -> Settings<OpenSetting> {
    Settings {
        own: vec![
            OpenSetting::ChooseFiles(open.choose.files()),
            OpenSetting::ChooseDirectories(open.choose.folders()),
            OpenSetting::MultipleSelection(open.multiple),
            OpenSetting::ResolvesAliases(true),
        ],
        shared: shared_settings(
            &open.types,
            open.message.as_ref(),
            open.button_label.as_ref(),
        ),
    }
}

/// The save panel a save request asks for. It allows no type outside the request's, so
/// `AppKit` adds the first one to a bare name.
pub(crate) fn save_settings(save: &SaveDialog) -> Settings<SaveSetting> {
    let mut own = vec![SaveSetting::OtherFileTypes(false)];
    own.extend(save.default_name.clone().map(SaveSetting::Name));
    Settings {
        own,
        shared: shared_settings(
            &save.types,
            save.message.as_ref(),
            save.button_label.as_ref(),
        ),
    }
}

/// One URL a panel returned, read into owned data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReturnedUrl {
    /// Whether it is a `file:` URL.
    pub(crate) file: bool,
    /// Its file system path (`NSURL::to_file_path`), with the bytes the file system
    /// gave, valid UTF-8 or not; `None` when it has none.
    pub(crate) path: Option<PathBuf>,
    /// Whether the URL names a directory (`hasDirectoryPath`, a trailing slash), read
    /// without touching the file system.
    pub(crate) directory: bool,
}

/// The outcome for a panel's response code, or `None` when its handler was released
/// without one: only `NSModalResponseOK` reads the choice (`chosen`); every other code,
/// `NSModalResponseCancel`, `NSModalResponseAbort` (the panel could not show) and a
/// teardown's code included, and a missing one, is a cancellation.
pub(crate) fn answered(
    response: Option<NSModalResponse>,
    chosen: impl FnOnce() -> Outcome,
) -> Outcome {
    match response {
        Some(code) if code == NSModalResponseOK => chosen(),
        Some(_) | None => Outcome::Cancelled,
    }
}

/// The entries an open panel's URLs give, in its order: a prefix that the first URL
/// without a file path ends (not a `file:` URL, or no path), as an invalid entry ends a
/// drop. `urls` is read lazily, so URLs past that one, or past `MAX_PICKED_FILES`, are
/// never converted. A request that offers one kind gives every entry that kind, since
/// `AppKit` lets the person choose only that kind; one that offers both takes the URL's
/// own directory flag. No URL is a cancellation; URLs of which none gives an entry are
/// `Unavailable`.
pub(crate) fn opened(urls: impl IntoIterator<Item = ReturnedUrl>, choose: Choose) -> Outcome {
    let mut urls = urls.into_iter().take(MAX_PICKED_FILES).peekable();
    if urls.peek().is_none() {
        return Outcome::Cancelled;
    }
    let entries: Vec<PickedEntry> = urls
        .map_while(|url| {
            let path = url.path.filter(|_| url.file)?;
            let kind = match (choose, url.directory) {
                (Choose::Folders, _) | (Choose::FilesAndFolders, true) => EntryKind::Directory,
                (Choose::Files, _) | (Choose::FilesAndFolders, false) => EntryKind::File,
            };
            Some(PickedEntry { path, kind })
        })
        .collect();
    if entries.is_empty() {
        Outcome::Unavailable
    } else {
        Outcome::Chosen(entries)
    }
}

/// The save target a save panel's URL gives, with [`undoubled`] applied: `Unavailable`
/// when the panel confirmed without a `file:` URL that has a path.
pub(crate) fn saved(url: Option<ReturnedUrl>, types: &[String], macos_15: bool) -> Outcome {
    match url.and_then(|url| url.path.filter(|_| url.file)) {
        Some(path) => Outcome::Chosen(vec![PickedEntry {
            path: undoubled(path, types, macos_15),
            kind: EntryKind::File,
        }]),
        None => Outcome::Unavailable,
    }
}

/// GPUI's workaround for a macOS 15 save panel that sometimes doubles a name's extension
/// (`a.sql` → `a.sql.s`, `a.txt` → `a.txt.txt`; `gpui_macos/src/platform.rs:972-983`, Zed
/// issue 16969): a name of exactly three dot-separated parts whose last part starts the
/// middle one loses its last part, on macOS 15 or later only. Dekto adds one condition:
/// with `types`, the middle part must be one of them (ASCII case-insensitive), so the
/// saved name keeps an allowed type; `a.txtx.txt` under `["txt"]` is what the panel
/// asked for and stays.
pub(crate) fn undoubled(mut path: PathBuf, types: &[String], macos_15: bool) -> PathBuf {
    if !macos_15 {
        return path;
    }
    let Some(name) = path.file_name() else {
        return path;
    };
    let parts: Vec<&[u8]> = name.as_bytes().split(|byte| *byte == b'.').collect();
    if let &[_, middle, last] = parts.as_slice()
        && middle.starts_with(last)
        && (types.is_empty()
            || types
                .iter()
                .any(|extension| extension.as_bytes().eq_ignore_ascii_case(middle)))
    {
        path.set_extension("");
    }
    path
}

/// Creates, configures and begins the panel `kind` asks for as a sheet on `window`, and
/// returns its answer. Runs on the main thread outside every GPUI update.
fn show(kind: DialogKind, window: &NSWindow) -> Answer {
    let unavailable = || -> Answer { Box::pin(std::future::ready(Outcome::Unavailable)) };
    let Some(main_thread) = MainThreadMarker::new() else {
        return unavailable();
    };
    let (sender, responses) = async_channel::bounded::<NSModalResponse>(1);
    // A full or closed channel means the request no longer waits: the controller took it
    // and ends this sheet itself.
    let handler = RcBlock::new(move |response: NSModalResponse| {
        let _ = sender.try_send(response);
    });
    match kind {
        DialogKind::Open(request) => {
            let Some(panel) = open_panel(main_thread) else {
                return unavailable();
            };
            let Settings { own, shared } = open_settings(&request);
            for setting in own {
                apply_open(&panel, setting);
            }
            for setting in shared {
                apply_shared(&panel, setting);
            }
            panel.beginSheetModalForWindow_completionHandler(window, &handler);
            Box::pin(async move {
                let response = responses.recv().await.ok();
                answered(response, || {
                    opened(
                        panel.URLs().iter().map(|url| returned(&url)),
                        request.choose,
                    )
                })
            })
        }
        DialogKind::Save(request) => {
            let Some(panel) = save_panel(main_thread) else {
                return unavailable();
            };
            let Settings { own, shared } = save_settings(&request);
            for setting in own {
                apply_save(&panel, setting);
            }
            for setting in shared {
                apply_shared(&panel, setting);
            }
            panel.beginSheetModalForWindow_completionHandler(window, &handler);
            Box::pin(async move {
                let response = responses.recv().await.ok();
                answered(response, || {
                    saved(
                        panel.URL().map(|url| returned(&url)),
                        &request.types,
                        at_least_macos_15(),
                    )
                })
            })
        }
    }
}

/// A new open panel, or `None` when `AppKit` returns nil.
fn open_panel(_: MainThreadMarker) -> Option<Retained<NSOpenPanel>> {
    // SAFETY: `+[NSOpenPanel openPanel]` takes no argument and returns an autoreleased
    // `NSOpenPanel *`, which objc2 retains; typing the result `Option` accepts the nil
    // GPUI's authors say it can return despite its nonnull annotation
    // (`gpui_macos/src/platform.rs:872-877`). The marker proves the main thread, which
    // `AppKit` requires for a panel.
    unsafe { msg_send![class!(NSOpenPanel), openPanel] }
}

/// A new save panel, or `None` when `AppKit` returns nil.
fn save_panel(_: MainThreadMarker) -> Option<Retained<NSSavePanel>> {
    // SAFETY: as for `open_panel`: `+[NSSavePanel savePanel]` takes no argument and
    // returns an autoreleased, possibly nil `NSSavePanel *`; the marker proves the main
    // thread.
    unsafe { msg_send![class!(NSSavePanel), savePanel] }
}

fn apply_open(panel: &NSOpenPanel, setting: OpenSetting) {
    match setting {
        OpenSetting::ChooseFiles(value) => panel.setCanChooseFiles(value),
        OpenSetting::ChooseDirectories(value) => panel.setCanChooseDirectories(value),
        OpenSetting::MultipleSelection(value) => panel.setAllowsMultipleSelection(value),
        OpenSetting::ResolvesAliases(value) => panel.setResolvesAliases(value),
    }
}

fn apply_save(panel: &NSSavePanel, setting: SaveSetting) {
    match setting {
        SaveSetting::Name(name) => panel.setNameFieldStringValue(&NSString::from_str(&name)),
        SaveSetting::OtherFileTypes(value) => panel.setAllowsOtherFileTypes(value),
    }
}

fn apply_shared(panel: &NSSavePanel, setting: SharedSetting) {
    match setting {
        SharedSetting::CreateDirectories(value) => panel.setCanCreateDirectories(value),
        SharedSetting::Types(types) => {
            // An extension the system does not know maps to a dynamic type, which still
            // filters. Were every type nil, the panel stays unfiltered rather than
            // showing nothing to choose.
            let mapped = content_types(&types);
            if !mapped.is_empty() {
                panel.setAllowedContentTypes(&NSArray::from_retained_slice(&mapped));
            }
        }
        SharedSetting::Message(message) => panel.setMessage(Some(&NSString::from_str(&message))),
        SharedSetting::Prompt(prompt) => panel.setPrompt(Some(&NSString::from_str(&prompt))),
    }
}

/// The content type of each extension, in order, skipping any `AppKit` has none for.
pub(crate) fn content_types(types: &[String]) -> Vec<Retained<UTType>> {
    types
        .iter()
        .filter_map(|extension| UTType::typeWithFilenameExtension(&NSString::from_str(extension)))
        .collect()
}

/// Reads one URL a panel returned into owned data, touching no file system.
pub(crate) fn returned(url: &NSURL) -> ReturnedUrl {
    let file = url.isFileURL();
    ReturnedUrl {
        file,
        path: if file { url.to_file_path() } else { None },
        directory: url.hasDirectoryPath(),
    }
}

/// Whether this is macOS 15 or later, where the double-extension workaround applies.
fn at_least_macos_15() -> bool {
    NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(NSOperatingSystemVersion {
        majorVersion: 15,
        minorVersion: 0,
        patchVersion: 0,
    })
}
