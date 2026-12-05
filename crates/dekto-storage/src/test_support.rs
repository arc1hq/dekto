//! Helpers the crate's tests share: temporary directories, their entry names, and store
//! files built from frames.

use std::path::{Path, PathBuf};

use dekto_fs::testing::TempDirectory;

use crate::{Change, HEADER, Map, encode_frame};

/// A change that sets `key` to `value`.
pub(crate) fn set<'a>(key: &'a str, value: &'a str) -> Change<'a> {
    Change::Set { key, value }
}

/// A fresh directory under the system temp dir, removed with everything in it on drop.
pub(crate) struct TestDirectory(TempDirectory);

impl TestDirectory {
    pub(crate) fn new() -> Self {
        Self(TempDirectory::new("dekto-storage").unwrap())
    }

    pub(crate) fn path(&self) -> &Path {
        self.0.path()
    }

    /// The path of `name` inside the directory.
    pub(crate) fn join(&self, name: &str) -> PathBuf {
        self.path().join(name)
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
        self.0.remove_now().unwrap();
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
