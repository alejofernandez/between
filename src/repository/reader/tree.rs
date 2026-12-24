//! List verified tree entries without interpreting logical paths.
use super::*;
use content::Identity;
use gix_object::{TreeRefIter, tree::name_order};

const MAX_DEPTH: usize = 64;
const MAX_COMPONENT: usize = 255;
const MAX_PATH: usize = 4096;

pub struct CommittedSnapshot {
    comparison: CommittedComparison,
    pub(super) base: Vec<CapturedEntry>,
    pub(super) target: Vec<CapturedEntry>,
}

impl CommittedSnapshot {
    pub fn comparison(&self) -> CommittedComparison {
        self.comparison
    }

    /// Differing entries of the effective base tree, sorted by raw logical path.
    pub fn base(&self) -> &[CapturedEntry] {
        &self.base
    }

    /// Differing entries of the target tree, sorted by raw logical path.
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
    /// Stored content bytes, counted once per distinct object.
    pub(super) content_bytes: usize,
    /// Files listed on one side, including unchanged ones.
    pub(super) side_files: usize,
    active_tree_bytes: usize,
}

impl TreeBudget {
    pub(super) fn new() -> Self {
        Self {
            entries: 131_072,
            path_bytes: 16 * 1024 * 1024,
            content_bytes: 64 * 1024 * 1024,
            side_files: MAX_SIDE_FILES,
            active_tree_bytes: 16 * 1024 * 1024,
        }
    }

    pub(super) fn path(
        &mut self,
        prefix: &[u8],
        name: &[u8],
        depth: usize,
    ) -> Result<Vec<u8>, ReaderError> {
        let length = self.child_path(prefix, name, depth)?;
        let mut path = Vec::with_capacity(length);
        path.extend_from_slice(prefix);
        if !prefix.is_empty() {
            path.push(b'/');
        }
        path.extend_from_slice(name);
        Ok(path)
    }

    /// Validate and charge one entry below `prefix`, returning its path length.
    fn child_path(
        &mut self,
        prefix: &[u8],
        name: &[u8],
        depth: usize,
    ) -> Result<usize, ReaderError> {
        validate_component(name, ReaderError::InvalidObject)?;
        let length = prefix.len() + usize::from(!prefix.is_empty()) + name.len();
        self.charge_path(length, depth)?;
        Ok(length)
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

/// List every file of one tree, sorted by raw logical path.
pub(super) fn list(
    reader: &RepositoryReader,
    id: ObjectId,
    cancelled: &AtomicBool,
    read_budget: &mut ReadBudget,
    tree_budget: &mut TreeBudget,
) -> Result<Vec<Identity>, ReaderError> {
    let trees = [Some(id), None];
    let [files, _] = Walk::run(reader, trees, cancelled, read_budget, tree_budget)?;
    Ok(files)
}

/// Walk both pinned trees together and capture only what differs.
pub(super) fn capture(
    reader: &RepositoryReader,
    comparison: CommittedComparison,
    cancelled: &AtomicBool,
    read_budget: &mut ReadBudget,
    tree_budget: &mut TreeBudget,
) -> Result<CommittedSnapshot, ReaderError> {
    let trees = [
        Some(comparison.effective_base.tree),
        Some(comparison.target.tree),
    ];
    let [base, target] = Walk::run(reader, trees, cancelled, read_budget, tree_budget)?;
    let store = content::ContentStore::new(tree_budget.content_bytes, None);
    let (base, target) = content::load(reader, base, target, store, cancelled, read_budget)?;
    Ok(CommittedSnapshot {
        comparison,
        base,
        target,
    })
}

/// One tree entry. A directory has no leaf kind.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Child<'a> {
    name: &'a [u8],
    kind: Option<CapturedEntryKind>,
    id: ObjectId,
}

#[derive(Default)]
struct Side {
    ancestors: Vec<ObjectId>,
    /// Files seen in the trees that were read, including unchanged ones.
    seen: usize,
    files: Vec<Identity>,
}

/// Walks one or two trees in step. The same path may be a directory on one side
/// and a file on the other, so each side keeps its own ancestry.
struct Walk<'a> {
    reader: &'a RepositoryReader,
    cancelled: &'a AtomicBool,
    read_budget: &'a mut ReadBudget,
    tree_budget: &'a mut TreeBudget,
    sides: [Side; 2],
}

impl<'a> Walk<'a> {
    fn run(
        reader: &'a RepositoryReader,
        trees: [Option<ObjectId>; 2],
        cancelled: &'a AtomicBool,
        read_budget: &'a mut ReadBudget,
        tree_budget: &'a mut TreeBudget,
    ) -> Result<[Vec<Identity>; 2], ReaderError> {
        if trees.iter().flatten().any(|id| id.is_null()) {
            return Err(ReaderError::InvalidObject);
        }
        let mut walk = Self {
            reader,
            cancelled,
            read_budget,
            tree_budget,
            sides: Default::default(),
        };
        walk.visit(trees, b"", 1)?;
        let mut files = walk.sides.map(|side| side.files);
        for side in &mut files {
            walk.read_budget.check(cancelled)?;
            side.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        }
        walk.read_budget.check(cancelled)?;
        Ok(files)
    }

    /// Visit the trees at one path. `depth` is the depth of their entries.
    fn visit(
        &mut self,
        trees: [Option<ObjectId>; 2],
        prefix: &[u8],
        depth: usize,
    ) -> Result<(), ReaderError> {
        // Equal IDs at the same path hold the same files, so neither is read.
        if trees[0] == trees[1] {
            return Ok(());
        }
        let objects = [self.open(0, trees[0])?, self.open(1, trees[1])?];
        let [base, target] = &objects;
        let children = [
            self.children(0, base.as_ref(), prefix, depth)?,
            self.children(1, target.as_ref(), prefix, depth)?,
        ];
        let [mut base, mut target] = children.each_ref().map(|c| c.iter().copied().peekable());
        loop {
            self.read_budget.check(self.cancelled)?;
            // Both lists are sorted by name alone, so a file and a directory
            // with the same name meet here.
            let name = match (base.peek(), target.peek()) {
                (Some(a), Some(b)) => a.name.min(b.name),
                (Some(only), None) | (None, Some(only)) => only.name,
                (None, None) => break,
            };
            let pair = [
                base.next_if(|child| child.name == name),
                target.next_if(|child| child.name == name),
            ];
            if pair[0] == pair[1] {
                continue;
            }
            let mut path = Vec::with_capacity(prefix.len() + 1 + name.len());
            path.extend_from_slice(prefix);
            if !prefix.is_empty() {
                path.push(b'/');
            }
            path.extend_from_slice(name);
            let mut trees = [None; 2];
            for (side, child) in pair.into_iter().enumerate() {
                match child {
                    Some(Child { kind: None, id, .. }) => trees[side] = Some(id),
                    Some(Child {
                        kind: Some(kind),
                        id,
                        ..
                    }) => self.sides[side].files.push(Identity {
                        path: path.clone(),
                        id,
                        kind,
                    }),
                    None => (),
                }
            }
            self.visit(trees, &path, depth + 1)?;
        }
        for (side, object) in objects.iter().enumerate() {
            if let Some(object) = object {
                self.sides[side].ancestors.pop();
                self.tree_budget.active_tree_bytes += object.data().len();
            }
        }
        Ok(())
    }

    fn open(
        &mut self,
        side: usize,
        id: Option<ObjectId>,
    ) -> Result<Option<GitObject>, ReaderError> {
        let Some(id) = id else { return Ok(None) };
        self.read_budget.check(self.cancelled)?;
        if self.sides[side].ancestors.contains(&id) {
            return Err(ReaderError::InvalidObject);
        }
        let object = self
            .reader
            .read_object_budgeted(id, self.cancelled, self.read_budget)?;
        if object.kind() != Kind::Tree {
            return Err(ReaderError::InvalidObject);
        }
        ReadBudget::charge(&mut self.tree_budget.active_tree_bytes, object.data().len())?;
        self.sides[side].ancestors.push(id);
        Ok(Some(object))
    }

    /// Validate every record of a tree and return them sorted by name.
    fn children<'b>(
        &mut self,
        side: usize,
        object: Option<&'b GitObject>,
        prefix: &[u8],
        depth: usize,
    ) -> Result<Vec<Child<'b>>, ReaderError> {
        let data = object.map_or(&[][..], GitObject::data);
        let mut iter = TreeRefIter::from_bytes(data, HashKind::Sha1);
        let mut offset = 0;
        let mut children = Vec::new();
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
            self.tree_budget.child_path(prefix, name, depth)?;
            if previous.is_some_and(|(prev, prev_dir)| {
                name_order(prev, prev_dir, name, is_dir) != std::cmp::Ordering::Less
            }) || entry.oid.is_null()
            {
                return Err(ReaderError::InvalidObject);
            }
            previous = Some((name, is_dir));
            if !is_dir {
                self.sides[side].seen += 1;
                if self.sides[side].seen > self.tree_budget.side_files {
                    return Err(ReaderError::LimitExceeded);
                }
            }
            children.push(Child {
                name,
                kind,
                id: entry.oid.to_owned(),
            });
        }
        // Git orders a directory as if its name ended in a slash, so a file and a
        // directory with equal names need not be adjacent before this sort.
        children.sort_unstable_by_key(|child| child.name);
        if children.windows(2).any(|pair| pair[0].name == pair[1].name) {
            return Err(ReaderError::InvalidObject);
        }
        Ok(children)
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
