//! Capture verified tree entries and blob bytes without interpreting logical paths.
use super::*;
use gix_object::{TreeRefIter, tree::name_order};
use std::collections::BTreeSet;

const MAX_DEPTH: usize = 64;
const MAX_COMPONENT: usize = 255;
const MAX_PATH: usize = 4096;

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

pub struct CommittedSnapshot {
    comparison: CommittedComparison,
    pub(super) base: Vec<CapturedEntry>,
    pub(super) target: Vec<CapturedEntry>,
}

impl CommittedSnapshot {
    pub fn comparison(&self) -> CommittedComparison {
        self.comparison
    }

    /// The effective base tree, sorted by raw logical path.
    pub fn base(&self) -> &[CapturedEntry] {
        &self.base
    }

    /// The target tree, sorted by raw logical path.
    pub fn target(&self) -> &[CapturedEntry] {
        &self.target
    }
}

impl std::fmt::Debug for CommittedSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CommittedSnapshot")
            .field("base_entries", &self.base.len())
            .field("target_entries", &self.target.len())
            .finish()
    }
}

pub(super) struct TreeBudget {
    pub(super) entries: usize,
    pub(super) path_bytes: usize,
    pub(super) content_bytes: usize,
    active_tree_bytes: usize,
}

impl TreeBudget {
    pub(super) fn new() -> Self {
        Self {
            entries: 32768,
            path_bytes: 16 * 1024 * 1024,
            content_bytes: 64 * 1024 * 1024,
            active_tree_bytes: 16 * 1024 * 1024,
        }
    }

    pub(super) fn path(
        &mut self,
        prefix: &[u8],
        name: &[u8],
        depth: usize,
    ) -> Result<Vec<u8>, ReaderError> {
        validate_component(name, ReaderError::InvalidObject)?;
        let length = prefix.len() + usize::from(!prefix.is_empty()) + name.len();
        self.charge_path(length, depth)?;
        let mut path = Vec::with_capacity(length);
        path.extend_from_slice(prefix);
        if !prefix.is_empty() {
            path.push(b'/');
        }
        path.extend_from_slice(name);
        Ok(path)
    }

    fn charge_path(&mut self, length: usize, depth: usize) -> Result<(), ReaderError> {
        if depth > MAX_DEPTH || length > MAX_PATH {
            return Err(ReaderError::LimitExceeded);
        }
        ReadBudget::charge(&mut self.entries, 1)?;
        ReadBudget::charge(&mut self.path_bytes, length)
    }

    pub(super) fn index_path(&mut self, path: &[u8]) -> Result<(), ReaderError> {
        let depth = checked_path_depth(path)?;
        self.charge_path(path.len(), depth)
    }
}

fn checked_path_depth(path: &[u8]) -> Result<usize, ReaderError> {
    if path.len() > MAX_PATH {
        return Err(ReaderError::LimitExceeded);
    }
    let mut depth = 0;
    for name in path.split(|&byte| byte == b'/') {
        validate_component(name, ReaderError::InvalidIndex)?;
        depth += 1;
    }
    if depth > MAX_DEPTH {
        return Err(ReaderError::LimitExceeded);
    }
    Ok(depth)
}

/// The same raw logical path bounds used for captured repository entries.
pub(crate) fn valid_snapshot_path(path: &[u8]) -> bool {
    checked_path_depth(path).is_ok()
}

fn validate_component(name: &[u8], invalid: ReaderError) -> Result<(), ReaderError> {
    if name.is_empty()
        || matches!(name, b"." | b"..")
        || name.eq_ignore_ascii_case(b".git")
        || name.contains(&b'/')
        || name.contains(&0)
    {
        return Err(invalid);
    }
    if name.len() > MAX_COMPONENT {
        return Err(ReaderError::LimitExceeded);
    }
    Ok(())
}

pub(super) fn capture_leaf(
    reader: &RepositoryReader,
    path: Vec<u8>,
    id: ObjectId,
    kind: CapturedEntryKind,
    cancelled: &AtomicBool,
    read_budget: &mut ReadBudget,
    tree_budget: &mut TreeBudget,
) -> Result<CapturedEntry, ReaderError> {
    read_budget.check(cancelled)?;
    let content = if kind == CapturedEntryKind::Gitlink {
        None
    } else {
        let blob = reader.read_object_budgeted(id, cancelled, read_budget)?;
        if blob.kind() != Kind::Blob {
            return Err(ReaderError::InvalidObject);
        }
        ReadBudget::charge(&mut tree_budget.content_bytes, blob.data().len())?;
        Some(blob.data)
    };
    Ok(CapturedEntry {
        path,
        id,
        kind,
        content,
    })
}

pub(super) fn capture_single(
    reader: &RepositoryReader,
    id: ObjectId,
    cancelled: &AtomicBool,
    read_budget: &mut ReadBudget,
    tree_budget: &mut TreeBudget,
) -> Result<Vec<CapturedEntry>, ReaderError> {
    Walk {
        reader,
        cancelled,
        read_budget,
        tree_budget,
        ancestors: Vec::new(),
    }
    .tree(id)
}

pub(super) fn capture(
    reader: &RepositoryReader,
    comparison: CommittedComparison,
    cancelled: &AtomicBool,
    read_budget: &mut ReadBudget,
    mut tree_budget: TreeBudget,
) -> Result<CommittedSnapshot, ReaderError> {
    let mut walk = Walk {
        reader,
        cancelled,
        read_budget,
        tree_budget: &mut tree_budget,
        ancestors: Vec::new(),
    };
    let base = walk.tree(comparison.effective_base.tree)?;
    let target = walk.tree(comparison.target.tree)?;
    check_cancellation(cancelled)?;
    Ok(CommittedSnapshot {
        comparison,
        base,
        target,
    })
}

struct Walk<'a> {
    reader: &'a RepositoryReader,
    cancelled: &'a AtomicBool,
    read_budget: &'a mut ReadBudget,
    tree_budget: &'a mut TreeBudget,
    ancestors: Vec<ObjectId>,
}

impl Walk<'_> {
    fn tree(&mut self, id: ObjectId) -> Result<Vec<CapturedEntry>, ReaderError> {
        let mut entries = Vec::new();
        self.visit(id, b"", &mut entries)?;
        self.read_budget.check(self.cancelled)?;
        entries.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        self.read_budget.check(self.cancelled)?;
        Ok(entries)
    }

    fn visit(
        &mut self,
        id: ObjectId,
        prefix: &[u8],
        entries: &mut Vec<CapturedEntry>,
    ) -> Result<(), ReaderError> {
        self.read_budget.check(self.cancelled)?;
        if id.is_null() || self.ancestors.contains(&id) {
            return Err(ReaderError::InvalidObject);
        }
        let object = self
            .reader
            .read_object_budgeted(id, self.cancelled, self.read_budget)?;
        if object.kind() != Kind::Tree {
            return Err(ReaderError::InvalidObject);
        }
        let data = object.data();
        ReadBudget::charge(&mut self.tree_budget.active_tree_bytes, data.len())?;
        self.ancestors.push(id);

        let mut iter = TreeRefIter::from_bytes(data, HashKind::Sha1);
        let mut offset = 0;
        let mut names = BTreeSet::new();
        let mut previous: Option<(&[u8], bool)> = None;
        while offset < data.len() {
            self.read_budget.check(self.cancelled)?;
            // Validate the literal mode prefix before passing it to Gitoxide,
            // whose parser accepts noncanonical mode representations.
            let kind = entry_kind(&data[offset..])?;
            let entry = iter
                .next()
                .ok_or(ReaderError::InvalidObject)?
                .map_err(|_| ReaderError::InvalidObject)?;
            offset = iter.offset_to_next_entry(data);
            let name: &[u8] = entry.filename.as_ref();
            let is_dir = kind.is_none();
            let path = self.tree_budget.path(prefix, name, self.ancestors.len())?;
            if !names.insert(name)
                || previous.is_some_and(|(prev, prev_dir)| {
                    name_order(prev, prev_dir, name, is_dir) != std::cmp::Ordering::Less
                })
                || entry.oid.is_null()
            {
                return Err(ReaderError::InvalidObject);
            }
            previous = Some((name, is_dir));
            let id = entry.oid.to_owned();
            match kind {
                None => self.visit(id, &path, entries)?,
                Some(kind) => {
                    entries.push(capture_leaf(
                        self.reader,
                        path,
                        id,
                        kind,
                        self.cancelled,
                        self.read_budget,
                        self.tree_budget,
                    )?);
                }
            }
        }

        self.ancestors.pop();
        self.tree_budget.active_tree_bytes += data.len();
        Ok(())
    }
}

/// A directory has no leaf kind. The trailing space is part of each mode prefix.
fn entry_kind(data: &[u8]) -> Result<Option<CapturedEntryKind>, ReaderError> {
    if data.starts_with(b"40000 ") {
        Ok(None)
    } else if data.starts_with(b"100644 ") {
        Ok(Some(CapturedEntryKind::Regular))
    } else if data.starts_with(b"100755 ") {
        Ok(Some(CapturedEntryKind::Executable))
    } else if data.starts_with(b"120000 ") {
        Ok(Some(CapturedEntryKind::Symlink))
    } else if data.starts_with(b"160000 ") {
        Ok(Some(CapturedEntryKind::Gitlink))
    } else {
        Err(ReaderError::InvalidObject)
    }
}

#[cfg(test)]
mod tests;
