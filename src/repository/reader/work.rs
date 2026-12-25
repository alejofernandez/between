//! Bounded working-copy capture using only authorized repository descriptors.
use super::*;
use crate::repository::unix::{read_personal_ignore, same_stamp};
use gix_ignore::glob::{Pattern, pattern::Case, wildmatch::Mode as MatchMode};
use gix_object::bstr::ByteSlice;
use rustix::fs::{FileType, Stat};
use std::{collections::BTreeSet, ffi::OsStr, os::unix::ffi::OsStrExt};

const IGNORE_FILE_LIMIT: usize = 64 * 1024;
const IGNORE_TOTAL_LIMIT: usize = 1024 * 1024;
const PATTERN_LIMIT: usize = 4096;
const MATCH_LIMIT: usize = 2 * 1024 * 1024;
const MATCH_TOTAL_LIMIT: usize = 256 * 1024 * 1024;
const LINK_LIMIT: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WorkComparisonEndpoint {
    Committed(CommittedEndpoint),
    Index,
    Work,
}
impl std::fmt::Debug for WorkComparisonEndpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Committed(_) => "Committed",
            Self::Index => "Index",
            Self::Work => "Work",
        })
    }
}

pub struct WorkComparisonSnapshot {
    base_endpoint: WorkComparisonEndpoint,
    target_endpoint: WorkComparisonEndpoint,
    pub(super) base: Vec<CapturedEntry>,
    pub(super) target: Vec<CapturedEntry>,
    /// The complete listing of a committed other side.
    pub(super) pinned: Option<Vec<content::Identity>>,
}
impl std::fmt::Debug for WorkComparisonSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkComparisonSnapshot")
            .field("base_endpoint", &self.base_endpoint)
            .field("target_endpoint", &self.target_endpoint)
            .field("base_entries", &self.base.len())
            .field("target_entries", &self.target.len())
            .finish()
    }
}
impl WorkComparisonSnapshot {
    pub fn mode(&self) -> ComparisonMode {
        ComparisonMode::Direct
    }
    pub fn base_endpoint(&self) -> WorkComparisonEndpoint {
        self.base_endpoint
    }
    pub fn target_endpoint(&self) -> WorkComparisonEndpoint {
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
    /// All working content, as if every entry had changed.
    #[cfg(test)]
    pub(super) fn capture_work(
        &self,
        cancelled: &AtomicBool,
    ) -> Result<Vec<CapturedEntry>, ReaderError> {
        let mut budget = ReadBudget::comparison();
        self.validate_metadata(&mut budget, cancelled)?;
        let mut entries = tree::TreeBudget::new();
        let bytes = index::read_index(self, cancelled, &mut budget)?;
        let plan = index::plan(bytes.as_deref(), cancelled, &budget, &mut entries)?;
        capture_all(self, &plan, cancelled, &mut budget, &mut entries)
    }

    /// Compare the working copy with a committed revision or the index.
    pub fn capture_work_comparison(
        &self,
        base: &[u8],
        target: &[u8],
        mode: Option<ComparisonMode>,
        cancelled: &AtomicBool,
    ) -> Result<WorkComparisonSnapshot, ReaderError> {
        self.capture_work_budgeted(
            base,
            target,
            mode,
            cancelled,
            ReadBudget::comparison(),
            tree::TreeBudget::new(),
        )
    }

    pub(super) fn capture_work_budgeted(
        &self,
        base: &[u8],
        target: &[u8],
        mode: Option<ComparisonMode>,
        cancelled: &AtomicBool,
        mut budget: ReadBudget,
        mut entries: tree::TreeBudget,
    ) -> Result<WorkComparisonSnapshot, ReaderError> {
        if mode == Some(ComparisonMode::MergeBase) {
            return Err(ReaderError::UnsupportedComparison);
        }
        let (other, work_is_base) = match (base, target) {
            (b"WORK", other) if other != b"WORK" => (other, true),
            (other, b"WORK") if other != b"WORK" => (other, false),
            _ => return Err(ReaderError::UnsupportedComparison),
        };
        let endpoint = if other == b"INDEX" {
            self.validate_metadata(&mut budget, cancelled)?;
            WorkComparisonEndpoint::Index
        } else {
            let (endpoint, remaining) = revision::resolve_one(self, other, cancelled, budget)?;
            budget = remaining;
            WorkComparisonEndpoint::Committed(endpoint)
        };
        // The other side is listed before the walk, which decides for each file
        // whether its bytes are worth keeping.
        let pinned = match endpoint {
            WorkComparisonEndpoint::Committed(endpoint) => Some(tree::list(
                self,
                endpoint.tree,
                cancelled,
                &mut budget,
                &mut entries,
            )?),
            _ => None,
        };
        let (base, target) = content::LocalCapture {
            pinned: pinned.as_deref(),
            work: true,
            local_is_base: work_is_base,
            previous: None,
        }
        .capture(self, cancelled, &mut budget, &mut entries)?;
        let (base_endpoint, target_endpoint) = if work_is_base {
            (WorkComparisonEndpoint::Work, endpoint)
        } else {
            (endpoint, WorkComparisonEndpoint::Work)
        };
        Ok(WorkComparisonSnapshot {
            base_endpoint,
            target_endpoint,
            base,
            target,
            pinned,
        })
    }
}

struct Settings {
    case: Case,
    filemode: bool,
}
fn settings(
    reader: &RepositoryReader,
    budget: &mut ReadBudget,
    cancelled: &AtomicBool,
) -> Result<Settings, ReaderError> {
    let mut result = Settings {
        case: Case::Sensitive,
        filemode: true,
    };
    let mut symlinks = true;
    let mut sparse = false;
    let mut version = None;
    let mut worktree_config = false;
    for (directory, path) in [
        (reader.layout.common_dir(), "config"),
        (reader.layout.git_dir(), "config.worktree"),
    ] {
        let Some(bytes) = budget.read(directory, Path::new(path), CONFIG_LIMIT, cancelled)? else {
            if path == "config" {
                return Err(ReaderError::InvalidConfig);
            }
            continue;
        };
        if path == "config.worktree" && !worktree_config {
            return Err(ReaderError::UnsupportedWorktree);
        }
        version = Some(validate_config(&bytes, version, budget, cancelled)?);
        let config = gix_config::File::from_bytes_no_includes(
            &bytes,
            gix_config::file::Metadata::api(),
            Default::default(),
        )
        .map_err(|_| ReaderError::InvalidConfig)?;
        let mut seen = BTreeSet::new();
        for section in config.sections() {
            budget.check(cancelled)?;
            if path == "config" && section.header().name().eq_ignore_ascii_case(b"extensions") {
                if let Some(value) = section.body().value_implicit("worktreeconfig") {
                    worktree_config = parse_bool(value)?;
                }
            }
            if !section.header().name().eq_ignore_ascii_case(b"core") {
                continue;
            }
            for key in section.body().value_names() {
                budget.check(cancelled)?;
                let key = key.to_ascii_lowercase();
                if key == "excludesfile" {
                    return Err(ReaderError::UnsupportedIgnore);
                }
                if !matches!(
                    key.as_str(),
                    "ignorecase" | "filemode" | "symlinks" | "sparsecheckout"
                ) {
                    continue;
                }
                if !seen.insert(key.clone()) {
                    return Err(ReaderError::InvalidConfig);
                }
                let value = parse_bool(
                    section
                        .body()
                        .value_implicit(&key)
                        .ok_or(ReaderError::InvalidConfig)?,
                )?;
                match key.as_str() {
                    "ignorecase" => result.case = if value { Case::Fold } else { Case::Sensitive },
                    "filemode" => result.filemode = value,
                    "symlinks" => symlinks = value,
                    "sparsecheckout" => sparse = value,
                    _ => unreachable!(),
                }
            }
        }
    }
    if !symlinks || sparse {
        return Err(ReaderError::UnsupportedWorktree);
    }
    Ok(result)
}

fn blob_id(data: &[u8]) -> Result<ObjectId, ReaderError> {
    gix_object::compute_hash(HashKind::Sha1, Kind::Blob, data)
        .map_err(|_| ReaderError::InvalidObject)
}

struct Rule {
    pattern: Pattern,
    stars: u32,
}
struct Rules {
    base_len: usize,
    /// From the user's own file, which has its own error.
    personal: bool,
    patterns: Vec<Rule>,
}
struct Walker<'a, 'b> {
    tracked: &'a [index::Entry<'b>],
    other: &'a [content::Identity],
    side: SnapshotSide,
    store: &'a mut content::ContentStore,
    settings: Settings,
    cancelled: &'a AtomicBool,
    budget: &'a mut ReadBudget,
    entries: &'a mut tree::TreeBudget,
    ignore_bytes: usize,
    patterns: usize,
    match_work: usize,
    rules: Vec<Rules>,
    files: Vec<content::Identity>,
}

/// List every eligible working file by the hash of its current bytes. Offer the
/// bytes to `store` only for files that `other` does not already contain.
#[allow(clippy::too_many_arguments)]
pub(super) fn list(
    reader: &RepositoryReader,
    tracked: &[index::Entry<'_>],
    other: &[content::Identity],
    side: SnapshotSide,
    store: &mut content::ContentStore,
    cancelled: &AtomicBool,
    budget: &mut ReadBudget,
    entries: &mut tree::TreeBudget,
) -> Result<Vec<content::Identity>, ReaderError> {
    if tracked.iter().any(|entry| entry.skip_worktree) {
        return Err(ReaderError::UnsupportedWorktree);
    }
    let settings = settings(reader, budget, cancelled)?;
    let exclude = budget.read(
        reader.layout.common_dir(),
        Path::new("info/exclude"),
        IGNORE_FILE_LIMIT,
        cancelled,
    )?;
    let mut walk = Walker {
        tracked,
        other,
        side,
        store,
        settings,
        cancelled,
        budget,
        entries,
        ignore_bytes: IGNORE_TOTAL_LIMIT,
        patterns: PATTERN_LIMIT,
        match_work: MATCH_TOTAL_LIMIT,
        rules: Vec::new(),
        files: Vec::new(),
    };
    // Later rules take precedence, so the user's own file comes first.
    if let Some(file) = &reader.personal_ignore {
        walk.load_personal_rules(file)?;
    }
    if let Some(exclude) = exclude {
        walk.load_rules(&exclude, 0)?;
    }
    let root = reader.layout.worktree();
    let stamp = root.work_stamp()?;
    walk.visit(root, &stamp, b"", 0, false)?;
    walk.budget.check(cancelled)?;
    walk.files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    walk.budget.check(cancelled)?;
    Ok(walk.files)
}

/// Read one listed file again from the retained worktree, one path component at
/// a time and under the checks of the capture. Only bytes with the recorded ID
/// are returned, so any other content is an error.
pub(super) fn read(
    reader: &RepositoryReader,
    entry: &CapturedEntry,
    cancelled: &AtomicBool,
    budget: &mut ReadBudget,
) -> Result<Vec<u8>, ReaderError> {
    let changed = || ReaderError::from(LayoutError::Unavailable);
    let mut names: Vec<_> = entry.path().split(|&byte| byte == b'/').collect();
    let name = OsStr::from_bytes(names.pop().ok_or_else(changed)?);
    // Every opened directory, with the stamp its parent had for it.
    let mut opened: Vec<(&OsStr, Stat, AuthorizedDirectory)> = Vec::new();
    for name in names {
        budget.check(cancelled)?;
        let name = OsStr::from_bytes(name);
        let parent = parent(reader, &opened);
        let stamp = parent.work_stat(name)?;
        let child = parent.work_child(name, &stamp)?;
        opened.push((name, stamp, child));
    }
    budget.check(cancelled)?;
    let directory = parent(reader, &opened);
    let stamp = directory.work_stat(name)?;
    // A symlink whose target equals the content of a file has the same ID.
    let limit = match (FileType::from_raw_mode(stamp.st_mode), entry.kind()) {
        (FileType::RegularFile, CapturedEntryKind::Regular | CapturedEntryKind::Executable) => {
            OBJECT_LIMIT
        }
        (FileType::Symlink, CapturedEntryKind::Symlink) => LINK_LIMIT,
        _ => return Err(changed()),
    };
    budget.check(cancelled)?;
    let data = directory.work_file(name, &stamp, limit.min(budget.files))?;
    ReadBudget::charge(&mut budget.files, data.len())?;
    budget.check(cancelled)?;
    // The path must still lead to the directories that were read, and none of
    // them may belong to another repository.
    while let Some((name, stamp, directory)) = opened.pop() {
        if directory.work_nested_marker()? {
            return Err(ReaderError::NestedRepository);
        }
        parent(reader, &opened).work_verify(name, &stamp)?;
        budget.check(cancelled)?;
    }
    if blob_id(&data)? != entry.id() {
        return Err(changed());
    }
    Ok(data)
}

fn parent<'a>(
    reader: &'a RepositoryReader,
    opened: &'a [(&OsStr, Stat, AuthorizedDirectory)],
) -> &'a AuthorizedDirectory {
    opened
        .last()
        .map_or(reader.layout.worktree(), |(_, _, directory)| directory)
}

#[cfg(test)]
fn capture_all(
    reader: &RepositoryReader,
    tracked: &[index::Entry<'_>],
    cancelled: &AtomicBool,
    budget: &mut ReadBudget,
    entries: &mut tree::TreeBudget,
) -> Result<Vec<CapturedEntry>, ReaderError> {
    let mut store = content::ContentStore::new(entries.content_bytes, None);
    let side = SnapshotSide::Target;
    let files = list(
        reader,
        tracked,
        &[],
        side,
        &mut store,
        cancelled,
        budget,
        entries,
    )?;
    content::load(reader, Vec::new(), files, store, cancelled, budget).map(|(_, work)| work)
}

impl Walker<'_, '_> {
    /// Without usable rules the ignore status of every untracked file would be
    /// unknown, so any failure stops the capture.
    fn load_personal_rules(&mut self, file: &Path) -> Result<(), ReaderError> {
        self.budget.check(self.cancelled)?;
        let data = read_personal_ignore(file, IGNORE_FILE_LIMIT)
            .map_err(|_| ReaderError::PersonalIgnore)?;
        self.budget.check(self.cancelled)?;
        let Some(data) = data else { return Ok(()) };
        ReadBudget::charge(&mut self.budget.files, data.len())?;
        self.load_rules(&data, 0).map_err(|error| match error {
            ReaderError::Cancelled | ReaderError::DeadlineExceeded => error,
            _ => ReaderError::PersonalIgnore,
        })?;
        if let Some(rules) = self.rules.last_mut() {
            rules.personal = true;
        }
        Ok(())
    }

    fn load_rules(&mut self, data: &[u8], base_len: usize) -> Result<(), ReaderError> {
        if data.contains(&0) {
            return Err(ReaderError::UnsupportedIgnore);
        }
        ReadBudget::charge(&mut self.ignore_bytes, data.len())?;
        let mut patterns = Vec::new();
        for (pattern, _, _) in gix_ignore::parse(data, false) {
            self.budget.check(self.cancelled)?;
            if pattern.text.len() > 1024 {
                return Err(ReaderError::LimitExceeded);
            }
            let stars = pattern
                .text
                .iter()
                .enumerate()
                .filter(|(index, byte)| {
                    **byte == b'*' && (*index == 0 || pattern.text[*index - 1] != b'*')
                })
                .count() as u32;
            if stars > 4 {
                return Err(ReaderError::UnsupportedIgnore);
            }
            ReadBudget::charge(&mut self.patterns, 1)?;
            patterns.push(Rule { pattern, stars });
        }
        self.rules.push(Rules {
            base_len,
            personal: false,
            patterns,
        });
        Ok(())
    }

    fn ignored(&mut self, path: &[u8], is_dir: bool) -> Result<bool, ReaderError> {
        for rules in self.rules.iter().rev() {
            let relative = &path[rules.base_len..];
            let too_complex = || match rules.personal {
                true => ReaderError::PersonalIgnore,
                false => ReaderError::LimitExceeded,
            };
            let basename = relative.iter().rposition(|&b| b == b'/').map(|i| i + 1);
            for rule in rules.patterns.iter().rev() {
                self.budget.check(self.cancelled)?;
                let text_len = if rule
                    .pattern
                    .mode
                    .contains(gix_ignore::glob::pattern::Mode::NO_SUB_DIR)
                    && !rule
                        .pattern
                        .mode
                        .contains(gix_ignore::glob::pattern::Mode::ABSOLUTE)
                {
                    relative.len() - basename.unwrap_or(0)
                } else {
                    relative.len()
                };
                let cost = (text_len + 1)
                    .checked_pow(rule.stars)
                    .and_then(|n| n.checked_mul(rule.pattern.text.len() + text_len + 1))
                    .ok_or_else(too_complex)?;
                if cost > MATCH_LIMIT {
                    return Err(too_complex());
                }
                ReadBudget::charge(&mut self.match_work, cost)?;
                let matched = rule.pattern.matches_repo_relative_path(
                    relative.as_bstr(),
                    basename,
                    Some(is_dir),
                    self.settings.case,
                    MatchMode::NO_MATCH_SLASH_LITERAL,
                );
                self.budget.check(self.cancelled)?;
                if matched {
                    return Ok(!rule.pattern.is_negative());
                }
            }
        }
        Ok(false)
    }

    /// The index records no commit for a repository added with `git add -N`,
    /// so its path counts as untracked.
    fn records(entry: &index::Entry<'_>) -> bool {
        !(entry.intent_to_add && entry.kind == CapturedEntryKind::Gitlink)
    }

    fn tracked(&self, path: &[u8]) -> Option<(CapturedEntryKind, ObjectId)> {
        self.tracked
            .binary_search_by(|entry| entry.path.cmp(path))
            .ok()
            .map(|pos| &self.tracked[pos])
            .filter(|entry| Self::records(entry))
            .map(|entry| (entry.kind, entry.id))
    }
    fn tracked_below(&self, path: &[u8]) -> bool {
        let mut prefix = path.to_vec();
        prefix.push(b'/');
        let first = self
            .tracked
            .partition_point(|entry| entry.path < prefix.as_slice());
        self.tracked[first..]
            .iter()
            .take_while(|entry| entry.path.starts_with(&prefix))
            .any(Self::records)
    }

    fn read_file(
        &mut self,
        dir: &AuthorizedDirectory,
        name: &OsStr,
        stamp: &Stat,
        limit: usize,
    ) -> Result<Vec<u8>, ReaderError> {
        self.budget.check(self.cancelled)?;
        let data = dir.work_file(name, stamp, limit.min(self.budget.files))?;
        ReadBudget::charge(&mut self.budget.files, data.len())?;
        self.budget.check(self.cancelled)?;
        Ok(data)
    }

    /// Hash a file of any size within the file budget, keeping only one chunk.
    fn hash_file(
        &mut self,
        dir: &AuthorizedDirectory,
        name: &OsStr,
        stamp: &Stat,
    ) -> Result<ObjectId, ReaderError> {
        let size = u64::try_from(stamp.st_size).map_err(|_| ReaderError::LimitExceeded)?;
        if size > self.budget.files as u64 {
            return Err(ReaderError::LimitExceeded);
        }
        let mut hash = gix_hash::hasher(HashKind::Sha1);
        hash.update(&gix_object::encode::loose_header(Kind::Blob, size));
        dir.work_chunks(name, stamp, |chunk| {
            self.budget.check(self.cancelled)?;
            ReadBudget::charge(&mut self.budget.files, chunk.len())?;
            hash.update(chunk);
            Ok::<_, ReaderError>(())
        })?;
        self.budget.check(self.cancelled)?;
        hash.try_finalize().map_err(|_| ReaderError::InvalidObject)
    }

    /// Add one file to the listing, which has the same limit as an index.
    fn push(&mut self, entry: content::Identity) -> Result<(), ReaderError> {
        if self.files.len() >= self.entries.side_files {
            return Err(ReaderError::LimitExceeded);
        }
        self.files.push(entry);
        Ok(())
    }

    fn visit(
        &mut self,
        dir: &AuthorizedDirectory,
        stamp: &Stat,
        prefix: &[u8],
        depth: usize,
        parent_ignored: bool,
    ) -> Result<(), ReaderError> {
        self.budget.check(self.cancelled)?;
        if !same_stamp(stamp, &dir.work_stamp()?) {
            return Err(LayoutError::Unavailable.into());
        }
        let mut children = Vec::new();
        let mut names = BTreeSet::new();
        let (mut head, mut objects) = (false, false);
        for item in dir.entries()? {
            self.budget.check(self.cancelled)?;
            let item = item.map_err(|_| LayoutError::Unavailable)?;
            let name = item.file_name().to_bytes();
            if matches!(name, b"." | b"..") {
                continue;
            }
            if name.eq_ignore_ascii_case(b".git") {
                ReadBudget::charge(&mut self.entries.entries, 1)?;
                ReadBudget::charge(
                    &mut self.entries.path_bytes,
                    prefix.len() + name.len() + usize::from(!prefix.is_empty()),
                )?;
                if depth != 0 {
                    return Err(ReaderError::NestedRepository);
                }
                continue;
            }
            head |= name.eq_ignore_ascii_case(b"HEAD");
            objects |= name.eq_ignore_ascii_case(b"objects");
            let path = self.entries.path(prefix, name, depth + 1)?;
            if !names.insert(path) {
                return Err(LayoutError::Unavailable.into());
            }
        }
        if depth != 0 && ((head && objects) || dir.work_nested_marker()?) {
            return Err(ReaderError::NestedRepository);
        }
        for path in names {
            let name = &path[prefix.len() + usize::from(!prefix.is_empty())..];
            if name.eq_ignore_ascii_case(b".gitignore") && name != b".gitignore" {
                return Err(ReaderError::UnsupportedIgnore);
            }
            let stat = dir.work_stat(OsStr::from_bytes(name))?;
            children.push((path, stat));
        }
        if !same_stamp(stamp, &dir.work_stamp()?) {
            return Err(LayoutError::Unavailable.into());
        }
        let previous_count = self.rules.len();
        let base_len = prefix.len() + usize::from(!prefix.is_empty());
        let mut ignore_content = None;
        let mut ignore_stamp = None;
        if !parent_ignored {
            if let Some((_, stat)) = children
                .iter()
                .find(|(path, _)| &path[base_len..] == b".gitignore")
            {
                match FileType::from_raw_mode(stat.st_mode) {
                    FileType::RegularFile => {
                        let data = self.read_file(
                            dir,
                            OsStr::new(".gitignore"),
                            stat,
                            IGNORE_FILE_LIMIT.min(self.ignore_bytes),
                        )?;
                        self.load_rules(&data, base_len)?;
                        ignore_content = Some(data);
                        ignore_stamp = Some(*stat);
                    }
                    FileType::Symlink => (),
                    _ => return Err(ReaderError::UnsupportedIgnore),
                }
            }
        }
        for (path, info) in children {
            self.budget.check(self.cancelled)?;
            if !same_stamp(stamp, &dir.work_stamp()?) {
                return Err(LayoutError::Unavailable.into());
            }
            let name = OsStr::from_bytes(&path[base_len..]);
            let kind = FileType::from_raw_mode(info.st_mode);
            let is_dir = kind == FileType::Directory;
            let tracked = self.tracked(&path);
            let ignored = parent_ignored || self.ignored(&path, is_dir)?;
            if let Some((CapturedEntryKind::Gitlink, id)) = tracked {
                if is_dir {
                    dir.work_verify(name, &info)?;
                    self.push(content::Identity {
                        path,
                        id,
                        kind: CapturedEntryKind::Gitlink,
                    })?;
                    continue;
                }
            }
            if is_dir {
                if ignored && !self.tracked_below(&path) {
                    continue;
                }
                let child = dir.work_child(name, &info)?;
                self.visit(&child, &info, &path, depth + 1, ignored)?;
                dir.work_verify(name, &info)?;
                continue;
            }
            if tracked.is_none() && ignored {
                continue;
            }
            // The identity always comes from the bytes read here. The index and
            // the file's size and times never decide whether it changed.
            let (id, data) = if name == OsStr::new(".gitignore") && ignore_content.is_some() {
                dir.work_verify(name, &info)?;
                let data = ignore_content.take().expect("cached rule bytes");
                (blob_id(&data)?, Some(data))
            } else {
                let limit = match kind {
                    FileType::RegularFile => OBJECT_LIMIT,
                    FileType::Symlink => LINK_LIMIT,
                    _ => return Err(ReaderError::UnsupportedWorktree),
                };
                if kind == FileType::RegularFile && info.st_size > OBJECT_LIMIT as i64 {
                    (self.hash_file(dir, name, &info)?, None)
                } else {
                    let data = self.read_file(dir, name, &info, limit)?;
                    (blob_id(&data)?, Some(data))
                }
            };
            let entry_kind = if kind == FileType::Symlink {
                CapturedEntryKind::Symlink
            } else if !self.settings.filemode
                && tracked.is_some_and(|(kind, _)| {
                    matches!(
                        kind,
                        CapturedEntryKind::Regular | CapturedEntryKind::Executable
                    )
                })
            {
                tracked.unwrap().0
            } else if info.st_mode & 0o100 != 0 {
                CapturedEntryKind::Executable
            } else {
                CapturedEntryKind::Regular
            };
            let entry = content::Identity {
                path,
                id,
                kind: entry_kind,
            };
            if !content::contains(self.other, &entry) {
                let size = data
                    .as_ref()
                    .map_or(info.st_size as u64, |d| d.len() as u64);
                self.store.offer(&entry, self.side, size, data);
            }
            self.push(entry)?;
        }
        if let Some(stamp) = ignore_stamp {
            dir.work_verify(OsStr::new(".gitignore"), &stamp)?;
        }
        self.rules.truncate(previous_count);
        if depth != 0 && dir.work_nested_marker()? {
            return Err(ReaderError::NestedRepository);
        }
        if !same_stamp(stamp, &dir.work_stamp()?) {
            return Err(LayoutError::Unavailable.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
