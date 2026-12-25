//! US-027: the cost of a lookup follows the objects it needs and the size of the
//! index, not the size of the pack or of the history.
use super::*;
use std::os::unix::fs::FileExt;

const MIB: usize = 1024 * 1024;

fn stored_blob(data: &[u8]) -> (ObjectId, Vec<u8>) {
    let mut bytes = Vec::new();
    let (id, _) = append_blob(&mut bytes, data);
    (id, bytes)
}

fn ofs_delta(base_distance: usize) -> Header {
    Header::OfsDelta {
        base_distance: base_distance as u64,
    }
}

/// Checksum of one stored entry, taken from Gitoxide rather than from the reader.
fn crc(stored: &[u8]) -> u32 {
    let pack = [start_pack(1).as_slice(), stored, &[0; 20]].concat();
    gix_pack::data::File::from_data(pack, PathBuf::new(), HashKind::Sha1)
        .unwrap()
        .entry_crc32(12, stored.len())
}

/// Write a pack of `size` bytes with holes between its entries, so that it uses
/// little disk space. An entry followed by a hole does not match its checksum.
fn write_sparse_pack(
    repo: &Repo,
    entries: &[(ObjectId, u64, Vec<u8>)],
    size: u64,
) -> (PathBuf, PathBuf) {
    let id = ObjectId::from_bytes_or_panic(&[0x5a; 20]);
    let directory = repo.git.join("objects/pack");
    fs::create_dir_all(&directory).unwrap();
    let [pack, index] =
        ["pack", "idx"].map(|extension| directory.join(format!("pack-{id}.{extension}")));
    let file = fs::File::create(&pack).unwrap();
    file.set_len(size).unwrap();
    file.write_all_at(&start_pack(entries.len() as u32), 0)
        .unwrap();
    for (_, offset, stored) in entries {
        file.write_all_at(stored, *offset).unwrap();
    }
    file.write_all_at(id.as_slice(), size - 20).unwrap();
    let listed = entries.iter().map(|(id, at, bytes)| (*id, *at, crc(bytes)));
    fs::write(&index, index_bytes(id, listed.collect())).unwrap();
    (pack, index)
}

fn size_of(path: &Path) -> usize {
    fs::metadata(path).unwrap().len() as usize
}

// M1-07, SR-31, T-11: a pack above the previous limit costs only its index, its
// header and trailer, and the stored bytes of the objects that are used.
#[test]
fn lookups_in_a_huge_pack_read_only_the_needed_entries() {
    const SIZE: u64 = 5 << 30;
    let repo = Repo::new();
    let first = stored_blob(b"before the unused entry");
    let last = stored_blob(b"beyond 32-bit offsets");
    let unused = 12 + first.1.len() as u64;
    let entries = [
        (first.0, 12, first.1.clone()),
        (blob_id(b"unused"), unused, vec![0; 16]),
        (last.0, SIZE - 20 - last.1.len() as u64, last.1.clone()),
    ];
    let (_, index) = write_sparse_pack(&repo, &entries, SIZE);
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let mut budget = ReadBudget::comparison();
    let before = budget.files;
    for (id, body) in [
        (first.0, b"before the unused entry".as_slice()),
        (last.0, b"beyond 32-bit offsets"),
    ] {
        let object = reader.read_object_budgeted(id, &cancelled, &mut budget);
        assert_eq!(object.unwrap().data(), body);
    }
    assert_eq!(
        before - budget.files,
        CONFIG.len() + size_of(&index) + 12 + 20 + first.1.len() + last.1.len()
    );
}

// SR-31, T-11: each member of a chain is inflated, rebuilt and charged once.
#[test]
fn deep_chains_cost_linear_work() {
    const DEPTH: usize = 40;
    let repo = Repo::new();
    let mut body = vec![0; 256 * 1024];
    let mut bytes = start_pack(DEPTH as u32 + 1);
    let mut entries = vec![append_blob(&mut bytes, &body)];
    let mut work = body.len();
    for i in 1..=DEPTH as u8 {
        let base_id = entries.last().unwrap().0;
        *body.last_mut().unwrap() = i;
        let delta = copy_delta(body.len(), body.len(), Some(i));
        work += delta.len() + body.len();
        let header = Header::RefDelta { base_id };
        entries.push(append_entry(&mut bytes, blob_id(&body), header, &delta));
    }
    write_pack(&repo, bytes, &entries);
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    for (allowed, complete) in [(work, true), (work - 1, false)] {
        let mut budget = ReadBudget::comparison();
        budget.work = allowed;
        let object = reader.read_object_budgeted(blob_id(&body), &cancelled, &mut budget);
        if complete {
            assert_eq!(object.unwrap().data(), body);
            assert_eq!(budget.work, 0);
        } else {
            assert_eq!(object.unwrap_err(), ReaderError::LimitExceeded);
        }
    }
}

// SR-31: the size of the index is the limit, not a separate number of objects.
#[test]
fn indices_above_the_previous_object_count_are_read() {
    const COUNT: u32 = 100_001;
    let repo = Repo::new();
    let real = stored_blob(b"one of many");
    let mut entries = vec![(real.0, 12, crc(&real.1))];
    let start = 12 + real.1.len() as u64;
    entries.extend((1..COUNT).map(|n| {
        let mut id = [0; 20];
        id[..4].copy_from_slice(&n.wrapping_mul(2_654_435_761).to_be_bytes());
        let offset = start + u64::from(n - 1);
        (ObjectId::from_bytes_or_panic(&id), offset, 0)
    }));
    let mut pack = start_pack(COUNT);
    pack.extend_from_slice(&real.1);
    pack.resize(pack.len() + COUNT as usize - 1, 0);
    let (path, index) = write_pack(&repo, pack, &[]);
    let id = checksum(&fs::read(path).unwrap()[..12 + real.1.len() + COUNT as usize - 1]);
    fs::write(index, index_bytes(id, entries)).unwrap();
    assert_eq!(read_packed(&repo, real.0).unwrap().data(), b"one of many");
    assert_eq!(
        read_packed(&repo, blob_id(b"missing")).unwrap_err(),
        ReaderError::MissingObject
    );
}

// SR-28, T-14: as in Git, damage is noticed in the entries that are used. The
// checksums of the entry and of the object both apply.
#[test]
fn damage_matters_only_in_used_entries() {
    let repo = Repo::new();
    let mut bytes = start_pack(2);
    let used = append_blob(&mut bytes, b"used");
    let damaged = append_blob(&mut bytes, b"damaged");
    let (path, _) = write_pack(&repo, bytes, &[used, damaged]);
    let mut bytes = fs::read(&path).unwrap();
    bytes[damaged.1 + 3] ^= 1;
    fs::write(&path, bytes).unwrap();
    assert_eq!(read_packed(&repo, used.0).unwrap().data(), b"used");
    assert_eq!(
        read_packed(&repo, damaged.0).unwrap_err(),
        ReaderError::InvalidPack
    );
}

// SR-31, T-11: the rest of an entry above the limit is not read, but everything
// that could be an honest small entry is verified.
#[test]
fn oversized_entries_are_recognised_from_their_first_bytes() {
    let size = OBJECT_LIMIT as u64 * 3;
    let id = blob_id(b"claimed");
    let entry = |declared: usize| {
        let mut stored = Vec::new();
        packed_header(3, declared, &mut stored);
        stored.extend_from_slice(&compress(b"start"));
        (id, 12, stored)
    };
    let cancelled = AtomicBool::new(false);
    let repo = Repo::new();
    let (_, index) = write_sparse_pack(&repo, &[entry(OBJECT_LIMIT + 1)], size);
    let reader = repo.open().unwrap();
    let mut budget = ReadBudget::comparison();
    (budget.files, budget.work) = (CONFIG.len() + size_of(&index) + 32 + 4096, 0);
    let located = reader.locate(id, OBJECT_LIMIT, &cancelled, &mut budget);
    assert!(
        matches!(located, Ok(Located::TooLarge { kind: Kind::Blob, size }) if size == OBJECT_LIMIT as u64 + 1)
    );
    assert_eq!(budget.files, 0);

    // A stored range this long cannot be an encoding of the declared size.
    let repo = Repo::new();
    let (_, index) = write_sparse_pack(&repo, &[entry(OBJECT_LIMIT)], size);
    let reader = repo.open().unwrap();
    for limit in [0, OBJECT_LIMIT] {
        let mut budget = ReadBudget::comparison();
        budget.files = CONFIG.len() + size_of(&index) + 32 + 4096;
        assert!(matches!(
            reader.locate(id, limit, &cancelled, &mut budget),
            Err(ReaderError::InvalidPack)
        ));
    }
}

/// One reference, after a comment that fills the file up to `len` bytes.
fn packed_refs(len: usize) -> Vec<u8> {
    let reference = format!("{} refs/tags/v1\n", "1".repeat(40));
    let comment = "# pack-refs with: peeled ";
    let fill = len - reference.len() - comment.len() - 1;
    [comment, &" ".repeat(fill), "\n", &reference]
        .concat()
        .into()
}

// M1-07, SR-31: metadata is read and charged once while it stays the same.
#[test]
fn unchanged_metadata_is_read_once_per_operation() {
    let repo = Repo::new();
    let ids = [b"first".as_slice(), b"second"].map(|body| repo.write_object(Kind::Blob, body));
    write_ref(&repo, "packed-refs", &packed_refs(2 * MIB));
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let mut budget = ReadBudget::comparison();
    let mut charged = |id| {
        let before = budget.files;
        reader
            .read_object_budgeted(id, &cancelled, &mut budget)
            .unwrap();
        before - budget.files - size_of(&repo.loose_path(id))
    };
    let refs = size_of(&repo.git.join("packed-refs"));
    assert_eq!(charged(ids[0]), CONFIG.len() + refs);
    assert_eq!(charged(ids[1]), 0);
    // A change is read again, together with everything it could affect.
    let config = [CONFIG, b"# comment\n"].concat();
    fs::write(repo.git.join("config"), &config).unwrap();
    assert_eq!(charged(ids[0]), config.len() + refs);
    assert_eq!(charged(ids[1]), 0);
}

#[test]
fn packed_refs_are_accepted_up_to_their_limit() {
    let repo = Repo::new();
    write_ref(&repo, "packed-refs", &packed_refs(8 * MIB));
    assert!(repo.open().is_ok());
    write_ref(&repo, "packed-refs", &packed_refs(8 * MIB + 1));
    expect_open_error(&repo, ReaderError::LimitExceeded);
}

// SR-25, SR-29, SR-38: recorded metadata never hides a change that makes the
// repository unsupported during an operation.
#[test]
fn metadata_that_becomes_unsupported_is_refused() {
    let id = "1".repeat(40);
    let supported = format!("{id} refs/heads/a/{id}\n");
    let replaced = format!("{id} refs/replace/{id}\n");
    let write = |path: &'static str, body: &str| {
        let body = body.to_owned();
        Box::new(move |repo: &Repo| write_ref(repo, path, body.as_bytes()))
    };
    let link = |path: &'static str| {
        Box::new(move |repo: &Repo| {
            let (path, saved) = (repo.git.join(path), repo.git.join("saved"));
            fs::rename(&path, &saved).unwrap();
            symlink(&saved, &path).unwrap();
        })
    };
    type Change = Box<dyn Fn(&Repo)>;
    let unsupported = ReaderError::UnsupportedMetadata;
    let unavailable = || ReaderError::Layout(LayoutError::Unavailable);
    let cases: [(Change, ReaderError); 10] = [
        (
            write(
                "config",
                // Of the same size as before.
                "[core]\nrepositoryformatversion = 0\nbare = true \n",
            ),
            ReaderError::UnsupportedMetadata,
        ),
        (
            write("config", "[core]\nrepositoryformatversion = 1\n"),
            // The configuration of the worktree still has version 0.
            ReaderError::UnsupportedMetadata,
        ),
        (
            write("config.worktree", "[include]\npath = other\n"),
            ReaderError::UnsupportedMetadata,
        ),
        (
            write("packed-refs", &replaced),
            ReaderError::UnsupportedMetadata,
        ),
        (
            write("packed-refs", "malformed\n"),
            ReaderError::InvalidPackedRefs,
        ),
        (
            write("objects/info/alternates", "other\n"),
            ReaderError::UnsupportedMetadata,
        ),
        (
            write("objects/info/http-alternates", "other\n"),
            ReaderError::UnsupportedMetadata,
        ),
        (write("refs/replace/any", ""), unsupported),
        (link("config"), unavailable()),
        (link("packed-refs"), unavailable()),
    ];
    for (number, (change, expected)) in cases.into_iter().enumerate() {
        let repo = Repo::new();
        let (object, ..) = single_blob_pack(&repo, b"content");
        write_ref(
            &repo,
            "config.worktree",
            b"[core]\nrepositoryformatversion = 0\n",
        );
        write_ref(&repo, "packed-refs", supported.as_bytes());
        let reader = repo.open().unwrap();
        let cancelled = AtomicBool::new(false);
        let mut budget = ReadBudget::comparison();
        let mut read = || {
            reader
                .read_object_budgeted(object, &cancelled, &mut budget)
                .map(|_| ())
        };
        assert_eq!((read(), read()), (Ok(()), Ok(())));
        change(&repo);
        for _ in 0..2 {
            assert_eq!(read().as_ref(), Err(&expected), "case {number}");
        }
    }
    // A file that appears is validated, and one that disappears is noticed.
    let repo = Repo::new();
    let (object, ..) = single_blob_pack(&repo, b"content");
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let mut budget = ReadBudget::comparison();
    let mut read = || {
        reader
            .read_object_budgeted(object, &cancelled, &mut budget)
            .map(|_| ())
    };
    assert_eq!(read(), Ok(()));
    write_ref(&repo, "packed-refs", replaced.as_bytes());
    assert_eq!(read(), Err(ReaderError::UnsupportedMetadata));
    fs::remove_file(repo.git.join("packed-refs")).unwrap();
    assert_eq!(read(), Ok(()));
    fs::remove_file(repo.git.join("config")).unwrap();
    assert_eq!(read(), Err(unavailable()));
}

// SR-31, T-11: both limits on index bytes apply exactly.
#[test]
fn index_limits_are_exact() {
    let defaults = ReadBudget::comparison().packs;
    assert_eq!(
        (defaults.index_limit, defaults.index_total_limit),
        (64 * MIB, 96 * MIB)
    );
    let repo = Repo::new();
    let (id, _, first) = single_blob_pack(&repo, b"first");
    let (_, _, second) = single_blob_pack(&repo, b"second");
    let size = size_of(&first);
    assert_eq!(size, size_of(&second));
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    for (index_limit, index_total_limit, accepted) in [
        (size, 2 * size, true),
        (size - 1, 2 * size, false),
        (size, 2 * size - 1, false),
    ] {
        let mut budget = ReadBudget::comparison();
        budget.packs.index_limit = index_limit;
        budget.packs.index_total_limit = index_total_limit;
        let result = reader.read_object_budgeted(id, &cancelled, &mut budget);
        match result {
            Ok(object) => assert!(accepted && object.data() == b"first"),
            Err(error) => assert!(!accepted && error == ReaderError::LimitExceeded),
        }
    }
}

// SR-31, T-14: every structural error in an index is found, although its
// checksum is right. An accepted index answers that the object is missing.
#[test]
fn malformed_indices_are_rejected() {
    const SIZE: u64 = 100;
    const END: u64 = SIZE - 20;
    let low = ObjectId::from_bytes_or_panic(&[1; 20]);
    let high = ObjectId::from_bytes_or_panic(&[[1].as_slice(), &[2; 19]].concat());
    let repo = Repo::new();
    let (_, path) = write_sparse_pack(&repo, &[], SIZE);
    let pack_id = ObjectId::from_bytes_or_panic(&[0x5a; 20]);
    let index = |entries: &[(ObjectId, u64)]| {
        index_bytes(pack_id, entries.iter().map(|e| (e.0, e.1, 0)).collect())
    };
    let edited = |at: usize, value: &[u8]| {
        let mut bytes = index(&[(low, 12), (high, 40)]);
        bytes.truncate(bytes.len() - 20);
        bytes[at..at + value.len()].copy_from_slice(value);
        let checksum = checksum(&bytes);
        [bytes.as_slice(), checksum.as_slice()].concat()
    };
    let (ids, offsets) = (1032, 1032 + 2 * 24);
    let reversed = [high.as_slice(), low.as_slice()].concat();
    let large = 0x8000_0000u32.to_be_bytes();
    let mut wrong_checksum = index(&[(low, 12), (high, 40)]);
    *wrong_checksum.last_mut().unwrap() ^= 1;
    // The older format holds pairs of offset and ID after the fan-out table.
    let mut version_1 = index(&[(low, 12)])[8..1032].to_vec();
    for part in [&[0, 0, 0, 12], low.as_slice(), pack_id.as_slice()] {
        version_1.extend_from_slice(part);
    }
    version_1.extend_from_slice(checksum(&version_1).as_slice());
    let malformed = ReaderError::InvalidPack;
    for (name, bytes, accepted) in [
        ("valid", index(&[(low, 12), (high, 40)]), true),
        ("last byte", index(&[(low, 12), (high, END - 1)]), true),
        ("in the trailer", index(&[(low, 12), (high, END)]), false),
        (
            "beyond 32 bits",
            index(&[(low, 12), (high, 1 << 40)]),
            false,
        ),
        ("largest", index(&[(low, 12), (high, u64::MAX)]), false),
        ("in the header", index(&[(low, 12), (high, 11)]), false),
        ("gap at the start", index(&[(low, 13), (high, 40)]), false),
        ("shared offset", index(&[(low, 12), (high, 12)]), false),
        ("repeated ID", index(&[(low, 12), (low, 40)]), false),
        ("unsorted IDs", edited(ids, &reversed), false),
        ("no entries", index(&[]), false),
        ("no 64-bit table", edited(offsets + 4, &large), false),
        ("fan-out", edited(8 + 4, &1u32.to_be_bytes()), false),
        ("other pack", edited(offsets + 8, &[8; 20]), false),
        ("other version", edited(7, &[3]), false),
        ("other signature", edited(0, &[0]), false),
        ("version 1", version_1, false),
        ("checksum", wrong_checksum, false),
    ] {
        fs::write(&path, bytes).unwrap();
        let expected = if accepted {
            &ReaderError::MissingObject
        } else {
            &malformed
        };
        let result = read_packed(&repo, blob_id(b"missing"));
        assert_eq!(&result.unwrap_err(), expected, "{name}");
    }
}

// SR-31, T-14: the ends of a selected pack must agree with its index, although
// the entry itself is valid.
#[test]
fn mismatched_pack_ends_are_rejected() {
    let repo = Repo::new();
    let (id, path, _) = single_blob_pack(&repo, b"fixture");
    let valid = fs::read(&path).unwrap();
    let end = valid.len();
    for (name, at, value) in [
        ("signature", 0, b'p'),
        ("version", 7, 4),
        ("count", 11, 2),
        ("large count", 8, 1),
        ("trailer", end - 20, !valid[end - 20]),
        ("end of trailer", end - 1, !valid[end - 1]),
    ] {
        let mut bytes = valid.clone();
        bytes[at] = value;
        fs::write(&path, bytes).unwrap();
        assert_eq!(
            read_packed(&repo, id).unwrap_err(),
            ReaderError::InvalidPack,
            "{name}"
        );
    }
    fs::write(&path, valid).unwrap();
    assert!(read_packed(&repo, id).is_ok());
}

// T-14: each member must match its own ID, even if the result would be right.
#[test]
fn every_rebuilt_member_is_verified() {
    for (listed, accepted) in [(b"hello".as_slice(), true), (b"other", false)] {
        let repo = Repo::new();
        let mut bytes = start_pack(2);
        let base = append_entry(&mut bytes, blob_id(listed), Header::Blob, b"hello");
        let header = ofs_delta(bytes.len() - base.1);
        let delta = [5, 6, 0x90, 5, 1, b'!'];
        let child = append_entry(&mut bytes, blob_id(b"hello!"), header, &delta);
        write_pack(&repo, bytes, &[base, child]);
        match read_packed(&repo, child.0) {
            Ok(object) => assert!(accepted && object.data() == b"hello!"),
            Err(error) => assert!(!accepted && error == ReaderError::InvalidPack),
        }
    }
}

// SR-31, T-14: the ID given for each result is the one that wrong instructions
// would produce if they were clamped, so only the instructions are at fault.
#[test]
fn delta_instructions_stay_within_both_sizes() {
    let copy = |offset: u32, size: u8| {
        let bytes = offset.to_le_bytes();
        [0x9f, bytes[0], bytes[1], bytes[2], bytes[3], size]
    };
    for (name, delta, result) in [
        (
            "end of the base",
            [&[5, 2], &copy(3, 2)[..]].concat(),
            b"lo".as_slice(),
        ),
        (
            "one byte too far",
            [&[5, 1], &copy(4, 2)[..]].concat(),
            b"o",
        ),
        ("after the base", [&[5, 0], &copy(5, 1)[..]].concat(), b""),
        (
            "far after the base",
            [&[5, 0], &copy(u32::MAX, 1)[..]].concat(),
            b"",
        ),
        ("default copy size", vec![5, 5, 0x80], b"hello"),
        ("copy above the result", vec![5, 4, 0x90, 5], b"hell"),
        (
            "insertion above the result",
            vec![5, 1, 2, b'x', b'y'],
            b"x",
        ),
        ("result not filled", vec![5, 2, 1, b'x'], b"x"),
        ("truncated insertion", vec![5, 2, 2, b'x'], b"x"),
        ("truncated copy", vec![5, 1, 0x91], b"h"),
        ("reserved instruction", vec![5, 1, 0, 1, b'x'], b"x"),
        ("smaller base", vec![4, 4, 0x90, 4], b"hell"),
        ("larger base", vec![6, 5, 0x90, 5], b"hello"),
    ] {
        let repo = Repo::new();
        let mut bytes = start_pack(2);
        let base = append_blob(&mut bytes, b"hello");
        let header = ofs_delta(bytes.len() - base.1);
        let id = blob_id(result);
        // The base and the result may be equal, but index entries may not.
        let id = if id == base.0 {
            blob_id(b"unlisted")
        } else {
            id
        };
        let child = append_entry(&mut bytes, id, header, &delta);
        write_pack(&repo, bytes, &[base, child]);
        match read_packed(&repo, id) {
            Ok(object) => assert!(name == "end of the base" && object.data() == result),
            Err(error) => {
                assert_ne!(name, "end of the base");
                assert_eq!(error, ReaderError::InvalidPack, "{name}");
            }
        }
    }
}

// SR-31, T-11: the depth limit is exact, for a lookup that needs the content and
// for one that needs only the size.
#[test]
fn chain_depth_limit_is_exact() {
    let repo = Repo::new();
    let mut bytes = start_pack(66);
    let mut entries = vec![append_blob(&mut bytes, &[0])];
    for i in 1..=65u8 {
        let header = ofs_delta(bytes.len() - entries.last().unwrap().1);
        entries.push(append_entry(
            &mut bytes,
            blob_id(&[i]),
            header,
            &[1, 1, 1, i],
        ));
    }
    write_pack(&repo, bytes, &entries);
    assert_eq!(read_packed(&repo, entries[64].0).unwrap().data(), [64]);
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    for limit in [0, OBJECT_LIMIT] {
        let mut budget = ReadBudget::comparison();
        assert!(matches!(
            reader.locate(entries[65].0, limit, &cancelled, &mut budget),
            Err(ReaderError::LimitExceeded)
        ));
    }
}

/// A chain whose base, instructions and results are all long.
fn long_chain(repo: &Repo) -> (ObjectId, Vec<u8>) {
    let mut body = noise(1, 100_000);
    let mut bytes = start_pack(3);
    let mut entries = vec![append_blob(&mut bytes, &body)];
    for seed in 2..4 {
        let inserted = noise(seed, 50_000);
        let mut delta = Vec::new();
        encode_size(body.len(), &mut delta);
        encode_size(body.len(), &mut delta);
        for chunk in inserted.chunks(100) {
            delta.push(chunk.len() as u8);
            delta.extend_from_slice(chunk);
        }
        let kept = body.len() - inserted.len();
        delta.push(0xf0);
        delta.extend_from_slice(&(kept as u32).to_le_bytes()[..3]);
        body = [&inserted, &body[..kept]].concat();
        let header = ofs_delta(bytes.len() - entries.last().unwrap().1);
        entries.push(append_entry(&mut bytes, blob_id(&body), header, &delta));
    }
    write_pack(repo, bytes, &entries);
    (entries[2].0, body)
}

// SR-31, SR-32, T-11: rebuilding stops at the first checkpoint after the
// deadline or a cancellation, and long entries have checkpoints inside them.
#[test]
fn deadline_and_cancellation_are_observed_while_rebuilding() {
    let repo = Repo::new();
    let (id, body) = long_chain(&repo);
    let reader = repo.open().unwrap();
    let cancelled = std::sync::Arc::new(AtomicBool::new(false));
    let read = || reader.read_object_budgeted(id, &cancelled, &mut ReadBudget::comparison());
    let (object, checks) = with_capture_clock(usize::MAX, read);
    assert_eq!(object.unwrap().data(), body);
    // Two deltas of 500 insertions each, and at least 15 blocks of output.
    assert!(checks > 1015, "{checks}");
    for at in (1..checks).step_by(7).chain([checks - 1]) {
        let (result, reads) = with_capture_clock(at, read);
        assert_eq!(result.unwrap_err(), ReaderError::DeadlineExceeded);
        assert_eq!(reads, at + 1);
    }
    // The clock is read after the flag, so the next checkpoint reports it.
    for at in (1..checks - 1).step_by(7) {
        let flag = std::sync::Arc::clone(&cancelled);
        let result = with_interrupt(at, move || flag.store(true, Ordering::Relaxed), read);
        assert_eq!(result.unwrap_err(), ReaderError::Cancelled);
        cancelled.store(false, Ordering::Relaxed);
    }
}

// SR-40, T-14: a repack at any moment of an operation gives the right content or
// an explicit error.
#[test]
fn repacking_at_every_checkpoint_is_safe() {
    let run = |at: Option<usize>| {
        let repo = Repo::new();
        let bodies = [noise(1, 6000), noise(2, 6000)];
        let mut bytes = start_pack(2);
        let entries = bodies.each_ref().map(|body| append_blob(&mut bytes, body));
        let old = write_pack(&repo, bytes, &entries);
        let reader = repo.open().unwrap();
        let read = || {
            let mut budget = ReadBudget::comparison();
            entries.map(|(id, _)| {
                reader.read_object_budgeted(id, &AtomicBool::new(false), &mut budget)
            })
        };
        let Some(at) = at else {
            let (results, checks) = with_capture_clock(usize::MAX, read);
            assert!(results.iter().all(Result::is_ok));
            return (0, checks);
        };
        // As Git does, write the new pack before removing the old one.
        let mut bytes = start_pack(2);
        let moved = [1, 0].map(|n: usize| append_blob(&mut bytes, &bodies[n]));
        let elsewhere = Repo::new();
        let new = write_pack(&elsewhere, bytes, &moved);
        let act = move || {
            for (new, old) in [(new.0, &old.0), (new.1, &old.1)] {
                fs::rename(&new, old.with_file_name(new.file_name().unwrap())).unwrap();
            }
            fs::remove_file(old.1).unwrap();
            fs::remove_file(old.0).unwrap();
        };
        let mut failed = 0;
        for (result, body) in with_interrupt(at, act, read).into_iter().zip(&bodies) {
            match result {
                Ok(object) => assert_eq!(object.data(), body),
                Err(_) => failed += 1,
            }
        }
        (failed, 0)
    };
    let (_, checks) = run(None);
    let failed: Vec<_> = (0..checks).filter(|&at| run(Some(at)).0 > 0).collect();
    assert!(failed.len() < checks / 4, "{failed:?} of {checks}");
}

// SR-31, T-11, T-14: whatever a pack or an index contains, a lookup gives the
// object with the requested ID or an error, within its budget. Checksums are
// corrected in most cases, so that the damage reaches the later checks.
#[test]
fn mutated_packs_give_the_right_object_or_an_error() {
    let repo = Repo::new();
    let mut bytes = start_pack(5);
    let base = append_blob(&mut bytes, b"hello, this is the base object");
    let header = ofs_delta(bytes.len() - base.1);
    let second = append_entry(
        &mut bytes,
        blob_id(b"hello!"),
        header,
        &[30, 6, 0x90, 5, 1, b'!'],
    );
    let third = append_entry(
        &mut bytes,
        blob_id(b"base hello!"),
        Header::RefDelta { base_id: second.0 },
        &[6, 11, 5, b'b', b'a', b's', b'e', b' ', 0x90, 6],
    );
    let entries = [
        base,
        second,
        third,
        append_blob(&mut bytes, &noise(5, 5000)),
        append_blob(&mut bytes, b""),
    ];
    let (pack_path, index_path) = write_pack(&repo, bytes, &entries);
    let [pack, index] = [&pack_path, &index_path].map(|path| fs::read(path).unwrap());
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let mut state = 27u64;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    let (mut right, mut failed) = (0, 0);
    for round in 0..1500 {
        let (mut pack, mut index) = (pack.clone(), index.clone());
        let in_index = round % 3 == 0;
        for _ in 0..=random(3) {
            let target = if in_index { &mut index } else { &mut pack };
            // Mostly the small entries, where a byte matters more.
            let range = if random(4) > 0 && !in_index {
                150
            } else {
                target.len()
            };
            let at = random(range);
            target[at] = match random(4) {
                0 => target[at] ^ (1 << random(8)),
                1 => [0, 1, 0x7f, 0x80, 0xff][random(5)],
                _ => random(256) as u8,
            };
        }
        if round % 5 != 0 {
            index.truncate(index.len() - 20);
            if !in_index {
                let mut sorted = entries;
                sorted.sort_by_key(|entry| entry.0);
                for (n, (_, offset)) in sorted.iter().enumerate() {
                    let ends = entries.iter().map(|entry| entry.1);
                    let end = ends.filter(|end| end > offset).min();
                    let end = end.unwrap_or(pack.len() - 20);
                    let at = 1032 + 5 * 20 + 4 * n;
                    index[at..at + 4].copy_from_slice(&crc(&pack[*offset..end]).to_be_bytes());
                }
            }
            index.extend_from_slice(checksum(&index).as_slice());
        }
        fs::write(&pack_path, pack).unwrap();
        fs::write(&index_path, index).unwrap();
        for (id, _) in entries {
            for limit in [0, OBJECT_LIMIT] {
                let mut budget = ReadBudget::comparison();
                (budget.files, budget.work) = (64 * 1024, 64 * 1024);
                match reader.locate(id, limit, &cancelled, &mut budget) {
                    Ok(Located::Object(object)) => {
                        let actual =
                            gix_object::compute_hash(HashKind::Sha1, object.kind(), object.data());
                        assert!(object.id() == id && actual.unwrap() == id);
                        right += 1;
                    }
                    // Only a size, which a corrected checksum confirms.
                    Ok(Located::TooLarge { .. }) => (),
                    Err(_) => failed += 1,
                }
            }
        }
    }
    assert!(
        right > 500 && failed > 5000,
        "{right} right, {failed} failed"
    );
}

// SR-31, T-11: instructions stop at the declared result and cannot themselves
// exceed the object limit, whatever their number.
#[test]
fn excessive_delta_instructions_are_not_followed() {
    let repo = Repo::new();
    let mut bytes = start_pack(3);
    let base = append_blob(&mut bytes, b"hello");
    let header = Header::RefDelta { base_id: base.0 };
    let endless = [&[5, 1], [1, b'x'].repeat(5000).as_slice()].concat();
    let endless = append_entry(&mut bytes, blob_id(b"x"), header, &endless);
    // One insertion of two bytes, and all others of one.
    let body = vec![b'x'; OBJECT_LIMIT / 2 - 1];
    let mut long = vec![5];
    encode_size(body.len(), &mut long);
    long.extend_from_slice(&[2, b'x', b'x']);
    long.extend_from_slice(&[1, b'x'].repeat(body.len() - 2));
    assert_eq!(long.len(), OBJECT_LIMIT + 1);
    let long = append_entry(&mut bytes, blob_id(&body), header, &long);
    write_pack(&repo, bytes, &[base, endless, long]);
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let (result, checks) = with_capture_clock(usize::MAX, || {
        reader.read_object_budgeted(endless.0, &cancelled, &mut ReadBudget::comparison())
    });
    assert_eq!(result.unwrap_err(), ReaderError::InvalidPack);
    assert!(checks < 200, "{checks}");
    let mut budget = ReadBudget::comparison();
    let before = budget.work;
    assert_eq!(
        reader
            .read_object_budgeted(long.0, &cancelled, &mut budget)
            .unwrap_err(),
        ReaderError::LimitExceeded
    );
    // Only the base was inflated.
    assert_eq!(before - budget.work, b"hello".len());
}

#[test]
fn packs_and_entries_without_content_are_rejected() {
    let repo = Repo::new();
    let (id, path, _) = single_blob_pack(&repo, b"fixture");
    let valid = fs::read(&path).unwrap();
    for size in [0, 11, 19, 20, 31, 32] {
        fs::write(&path, &valid[..size]).unwrap();
        assert_eq!(
            read_packed(&repo, id).unwrap_err(),
            ReaderError::InvalidPack,
            "{size}"
        );
    }
    // An entry with only a header cannot claim to be too large.
    let repo = Repo::new();
    let mut bytes = start_pack(1);
    packed_header(3, OBJECT_LIMIT + 1, &mut bytes);
    write_pack(&repo, bytes, &[(id, 12)]);
    assert_eq!(
        read_packed(&repo, id).unwrap_err(),
        ReaderError::InvalidPack
    );
}

// SR-31: both sides of any one supported file fit the work budget. Each side
// inflates and rebuilds at most 64 deltas and their base, each within the limit.
#[test]
fn the_work_budget_admits_the_deepest_chains_of_one_file() {
    let side = 65 * 2 * OBJECT_LIMIT;
    assert!(ReadBudget::load().work >= 2 * side);
    assert!(ReadBudget::comparison().work >= 2 * side);
}
