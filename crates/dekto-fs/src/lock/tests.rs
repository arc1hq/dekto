use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::test_support::{directory, fifo};

const MODE: Mode = Mode::from_raw_mode(0o600);

#[test]
fn a_second_lock_contends_until_the_first_drops() {
    let (_temp, root) = directory();
    let held = try_lock(&root, "lock", MODE).unwrap().unwrap();
    // flock belongs to the open file, so a second open in this process contends.
    assert!(try_lock(&root, "lock", MODE).unwrap().is_none());
    drop(held);
    assert!(try_lock(&root, "lock", MODE).unwrap().is_some());
}

#[test]
fn the_drop_unlocks_through_a_copy_of_the_descriptor() {
    let (_temp, root) = directory();
    let held = try_lock(&root, "lock", MODE).unwrap().unwrap();
    // A child process spawned elsewhere would hold a copy like this one.
    let copy = held.duplicate_descriptor().unwrap();
    drop(held);
    assert!(try_lock(&root, "lock", MODE).unwrap().is_some());
    drop(copy);
}

#[test]
fn the_lock_file_is_created_with_the_mode() {
    let (temp, root) = directory();
    let _held = try_lock(&root, "lock", MODE).unwrap().unwrap();
    let mode = std::fs::metadata(temp.path().join("lock"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_symlinked_lock_file_is_refused_and_not_followed() {
    let (temp, root) = directory();
    std::os::unix::fs::symlink("elsewhere", temp.path().join("lock")).unwrap();
    assert!(matches!(
        try_lock(&root, "lock", MODE),
        Err(LockError::Symlink)
    ));
    assert!(!temp.path().join("elsewhere").exists());
}

#[test]
fn a_directory_lock_file_is_refused() {
    let (temp, root) = directory();
    std::fs::create_dir(temp.path().join("lock")).unwrap();
    assert!(matches!(
        try_lock(&root, "lock", MODE),
        Err(LockError::Directory)
    ));
}

#[test]
fn a_fifo_lock_file_is_refused_without_blocking() {
    let (temp, root) = directory();
    fifo(&temp.path().join("lock"));
    assert!(matches!(
        try_lock(&root, "lock", MODE),
        Err(LockError::NotRegularFile)
    ));
}

#[test]
fn an_open_failure_is_reported_as_one() {
    let (_temp, root) = directory();
    assert!(matches!(
        try_lock(&root, "missing/lock", MODE),
        Err(LockError::Open(_))
    ));
}
