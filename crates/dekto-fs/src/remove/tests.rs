use super::*;
use crate::test_support::directory;

/// A directory listed as one and then replaced by a symlink before removal reaches it (a
/// race with another process) is refused, not followed out of the directory.
#[test]
fn a_directory_swapped_for_a_symlink_is_not_followed() {
    let (store, handle) = directory();
    let (outside, _) = directory();
    std::fs::write(outside.path().join("keep.txt"), b"keep").unwrap();
    std::os::unix::fs::symlink(outside.path(), store.path().join("swapped")).unwrap();
    let swapped = Entry {
        name: CString::new("swapped").unwrap(),
        kind: FileType::Directory,
    };
    assert!(remove_entry(&handle, &swapped).is_err());
    assert!(outside.path().join("keep.txt").exists());
}

#[test]
fn a_tree_is_removed_without_following_its_symlinks() {
    let (store, handle) = directory();
    let (outside, _) = directory();
    std::fs::write(outside.path().join("keep.txt"), b"keep").unwrap();
    std::fs::create_dir_all(store.path().join("tree/a/b")).unwrap();
    std::fs::write(store.path().join("tree/a/b/file"), b"x").unwrap();
    std::fs::write(store.path().join("tree/top"), b"x").unwrap();
    std::os::unix::fs::symlink(outside.path(), store.path().join("tree/a/link")).unwrap();
    remove_if_present(&handle, "tree", Directories::WholeTree).unwrap();
    remove_if_present(&handle, "tree", Directories::WholeTree).unwrap();
    assert!(!store.path().join("tree").exists());
    assert!(outside.path().join("keep.txt").exists());
}

#[test]
fn empty_only_removes_an_empty_directory_and_keeps_a_full_one() {
    let (store, handle) = directory();
    std::fs::create_dir(store.path().join("empty")).unwrap();
    std::fs::create_dir(store.path().join("full")).unwrap();
    std::fs::write(store.path().join("full/file"), b"x").unwrap();
    remove_if_present(&handle, "empty", Directories::EmptyOnly).unwrap();
    assert!(!store.path().join("empty").exists());
    assert!(remove_if_present(&handle, "full", Directories::EmptyOnly).is_err());
    assert!(store.path().join("full/file").exists());
}

#[test]
fn a_symlink_is_unlinked_and_its_target_kept() {
    let (store, handle) = directory();
    let (outside, _) = directory();
    std::fs::write(outside.path().join("keep.txt"), b"keep").unwrap();
    for (name, directories) in [
        ("first", Directories::EmptyOnly),
        ("second", Directories::WholeTree),
    ] {
        std::os::unix::fs::symlink(outside.path(), store.path().join(name)).unwrap();
        remove_if_present(&handle, name, directories).unwrap();
        assert!(std::fs::symlink_metadata(store.path().join(name)).is_err());
    }
    assert!(outside.path().join("keep.txt").exists());
}

#[test]
fn nothing_to_remove_is_success() {
    let (_store, handle) = directory();
    remove_if_present(&handle, "missing", Directories::EmptyOnly).unwrap();
    remove_if_present(&handle, "missing", Directories::WholeTree).unwrap();
}

#[test]
fn a_listing_names_symlinks_as_symlinks() {
    let (store, handle) = directory();
    std::fs::create_dir(store.path().join("directory")).unwrap();
    std::fs::write(store.path().join("file"), b"x").unwrap();
    std::os::unix::fs::symlink("directory", store.path().join("link")).unwrap();
    let mut listed: Vec<(String, bool)> = list(&handle)
        .unwrap()
        .into_iter()
        .map(|entry| {
            (
                entry.name.to_str().unwrap().to_owned(),
                entry.is_directory(),
            )
        })
        .collect();
    listed.sort();
    assert_eq!(
        listed,
        [
            ("directory".to_owned(), true),
            ("file".to_owned(), false),
            ("link".to_owned(), false),
        ]
    );
}
