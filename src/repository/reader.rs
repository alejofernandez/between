//! Byte-oriented Gitoxide integration. All filesystem access goes through the layout grant.
use super::{AuthorizedDirectory, LayoutError, RepositoryLayout};
use gix_hash::{Kind as HashKind, ObjectId};
use gix_object::{Kind, ObjectRef};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const CONFIG_LIMIT: usize = 64 * 1024;
const PACKED_REFS_LIMIT: usize = 1024 * 1024;
const OBJECT_LIMIT: usize = 4 * 1024 * 1024;
const HEADER_LIMIT: usize = 64;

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
    Cancelled,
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
            Self::Cancelled => f.write_str("repository read cancelled"),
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

pub struct RepositoryReader {
    layout: RepositoryLayout,
    objects: AuthorizedDirectory,
}
impl RepositoryReader {
    pub fn new(layout: RepositoryLayout) -> Result<Self, ReaderError> {
        let objects = layout.common_dir().object_directory()?;
        let reader = Self { layout, objects };
        reader.validate_metadata()?;
        Ok(reader)
    }

    fn validate_metadata(&self) -> Result<(), ReaderError> {
        let common = self.layout.common_dir();
        let config = common.read_file(Path::new("config"), CONFIG_LIMIT)?;
        let version = validate_config(&config, None)?;
        if let Some(config) = self
            .layout
            .git_dir()
            .read_optional_file(Path::new("config.worktree"), CONFIG_LIMIT)?
        {
            validate_config(&config, Some(version))?;
        }
        for path in ["info/alternates", "info/http-alternates"] {
            if self.objects.entry_exists(Path::new(path))? {
                return Err(ReaderError::UnsupportedMetadata);
            }
        }
        if common.entry_exists(Path::new("refs/replace"))? {
            return Err(ReaderError::UnsupportedMetadata);
        }
        if let Some(bytes) =
            common.read_optional_file(Path::new("packed-refs"), PACKED_REFS_LIMIT)?
        {
            for reference in gix_ref::packed::Iter::new(&bytes, HashKind::Sha1)
                .map_err(|_| ReaderError::InvalidPackedRefs)?
            {
                let reference = reference.map_err(|_| ReaderError::InvalidPackedRefs)?;
                if reference.name.as_bstr().starts_with(b"refs/replace/")
                    || reference.name.as_bstr() == b"refs/replace"
                {
                    return Err(ReaderError::UnsupportedMetadata);
                }
            }
        }
        Ok(())
    }

    pub fn read_object(
        &self,
        id: ObjectId,
        cancelled: &AtomicBool,
    ) -> Result<GitObject, ReaderError> {
        match self.read_loose_object(id, cancelled) {
            Err(ReaderError::MissingOrPackedObject) => pack::read(&self.objects, id, cancelled),
            result => result,
        }
    }

    /// Read an explicitly supplied internal object ID. Comparison-level authorization
    /// and aggregate read budgets belong to the future caller, not to this method.
    pub fn read_loose_object(
        &self,
        id: ObjectId,
        cancelled: &AtomicBool,
    ) -> Result<LooseObject, ReaderError> {
        check_cancellation(cancelled)?;
        if id.kind() != HashKind::Sha1 {
            return Err(ReaderError::UnsupportedMetadata);
        }
        // Recheck descriptors on each access. Changes after this check cannot redirect
        // the reader because config, refs and alternates are never used to open paths.
        self.validate_metadata()?;
        check_cancellation(cancelled)?;
        let hex = id.to_string();
        let path = Path::new(&hex[..2]).join(&hex[2..]);
        let compressed = self
            .objects
            .read_optional_file(&path, OBJECT_LIMIT)?
            .ok_or(ReaderError::MissingOrPackedObject)?;
        let decoded = inflate(&compressed, cancelled)?;
        check_cancellation(cancelled)?;
        let (kind, size, offset) =
            gix_object::decode::loose_header(&decoded[..decoded.len().min(HEADER_LIMIT)])
                .map_err(|_| ReaderError::InvalidObject)?;
        if size > OBJECT_LIMIT as u64 {
            return Err(ReaderError::LimitExceeded);
        }
        let data = &decoded[offset..];
        if data.len() as u64 != size
            || decoded[..offset] != *gix_object::encode::loose_header(kind, size)
        {
            return Err(ReaderError::InvalidObject);
        }
        if gix_object::compute_hash(HashKind::Sha1, kind, data)
            .map_err(|_| ReaderError::InvalidObject)?
            != id
        {
            return Err(ReaderError::InvalidObject);
        }
        ObjectRef::from_bytes(data, kind, HashKind::Sha1)
            .map_err(|_| ReaderError::InvalidObject)?;
        check_cancellation(cancelled)?;
        Ok(LooseObject {
            id,
            kind,
            data: data.to_vec(),
        })
    }
}

fn validate_config(input: &[u8], common_version: Option<u8>) -> Result<u8, ReaderError> {
    let config = gix_config::File::from_bytes_no_includes(
        input,
        gix_config::file::Metadata::api(),
        Default::default(),
    )
    .map_err(|_| ReaderError::InvalidConfig)?;
    let mut version = None;
    let mut seen = std::collections::BTreeSet::new();
    for section in config.sections() {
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

fn check_cancellation(cancelled: &AtomicBool) -> Result<(), ReaderError> {
    if cancelled.load(Ordering::Relaxed) {
        Err(ReaderError::Cancelled)
    } else {
        Ok(())
    }
}

fn inflate(input: &[u8], cancelled: &AtomicBool) -> Result<Vec<u8>, ReaderError> {
    let mut decoder = gix_zlib::Decompress::new();
    let mut result = Vec::new();
    let mut output = [0; 16 * 1024];
    loop {
        check_cancellation(cancelled)?;
        let before_in = decoder.total_in() as usize;
        let before_out = decoder.total_out() as usize;
        let status = decoder
            .decompress(
                &input[before_in..],
                &mut output,
                gix_zlib::FlushDecompress::None,
            )
            .map_err(|_| ReaderError::InvalidObject)?;
        let written = decoder.total_out() as usize - before_out;
        if result.len() + written > OBJECT_LIMIT + HEADER_LIMIT {
            return Err(ReaderError::LimitExceeded);
        }
        result.extend_from_slice(&output[..written]);
        if result.len() >= HEADER_LIMIT && !result[..HEADER_LIMIT].contains(&0) {
            return Err(ReaderError::InvalidObject);
        }
        if status == gix_zlib::Status::StreamEnd {
            if decoder.total_in() as usize != input.len() {
                return Err(ReaderError::InvalidObject);
            }
            return Ok(result);
        }
        if decoder.total_in() as usize == before_in && written == 0 {
            return Err(ReaderError::InvalidObject);
        }
    }
}

mod pack;

#[cfg(test)]
mod tests;
