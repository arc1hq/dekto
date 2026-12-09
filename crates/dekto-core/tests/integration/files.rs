//! The session's file handle table and the dialog and file service types (DLG-1).

use dekto_core::files::{
    Choose, DialogKind, DialogRequest, DialogRequestId, DialogResult, EntryKind, FileHandle,
    FileOperation, FileRequest, FileResult, Grants, MAX_DIALOG_LABEL_BYTES,
    MAX_DIALOG_MESSAGE_BYTES, MAX_DIALOG_NAME_BYTES, MAX_DIALOG_TYPE_BYTES, MAX_DIALOG_TYPES,
    MAX_FILE_HANDLES, MAX_FILE_READ_BYTES, MAX_FILE_WRITE_BYTES, MAX_LIST_ENTRIES, MAX_PICK_BYTES,
    MAX_PICKED_FILES, OpenDialog, PickedEntry, PickedFile, Right, SaveDialog, SaveTarget,
};
use dekto_core::{
    FIRST_NODE_ID, HostApiError, HostApiPolicy, HostApiReplyError, MAX_DROP_HANDLES,
    MAX_DROP_NAME_BYTES, MAX_DROP_PATH_BYTES, NodeId,
};
use std::path::{Path, PathBuf};

fn files(count: usize) -> Vec<PickedEntry> {
    (0..count)
        .map(|index| PickedEntry {
            path: format!("/private/{index}.txt").into(),
            kind: EntryKind::File,
        })
        .collect()
}

fn entry(path: &str, kind: EntryKind) -> PickedEntry {
    PickedEntry {
        path: path.into(),
        kind,
    }
}

fn drops(count: usize) -> Vec<PathBuf> {
    (0..count)
        .map(|index| format!("/private/{index}.png").into())
        .collect()
}

fn folder(grants: &mut Grants, writable: bool) -> FileHandle {
    grants.admit_open(
        &[entry("/private/folder", EntryKind::Directory)],
        writable,
        false,
    )[0]
    .handle
}

#[test]
fn picks_admit_a_prefix_under_every_cap() {
    let mut grants = Grants::default();
    let picked = grants.admit_open(&files(300), false, false);
    assert_eq!(picked.len(), MAX_PICKED_FILES);
    assert_eq!(picked[0].name, "0.txt");
    assert_eq!(picked[0].kind, EntryKind::File);
    assert!(picked.iter().all(|pick| pick.path.is_none()));
    for invalid in [
        format!("/{}", "é".repeat(MAX_DROP_NAME_BYTES / 2 + 1)),
        format!("/{}/a", "x/".repeat(MAX_DROP_PATH_BYTES / 2)),
        "/private/nu\0l.txt".into(),
        "relative.txt".into(),
        "/".into(),
    ] {
        let offered = [
            entry("/first.txt", EntryKind::File),
            entry(&invalid, EntryKind::File),
            entry("/last.txt", EntryKind::File),
        ];
        assert_eq!(
            grants.admit_open(&offered, false, true).len(),
            1,
            "{invalid}"
        );
    }
    let name = "é".repeat(MAX_DROP_NAME_BYTES / 2);
    let picked = grants.admit_open(&[entry(&format!("/{name}"), EntryKind::File)], false, false);
    assert_eq!(picked[0].name.len(), MAX_DROP_NAME_BYTES);
    let exact = format!("/{}/x", "d".repeat(MAX_DROP_PATH_BYTES - 3));
    let picked = grants.admit_open(&[entry(&exact, EntryKind::File)], false, true);
    assert_eq!(
        picked[0].path.as_ref().map(String::len),
        Some(MAX_DROP_PATH_BYTES)
    );
    let long = format!("/{}/a.txt", "dir/".repeat(900));
    let offered = vec![entry(&long, EntryKind::File); MAX_PICKED_FILES];
    let picked = grants.admit_open(&offered, false, true);
    let entry_bytes = picked[0].name.len() + picked[0].path.as_ref().map_or(0, String::len);
    assert_eq!(picked.len(), MAX_PICK_BYTES / entry_bytes);
}

#[test]
fn paths_are_revealed_only_when_granted() {
    let mut grants = Grants::default();
    let hidden = grants.admit_open(&files(1), false, false);
    assert_eq!(hidden[0].path, None);
    let shown = grants.admit_open(&files(1), false, true);
    assert_eq!(shown[0].path.as_deref(), Some("/private/0.txt"));
    let target = grants.admit_save(Path::new("/private/out.txt"), true);
    assert_eq!(
        target.map(|target| (target.name, target.path)),
        Some(("out.txt".into(), Some("/private/out.txt".into())))
    );
    assert_eq!(
        grants
            .admit_save(Path::new("/private/out.txt"), false)
            .and_then(|target| target.path),
        None
    );
    let policy = HostApiPolicy::default();
    assert!(policy.file_dialogs);
    assert!(!policy.reveal_picked_paths);
    assert!(!policy.reveal_dropped_paths);
}

#[test]
fn a_save_target_breaking_a_drop_rule_admits_nothing() {
    let mut grants = Grants::default();
    for invalid in ["relative.txt", "/", "/a\0b"] {
        assert_eq!(grants.admit_save(Path::new(invalid), false), None);
    }
    assert!(grants.is_empty());
}

#[test]
fn rights_follow_where_a_handle_came_from() {
    let mut grants = Grants::default();
    let dropped = grants.admit_drop(&drops(1), false).unwrap()[0].handle;
    let read_only = grants.admit_open(&files(1), false, false)[0].handle;
    let writable = grants.admit_open(&files(1), true, false)[0].handle;
    let folder = folder(&mut grants, false);
    let target = grants
        .admit_save(Path::new("/private/out.txt"), false)
        .map(|target| target.handle)
        .unwrap();
    let cases = [
        (dropped, Right::Read, Ok(())),
        (dropped, Right::Write, Err(HostApiError::PermissionDenied)),
        (dropped, Right::List, Err(HostApiError::NotAFile)),
        (read_only, Right::Read, Ok(())),
        (read_only, Right::Write, Err(HostApiError::PermissionDenied)),
        (writable, Right::Read, Ok(())),
        (writable, Right::Write, Ok(())),
        (folder, Right::List, Ok(())),
        (folder, Right::Read, Err(HostApiError::NotAFile)),
        (folder, Right::Write, Err(HostApiError::NotAFile)),
        (target, Right::Write, Ok(())),
        (target, Right::Read, Err(HostApiError::PermissionDenied)),
        (target, Right::List, Err(HostApiError::PermissionDenied)),
    ];
    for (handle, right, expected) in cases {
        assert_eq!(
            grants.check(handle, right),
            expected,
            "{handle:?} {right:?}"
        );
    }
    assert_eq!(
        grants.resolve_for(read_only, Right::Write),
        Err(HostApiError::PermissionDenied)
    );
    assert_eq!(
        grants.resolve_for(writable, Right::Write),
        Ok(PathBuf::from("/private/0.txt"))
    );
    let unknown = FileHandle::new(u32::MAX).unwrap();
    assert!(!grants.contains(unknown));
    assert_eq!(
        grants.check(unknown, Right::Read),
        Err(HostApiError::NotFound)
    );
    assert_eq!(
        grants.resolve_for(unknown, Right::Read),
        Err(HostApiError::NotFound)
    );
}

#[test]
fn a_save_target_reads_only_after_a_write_succeeds() {
    let mut grants = Grants::default();
    let target = grants
        .admit_save(Path::new("/private/out.txt"), false)
        .map(|target| target.handle)
        .unwrap();
    assert_eq!(
        grants.check(target, Right::Read),
        Err(HostApiError::PermissionDenied)
    );
    grants.record_write(target);
    assert_eq!(grants.check(target, Right::Read), Ok(()));
    assert_eq!(grants.check(target, Right::Write), Ok(()));
    // A read-only pick and a folder gain nothing from a write report.
    let read_only = grants.admit_open(&files(1), false, false)[0].handle;
    grants.record_write(read_only);
    assert_eq!(
        grants.check(read_only, Right::Write),
        Err(HostApiError::PermissionDenied)
    );
    let writable_folder = folder(&mut grants, true);
    grants.record_write(writable_folder);
    assert_eq!(
        grants.check(writable_folder, Right::Read),
        Err(HostApiError::NotAFile)
    );
    grants.record_write(FileHandle::new(u32::MAX).unwrap());
}

#[test]
fn listed_entries_inherit_the_folders_write_right() {
    let mut grants = Grants::default();
    let children = [
        entry("/private/folder/a.txt", EntryKind::File),
        entry("/private/folder/sub", EntryKind::Directory),
    ];
    for writable in [false, true] {
        let folder = folder(&mut grants, writable);
        let listed = grants.admit_listing(folder, &children, false).unwrap();
        assert_eq!(
            listed.iter().map(|entry| entry.kind).collect::<Vec<_>>(),
            [EntryKind::File, EntryKind::Directory]
        );
        let (file, sub) = (listed[0].handle, listed[1].handle);
        assert_eq!(grants.check(file, Right::Read), Ok(()));
        assert_eq!(grants.check(sub, Right::List), Ok(()));
        let write = if writable {
            Ok(())
        } else {
            Err(HostApiError::PermissionDenied)
        };
        assert_eq!(grants.check(file, Right::Write), write);
        // A subfolder passes the right on one more level.
        let deeper = grants
            .admit_listing(
                sub,
                &[entry("/private/folder/sub/b.txt", EntryKind::File)],
                false,
            )
            .unwrap();
        assert_eq!(grants.check(deeper[0].handle, Right::Write), write);
    }
    let parent = folder(&mut grants, false);
    let listed = grants
        .admit_listing(parent, &files(MAX_LIST_ENTRIES + 1), false)
        .unwrap();
    assert_eq!(listed.len(), MAX_LIST_ENTRIES);
}

#[test]
fn a_listing_needs_a_live_folder() {
    let mut grants = Grants::default();
    let file = grants.admit_open(&files(1), true, false)[0].handle;
    let target = grants
        .admit_save(Path::new("/private/out.txt"), false)
        .map(|target| target.handle)
        .unwrap();
    let before = grants.len();
    for (handle, expected) in [
        (file, HostApiError::NotAFile),
        (target, HostApiError::PermissionDenied),
        (FileHandle::new(u32::MAX).unwrap(), HostApiError::NotFound),
    ] {
        assert_eq!(
            grants.admit_listing(handle, &files(1), false),
            Err(expected)
        );
    }
    assert_eq!(grants.len(), before);
}

/// A listed name that is not UTF-8 (possible on some volumes, never on APFS) shows its
/// invalid bytes as U+FFFD, while the table keeps the real path, so the entry still opens.
#[cfg(unix)]
#[test]
fn a_listed_name_that_is_not_utf8_reaches_js_lossy_and_keeps_its_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let mut grants = Grants::default();
    let folder = folder(&mut grants, false);
    let path = Path::new("/private/folder").join(std::ffi::OsStr::from_bytes(b"a\xffb.txt"));
    let listed = grants
        .admit_listing(
            folder,
            &[PickedEntry {
                path: path.clone(),
                kind: EntryKind::File,
            }],
            false,
        )
        .unwrap();
    assert_eq!(listed[0].name, "a\u{fffd}b.txt");
    assert_eq!(grants.resolve_for(listed[0].handle, Right::Read), Ok(path));
}

#[test]
fn whole_groups_are_evicted_oldest_first_across_drops_picks_and_listings() {
    assert_eq!(MAX_FILE_HANDLES, MAX_DROP_HANDLES);
    let mut grants = Grants::default();
    let oldest = grants.admit_drop(&drops(3), false).unwrap();
    let pick = grants.admit_open(&files(200), false, false);
    let folder = folder(&mut grants, false);
    let listing = grants.admit_listing(folder, &files(1000), false).unwrap();
    let mut issued = 3 + 200 + 1 + 1000;
    while issued + 256 <= MAX_FILE_HANDLES {
        issued += grants.admit_drop(&drops(256), false).unwrap().len();
    }
    let filler = grants.admit_open(&files(MAX_FILE_HANDLES - issued), false, false);
    assert_eq!(grants.len(), MAX_FILE_HANDLES);
    let newest = grants
        .admit_save(Path::new("/private/out.txt"), false)
        .unwrap();
    // The table was full, so the oldest group (three handles) went as a whole.
    assert_eq!(grants.len(), MAX_FILE_HANDLES - 2);
    assert!(oldest.iter().all(|file| !grants.contains(file.handle)));
    assert!(pick.iter().all(|file| grants.contains(file.handle)));
    assert!(grants.contains(folder));
    assert!(listing.iter().all(|file| grants.contains(file.handle)));
    assert!(filler.iter().all(|file| grants.contains(file.handle)));
    let newest_handle = u32::try_from(MAX_FILE_HANDLES + 1).unwrap();
    assert_eq!(newest.handle.get(), newest_handle);
    // A picks group of 200 is the next to go, again whole.
    grants.admit_open(&files(4), false, false);
    assert!(pick.iter().all(|file| !grants.contains(file.handle)));
    assert!(grants.contains(folder));
    assert_eq!(grants.len(), MAX_FILE_HANDLES - 200 + 2);
    // Handles only increase; nothing evicted is issued again.
    let next = grants.admit_drop(&drops(1), false).unwrap()[0].handle;
    assert_eq!(next.get(), newest_handle + 5);
}

fn open(options: impl FnOnce(&mut OpenDialog)) -> DialogRequest {
    let mut dialog = OpenDialog {
        choose: Choose::Files,
        multiple: false,
        types: Vec::new(),
        message: None,
        button_label: None,
        writable: false,
    };
    options(&mut dialog);
    DialogRequest {
        root: NodeId::new(0).unwrap(),
        kind: DialogKind::Open(dialog),
    }
}

fn save(options: impl FnOnce(&mut SaveDialog)) -> DialogRequest {
    let mut dialog = SaveDialog {
        default_name: None,
        types: Vec::new(),
        message: None,
        button_label: None,
    };
    options(&mut dialog);
    DialogRequest {
        root: NodeId::new(0).unwrap(),
        kind: DialogKind::Save(dialog),
    }
}

#[test]
fn dialog_types_are_bounded_bare_extensions() {
    let ok = Ok(());
    let invalid = Err(HostApiError::InvalidArgument);
    let large = Err(HostApiError::TooLarge);
    let longest = "a".repeat(MAX_DIALOG_TYPE_BYTES);
    let cases: [(&[String], Result<(), HostApiError>); 14] = [
        (&[], ok),
        (
            &["png".into(), "JPG".into(), "tar+gz".into(), "a-b_c".into()],
            ok,
        ),
        (&["7z".into()], ok),
        (std::slice::from_ref(&longest), ok),
        (&[format!("{longest}a")], large),
        (&vec!["png".into(); MAX_DIALOG_TYPES], ok),
        (&vec!["png".into(); MAX_DIALOG_TYPES + 1], large),
        (&[".png".into()], invalid),
        (&["tar.gz".into()], invalid),
        (&["a/b".into()], invalid),
        (&[String::new()], invalid),
        (&["_a".into()], invalid),
        (&["pn g".into()], invalid),
        (&["pñg".into()], invalid),
    ];
    for (types, expected) in cases {
        assert_eq!(
            open(|dialog| dialog.types = types.to_vec()).validate(),
            expected,
            "{types:?}"
        );
        assert_eq!(
            save(|dialog| dialog.types = types.to_vec()).validate(),
            expected,
            "{types:?}"
        );
    }
}

#[test]
fn dialog_strings_follow_their_caps_and_character_rules() {
    let ok = Ok(());
    let invalid = Err(HostApiError::InvalidArgument);
    let large = Err(HostApiError::TooLarge);
    let message_cases = [
        (String::new(), ok),
        ("Line one\nline two".into(), ok),
        ("é".repeat(MAX_DIALOG_MESSAGE_BYTES / 2), ok),
        ("a".repeat(MAX_DIALOG_MESSAGE_BYTES + 1), large),
        ("a\0b".into(), invalid),
    ];
    for (message, expected) in message_cases {
        assert_eq!(
            open(|dialog| dialog.message = Some(message.clone())).validate(),
            expected
        );
        assert_eq!(
            save(|dialog| dialog.message = Some(message.clone())).validate(),
            expected
        );
    }
    let label_cases = [
        ("Import".into(), ok),
        ("a".repeat(MAX_DIALOG_LABEL_BYTES), ok),
        ("a".repeat(MAX_DIALOG_LABEL_BYTES + 1), large),
        (String::new(), invalid),
        ("a\nb".into(), invalid),
        ("a\rb".into(), invalid),
        ("a\0b".into(), invalid),
    ];
    for (label, expected) in label_cases {
        assert_eq!(
            open(|dialog| dialog.button_label = Some(label.clone())).validate(),
            expected
        );
        assert_eq!(
            save(|dialog| dialog.button_label = Some(label.clone())).validate(),
            expected
        );
    }
    let name_cases = [
        ("Untitled.txt".into(), ok),
        ("no extension".into(), ok),
        ("a".repeat(MAX_DIALOG_NAME_BYTES), ok),
        ("a".repeat(MAX_DIALOG_NAME_BYTES + 1), large),
        (String::new(), invalid),
        (".hidden".into(), invalid),
        ("a/b.txt".into(), invalid),
        ("a\0b".into(), invalid),
    ];
    for (name, expected) in name_cases {
        assert_eq!(
            save(|dialog| dialog.default_name = Some(name.clone())).validate(),
            expected
        );
    }
}

#[test]
fn a_dialog_names_a_window_root() {
    let mut request = open(|_| {});
    request.root = NodeId::new(FIRST_NODE_ID - 1).unwrap();
    assert_eq!(request.validate(), Ok(()));
    request.root = NodeId::new(FIRST_NODE_ID).unwrap();
    assert_eq!(request.validate(), Err(HostApiError::InvalidRoot));
}

#[test]
fn choose_cannot_be_nothing() {
    assert_eq!(Choose::new(false, false), None);
    for (files, folders) in [(true, false), (false, true), (true, true)] {
        let choose = Choose::new(files, folders).unwrap();
        assert_eq!((choose.files(), choose.folders()), (files, folders));
    }
}

fn picked(name: &str) -> PickedFile {
    PickedFile {
        handle: FileHandle::new(1).unwrap(),
        name: name.into(),
        kind: EntryKind::File,
        path: None,
    }
}

#[test]
fn dialog_results_must_answer_their_request() {
    let single = open(|_| {}).kind;
    let multiple = open(|dialog| dialog.multiple = true).kind;
    let save = save(|_| {}).kind;
    let target = SaveTarget {
        handle: FileHandle::new(1).unwrap(),
        name: "out.txt".into(),
        path: None,
    };
    let two = DialogResult::Opened(vec![picked("a"), picked("b")]);
    assert_eq!(two.validate(&multiple), Ok(()));
    assert_eq!(two.validate(&single), Err(HostApiReplyError::TooLarge));
    let too_many = DialogResult::Opened(vec![picked("a"); MAX_PICKED_FILES + 1]);
    assert_eq!(
        too_many.validate(&multiple),
        Err(HostApiReplyError::TooLarge)
    );
    let name = "a".repeat(MAX_PICK_BYTES / 2 + 1);
    let too_long = DialogResult::Opened(vec![picked(&name), picked(&name)]);
    assert_eq!(
        too_long.validate(&multiple),
        Err(HostApiReplyError::TooLarge)
    );
    assert_eq!(DialogResult::Opened(Vec::new()).validate(&single), Ok(()));
    assert_eq!(DialogResult::Saved(target.clone()).validate(&save), Ok(()));
    assert_eq!(
        DialogResult::Saved(target).validate(&single),
        Err(HostApiReplyError::Kind)
    );
    assert_eq!(
        DialogResult::Opened(Vec::new()).validate(&save),
        Err(HostApiReplyError::Kind)
    );
    for kind in [&single, &save] {
        assert_eq!(DialogResult::Cancelled.validate(kind), Ok(()));
    }
}

#[test]
fn file_requests_need_their_right_and_bound_writes() {
    let handle = FileHandle::new(1).unwrap();
    let request = |operation| FileRequest { handle, operation };
    let rights = [
        (FileOperation::ReadText, Right::Read),
        (FileOperation::ReadBytes, Right::Read),
        (FileOperation::WriteText(String::new()), Right::Write),
        (FileOperation::WriteBytes(Vec::new()), Right::Write),
        (FileOperation::List, Right::List),
    ];
    for (operation, right) in rights {
        assert_eq!(operation.right(), right);
        assert_eq!(request(operation).validate(), Ok(()));
    }
    let largest = vec![0; MAX_FILE_WRITE_BYTES];
    assert_eq!(
        request(FileOperation::WriteBytes(largest.clone())).validate(),
        Ok(())
    );
    let mut over = largest;
    over.push(0);
    assert_eq!(
        request(FileOperation::WriteBytes(over)).validate(),
        Err(HostApiError::TooLarge)
    );
    let text = "a".repeat(MAX_FILE_WRITE_BYTES + 1);
    assert_eq!(
        request(FileOperation::WriteText(text)).validate(),
        Err(HostApiError::TooLarge)
    );
}

#[test]
fn file_results_must_answer_their_operation() {
    let write = FileOperation::WriteText(String::new());
    let fits = [
        (FileResult::Text(String::new()), FileOperation::ReadText),
        (
            FileResult::Bytes(vec![0; MAX_FILE_READ_BYTES]),
            FileOperation::ReadBytes,
        ),
        (FileResult::Written, write.clone()),
        (FileResult::Written, FileOperation::WriteBytes(Vec::new())),
        (
            FileResult::Listing {
                entries: vec![picked("a")],
                total: 7,
            },
            FileOperation::List,
        ),
    ];
    for (result, operation) in fits {
        assert_eq!(result.validate(&operation), Ok(()), "{result:?}");
    }
    let too_large = [
        (
            FileResult::Bytes(vec![0; MAX_FILE_READ_BYTES + 1]),
            FileOperation::ReadBytes,
        ),
        (
            FileResult::Text("a".repeat(MAX_FILE_READ_BYTES + 1)),
            FileOperation::ReadText,
        ),
        (
            FileResult::Listing {
                entries: vec![picked("a"); MAX_LIST_ENTRIES + 1],
                total: u32::MAX,
            },
            FileOperation::List,
        ),
        (
            FileResult::Listing {
                entries: vec![picked("a"), picked("b")],
                total: 1,
            },
            FileOperation::List,
        ),
    ];
    for (result, operation) in too_large {
        assert_eq!(
            result.validate(&operation),
            Err(HostApiReplyError::TooLarge),
            "{result:?}"
        );
    }
    assert_eq!(
        FileResult::Written.validate(&FileOperation::ReadText),
        Err(HostApiReplyError::Kind)
    );
    assert_eq!(
        FileResult::Text(String::new()).validate(&FileOperation::ReadBytes),
        Err(HostApiReplyError::Kind)
    );
    assert_eq!(
        FileResult::Bytes(Vec::new()).validate(&write),
        Err(HostApiReplyError::Kind)
    );
}

#[test]
fn debug_shows_lengths_never_contents_or_paths() {
    let secret = "secret contents";
    for debug in [
        format!("{:?}", FileOperation::WriteText(secret.into())),
        format!("{:?}", FileOperation::WriteBytes(secret.into())),
        format!("{:?}", FileResult::Text(secret.into())),
        format!("{:?}", FileResult::Bytes(secret.into())),
    ] {
        assert!(!debug.contains("secret"), "{debug}");
        assert!(
            debug.contains(&format!("bytes: {}", secret.len())),
            "{debug}"
        );
    }
    let mut grants = Grants::default();
    grants
        .admit_drop(&[PathBuf::from("/Users/secret/a.png")], false)
        .unwrap();
    let debug = format!("{grants:?}");
    assert!(!debug.contains("secret"), "{debug}");
    assert!(debug.contains("handles: 1"), "{debug}");
    let debug = format!("{:?}", entry("/Users/secret/a.png", EntryKind::File));
    assert!(!debug.contains("secret"), "{debug}");
    assert!(debug.contains("path_bytes: 19"), "{debug}");
}

#[test]
fn new_error_codes_and_request_identities() {
    for (error, code) in [
        (HostApiError::NotFound, "not_found"),
        (HostApiError::NotAFile, "not_a_file"),
        (HostApiError::IoFailed, "io_failed"),
    ] {
        assert_eq!(error.code(), code);
        assert_eq!(error.to_string(), format!("host API: {code}"));
    }
    assert_ne!(DialogRequestId::FIRST.next(), Some(DialogRequestId::FIRST));
    let mut id = DialogRequestId::FIRST;
    for _ in 0..3 {
        id = id.next().unwrap();
    }
    assert_ne!(id, DialogRequestId::FIRST);
}
