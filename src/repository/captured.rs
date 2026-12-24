//! Captured bytes and metadata, independent of filesystem access.
use gix_hash::ObjectId;
use std::sync::Arc;

/// Files on one side of a comparison, including unchanged ones that were listed.
pub(crate) const MAX_SIDE_FILES: usize = 32768;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapturedEntryKind {
    Regular,
    Executable,
    Symlink,
    Gitlink,
}

/// What a comparison holds for one entry. An entry without bytes is never
/// represented as empty content.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CapturedContent<'a> {
    /// Verified blob bytes, including a symlink target. May be empty.
    Bytes(&'a [u8]),
    /// A gitlink refers to a commit and has no content of its own.
    Gitlink,
    /// The entry differs, but its content was not captured.
    NotCaptured,
}

impl std::fmt::Debug for CapturedContent<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bytes(bytes) => write!(f, "Bytes({})", bytes.len()),
            Self::Gitlink => f.write_str("Gitlink"),
            Self::NotCaptured => f.write_str("NotCaptured"),
        }
    }
}

pub struct CapturedEntry {
    path: Vec<u8>,
    id: ObjectId,
    kind: CapturedEntryKind,
    /// Shared by every entry, side and generation holding the same object.
    bytes: Option<Arc<[u8]>>,
}

impl CapturedEntry {
    /// Construct a fixed trusted demonstration entry without a repository reader.
    pub(crate) fn synthetic(
        path: &[u8],
        id: ObjectId,
        kind: CapturedEntryKind,
        content: Option<&[u8]>,
    ) -> Self {
        Self {
            path: path.to_vec(),
            id,
            kind,
            bytes: content.map(Arc::from),
        }
    }

    #[cfg(unix)]
    pub(super) fn not_captured(path: Vec<u8>, id: ObjectId, kind: CapturedEntryKind) -> Self {
        Self {
            path,
            id,
            kind,
            bytes: None,
        }
    }

    #[cfg(unix)]
    pub(super) fn set_bytes(&mut self, bytes: Arc<[u8]>) {
        self.bytes = Some(bytes);
    }

    #[cfg(unix)]
    pub(super) fn shared_bytes(&self) -> Option<&Arc<[u8]>> {
        self.bytes.as_ref()
    }

    pub fn path(&self) -> &[u8] {
        &self.path
    }

    pub fn id(&self) -> ObjectId {
        self.id
    }

    pub fn kind(&self) -> CapturedEntryKind {
        self.kind
    }

    pub fn content(&self) -> CapturedContent<'_> {
        match (&self.bytes, self.kind) {
            (Some(bytes), _) => CapturedContent::Bytes(bytes),
            (None, CapturedEntryKind::Gitlink) => CapturedContent::Gitlink,
            (None, _) => CapturedContent::NotCaptured,
        }
    }

    /// Captured bytes only. Production code must handle every content state.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> Option<&[u8]> {
        self.bytes.as_deref()
    }
}

impl std::fmt::Debug for CapturedEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CapturedEntry")
            .field("kind", &self.kind)
            .field("path_len", &self.path.len())
            .field("content", &self.content())
            .finish()
    }
}
