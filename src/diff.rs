//! Bounded comparison diffs over one borrowed immutable snapshot.
//!
//! The caller remains responsible for authorizing access to the snapshot and
//! its generation. These operations only inspect data already captured in it.
#[cfg(unix)]
use crate::repository::ComparisonSnapshot;
use crate::repository::{CapturedContent, CapturedEntry, CapturedEntryKind, MAX_SIDE_FILES};
use gix_hash::ObjectId;
use std::{
    cmp::Ordering,
    collections::BTreeMap,
    fmt,
    sync::atomic::{AtomicBool, Ordering as AtomicOrdering},
    time::{Duration, Instant},
};

mod context;
mod functions;
mod lines;
mod outline;

pub use lines::{DiffLine, Hunk, LineKind, LineRange};
pub(crate) use outline::{Change, Counts, Outline, Span};
#[cfg(test)]
pub(crate) use outline::{MAX_FUNCTIONS, MAX_NAME};

/// The most changed files that a comparison can list and open. Above it, capture
/// loads no content and the viewer receives only the total.
pub(crate) const MAX_LISTED_FILES: usize = 2000;
/// Every file on both sides can differ, and the total must still be exact.
const MAX_ENTRIES: usize = 2 * MAX_SIDE_FILES;
const MAX_PATH_BYTES: usize = 16 * 1024 * 1024;
const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
/// Content above this size is neither captured nor shown until requested.
pub(crate) const LARGE_FILE_BYTES: u64 = 512 * 1024;
/// Files that a tool generates. Only these exact names count, and nothing in a
/// repository can add to them, so its content cannot hide another file.
const LOCKFILES: [&[u8]; 25] = [
    b"package-lock.json",
    b"npm-shrinkwrap.json",
    b"yarn.lock",
    b"pnpm-lock.yaml",
    b"bun.lock",
    b"bun.lockb",
    b"deno.lock",
    b"Cargo.lock",
    b"Gemfile.lock",
    b"poetry.lock",
    b"Pipfile.lock",
    b"uv.lock",
    b"pdm.lock",
    b"pixi.lock",
    b"composer.lock",
    b"go.sum",
    b"mix.lock",
    b"pubspec.lock",
    b"Podfile.lock",
    b"Package.resolved",
    b"flake.lock",
    b"packages.lock.json",
    b"gradle.lockfile",
    b".terraform.lock.hcl",
    b"MODULE.bazel.lock",
];
const CONTEXT_LINES: usize = 3;
/// Lines on each side of one text diff.
pub(crate) const MAX_LINES: usize = 131_072;
/// Rows of one text diff: each row holds at least one line of one side.
pub(crate) const MAX_ROWS: usize = 2 * MAX_LINES;
/// Edits in one search before the next one starts from the furthest point.
const SEARCH_DISTANCE: usize = 2000;
/// Row d of a search has d+1 cells.
const MAX_TRACE_CELLS: usize = (SEARCH_DISTANCE + 1) * (SEARCH_DISTANCE + 2) / 2;
/// The largest number of counted steps for two sides of `lines`:
/// - Each search covers at least `distance` of the lines on both sides. Each of
///   its cells costs one step and at most one comparison without a match.
/// - A match advances one line on both sides. On each of the search's diagonals,
///   the matches stay within the lines that the search covers.
/// - The passes before and after the searches read each line at most 10 times.
const fn work_limit(lines: usize, distance: usize) -> usize {
    let cells = (distance + 1) * (distance + 2) / 2;
    2 * cells * (2 * lines).div_ceil(distance) + (2 * distance + 1) * lines + 20 * lines
}
/// Steps between two reads of the clock and the cancellation flag.
const CHECK_STEPS: usize = 1024;
const DEADLINE: Duration = Duration::from_secs(5);
/// The outline ends this long before the deadline of the detail, so that the
/// diff can still be sent without it.
const OUTLINE_RESERVE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLimit {
    Entries,
    PathBytes,
    InputBytes,
    InputLines,
    Work,
    TraceCells,
    OutputRows,
    Hunks,
    OutputBytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffError {
    LimitExceeded(DiffLimit),
    Cancelled,
    DeadlineExceeded,
    UnknownFile,
    InvalidSnapshot,
    InconsistentEdit,
    /// A selected side has no captured content, so no diff can be computed.
    NotCaptured,
}

impl fmt::Display for DiffError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LimitExceeded(limit) => write!(f, "diff limit exceeded: {limit:?}"),
            Self::Cancelled => f.write_str("diff cancelled"),
            Self::DeadlineExceeded => f.write_str("diff deadline exceeded"),
            Self::UnknownFile => f.write_str("unknown changed file"),
            Self::InvalidSnapshot => f.write_str("invalid comparison snapshot entry"),
            Self::InconsistentEdit => f.write_str("inconsistent line edit"),
            Self::NotCaptured => f.write_str("file content was not captured"),
        }
    }
}

impl std::error::Error for DiffError {}

#[derive(Clone, Copy)]
struct Limits {
    entries: usize,
    path_bytes: usize,
    file_bytes: usize,
    /// For each side.
    input_lines: usize,
    work: usize,
    search_distance: usize,
    /// For one search. The next one uses the same memory.
    trace_cells: usize,
    output_rows: usize,
    hunks: usize,
    output_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            entries: MAX_ENTRIES,
            path_bytes: MAX_PATH_BYTES,
            file_bytes: MAX_FILE_BYTES,
            input_lines: MAX_LINES,
            work: work_limit(MAX_LINES, SEARCH_DISTANCE),
            search_distance: SEARCH_DISTANCE,
            trace_cells: MAX_TRACE_CELLS,
            output_rows: MAX_ROWS,
            // More unchanged lines than the context of both hunks separate them.
            hunks: MAX_LINES / (2 * CONTEXT_LINES + 1) + 1,
            output_bytes: 2 * MAX_FILE_BYTES,
        }
    }
}

struct Budget<'a> {
    remaining: Limits,
    /// Steps since the last read of the clock.
    unchecked: usize,
    deadline: Instant,
    cancelled: &'a AtomicBool,
}

impl<'a> Budget<'a> {
    fn new(cancelled: &'a AtomicBool) -> Self {
        Self {
            remaining: Limits::default(),
            unchecked: 0,
            deadline: Instant::now() + DEADLINE,
            cancelled,
        }
    }

    fn check(&self) -> Result<(), DiffError> {
        if self.cancelled.load(AtomicOrdering::Relaxed) {
            return Err(DiffError::Cancelled);
        }
        if Instant::now() >= self.deadline {
            return Err(DiffError::DeadlineExceeded);
        }
        Ok(())
    }

    fn step(&mut self) -> Result<(), DiffError> {
        self.steps(1)
    }

    fn steps(&mut self, count: usize) -> Result<(), DiffError> {
        self.unchecked += count;
        if self.unchecked >= CHECK_STEPS {
            self.unchecked = 0;
            self.check()?;
        }
        charge(&mut self.remaining.work, count, DiffLimit::Work)
    }
}

fn charge(remaining: &mut usize, amount: usize, limit: DiffLimit) -> Result<(), DiffError> {
    *remaining = remaining
        .checked_sub(amount)
        .ok_or(DiffError::LimitExceeded(limit))?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileChangeKind {
    Added,
    Deleted,
    Modified,
    TypeChanged,
    Renamed,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EntryFamily {
    Regular,
    Symlink,
    Gitlink,
}

impl EntryFamily {
    fn of(entry: &CapturedEntry) -> Self {
        match entry.kind() {
            CapturedEntryKind::Regular | CapturedEntryKind::Executable => Self::Regular,
            CapturedEntryKind::Symlink => Self::Symlink,
            CapturedEntryKind::Gitlink => Self::Gitlink,
        }
    }
}

/// Whether this side is a regular file named like a lockfile. Its content is
/// never needed until the file is opened: without a change of content, an exact
/// rename, a mode change and a type change are described without it.
pub(crate) fn is_lockfile(path: &[u8], kind: CapturedEntryKind) -> bool {
    matches!(
        kind,
        CapturedEntryKind::Regular | CapturedEntryKind::Executable
    ) && path
        .rsplit(|&byte| byte == b'/')
        .next()
        .is_some_and(|name| LOCKFILES.contains(&name))
}

/// Why a file is listed without opening its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClosedReason {
    Lockfile,
    Large,
    Deferred,
}

pub struct FileChange<'a> {
    kind: FileChangeKind,
    base: Option<&'a CapturedEntry>,
    target: Option<&'a CapturedEntry>,
}

impl<'a> FileChange<'a> {
    pub fn kind(&self) -> FileChangeKind {
        self.kind
    }

    pub fn base(&self) -> Option<&'a CapturedEntry> {
        self.base
    }

    pub fn target(&self) -> Option<&'a CapturedEntry> {
        self.target
    }

    pub fn mode_changed(&self) -> bool {
        matches!((self.base, self.target), (Some(base), Some(target)) if base.kind() != target.kind())
    }

    pub fn content_changed(&self) -> bool {
        match (self.base, self.target) {
            (Some(base), Some(target)) => base.id() != target.id(),
            _ => true,
        }
    }

    fn sides(&self) -> impl Iterator<Item = &'a CapturedEntry> {
        [self.base, self.target].into_iter().flatten()
    }

    /// Why this file stays closed until requested, if its detail needs content.
    pub fn closed(&self) -> Option<ClosedReason> {
        let gitlink = |entry| EntryFamily::of(entry) == EntryFamily::Gitlink;
        if matches!(
            self.kind,
            FileChangeKind::TypeChanged | FileChangeKind::Renamed
        ) || !self.content_changed()
            || self.sides().any(gitlink)
        {
            return None;
        }
        let large =
            |entry: &CapturedEntry| entry.size().is_some_and(|size| size > LARGE_FILE_BYTES);
        if self.sides().any(|e| is_lockfile(e.path(), e.kind())) {
            Some(ClosedReason::Lockfile)
        } else if self.sides().any(large) {
            Some(ClosedReason::Large)
        } else if self.sides().any(CapturedEntry::deferred) {
            Some(ClosedReason::Deferred)
        } else {
            None
        }
    }

    /// Whether both sides are small enough to load on request.
    pub fn openable(&self) -> bool {
        self.sides().all(|entry| {
            entry
                .size()
                .is_some_and(|size| size <= MAX_FILE_BYTES as u64)
        })
    }

    /// The same change over entries that hold the content loaded on request.
    pub(crate) fn with_content<'b>(
        &self,
        base: Option<&'b CapturedEntry>,
        target: Option<&'b CapturedEntry>,
    ) -> FileChange<'b> {
        FileChange {
            kind: self.kind,
            base,
            target,
        }
    }

    /// Compute the detail within the usual limits and no later than `deadline`.
    pub(crate) fn detail_by(
        &self,
        deadline: Instant,
        cancelled: &AtomicBool,
    ) -> Result<FileDetail<'a>, DiffError> {
        let mut budget = Budget::new(cancelled);
        budget.deadline = budget.deadline.min(deadline);
        self.detail(&mut budget)
    }

    /// The same detail, and the functions that changed in a text diff if they
    /// are clear. Without them the detail is still complete.
    pub(crate) fn detail_with_outline(
        &self,
        deadline: Instant,
        cancelled: &AtomicBool,
    ) -> Result<(FileDetail<'a>, Option<Outline>), DiffError> {
        let mut budget = Budget::new(cancelled);
        budget.deadline = budget.deadline.min(deadline);
        let detail = self.detail(&mut budget)?;
        let FileDetail::Text(hunks) = &detail else {
            return Ok((detail, None));
        };
        let outline = self.outline(hunks, &mut budget)?;
        Ok((detail, outline))
    }

    fn outline(
        &self,
        hunks: &[Hunk<'_>],
        budget: &mut Budget<'_>,
    ) -> Result<Option<Outline>, DiffError> {
        let (Some(base), Some(target)) = (self.base, self.target) else {
            return Ok(None);
        };
        let language = functions::Language::of(base.path());
        let Some(language) =
            language.filter(|_| language == functions::Language::of(target.path()))
        else {
            return Ok(None);
        };
        let text = |entry| {
            body(Some(entry), budget).map(|bytes| std::str::from_utf8(bytes.unwrap_or_default()))
        };
        let (Ok(old), Ok(new)) = (text(base)?, text(target)?) else {
            return Ok(None);
        };
        if let Some(earlier) = budget.deadline.checked_sub(OUTLINE_RESERVE) {
            budget.deadline = earlier;
        }
        match outline::outline([old, new], language, hunks, budget) {
            Ok(outline) => Ok(outline),
            Err(functions::Stop::Budget(DiffError::Cancelled)) => Err(DiffError::Cancelled),
            Err(_) => Ok(None),
        }
    }

    fn detail(&self, budget: &mut Budget<'_>) -> Result<FileDetail<'a>, DiffError> {
        budget.check()?;
        if self.kind == FileChangeKind::TypeChanged {
            return Ok(FileDetail::TypeChanged);
        }
        let entry = self
            .target
            .or(self.base)
            .ok_or(DiffError::InvalidSnapshot)?;
        let family = EntryFamily::of(entry);
        // Equal identities need no content, so this result survives its absence.
        if family == EntryFamily::Regular && !self.content_changed() {
            return Ok(FileDetail::MetadataOnly);
        }
        let base = body(self.base, budget)?;
        let target = body(self.target, budget)?;
        let detail = match family {
            EntryFamily::Gitlink => FileDetail::Gitlink {
                base: self.base.map(CapturedEntry::id),
                target: self.target.map(CapturedEntry::id),
            },
            EntryFamily::Symlink => {
                for bytes in [base, target].into_iter().flatten() {
                    charge(
                        &mut budget.remaining.output_bytes,
                        bytes.len(),
                        DiffLimit::OutputBytes,
                    )?;
                }
                FileDetail::Symlink { base, target }
            }
            EntryFamily::Regular => {
                let old = base.unwrap_or_default();
                let new = target.unwrap_or_default();
                if is_text(old, budget)? && is_text(new, budget)? {
                    FileDetail::Text(lines::diff(old, new, budget)?)
                } else {
                    FileDetail::Binary {
                        base_bytes: base.map(<[u8]>::len),
                        target_bytes: target.map(<[u8]>::len),
                    }
                }
            }
        };
        budget.check()?;
        Ok(detail)
    }
}

impl fmt::Debug for FileChange<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileChange")
            .field("kind", &self.kind)
            .field("has_base", &self.base.is_some())
            .field("has_target", &self.target.is_some())
            .field("mode_changed", &self.mode_changed())
            .field("content_changed", &self.content_changed())
            .finish()
    }
}

fn body<'a>(
    entry: Option<&'a CapturedEntry>,
    budget: &Budget<'_>,
) -> Result<Option<&'a [u8]>, DiffError> {
    let Some(entry) = entry else { return Ok(None) };
    match (entry.kind(), entry.content()) {
        (CapturedEntryKind::Gitlink, CapturedContent::Gitlink) => Ok(None),
        (CapturedEntryKind::Gitlink, _) | (_, CapturedContent::Gitlink) => {
            Err(DiffError::InvalidSnapshot)
        }
        (_, CapturedContent::NotCaptured) => Err(DiffError::NotCaptured),
        (_, CapturedContent::Bytes(bytes)) if bytes.len() > budget.remaining.file_bytes => {
            Err(DiffError::LimitExceeded(DiffLimit::InputBytes))
        }
        (_, CapturedContent::Bytes(bytes)) => Ok(Some(bytes)),
    }
}

/// Content that a text diff can show.
fn looks_like_text(bytes: &[u8]) -> bool {
    !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok()
}

fn is_text(bytes: &[u8], budget: &Budget<'_>) -> Result<bool, DiffError> {
    budget.check()?;
    let text = looks_like_text(bytes);
    budget.check()?;
    Ok(text)
}

pub enum FileDetail<'a> {
    MetadataOnly,
    Binary {
        base_bytes: Option<usize>,
        target_bytes: Option<usize>,
    },
    Symlink {
        base: Option<&'a [u8]>,
        target: Option<&'a [u8]>,
    },
    Gitlink {
        base: Option<ObjectId>,
        target: Option<ObjectId>,
    },
    TypeChanged,
    Text(Vec<Hunk<'a>>),
}

impl fmt::Debug for FileDetail<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MetadataOnly => f.write_str("MetadataOnly"),
            Self::Binary {
                base_bytes,
                target_bytes,
            } => f
                .debug_struct("Binary")
                .field("base_bytes", base_bytes)
                .field("target_bytes", target_bytes)
                .finish(),
            Self::Symlink { base, target } => f
                .debug_struct("Symlink")
                .field("base_bytes", &base.map(<[u8]>::len))
                .field("target_bytes", &target.map(<[u8]>::len))
                .finish(),
            Self::Gitlink { base, target } => f
                .debug_struct("Gitlink")
                .field("has_base", &base.is_some())
                .field("has_target", &target.is_some())
                .finish(),
            Self::TypeChanged => f.write_str("TypeChanged"),
            Self::Text(hunks) => f.debug_struct("Text").field("hunks", &hunks.len()).finish(),
        }
    }
}

#[derive(Default)]
struct RenameCandidates {
    deleted: Option<usize>,
    added: Option<usize>,
    ambiguous: bool,
}

/// The manifest borrows its original snapshot for the lifetime of every change.
/// Its ordering uses target paths, falling back to base paths for deletions.
pub struct DiffManifest<'a> {
    generation: u64,
    changes: Vec<FileChange<'a>>,
}

impl fmt::Debug for DiffManifest<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DiffManifest")
            .field("generation", &self.generation)
            .field("changes", &self.changes.len())
            .finish()
    }
}

impl<'a> DiffManifest<'a> {
    #[cfg(unix)]
    pub fn new(
        snapshot: &'a ComparisonSnapshot,
        cancelled: &AtomicBool,
    ) -> Result<Self, DiffError> {
        Self::build(snapshot, &mut Budget::new(cancelled))
    }

    #[cfg(unix)]
    fn build(snapshot: &'a ComparisonSnapshot, budget: &mut Budget<'_>) -> Result<Self, DiffError> {
        Self::build_entries(
            snapshot.generation(),
            snapshot.base(),
            snapshot.target(),
            budget,
        )
    }

    pub(crate) fn from_entries(
        generation: u64,
        base: &'a [CapturedEntry],
        target: &'a [CapturedEntry],
        cancelled: &AtomicBool,
    ) -> Result<Self, DiffError> {
        Self::build_entries(generation, base, target, &mut Budget::new(cancelled))
    }

    fn build_entries(
        generation: u64,
        base: &'a [CapturedEntry],
        target: &'a [CapturedEntry],
        budget: &mut Budget<'_>,
    ) -> Result<Self, DiffError> {
        let mut changes = Vec::<Option<FileChange<'a>>>::new();
        let mut candidates = BTreeMap::<(EntryFamily, ObjectId), RenameCandidates>::new();
        let mut base = base.iter().peekable();
        let mut target = target.iter().peekable();
        while base.peek().is_some() || target.peek().is_some() {
            budget.step()?;
            let order = match (base.peek(), target.peek()) {
                (Some(base), Some(target)) => base.path().cmp(target.path()),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => break,
            };
            let old = if order != Ordering::Greater {
                base.next()
            } else {
                None
            };
            let new = if order != Ordering::Less {
                target.next()
            } else {
                None
            };
            for entry in [old, new].into_iter().flatten() {
                charge(&mut budget.remaining.entries, 1, DiffLimit::Entries)?;
                charge(
                    &mut budget.remaining.path_bytes,
                    entry.path().len(),
                    DiffLimit::PathBytes,
                )?;
            }
            let kind = match (old, new) {
                (Some(base), Some(target))
                    if base.id() == target.id() && base.kind() == target.kind() =>
                {
                    continue;
                }
                (Some(base), Some(target)) if EntryFamily::of(base) != EntryFamily::of(target) => {
                    FileChangeKind::TypeChanged
                }
                (Some(_), Some(_)) => FileChangeKind::Modified,
                (Some(_), None) => FileChangeKind::Deleted,
                (None, Some(_)) => FileChangeKind::Added,
                _ => return Err(DiffError::InvalidSnapshot),
            };
            if let Some(entry) = old
                .filter(|_| kind == FileChangeKind::Deleted)
                .or_else(|| new.filter(|_| kind == FileChangeKind::Added))
            {
                let group = candidates
                    .entry((EntryFamily::of(entry), entry.id()))
                    .or_default();
                let slot = if kind == FileChangeKind::Deleted {
                    &mut group.deleted
                } else {
                    &mut group.added
                };
                if slot.replace(changes.len()).is_some() {
                    group.ambiguous = true;
                }
            }
            changes.push(Some(FileChange {
                kind,
                base: old,
                target: new,
            }));
        }
        // A unique unmatched pair is an exact rename. Its addition position
        // already sorts by target path, so no resorting or path copying is needed.
        for group in candidates.into_values() {
            budget.step()?;
            if let (false, Some(deleted), Some(added)) =
                (group.ambiguous, group.deleted, group.added)
            {
                let old = changes[deleted].take().ok_or(DiffError::InvalidSnapshot)?;
                let new = changes[added].as_mut().ok_or(DiffError::InvalidSnapshot)?;
                new.kind = FileChangeKind::Renamed;
                new.base = old.base;
            }
        }
        let mut result = Vec::new();
        for change in changes.into_iter().flatten() {
            budget.step()?;
            result.push(change);
        }
        budget.check()?;
        Ok(Self {
            generation,
            changes: result,
        })
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn changes(&self) -> &[FileChange<'a>] {
        &self.changes
    }

    pub fn detail(
        &self,
        selection: usize,
        cancelled: &AtomicBool,
    ) -> Result<FileDetail<'a>, DiffError> {
        self.changes
            .get(selection)
            .ok_or(DiffError::UnknownFile)?
            .detail(&mut Budget::new(cancelled))
    }
}

#[cfg(all(test, unix))]
mod tests;
