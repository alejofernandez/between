//! Captured bytes and metadata, independent of filesystem access.
use gix_hash::ObjectId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapturedEntryKind {
    Regular,
    Executable,
    Symlink,
    Gitlink,
}

pub struct CapturedEntry {
    pub(super) path: Vec<u8>,
    pub(super) id: ObjectId,
    pub(super) kind: CapturedEntryKind,
    pub(super) content: Option<Vec<u8>>,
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
            content: content.map(<[u8]>::to_vec),
        }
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

    /// Raw blob bytes (including a symlink target), or no content for a gitlink.
    pub fn content(&self) -> Option<&[u8]> {
        self.content.as_deref()
    }
}

impl std::fmt::Debug for CapturedEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CapturedEntry")
            .field("kind", &self.kind)
            .field("path_len", &self.path.len())
            .field("content_len", &self.content.as_ref().map(Vec::len))
            .finish()
    }
}
