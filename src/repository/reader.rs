//! Byte-oriented Gitoxide integration. All filesystem access goes through the layout grant.
use super::{
    AuthorizedDirectory, CapturedEntry, CapturedEntryKind, LayoutError, MAX_SIDE_FILES,
    RepositoryLayout,
};
use gix_hash::{Kind as HashKind, ObjectId};
use gix_object::{Kind, ObjectRef};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const CONFIG_LIMIT: usize = 64 * 1024;
const PACKED_REFS_LIMIT: usize = 1024 * 1024;
const OBJECT_LIMIT: usize = 4 * 1024 * 1024;
const HEADER_LIMIT: usize = 64;
/// Compressed bytes examined to learn the size of a loose object.
const LOOSE_PREFIX: usize = 4096;

#[derive(Debug, PartialEq, Eq)]
pub enum ReaderError {
    Layout(LayoutError),
    InvalidConfig,
    UnsupportedMetadata,
    InvalidPackedRefs,
    MissingOrPackedObject,
    InvalidObject,
    InvalidPack,
    PackUnavailable,
    MissingObject,
    LimitExceeded,
    /// One object is too large. Unlike `LimitExceeded`, no shared budget ran out.
    ObjectTooLarge,
    Cancelled,
    InvalidRevision,
    MissingRevision,
    AmbiguousRevision,
    NonCommitRevision,
    NoMergeBase,
    MultipleMergeBases,
    UnsupportedHistory,
    InvalidIndex,
    UnsupportedIndex,
    UnmergedIndex,
    UnsupportedComparison,
    UnsupportedWorktree,
    UnsupportedIgnore,
    NestedRepository,
    DeadlineExceeded,
}

impl From<LayoutError> for ReaderError {
    fn from(error: LayoutError) -> Self {
        match error {
            LayoutError::LimitExceeded => Self::LimitExceeded,
            other => Self::Layout(other),
        }
    }
}
impl std::fmt::Display for ReaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Layout(error) => error.fmt(f),
            Self::InvalidConfig => f.write_str("malformed or ambiguous repository configuration"),
            Self::UnsupportedMetadata => f.write_str("unsupported repository metadata"),
            Self::InvalidPackedRefs => f.write_str("invalid packed references"),
            Self::MissingOrPackedObject => {
                f.write_str("loose object missing or stored in an unsupported pack")
            }
            Self::InvalidPack => f.write_str("malformed or mismatched Git pack"),
            Self::PackUnavailable => f.write_str("pack or index unavailable"),
            Self::MissingObject => f.write_str("Git object missing"),
            Self::InvalidObject => f.write_str("malformed or mismatched Git object"),
            Self::LimitExceeded => f.write_str("repository read exceeds its limit"),
            Self::ObjectTooLarge => f.write_str("Git object exceeds the object size limit"),
            Self::Cancelled => f.write_str("repository read cancelled"),
            Self::InvalidRevision => f.write_str("invalid or unsupported revision"),
            Self::MissingRevision => f.write_str("revision missing or unborn"),
            Self::AmbiguousRevision => f.write_str("ambiguous short revision name"),
            Self::NonCommitRevision => f.write_str("revision does not resolve to a commit"),
            Self::NoMergeBase => f.write_str("commits have no common ancestor"),
            Self::MultipleMergeBases => f.write_str("commits have multiple best common ancestors"),
            Self::InvalidIndex => f.write_str("malformed or mismatched Git index"),
            Self::UnsupportedIndex => f.write_str("unsupported Git index format or feature"),
            Self::UnmergedIndex => f.write_str("Git index contains unmerged entries"),
            Self::UnsupportedWorktree => f.write_str("unsupported working-copy state"),
            Self::UnsupportedIgnore => f.write_str("unsupported or ambiguous ignore rules"),
            Self::NestedRepository => {
                f.write_str("nested repository requires separate authorization")
            }
            Self::DeadlineExceeded => f.write_str("repository capture deadline exceeded"),
            Self::UnsupportedComparison => f.write_str("unsupported comparison endpoints or mode"),
            Self::UnsupportedHistory => f.write_str("unsupported shallow or grafted history"),
        }
    }
}
impl std::error::Error for ReaderError {}

pub struct GitObject {
    id: ObjectId,
    kind: Kind,
    data: Vec<u8>,
}
impl std::fmt::Debug for GitObject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitObject")
            .field("kind", &self.kind)
            .field("byte_len", &self.data.len())
            .finish()
    }
}
pub type LooseObject = GitObject;

impl GitObject {
    pub fn id(&self) -> ObjectId {
        self.id
    }
    pub fn kind(&self) -> Kind {
        self.kind
    }
    pub fn data(&self) -> &[u8] {
        &self.data
    }
}

/// The outcome of looking up one object. Being too large is a result rather than
/// an error, so that no failure can be mistaken for it. The kind and size come
/// from the object's header; its content was not read or verified. The size can
/// be small when the object needs a delta base above `OBJECT_LIMIT`.
enum Located {
    Object(GitObject),
    TooLarge { kind: Kind, size: u64 },
}

impl Located {
    fn into_object(self) -> Result<GitObject, ReaderError> {
        match self {
            Self::Object(object) => Ok(object),
            Self::TooLarge { .. } => Err(ReaderError::ObjectTooLarge),
        }
    }
}

pub struct RepositoryReader {
    layout: RepositoryLayout,
    objects: AuthorizedDirectory,
}
impl RepositoryReader {
    pub fn new(layout: RepositoryLayout) -> Result<Self, ReaderError> {
        let objects = layout.common_dir().object_directory()?;
        let reader = Self { layout, objects };
        reader.validate_metadata(&mut ReadBudget::unlimited(), &AtomicBool::new(false))?;
        Ok(reader)
    }

    fn validate_metadata(
        &self,
        budget: &mut ReadBudget,
        cancelled: &AtomicBool,
    ) -> Result<BTreeMap<Vec<u8>, ObjectId>, ReaderError> {
        let common = self.layout.common_dir();
        let config = budget
            .read(common, Path::new("config"), CONFIG_LIMIT, cancelled)?
            .ok_or(LayoutError::Unavailable)?;
        let version = validate_config(&config, None, budget, cancelled)?;
        if let Some(config) = budget.read(
            self.layout.git_dir(),
            Path::new("config.worktree"),
            CONFIG_LIMIT,
            cancelled,
        )? {
            validate_config(&config, Some(version), budget, cancelled)?;
        }
        for path in ["info/alternates", "info/http-alternates"] {
            budget.check(cancelled)?;
            if self.objects.entry_exists(Path::new(path))? {
                return Err(ReaderError::UnsupportedMetadata);
            }
        }
        budget.check(cancelled)?;
        if common.entry_exists(Path::new("refs/replace"))? {
            return Err(ReaderError::UnsupportedMetadata);
        }
        let mut packed = BTreeMap::new();
        if let Some(bytes) = budget.read(
            common,
            Path::new("packed-refs"),
            PACKED_REFS_LIMIT,
            cancelled,
        )? {
            for reference in gix_ref::packed::Iter::new(&bytes, HashKind::Sha1)
                .map_err(|_| ReaderError::InvalidPackedRefs)?
            {
                budget.check(cancelled)?;
                let reference = reference.map_err(|_| ReaderError::InvalidPackedRefs)?;
                let name = reference.name.as_bstr();
                if name.starts_with(b"refs/replace/") || name == b"refs/replace" {
                    return Err(ReaderError::UnsupportedMetadata);
                }
                revision::validate_size(name).map_err(|_| ReaderError::InvalidPackedRefs)?;
                let id = ObjectId::from_hex(reference.target)
                    .map_err(|_| ReaderError::InvalidPackedRefs)?;
                if packed.insert(name.to_vec(), id).is_some() {
                    return Err(ReaderError::InvalidPackedRefs);
                }
            }
        }
        budget.check(cancelled)?;
        Ok(packed)
    }

    pub fn read_object(
        &self,
        id: ObjectId,
        cancelled: &AtomicBool,
    ) -> Result<GitObject, ReaderError> {
        self.read_object_budgeted(id, cancelled, &mut ReadBudget::unlimited())
    }

    fn read_object_budgeted(
        &self,
        id: ObjectId,
        cancelled: &AtomicBool,
        budget: &mut ReadBudget,
    ) -> Result<GitObject, ReaderError> {
        self.locate(id, OBJECT_LIMIT, cancelled, budget)?
            .into_object()
    }

    /// Look up one object, and read its content only up to `limit` bytes. With a
    /// limit of 0 this learns the kind and size without inflating any content.
    fn locate(
        &self,
        id: ObjectId,
        limit: usize,
        cancelled: &AtomicBool,
        budget: &mut ReadBudget,
    ) -> Result<Located, ReaderError> {
        budget.check(cancelled)?;
        ReadBudget::charge(&mut budget.lookups, 1)?;
        match self.locate_loose(id, limit, cancelled, budget) {
            Err(ReaderError::MissingOrPackedObject) => {
                pack::read(&self.objects, id, limit, cancelled, budget)
            }
            result => result,
        }
    }

    /// Read an explicitly supplied internal object ID using the per-lookup limits.
    pub fn read_loose_object(
        &self,
        id: ObjectId,
        cancelled: &AtomicBool,
    ) -> Result<LooseObject, ReaderError> {
        self.locate_loose(id, OBJECT_LIMIT, cancelled, &mut ReadBudget::unlimited())?
            .into_object()
    }

    fn locate_loose(
        &self,
        id: ObjectId,
        limit: usize,
        cancelled: &AtomicBool,
        budget: &mut ReadBudget,
    ) -> Result<Located, ReaderError> {
        budget.check(cancelled)?;
        if id.kind() != HashKind::Sha1 {
            return Err(ReaderError::UnsupportedMetadata);
        }
        // Recheck descriptors on each access. Changes after this check cannot redirect
        // the reader because config, refs and alternates are never used to open paths.
        self.validate_metadata(budget, cancelled)?;
        budget.check(cancelled)?;
        let hex = id.to_string();
        let path = Path::new(&hex[..2]).join(&hex[2..]);
        let file = self
            .objects
            .open_optional_file(&path)?
            .ok_or(ReaderError::MissingOrPackedObject)?;
        // Learn the declared size before reading or inflating the whole object.
        let stored = file.size()?;
        if stored.min(LOOSE_PREFIX) > budget.files {
            return Err(ReaderError::LimitExceeded);
        }
        let prefix = file.prefix(LOOSE_PREFIX)?;
        let (kind, size, offset) = loose_header(&prefix)?;
        if size > limit || stored > OBJECT_LIMIT {
            // An incompressible object is stored slightly larger than its content.
            // Anything beyond that is not an honest encoding of the declared size.
            if size <= OBJECT_LIMIT
                && stored > OBJECT_LIMIT
                && stored > size + size / 1024 + 2 * HEADER_LIMIT
            {
                return Err(ReaderError::LimitExceeded);
            }
            ReadBudget::charge(&mut budget.files, prefix.len())?;
            file.verify()?;
            budget.check(cancelled)?;
            return Ok(Located::TooLarge {
                kind,
                size: size as u64,
            });
        }
        let compressed = file.read(OBJECT_LIMIT.min(budget.files))?;
        ReadBudget::charge(&mut budget.files, compressed.len())?;
        let decoded = inflate_budgeted(&compressed, offset + size, cancelled, budget)?;
        budget.check(cancelled)?;
        if decoded.len() != offset + size
            || decoded[..offset] != *gix_object::encode::loose_header(kind, size as u64)
        {
            return Err(ReaderError::InvalidObject);
        }
        let data = &decoded[offset..];
        budget.check(cancelled)?;
        if gix_object::compute_hash(HashKind::Sha1, kind, data)
            .map_err(|_| ReaderError::InvalidObject)?
            != id
        {
            return Err(ReaderError::InvalidObject);
        }
        budget.check(cancelled)?;
        ObjectRef::from_bytes(data, kind, HashKind::Sha1)
            .map_err(|_| ReaderError::InvalidObject)?;
        budget.check(cancelled)?;
        let object = LooseObject {
            id,
            kind,
            data: data.to_vec(),
        };
        budget.check(cancelled)?;
        Ok(Located::Object(object))
    }
}

fn validate_config(
    input: &[u8],
    common_version: Option<u8>,
    budget: &ReadBudget,
    cancelled: &AtomicBool,
) -> Result<u8, ReaderError> {
    budget.check(cancelled)?;
    let config = gix_config::File::from_bytes_no_includes(
        input,
        gix_config::file::Metadata::api(),
        Default::default(),
    )
    .map_err(|_| ReaderError::InvalidConfig)?;
    let mut version = None;
    let mut seen = std::collections::BTreeSet::new();
    for section in config.sections() {
        budget.check(cancelled)?;
        let header = section.header();
        let name = header.name();
        if name.eq_ignore_ascii_case(b"include") || name.eq_ignore_ascii_case(b"includeif") {
            return Err(ReaderError::UnsupportedMetadata);
        }
        let is_core = name.eq_ignore_ascii_case(b"core");
        let is_extension = name.eq_ignore_ascii_case(b"extensions");
        if !is_core && !is_extension {
            continue;
        }
        if header.subsection_name().is_some() {
            return Err(ReaderError::InvalidConfig);
        }
        for key in section.body().value_names() {
            budget.check(cancelled)?;
            let normalized = key.to_ascii_lowercase();
            if is_core && normalized == "worktree" {
                return Err(ReaderError::UnsupportedMetadata);
            }
            if is_core && !matches!(normalized.as_str(), "repositoryformatversion" | "bare") {
                continue;
            }
            if !seen.insert((is_core, normalized.clone())) {
                return Err(ReaderError::InvalidConfig);
            }
            let value = section
                .body()
                .value_implicit(&key)
                .ok_or(ReaderError::InvalidConfig)?;
            match (is_core, normalized.as_str()) {
                (true, "repositoryformatversion") => {
                    version = Some(match value.as_ref().map(|bytes| bytes.as_slice()) {
                        Some(b"0") => 0,
                        Some(b"1") => 1,
                        _ => return Err(ReaderError::UnsupportedMetadata),
                    });
                }
                (true, "bare") => {
                    if parse_bool(value)? {
                        return Err(ReaderError::UnsupportedMetadata);
                    }
                }
                (false, "objectformat") => {
                    if value.as_ref().map(|bytes| bytes.as_slice()) != Some(b"sha1") {
                        return Err(ReaderError::UnsupportedMetadata);
                    }
                }
                (false, "worktreeconfig") => {
                    parse_bool(value)?;
                }
                _ => return Err(ReaderError::UnsupportedMetadata),
            }
        }
    }
    let version = version.or(common_version).unwrap_or(0);
    if common_version.is_some_and(|common| common != version) {
        return Err(ReaderError::UnsupportedMetadata);
    }
    budget.check(cancelled)?;
    Ok(version)
}
fn parse_bool(value: Option<gix_object::bstr::BString>) -> Result<bool, ReaderError> {
    match value {
        None => Ok(true),
        Some(value) => gix_config::Boolean::try_from(value)
            .map(bool::from)
            .map_err(|_| ReaderError::InvalidConfig),
    }
}

fn check_capture(deadline: Option<Instant>, cancelled: &AtomicBool) -> Result<(), ReaderError> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(ReaderError::Cancelled);
    }
    if deadline.is_some_and(|deadline| capture_time() >= deadline) {
        return Err(ReaderError::DeadlineExceeded);
    }
    Ok(())
}

#[cfg(test)]
fn inflate(input: &[u8], cancelled: &AtomicBool) -> Result<Vec<u8>, ReaderError> {
    inflate_budgeted(input, OBJECT_LIMIT, cancelled, &mut ReadBudget::unlimited())
}

/// Inflate at most `output.len()` leading bytes and return those produced.
fn inflate_prefix<'a>(input: &[u8], output: &'a mut [u8]) -> Option<&'a [u8]> {
    let mut decoder = gix_zlib::Decompress::new();
    loop {
        let (read, written) = (decoder.total_in() as usize, decoder.total_out() as usize);
        let status = decoder
            .decompress(
                &input[read..],
                &mut output[written..],
                gix_zlib::FlushDecompress::None,
            )
            .ok()?;
        let total = decoder.total_out() as usize;
        if status == gix_zlib::Status::StreamEnd
            || total == output.len()
            || (total == written && decoder.total_in() as usize == read)
        {
            return Some(&output[..total]);
        }
    }
}

/// The kind, declared size and length of a canonical loose object header.
fn loose_header(compressed: &[u8]) -> Result<(Kind, usize, usize), ReaderError> {
    let mut output = [0; HEADER_LIMIT];
    let decoded = inflate_prefix(compressed, &mut output).ok_or(ReaderError::InvalidObject)?;
    let (kind, size, offset) =
        gix_object::decode::loose_header(decoded).map_err(|_| ReaderError::InvalidObject)?;
    if decoded.get(..offset) != Some(gix_object::encode::loose_header(kind, size).as_slice()) {
        return Err(ReaderError::InvalidObject);
    }
    let size = usize::try_from(size).map_err(|_| ReaderError::LimitExceeded)?;
    Ok((kind, size, offset))
}

/// Inflate a complete stream. Producing more than the `declared` size is malformed.
fn inflate_budgeted(
    input: &[u8],
    declared: usize,
    cancelled: &AtomicBool,
    budget: &mut ReadBudget,
) -> Result<Vec<u8>, ReaderError> {
    let mut decoder = gix_zlib::Decompress::new();
    let mut result = Vec::new();
    let mut output = [0; 16 * 1024];
    loop {
        budget.check(cancelled)?;
        let before_in = decoder.total_in() as usize;
        let before_out = decoder.total_out() as usize;
        // The extra byte permits detection of an exhausted stream boundary.
        // Charge before retaining bytes; decoder work itself is bounded by the fixed buffer.
        let output_limit = output.len().min(budget.work.saturating_add(1));
        let status = decoder
            .decompress(
                &input[before_in..],
                &mut output[..output_limit],
                gix_zlib::FlushDecompress::None,
            )
            .map_err(|_| ReaderError::InvalidObject)?;
        let written = decoder.total_out() as usize - before_out;
        if result.len() + written > declared {
            return Err(ReaderError::InvalidObject);
        }
        budget.work(written, cancelled)?;
        result.extend_from_slice(&output[..written]);
        if status == gix_zlib::Status::StreamEnd {
            if decoder.total_in() as usize != input.len() {
                return Err(ReaderError::InvalidObject);
            }
            budget.check(cancelled)?;
            return Ok(result);
        }
        if decoder.total_in() as usize == before_in && written == 0 {
            return Err(ReaderError::InvalidObject);
        }
    }
}

fn capture_time() -> Instant {
    #[cfg(test)]
    if let Some(now) = tests::clock_time() {
        return now;
    }
    Instant::now()
}

// One deadline covers both endpoints and all nested reads after reader preparation.
// Checks are cooperative. A bounded filesystem or library call may finish after
// the deadline, so check again before returning or publishing captured data.
// Standalone object lookups retain their original per-lookup limits.
// Verified packs are kept for the same lifetime, so an operation reads each once.
struct ReadBudget {
    files: usize,
    work: usize,
    lookups: usize,
    deadline: Option<Instant>,
    packs: pack::PackCache,
}
impl ReadBudget {
    fn comparison() -> Self {
        Self {
            files: 512 * 1024 * 1024,
            work: 512 * 1024 * 1024,
            lookups: 16384,
            deadline: Some(capture_time() + Duration::from_secs(30)),
            packs: Default::default(),
        }
    }
    /// Both sides of one file that is loaded on request. The deadline leaves time
    /// to compute and deliver the diff before the viewer gives up.
    fn load() -> Self {
        Self {
            lookups: 2,
            deadline: Some(capture_time() + Duration::from_secs(3)),
            ..Self::comparison()
        }
    }
    fn check(&self, cancelled: &AtomicBool) -> Result<(), ReaderError> {
        check_capture(self.deadline, cancelled)
    }
    fn unlimited() -> Self {
        Self {
            files: usize::MAX,
            work: usize::MAX,
            lookups: usize::MAX,
            deadline: None,
            packs: Default::default(),
        }
    }
    fn charge(remaining: &mut usize, amount: usize) -> Result<(), ReaderError> {
        *remaining = remaining
            .checked_sub(amount)
            .ok_or(ReaderError::LimitExceeded)?;
        Ok(())
    }
    fn work(&mut self, amount: usize, cancelled: &AtomicBool) -> Result<(), ReaderError> {
        self.check(cancelled)?;
        Self::charge(&mut self.work, amount)
    }
    fn read(
        &mut self,
        directory: &AuthorizedDirectory,
        path: &Path,
        limit: usize,
        cancelled: &AtomicBool,
    ) -> Result<Option<Vec<u8>>, ReaderError> {
        self.check(cancelled)?;
        let bytes = directory.read_optional_file(path, limit.min(self.files))?;
        if let Some(bytes) = &bytes {
            Self::charge(&mut self.files, bytes.len())?;
        }
        self.check(cancelled)?;
        Ok(bytes)
    }
}

mod content;
mod index;
mod pack;
mod revision;
mod snapshot;
mod tree;
mod work;
pub use index::{IndexComparisonEndpoint, IndexComparisonSnapshot};
pub use revision::{CommittedComparison, CommittedEndpoint, ComparisonMode};
pub use snapshot::{
    ComparisonSnapshot, LoadError, SnapshotComparison, SnapshotEndpoint, SnapshotError,
    SnapshotOwner, SnapshotSide,
};
pub use tree::CommittedSnapshot;
pub(crate) use tree::valid_snapshot_path;
pub use work::{WorkComparisonEndpoint, WorkComparisonSnapshot};

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) mod session_fixtures {
    pub(crate) use super::index::tests::index;
    pub(crate) use super::tests::{Repo, commit, with_capture_clock, with_interrupt, write_ref};
}
