//! The relative path rule every path in an update package or update source obeys.
//!
//! A path is one or more `/`-separated segments of ASCII letters, digits, `.`, `_`, `-`,
//! `@` and `+` (`@` for density-suffixed images such as `logo@2x.png`), none empty, `.` or `..`. That leaves no absolute path, no traversal, no platform
//! prefix or separator and no character a filesystem might normalise, so a path names the
//! same file on every platform and two paths collide on a case-insensitive filesystem
//! exactly when their ASCII lowercase forms are equal. Where a path may point (the bundle,
//! the assets directory) is the manifest's rule, not this one.

use thiserror::Error;

/// Why a path is not a valid package-relative path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PathError {
    /// The path has no characters.
    #[error("the path is empty")]
    Empty,
    /// The path starts at the filesystem root.
    #[error("the path is absolute")]
    Absolute,
    /// Backslashes are rejected so no platform reads one as a separator.
    #[error("the path contains a backslash")]
    Backslash,
    /// Two separators are adjacent, or the path starts or ends with one.
    #[error("the path has an empty segment")]
    EmptySegment,
    /// A `.` or `..` segment, even one that would stay inside the package.
    #[error("the path has a `.` or `..` segment")]
    DotSegment,
    /// A character outside ASCII letters, digits, `.`, `_`, `-`, `@` and `+`.
    #[error("the path has a character outside [A-Za-z0-9._@+-]")]
    InvalidCharacter,
}

/// Checks the package path rule; the same check [`PackagePath::parse`] applies.
///
/// # Errors
/// Returns the first rule the path breaks.
pub fn validate_relative_path(path: &str) -> Result<(), PathError> {
    if path.is_empty() {
        return Err(PathError::Empty);
    }
    if path.starts_with('/') {
        return Err(PathError::Absolute);
    }
    if path.contains('\\') {
        return Err(PathError::Backslash);
    }
    for segment in path.split('/') {
        if segment.is_empty() {
            return Err(PathError::EmptySegment);
        }
        if segment == "." || segment == ".." {
            return Err(PathError::DotSegment);
        }
        if !segment.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'@' | b'+')
        }) {
            return Err(PathError::InvalidCharacter);
        }
    }
    Ok(())
}

/// A path that satisfies [`validate_relative_path`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PackagePath(String);

impl PackagePath {
    /// Accepts `path` only if it satisfies the package path rule.
    ///
    /// # Errors
    /// Returns the first rule the path breaks.
    pub fn parse(path: String) -> Result<Self, PathError> {
        validate_relative_path(&path)?;
        Ok(Self(path))
    }

    /// The path text, `/`-separated.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The path's segments, each non-empty and neither `.` nor `..`.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    /// The form two paths share exactly when a case-insensitive filesystem would treat them
    /// as one file (sound because every character is ASCII).
    #[must_use]
    pub fn folded(&self) -> String {
        self.0.to_ascii_lowercase()
    }
}

#[cfg(test)]
mod tests;
