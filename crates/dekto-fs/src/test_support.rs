//! What this crate's tests share.
#![cfg(unix)]

use std::fs::File;
use std::path::Path;

use crate::testing::TempDirectory;

/// A fresh temporary directory and an open handle to it.
pub(crate) fn directory() -> (TempDirectory, File) {
    let directory = TempDirectory::new("dekto-fs").unwrap();
    let handle = File::open(directory.path()).unwrap();
    (directory, handle)
}

/// Makes a FIFO at `path`, which blocks a plain open for reading until a writer appears.
pub(crate) fn fifo(path: &Path) {
    let status = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

/// The OS error number `error` carries.
pub(crate) fn errno(error: &std::io::Error) -> rustix::io::Errno {
    rustix::io::Errno::from_io_error(error).unwrap()
}
