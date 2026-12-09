//! The `AppKit` panels' plain rules: the settings a request gives, the response and URL
//! mapping, the double-extension workaround and the extension → content type mapping.
//! Showing a panel needs a window server and a person, so it is checked on screen.

use crate::file_dialog::{
    Outcome,
    macos::{
        OpenSetting, ReturnedUrl, SaveSetting, Settings, SharedSetting, answered, content_types,
        open_settings, opened, returned, save_settings, saved, undoubled,
    },
};
use dekto_core::files::{Choose, EntryKind, MAX_PICKED_FILES, OpenDialog, PickedEntry, SaveDialog};
use objc2_app_kit::{NSModalResponseCancel, NSModalResponseOK};
use objc2_foundation::{NSString, NSURL};
use std::{cell::Cell, ffi::OsStr, os::unix::ffi::OsStrExt, path::PathBuf};

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn file(path: &str) -> ReturnedUrl {
    ReturnedUrl {
        file: true,
        path: Some(PathBuf::from(path)),
        directory: false,
    }
}

fn folder(path: &str) -> ReturnedUrl {
    ReturnedUrl {
        directory: true,
        ..file(path)
    }
}

fn entry(path: &str, kind: EntryKind) -> PickedEntry {
    PickedEntry {
        path: PathBuf::from(path),
        kind,
    }
}

#[test]
fn an_open_request_sets_its_choice_aliases_folders_and_only_the_options_it_gave() {
    let bare = OpenDialog {
        choose: Choose::Files,
        multiple: false,
        types: Vec::new(),
        message: None,
        button_label: None,
        writable: false,
    };
    assert_eq!(
        open_settings(&bare),
        Settings {
            own: vec![
                OpenSetting::ChooseFiles(true),
                OpenSetting::ChooseDirectories(false),
                OpenSetting::MultipleSelection(false),
                OpenSetting::ResolvesAliases(true),
            ],
            shared: vec![SharedSetting::CreateDirectories(true)],
        }
    );
    let full = OpenDialog {
        choose: Choose::FilesAndFolders,
        multiple: true,
        types: strings(&["png", "JPG"]),
        message: Some("Pick photos".to_owned()),
        button_label: Some("Import".to_owned()),
        writable: true,
    };
    assert_eq!(
        open_settings(&full),
        Settings {
            own: vec![
                OpenSetting::ChooseFiles(true),
                OpenSetting::ChooseDirectories(true),
                OpenSetting::MultipleSelection(true),
                OpenSetting::ResolvesAliases(true),
            ],
            shared: vec![
                SharedSetting::CreateDirectories(true),
                SharedSetting::Types(strings(&["png", "JPG"])),
                SharedSetting::Message("Pick photos".to_owned()),
                SharedSetting::Prompt("Import".to_owned()),
            ],
        }
    );
    let folders = OpenDialog {
        choose: Choose::Folders,
        ..bare
    };
    assert_eq!(
        open_settings(&folders).own[..2],
        [
            OpenSetting::ChooseFiles(false),
            OpenSetting::ChooseDirectories(true)
        ]
    );
}

#[test]
fn a_save_request_keeps_the_name_within_its_types_and_fills_in_its_default_name() {
    let bare = SaveDialog {
        default_name: None,
        types: Vec::new(),
        message: None,
        button_label: None,
    };
    assert_eq!(
        save_settings(&bare),
        Settings {
            own: vec![SaveSetting::OtherFileTypes(false)],
            shared: vec![SharedSetting::CreateDirectories(true)],
        }
    );
    let full = SaveDialog {
        default_name: Some("Notes".to_owned()),
        types: strings(&["txt", "md"]),
        message: Some("Export the notes".to_owned()),
        button_label: Some("Export".to_owned()),
    };
    assert_eq!(
        save_settings(&full),
        Settings {
            own: vec![
                SaveSetting::OtherFileTypes(false),
                SaveSetting::Name("Notes".to_owned()),
            ],
            shared: vec![
                SharedSetting::CreateDirectories(true),
                SharedSetting::Types(strings(&["txt", "md"])),
                SharedSetting::Message("Export the notes".to_owned()),
                SharedSetting::Prompt("Export".to_owned()),
            ],
        }
    );
}

#[test]
fn only_an_ok_response_reads_the_choice_and_every_other_code_cancels() {
    let read = Cell::new(0);
    let choice = || {
        read.set(read.get() + 1);
        Outcome::Chosen(vec![entry("/a.txt", EntryKind::File)])
    };
    assert_eq!(
        answered(Some(NSModalResponseOK), choice),
        Outcome::Chosen(vec![entry("/a.txt", EntryKind::File)])
    );
    assert_eq!(read.get(), 1);
    // Cancel, Abort (the panel could not show), Stop, the alert teardown's code, and a
    // handler released without a code.
    for response in [
        Some(NSModalResponseCancel),
        Some(-1000),
        Some(-1001),
        Some(isize::MAX),
        Some(2),
        None,
    ] {
        assert_eq!(
            answered(response, choice),
            Outcome::Cancelled,
            "{response:?}"
        );
    }
    assert_eq!(read.get(), 1);
}

#[test]
fn open_urls_give_a_prefix_that_the_first_url_without_a_file_path_ends() {
    let not_file = ReturnedUrl {
        file: false,
        ..file("/remote.txt")
    };
    let no_path = ReturnedUrl {
        path: None,
        ..file("/")
    };
    assert_eq!(
        opened(
            [
                file("/a.txt"),
                file("/b.txt"),
                not_file.clone(),
                file("/c.txt")
            ],
            Choose::Files
        ),
        Outcome::Chosen(vec![
            entry("/a.txt", EntryKind::File),
            entry("/b.txt", EntryKind::File),
        ])
    );
    assert_eq!(
        opened(
            [file("/a.txt"), no_path.clone(), file("/c.txt")],
            Choose::Files
        ),
        Outcome::Chosen(vec![entry("/a.txt", EntryKind::File)])
    );
    assert_eq!(
        opened([not_file, file("/a.txt")], Choose::Files),
        Outcome::Unavailable
    );
    assert_eq!(opened([no_path], Choose::Files), Outcome::Unavailable);
    assert_eq!(opened([], Choose::Files), Outcome::Cancelled);
}

#[test]
fn open_urls_are_converted_lazily_and_never_past_the_pick_cap() {
    let converted = Cell::new(0_usize);
    let urls = (0..MAX_PICKED_FILES + 50).map(|index| {
        converted.set(converted.get() + 1);
        file(&format!("/{index}.txt"))
    });
    let Outcome::Chosen(entries) = opened(urls, Choose::Files) else {
        panic!("a choice");
    };
    assert_eq!(entries.len(), MAX_PICKED_FILES);
    assert_eq!(converted.get(), MAX_PICKED_FILES);

    converted.set(0);
    let urls = (0..10).map(|index| {
        converted.set(converted.get() + 1);
        if index == 2 {
            ReturnedUrl {
                file: false,
                ..file("/x")
            }
        } else {
            file(&format!("/{index}.txt"))
        }
    });
    assert!(matches!(opened(urls, Choose::Files), Outcome::Chosen(entries) if entries.len() == 2));
    assert_eq!(
        converted.get(),
        3,
        "no URL past the one that ends the prefix"
    );
}

#[test]
fn an_entry_kind_follows_the_one_kind_offered_and_the_url_when_both_are() {
    assert_eq!(
        opened([folder("/Doc.pages/"), file("/b.txt")], Choose::Files),
        Outcome::Chosen(vec![
            entry("/Doc.pages/", EntryKind::File),
            entry("/b.txt", EntryKind::File),
        ]),
        "a package chosen where only files are offered is a file"
    );
    assert_eq!(
        opened([file("/Photos")], Choose::Folders),
        Outcome::Chosen(vec![entry("/Photos", EntryKind::Directory)])
    );
    assert_eq!(
        opened(
            [folder("/Photos/"), file("/a.txt")],
            Choose::FilesAndFolders
        ),
        Outcome::Chosen(vec![
            entry("/Photos/", EntryKind::Directory),
            entry("/a.txt", EntryKind::File),
        ])
    );
}

#[test]
fn a_path_that_is_not_utf8_keeps_its_bytes() {
    let raw = PathBuf::from(OsStr::from_bytes(b"/Volumes/share/caf\xe9.txt"));
    let url = ReturnedUrl {
        file: true,
        path: Some(raw.clone()),
        directory: false,
    };
    assert_eq!(
        opened([url.clone()], Choose::Files),
        Outcome::Chosen(vec![PickedEntry {
            path: raw.clone(),
            kind: EntryKind::File
        }])
    );
    assert_eq!(
        saved(Some(url), &[], true),
        Outcome::Chosen(vec![PickedEntry {
            path: raw,
            kind: EntryKind::File
        }])
    );
}

#[test]
fn a_save_url_gives_one_file_target_or_none_at_all() {
    assert_eq!(
        saved(Some(file("/notes/a.txt.txt")), &strings(&["txt"]), true),
        Outcome::Chosen(vec![entry("/notes/a.txt", EntryKind::File)])
    );
    assert_eq!(
        saved(Some(file("/notes/a.txt.txt")), &strings(&["txt"]), false),
        Outcome::Chosen(vec![entry("/notes/a.txt.txt", EntryKind::File)])
    );
    assert_eq!(
        saved(
            Some(ReturnedUrl {
                file: false,
                ..file("/a.txt")
            }),
            &[],
            true
        ),
        Outcome::Unavailable
    );
    assert_eq!(
        saved(
            Some(ReturnedUrl {
                path: None,
                ..file("/")
            }),
            &[],
            true
        ),
        Outcome::Unavailable
    );
    assert_eq!(saved(None, &[], true), Outcome::Unavailable);
}

#[test]
fn a_doubled_extension_loses_its_last_part_on_macos_15_within_the_types() {
    let undouble = |path: &str, types: &[&str], macos_15: bool| {
        undoubled(PathBuf::from(path), &strings(types), macos_15)
    };
    // GPUI's cases (Zed issue 16969).
    assert_eq!(undouble("/d/a.sql.s", &[], true), PathBuf::from("/d/a.sql"));
    assert_eq!(
        undouble("/d/a.txt.txt", &[], true),
        PathBuf::from("/d/a.txt")
    );
    assert_eq!(
        undouble("/d/a.txtx.txt", &[], true),
        PathBuf::from("/d/a.txtx")
    );
    // Before macOS 15 the workaround never applies.
    assert_eq!(
        undouble("/d/a.txt.txt", &[], false),
        PathBuf::from("/d/a.txt.txt")
    );
    // With types, the kept extension must be one of them, ignoring ASCII case.
    assert_eq!(
        undouble("/d/a.txt.txt", &["md", "TXT"], true),
        PathBuf::from("/d/a.txt")
    );
    assert_eq!(
        undouble("/d/a.txtx.txt", &["txt"], true),
        PathBuf::from("/d/a.txtx.txt")
    );
    // Only a name of exactly three parts whose last starts the middle one.
    assert_eq!(undouble("/d/a.txt", &[], true), PathBuf::from("/d/a.txt"));
    assert_eq!(
        undouble("/d/a.tar.gz", &[], true),
        PathBuf::from("/d/a.tar.gz")
    );
    assert_eq!(
        undouble("/d/a.b.txt.txt", &[], true),
        PathBuf::from("/d/a.b.txt.txt")
    );
    assert_eq!(
        undouble("/x.y.y/a.md", &[], true),
        PathBuf::from("/x.y.y/a.md")
    );
}

#[test]
fn every_valid_extension_maps_to_a_content_type_an_unknown_one_to_a_dynamic_type() {
    let mapped = content_types(&strings(&["png", "TXT", "dekto"]));
    let identifiers: Vec<String> = mapped
        .iter()
        .map(|content| content.identifier().to_string())
        .collect();
    assert_eq!(identifiers.len(), 3, "{identifiers:?}");
    assert_eq!(identifiers[0], "public.png");
    assert_eq!(identifiers[1], "public.plain-text");
    assert!(mapped[2].isDynamic(), "{identifiers:?}");
    assert!(!mapped[0].isDynamic());
}

#[test]
fn a_returned_url_keeps_its_file_path_bytes_and_directory_flag() {
    let plain = NSURL::from_file_path("/Users/a/notes.txt").unwrap();
    assert_eq!(returned(&plain), file("/Users/a/notes.txt"));
    let directory = NSURL::from_directory_path("/Users/a/Photos").unwrap();
    assert_eq!(returned(&directory), folder("/Users/a/Photos"));
    let web = NSURL::URLWithString(&NSString::from_str("https://example.com/a.txt")).unwrap();
    assert_eq!(
        returned(&web),
        ReturnedUrl {
            file: false,
            path: None,
            directory: false
        }
    );
    // A name a non-UTF-8 volume stores (Latin-1 "café") keeps its bytes through NSURL.
    let raw = PathBuf::from(OsStr::from_bytes(b"/Volumes/share/caf\xe9.txt"));
    let latin = NSURL::from_file_path(&raw).unwrap();
    assert_eq!(returned(&latin).path, Some(raw));
}
