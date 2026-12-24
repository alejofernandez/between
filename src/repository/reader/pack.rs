//! Bounded, descriptor-backed pack captures. Gitoxide only consumes in-memory bytes.
use super::{
    AuthorizedDirectory, GitObject, HashKind, Kind, Located, OBJECT_LIMIT, ObjectId, ReadBudget,
    ReaderError, inflate_prefix,
};
use gix_pack::data::entry::Header;
use gix_pack::{data, index};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

const DIRECTORY_LIMIT: usize = 4096;
const PAIR_LIMIT: usize = 64;
const INDEX_LIMIT: usize = 8 * 1024 * 1024;
const INDEX_TOTAL_LIMIT: usize = 32 * 1024 * 1024;
const PACK_LIMIT: usize = 64 * 1024 * 1024;
/// Verified pack bytes kept between lookups. At least one maximum-size pack fits.
const RETAINED_LIMIT: usize = 2 * PACK_LIMIT;
const ENTRY_LIMIT: u32 = 100_000;
const DELTA_LIMIT: usize = 64;
const INSTRUCTION_LIMIT: usize = 16 * 1024 * 1024;
const ALLOCATION_LIMIT: usize = 24 * 1024 * 1024;
const WORK_LIMIT: usize = 128 * 1024 * 1024;
const HASH_LEN: usize = 20;
/// Two sizes in the variable-length encoding that starts every delta.
const MAX_DELTA_HEADER: usize = 20;

fn budget(total: &mut usize, amount: usize, limit: usize) -> Result<(), ReaderError> {
    *total = total
        .checked_add(amount)
        .filter(|n| *n <= limit)
        .ok_or(ReaderError::LimitExceeded)?;
    Ok(())
}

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

fn names(
    directory: &AuthorizedDirectory,
    cancelled: &AtomicBool,
    capture: &ReadBudget,
) -> Result<Vec<(ObjectId, u64)>, ReaderError> {
    capture.check(cancelled)?;
    let mut pairs = BTreeMap::<ObjectId, (bool, Option<u64>)>::new();
    for (number, entry) in directory.entries()?.enumerate() {
        capture.check(cancelled)?;
        if number >= DIRECTORY_LIMIT {
            return Err(ReaderError::LimitExceeded);
        }
        let entry = entry.map_err(|_| super::LayoutError::Unavailable)?;
        let name = entry.file_name().to_bytes();
        let Some(stem) = name.strip_prefix(b"pack-") else {
            continue;
        };
        let (hex, is_index) = if let Some(hex) = stem.strip_suffix(b".idx") {
            (hex, true)
        } else if let Some(hex) = stem.strip_suffix(b".pack") {
            (hex, false)
        } else {
            continue;
        };
        if hex.len() != 40
            || !hex
                .iter()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
        {
            continue;
        }
        let id = ObjectId::from_hex(hex).map_err(|_| ReaderError::InvalidPack)?;
        let size = directory.check_regular_entry(entry.file_name())?;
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
    pairs
        .into_iter()
        .map(|(id, (index, size))| {
            if !index {
                return Err(ReaderError::PackUnavailable);
            }
            Ok((id, size.ok_or(ReaderError::PackUnavailable)?))
        })
        .collect()
}

fn captured_file(
    directory: &AuthorizedDirectory,
    name: &str,
    limit: usize,
    cancelled: &AtomicBool,
    capture: &mut ReadBudget,
) -> Result<Vec<u8>, ReaderError> {
    let bytes = capture
        .read(directory, Path::new(name), limit, cancelled)?
        .ok_or(ReaderError::PackUnavailable)?;
    capture.check(cancelled)?;
    Ok(bytes)
}

struct PackIndex {
    by_id: BTreeMap<ObjectId, u64>,
    by_offset: BTreeMap<u64, (ObjectId, u32)>,
}

fn parse_index(
    bytes: &[u8],
    pack_id: ObjectId,
    pack_size: u64,
    cancelled: &AtomicBool,
    capture: &ReadBudget,
) -> Result<PackIndex, ReaderError> {
    verify_checksum(bytes, cancelled, capture)?;
    if bytes.len() < 1072 || pack_size < 32 || !bytes.starts_with(b"\xfftOc\0\0\0\x02") {
        return Err(ReaderError::InvalidPack);
    }
    let file = index::File::from_data(bytes, PathBuf::new(), HashKind::Sha1)
        .map_err(|_| ReaderError::InvalidPack)?;
    if file.num_objects() > ENTRY_LIMIT {
        return Err(ReaderError::LimitExceeded);
    }
    if file.pack_checksum() != pack_id {
        return Err(ReaderError::InvalidPack);
    }
    let mut by_id = BTreeMap::new();
    let mut by_offset = BTreeMap::new();
    let mut counts = [0u32; 256];
    let mut previous = None;
    for entry in file.iter() {
        capture.check(cancelled)?;
        if previous.is_some_and(|id| id >= entry.oid)
            || entry.pack_offset < 12
            || entry.pack_offset >= pack_size - HASH_LEN as u64
        {
            return Err(ReaderError::InvalidPack);
        }
        previous = Some(entry.oid);
        counts[entry.oid.as_slice()[0] as usize] += 1;
        by_id.insert(entry.oid, entry.pack_offset);
        let crc = entry.crc32.ok_or(ReaderError::InvalidPack)?;
        if by_offset
            .insert(entry.pack_offset, (entry.oid, crc))
            .is_some()
        {
            return Err(ReaderError::InvalidPack);
        }
    }
    let mut cumulative = 0u32;
    for (count, actual) in counts.into_iter().zip(bytes[8..1032].chunks_exact(4)) {
        cumulative += count;
        if cumulative.to_be_bytes() != actual {
            return Err(ReaderError::InvalidPack);
        }
    }
    if (by_offset.is_empty() && pack_size != 32)
        || by_offset
            .first_key_value()
            .is_some_and(|(offset, _)| *offset != 12)
    {
        return Err(ReaderError::InvalidPack);
    }
    capture.check(cancelled)?;
    Ok(PackIndex { by_id, by_offset })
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
        .optional_pack_directory()?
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

struct CapturedPack {
    id: ObjectId,
    size: u64,
    index_bytes: usize,
    index: PackIndex,
    data: Option<data::File<Vec<u8>>>,
}

/// Verified packs captured by one operation. A `ReadBudget` owns this cache, so
/// it never outlives a comparison and never serves a different repository.
/// Standalone lookups use a fresh budget and therefore capture packs each time.
pub(super) struct PackCache {
    packs: Vec<CapturedPack>,
    pub(super) retained_limit: usize,
}

impl Default for PackCache {
    fn default() -> Self {
        Self {
            packs: Vec::new(),
            retained_limit: RETAINED_LIMIT,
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
        // known packs lack the object or its pack is no longer readable.
        let mut rescanned = false;
        loop {
            capture.check(cancelled)?;
            let found = self
                .packs
                .iter()
                .enumerate()
                .find_map(|(n, pack)| pack.index.by_id.get(&id).map(|offset| (n, *offset)));
            if let Some((position, offset)) = found {
                match self.load(position, directory, cancelled, capture) {
                    Err(ReaderError::PackUnavailable) if !rescanned => {}
                    Err(error) => return Err(error),
                    Ok(()) => {
                        let pack = &self.packs[position];
                        let data = pack.data.as_ref().ok_or(ReaderError::PackUnavailable)?;
                        return reconstruct(data, &pack.index, offset, limit, cancelled, capture);
                    }
                }
            } else if rescanned {
                return Err(ReaderError::MissingObject);
            }
            self.scan(directory, cancelled, capture)?;
            rescanned = true;
        }
    }

    /// Replace the known packs with the current listing, keeping captures of
    /// unchanged packs. A failed scan leaves nothing that could be mistaken for
    /// a complete listing.
    fn scan(
        &mut self,
        directory: &AuthorizedDirectory,
        cancelled: &AtomicBool,
        capture: &mut ReadBudget,
    ) -> Result<(), ReaderError> {
        let mut known = std::mem::take(&mut self.packs);
        let mut packs = Vec::new();
        let mut total = 0;
        for (id, size) in names(directory, cancelled, capture)? {
            let pack = match known.iter().position(|p| p.id == id && p.size == size) {
                Some(position) => known.swap_remove(position),
                None => {
                    let bytes = captured_file(
                        directory,
                        &format!("pack-{id}.idx"),
                        INDEX_LIMIT.min(INDEX_TOTAL_LIMIT - total),
                        cancelled,
                        capture,
                    )?;
                    CapturedPack {
                        id,
                        size,
                        index_bytes: bytes.len(),
                        index: parse_index(&bytes, id, size, cancelled, capture)?,
                        data: None,
                    }
                }
            };
            budget(&mut total, pack.index_bytes, INDEX_TOTAL_LIMIT)?;
            packs.push(pack);
        }
        self.packs = packs;
        Ok(())
    }

    /// Capture and verify the selected pack unless this operation already holds it.
    fn load(
        &mut self,
        position: usize,
        directory: &AuthorizedDirectory,
        cancelled: &AtomicBool,
        capture: &mut ReadBudget,
    ) -> Result<(), ReaderError> {
        if self.packs[position].data.is_some() {
            return Ok(());
        }
        // Release other packs before reading, so that peak memory stays bounded.
        // Any repeated capture is charged to the operation's file budget again.
        let size = usize::try_from(self.packs[position].size)
            .ok()
            .filter(|size| *size <= PACK_LIMIT)
            .ok_or(ReaderError::LimitExceeded)?;
        if self.retained_bytes().saturating_add(size) > self.retained_limit {
            for pack in &mut self.packs {
                pack.data = None;
            }
        }
        let pack = &mut self.packs[position];
        let bytes = captured_file(
            directory,
            &format!("pack-{}.pack", pack.id),
            size,
            cancelled,
            capture,
        )?;
        if bytes.len() as u64 != pack.size {
            return Err(ReaderError::PackUnavailable);
        }
        if verify_checksum(&bytes, cancelled, capture)? != pack.id {
            return Err(ReaderError::InvalidPack);
        }
        let data = data::File::from_data(bytes, PathBuf::new(), HashKind::Sha1)
            .map_err(|_| ReaderError::InvalidPack)?
            .with_alloc_limit_bytes(Some(ALLOCATION_LIMIT));
        let offsets = &pack.index.by_offset;
        if data.num_objects() as usize != offsets.len()
            || offsets.first_key_value().map(|(offset, _)| *offset) != Some(12)
            || offsets
                .last_key_value()
                .is_none_or(|(offset, _)| *offset >= data.pack_end() as u64)
        {
            return Err(ReaderError::InvalidPack);
        }
        pack.data = Some(data);
        Ok(())
    }

    pub(super) fn retained_bytes(&self) -> usize {
        self.packs
            .iter()
            .filter_map(|pack| pack.data.as_ref())
            .map(|data| data.data_len())
            .sum()
    }
}

struct ChainEntry {
    id: ObjectId,
    entry: data::Entry,
    end: u64,
    result_size: usize,
    base_size: Option<usize>,
}

/// Validate one indexed entry's range, checksum and canonical header.
fn entry_at<'a>(
    pack: &'a data::File<Vec<u8>>,
    index: &PackIndex,
    offset: u64,
) -> Result<(ObjectId, data::Entry, &'a [u8]), ReaderError> {
    let &(id, crc) = index
        .by_offset
        .get(&offset)
        .ok_or(ReaderError::InvalidPack)?;
    let end = index
        .by_offset
        .range((
            std::ops::Bound::Excluded(offset),
            std::ops::Bound::Unbounded,
        ))
        .next()
        .map_or(pack.pack_end() as u64, |(offset, _)| *offset);
    let bytes = pack
        .entry_slice(offset..end)
        .ok_or(ReaderError::InvalidPack)?;
    if pack.entry_crc32(offset, bytes.len()) != crc {
        return Err(ReaderError::InvalidPack);
    }
    let entry = data::Entry::from_bytes(bytes, offset, HashKind::Sha1)
        .map_err(|_| ReaderError::InvalidPack)?;
    let mut canonical = Vec::new();
    entry
        .header
        .write_to(entry.decompressed_size, &mut canonical)
        .map_err(|_| ReaderError::InvalidPack)?;
    if bytes.get(..entry.header_size()) != Some(canonical.as_slice()) || entry.data_offset >= end {
        return Err(ReaderError::InvalidPack);
    }
    let compressed = &bytes[entry.header_size()..];
    Ok((id, entry, compressed))
}

/// Follow a delta chain to its base object using only headers and the two sizes
/// that start each delta. No complete object or instruction payload is inflated,
/// so the size of the result is known before any work that depends on it.
fn chain(
    pack: &data::File<Vec<u8>>,
    index: &PackIndex,
    mut offset: u64,
    cancelled: &AtomicBool,
    capture: &ReadBudget,
) -> Result<(Vec<ChainEntry>, Kind), ReaderError> {
    let mut chain = Vec::<ChainEntry>::new();
    let mut visited = BTreeSet::new();
    loop {
        capture.check(cancelled)?;
        if !visited.insert(offset) {
            return Err(ReaderError::InvalidPack);
        }
        let (id, entry, compressed) = entry_at(pack, index, offset)?;
        capture.check(cancelled)?;
        let end = entry.data_offset + compressed.len() as u64;
        let base = match entry.header {
            Header::OfsDelta { base_distance } => Some(
                entry
                    .checked_base_pack_offset(base_distance)
                    .filter(|base| *base < offset)
                    .ok_or(ReaderError::InvalidPack)?,
            ),
            Header::RefDelta { base_id } => {
                Some(*index.by_id.get(&base_id).ok_or(ReaderError::InvalidPack)?)
            }
            _ => None,
        };
        let (base_size, result_size) = if base.is_some() {
            if chain.len() >= DELTA_LIMIT {
                return Err(ReaderError::LimitExceeded);
            }
            let mut sizes = [0; MAX_DELTA_HEADER];
            let mut sizes =
                inflate_prefix(compressed, &mut sizes).ok_or(ReaderError::InvalidPack)?;
            (Some(read_size(&mut sizes)?), read_size(&mut sizes)?)
        } else {
            let size =
                usize::try_from(entry.decompressed_size).map_err(|_| ReaderError::LimitExceeded)?;
            (None, size)
        };
        if chain
            .last()
            .is_some_and(|child| child.base_size != Some(result_size))
        {
            return Err(ReaderError::InvalidPack);
        }
        let kind = entry.header.as_kind();
        chain.push(ChainEntry {
            id,
            entry,
            end,
            result_size,
            base_size,
        });
        match (base, kind) {
            (Some(base), _) => offset = base,
            (None, Some(kind)) => return Ok((chain, kind)),
            (None, None) => return Err(ReaderError::InvalidPack),
        }
    }
}

fn reconstruct(
    pack: &data::File<Vec<u8>>,
    index: &PackIndex,
    offset: u64,
    limit: usize,
    cancelled: &AtomicBool,
    capture: &mut ReadBudget,
) -> Result<Located, ReaderError> {
    let (chain, kind) = chain(pack, index, offset, cancelled, capture)?;
    // The result decides. A larger base also makes this one object unavailable,
    // because rebuilding it would need a member above the same limit.
    let size = chain.first().ok_or(ReaderError::InvalidPack)?.result_size;
    if size > limit || chain.iter().any(|item| item.result_size > OBJECT_LIMIT) {
        return Ok(Located::TooLarge {
            kind,
            size: size as u64,
        });
    }
    let mut instruction_bytes = 0;
    let mut work = 0;
    let mut inflater = gix_zlib::Inflate::default();
    for item in &chain {
        capture.check(cancelled)?;
        let size = usize::try_from(item.entry.decompressed_size)
            .ok()
            .filter(|size| *size <= OBJECT_LIMIT)
            .ok_or(ReaderError::LimitExceeded)?;
        budget(&mut work, size, WORK_LIMIT)?;
        capture.work(size, cancelled)?;
        let mut payload = vec![0; size];
        let consumed = pack
            .decompress_entry(&item.entry, &mut inflater, &mut payload)
            .map_err(|_| ReaderError::InvalidPack)?;
        if item.entry.data_offset.checked_add(consumed as u64) != Some(item.end) {
            return Err(ReaderError::InvalidPack);
        }
        capture.check(cancelled)?;
        if item.base_size.is_some() {
            budget(&mut instruction_bytes, size, INSTRUCTION_LIMIT)?;
            validate_delta(&payload, cancelled, capture)?;
        }
    }
    // Bound the reconstruction work before handing the chain to Gitoxide.
    let mut cumulative = 0;
    let mut decoded = Vec::new();
    let largest = chain
        .iter()
        .map(|item| item.result_size)
        .max()
        .ok_or(ReaderError::InvalidPack)?;
    let allocation = if chain.len() > 1 {
        largest
            .checked_mul(2)
            .and_then(|n| n.checked_add(instruction_bytes))
            .ok_or(ReaderError::LimitExceeded)?
    } else {
        largest
    };
    if allocation > ALLOCATION_LIMIT {
        return Err(ReaderError::LimitExceeded);
    }
    let resolve = |id: &gix_hash::oid, _: &mut Vec<u8>| {
        chain
            .iter()
            .find(|entry| entry.id.as_ref() == id)
            .map(|entry| data::decode::entry::ResolvedBase::InPack(entry.entry.clone()))
    };
    for item in chain.iter().rev() {
        capture.check(cancelled)?;
        // Each decode may repeat its prefix. Charge all inflated and reconstructed bytes.
        budget(
            &mut cumulative,
            item.entry.decompressed_size as usize,
            WORK_LIMIT,
        )?;
        if item.base_size.is_some() {
            budget(&mut cumulative, item.result_size, WORK_LIMIT)?;
        }
        budget(&mut work, cumulative, WORK_LIMIT)?;
        capture.work(cumulative, cancelled)?;
    }
    decoded
        .try_reserve_exact(allocation)
        .map_err(|_| ReaderError::LimitExceeded)?;
    let mut result = None;
    for item in chain.iter().rev() {
        capture.check(cancelled)?;
        let outcome = pack
            .decode_entry(
                item.entry.clone(),
                &mut decoded,
                &mut inflater,
                &resolve,
                &mut gix_pack::cache::Never,
            )
            .map_err(|_| ReaderError::InvalidPack)?;
        capture.check(cancelled)?;
        if decoded.len() != item.result_size
            || gix_object::compute_hash(HashKind::Sha1, outcome.kind, &decoded)
                .map_err(|_| ReaderError::InvalidPack)?
                != item.id
        {
            return Err(ReaderError::InvalidPack);
        }
        capture.check(cancelled)?;
        result = Some((item.id, outcome.kind));
    }
    let (id, kind) = result.ok_or(ReaderError::InvalidPack)?;
    gix_object::ObjectRef::from_bytes(&decoded, kind, HashKind::Sha1)
        .map_err(|_| ReaderError::InvalidObject)?;
    capture.check(cancelled)?;
    let object = GitObject {
        id,
        kind,
        data: decoded.into_boxed_slice().into_vec(),
    };
    capture.check(cancelled)?;
    Ok(Located::Object(object))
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

// Validate instructions without implementing reconstruction. Gitoxide performs the actual copy/insert.
fn validate_delta(
    mut bytes: &[u8],
    cancelled: &AtomicBool,
    capture: &ReadBudget,
) -> Result<(), ReaderError> {
    let base_size = read_size(&mut bytes)?;
    let result_size = read_size(&mut bytes)?;
    let mut written = 0usize;
    while !bytes.is_empty() {
        capture.check(cancelled)?;
        let command = take_byte(&mut bytes)?;
        let size = if command & 128 != 0 {
            let mut offset = 0usize;
            let mut size = 0usize;
            for i in 0..4 {
                if command & (1 << i) != 0 {
                    offset |= usize::from(take_byte(&mut bytes)?) << (8 * i);
                }
            }
            for i in 0..3 {
                if command & (16 << i) != 0 {
                    size |= usize::from(take_byte(&mut bytes)?) << (8 * i);
                }
            }
            if size == 0 {
                size = 65536;
            }
            if offset.checked_add(size).is_none_or(|end| end > base_size) {
                return Err(ReaderError::InvalidPack);
            }
            size
        } else {
            let size = usize::from(command);
            if size == 0 {
                return Err(ReaderError::InvalidPack);
            }
            bytes = bytes.get(size..).ok_or(ReaderError::InvalidPack)?;
            size
        };
        written = written
            .checked_add(size)
            .filter(|n| *n <= result_size)
            .ok_or(ReaderError::InvalidPack)?;
    }
    if written != result_size {
        return Err(ReaderError::InvalidPack);
    }
    capture.check(cancelled)?;
    Ok(())
}
