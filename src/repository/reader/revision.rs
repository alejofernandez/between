//! Resolve committed revisions through the authorized, bounded object reader.
use super::*;
use gix_object::{CommitRef, TagRef, bstr::ByteSlice};
use std::{cmp::Reverse, collections::BTreeSet, ffi::OsStr, os::unix::ffi::OsStrExt};

const NAME_LIMIT: usize = 1024;
const COMPONENT_LIMIT: usize = 64;
const CHAIN_LIMIT: usize = 8;
const PARENT_LIMIT: usize = 32768;
const NAMESPACES: [&[u8]; 3] = [b"refs/heads/", b"refs/tags/", b"refs/remotes/"];

// Merge-base marks. Below means a proper ancestor of a common ancestor, which
// therefore cannot be a best one.
const FROM_BASE: u8 = 1;
const FROM_TARGET: u8 = 2;
const COMMON: u8 = FROM_BASE | FROM_TARGET;
const BELOW: u8 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ComparisonMode {
    Direct,
    #[default]
    MergeBase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommittedEndpoint {
    pub commit: ObjectId,
    pub tree: ObjectId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommittedComparison {
    pub mode: ComparisonMode,
    pub requested_base: CommittedEndpoint,
    pub target: CommittedEndpoint,
    pub effective_base: CommittedEndpoint,
}

impl RepositoryReader {
    /// Resolve once and capture what differs between both pinned trees within the
    /// same operation budget.
    pub fn capture_committed_comparison(
        &self,
        base: &[u8],
        target: &[u8],
        mode: Option<ComparisonMode>,
        cancelled: &AtomicBool,
    ) -> Result<CommittedSnapshot, ReaderError> {
        self.capture_budgeted(
            base,
            target,
            mode,
            cancelled,
            ReadBudget::comparison(),
            tree::TreeBudget::new(),
        )
    }

    pub(super) fn capture_budgeted(
        &self,
        base: &[u8],
        target: &[u8],
        mode: Option<ComparisonMode>,
        cancelled: &AtomicBool,
        mut budget: ReadBudget,
        mut tree_budget: tree::TreeBudget,
    ) -> Result<CommittedSnapshot, ReaderError> {
        // Release the ref and commit graph cache before traversing tree objects.
        let comparison = {
            let mut resolution = Resolution::new(self, cancelled, budget, PARENT_LIMIT)?;
            let comparison = resolution.compare(base, target, mode.unwrap_or_default())?;
            budget = resolution.budget;
            comparison
        };
        tree::capture(self, comparison, cancelled, &mut budget, &mut tree_budget)
    }

    /// Both revisions are resolved using the directory authority already held by this reader.
    /// The returned object IDs are independent of later ref changes.
    pub fn resolve_comparison(
        &self,
        base: &[u8],
        target: &[u8],
        mode: Option<ComparisonMode>,
        cancelled: &AtomicBool,
    ) -> Result<CommittedComparison, ReaderError> {
        Resolution::new(self, cancelled, ReadBudget::comparison(), PARENT_LIMIT)?.compare(
            base,
            target,
            mode.unwrap_or_default(),
        )
    }
}

pub(super) fn resolve_one(
    reader: &RepositoryReader,
    revision: &[u8],
    cancelled: &AtomicBool,
    budget: ReadBudget,
) -> Result<(CommittedEndpoint, ReadBudget), ReaderError> {
    let mut resolution = Resolution::new(reader, cancelled, budget, PARENT_LIMIT)?;
    let endpoint = resolution.resolve(revision)?;
    resolution.budget.check(cancelled)?;
    Ok((endpoint, resolution.budget))
}

#[derive(Clone)]
enum RefValue {
    Direct(ObjectId),
    Symbolic(Vec<u8>),
}

struct CommitNode {
    endpoint: CommittedEndpoint,
    parents: Vec<ObjectId>,
    // Committer time in seconds. It only orders the merge-base walk.
    date: i64,
}

#[derive(Default)]
struct Walk {
    marks: BTreeMap<ObjectId, u8>,
    // Newest committer date first, then object ID.
    queue: BTreeSet<(Reverse<i64>, ObjectId)>,
    // Queued commits that are not common.
    uncommon: BTreeSet<ObjectId>,
    // Common commits that are not below.
    candidates: BTreeSet<ObjectId>,
}

struct Resolution<'a> {
    reader: &'a RepositoryReader,
    cancelled: &'a AtomicBool,
    budget: ReadBudget,
    parents_remaining: usize,
    packed: BTreeMap<Vec<u8>, ObjectId>,
    refs: BTreeMap<Vec<u8>, Option<RefValue>>,
    commits: BTreeMap<ObjectId, CommitNode>,
}

impl<'a> Resolution<'a> {
    fn new(
        reader: &'a RepositoryReader,
        cancelled: &'a AtomicBool,
        mut budget: ReadBudget,
        parents_remaining: usize,
    ) -> Result<Self, ReaderError> {
        let packed = reader.validate_metadata(&mut budget, cancelled)?;
        Ok(Self {
            reader,
            cancelled,
            budget,
            parents_remaining,
            packed,
            refs: BTreeMap::new(),
            commits: BTreeMap::new(),
        })
    }

    fn compare(
        &mut self,
        base: &[u8],
        target: &[u8],
        mode: ComparisonMode,
    ) -> Result<CommittedComparison, ReaderError> {
        if mode == ComparisonMode::MergeBase {
            for directory in [
                self.reader.layout.common_dir(),
                self.reader.layout.git_dir(),
            ] {
                for name in ["shallow", "info/grafts"] {
                    self.budget.check(self.cancelled)?;
                    if directory.entry_exists(Path::new(name))? {
                        return Err(ReaderError::UnsupportedHistory);
                    }
                }
            }
        }
        let requested_base = self.resolve(base)?;
        let target = self.resolve(target)?;
        let effective_base = match mode {
            ComparisonMode::Direct => requested_base,
            ComparisonMode::MergeBase => self.merge_base(requested_base.commit, target.commit)?,
        };
        self.budget.check(self.cancelled)?;
        Ok(CommittedComparison {
            mode,
            requested_base,
            target,
            effective_base,
        })
    }

    fn read_ref(&mut self, name: &[u8]) -> Result<Option<RefValue>, ReaderError> {
        self.budget.check(self.cancelled)?;
        if let Some(value) = self.refs.get(name) {
            return Ok(value.clone());
        }
        let directory = if name == b"HEAD" {
            self.reader.layout.git_dir()
        } else {
            validate_qualified(name)?;
            self.reader.layout.common_dir()
        };
        let path = Path::new(OsStr::from_bytes(name));
        let value = match self
            .budget
            .read(directory, path, NAME_LIMIT + 7, self.cancelled)?
        {
            Some(bytes) => Some(parse_ref(&bytes)?),
            None if name != b"HEAD" => self.packed.get(name).copied().map(RefValue::Direct),
            None => None,
        };
        self.refs.insert(name.to_vec(), value.clone());
        Ok(value)
    }

    fn revision_id(&mut self, revision: &[u8]) -> Result<ObjectId, ReaderError> {
        validate_size(revision)?;
        if revision.len() == 40 && revision.iter().all(u8::is_ascii_hexdigit) {
            return ObjectId::from_hex(revision).map_err(|_| ReaderError::InvalidRevision);
        }
        if matches!(revision, b"INDEX" | b"WORK" | b"@") {
            return Err(ReaderError::InvalidRevision);
        }
        let mut name = if revision == b"HEAD" || revision.starts_with(b"refs/") {
            revision.to_vec()
        } else {
            let mut found = None;
            for prefix in NAMESPACES {
                let full = [prefix, revision].concat();
                validate_qualified(&full)?;
                if self.read_ref(&full)?.is_some() {
                    if found.is_some() {
                        return Err(ReaderError::AmbiguousRevision);
                    }
                    found = Some(full);
                }
            }
            // A hexadecimal short name may be an exact ref. Never search objects
            // by prefix, and reject unmatched abbreviated hashes explicitly.
            found.ok_or_else(|| {
                if revision.len() >= 4 && revision.iter().all(u8::is_ascii_hexdigit) {
                    ReaderError::InvalidRevision
                } else {
                    ReaderError::MissingRevision
                }
            })?
        };
        let mut visited = BTreeSet::new();
        for depth in 0..=CHAIN_LIMIT {
            self.budget.check(self.cancelled)?;
            if !visited.insert(name.clone()) {
                return Err(ReaderError::InvalidRevision);
            }
            match self.read_ref(&name)?.ok_or(ReaderError::MissingRevision)? {
                RefValue::Direct(id) => return Ok(id),
                RefValue::Symbolic(target) if depth < CHAIN_LIMIT => name = target,
                RefValue::Symbolic(_) => return Err(ReaderError::LimitExceeded),
            }
        }
        unreachable!("bounded symbolic chain returns in the loop")
    }

    fn resolve(&mut self, revision: &[u8]) -> Result<CommittedEndpoint, ReaderError> {
        let mut id = self.revision_id(revision)?;
        let mut expected = None;
        let mut visited = BTreeSet::new();
        for depth in 0..=CHAIN_LIMIT {
            self.budget.check(self.cancelled)?;
            if !visited.insert(id) {
                return Err(ReaderError::InvalidObject);
            }
            if let Some(node) = self.commits.get(&id) {
                if expected.is_some_and(|kind| kind != Kind::Commit) {
                    return Err(ReaderError::InvalidObject);
                }
                return Ok(node.endpoint);
            }
            let object = self
                .reader
                .read_object_budgeted(id, self.cancelled, &mut self.budget)?;
            if expected.is_some_and(|kind| kind != object.kind()) {
                return Err(ReaderError::InvalidObject);
            }
            match object.kind() {
                Kind::Commit => return self.capture_commit(&object),
                Kind::Tag if depth < CHAIN_LIMIT => {
                    let tag = TagRef::from_bytes(object.data(), HashKind::Sha1)
                        .map_err(|_| ReaderError::InvalidObject)?;
                    id = tag.target();
                    expected = Some(tag.target_kind);
                }
                Kind::Tag => return Err(ReaderError::LimitExceeded),
                _ => return Err(ReaderError::NonCommitRevision),
            }
        }
        unreachable!("bounded tag chain returns in the loop")
    }

    fn capture_commit(&mut self, object: &GitObject) -> Result<CommittedEndpoint, ReaderError> {
        if object.kind() != Kind::Commit {
            return Err(ReaderError::InvalidObject);
        }
        let commit = CommitRef::from_bytes(object.data(), HashKind::Sha1)
            .map_err(|_| ReaderError::InvalidObject)?;
        // Reserved headers appearing later would make the graph interpretation ambiguous.
        if commit.extra_headers.iter().any(|(name, _)| {
            let name: &[u8] = name.as_ref();
            matches!(name, b"tree" | b"parent" | b"author" | b"committer")
        }) {
            return Err(ReaderError::InvalidObject);
        }
        ReadBudget::charge(&mut self.parents_remaining, commit.parents.len())?;
        let endpoint = CommittedEndpoint {
            commit: object.id(),
            tree: commit.tree(),
        };
        self.budget.check(self.cancelled)?;
        let parents = commit.parents().collect();
        // Repository content controls dates, so an unreadable one is no error.
        // It sorts as the oldest.
        let date = commit
            .committer()
            .ok()
            .and_then(|committer| committer.time().ok())
            .map_or(i64::MIN, |time| time.seconds);
        let node = CommitNode {
            endpoint,
            parents,
            date,
        };
        self.commits.insert(endpoint.commit, node);
        self.budget.check(self.cancelled)?;
        Ok(endpoint)
    }

    fn commit(&mut self, id: ObjectId) -> Result<&CommitNode, ReaderError> {
        if !self.commits.contains_key(&id) {
            let object = self
                .reader
                .read_object_budgeted(id, self.cancelled, &mut self.budget)?;
            self.capture_commit(&object)?;
        }
        self.commits.get(&id).ok_or(ReaderError::InvalidObject)
    }

    /// Add marks to a commit, reading it if needed, and queue it if it gained any.
    fn mark(&mut self, walk: &mut Walk, id: ObjectId, added: u8) -> Result<(), ReaderError> {
        self.budget.check(self.cancelled)?;
        let date = self.commit(id)?.date;
        let marks = walk.marks.entry(id).or_default();
        if *marks | added == *marks {
            return Ok(());
        }
        *marks |= added;
        // A commit expanded before is queued again to pass the new marks on.
        walk.queue.insert((Reverse(date), id));
        if *marks & COMMON != COMMON {
            walk.uncommon.insert(id);
            return Ok(());
        }
        walk.uncommon.remove(&id);
        if *marks & BELOW == 0 {
            walk.candidates.insert(id);
        } else {
            walk.candidates.remove(&id);
        }
        Ok(())
    }

    // Walk back from both commits, newest first. Marks are only ever added, so
    // the walk ends.
    fn merge_base(
        &mut self,
        left: ObjectId,
        right: ObjectId,
    ) -> Result<CommittedEndpoint, ReaderError> {
        let mut walk = Walk::default();
        self.mark(&mut walk, left, FROM_BASE)?;
        self.mark(&mut walk, right, FROM_TARGET)?;
        // Once every queued commit is common, any reachability not yet recorded
        // passes through one of them, so it only concerns commits below a common
        // ancestor. The candidates then include every best base, and a single
        // one is the answer whatever the dates were. With several, only the rest
        // of the walk shows whether one is below another. Parents are read on
        // expansion, so stopping leaves older history unread.
        while !walk.uncommon.is_empty() || walk.candidates.len() > 1 {
            let Some((_, id)) = walk.queue.pop_first() else {
                break;
            };
            walk.uncommon.remove(&id);
            let mut marks = *walk.marks.entry(id).or_default();
            if marks & COMMON == COMMON {
                marks |= BELOW;
            }
            for parent in self.commit(id)?.parents.clone() {
                self.mark(&mut walk, parent, marks)?;
            }
        }
        match walk.candidates.len() {
            0 => Err(ReaderError::NoMergeBase),
            1 => Ok(self
                .commit(*walk.candidates.first().ok_or(ReaderError::NoMergeBase)?)?
                .endpoint),
            _ => Err(ReaderError::MultipleMergeBases),
        }
    }
}

pub(super) fn validate_size(name: &[u8]) -> Result<(), ReaderError> {
    if name.is_empty()
        || name.len() > NAME_LIMIT
        || name.split(|&byte| byte == b'/').count() > COMPONENT_LIMIT
    {
        return Err(ReaderError::InvalidRevision);
    }
    Ok(())
}

fn validate_qualified(name: &[u8]) -> Result<(), ReaderError> {
    validate_size(name)?;
    if !NAMESPACES.iter().any(|prefix| name.starts_with(prefix)) {
        return Err(ReaderError::InvalidRevision);
    }
    gix_ref::FullName::try_from(name.as_bstr()).map_err(|_| ReaderError::InvalidRevision)?;
    Ok(())
}

fn parse_ref(bytes: &[u8]) -> Result<RefValue, ReaderError> {
    let line = bytes
        .strip_suffix(b"\r\n")
        .or_else(|| bytes.strip_suffix(b"\n"))
        .unwrap_or(bytes);
    if let Some(target) = line.strip_prefix(b"ref: ") {
        validate_qualified(target)?;
        Ok(RefValue::Symbolic(target.to_vec()))
    } else if line.len() == 40 {
        ObjectId::from_hex(line)
            .map(RefValue::Direct)
            .map_err(|_| ReaderError::InvalidRevision)
    } else {
        Err(ReaderError::InvalidRevision)
    }
}

#[cfg(test)]
mod tests;
