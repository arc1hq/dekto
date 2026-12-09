use super::*;
use crate::test_support::{directory, fifo};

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

/// The names `listing` holds, in its order.
fn names(listing: &Listing) -> Vec<&str> {
    listing
        .entries
        .iter()
        .map(|entry| entry.name.to_str().unwrap())
        .collect()
}

#[test]
fn a_bounded_listing_keeps_the_first_names_in_byte_order_and_counts_the_rest() {
    let (store, handle) = directory();
    // Created last-first, so neither creation nor the OS's listing order is byte order.
    for number in (0..50).rev() {
        std::fs::write(store.path().join(format!("f{number:02}")), b"x").unwrap();
    }
    let listing = list_first(&handle, 5, |_| true).unwrap();
    assert_eq!(names(&listing), ["f00", "f01", "f02", "f03", "f04"]);
    assert_eq!(listing.total, 50);
    let none = list_first(&handle, 0, |_| true).unwrap();
    assert!(none.entries.is_empty());
    assert_eq!(none.total, 50);
}

#[test]
fn a_bounded_listing_sorts_by_bytes_and_counts_only_what_it_keeps() {
    let (store, handle) = directory();
    // Distinct beyond case, since the volume may ignore case.
    for name in ["\u{e9}", "a", "B", ".hidden", "~"] {
        std::fs::write(store.path().join(name), b"x").unwrap();
    }
    std::fs::create_dir(store.path().join("folder")).unwrap();
    std::os::unix::fs::symlink("a", store.path().join("link")).unwrap();
    fifo(&store.path().join("pipe"));
    let listing = list_first(&handle, 100, |entry| {
        entry.is_regular_file() || entry.is_directory()
    })
    .unwrap();
    assert_eq!(
        names(&listing),
        [".hidden", "B", "a", "folder", "~", "\u{e9}"]
    );
    assert_eq!(listing.total, 6);
    let kinds: Vec<bool> = listing.entries.iter().map(Entry::is_directory).collect();
    assert_eq!(kinds, [false, false, false, true, false, false]);
    let everything = list_first(&handle, 100, |_| true).unwrap();
    assert_eq!(everything.total, 8);
    let others = everything
        .entries
        .iter()
        .filter(|entry| !entry.is_regular_file() && !entry.is_directory())
        .count();
    assert_eq!(others, 2);
}
