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

#[derive(Clone)]
pub struct CapturedEntry {
    path: Vec<u8>,
    id: ObjectId,
    kind: CapturedEntryKind,
    /// The recorded size while there are no bytes.
    size: Option<u64>,
    /// The content was wanted, but the retained content limit was used up.
    deferred: bool,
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
            size: None,
            deferred: false,
            bytes: content.map(Arc::from),
        }
    }

    #[cfg(unix)]
    pub(super) fn not_captured(path: Vec<u8>, id: ObjectId, kind: CapturedEntryKind) -> Self {
        Self {
            path,
            id,
            kind,
            size: None,
            deferred: false,
            bytes: None,
        }
    }

    #[cfg(unix)]
    pub(super) fn set_bytes(&mut self, bytes: Arc<[u8]>) {
        self.bytes = Some(bytes);
    }

    #[cfg(any(unix, test))]
    pub(crate) fn set_size(&mut self, size: u64) {
        self.size = Some(size);
    }

    #[cfg(any(unix, test))]
    pub(crate) fn defer(&mut self) {
        self.deferred = true;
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

    /// Bytes of content, or none for a gitlink or an unlisted comparison. Without
    /// captured content, the size of a committed object is only what its header
    /// declares.
    pub fn size(&self) -> Option<u64> {
        match &self.bytes {
            Some(bytes) => Some(bytes.len() as u64),
            None => self.size,
        }
    }

    /// Whether the content was omitted only because the limit was used up.
    pub(crate) fn deferred(&self) -> bool {
        self.deferred && self.bytes.is_none()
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
