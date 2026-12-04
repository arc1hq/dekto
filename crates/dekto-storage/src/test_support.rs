//! Helpers the crate's tests share: temporary directories, snapshots of them, and store
//! files built from frames.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Change, HEADER, Map, encode_frame};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

/// A fresh directory under the system temp dir, removed with everything in it on drop.
pub(crate) struct TestDirectory(PathBuf);

impl TestDirectory {
    pub(crate) fn new() -> Self {
        let directory = std::env::temp_dir().join(format!(
            "dekto-storage-{}-{}",
            std::process::id(),
            NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&directory).unwrap();
        Self(directory)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// The path of `name` inside the directory.
    pub(crate) fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The bytes of the file `name`.
    pub(crate) fn read(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.join(name)).unwrap()
    }

    /// Writes `bytes` as the file `name`, replacing it.
    pub(crate) fn write(&self, name: &str, bytes: &[u8]) {
        std::fs::write(self.join(name), bytes).unwrap();
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

/// Copies the tree at `from` to `to`, which must not exist: files by content, symlinks as
/// symlinks to the same target, directories recursively.
pub(crate) fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &target);
        } else if kind.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(entry.path()).unwrap(), target).unwrap();
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The sorted entry names of `directory`.
pub(crate) fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// A store file: the header, then one frame per batch of `(clear, changes)`.
pub(crate) fn store_file(batches: &[(bool, &[Change<'_>])]) -> Vec<u8> {
    let mut file = HEADER.to_vec();
    for &(clear, changes) in batches {
        encode_frame(&mut file, clear, changes.iter().copied()).unwrap();
    }
    file
}

/// A map holding `pairs`.
pub(crate) fn map_from(pairs: &[(&str, &str)]) -> Map {
    pairs
        .iter()
        .map(|&(key, value)| (key.into(), value.into()))
        .collect()
}
