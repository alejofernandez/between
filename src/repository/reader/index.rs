//! Read the full SHA-1 index from the selected worktree's authorized Git directory.
use super::*;
use std::collections::BTreeSet;

const INDEX_LIMIT: usize = 8 * 1024 * 1024;
const ENTRY_LIMIT: usize = MAX_SIDE_FILES;
const EXTENSION_LIMIT: usize = 1024;
const HASH_LEN: usize = 20;
const ENTRY_HEADER: usize = 62;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum IndexComparisonEndpoint {
    Committed(CommittedEndpoint),
    Index,
}

impl std::fmt::Debug for IndexComparisonEndpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Committed(_) => "Committed",
            Self::Index => "Index",
        })
    }
}

pub struct IndexComparisonSnapshot {
    base_endpoint: IndexComparisonEndpoint,
    target_endpoint: IndexComparisonEndpoint,
    pub(super) base: Vec<CapturedEntry>,
    pub(super) target: Vec<CapturedEntry>,
    pub(super) pinned: Vec<content::Identity>,
}

impl std::fmt::Debug for IndexComparisonSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IndexComparisonSnapshot")
            .field("base_endpoint", &self.base_endpoint)
            .field("target_endpoint", &self.target_endpoint)
            .field("base_entries", &self.base.len())
            .field("target_entries", &self.target.len())
            .finish()
    }
}

impl IndexComparisonSnapshot {
    pub fn mode(&self) -> ComparisonMode {
        ComparisonMode::Direct
    }
    pub fn base_endpoint(&self) -> IndexComparisonEndpoint {
        self.base_endpoint
    }
    pub fn target_endpoint(&self) -> IndexComparisonEndpoint {
        self.target_endpoint
    }
    pub fn base(&self) -> &[CapturedEntry] {
        &self.base
    }
    pub fn target(&self) -> &[CapturedEntry] {
        &self.target
    }
}

impl RepositoryReader {
    /// The full staged state with content, as if every entry had changed.
    #[cfg(test)]
    pub(super) fn capture_index(
        &self,
        cancelled: &AtomicBool,
    ) -> Result<Vec<CapturedEntry>, ReaderError> {
        let mut budget = ReadBudget::comparison();
        self.validate_metadata(&mut budget, cancelled)?;
        let mut entries = tree::TreeBudget::new();
        let bytes = read_index(self, cancelled, &mut budget)?;
        let staged = identities(&plan(bytes.as_deref(), cancelled, &budget, &mut entries)?);
        let store = content::ContentStore::new(entries.content_bytes, None);
        content::load(self, Vec::new(), staged, store, cancelled, &mut budget)
            .map(|(_, staged)| staged)
    }

    /// Capture a direct comparison between a committed revision and the index.
    pub fn capture_index_comparison(
        &self,
        base: &[u8],
        target: &[u8],
        mode: Option<ComparisonMode>,
        cancelled: &AtomicBool,
    ) -> Result<IndexComparisonSnapshot, ReaderError> {
        self.capture_index_budgeted(
            base,
            target,
            mode,
            cancelled,
            ReadBudget::comparison(),
            tree::TreeBudget::new(),
        )
    }

    pub(super) fn capture_index_budgeted(
        &self,
        base: &[u8],
        target: &[u8],
        mode: Option<ComparisonMode>,
        cancelled: &AtomicBool,
        budget: ReadBudget,
        mut entry_budget: tree::TreeBudget,
    ) -> Result<IndexComparisonSnapshot, ReaderError> {
        if mode == Some(ComparisonMode::MergeBase) {
            return Err(ReaderError::UnsupportedComparison);
        }
        let (revision, index_is_base) = match (base, target) {
            (b"INDEX", revision) if !matches!(revision, b"INDEX" | b"WORK") => (revision, true),
            (revision, b"INDEX") if !matches!(revision, b"INDEX" | b"WORK") => (revision, false),
            _ => return Err(ReaderError::UnsupportedComparison),
        };
        let (endpoint, mut budget) = revision::resolve_one(self, revision, cancelled, budget)?;
        let pinned = tree::list(
            self,
            endpoint.tree,
            cancelled,
            &mut budget,
            &mut entry_budget,
        )?;
        let (base, target) = content::LocalCapture {
            pinned: Some(&pinned),
            work: false,
            local_is_base: index_is_base,
            previous: None,
        }
        .capture(self, cancelled, &mut budget, &mut entry_budget)?;
        let index = IndexComparisonEndpoint::Index;
        let committed = IndexComparisonEndpoint::Committed(endpoint);
        let (base_endpoint, target_endpoint) = if index_is_base {
            (index, committed)
        } else {
            (committed, index)
        };
        Ok(IndexComparisonSnapshot {
            base_endpoint,
            target_endpoint,
            base,
            target,
            pinned,
        })
    }
}

pub(super) struct Entry<'a> {
    pub(super) path: &'a [u8],
    pub(super) id: ObjectId,
    pub(super) kind: CapturedEntryKind,
    pub(super) skip_worktree: bool,
    /// Made by `git add -N`: the ID is a placeholder and nothing is staged.
    pub(super) intent_to_add: bool,
}

pub(super) fn read_index(
    reader: &RepositoryReader,
    cancelled: &AtomicBool,
    budget: &mut ReadBudget,
) -> Result<Option<Vec<u8>>, ReaderError> {
    budget.read(
        reader.layout.git_dir(),
        Path::new("index"),
        INDEX_LIMIT,
        cancelled,
    )
}

pub(super) fn plan<'a>(
    bytes: Option<&'a [u8]>,
    cancelled: &AtomicBool,
    budget: &ReadBudget,
    entry_budget: &mut tree::TreeBudget,
) -> Result<Vec<Entry<'a>>, ReaderError> {
    budget.check(cancelled)?;
    match bytes {
        Some(bytes) => decode(bytes, cancelled, budget, entry_budget),
        None => Ok(Vec::new()),
    }
}

/// Index entries are validated as strictly sorted, so this is a sorted listing.
pub(super) fn identities(entries: &[Entry<'_>]) -> Vec<content::Identity> {
    entries
        .iter()
        .filter(|entry| !entry.intent_to_add)
        .map(|entry| content::Identity {
            path: entry.path.to_vec(),
            id: entry.id,
            kind: entry.kind,
        })
        .collect()
}

fn take<'a>(data: &mut &'a [u8], length: usize) -> Result<&'a [u8], ReaderError> {
    let (head, rest) = data
        .split_at_checked(length)
        .ok_or(ReaderError::InvalidIndex)?;
    *data = rest;
    Ok(head)
}

fn u32_at(data: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(
        data[offset..offset + 4]
            .try_into()
            .expect("validated fixed header"),
    )
}

fn decode<'a>(
    bytes: &'a [u8],
    cancelled: &AtomicBool,
    budget: &ReadBudget,
    entry_budget: &mut tree::TreeBudget,
) -> Result<Vec<Entry<'a>>, ReaderError> {
    let end = bytes
        .len()
        .checked_sub(HASH_LEN)
        .ok_or(ReaderError::InvalidIndex)?;
    let (mut body, trailer) = bytes.split_at(end);
    let mut hash = gix_hash::hasher(HashKind::Sha1);
    for chunk in body.chunks(64 * 1024) {
        budget.check(cancelled)?;
        hash.update(chunk);
    }
    let digest = hash.try_finalize().map_err(|_| ReaderError::InvalidIndex)?;
    if trailer.iter().all(|&b| b == 0) || digest.as_slice() != trailer {
        return Err(ReaderError::InvalidIndex);
    }
    let header = take(&mut body, 12)?;
    if &header[..4] != b"DIRC" {
        return Err(ReaderError::InvalidIndex);
    }
    let version = u32_at(header, 4);
    if !matches!(version, 2 | 3) {
        return Err(ReaderError::UnsupportedIndex);
    }
    let count = u32_at(header, 8) as usize;
    if count > ENTRY_LIMIT {
        return Err(ReaderError::LimitExceeded);
    }
    if count > body.len() / 64 {
        return Err(ReaderError::InvalidIndex);
    }
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    let mut previous: Option<&[u8]> = None;
    for _ in 0..count {
        budget.check(cancelled)?;
        let entry = decode_entry(&mut body, version)?;
        entry_budget.index_path(entry.path)?;
        if previous.is_some_and(|path| path >= entry.path) {
            return Err(ReaderError::InvalidIndex);
        }
        for (offset, _) in entry
            .path
            .iter()
            .enumerate()
            .filter(|(_, byte)| **byte == b'/')
        {
            if seen.contains(&entry.path[..offset]) {
                return Err(ReaderError::InvalidIndex);
            }
        }
        seen.insert(entry.path);
        previous = Some(entry.path);
        entries.push(entry);
    }
    let mut extensions = 0;
    while !body.is_empty() {
        budget.check(cancelled)?;
        extensions += 1;
        if extensions > EXTENSION_LIMIT {
            return Err(ReaderError::LimitExceeded);
        }
        let header = take(&mut body, 8)?;
        if !header[0].is_ascii_uppercase() {
            return Err(ReaderError::UnsupportedIndex);
        }
        take(&mut body, u32_at(header, 4) as usize)?;
    }
    budget.check(cancelled)?;
    Ok(entries)
}

fn decode_entry<'a>(data: &mut &'a [u8], version: u32) -> Result<Entry<'a>, ReaderError> {
    let initial = data.len();
    let header = take(data, ENTRY_HEADER)?;
    let kind = match u32_at(header, 24) {
        0o100644 => CapturedEntryKind::Regular,
        0o100755 => CapturedEntryKind::Executable,
        0o120000 => CapturedEntryKind::Symlink,
        0o160000 => CapturedEntryKind::Gitlink,
        _ => return Err(ReaderError::UnsupportedIndex),
    };
    let id = ObjectId::from_bytes_or_panic(&header[40..60]);
    if id.is_null() {
        return Err(ReaderError::InvalidIndex);
    }
    let flags = u16::from_be_bytes(header[60..62].try_into().expect("fixed flags"));
    if flags & 0x3000 != 0 {
        return Err(ReaderError::UnmergedIndex);
    }
    let (mut skip_worktree, mut intent_to_add) = (false, false);
    if flags & 0x4000 != 0 {
        if version != 3 {
            return Err(ReaderError::UnsupportedIndex);
        }
        let extended = u16::from_be_bytes(take(data, 2)?.try_into().expect("fixed extended flags"));
        skip_worktree = extended & 0x4000 != 0;
        intent_to_add = extended & 0x2000 != 0;
        if extended & !0x6000 != 0 {
            return Err(ReaderError::UnsupportedIndex);
        }
    }
    let name_len = data.iter().take(4097).position(|&b| b == 0).ok_or({
        if data.len() > 4096 {
            ReaderError::LimitExceeded
        } else {
            ReaderError::InvalidIndex
        }
    })?;
    if flags & 0x0fff != name_len.min(0x0fff) as u16 {
        return Err(ReaderError::InvalidIndex);
    }
    let path = take(data, name_len)?;
    take(data, 1)?; // terminating NUL
    let padding = (8 - (initial - data.len()) % 8) % 8;
    if take(data, padding)?.iter().any(|&byte| byte != 0) {
        return Err(ReaderError::InvalidIndex);
    }
    Ok(Entry {
        path,
        id,
        kind,
        skip_worktree,
        intent_to_add,
    })
}

#[cfg(test)]
pub(super) mod tests;
