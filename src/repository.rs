//! Repository layout authorization. Descriptors anchor subsequent local reads.
//! Gitoxide parses bounded metadata and loose objects in memory.
use std::{
    fmt,
    path::{Path, PathBuf},
};

/// Roots explicitly authorized by the caller before any pointer is interpreted.
#[derive(Clone, Copy)]
pub struct RepositoryGrants<'a> {
    pub worktree: &'a Path,
    pub git_dir: Option<&'a Path>,
    pub common_dir: Option<&'a Path>,
}

#[derive(PartialEq, Eq)]
pub enum LayoutError {
    UnsupportedPlatform,
    UnsupportedLayout,
    InvalidPath,
    InvalidPointer,
    MissingGitGrant(PathBuf),
    MissingCommonGrant(PathBuf),
    GrantMismatch,
    Unavailable,
    /// A cloud provider holds the content, and reading it would download it.
    OnlineOnly,
    LimitExceeded,
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsupportedPlatform => "repository authorization is unsupported on this platform",
            Self::UnsupportedLayout => "unsupported repository layout",
            Self::InvalidPath => "invalid repository path",
            Self::InvalidPointer => "invalid repository metadata pointer",
            Self::MissingGitGrant(_) => "explicit Git directory grant required",
            Self::MissingCommonGrant(_) => "explicit common directory grant required",
            Self::GrantMismatch => "repository metadata does not match the authorized layout",
            Self::Unavailable => "repository path is unavailable or has an unexpected file type",
            Self::OnlineOnly => "repository content is online-only and must be downloaded first",
            Self::LimitExceeded => "repository read exceeds its limit",
        })
    }
}

// Pointer contents are untrusted. Do not include them in normal error output.
impl fmt::Debug for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for LayoutError {}

impl LayoutError {
    /// A discovered location for a future authorization prompt. It is not a grant.
    pub fn required_directory(&self) -> Option<&Path> {
        match self {
            Self::MissingGitGrant(path) | Self::MissingCommonGrant(path) => Some(path),
            _ => None,
        }
    }
}

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::{AuthorizedDirectory, RepositoryLayout};

#[cfg(not(unix))]
pub struct RepositoryLayout {
    _unsupported: std::convert::Infallible,
}

#[cfg(not(unix))]
impl RepositoryLayout {
    pub fn authorize(_grants: RepositoryGrants<'_>) -> Result<Self, LayoutError> {
        Err(LayoutError::UnsupportedPlatform)
    }
}

#[cfg(unix)]
pub(crate) mod personal;

#[cfg(all(test, unix))]
mod tests;

mod captured;
pub(crate) use captured::MAX_SIDE_FILES;
pub use captured::{CapturedContent, CapturedEntry, CapturedEntryKind};

#[cfg(unix)]
mod reader;
#[cfg(unix)]
pub use reader::{
    CommittedComparison, CommittedEndpoint, CommittedSnapshot, ComparisonMode, ComparisonSnapshot,
    GitObject, IndexComparisonEndpoint, IndexComparisonSnapshot, LoadError, LooseObject,
    ReaderError, RepositoryReader, SnapshotComparison, SnapshotEndpoint, SnapshotError,
    SnapshotOwner, SnapshotSide, WorkComparisonEndpoint, WorkComparisonSnapshot,
};
#[cfg(unix)]
pub(crate) use reader::{split_steps, valid_snapshot_path};

#[cfg(all(test, unix))]
pub(crate) use reader::session_fixtures;
