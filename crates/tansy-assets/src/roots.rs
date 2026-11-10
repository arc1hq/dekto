use std::fs::File;
use std::path::{Component, Path, PathBuf};

use crate::{LoadError, MAX_ENCODED_BYTES, MAX_PATH_BYTES, read_bounded};

/// Native bundle directory, canonicalized once and retained independently of bundle input.
#[derive(Debug)]
pub struct AssetRoot(pub(crate) Root);

impl AssetRoot {
    /// Grants bundle reads confined to this existing directory.
    ///
    /// # Errors
    /// Returns a filesystem error or `RootNotDirectory` for an invalid native root.
    pub fn new(directory: impl AsRef<Path>) -> Result<Self, LoadError> {
        Root::new(directory.as_ref()).map(Self)
    }
}

/// Explicit native file grant, canonicalized once; it cannot be constructed by a source.
#[derive(Debug)]
pub struct FileRoot(pub(crate) Root);

impl FileRoot {
    /// Grants file reads confined to this existing directory.
    ///
    /// # Errors
    /// Returns a filesystem error or `RootNotDirectory` for an invalid native root.
    pub fn new(directory: impl AsRef<Path>) -> Result<Self, LoadError> {
        Root::new(directory.as_ref()).map(Self)
    }
}

#[derive(Debug)]
pub(crate) struct Root {
    path: PathBuf,
    directory: File,
}

impl Root {
    fn new(path: &Path) -> Result<Self, LoadError> {
        let path = path.canonicalize()?;
        let directory = File::open(&path)?;
        if !directory.metadata()?.is_dir() {
            return Err(LoadError::RootNotDirectory);
        }
        Ok(Self { path, directory })
    }

    pub(crate) fn read(&self, relative: &Path) -> Result<Vec<u8>, LoadError> {
        validate_path(relative)?;
        let canonical = self.path.join(relative).canonicalize()?;
        let confined = canonical
            .strip_prefix(&self.path)
            .map_err(|_| LoadError::OutsideRoot)?;
        let file = self.open_confined(confined)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(LoadError::NotRegularFile);
        }
        if metadata.len() > MAX_ENCODED_BYTES {
            return Err(LoadError::EncodedTooLarge);
        }
        read_bounded(file)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn open_for_test(&self, path: &Path) -> Result<File, LoadError> {
        self.open_confined(path)
    }

    #[cfg(unix)]
    fn open_confined(&self, relative: &Path) -> Result<File, LoadError> {
        use rustix::fs::{Mode, OFlags, openat};
        let mut directory = self.directory.try_clone()?;
        let mut components = relative.components().peekable();
        while let Some(component) = components.next() {
            let Component::Normal(name) = component else {
                return Err(LoadError::OutsideRoot);
            };
            let mut flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
            if components.peek().is_some() {
                flags |= OFlags::DIRECTORY;
            }
            // Resolve from retained handles, never a mutable absolute-path prefix. Replacement
            // symlinks fail instead of redirecting the read after the canonical containment check.
            directory = File::from(
                openat(&directory, name, flags, Mode::empty()).map_err(std::io::Error::from)?,
            );
        }
        Ok(directory)
    }

    #[cfg(not(unix))]
    fn open_confined(&self, _relative: &Path) -> Result<File, LoadError> {
        Err(LoadError::UnsupportedFilePlatform)
    }
}

fn validate_path(path: &Path) -> Result<(), LoadError> {
    let raw = path.as_os_str().as_encoded_bytes();
    if raw.is_empty() {
        return Err(LoadError::EmptyPath);
    }
    if raw.len() > MAX_PATH_BYTES {
        return Err(LoadError::PathTooLong);
    }
    if raw.contains(&0) {
        return Err(LoadError::NulPath);
    }
    if raw.starts_with(b"\\\\")
        || raw.starts_with(b"//")
        || raw.get(1) == Some(&b':') && raw.first().is_some_and(u8::is_ascii_alphabetic)
    {
        return Err(LoadError::WindowsPrefix);
    }
    if path.is_absolute() {
        return Err(LoadError::AbsolutePath);
    }
    if raw.contains(&b'\\') {
        return Err(LoadError::BackslashPath);
    }
    for component in path.components() {
        match component {
            Component::ParentDir => return Err(LoadError::ParentTraversal),
            Component::RootDir | Component::Prefix(_) => return Err(LoadError::AbsolutePath),
            Component::CurDir | Component::Normal(_) => {}
        }
    }
    Ok(())
}
