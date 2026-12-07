//! Paths from Git's byte-oriented porcelain output.

use std::{borrow::Cow, fmt, path::PathBuf};

/// A path as emitted by Git, without any text decoding.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct GitPath(Vec<u8>);

/// The path is not valid UTF-8 on a platform that requires it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PathError;

impl fmt::Display for PathError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Git path is not valid UTF-8")
    }
}

impl std::error::Error for PathError {}

impl GitPath {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn to_string_lossy(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.0)
    }

    /// Preserves the original bytes on Unix; Windows requires UTF-8.
    pub fn to_path_buf(&self) -> Result<PathBuf, PathError> {
        #[cfg(unix)]
        {
            use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
            Ok(PathBuf::from(OsStr::from_bytes(&self.0)))
        }
        #[cfg(not(unix))]
        {
            std::str::from_utf8(&self.0)
                .map(PathBuf::from)
                .map_err(|_| PathError)
        }
    }
}

impl From<Vec<u8>> for GitPath {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl From<&str> for GitPath {
    fn from(text: &str) -> Self {
        Self(text.as_bytes().to_vec())
    }
}

impl fmt::Display for GitPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_string_lossy())
    }
}
