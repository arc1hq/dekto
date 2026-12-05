#![cfg(unix)]

use super::*;

#[test]
fn directories_made_at_once_differ_and_are_removed() {
    let first = TempDirectory::new("dekto-fs").unwrap();
    let mut second = TempDirectory::new("dekto-fs").unwrap();
    assert_ne!(first.path(), second.path());
    std::fs::write(second.path().join("file"), b"x").unwrap();
    let removed = second.path().to_path_buf();
    second.remove_now().unwrap();
    assert!(!removed.exists());
    second.remove_now().unwrap();
    let dropped = first.path().to_path_buf();
    drop(first);
    assert!(!dropped.exists());
}

fn source() -> TempDirectory {
    let source = TempDirectory::new("dekto-fs").unwrap();
    std::fs::create_dir(source.path().join("nested")).unwrap();
    std::fs::write(source.path().join("nested/file"), b"inside").unwrap();
    std::fs::write(source.path().join("top"), b"top").unwrap();
    source
}

#[test]
fn files_and_directories_copy_by_content() {
    let source = source();
    let target = TempDirectory::new("dekto-fs").unwrap();
    let copy = target.path().join("copy");
    copy_tree(
        source.path(),
        &copy,
        TreeKinds::FilesAndDirectories,
        Target::New,
    )
    .unwrap();
    assert_eq!(std::fs::read(copy.join("nested/file")).unwrap(), b"inside");
    assert_eq!(std::fs::read(copy.join("top")).unwrap(), b"top");
}

#[test]
fn any_copies_a_symlink_as_a_symlink() {
    let source = source();
    std::os::unix::fs::symlink("top", source.path().join("link")).unwrap();
    let target = TempDirectory::new("dekto-fs").unwrap();
    let copy = target.path().join("copy");
    copy_tree(source.path(), &copy, TreeKinds::Any, Target::New).unwrap();
    assert_eq!(
        std::fs::read_link(copy.join("link")).unwrap(),
        Path::new("top")
    );
}

#[test]
fn files_and_directories_refuses_a_symlink() {
    let source = source();
    std::os::unix::fs::symlink("top", source.path().join("link")).unwrap();
    let target = TempDirectory::new("dekto-fs").unwrap();
    let error = copy_tree(
        source.path(),
        &target.path().join("copy"),
        TreeKinds::FilesAndDirectories,
        Target::New,
    )
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn an_existing_target_is_refused_as_new_and_copied_into_as_merge() {
    let source = source();
    let target = TempDirectory::new("dekto-fs").unwrap();
    let error = copy_tree(source.path(), target.path(), TreeKinds::Any, Target::New).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    copy_tree(source.path(), target.path(), TreeKinds::Any, Target::Merge).unwrap();
    assert_eq!(
        std::fs::read(target.path().join("nested/file")).unwrap(),
        b"inside"
    );
    // A second merge finds every directory present and overwrites the files.
    copy_tree(source.path(), target.path(), TreeKinds::Any, Target::Merge).unwrap();
}
