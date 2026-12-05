//! What this crate's process tests share.
use dekto_fs::testing::TempDirectory;
use std::path::PathBuf;

/// A directory that is removed with its files, named after the test binary and process so
/// that test binaries running at once never share one. The path comes first; the second
/// field removes the directory on drop.
pub(crate) struct Directory(
    pub(crate) PathBuf,
    #[expect(
        dead_code,
        reason = "held only for its drop, which removes the directory"
    )]
    TempDirectory,
);

impl Directory {
    pub(crate) fn new() -> Result<Self, std::io::Error> {
        let directory = TempDirectory::new(concat!("dekto-", env!("CARGO_CRATE_NAME")))?;
        Ok(Self(directory.path().to_owned(), directory))
    }
}
