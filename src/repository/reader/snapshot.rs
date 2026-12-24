//! Own an authorized comparison and publish complete generations of captured data.
use super::*;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotSide {
    Base,
    Target,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SnapshotError {
    Read(ReaderError),
    StaleGeneration,
    MissingEntry,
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
            Self::CommittedOnly => f.write_str("committed comparisons cannot be refreshed"),
            Self::GenerationOverflow => f.write_str("comparison snapshot generation limit reached"),
        }
    }
}
impl std::error::Error for SnapshotError {}

/// The current immutable data, borrowed from its owner by consumers.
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
        let budget = ReadBudget::comparison();
        let deadline = budget.deadline;
        let entries = tree::TreeBudget::new();
        let (comparison, base, target) = if base == b"WORK" || target == b"WORK" {
            let capture =
                reader.capture_work_budgeted(base, target, mode, cancelled, budget, entries)?;
            (
                SnapshotComparison::direct(capture.base_endpoint(), capture.target_endpoint()),
                capture.base,
                capture.target,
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

        // The published generation retains its verified committed bytes. Count
        // them against the candidate's caps without re-reading any tree objects.
        for (endpoint, side) in [
            (comparison.effective_base, &self.snapshot.base),
            (comparison.target, &self.snapshot.target),
        ] {
            if matches!(endpoint, SnapshotEndpoint::Committed(_)) {
                ReadBudget::charge(&mut entries.entries, side.len())?;
                for entry in side {
                    budget.check(cancelled)?;
                    ReadBudget::charge(&mut entries.path_bytes, entry.path().len())?;
                    ReadBudget::charge(
                        &mut entries.content_bytes,
                        entry.content().map_or(0, <[u8]>::len),
                    )?;
                }
            }
        }
        self.reader.validate_metadata(&mut budget, cancelled)?;
        let index_bytes = index::read_index(&self.reader, cancelled, &mut budget)?;
        let plan = index::plan(index_bytes.as_deref(), cancelled, &budget, &mut entries)?;
        budget.check(cancelled)?;
        let work = if includes_work {
            Some(work::capture(
                &self.reader,
                &plan,
                cancelled,
                &mut budget,
                &mut entries,
            )?)
        } else {
            None
        };
        let index = if includes_index {
            Some(index::materialize(
                &self.reader,
                &plan,
                cancelled,
                &mut budget,
                &mut entries,
            )?)
        } else {
            None
        };
        budget.check(cancelled)?;

        // Both candidate sides have completed. No fallible operation follows.
        if let Some(work) = work {
            if comparison.effective_base == SnapshotEndpoint::Work {
                self.snapshot.base = work;
            } else {
                self.snapshot.target = work;
            }
        }
        if let Some(index) = index {
            if comparison.effective_base == SnapshotEndpoint::Index {
                self.snapshot.base = index;
            } else {
                self.snapshot.target = index;
            }
        }
        self.snapshot.generation = next_generation;
        Ok(next_generation)
    }
}

#[cfg(test)]
mod tests;
