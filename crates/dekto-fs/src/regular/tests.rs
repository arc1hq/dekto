use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::test_support::{directory, errno, fifo};

#[test]
fn a_regular_file_opens_with_its_size() {
    let (temp, root) = directory();
    std::fs::write(temp.path().join("file"), b"12345").unwrap();
    let mut opened = open_regular_at(&root, "file", Access::Read).unwrap();
    assert_eq!(opened.len, 5);
    let mut text = String::new();
    opened.file.read_to_string(&mut text).unwrap();
    assert_eq!(text, "12345");
    let opened = open_regular(&temp.path().join("file"), Access::ReadWrite).unwrap();
    assert_eq!(opened.len, 5);
}

#[test]
fn read_write_access_can_write() {
    let (temp, root) = directory();
    std::fs::write(temp.path().join("file"), b"").unwrap();
    let mut opened = open_regular_at(&root, "file", Access::ReadWrite).unwrap();
    opened.file.write_all(b"written").unwrap();
    assert_eq!(std::fs::read(temp.path().join("file")).unwrap(), b"written");
    let mut read_only = open_regular_at(&root, "file", Access::Read).unwrap();
    assert!(read_only.file.write_all(b"x").is_err());
}

#[test]
fn a_missing_file_keeps_its_error() {
    let (temp, root) = directory();
    let Err(OpenRegularError::Missing(error)) = open_regular_at(&root, "missing", Access::Read)
    else {
        panic!("a missing file must be refused as missing");
    };
    assert_eq!(errno(&error), Errno::NOENT);
    assert!(matches!(
        open_regular(&temp.path().join("missing"), Access::Read),
        Err(OpenRegularError::Missing(_))
    ));
}

#[test]
fn a_symlink_is_refused_and_not_followed() {
    let (temp, root) = directory();
    std::fs::write(temp.path().join("target"), b"x").unwrap();
    std::os::unix::fs::symlink("target", temp.path().join("link")).unwrap();
    for access in [Access::Read, Access::ReadWrite] {
        let Err(OpenRegularError::Symlink(error)) = open_regular_at(&root, "link", access) else {
            panic!("a symlink must be refused as a symlink");
        };
        assert_eq!(errno(&error), Errno::LOOP);
        assert!(matches!(
            open_regular(&temp.path().join("link"), access),
            Err(OpenRegularError::Symlink(_))
        ));
    }
}

#[test]
fn a_directory_is_refused_by_how_the_access_meets_it() {
    let (temp, root) = directory();
    std::fs::create_dir(temp.path().join("directory")).unwrap();
    assert!(matches!(
        open_regular_at(&root, "directory", Access::Read),
        Err(OpenRegularError::NotRegularFile)
    ));
    let Err(OpenRegularError::Directory(error)) =
        open_regular_at(&root, "directory", Access::ReadWrite)
    else {
        panic!("writing must be refused a directory");
    };
    assert_eq!(errno(&error), Errno::ISDIR);
}

#[test]
fn a_fifo_is_refused_without_blocking() {
    let (temp, root) = directory();
    fifo(&temp.path().join("fifo"));
    for access in [Access::Read, Access::ReadWrite] {
        assert!(matches!(
            open_regular_at(&root, "fifo", access),
            Err(OpenRegularError::NotRegularFile)
        ));
        assert!(matches!(
            open_regular(&temp.path().join("fifo"), access),
            Err(OpenRegularError::NotRegularFile)
        ));
    }
}

#[test]
fn create_new_makes_a_file_with_the_mode() {
    let (temp, root) = directory();
    let mut created = create_new_at(&root, "new", Mode::from_raw_mode(0o600)).unwrap();
    created.write_all(b"fresh").unwrap();
    let metadata = std::fs::metadata(temp.path().join("new")).unwrap();
    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::read(temp.path().join("new")).unwrap(), b"fresh");
}

#[test]
fn create_new_refuses_any_existing_entry() {
    let (temp, root) = directory();
    std::fs::write(temp.path().join("file"), b"kept").unwrap();
    let mode = Mode::from_raw_mode(0o644);
    let error = create_new_at(&root, "file", mode).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(temp.path().join("file")).unwrap(), b"kept");
    // A dangling symlink is an entry too: its target is never created.
    std::os::unix::fs::symlink("target", temp.path().join("link")).unwrap();
    let error = create_new_at(&root, "link", mode).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert!(!temp.path().join("target").exists());
}
