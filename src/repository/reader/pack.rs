//! Bounded, descriptor-backed pack lookups. Only the index is read completely.
//! Of a pack, only the entries that an object needs are read. Gitoxide parses
//! indices and entry headers from bytes in memory.
use super::{
    AuthorizedDirectory, GitObject, HashKind, Kind, Located, OBJECT_LIMIT, ObjectId, ReadBudget,
    ReaderError, inflate_budgeted, inflate_prefix, largest_encoding, prefix::Matches,
};
use crate::repository::unix::{Links, OpenedFile};
use gix_pack::data::entry::Header;
use gix_pack::{data, index};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

pub(super) const DIRECTORY_LIMIT: usize = 4096;
const PAIR_LIMIT: usize = 64;
const INDEX_LIMIT: usize = 64 * 1024 * 1024;
const INDEX_TOTAL_LIMIT: usize = 96 * 1024 * 1024;
const DELTA_LIMIT: usize = 64;
const HASH_LEN: usize = 20;
const PACK_HEADER: usize = 12;
/// Stored bytes examined to learn the kind, base and size of an entry.
const ENTRY_PREFIX: usize = 4096;
/// No entry stored in more bytes than this holds an object within the limit.
const STORED_LIMIT: u64 = largest_encoding(OBJECT_LIMIT) as u64;
/// Two sizes in the variable-length encoding that starts every delta.
const MAX_DELTA_HEADER: usize = 20;
/// Index entries processed between two checks for cancellation.
const CHECK_INTERVAL: usize = 4096;

fn verify_checksum(
    bytes: &[u8],
    cancelled: &AtomicBool,
    capture: &ReadBudget,
) -> Result<ObjectId, ReaderError> {
    let end = bytes
        .len()
        .checked_sub(HASH_LEN)
        .ok_or(ReaderError::InvalidPack)?;
    let (body, trailer) = bytes.split_at(end);
    let mut hash = gix_hash::hasher(HashKind::Sha1);
    for chunk in body.chunks(64 * 1024) {
        capture.check(cancelled)?;
        hash.update(chunk);
    }
    let actual = hash.try_finalize().map_err(|_| ReaderError::InvalidPack)?;
    if actual.as_slice() != trailer {
        return Err(ReaderError::InvalidPack);
    }
    capture.check(cancelled)?;
    Ok(actual)
}

/// The ID and size of each pack, and whether Git would read other indices too.
fn names(
    directory: &AuthorizedDirectory,
    cancelled: &AtomicBool,
    capture: &ReadBudget,
) -> Result<(Vec<(ObjectId, u64)>, bool), ReaderError> {
    capture.check(cancelled)?;
    let mut others = false;
    let mut pairs = BTreeMap::<ObjectId, (bool, Option<u64>)>::new();
    for (number, entry) in directory.entries()?.enumerate() {
        capture.check(cancelled)?;
        if number >= DIRECTORY_LIMIT {
            return Err(ReaderError::LimitExceeded);
        }
        let entry = entry.map_err(|_| super::LayoutError::Unavailable)?;
        let name = entry.file_name().to_bytes();
        let (stem, is_index) = if let Some(stem) = name.strip_suffix(b".idx") {
            (stem, true)
        } else if let Some(stem) = name.strip_suffix(b".pack") {
            (stem, false)
        } else {
            continue;
        };
        let Some(hex) = stem.strip_prefix(b"pack-").filter(|hex| {
            hex.len() == 40
                && hex
                    .iter()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
        }) else {
            others |= is_index;
            continue;
        };
        let id = ObjectId::from_hex(hex).map_err(|_| ReaderError::InvalidPack)?;
        let size = directory.check_regular_entry(entry.file_name(), Links::Shared)?;
        let pair = pairs.entry(id).or_default();
        if is_index {
            if pair.0 {
                return Err(ReaderError::PackUnavailable);
            }
            pair.0 = true;
        } else if pair.1.replace(size).is_some() {
            return Err(ReaderError::PackUnavailable);
        }
        if pairs.len() > PAIR_LIMIT {
            return Err(ReaderError::LimitExceeded);
        }
    }
    capture.check(cancelled)?;
    let pairs: Result<_, _> = pairs
        .into_iter()
        .map(|(id, (index, size))| {
            if !index {
                return Err(ReaderError::PackUnavailable);
            }
            Ok((id, size.ok_or(ReaderError::PackUnavailable)?))
        })
        .collect();
    Ok((pairs?, others))
}

/// A verified index. Its bytes answer lookups by ID. The positions of its
/// entries sorted by pack offset show where each entry ends.
struct PackIndex {
    file: index::File<Vec<u8>>,
    by_offset: Vec<u32>,
    /// Where the last entry ends and the checksum of the pack starts.
    pack_end: u64,
}

impl PackIndex {
    fn parse(
        bytes: Vec<u8>,
        pack_id: ObjectId,
        pack_size: u64,
        cancelled: &AtomicBool,
        capture: &ReadBudget,
    ) -> Result<Self, ReaderError> {
        verify_checksum(&bytes, cancelled, capture)?;
        if bytes.len() < 1072 || pack_size < 32 || !bytes.starts_with(b"\xfftOc\0\0\0\x02") {
            return Err(ReaderError::InvalidPack);
        }
        let mut fan_out = [0; 1024];
        fan_out.copy_from_slice(&bytes[8..1032]);
        // This validates the size of every table, so positions below the number
        // of objects are always in bounds.
        let file = index::File::from_data(bytes, PathBuf::new(), HashKind::Sha1)
            .map_err(|_| ReaderError::InvalidPack)?;
        if file.pack_checksum() != pack_id {
            return Err(ReaderError::InvalidPack);
        }
        let pack_end = pack_size - HASH_LEN as u64;
        let mut counts = [0u32; 256];
        for position in 0..file.num_objects() {
            if (position as usize).is_multiple_of(CHECK_INTERVAL) {
                capture.check(cancelled)?;
            }
            let id = file.oid_at_index(position);
            let offset = file.pack_offset_at_index(position);
            if position > 0 && file.oid_at_index(position - 1) >= id || offset >= pack_end {
                return Err(ReaderError::InvalidPack);
            }
            counts[usize::from(id.first_byte())] += 1;
        }
        let mut cumulative = 0u32;
        for (count, actual) in counts.into_iter().zip(fan_out.as_chunks::<4>().0) {
            cumulative += count;
            if cumulative.to_be_bytes() != *actual {
                return Err(ReaderError::InvalidPack);
            }
        }
        let mut by_offset: Vec<u32> = (0..file.num_objects()).collect();
        by_offset.sort_unstable_by_key(|&position| file.pack_offset_at_index(position));
        capture.check(cancelled)?;
        let index = Self {
            file,
            by_offset,
            pack_end,
        };
        // The first entry follows the header, and no two share an offset.
        let mut previous = None;
        for slot in 0..index.by_offset.len() {
            if slot % CHECK_INTERVAL == 0 {
                capture.check(cancelled)?;
            }
            let offset = index.offset_at(slot);
            if offset == previous || slot == 0 && offset != Some(PACK_HEADER as u64) {
                return Err(ReaderError::InvalidPack);
            }
            previous = offset;
        }
        if index.by_offset.is_empty() && pack_end != PACK_HEADER as u64 {
            return Err(ReaderError::InvalidPack);
        }
        capture.check(cancelled)?;
        Ok(index)
    }

    /// The pack offset of the entry in this place of the pack's own order.
    fn offset_at(&self, slot: usize) -> Option<u64> {
        let position = *self.by_offset.get(slot)?;
        Some(self.file.pack_offset_at_index(position))
    }

    fn offset_of(&self, id: &ObjectId) -> Option<u64> {
        let position = self.file.lookup(id)?;
        Some(self.file.pack_offset_at_index(position))
    }

    /// The ID, CRC32 and end of the entry that starts at this offset.
    fn entry(&self, offset: u64) -> Option<(ObjectId, u32, u64)> {
        let slot = self
            .by_offset
            .binary_search_by_key(&offset, |&position| {
                self.file.pack_offset_at_index(position)
            })
            .ok()?;
        let position = *self.by_offset.get(slot)?;
        let end = self.offset_at(slot + 1).unwrap_or(self.pack_end);
        let id = self.file.oid_at_index(position).to_owned();
        Some((id, self.file.crc32_at_index(position)?, end))
    }
}

pub(super) fn read(
    objects: &AuthorizedDirectory,
    id: ObjectId,
    limit: usize,
    cancelled: &AtomicBool,
    capture: &mut ReadBudget,
) -> Result<Located, ReaderError> {
    capture.check(cancelled)?;
    let directory = objects
        .optional_directory("pack")?
        .ok_or(ReaderError::MissingObject)?;
    read_from_directory_budgeted(&directory, id, limit, cancelled, capture)
}

#[cfg(test)]
pub(super) fn read_from_directory(
    directory: &AuthorizedDirectory,
    id: ObjectId,
    cancelled: &AtomicBool,
) -> Result<GitObject, ReaderError> {
    read_from_directory_budgeted(
        directory,
        id,
        OBJECT_LIMIT,
        cancelled,
        &mut ReadBudget::unlimited(),
    )?
    .into_object()
}

fn read_from_directory_budgeted(
    directory: &AuthorizedDirectory,
    id: ObjectId,
    limit: usize,
    cancelled: &AtomicBool,
    capture: &mut ReadBudget,
) -> Result<Located, ReaderError> {
    // Detach the cache so that loading can charge the budget which owns it.
    let mut packs = std::mem::take(&mut capture.packs);
    let result = packs.read(directory, id, limit, cancelled, capture);
    capture.packs = packs;
    result
}

/// Add every packed object that matches. Fail if any pack cannot be searched.
pub(super) fn find_prefix(
    directory: &AuthorizedDirectory,
    found: &mut Matches,
    cancelled: &AtomicBool,
    capture: &mut ReadBudget,
) -> Result<(), ReaderError> {
    let mut packs = std::mem::take(&mut capture.packs);
    let result = packs.find_prefix(directory, found, cancelled, capture);
    capture.packs = packs;
    result
}

struct CapturedPack {
    id: ObjectId,
    size: u64,
    index_bytes: usize,
    index: PackIndex,
    /// Opened when an object of this pack is needed first.
    file: Option<OpenedFile>,
}

/// Pack indices verified and packs opened by one operation. A `ReadBudget` owns
/// this cache, so it never outlives a comparison and never serves a different
/// repository. Standalone lookups use a fresh budget and therefore start again.
pub(super) struct PackCache {
    packs: Vec<CapturedPack>,
    pub(super) index_limit: usize,
    pub(super) index_total_limit: usize,
}

impl Default for PackCache {
    fn default() -> Self {
        Self {
            packs: Vec::new(),
            index_limit: INDEX_LIMIT,
            index_total_limit: INDEX_TOTAL_LIMIT,
        }
    }
}

impl PackCache {
    fn read(
        &mut self,
        directory: &AuthorizedDirectory,
        id: ObjectId,
        limit: usize,
        cancelled: &AtomicBool,
        capture: &mut ReadBudget,
    ) -> Result<Located, ReaderError> {
        // Another process may repack during the operation. Rescan once when the
        // known packs lack the object or its pack can no longer be opened.
        let mut rescanned = false;
        loop {
            capture.check(cancelled)?;
            let found = self
                .packs
                .iter_mut()
                .find_map(|pack| pack.index.offset_of(&id).map(|offset| (pack, offset)));
            if let Some((pack, offset)) = found {
                match pack.open(directory, cancelled, capture) {
                    Err(ReaderError::PackUnavailable) if !rescanned => {}
                    Err(error) => return Err(error),
                    Ok(pack) => return pack.locate(offset, limit, cancelled, capture),
                }
            } else if rescanned {
                return Err(ReaderError::MissingObject);
            }
            self.scan(directory, cancelled, capture)?;
            rescanned = true;
        }
    }

    fn find_prefix(
        &mut self,
        directory: &AuthorizedDirectory,
        found: &mut Matches,
        cancelled: &AtomicBool,
        capture: &mut ReadBudget,
    ) -> Result<(), ReaderError> {
        // The known packs are not enough here. A pack that is missing from them
        // would not be noticed.
        if self.scan(directory, cancelled, capture)? {
            return Err(ReaderError::PackUnavailable);
        }
        for pack in &self.packs {
            let mut positions = 0..0;
            pack.index
                .file
                .lookup_prefix(found.prefix, Some(&mut positions));
            for position in positions {
                found.add(pack.index.file.oid_at_index(position).to_owned())?;
            }
        }
        Ok(())
    }

    /// Replace the known packs with the current listing, keeping those that are
    /// unchanged. A failed scan leaves nothing that could be mistaken for a
    /// complete listing. Return whether there are indices under other names,
    /// which are not read.
    fn scan(
        &mut self,
        directory: &AuthorizedDirectory,
        cancelled: &AtomicBool,
        capture: &mut ReadBudget,
    ) -> Result<bool, ReaderError> {
        let mut known = std::mem::take(&mut self.packs);
        let mut packs = Vec::new();
        let mut remaining = self.index_total_limit;
        let (pairs, others) = names(directory, cancelled, capture)?;
        for (id, size) in pairs {
            let pack = match known.iter().position(|p| p.id == id && p.size == size) {
                Some(position) => known.swap_remove(position),
                None => {
                    let name = format!("pack-{id}.idx");
                    let limit = self.index_limit.min(remaining);
                    let bytes = capture
                        .read_shared_index(directory, Path::new(&name), limit, cancelled)?
                        .ok_or(ReaderError::PackUnavailable)?;
                    CapturedPack {
                        id,
                        size,
                        index_bytes: bytes.len(),
                        index: PackIndex::parse(bytes, id, size, cancelled, capture)?,
                        file: None,
                    }
                }
            };
            ReadBudget::charge(&mut remaining, pack.index_bytes)?;
            packs.push(pack);
        }
        self.packs = packs;
        Ok(others)
    }
}

impl CapturedPack {
    /// Open the pack unless this operation already did, and require its header
    /// and trailer to agree with the index. The rest is verified when it is used.
    fn open(
        &mut self,
        directory: &AuthorizedDirectory,
        cancelled: &AtomicBool,
        capture: &mut ReadBudget,
    ) -> Result<Pack<'_>, ReaderError> {
        if self.file.is_none() {
            let name = format!("pack-{}.pack", self.id);
            let file = directory
                .open_shared_object(Path::new(&name))?
                .ok_or(ReaderError::PackUnavailable)?
                .keep_open()?;
            if file.size() != self.size {
                return Err(ReaderError::PackUnavailable);
            }
            let mut ends = Vec::new();
            read_at(&file, 0, PACK_HEADER, &mut ends, cancelled, capture)?;
            let end = self.index.pack_end;
            read_at(&file, end, HASH_LEN, &mut ends, cancelled, capture)?;
            let (header, trailer) = ends.split_at(PACK_HEADER);
            let count = self.index.file.num_objects().to_be_bytes();
            let expected = |version| [b"PACK".as_slice(), &[0, 0, 0, version], &count].concat();
            if (header != expected(2) && header != expected(3)) || trailer != self.id.as_slice() {
                return Err(ReaderError::InvalidPack);
            }
            self.file = Some(file);
        }
        Ok(Pack {
            file: self.file.as_ref().ok_or(ReaderError::PackUnavailable)?,
            index: &self.index,
        })
    }
}

/// Append `length` bytes of a pack, charged to the file budget.
fn read_at(
    file: &OpenedFile,
    offset: u64,
    length: usize,
    output: &mut Vec<u8>,
    cancelled: &AtomicBool,
    capture: &mut ReadBudget,
) -> Result<(), ReaderError> {
    capture.check(cancelled)?;
    ReadBudget::charge(&mut capture.files, length)?;
    file.read_at(offset, length, output)?;
    capture.check(cancelled)
}

/// How an entry stores its object.
#[derive(Clone, Copy)]
enum Form {
    Whole(Kind),
    Delta { base: u64, base_size: usize },
}

/// One member of a delta chain, known from the first bytes of its entry. They
/// are not verified until `Pack::stored` has read the rest.
struct ChainEntry {
    id: ObjectId,
    offset: u64,
    /// Stored bytes, including the entry header.
    length: u64,
    crc: u32,
    prefix: Vec<u8>,
    header_size: usize,
    /// The declared size of the inflated entry: an object or delta instructions.
    payload_size: u64,
    form: Form,
    result_size: usize,
}

/// An opened pack and its index.
struct Pack<'a> {
    file: &'a OpenedFile,
    index: &'a PackIndex,
}

impl Pack<'_> {
    /// Look up the object at an offset known from the index.
    fn locate(
        &self,
        offset: u64,
        limit: usize,
        cancelled: &AtomicBool,
        capture: &mut ReadBudget,
    ) -> Result<Located, ReaderError> {
        let (chain, kind) = self.chain(offset, cancelled, capture)?;
        // The result decides. A larger base also makes this one object unavailable,
        // because rebuilding it would need a member above the same limit.
        let size = chain.first().ok_or(ReaderError::InvalidPack)?.result_size;
        if size <= limit && chain.iter().all(|item| item.result_size <= OBJECT_LIMIT) {
            return self
                .rebuild(chain, kind, cancelled, capture)
                .map(Located::Object);
        }
        for item in chain {
            // Only an entry above the limit may take this much. The rest of it is
            // not read, so its header stays unverified.
            if item.length <= STORED_LIMIT || item.payload_size <= OBJECT_LIMIT as u64 {
                self.stored(item, cancelled, capture)?;
            }
        }
        Ok(Located::TooLarge {
            kind,
            size: size as u64,
        })
    }

    /// Follow a delta chain to its base object using only headers and the two
    /// sizes that start each delta, so the size of the result is known before
    /// any work that depends on it.
    fn chain(
        &self,
        mut offset: u64,
        cancelled: &AtomicBool,
        capture: &mut ReadBudget,
    ) -> Result<(Vec<ChainEntry>, Kind), ReaderError> {
        let mut chain = Vec::<ChainEntry>::new();
        let mut expected = None;
        loop {
            if chain.iter().any(|item| item.offset == offset) {
                return Err(ReaderError::InvalidPack);
            }
            let entry = self.entry(offset, cancelled, capture)?;
            if expected.is_some_and(|size| size != entry.result_size) {
                return Err(ReaderError::InvalidPack);
            }
            let form = entry.form;
            chain.push(entry);
            match form {
                Form::Whole(kind) => return Ok((chain, kind)),
                Form::Delta { .. } if chain.len() > DELTA_LIMIT => {
                    return Err(ReaderError::LimitExceeded);
                }
                Form::Delta { base, base_size } => {
                    offset = base;
                    expected = Some(base_size);
                }
            }
        }
    }

    /// Read the first bytes of one entry and what they declare.
    fn entry(
        &self,
        offset: u64,
        cancelled: &AtomicBool,
        capture: &mut ReadBudget,
    ) -> Result<ChainEntry, ReaderError> {
        let (id, crc, end) = self.index.entry(offset).ok_or(ReaderError::InvalidPack)?;
        let length = end.checked_sub(offset).ok_or(ReaderError::InvalidPack)?;
        let mut prefix = Vec::new();
        let examined = length.min(ENTRY_PREFIX as u64) as usize;
        read_at(self.file, offset, examined, &mut prefix, cancelled, capture)?;
        let entry = data::Entry::from_bytes(&prefix, offset, HashKind::Sha1)
            .map_err(|_| ReaderError::InvalidPack)?;
        let mut canonical = Vec::new();
        entry
            .header
            .write_to(entry.decompressed_size, &mut canonical)
            .map_err(|_| ReaderError::InvalidPack)?;
        let compressed = prefix
            .strip_prefix(canonical.as_slice())
            .filter(|rest| !rest.is_empty())
            .ok_or(ReaderError::InvalidPack)?;
        let base = match entry.header {
            // Only a smaller offset is returned.
            Header::OfsDelta { base_distance } => entry.checked_base_pack_offset(base_distance),
            Header::RefDelta { base_id } => self.index.offset_of(&base_id),
            _ => None,
        };
        let (form, result_size) = match (entry.header.as_kind(), base) {
            (Some(kind), _) => {
                let size = usize::try_from(entry.decompressed_size)
                    .map_err(|_| ReaderError::LimitExceeded)?;
                (Form::Whole(kind), size)
            }
            (None, Some(base)) => {
                let mut sizes = [0; MAX_DELTA_HEADER];
                let mut sizes =
                    inflate_prefix(compressed, &mut sizes).ok_or(ReaderError::InvalidPack)?;
                let base_size = read_size(&mut sizes)?;
                (Form::Delta { base, base_size }, read_size(&mut sizes)?)
            }
            (None, None) => return Err(ReaderError::InvalidPack),
        };
        Ok(ChainEntry {
            id,
            offset,
            length,
            crc,
            header_size: canonical.len(),
            prefix,
            payload_size: entry.decompressed_size,
            form,
            result_size,
        })
    }

    /// All stored bytes of an entry, verified against the index.
    fn stored(
        &self,
        entry: ChainEntry,
        cancelled: &AtomicBool,
        capture: &mut ReadBudget,
    ) -> Result<Vec<u8>, ReaderError> {
        if entry.length > STORED_LIMIT {
            return Err(ReaderError::InvalidPack);
        }
        let mut bytes = entry.prefix;
        let examined = bytes.len();
        let rest = entry.length as usize - examined;
        if rest > 0 {
            let offset = entry.offset + examined as u64;
            read_at(self.file, offset, rest, &mut bytes, cancelled, capture)?;
        }
        if crc32(&bytes) != entry.crc {
            return Err(ReaderError::InvalidPack);
        }
        capture.check(cancelled)?;
        Ok(bytes)
    }

    /// Rebuild a chain from its base upwards. Each member is trusted only once
    /// its hash matches. At most a base, a result and one inflated entry are
    /// held at a time.
    fn rebuild(
        &self,
        chain: Vec<ChainEntry>,
        kind: Kind,
        cancelled: &AtomicBool,
        capture: &mut ReadBudget,
    ) -> Result<GitObject, ReaderError> {
        let mut rebuilt = None;
        for item in chain.into_iter().rev() {
            let (id, form, header_size) = (item.id, item.form, item.header_size);
            let result_size = item.result_size;
            let payload_size = usize::try_from(item.payload_size)
                .ok()
                .filter(|size| *size <= OBJECT_LIMIT)
                .ok_or(ReaderError::LimitExceeded)?;
            let payload = {
                let stored = self.stored(item, cancelled, capture)?;
                inflate(&stored[header_size..], payload_size, cancelled, capture)?
            };
            let data = match (form, &rebuilt) {
                (Form::Whole(_), None) => payload,
                (Form::Delta { .. }, Some(GitObject { data: base, .. })) => {
                    capture.work(result_size, cancelled)?;
                    apply_delta(base, &payload, result_size, cancelled, capture)?
                }
                _ => return Err(ReaderError::InvalidPack),
            };
            if gix_object::compute_hash(HashKind::Sha1, kind, &data)
                .map_err(|_| ReaderError::InvalidPack)?
                != id
            {
                return Err(ReaderError::InvalidPack);
            }
            capture.check(cancelled)?;
            rebuilt = Some(GitObject { id, kind, data });
        }
        let object = rebuilt.ok_or(ReaderError::InvalidPack)?;
        gix_object::ObjectRef::from_bytes(&object.data, kind, HashKind::Sha1)
            .map_err(|_| ReaderError::InvalidObject)?;
        capture.check(cancelled)?;
        Ok(object)
    }
}

/// Inflate an entry that must fill exactly its declared size and stored range.
fn inflate(
    compressed: &[u8],
    size: usize,
    cancelled: &AtomicBool,
    capture: &mut ReadBudget,
) -> Result<Vec<u8>, ReaderError> {
    match inflate_budgeted(compressed, size, cancelled, capture) {
        Ok(payload) if payload.len() == size => Ok(payload),
        Ok(_) | Err(ReaderError::InvalidObject) => Err(ReaderError::InvalidPack),
        Err(error) => Err(error),
    }
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut n = 0;
    while n < table.len() {
        let mut value = n as u32;
        let mut bit = 0;
        while bit < 8 {
            value = (value >> 1) ^ (0xedb8_8320 * (value & 1));
            bit += 1;
        }
        table[n] = value;
        n += 1;
    }
    table
};

/// Gitoxide offers this checksum only for a complete pack in memory.
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, byte| {
        (crc >> 8) ^ CRC_TABLE[usize::from(crc as u8 ^ byte)]
    })
}

fn read_size(bytes: &mut &[u8]) -> Result<usize, ReaderError> {
    let mut value = 0usize;
    for shift in (0..usize::BITS).step_by(7) {
        let byte = take_byte(bytes)?;
        let low = usize::from(byte & 127);
        if low > (usize::MAX >> shift) {
            return Err(ReaderError::InvalidPack);
        }
        value |= low << shift;
        if byte & 128 == 0 {
            return Ok(value);
        }
    }
    Err(ReaderError::InvalidPack)
}

fn take_byte(bytes: &mut &[u8]) -> Result<u8, ReaderError> {
    let (&byte, rest) = bytes.split_first().ok_or(ReaderError::InvalidPack)?;
    *bytes = rest;
    Ok(byte)
}

/// Apply one delta. Every copy must lie within the base, and the instructions
/// must produce exactly the declared result.
fn apply_delta(
    base: &[u8],
    mut delta: &[u8],
    result_size: usize,
    cancelled: &AtomicBool,
    capture: &ReadBudget,
) -> Result<Vec<u8>, ReaderError> {
    if read_size(&mut delta)? != base.len() || read_size(&mut delta)? != result_size {
        return Err(ReaderError::InvalidPack);
    }
    let mut result = Vec::new();
    result
        .try_reserve_exact(result_size)
        .map_err(|_| ReaderError::LimitExceeded)?;
    while !delta.is_empty() {
        capture.check(cancelled)?;
        let command = take_byte(&mut delta)?;
        let bytes = if command & 128 != 0 {
            let mut offset = 0usize;
            let mut size = 0usize;
            for i in 0..4 {
                if command & (1 << i) != 0 {
                    offset |= usize::from(take_byte(&mut delta)?) << (8 * i);
                }
            }
            for i in 0..3 {
                if command & (16 << i) != 0 {
                    size |= usize::from(take_byte(&mut delta)?) << (8 * i);
                }
            }
            if size == 0 {
                size = 65536;
            }
            offset
                .checked_add(size)
                .and_then(|end| base.get(offset..end))
        } else {
            let inserted = delta.split_at_checked(usize::from(command));
            inserted.filter(|_| command != 0).map(|(inserted, rest)| {
                delta = rest;
                inserted
            })
        }
        .ok_or(ReaderError::InvalidPack)?;
        if bytes.len() > result_size - result.len() {
            return Err(ReaderError::InvalidPack);
        }
        result.extend_from_slice(bytes);
    }
    if result.len() != result_size {
        return Err(ReaderError::InvalidPack);
    }
    capture.check(cancelled)?;
    Ok(result)
}
