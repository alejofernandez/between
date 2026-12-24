//! Own an authorized comparison and publish complete generations of captured data.
use super::*;
use crate::diff::FileChange;

pub type SnapshotEndpoint = WorkComparisonEndpoint;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotComparison {
    pub mode: ComparisonMode,
    pub requested_base: SnapshotEndpoint,
    pub effective_base: SnapshotEndpoint,
    pub target: SnapshotEndpoint,
}

impl SnapshotComparison {
    fn direct(base: SnapshotEndpoint, target: SnapshotEndpoint) -> Self {
        Self {
            mode: ComparisonMode::Direct,
            requested_base: base,
            effective_base: base,
            target,
        }
    }

    fn includes(&self, endpoint: SnapshotEndpoint) -> bool {
        self.effective_base == endpoint || self.target == endpoint
    }
}

impl From<IndexComparisonEndpoint> for SnapshotEndpoint {
    fn from(endpoint: IndexComparisonEndpoint) -> Self {
        match endpoint {
            IndexComparisonEndpoint::Committed(endpoint) => Self::Committed(endpoint),
            IndexComparisonEndpoint::Index => Self::Index,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SnapshotSide {
    Base,
    Target,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SnapshotError {
    Read(ReaderError),
    StaleGeneration,
    MissingEntry,
    /// The entry differs, but the comparison holds no content for it.
    ContentNotCaptured,
    CommittedOnly,
    GenerationOverflow,
}

impl From<ReaderError> for SnapshotError {
    fn from(error: ReaderError) -> Self {
        Self::Read(error)
    }
}

impl std::fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read(error) => error.fmt(f),
            Self::StaleGeneration => {
                f.write_str("comparison snapshot generation is no longer current")
            }
            Self::MissingEntry => f.write_str("entry is absent from the comparison snapshot"),
            Self::ContentNotCaptured => f.write_str("entry content was not captured"),
            Self::CommittedOnly => f.write_str("committed comparisons cannot be refreshed"),
            Self::GenerationOverflow => f.write_str("comparison snapshot generation limit reached"),
        }
    }
}
impl std::error::Error for SnapshotError {}

/// Why omitted content could not be loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    Limit,
    /// The working file differs from the snapshot or cannot be opened safely.
    Changed,
    /// A Git object is missing, malformed or does not match its ID.
    Unreadable,
    Cancelled,
}

/// The current immutable data, borrowed from its owner by consumers. Each side
/// holds only entries that differ from the other one.
pub struct ComparisonSnapshot {
    comparison: SnapshotComparison,
    generation: u64,
    base: Vec<CapturedEntry>,
    target: Vec<CapturedEntry>,
}

impl std::fmt::Debug for ComparisonSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ComparisonSnapshot")
            .field("comparison", &self.comparison)
            .field("generation", &self.generation)
            .field("base_entries", &self.base.len())
            .field("target_entries", &self.target.len())
            .finish()
    }
}

impl ComparisonSnapshot {
    pub fn comparison(&self) -> SnapshotComparison {
        self.comparison
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn base(&self) -> &[CapturedEntry] {
        &self.base
    }

    pub fn target(&self) -> &[CapturedEntry] {
        &self.target
    }

    /// Search captured logical paths only, without interpreting the supplied bytes.
    pub fn entry(&self, side: SnapshotSide, path: &[u8]) -> Result<&CapturedEntry, SnapshotError> {
        let entries = match side {
            SnapshotSide::Base => &self.base,
            SnapshotSide::Target => &self.target,
        };
        let position = entries
            .binary_search_by(|entry| entry.path().cmp(path))
            .map_err(|_| SnapshotError::MissingEntry)?;
        Ok(&entries[position])
    }
}

/// Owns the initial comparison authority for its lifetime. Generation numbers are
/// local consistency markers. The caller must enforce session authorization separately.
pub struct SnapshotOwner {
    reader: RepositoryReader,
    snapshot: ComparisonSnapshot,
    /// Every file of the pinned commit compared with a mutable side. A refresh
    /// needs it to notice files that did not differ before.
    pinned: Option<Vec<content::Identity>>,
}

impl std::fmt::Debug for SnapshotOwner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SnapshotOwner")
            .field("snapshot", &self.snapshot)
            .finish()
    }
}

impl SnapshotOwner {
    pub fn new(
        reader: RepositoryReader,
        base: &[u8],
        target: &[u8],
        mode: Option<ComparisonMode>,
        cancelled: &AtomicBool,
    ) -> Result<Self, ReaderError> {
        let (budget, entries) = (ReadBudget::comparison(), tree::TreeBudget::new());
        Self::new_budgeted(reader, base, target, mode, cancelled, budget, entries)
    }

    fn new_budgeted(
        reader: RepositoryReader,
        base: &[u8],
        target: &[u8],
        mode: Option<ComparisonMode>,
        cancelled: &AtomicBool,
        budget: ReadBudget,
        entries: tree::TreeBudget,
    ) -> Result<Self, ReaderError> {
        let deadline = budget.deadline;
        let (comparison, base, target, pinned) = if base == b"WORK" || target == b"WORK" {
            let capture =
                reader.capture_work_budgeted(base, target, mode, cancelled, budget, entries)?;
            (
                SnapshotComparison::direct(capture.base_endpoint(), capture.target_endpoint()),
                capture.base,
                capture.target,
                capture.pinned,
            )
        } else if base == b"INDEX" || target == b"INDEX" {
            let capture =
                reader.capture_index_budgeted(base, target, mode, cancelled, budget, entries)?;
            (
                SnapshotComparison::direct(
                    capture.base_endpoint().into(),
                    capture.target_endpoint().into(),
                ),
                capture.base,
                capture.target,
                Some(capture.pinned),
            )
        } else {
            let capture =
                reader.capture_budgeted(base, target, mode, cancelled, budget, entries)?;
            let comparison = capture.comparison();
            (
                SnapshotComparison {
                    mode: comparison.mode,
                    requested_base: SnapshotEndpoint::Committed(comparison.requested_base),
                    effective_base: SnapshotEndpoint::Committed(comparison.effective_base),
                    target: SnapshotEndpoint::Committed(comparison.target),
                },
                capture.base,
                capture.target,
                None,
            )
        };
        check_capture(deadline, cancelled)?;
        Ok(Self {
            reader,
            snapshot: ComparisonSnapshot {
                comparison,
                generation: 1,
                base,
                target,
            },
            pinned,
        })
    }

    pub fn current(&self) -> &ComparisonSnapshot {
        &self.snapshot
    }

    pub fn snapshot(&self, generation: u64) -> Result<&ComparisonSnapshot, SnapshotError> {
        if generation != self.snapshot.generation {
            return Err(SnapshotError::StaleGeneration);
        }
        Ok(&self.snapshot)
    }

    pub fn entry(
        &self,
        generation: u64,
        side: SnapshotSide,
        path: &[u8],
    ) -> Result<&CapturedEntry, SnapshotError> {
        self.snapshot(generation)?.entry(side, path)
    }

    /// Load what the snapshot omitted for one change of its own manifest. The
    /// result holds content for every side and is never added to the snapshot.
    pub(crate) fn load(
        &self,
        change: &FileChange<'_>,
        cancelled: &AtomicBool,
    ) -> Result<[Option<CapturedEntry>; 2], LoadError> {
        let mut budget = ReadBudget::load();
        let mut side = |entry: Option<&CapturedEntry>, endpoint| {
            let Some(entry) = entry else { return Ok(None) };
            let mut entry = entry.clone();
            if entry.shared_bytes().is_none() {
                let bytes = self.load_side(&entry, endpoint, cancelled, &mut budget)?;
                entry.set_bytes(bytes.into());
            }
            Ok(Some(entry))
        };
        let comparison = self.snapshot.comparison;
        Ok([
            side(change.base(), comparison.effective_base)?,
            side(change.target(), comparison.target)?,
        ])
    }

    fn load_side(
        &self,
        entry: &CapturedEntry,
        endpoint: SnapshotEndpoint,
        cancelled: &AtomicBool,
        budget: &mut ReadBudget,
    ) -> Result<Vec<u8>, LoadError> {
        if endpoint == SnapshotEndpoint::Work {
            return work::read(&self.reader, entry, cancelled, budget).map_err(
                |error| match error {
                    ReaderError::Cancelled => LoadError::Cancelled,
                    ReaderError::DeadlineExceeded => LoadError::Limit,
                    _ => LoadError::Changed,
                },
            );
        }
        match self
            .reader
            .locate(entry.id(), OBJECT_LIMIT, cancelled, budget)
        {
            Ok(Located::Object(object)) if object.kind() == Kind::Blob => Ok(object.data),
            Ok(Located::TooLarge {
                kind: Kind::Blob, ..
            })
            | Err(ReaderError::LimitExceeded | ReaderError::DeadlineExceeded) => {
                Err(LoadError::Limit)
            }
            Err(ReaderError::Cancelled) => Err(LoadError::Cancelled),
            _ => Err(LoadError::Unreadable),
        }
    }

    /// Retake only the originally authorized mutable sides. An exclusive borrow
    /// prevents consumers from observing an incomplete update.
    pub fn refresh(
        &mut self,
        expected_generation: u64,
        cancelled: &AtomicBool,
    ) -> Result<u64, SnapshotError> {
        self.refresh_budgeted(
            expected_generation,
            cancelled,
            ReadBudget::comparison(),
            tree::TreeBudget::new(),
        )
    }

    fn refresh_budgeted(
        &mut self,
        expected_generation: u64,
        cancelled: &AtomicBool,
        mut budget: ReadBudget,
        mut entries: tree::TreeBudget,
    ) -> Result<u64, SnapshotError> {
        self.snapshot(expected_generation)?;
        let comparison = self.snapshot.comparison;
        let includes_work = comparison.includes(SnapshotEndpoint::Work);
        let includes_index = comparison.includes(SnapshotEndpoint::Index);
        if !includes_work && !includes_index {
            return Err(SnapshotError::CommittedOnly);
        }
        let next_generation = expected_generation
            .checked_add(1)
            .ok_or(SnapshotError::GenerationOverflow)?;
        budget.check(cancelled)?;

        // The listing of a pinned commit counts against the candidate's caps
        // without reading any tree object again.
        if let Some(pinned) = &self.pinned {
            ReadBudget::charge(&mut entries.entries, pinned.len())?;
            for entry in pinned {
                budget.check(cancelled)?;
                ReadBudget::charge(&mut entries.path_bytes, entry.path.len())?;
            }
        }
        self.reader.validate_metadata(&mut budget, cancelled)?;
        let local_is_base = if includes_work {
            comparison.effective_base == SnapshotEndpoint::Work
        } else {
            comparison.effective_base == SnapshotEndpoint::Index
        };
        let (base, target) = content::LocalCapture {
            pinned: self.pinned.as_deref(),
            work: includes_work,
            local_is_base,
            previous: Some(&self.snapshot),
        }
        .capture(&self.reader, cancelled, &mut budget, &mut entries)?;
        budget.check(cancelled)?;

        // Both candidate sides have completed. No fallible operation follows.
        self.snapshot.base = base;
        self.snapshot.target = target;
        self.snapshot.generation = next_generation;
        Ok(next_generation)
    }
}

#[cfg(test)]
mod tests;
