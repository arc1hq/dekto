//! The file worker against real files in a temporary folder: rights, reads, writes,
//! listings and their codes, and the queue's bound, close and stop. A worker is held inside
//! a call's answer, on a channel the test releases, whenever a test needs it busy.
#![cfg(unix)]

use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use super::*;
use dekto_core::files::{EntryKind, FileHandle, MAX_FILE_HANDLES, PickedEntry, PickedFile};
use dekto_fs::testing::TempDirectory;

type TestResult = Result<(), Box<dyn std::error::Error>>;

pub(crate) type Outcome = Result<FileResult, FileError>;

fn folder() -> TempDirectory {
    TempDirectory::new("dekto-files").unwrap()
}

fn grants() -> SharedGrants {
    SharedGrants::default()
}

/// Admits `paths` as one drop and returns their handles.
fn dropped(grants: &SharedGrants, paths: &[PathBuf]) -> Vec<FileHandle> {
    grants
        .write()
        .unwrap()
        .admit_drop(paths, false)
        .unwrap()
        .into_iter()
        .map(|file| file.handle)
        .collect()
}

/// Admits `path` as an open pick of a file.
fn picked(grants: &SharedGrants, path: &Path, writable: bool) -> FileHandle {
    pick(grants, path, EntryKind::File, writable)
}

/// Admits `path` as an open pick of a folder.
fn picked_folder(grants: &SharedGrants, path: &Path, writable: bool) -> FileHandle {
    pick(grants, path, EntryKind::Directory, writable)
}

fn pick(grants: &SharedGrants, path: &Path, kind: EntryKind, writable: bool) -> FileHandle {
    let entry = PickedEntry {
        path: path.to_path_buf(),
        kind,
    };
    grants
        .write()
        .unwrap()
        .admit_open(&[entry], writable, false)[0]
        .handle
}

/// Admits `path` as a save target.
fn save_target(grants: &SharedGrants, path: &Path) -> FileHandle {
    grants
        .write()
        .unwrap()
        .admit_save(path, false)
        .unwrap()
        .handle
}

/// Makes a FIFO at `path`, which would block a plain open for reading while no writer
/// has it open.
pub(crate) fn make_fifo(path: &Path) {
    let status = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

fn call(handle: FileHandle, operation: FileOperation) -> FileRequest {
    FileRequest { handle, operation }
}

/// Does `request` with paths hidden, as a runner without the `reveal_picked_paths` grant.
fn perform(grants: &SharedGrants, request: FileRequest) -> Outcome {
    super::perform(grants, request, false)
}

/// Lists `handle` and returns its entries and total.
fn listed(grants: &SharedGrants, handle: FileHandle) -> (Vec<PickedFile>, u32) {
    match perform(grants, call(handle, FileOperation::List)) {
        Ok(FileResult::Listing { entries, total }) => (entries, total),
        other => panic!("not a listing: {other:?}"),
    }
}

fn list(grants: &SharedGrants, handle: FileHandle) -> Outcome {
    perform(grants, call(handle, FileOperation::List))
}

fn read_text(grants: &SharedGrants, handle: FileHandle) -> Outcome {
    perform(grants, call(handle, FileOperation::ReadText))
}

fn write_text(grants: &SharedGrants, handle: FileHandle, text: &str) -> Outcome {
    perform(grants, call(handle, FileOperation::WriteText(text.into())))
}

fn refused(error: HostApiError) -> Outcome {
    Err(FileError::Host(error))
}

#[test]
fn a_dropped_file_reads_as_strict_text_or_bytes_and_never_writes() -> TestResult {
    let folder = folder();
    let notes = folder.path().join("notes.txt");
    let binary = folder.path().join("binary.bin");
    std::fs::write(&notes, "h\u{e9}llo")?;
    std::fs::write(&binary, [0xff, 0xfe, 0])?;
    let grants = grants();
    let handles = dropped(&grants, &[notes.clone(), binary]);
    assert_eq!(
        read_text(&grants, handles[0]),
        Ok(FileResult::Text("h\u{e9}llo".into()))
    );
    assert_eq!(
        perform(&grants, call(handles[1], FileOperation::ReadBytes)),
        Ok(FileResult::Bytes(vec![0xff, 0xfe, 0]))
    );
    assert_eq!(
        read_text(&grants, handles[1]),
        refused(HostApiError::InvalidUtf8)
    );
    assert_eq!(
        write_text(&grants, handles[0], "changed"),
        refused(HostApiError::PermissionDenied)
    );
    assert_eq!(std::fs::read_to_string(&notes)?, "h\u{e9}llo");
    Ok(())
}

#[test]
fn an_open_pick_writes_only_when_writable() -> TestResult {
    let folder = folder();
    let path = folder.path().join("doc.txt");
    std::fs::write(&path, "old")?;
    let grants = grants();
    let read_only = picked(&grants, &path, false);
    let writable = picked(&grants, &path, true);
    assert_eq!(
        write_text(&grants, read_only, "new"),
        refused(HostApiError::PermissionDenied)
    );
    assert_eq!(
        write_text(&grants, writable, "new"),
        Ok(FileResult::Written)
    );
    assert_eq!(
        read_text(&grants, read_only),
        Ok(FileResult::Text("new".into()))
    );
    Ok(())
}

#[test]
fn a_save_target_reads_only_after_a_write_to_it_succeeded() -> TestResult {
    let folder = folder();
    let path = folder.path().join("saved.txt");
    let grants = grants();
    let target = save_target(&grants, &path);
    assert_eq!(
        read_text(&grants, target),
        refused(HostApiError::PermissionDenied)
    );
    assert_eq!(
        write_text(&grants, target, "saved"),
        Ok(FileResult::Written)
    );
    assert_eq!(
        read_text(&grants, target),
        Ok(FileResult::Text("saved".into()))
    );
    assert_eq!(std::fs::read_to_string(&path)?, "saved");
    // Only the target is in the folder: the temporary was renamed over the name.
    assert_eq!(std::fs::read_dir(folder.path())?.count(), 1);
    Ok(())
}

#[test]
fn unknown_gone_and_unlistable_handles_are_refused() -> TestResult {
    let folder = folder();
    let gone = folder.path().join("gone.txt");
    std::fs::write(&gone, "x")?;
    let grants = grants();
    let handle = dropped(&grants, std::slice::from_ref(&gone))[0];
    std::fs::remove_file(&gone)?;
    assert_eq!(read_text(&grants, handle), refused(HostApiError::NotFound));
    let unknown = FileHandle::new(9_999).unwrap();
    assert_eq!(read_text(&grants, unknown), refused(HostApiError::NotFound));
    let listable = picked_folder(&grants, folder.path(), false);
    assert_eq!(
        read_text(&grants, listable),
        refused(HostApiError::NotAFile)
    );
    assert_eq!(list(&grants, handle), refused(HostApiError::NotAFile));
    assert_eq!(list(&grants, unknown), refused(HostApiError::NotFound));
    Ok(())
}

#[test]
fn a_listing_gives_files_and_folders_by_name_with_the_rights_they_inherit() -> TestResult {
    let folder = folder();
    // Distinct beyond case, since the volume may ignore case.
    for name in ["\u{e9}.txt", "a.txt", "B.txt", ".hidden"] {
        std::fs::write(folder.path().join(name), name)?;
    }
    std::fs::create_dir(folder.path().join("sub"))?;
    std::fs::write(folder.path().join("sub").join("inner.txt"), "inner")?;
    // Symlinks and special files are left out and not counted.
    std::os::unix::fs::symlink("a.txt", folder.path().join("link"))?;
    std::os::unix::fs::symlink("sub", folder.path().join("folder-link"))?;
    let _listener = std::os::unix::net::UnixListener::bind(folder.path().join("socket"))?;
    make_fifo(&folder.path().join("fifo"));
    for writable in [false, true] {
        let grants = grants();
        let picked = picked_folder(&grants, folder.path(), writable);
        let (entries, total) = listed(&grants, picked);
        let names: Vec<(&str, EntryKind)> = entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.kind))
            .collect();
        assert_eq!(
            names,
            [
                (".hidden", EntryKind::File),
                ("B.txt", EntryKind::File),
                ("a.txt", EntryKind::File),
                ("sub", EntryKind::Directory),
                ("\u{e9}.txt", EntryKind::File),
            ]
        );
        assert_eq!(total, 5);
        assert!(entries.iter().all(|entry| entry.path.is_none()));
        let (file, sub) = (entries[2].handle, entries[3].handle);
        assert_eq!(
            read_text(&grants, file),
            Ok(FileResult::Text("a.txt".into()))
        );
        assert_eq!(read_text(&grants, sub), refused(HostApiError::NotAFile));
        assert_eq!(list(&grants, file), refused(HostApiError::NotAFile));
        // A subfolder lists one level further down and passes the right on again.
        let (inner, inner_total) = listed(&grants, sub);
        assert_eq!((inner[0].name.as_str(), inner_total), ("inner.txt", 1));
        let write = if writable {
            Ok(FileResult::Written)
        } else {
            refused(HostApiError::PermissionDenied)
        };
        assert_eq!(write_text(&grants, inner[0].handle, "changed"), write);
        assert_eq!(write_text(&grants, entries[0].handle, ".hidden"), write);
    }
    assert_eq!(
        std::fs::read_to_string(folder.path().join("sub").join("inner.txt"))?,
        "changed"
    );
    Ok(())
}

#[test]
fn a_listing_follows_a_picked_symlink_and_reveals_canonical_paths_only_when_granted() -> TestResult
{
    let folder = folder();
    let real = folder.path().join("real");
    std::fs::create_dir(&real)?;
    std::fs::write(real.join("doc.txt"), "doc")?;
    let link = folder.path().join("link");
    std::os::unix::fs::symlink(&real, &link)?;
    let grants = grants();
    let picked = picked_folder(&grants, &link, false);
    let Ok(FileResult::Listing { entries, total }) =
        super::perform(&grants, call(picked, FileOperation::List), true)
    else {
        panic!("the symlinked folder must list");
    };
    let canonical = std::fs::canonicalize(&real)?.join("doc.txt");
    assert_eq!(total, 1);
    assert_eq!(
        entries[0].path.as_deref(),
        Some(canonical.to_str().ok_or("not UTF-8")?)
    );
    assert_eq!(
        read_text(&grants, entries[0].handle),
        Ok(FileResult::Text("doc".into()))
    );
    assert_eq!(listed(&grants, picked).0[0].path, None);
    Ok(())
}

#[test]
fn a_listing_of_a_folder_gone_or_replaced_since_the_pick_is_refused() -> TestResult {
    let folder = folder();
    let grants = grants();
    let gone = folder.path().join("gone");
    let file = folder.path().join("file");
    let fifo = folder.path().join("fifo");
    let locked = folder.path().join("locked");
    for path in [&gone, &file, &fifo, &locked] {
        std::fs::create_dir(path)?;
    }
    let handles: Vec<FileHandle> = [&gone, &file, &fifo, &locked]
        .into_iter()
        .map(|path| picked_folder(&grants, path, false))
        .collect();
    std::fs::remove_dir(&gone)?;
    std::fs::remove_dir(&file)?;
    std::fs::write(&file, "x")?;
    std::fs::remove_dir(&fifo)?;
    make_fifo(&fifo);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))?;
    let outcomes: Vec<Outcome> = handles
        .iter()
        .map(|&handle| list(&grants, handle))
        .collect();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755))?;
    assert_eq!(
        outcomes,
        [
            refused(HostApiError::NotFound),
            refused(HostApiError::NotAFile),
            refused(HostApiError::NotAFile),
            Err(FileError::Io(ErrorKind::PermissionDenied)),
        ]
    );
    // Nothing was admitted for them.
    assert_eq!(grants.read().unwrap().len(), 4);
    Ok(())
}

#[test]
fn a_listing_admits_the_first_max_list_entries_and_evicts_the_oldest_groups() -> TestResult {
    let folder = folder();
    let extra = 6;
    for index in (0..MAX_LIST_ENTRIES + extra).rev() {
        std::fs::write(folder.path().join(format!("f{index:04}")), "")?;
    }
    let grants = grants();
    let gate = folder.path().join("f0000");
    let oldest = dropped(&grants, &[gate])[0];
    let picked = picked_folder(&grants, folder.path(), false);
    let (first, total) = listed(&grants, picked);
    assert_eq!(first.len(), MAX_LIST_ENTRIES);
    assert_eq!(total, u32::try_from(MAX_LIST_ENTRIES + extra)?);
    assert_eq!(first[0].name, "f0000");
    assert_eq!(
        first[MAX_LIST_ENTRIES - 1].name,
        format!("f{:04}", MAX_LIST_ENTRIES - 1)
    );
    // Three more listings fill the table past MAX_FILE_HANDLES: the oldest groups, the drop
    // and then the folder's own pick, go whole.
    for _ in 1..MAX_FILE_HANDLES / MAX_LIST_ENTRIES {
        listed(&grants, picked);
    }
    assert_eq!(grants.read().unwrap().len(), MAX_FILE_HANDLES);
    assert_eq!(read_text(&grants, oldest), refused(HostApiError::NotFound));
    assert_eq!(list(&grants, picked), refused(HostApiError::NotFound));
    assert_eq!(
        read_text(&grants, first[0].handle),
        Ok(FileResult::Text(String::new()))
    );
    Ok(())
}

#[test]
fn a_read_follows_a_picked_symlink_and_refuses_folders_and_special_files() -> TestResult {
    let folder = folder();
    let target = folder.path().join("target.txt");
    let link = folder.path().join("link.txt");
    let inner = folder.path().join("inner");
    let socket = folder.path().join("socket");
    std::fs::write(&target, "through the link")?;
    std::os::unix::fs::symlink(&target, &link)?;
    std::fs::create_dir(&inner)?;
    let _listener = std::os::unix::net::UnixListener::bind(&socket)?;
    let fifo = folder.path().join("fifo");
    make_fifo(&fifo);
    let grants = grants();
    let handles = dropped(&grants, &[link, inner, socket, fifo]);
    assert_eq!(
        read_text(&grants, handles[0]),
        Ok(FileResult::Text("through the link".into()))
    );
    assert_eq!(
        read_text(&grants, handles[1]),
        refused(HostApiError::NotAFile)
    );
    assert_eq!(
        read_text(&grants, handles[2]),
        refused(HostApiError::NotAFile)
    );
    assert_eq!(
        read_text(&grants, handles[3]),
        refused(HostApiError::NotAFile)
    );
    Ok(())
}

#[test]
fn a_write_never_follows_the_name_and_leaves_the_old_file_when_it_fails() -> TestResult {
    let folder = folder();
    let target = folder.path().join("target.txt");
    let link = folder.path().join("link.txt");
    std::fs::write(&target, "kept")?;
    std::os::unix::fs::symlink(&target, &link)?;
    let grants = grants();
    let through_link = save_target(&grants, &link);
    assert_eq!(
        write_text(&grants, through_link, "new"),
        refused(HostApiError::NotAFile)
    );
    assert_eq!(std::fs::read_to_string(&target)?, "kept");
    assert!(std::fs::symlink_metadata(&link)?.file_type().is_symlink());
    // A failed write leaves the target and the target stays unreadable.
    assert_eq!(
        read_text(&grants, through_link),
        refused(HostApiError::PermissionDenied)
    );

    let locked = folder.path().join("locked");
    std::fs::create_dir(&locked)?;
    let inside = locked.join("doc.txt");
    std::fs::write(&inside, "old")?;
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555))?;
    let writable = picked(&grants, &inside, true);
    let result = write_text(&grants, writable, "new");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755))?;
    assert_eq!(result, Err(FileError::Io(ErrorKind::PermissionDenied)));
    assert_eq!(std::fs::read_to_string(&inside)?, "old");
    assert_eq!(std::fs::read_dir(&locked)?.count(), 1);

    let missing = save_target(&grants, &folder.path().join("missing").join("doc.txt"));
    assert_eq!(
        write_text(&grants, missing, "x"),
        refused(HostApiError::NotFound)
    );
    Ok(())
}

#[test]
fn a_read_checks_the_size_before_reading_and_bounds_the_read() -> TestResult {
    let folder = folder();
    let path = folder.path().join("file.bin");
    let open = |len| -> std::io::Result<dekto_fs::Regular> {
        Ok(dekto_fs::Regular {
            file: std::fs::File::open(&path)?,
            len,
        })
    };
    std::fs::write(&path, [])?;
    // An empty file whose size said more than the limit is refused unread.
    assert_eq!(
        io::read_regular(open(5)?, 4),
        Err(HostApiError::TooLarge.into())
    );
    std::fs::write(&path, [1, 2, 3, 4, 5])?;
    // A file that grew past the limit after its size was taken is refused as it is read.
    assert_eq!(
        io::read_regular(open(0)?, 4),
        Err(HostApiError::TooLarge.into())
    );
    assert_eq!(io::read_regular(open(5)?, 5), Ok(vec![1, 2, 3, 4, 5]));
    // The worker's own limit is the read cap.
    let grants = grants();
    let handle = dropped(&grants, std::slice::from_ref(&path))[0];
    std::fs::File::options()
        .write(true)
        .open(&path)?
        .set_len(u64::try_from(MAX_FILE_READ_BYTES)? + 1)?;
    assert_eq!(
        perform(&grants, call(handle, FileOperation::ReadBytes)),
        refused(HostApiError::TooLarge)
    );
    Ok(())
}

#[test]
fn each_replace_failure_reaches_js_by_its_code_and_a_late_one_still_replaced() {
    let os = || std::io::Error::from(ErrorKind::StorageFull);
    let cases = [
        (Ok(()), true, Ok(())),
        (
            Err(dekto_fs::ReplaceError::NotRegularFile),
            false,
            Err(FileError::Host(HostApiError::NotAFile)),
        ),
        (
            Err(dekto_fs::ReplaceError::InvalidName),
            false,
            Err(FileError::Io(ErrorKind::InvalidFilename)),
        ),
        (
            Err(dekto_fs::ReplaceError::TemporaryNamesTaken),
            false,
            Err(FileError::Io(ErrorKind::AlreadyExists)),
        ),
        (
            Err(dekto_fs::ReplaceError::Write(os())),
            false,
            Err(FileError::Io(ErrorKind::StorageFull)),
        ),
        (
            Err(dekto_fs::ReplaceError::Rename(os())),
            false,
            Err(FileError::Io(ErrorKind::StorageFull)),
        ),
        // The new content took the name; only the folder's flush failed.
        (
            Err(dekto_fs::ReplaceError::SyncDirectory(os())),
            true,
            Err(FileError::Io(ErrorKind::StorageFull)),
        ),
    ];
    for (result, replaced, expected) in cases {
        assert_eq!(
            io::replaced(result),
            io::Written {
                replaced,
                result: expected,
            }
        );
    }
}

/// What a test hands the queue: the reply is a channel, and its answer sends the outcome.
pub(crate) fn submit(
    files: &SessionFiles,
    request: FileRequest,
    answers: &mpsc::Sender<Outcome>,
) -> Result<(), ()> {
    files
        .0
        .queue(request, answers.clone(), |sender| {
            Box::new(move |result| {
                let _ = sender.send(result);
            })
        })
        .map_err(drop)
}

/// Holds the worker inside the answer of a call of `files` until the returned sender
/// sends or drops: the worker has then taken the call and freed its slot.
pub(crate) fn hold_worker(files: &SessionFiles, grants: &SharedGrants) -> mpsc::Sender<()> {
    let folder = folder();
    let path = folder.path().join("gate.txt");
    std::fs::write(&path, "gate").unwrap();
    let handle = dropped(grants, &[path])[0];
    let (entered, inside) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    files
        .0
        .queue(call(handle, FileOperation::ReadText), (), move |()| {
            Box::new(move |_| {
                let _ = entered.send(());
                let _ = released.recv();
            })
        })
        .unwrap();
    inside.recv().unwrap();
    drop(folder);
    release
}

pub(crate) fn unknown_read() -> FileRequest {
    call(FileHandle::new(9_999).unwrap(), FileOperation::ReadText)
}

#[test]
fn each_session_queues_at_most_max_file_calls_and_a_closed_one_s_end_stopped() {
    let app = AppFiles::new(Duration::from_secs(10));
    let (first_grants, second_grants) = (grants(), grants());
    let first = app.session(first_grants.clone(), false);
    let second = app.session(second_grants, false);
    let release = hold_worker(&first, &first_grants);
    let (answers, outcomes) = mpsc::channel();
    for _ in 0..MAX_FILE_CALLS {
        assert_eq!(submit(&first, unknown_read(), &answers), Ok(()));
    }
    assert_eq!(submit(&first, unknown_read(), &answers), Err(()));
    // Another session's calls are its own.
    let (second_answers, second_outcomes) = mpsc::channel();
    for _ in 0..MAX_FILE_CALLS {
        assert_eq!(submit(&second, unknown_read(), &second_answers), Ok(()));
    }
    first.close();
    first.close();
    let ended: Vec<Outcome> = outcomes.try_iter().collect();
    assert_eq!(ended, vec![refused(HostApiError::Stopped); MAX_FILE_CALLS]);
    assert_eq!(submit(&first, unknown_read(), &answers), Ok(()));
    assert_eq!(outcomes.try_recv(), Ok(refused(HostApiError::Stopped)));
    drop(release);
    for _ in 0..MAX_FILE_CALLS {
        assert_eq!(second_outcomes.recv(), Ok(refused(HostApiError::NotFound)));
    }
    assert_eq!(app.stop().map(|stopped| stopped.joined), Some(1));
}

#[test]
fn a_stop_ends_queued_and_later_calls_stopped() {
    let app = AppFiles::new(Duration::ZERO);
    assert!(
        app.stop().is_none(),
        "a worker that never started has nothing to stop"
    );
    let app = AppFiles::new(Duration::ZERO);
    let grants = grants();
    let files = app.session(grants.clone(), false);
    let release = hold_worker(&files, &grants);
    let (answers, outcomes) = mpsc::channel();
    for _ in 0..3 {
        assert_eq!(submit(&files, unknown_read(), &answers), Ok(()));
    }
    // The worker is still inside a call, so the stop does not wait for it.
    let stopped = app.stop();
    assert_eq!(
        stopped,
        Some(dekto_thread::Stopped {
            joined: 0,
            detached: 1
        })
    );
    let ended: Vec<Outcome> = outcomes.try_iter().collect();
    assert_eq!(ended, vec![refused(HostApiError::Stopped); 3]);
    assert_eq!(submit(&files, unknown_read(), &answers), Ok(()));
    assert_eq!(outcomes.try_recv(), Ok(refused(HostApiError::Stopped)));
    assert!(app.stop().is_none());
    drop(release);
}

#[test]
fn the_worker_writes_then_reads_back_a_save_target() -> TestResult {
    let folder = folder();
    let path = folder.path().join("saved.txt");
    let app = AppFiles::new(Duration::from_secs(10));
    let grants = grants();
    let files = app.session(grants.clone(), false);
    let target = save_target(&grants, &path);
    let (answers, outcomes) = mpsc::channel();
    submit(
        &files,
        call(target, FileOperation::WriteBytes(b"bytes".to_vec())),
        &answers,
    )
    .map_err(|()| "busy")?;
    assert_eq!(outcomes.recv()?, Ok(FileResult::Written));
    submit(&files, call(target, FileOperation::ReadText), &answers).map_err(|()| "busy")?;
    assert_eq!(outcomes.recv()?, Ok(FileResult::Text("bytes".into())));
    assert_eq!(app.stop().map(|stopped| stopped.joined), Some(1));
    Ok(())
}
