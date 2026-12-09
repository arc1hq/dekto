use std::io::Read;
use std::path::Path;

use super::*;
use crate::test_support::{directory, errno, fifo};

#[test]
fn a_nested_file_opens_through_its_directories() {
    let (temp, root) = directory();
    std::fs::create_dir_all(temp.path().join("a/b")).unwrap();
    std::fs::write(temp.path().join("a/b/file"), b"inside").unwrap();
    let mut text = String::new();
    open_confined(&root, ["a", "b", "file"])
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text, "inside");
}

#[test]
fn no_segments_open_the_start_itself() {
    let (_temp, root) = directory();
    let opened = open_confined::<&str>(&root, []).unwrap();
    assert!(opened.metadata().unwrap().is_dir());
}

#[test]
fn a_symlink_as_the_last_segment_is_refused() {
    let (temp, root) = directory();
    std::fs::write(temp.path().join("target"), b"x").unwrap();
    std::os::unix::fs::symlink("target", temp.path().join("link")).unwrap();
    let Err(ConfinedError::Symlink(error)) = open_confined(&root, ["link"]) else {
        panic!("a symlink must be refused as a symlink");
    };
    assert_eq!(errno(&error), Errno::LOOP);
}

#[test]
fn a_symlink_to_a_directory_on_the_path_is_refused() {
    let (temp, root) = directory();
    let (outside, _) = directory();
    std::fs::write(outside.path().join("secret"), b"x").unwrap();
    std::os::unix::fs::symlink(outside.path(), temp.path().join("escape")).unwrap();
    assert!(matches!(
        open_confined(&root, ["escape", "secret"]),
        Err(ConfinedError::Symlink(_))
    ));
    assert!(matches!(
        open_directory_at(&root, "escape"),
        Err(ConfinedError::Symlink(_))
    ));
}

#[test]
fn a_file_on_the_path_is_not_a_directory() {
    let (temp, root) = directory();
    std::fs::write(temp.path().join("file"), b"x").unwrap();
    let Err(ConfinedError::NotDirectory(error)) = open_confined(&root, ["file", "below"]) else {
        panic!("a file on the path must be refused as not a directory");
    };
    assert_eq!(errno(&error), Errno::NOTDIR);
    assert!(matches!(
        open_directory_at(&root, "file"),
        Err(ConfinedError::NotDirectory(_))
    ));
}

#[test]
fn a_missing_entry_keeps_its_error() {
    let (_temp, root) = directory();
    let Err(ConfinedError::Missing(error)) = open_confined(&root, ["missing"]) else {
        panic!("a missing entry must be refused as missing");
    };
    assert_eq!(errno(&error), Errno::NOENT);
}

#[test]
fn a_fifo_opens_without_blocking_as_an_entry_that_is_no_file() {
    let (temp, root) = directory();
    fifo(&temp.path().join("fifo"));
    let opened = open_confined(&root, ["fifo"]).unwrap();
    assert!(!opened.metadata().unwrap().is_file());
}

#[test]
fn a_component_that_is_no_name_is_refused_where_it_is_reached() {
    let (temp, root) = directory();
    std::fs::create_dir(temp.path().join("a")).unwrap();
    assert!(matches!(
        open_confined(&root, Path::new("a/../a").components()),
        Err(ConfinedError::NotAName)
    ));
    assert!(matches!(
        open_confined(&root, Path::new("/a").components()),
        Err(ConfinedError::NotAName)
    ));
    // A segment before it that fails is reported first, as the walk reaches it first.
    assert!(matches!(
        open_confined(&root, Path::new("missing/..").components()),
        Err(ConfinedError::Missing(_))
    ));
}

#[test]
fn a_segment_followed_by_one_that_is_no_name_is_opened_as_a_directory() {
    let (temp, root) = directory();
    std::fs::write(temp.path().join("file"), b"x").unwrap();
    assert!(matches!(
        open_confined(&root, Path::new("file/..").components()),
        Err(ConfinedError::NotDirectory(_))
    ));
}

#[test]
fn a_directory_path_opens_without_following_its_last_component() {
    let (temp, _root) = directory();
    std::fs::create_dir(temp.path().join("folder")).unwrap();
    std::fs::write(temp.path().join("folder/inside"), b"x").unwrap();
    std::fs::write(temp.path().join("file"), b"x").unwrap();
    std::os::unix::fs::symlink("folder", temp.path().join("link")).unwrap();
    fifo(&temp.path().join("fifo"));
    let opened = open_directory(&temp.path().join("folder")).unwrap();
    assert!(opened.metadata().unwrap().is_dir());
    assert!(matches!(
        open_directory(&temp.path().join("link")),
        Err(ConfinedError::Symlink(_))
    ));
    // A FIFO is refused without blocking, as a file is.
    for name in ["file", "fifo"] {
        let Err(ConfinedError::NotDirectory(error)) = open_directory(&temp.path().join(name))
        else {
            panic!("{name} must be refused as not a directory");
        };
        assert_eq!(errno(&error), Errno::NOTDIR);
    }
    assert!(matches!(
        open_directory(&temp.path().join("missing")),
        Err(ConfinedError::Missing(_))
    ));
}
