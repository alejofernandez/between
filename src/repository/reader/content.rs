//! Choose and load the content of entries that differ.
//!
//! Both sides are first listed by identity. Only entries without an equal
//! counterpart reach a snapshot, and only their content is read.
use super::*;
use crate::diff::{DiffError, DiffManifest, LARGE_FILE_BYTES, MAX_LISTED_FILES, is_lockfile};
use std::{
    collections::{BTreeSet, btree_map::Entry},
    sync::Arc,
};

/// One listed file. Two entries are unchanged only if all three fields are equal.
/// Sizes, times and cached index metadata are deliberately not part of it.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Identity {
    pub(super) path: Vec<u8>,
    pub(super) id: ObjectId,
    pub(super) kind: CapturedEntryKind,
}

/// Whether a complete listing, sorted by path, holds exactly this entry.
pub(super) fn contains(listing: &[Identity], entry: &Identity) -> bool {
    listing
        .binary_search_by(|other| other.path.cmp(&entry.path))
        .is_ok_and(|position| listing[position] == *entry)
}

/// The entries of each listing that the other one does not contain.
fn differences(
    base: &[Identity],
    target: &[Identity],
    cancelled: &AtomicBool,
    budget: &ReadBudget,
) -> Result<(Vec<Identity>, Vec<Identity>), ReaderError> {
    let only = |side: &[Identity], other: &[Identity]| {
        let mut result = Vec::new();
        for entry in side {
            budget.check(cancelled)?;
            if !contains(other, entry) {
                result.push(entry.clone());
            }
        }
        Ok::<_, ReaderError>(result)
    };
    Ok((only(base, target)?, only(target, base)?))
}

/// Order in which differing entries claim retained content: by path, then base
/// before target.
type Position = (Vec<u8>, SnapshotSide);

struct Stored {
    first: Position,
    bytes: Arc<[u8]>,
}

/// Content retained for one snapshot, stored once per object.
///
/// Objects are kept in the order of their first position, up to and excluding
/// the first one that does not fit. That set depends only on the comparison: an
/// object is dropped only when those before it already fill the limit, so the
/// order of insertion does not matter. This lets working files be offered during
/// the walk, before the sizes on the other side are known, without ever holding
/// more than the limit.
pub(super) struct ContentStore {
    limit: usize,
    total: usize,
    stored: BTreeMap<ObjectId, Stored>,
    order: BTreeMap<Position, ObjectId>,
    closed_from: Option<Position>,
    /// The size of every object seen so far. Without its bytes, the size of a
    /// committed object is only what its header declares.
    sizes: BTreeMap<ObjectId, u64>,
    /// Small objects that need a delta base above the object limit.
    unavailable: BTreeSet<ObjectId>,
    /// Bytes verified by the published generation, shared instead of duplicated.
    previous: BTreeMap<ObjectId, Arc<[u8]>>,
}

impl ContentStore {
    pub(super) fn new(limit: usize, previous: Option<&ComparisonSnapshot>) -> Self {
        let entries = previous
            .into_iter()
            .flat_map(|snapshot| snapshot.base().iter().chain(snapshot.target()));
        let sizes = entries
            .clone()
            .filter_map(|entry| Some((entry.id(), entry.size()?)))
            .collect();
        let previous = entries
            .filter_map(|entry| Some((entry.id(), Arc::clone(entry.shared_bytes()?))))
            .collect();
        Self {
            limit,
            total: 0,
            stored: BTreeMap::new(),
            order: BTreeMap::new(),
            closed_from: None,
            sizes,
            unavailable: BTreeSet::new(),
            previous,
        }
    }

    /// Record a differing working file, and keep its bytes if they are wanted.
    pub(super) fn offer(
        &mut self,
        entry: &Identity,
        side: SnapshotSide,
        size: u64,
        bytes: Option<Vec<u8>>,
    ) {
        self.sizes.insert(entry.id, size);
        if let Some(bytes) = bytes
            && size <= LARGE_FILE_BYTES
            && !is_lockfile(&entry.path, entry.kind)
        {
            self.insert((entry.path.clone(), side), entry.id, bytes);
        }
    }

    /// Offer bytes that were verified to have this ID.
    fn insert(&mut self, position: Position, id: ObjectId, bytes: Vec<u8>) {
        let bytes = match self.previous.get(&id) {
            Some(previous) => Arc::clone(previous),
            None => Arc::from(bytes),
        };
        self.insert_shared(position, id, bytes);
    }

    fn insert_shared(&mut self, position: Position, id: ObjectId, bytes: Arc<[u8]>) {
        match self.stored.entry(id) {
            Entry::Occupied(mut stored) => {
                if position < stored.get().first {
                    self.order.remove(&stored.get().first);
                    self.order.insert(position.clone(), id);
                    stored.get_mut().first = position;
                }
                return;
            }
            Entry::Vacant(_) if self.closed_from.as_ref().is_some_and(|c| position >= *c) => {
                return;
            }
            Entry::Vacant(slot) => {
                self.total += bytes.len();
                self.order.insert(position.clone(), id);
                slot.insert(Stored {
                    first: position,
                    bytes,
                });
            }
        }
        while self.total > self.limit {
            let Some((position, id)) = self.order.pop_last() else {
                break;
            };
            if let Some(stored) = self.stored.remove(&id) {
                self.total -= stored.bytes.len();
            }
            self.closed_from = Some(position);
        }
    }

    /// Whether an object must still be read for an entry at this position.
    fn needs(&self, position: &Position, id: &ObjectId) -> bool {
        !self.unavailable.contains(id)
            && self
                .sizes
                .get(id)
                .is_none_or(|&size| size <= LARGE_FILE_BYTES)
            && self.closed_from.as_ref().is_none_or(|c| position < c)
    }
}

/// Load the content of differing entries that are shown without a request, and
/// the size of all others. If too many files changed to be listed, load nothing.
pub(super) fn load(
    reader: &RepositoryReader,
    base: Vec<Identity>,
    target: Vec<Identity>,
    mut store: ContentStore,
    cancelled: &AtomicBool,
    budget: &mut ReadBudget,
) -> Result<(Vec<CapturedEntry>, Vec<CapturedEntry>), ReaderError> {
    budget.check(cancelled)?;
    let entries = |side: Vec<Identity>| -> Vec<_> {
        side.into_iter()
            .map(|entry| CapturedEntry::not_captured(entry.path, entry.id, entry.kind))
            .collect()
    };
    let (mut base, mut target) = (entries(base), entries(target));
    // Use the manifest itself, so that this count and the viewer's cannot differ.
    let changed = DiffManifest::from_entries(1, &base, &target, cancelled)
        .map_err(|error| match error {
            DiffError::Cancelled => ReaderError::Cancelled,
            DiffError::DeadlineExceeded => ReaderError::DeadlineExceeded,
            _ => ReaderError::LimitExceeded,
        })?
        .changes()
        .len();
    budget.check(cancelled)?;
    if changed > MAX_LISTED_FILES {
        return Ok((base, target));
    }
    let mut wanted: Vec<(Position, ObjectId)> = Vec::new();
    for (side, entries) in [(SnapshotSide::Base, &base), (SnapshotSide::Target, &target)] {
        wanted.extend(
            entries
                .iter()
                .filter(|entry| is_wanted(entry))
                .map(|entry| ((entry.path().to_vec(), side), entry.id())),
        );
    }
    wanted.sort_unstable();
    for (position, id) in wanted {
        budget.check(cancelled)?;
        if let Some(stored) = store.stored.get(&id) {
            let bytes = Arc::clone(&stored.bytes);
            store.insert_shared(position, id, bytes);
        } else if !store.needs(&position, &id) {
            continue;
        } else if let Some(bytes) = store.previous.get(&id) {
            let bytes = Arc::clone(bytes);
            store.insert_shared(position, id, bytes);
        } else {
            match reader.locate(id, LARGE_FILE_BYTES as usize, cancelled, budget)? {
                Located::Object(object) if object.kind() == Kind::Blob => {
                    store.sizes.insert(id, object.data.len() as u64);
                    store.insert(position, id, object.data);
                }
                Located::TooLarge {
                    kind: Kind::Blob,
                    size,
                } => {
                    store.sizes.insert(id, size);
                    if size <= LARGE_FILE_BYTES {
                        store.unavailable.insert(id);
                    }
                }
                _ => return Err(ReaderError::InvalidObject),
            }
        }
    }
    for entry in base.iter_mut().chain(&mut target) {
        if entry.kind() == CapturedEntryKind::Gitlink {
            continue;
        }
        budget.check(cancelled)?;
        let id = entry.id();
        let size = match store.sizes.get(&id) {
            Some(size) => *size,
            None => {
                let size = blob_size(reader, id, cancelled, budget)?;
                store.sizes.insert(id, size);
                size
            }
        };
        entry.set_size(size);
        if let Some(stored) = store.stored.get(&id) {
            entry.set_bytes(Arc::clone(&stored.bytes));
        } else if is_wanted(entry) && !store.unavailable.contains(&id) {
            entry.defer();
        }
    }
    budget.check(cancelled)?;
    Ok((base, target))
}

/// Whether an entry's content is captured if it is small enough.
fn is_wanted(entry: &CapturedEntry) -> bool {
    entry.kind() != CapturedEntryKind::Gitlink && !is_lockfile(entry.path(), entry.kind())
}

/// The size that a blob's header declares, without inflating its content.
fn blob_size(
    reader: &RepositoryReader,
    id: ObjectId,
    cancelled: &AtomicBool,
    budget: &mut ReadBudget,
) -> Result<u64, ReaderError> {
    match reader.locate(id, 0, cancelled, budget)? {
        Located::Object(object) if object.kind() == Kind::Blob => Ok(object.data.len() as u64),
        Located::TooLarge {
            kind: Kind::Blob,
            size,
        } => Ok(size),
        _ => Err(ReaderError::InvalidObject),
    }
}

/// A comparison with the index, the working copy, or both.
#[derive(Clone, Copy)]
pub(super) struct LocalCapture<'a> {
    /// The complete listing of a committed side. Without it the other side is the index.
    pub(super) pinned: Option<&'a [Identity]>,
    /// The mutable side is the working copy rather than the index.
    pub(super) work: bool,
    pub(super) local_is_base: bool,
    pub(super) previous: Option<&'a ComparisonSnapshot>,
}

impl LocalCapture<'_> {
    /// Read one index, list the mutable sides and load what differs.
    pub(super) fn capture(
        self,
        reader: &RepositoryReader,
        cancelled: &AtomicBool,
        budget: &mut ReadBudget,
        entries: &mut tree::TreeBudget,
    ) -> Result<(Vec<CapturedEntry>, Vec<CapturedEntry>), ReaderError> {
        let bytes = index::read_index(reader, cancelled, budget)?;
        let plan = index::plan(bytes.as_deref(), cancelled, budget, entries)?;
        let staged = if self.pinned.is_none() || !self.work {
            index::identities(&plan)
        } else {
            Vec::new()
        };
        let other = self.pinned.unwrap_or(&staged);
        let mut store = ContentStore::new(entries.content_bytes, self.previous);
        let files;
        let local = if self.work {
            let side = if self.local_is_base {
                SnapshotSide::Base
            } else {
                SnapshotSide::Target
            };
            files = work::list(
                reader, &plan, other, side, &mut store, cancelled, budget, entries,
            )?;
            &files
        } else {
            &staged
        };
        let (base, target) = if self.local_is_base {
            differences(local, other, cancelled, budget)?
        } else {
            differences(other, local, cancelled, budget)?
        };
        load(reader, base, target, store, cancelled, budget)
    }
}

#[cfg(test)]
mod tests;
