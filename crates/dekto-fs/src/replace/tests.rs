use std::cell::Cell;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::*;
use crate::test_support::{directory, fifo};

/// A step of [`replace_with`] a test can fail with `step!`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Write,
    SetMode,
    Sync,
    Rename,
    SyncDirectory,
}

thread_local! {
    static ARMED: Cell<Option<Step>> = const { Cell::new(None) };
}

/// Called by `step!`: the failure armed for `step`, once.
pub(super) fn injected(step: Step) -> Option<io::Error> {
    ARMED.with(|armed| {
        (armed.get() == Some(step)).then(|| {
            armed.set(None);
            io::Error::other("injected")
        })
    })
}

/// The names in `path`, sorted.
fn names(path: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Suffixes 0, 1, 2, … so a test knows every temporary name a call will try.
fn counting() -> impl FnMut() -> u64 {
    let mut next = 0;
    move || {
        next += 1;
        next - 1
    }
}

fn mode_of(path: &Path) -> u32 {
    std::fs::symlink_metadata(path)
        .unwrap()
        .permissions()
        .mode()
        & 0o7777
}

#[test]
fn a_file_is_replaced_and_keeps_its_permission_bits() {
    let (temp, root) = directory();
    let file = temp.path().join("file");
    // 0o777 is what a umask would cut at creation; 0o600 is tighter than a new file's mode;
    // 0o444 has no write permission, which a replace does not consult (it comes last, as
    // `std::fs::write` cannot reopen it).
    for mode in [0o600, 0o777, 0o640, 0o444] {
        std::fs::write(&file, b"old content that is longer").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        replace_at(&root, "file", b"new").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert_eq!(mode_of(&file), mode);
        assert_eq!(names(temp.path()), ["file"]);
    }
}

#[test]
fn set_id_bits_are_not_copied() {
    let (temp, root) = directory();
    let file = temp.path().join("file");
    std::fs::write(&file, b"old").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o4755)).unwrap();
    assert_eq!(mode_of(&file), 0o4755);
    replace_at(&root, "file", b"new").unwrap();
    assert_eq!(mode_of(&file), 0o755);
}

#[test]
fn a_missing_file_is_created_with_a_new_files_mode() {
    let (temp, root) = directory();
    replace_at(&root, "file", b"fresh").unwrap();
    assert_eq!(std::fs::read(temp.path().join("file")).unwrap(), b"fresh");
    // `std::fs::write` creates with 0o666 less the same umask.
    std::fs::write(temp.path().join("plain"), b"").unwrap();
    assert_eq!(
        mode_of(&temp.path().join("file")),
        mode_of(&temp.path().join("plain"))
    );
    assert_eq!(names(temp.path()), ["file", "plain"]);
}

#[test]
fn entries_that_are_not_regular_files_are_refused_untouched() {
    let (temp, root) = directory();
    let (outside, _) = directory();
    let target = outside.path().join("target");
    std::fs::write(&target, b"outside").unwrap();
    std::fs::create_dir(temp.path().join("directory")).unwrap();
    std::fs::write(temp.path().join("directory/inner"), b"inner").unwrap();
    std::os::unix::fs::symlink(&target, temp.path().join("link")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("missing"), temp.path().join("dangling"))
        .unwrap();
    fifo(&temp.path().join("fifo"));
    let _socket = std::os::unix::net::UnixListener::bind(temp.path().join("socket")).unwrap();
    let before = names(temp.path());
    for name in ["directory", "link", "dangling", "fifo", "socket"] {
        let result = replace_at(&root, name, b"new");
        assert!(
            matches!(result, Err(ReplaceError::NotRegularFile)),
            "{name}: {result:?}"
        );
    }
    assert_eq!(names(temp.path()), before);
    assert_eq!(names(&temp.path().join("directory")), ["inner"]);
    assert_eq!(std::fs::read(&target).unwrap(), b"outside");
    assert_eq!(
        std::fs::read_link(temp.path().join("link")).unwrap(),
        target
    );
    assert_eq!(names(outside.path()), ["target"]);
}

#[test]
fn a_name_that_is_not_one_plain_name_is_refused() {
    let (temp, root) = directory();
    std::fs::create_dir(temp.path().join("a")).unwrap();
    for name in ["", ".", "..", "a/b", "a\0b"] {
        let result = replace_at(&root, name, b"new");
        assert!(
            matches!(result, Err(ReplaceError::InvalidName)),
            "{name:?}: {result:?}"
        );
    }
    assert_eq!(names(temp.path()), ["a"]);
    assert!(names(&temp.path().join("a")).is_empty());
}

#[test]
fn a_name_the_lookup_refuses_is_an_inspect_error() {
    let (temp, root) = directory();
    let result = replace_at(&root, &"n".repeat(MAX_NAME_BYTES + 1), b"new");
    assert!(
        matches!(result, Err(ReplaceError::Inspect(_))),
        "{result:?}"
    );
    assert!(names(temp.path()).is_empty());
}

/// Under the default umask (022) a temporary made with a new file's mode would be 0o644.
#[test]
fn a_temporary_is_created_no_looser_than_the_file_it_replaces() {
    let (temp, root) = directory();
    let temporary =
        Temporary::create(&root, "file", Some(Mode::from_raw_mode(0o600)), counting()).unwrap();
    assert_eq!(mode_of(&temp.path().join(&temporary.name)), 0o600);
    drop(temporary);
    assert!(names(temp.path()).is_empty());
}

#[test]
fn a_read_only_directory_keeps_the_old_file() {
    let (temp, root) = directory();
    std::fs::write(temp.path().join("file"), b"old").unwrap();
    std::fs::set_permissions(temp.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let result = replace_at(&root, "file", b"new");
    std::fs::set_permissions(temp.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let Err(ReplaceError::CreateTemporary(error)) = result else {
        panic!("a read-only directory must refuse the temporary: {result:?}");
    };
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(std::fs::read(temp.path().join("file")).unwrap(), b"old");
    assert_eq!(names(temp.path()), ["file"]);
}

/// The rename fails for real after the temporary was created, written and flushed (a
/// directory took the name after the check): the temporary goes and the entry stays.
#[test]
fn a_failed_rename_removes_the_temporary() {
    let (temp, root) = directory();
    std::fs::create_dir(temp.path().join("target")).unwrap();
    std::fs::write(temp.path().join("target/inner"), b"inner").unwrap();
    let result = replace_with(&root, "target", b"new", None, counting());
    assert!(matches!(result, Err(ReplaceError::Rename(_))), "{result:?}");
    assert!(!result.unwrap_err().replaced());
    assert_eq!(names(temp.path()), ["target"]);
    assert_eq!(names(&temp.path().join("target")), ["inner"]);
}

/// A step that fails before the rename leaves the old file, its mode and nothing else.
#[test]
fn a_failed_step_keeps_the_old_file_and_removes_the_temporary() {
    let (temp, root) = directory();
    let file = temp.path().join("file");
    std::fs::write(&file, b"old").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    for step in [Step::Write, Step::SetMode, Step::Sync, Step::Rename] {
        ARMED.with(|armed| armed.set(Some(step)));
        let result = replace_at(&root, "file", b"new");
        let failed_where_armed = matches!(
            (step, &result),
            (Step::Write, Err(ReplaceError::Write(_)))
                | (Step::SetMode, Err(ReplaceError::SetMode(_)))
                | (Step::Sync, Err(ReplaceError::Sync(_)))
                | (Step::Rename, Err(ReplaceError::Rename(_)))
        );
        assert!(failed_where_armed, "{step:?}: {result:?}");
        assert!(!result.unwrap_err().replaced());
        assert_eq!(std::fs::read(&file).unwrap(), b"old");
        assert_eq!(mode_of(&file), 0o640);
        assert_eq!(names(temp.path()), ["file"]);
    }
}

#[test]
fn a_failed_directory_flush_comes_after_the_replace() {
    let (temp, root) = directory();
    std::fs::write(temp.path().join("file"), b"old").unwrap();
    ARMED.with(|armed| armed.set(Some(Step::SyncDirectory)));
    let result = replace_at(&root, "file", b"new");
    let Err(error @ ReplaceError::SyncDirectory(_)) = result else {
        panic!("the directory flush was armed to fail: {result:?}");
    };
    assert!(error.replaced());
    assert_eq!(std::fs::read(temp.path().join("file")).unwrap(), b"new");
    assert_eq!(names(temp.path()), ["file"]);
}

#[test]
fn a_taken_temporary_name_is_retried_and_left_alone() {
    let (temp, root) = directory();
    let (outside, _) = directory();
    std::fs::write(temp.path().join("file"), b"old").unwrap();
    std::fs::write(temp.path().join(temporary_name("file", 0)), b"other").unwrap();
    // A symlink at a temporary name is taken too, and never written through.
    std::os::unix::fs::symlink(
        outside.path().join("missing"),
        temp.path().join(temporary_name("file", 1)),
    )
    .unwrap();
    replace_with(&root, "file", b"new", None, counting()).unwrap();
    assert_eq!(std::fs::read(temp.path().join("file")).unwrap(), b"new");
    assert_eq!(
        std::fs::read(temp.path().join(temporary_name("file", 0))).unwrap(),
        b"other"
    );
    assert!(names(outside.path()).is_empty());
    let mut expected = vec![
        "file".to_owned(),
        temporary_name("file", 0),
        temporary_name("file", 1),
    ];
    expected.sort();
    assert_eq!(names(temp.path()), expected);
}

#[test]
fn every_temporary_name_taken_stops_after_the_bound() {
    let (temp, root) = directory();
    std::fs::write(temp.path().join("file"), b"old").unwrap();
    let taken = u64::try_from(MAX_TEMPORARY_ATTEMPTS).unwrap();
    for suffix in 0..taken {
        std::fs::write(temp.path().join(temporary_name("file", suffix)), b"other").unwrap();
    }
    let before = names(temp.path());
    let result = replace_with(&root, "file", b"new", None, counting());
    assert!(
        matches!(result, Err(ReplaceError::TemporaryNamesTaken)),
        "{result:?}"
    );
    assert_eq!(std::fs::read(temp.path().join("file")).unwrap(), b"old");
    assert_eq!(names(temp.path()), before);
    for suffix in 0..taken {
        let path = temp.path().join(temporary_name("file", suffix));
        assert_eq!(std::fs::read(path).unwrap(), b"other");
    }
    // One more suffix would have been free: the bound, not the names, stopped the call.
    replace_with(&root, "file", b"new", None, move || taken).unwrap();
}

#[test]
fn a_temporary_name_fits_the_name_limit_on_a_character_boundary() {
    let short = temporary_name("notes.txt", 0xab);
    assert_eq!(short, ".notes.txt.dekto-00000000000000ab");
    // 127 two-byte characters: the kept part ends on a boundary below the odd byte budget.
    let wide = "é".repeat(127);
    let name = temporary_name(&wide, u64::MAX);
    assert!(name.len() <= MAX_NAME_BYTES, "{}", name.len());
    assert_eq!(name, format!(".{}.dekto-ffffffffffffffff", "é".repeat(115)));
}

#[test]
fn a_name_at_the_length_limit_is_replaced() {
    let (temp, root) = directory();
    for name in ["n".repeat(MAX_NAME_BYTES), "é".repeat(127)] {
        std::fs::write(temp.path().join(&name), b"old").unwrap();
        replace_at(&root, &name, b"new").unwrap();
        assert_eq!(std::fs::read(temp.path().join(&name)).unwrap(), b"new");
        assert_eq!(names(temp.path()), std::slice::from_ref(&name));
        std::fs::remove_file(temp.path().join(&name)).unwrap();
    }
}

#[test]
fn random_suffixes_differ() {
    assert_ne!(random_suffix(), random_suffix());
}
