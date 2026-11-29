use super::*;
use crate::test_support::TestDirectory;

/// A directory listed as one and then replaced by a symlink before removal reaches it (a
/// race with another process) is refused, not followed out of the store.
#[test]
fn a_directory_swapped_for_a_symlink_is_not_followed() {
    let store = TestDirectory::new();
    let outside = TestDirectory::new();
    outside.write("keep.txt", b"keep");
    store.symlink(outside.path(), "swapped");
    let directory = File::open(store.path()).unwrap();
    let swapped = Listed {
        name: CString::new("swapped").unwrap(),
        kind: FileType::Directory,
    };
    assert!(remove_entry(&directory, &swapped).is_err());
    assert!(outside.path().join("keep.txt").exists());
}

#[test]
fn a_tree_is_removed_without_following_its_symlinks() {
    let store = TestDirectory::new();
    let outside = TestDirectory::new();
    outside.write("keep.txt", b"keep");
    store.write("tree/a/b/file", b"x");
    store.write("tree/top", b"x");
    store.symlink(outside.path(), "tree/a/link");
    let directory = File::open(store.path()).unwrap();
    remove_if_present(&directory, "tree").unwrap();
    remove_if_present(&directory, "tree").unwrap();
    assert!(!store.path().join("tree").exists());
    assert!(outside.path().join("keep.txt").exists());
}
