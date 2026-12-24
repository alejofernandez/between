use super::super::pack;
use super::*;
use gix_pack::data::entry::Header;

fn checksum(data: &[u8]) -> ObjectId {
    let mut hash = gix_hash::hasher(HashKind::Sha1);
    hash.update(data);
    hash.try_finalize().unwrap()
}

fn packed_header(kind: u8, size: usize, out: &mut Vec<u8>) {
    let mut size = size;
    let mut first = (kind << 4) | (size & 15) as u8;
    size >>= 4;
    if size != 0 {
        first |= 128;
    }
    out.push(first);
    while size != 0 {
        let mut next = (size & 127) as u8;
        size >>= 7;
        if size != 0 {
            next |= 128;
        }
        out.push(next);
    }
}

pub(crate) fn write_pack(
    repo: &Repo,
    pack: Vec<u8>,
    entries: &[(ObjectId, usize)],
) -> (PathBuf, PathBuf) {
    let mut pack = pack;
    let pack_id = checksum(&pack);
    pack.extend_from_slice(pack_id.as_slice());
    let file =
        gix_pack::data::File::from_data(pack.as_slice(), PathBuf::new(), HashKind::Sha1).unwrap();
    let mut index_entries = Vec::new();
    for (n, &(id, offset)) in entries.iter().enumerate() {
        let end = entries.get(n + 1).map_or(file.pack_end(), |e| e.1);
        index_entries.push((id, offset, file.entry_crc32(offset as u64, end - offset)));
    }
    index_entries.sort_by_key(|e| e.0);
    let mut index = b"\xfftOc\0\0\0\x02".to_vec();
    for byte in 0..=255 {
        let count = index_entries
            .iter()
            .filter(|e| e.0.as_slice()[0] <= byte)
            .count() as u32;
        index.extend_from_slice(&count.to_be_bytes());
    }
    for entry in &index_entries {
        index.extend_from_slice(entry.0.as_slice());
    }
    for entry in &index_entries {
        index.extend_from_slice(&entry.2.to_be_bytes());
    }
    for entry in &index_entries {
        index.extend_from_slice(&(entry.1 as u32).to_be_bytes());
    }
    index.extend_from_slice(pack_id.as_slice());
    index.extend_from_slice(checksum(&index).as_slice());
    let dir = repo.git.join("objects/pack");
    fs::create_dir_all(&dir).unwrap();
    let pack_path = dir.join(format!("pack-{pack_id}.pack"));
    let idx_path = dir.join(format!("pack-{pack_id}.idx"));
    fs::write(&pack_path, pack).unwrap();
    fs::write(&idx_path, index).unwrap();
    (pack_path, idx_path)
}

pub(crate) fn start_pack(count: u32) -> Vec<u8> {
    let mut pack = b"PACK\0\0\0\x02".to_vec();
    pack.extend_from_slice(&count.to_be_bytes());
    pack
}

pub(crate) fn append_blob(pack: &mut Vec<u8>, data: &[u8]) -> (ObjectId, usize) {
    let offset = pack.len();
    packed_header(3, data.len(), pack);
    pack.extend_from_slice(&compress(data));
    (
        gix_object::compute_hash(HashKind::Sha1, Kind::Blob, data).unwrap(),
        offset,
    )
}

#[test]
fn reads_packed_binary_blob() {
    let repo = Repo::new();
    let body = b"packed\0\xfffixture";
    let mut pack = start_pack(1);
    let entry = append_blob(&mut pack, body);
    write_pack(&repo, pack, &[entry]);
    let object = repo
        .open()
        .unwrap()
        .read_object(entry.0, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(object.id(), entry.0);
    assert_eq!(object.kind(), Kind::Blob);
    assert_eq!(object.data(), body);
}

pub(crate) fn append_entry(
    pack: &mut Vec<u8>,
    id: ObjectId,
    header: Header,
    payload: &[u8],
) -> (ObjectId, usize) {
    let offset = pack.len();
    header.write_to(payload.len() as u64, pack).unwrap();
    pack.extend_from_slice(&compress(payload));
    (id, offset)
}

fn blob_id(data: &[u8]) -> ObjectId {
    gix_object::compute_hash(HashKind::Sha1, Kind::Blob, data).unwrap()
}

fn read_packed(repo: &Repo, id: ObjectId) -> Result<GitObject, ReaderError> {
    repo.open()?.read_object(id, &AtomicBool::new(false))
}

// SR-28, SR-31, T-14: use indexed, verified raw object content for all four kinds.
#[test]
fn reads_all_packed_object_kinds_and_empty_blob() {
    let repo = Repo::new();
    let mut pack = start_pack(4);
    let blob = [];
    let mut tree = b"100644 file\0".to_vec();
    tree.extend_from_slice(blob_id(&blob).as_slice());
    let tree_id = gix_object::compute_hash(HashKind::Sha1, Kind::Tree, &tree).unwrap();
    let commit = format!(
        "tree {tree_id}\nauthor Fixture <fixture@example.invalid> 0 +0000\ncommitter Fixture <fixture@example.invalid> 0 +0000\n\nfixture\n"
    );
    let commit_id =
        gix_object::compute_hash(HashKind::Sha1, Kind::Commit, commit.as_bytes()).unwrap();
    let tag = format!(
        "object {commit_id}\ntype commit\ntag fixture\ntagger Fixture <fixture@example.invalid> 0 +0000\n\nfixture\n"
    );
    let cases = [
        (Kind::Blob, Header::Blob, blob.as_slice()),
        (Kind::Tree, Header::Tree, &tree),
        (Kind::Commit, Header::Commit, commit.as_bytes()),
        (Kind::Tag, Header::Tag, tag.as_bytes()),
    ];
    let entries: Vec<_> = cases
        .iter()
        .map(|(kind, header, bytes)| {
            append_entry(
                &mut pack,
                gix_object::compute_hash(HashKind::Sha1, *kind, bytes).unwrap(),
                *header,
                bytes,
            )
        })
        .collect();
    write_pack(&repo, pack, &entries);
    for (entry, (kind, _, bytes)) in entries.iter().zip(cases) {
        let object = read_packed(&repo, entry.0).unwrap();
        assert_eq!(object.kind(), kind);
        assert_eq!(object.data(), bytes);
    }
}

#[test]
fn reads_offset_and_forward_reference_delta_chain() {
    let repo = Repo::new();
    let mut pack = start_pack(3);
    let last = append_entry(
        &mut pack,
        blob_id(b"hello!?"),
        Header::RefDelta {
            base_id: blob_id(b"hello!"),
        },
        &[6, 7, 0x90, 6, 1, b'?'],
    );
    let base = append_blob(&mut pack, b"hello");
    let distance = (pack.len() - base.1) as u64;
    let middle = append_entry(
        &mut pack,
        blob_id(b"hello!"),
        Header::OfsDelta {
            base_distance: distance,
        },
        &[5, 6, 0x90, 5, 1, b'!'],
    );
    write_pack(&repo, pack, &[last, base, middle]);
    for (id, bytes) in [
        (last.0, b"hello!?".as_slice()),
        (middle.0, b"hello!"),
        (base.0, b"hello"),
    ] {
        let object = read_packed(&repo, id).unwrap();
        assert_eq!(object.data(), bytes);
        assert_eq!(object.id(), id);
        assert_eq!(object.kind(), Kind::Blob);
    }
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    // Initial inflates cost 5 + 6 + 6. Repeated verification decodes
    // each prefix for 5, 17, and 30 work bytes respectively.
    let mut budget = ReadBudget {
        files: usize::MAX,
        work: 69,
        lookups: 1,
        deadline: None,
        packs: Default::default(),
    };
    assert_eq!(
        reader
            .read_object_budgeted(last.0, &cancelled, &mut budget)
            .unwrap()
            .data(),
        b"hello!?"
    );
    assert_eq!(budget.work, 0);
    let mut budget = ReadBudget {
        files: usize::MAX,
        work: 68,
        lookups: 1,
        deadline: None,
        packs: Default::default(),
    };
    assert_eq!(
        reader
            .read_object_budgeted(last.0, &cancelled, &mut budget)
            .unwrap_err(),
        ReaderError::LimitExceeded
    );
}

#[test]
fn loose_preference_and_missing_multiple_packs() {
    let repo = Repo::new();
    let id = blob_id(b"selected");
    let mut pack = start_pack(1);
    let entry = append_blob(&mut pack, b"other");
    write_pack(&repo, pack, &[entry]);
    let mut pack = start_pack(1);
    let entry = append_blob(&mut pack, b"selected");
    let (path, _) = write_pack(&repo, pack, &[entry]);
    assert_eq!(read_packed(&repo, id).unwrap().data(), b"selected");
    assert_eq!(
        read_packed(&repo, blob_id(b"missing")).unwrap_err(),
        ReaderError::MissingObject
    );
    repo.write_object(Kind::Blob, b"selected");
    fs::write(&path, b"corrupt pack").unwrap();
    assert_eq!(read_packed(&repo, id).unwrap().data(), b"selected");
    repo.write_compressed(id, b"corrupt loose");
    assert_eq!(
        read_packed(&repo, id).unwrap_err(),
        ReaderError::InvalidObject
    );
    let empty = Repo::new();
    assert_eq!(
        read_packed(&empty, id).unwrap_err(),
        ReaderError::MissingObject
    );
}

fn rewrite_index(path: &Path, edit: impl FnOnce(&mut Vec<u8>)) {
    let mut bytes = fs::read(path).unwrap();
    bytes.truncate(bytes.len() - 20);
    edit(&mut bytes);
    bytes.extend_from_slice(checksum(&bytes).as_slice());
    fs::write(path, bytes).unwrap();
}

#[test]
fn rejects_pack_index_checksums_and_index_structure() {
    for case in 0..9 {
        let repo = Repo::new();
        let mut pack = start_pack(if case == 8 { 2 } else { 1 }); // 8: header count
        let entry = append_blob(&mut pack, b"fixture");
        let (path, index) = write_pack(&repo, pack, &[entry]);
        match case {
            0 => {
                let mut bytes = fs::read(path.clone()).unwrap();
                bytes[12] ^= 1;
                fs::write(path, bytes).unwrap();
            }
            1 => {
                let mut bytes = fs::read(index.clone()).unwrap();
                bytes[1032] ^= 1;
                fs::write(index, bytes).unwrap();
            }
            2 => rewrite_index(&index, |bytes| bytes[1052] ^= 1), // entry CRC
            3 => rewrite_index(&index, |bytes| {
                bytes[1056..1060].copy_from_slice(&0u32.to_be_bytes())
            }),
            4 => rewrite_index(&index, |bytes| {
                let n = bytes.len();
                bytes[n - 20] ^= 1;
            }), // pair checksum
            5 => rewrite_index(&index, |bytes| bytes[8..1032].fill(0)), // fanout
            6 => rewrite_index(&index, |bytes| bytes[..8].fill(0)),     // unsupported index
            7 => {
                let mut bytes = fs::read(&path).unwrap();
                *bytes.last_mut().unwrap() ^= 1;
                fs::write(path, bytes).unwrap();
            } // pack trailer only
            8 => {}
            _ => unreachable!(),
        }
        assert_eq!(
            read_packed(&repo, entry.0).unwrap_err(),
            ReaderError::InvalidPack
        );
    }
}

#[test]
fn rejects_malformed_entry_size_and_trailing_compressed_data() {
    let id = blob_id(b"fixture");
    for case in 0..3 {
        let repo = Repo::new();
        let mut pack = start_pack(1);
        let offset = pack.len();
        match case {
            0 => {
                packed_header(3, 8, &mut pack);
                pack.extend_from_slice(&compress(b"fixture"));
            }
            1 => {
                packed_header(3, 7, &mut pack);
                pack.extend_from_slice(&compress(b"fixture"));
                pack.push(0);
            }
            2 => {
                pack.extend_from_slice(&[0xb7, 0]);
                pack.extend_from_slice(&compress(b"fixture"));
            }
            _ => unreachable!(),
        }
        write_pack(&repo, pack, &[(id, offset)]);
        assert_eq!(
            read_packed(&repo, id).unwrap_err(),
            ReaderError::InvalidPack
        );
    }
}

#[test]
fn rejects_missing_cycle_invalid_delta_and_wrong_base_id() {
    for case in 0..6 {
        let repo = Repo::new();
        let mut pack = start_pack(2);
        let good = blob_id(b"hello");
        let target = blob_id(b"hello!");
        let base = if case == 0 {
            append_entry(
                &mut pack,
                good,
                Header::RefDelta { base_id: target },
                &[6, 5, 0x90, 5],
            )
        } else if case == 1 {
            append_entry(&mut pack, good, Header::Blob, b"other")
        } else {
            append_blob(&mut pack, b"hello")
        };
        let payload: &[u8] = match case {
            3 => &[5, 6, 0x90, 7],
            4 => &[5, 6, 0x90, 5, 1, b'!', 0],
            5 => &[4, 6, 0x90, 4, 2, b'!', b'!'],
            _ => &[5, 6, 0x90, 5, 1, b'!'],
        };
        let delta = append_entry(
            &mut pack,
            target,
            Header::RefDelta {
                base_id: if case == 2 { blob_id(b"missing") } else { good },
            },
            payload,
        );
        write_pack(&repo, pack, &[base, delta]);
        assert_eq!(
            read_packed(&repo, target).unwrap_err(),
            ReaderError::InvalidPack
        );
    }
}

#[test]
fn rejects_depth_size_and_cancelled_requests() {
    let repo = Repo::new();
    let mut pack = start_pack(66);
    let mut entries = vec![append_blob(&mut pack, &[0])];
    for i in 1..=65u8 {
        entries.push(append_entry(
            &mut pack,
            blob_id(&[i]),
            Header::RefDelta {
                base_id: entries.last().unwrap().0,
            },
            &[1, 1, 1, i],
        ));
    }
    let id = entries.last().unwrap().0;
    write_pack(&repo, pack, &entries);
    assert_eq!(
        read_packed(&repo, id).unwrap_err(),
        ReaderError::LimitExceeded
    );
    assert_eq!(
        repo.open()
            .unwrap()
            .read_object(id, &AtomicBool::new(true))
            .unwrap_err(),
        ReaderError::Cancelled
    );
    let repo = Repo::new();
    let mut pack = start_pack(1);
    let offset = pack.len();
    packed_header(3, OBJECT_LIMIT + 1, &mut pack);
    pack.extend_from_slice(&compress(b"fixture"));
    write_pack(&repo, pack, &[(id, offset)]);
    assert_eq!(
        read_packed(&repo, id).unwrap_err(),
        ReaderError::ObjectTooLarge
    );
}

#[test]
fn rejects_unsafe_pack_entries_and_keeps_captured_pack_directory() {
    let repo = Repo::new();
    let mut pack = start_pack(1);
    let entry = append_blob(&mut pack, b"fixture");
    let (path, index) = write_pack(&repo, pack, &[entry]);
    let saved = repo.git.join("saved");
    fs::rename(&path, &saved).unwrap();
    assert_eq!(
        read_packed(&repo, entry.0).unwrap_err(),
        ReaderError::PackUnavailable
    );
    symlink(&saved, &path).unwrap();
    assert_eq!(
        read_packed(&repo, entry.0).unwrap_err(),
        ReaderError::Layout(LayoutError::Unavailable)
    );
    fs::remove_file(&path).unwrap();
    fs::hard_link(&saved, &path).unwrap();
    assert_eq!(
        read_packed(&repo, entry.0).unwrap_err(),
        ReaderError::Layout(LayoutError::Unavailable)
    );
    fs::remove_file(&path).unwrap();
    fs::rename(saved, &path).unwrap();
    let reader = repo.open().unwrap();
    let directory = reader.objects.optional_pack_directory().unwrap().unwrap();
    let old = index.parent().unwrap();
    let moved = repo.git.join("moved");
    fs::rename(old, &moved).unwrap();
    symlink(&moved, old).unwrap();
    assert_eq!(
        reader
            .read_object(entry.0, &AtomicBool::new(false))
            .unwrap_err(),
        ReaderError::Layout(LayoutError::Unavailable)
    );
    assert_eq!(
        pack::read_from_directory(&directory, entry.0, &AtomicBool::new(false))
            .unwrap()
            .data(),
        b"fixture"
    );
}

#[test]
fn reads_pack_from_granted_linked_metadata() {
    let repo = Repo::new();
    let mut bytes = start_pack(1);
    let entry = append_blob(&mut bytes, b"linked fixture");
    write_pack(&repo, bytes, &[entry]);
    let linked = Fixture::new();
    let git = repo.git.join("worktrees/linked");
    fs::create_dir_all(&git).unwrap();
    fs::write(
        linked.0.join(".git"),
        format!("gitdir: {}\n", git.display()),
    )
    .unwrap();
    fs::write(git.join("commondir"), b"../..\n").unwrap();
    fs::write(
        git.join("gitdir"),
        linked.0.join(".git").as_os_str().as_encoded_bytes(),
    )
    .unwrap();
    let layout = RepositoryLayout::authorize(RepositoryGrants {
        worktree: &linked.0,
        git_dir: Some(&git),
        common_dir: Some(&repo.git),
    })
    .unwrap();
    let reader = RepositoryReader::new(layout).unwrap();
    assert_eq!(
        reader
            .read_object(entry.0, &AtomicBool::new(false))
            .unwrap()
            .data(),
        b"linked fixture"
    );
}

#[test]
fn pack_directory_pair_and_index_budgets_are_enforced() {
    let repo = Repo::new();
    let directory = repo.git.join("objects/pack");
    fs::create_dir(&directory).unwrap();
    for i in 0..65 {
        fs::write(directory.join(format!("pack-{i:040x}.pack")), []).unwrap();
        fs::write(directory.join(format!("pack-{i:040x}.idx")), []).unwrap();
    }
    let id = blob_id(b"fixture");
    assert_eq!(
        read_packed(&repo, id).unwrap_err(),
        ReaderError::LimitExceeded
    );
    let repo = Repo::new();
    let mut bytes = start_pack(1);
    let entry = append_blob(&mut bytes, b"fixture");
    let (path, index) = write_pack(&repo, bytes, &[entry]);
    fs::OpenOptions::new()
        .write(true)
        .open(index)
        .unwrap()
        .set_len(8 * 1024 * 1024 + 1)
        .unwrap();
    assert_eq!(
        read_packed(&repo, id).unwrap_err(),
        ReaderError::LimitExceeded
    );
    fs::remove_file(path).unwrap();
    assert_eq!(
        read_packed(&repo, id).unwrap_err(),
        ReaderError::PackUnavailable
    );
}

fn encode_size(mut size: usize, out: &mut Vec<u8>) {
    loop {
        let byte = (size & 127) as u8;
        size >>= 7;
        out.push(if size != 0 { byte | 128 } else { byte });
        if size == 0 {
            break;
        }
    }
}

#[test]
fn repeated_reconstruction_work_is_bounded_before_decoding() {
    let repo = Repo::new();
    // Small delta instructions on a multi-megabyte base still entail large reconstruction work.
    let mut body = vec![0; 2 * 1024 * 1024];
    let mut bytes = start_pack(16);
    let mut entries = vec![append_blob(&mut bytes, &body)];
    for i in 1..16u8 {
        let previous = entries.last().unwrap().0;
        *body.last_mut().unwrap() = i;
        let mut delta = Vec::new();
        encode_size(body.len(), &mut delta);
        encode_size(body.len(), &mut delta);
        // Copy 2 MiB minus one from offset 0, then insert the changed last byte.
        delta.extend_from_slice(&[0xf0, 0xff, 0xff, 0x1f, 1, i]);
        entries.push(append_entry(
            &mut bytes,
            blob_id(&body),
            Header::RefDelta { base_id: previous },
            &delta,
        ));
    }
    write_pack(&repo, bytes, &entries);
    assert_eq!(
        read_packed(&repo, entries.last().unwrap().0).unwrap_err(),
        ReaderError::LimitExceeded
    );
}

#[test]
fn rejects_overflowing_pack_headers_and_offset_delta_zero() {
    let id = blob_id(b"fixture");
    for raw_header in [
        vec![0xb7, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x10],
        vec![0x67, 0],
    ] {
        let repo = Repo::new();
        let mut bytes = start_pack(1);
        let offset = bytes.len();
        bytes.extend_from_slice(&raw_header);
        bytes.extend_from_slice(&compress(b"fixture"));
        write_pack(&repo, bytes, &[(id, offset)]);
        assert_eq!(
            read_packed(&repo, id).unwrap_err(),
            ReaderError::InvalidPack
        );
    }
}

#[test]
fn reconstructs_deltas_with_empty_base_or_result() {
    for (base, result, instructions) in [
        (b"".as_slice(), b"x".as_slice(), &[0u8, 1, 1, b'x'][..]),
        (b"x", b"", &[1, 0][..]),
    ] {
        let repo = Repo::new();
        let mut bytes = start_pack(2);
        let base_entry = append_blob(&mut bytes, base);
        let target = append_entry(
            &mut bytes,
            blob_id(result),
            Header::RefDelta {
                base_id: base_entry.0,
            },
            instructions,
        );
        write_pack(&repo, bytes, &[base_entry, target]);
        assert_eq!(read_packed(&repo, target.0).unwrap().data(), result);
    }
}

#[test]
fn reads_pack_v3_and_checks_selected_pack_size() {
    let repo = Repo::new();
    let mut bytes = start_pack(1);
    bytes[7] = 3;
    let entry = append_blob(&mut bytes, b"version three fixture");
    let (path, _) = write_pack(&repo, bytes, &[entry]);
    assert_eq!(
        read_packed(&repo, entry.0).unwrap().data(),
        b"version three fixture"
    );
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    assert_eq!(
        read_packed(&repo, entry.0).unwrap_err(),
        ReaderError::LimitExceeded
    );
}

// M1-03, SR-31: packed commit and tag objects use the same verified endpoint reader.
#[test]
fn resolves_packed_commits_and_tag_with_aggregate_accounting() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let root_body = format!(
        "tree {tree}\nauthor Fixture <fixture@example.invalid> 1 +0000\ncommitter Fixture <fixture@example.invalid> 1 +0000\n\nroot\n"
    );
    let root =
        gix_object::compute_hash(HashKind::Sha1, Kind::Commit, root_body.as_bytes()).unwrap();
    let child_body = format!(
        "tree {tree}\nparent {root}\nauthor Fixture <fixture@example.invalid> 2 +0000\ncommitter Fixture <fixture@example.invalid> 2 +0000\n\nchild\n"
    );
    let child =
        gix_object::compute_hash(HashKind::Sha1, Kind::Commit, child_body.as_bytes()).unwrap();
    let tag_body = format!("object {child}\ntype commit\ntag fixture\n\nfixture\n");
    let tag = gix_object::compute_hash(HashKind::Sha1, Kind::Tag, tag_body.as_bytes()).unwrap();
    let mut pack_bytes = start_pack(3);
    let entries = [
        append_entry(&mut pack_bytes, root, Header::Commit, root_body.as_bytes()),
        append_entry(
            &mut pack_bytes,
            child,
            Header::Commit,
            child_body.as_bytes(),
        ),
        append_entry(&mut pack_bytes, tag, Header::Tag, tag_body.as_bytes()),
    ];
    let (pack_path, index_path) = write_pack(&repo, pack_bytes, &entries);
    write_ref(
        &repo,
        "packed-refs",
        format!("{root} refs/heads/main\n{tag} refs/tags/release\n").as_bytes(),
    );
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let result = reader
        .resolve_comparison(b"main", b"release", None, &cancelled)
        .unwrap();
    assert_eq!(result.effective_base.commit, root);
    assert_eq!(result.target.commit, child);
    // One operation captures the index and pack once. Every lookup still
    // revalidates and charges the repository metadata.
    let config_bytes = fs::metadata(repo.git.join("config")).unwrap().len() as usize;
    let refs_bytes = fs::metadata(repo.git.join("packed-refs")).unwrap().len() as usize;
    let captured = fs::metadata(pack_path).unwrap().len() as usize
        + fs::metadata(index_path).unwrap().len() as usize;
    let mut budget = ReadBudget {
        files: 2 * (config_bytes + refs_bytes) + captured,
        work: root_body.len() * 2 + child_body.len() * 2,
        lookups: 2,
        deadline: None,
        packs: Default::default(),
    };
    assert_eq!(
        reader
            .read_object_budgeted(root, &cancelled, &mut budget)
            .unwrap()
            .id(),
        root
    );
    assert_eq!(budget.files, config_bytes + refs_bytes);
    assert_eq!(budget.work, child_body.len() * 2);
    assert_eq!(
        reader
            .read_object_budgeted(child, &cancelled, &mut budget)
            .unwrap()
            .id(),
        child
    );
    assert_eq!((budget.files, budget.work, budget.lookups), (0, 0, 0));
    assert_eq!(
        reader
            .read_object_budgeted(tag, &cancelled, &mut budget)
            .unwrap_err(),
        ReaderError::LimitExceeded
    );
    let mut budget = ReadBudget {
        files: config_bytes + refs_bytes + captured - 1,
        work: root_body.len() * 2,
        lookups: 1,
        deadline: None,
        packs: Default::default(),
    };
    assert_eq!(
        reader
            .read_object_budgeted(root, &cancelled, &mut budget)
            .unwrap_err(),
        ReaderError::LimitExceeded
    );
    let mut budget = ReadBudget {
        files: config_bytes + refs_bytes + captured,
        work: root_body.len() * 2 - 1,
        lookups: 1,
        deadline: None,
        packs: Default::default(),
    };
    assert_eq!(
        reader
            .read_object_budgeted(root, &cancelled, &mut budget)
            .unwrap_err(),
        ReaderError::LimitExceeded
    );
}

// SR-28, SR-31: tree and blob captures use verified packed object chains.
#[test]
fn captures_packed_tree_and_delta_blob() {
    let repo = Repo::new();
    let mut pack = start_pack(3);
    let base = append_blob(&mut pack, b"hello");
    let result = append_entry(
        &mut pack,
        blob_id(b"hello!"),
        Header::RefDelta { base_id: base.0 },
        &[5, 6, 0x90, 5, 1, b'!'],
    );
    let mut tree = b"100644 file\0".to_vec();
    tree.extend_from_slice(result.0.as_slice());
    let tree_id = gix_object::compute_hash(HashKind::Sha1, Kind::Tree, &tree).unwrap();
    let tree_entry = append_entry(&mut pack, tree_id, Header::Tree, &tree);
    write_pack(&repo, pack, &[base, result, tree_entry]);
    let empty = commit(&repo, repo.write_object(Kind::Tree, b""), &[], "base", 1);
    let tip = commit(&repo, tree_id, &[empty], "packed", 1);
    let (empty, name) = (empty.to_string(), tip.to_string());
    let captured = repo
        .open()
        .unwrap()
        .capture_committed_comparison(
            empty.as_bytes(),
            name.as_bytes(),
            None,
            &AtomicBool::new(false),
        )
        .unwrap();
    assert_eq!(captured.target()[0].bytes(), Some(b"hello!".as_slice()));
    assert_eq!(captured.target()[0].id(), result.0);
}

#[test]
fn captures_packed_index_blob() {
    let repo = Repo::new();
    let body = b"packed staged\0\xff";
    let mut pack = start_pack(1);
    let entry = append_blob(&mut pack, body);
    write_pack(&repo, pack, &[entry]);
    let index = super::super::index::tests::index(2, &[(0o100644, entry.0, b"file", 0, None)], b"");
    fs::write(repo.git.join("index"), index).unwrap();
    let snapshot = repo
        .open()
        .unwrap()
        .capture_index(&AtomicBool::new(false))
        .unwrap();
    assert_eq!(snapshot[0].bytes(), Some(body.as_slice()));
    assert_eq!(snapshot[0].id(), entry.0);
}

// SR-31, SR-32: packed entries, including delta instructions, share the
// original capture deadline. A standalone lookup keeps its per-object policy.
#[test]
fn packed_delta_reads_share_capture_deadline() {
    let repo = Repo::new();
    let mut pack = start_pack(2);
    let base = append_blob(&mut pack, b"hello");
    let child = append_entry(
        &mut pack,
        blob_id(b"hello!"),
        Header::RefDelta { base_id: base.0 },
        &[5, 6, 0x90, 5, 1, b'!'],
    );
    write_pack(&repo, pack, &[base, child]);
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    assert_deadline(|| {
        reader.read_object_budgeted(child.0, &cancelled, &mut ReadBudget::comparison())
    });
    let (result, reads) = with_capture_clock(0, || reader.read_object(child.0, &cancelled));
    assert_eq!(result.unwrap().data(), b"hello!");
    assert_eq!(reads, 0);
}

/// Bytes that zlib cannot shrink, so file budgets reflect the pack size.
fn noise(seed: u32, len: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761) | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect()
}

// M1-07, SR-31: a fully packed comparison costs one pack capture, not one per object.
#[test]
fn packed_comparison_captures_each_pack_once() {
    const FILES: u32 = 24;
    let repo = Repo::new();
    let mut bytes = start_pack(FILES + 1);
    let mut entries: Vec<_> = (0..FILES)
        .map(|n| append_blob(&mut bytes, &noise(n + 1, 4096)))
        .collect();
    let mut tree = Vec::new();
    for (n, (id, _)) in entries.iter().enumerate() {
        tree.extend_from_slice(format!("100644 file{n:02}\0").as_bytes());
        tree.extend_from_slice(id.as_slice());
    }
    let tree_id = gix_object::compute_hash(HashKind::Sha1, Kind::Tree, &tree).unwrap();
    entries.push(append_entry(&mut bytes, tree_id, Header::Tree, &tree));
    let (pack_path, index_path) = write_pack(&repo, bytes, &entries);
    let empty = commit(&repo, repo.write_object(Kind::Tree, b""), &[], "base", 1).to_string();
    let tip = commit(&repo, tree_id, &[], "packed", 1).to_string();
    let captured = fs::metadata(pack_path).unwrap().len() as usize
        + fs::metadata(index_path).unwrap().len() as usize;
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let capture = |files| {
        let mut budget = ReadBudget::comparison();
        budget.files = files;
        reader.capture_budgeted(
            empty.as_bytes(),
            tip.as_bytes(),
            Some(ComparisonMode::Direct),
            &cancelled,
            budget,
            tree::TreeBudget::new(),
        )
    };
    // The slack covers repeated metadata and the loose commit, but not a second pack.
    let snapshot = capture(captured + captured / 2).unwrap();
    assert_eq!(snapshot.target().len(), FILES as usize);
    for (n, entry) in snapshot.target().iter().enumerate() {
        assert_eq!(entry.bytes(), Some(noise(n as u32 + 1, 4096).as_slice()));
    }
    assert_eq!(
        capture(captured - 1).unwrap_err(),
        ReaderError::LimitExceeded
    );
}

fn single_blob_pack(repo: &Repo, body: &[u8]) -> (ObjectId, PathBuf, PathBuf) {
    let mut bytes = start_pack(1);
    let entry = append_blob(&mut bytes, body);
    let (pack, index) = write_pack(repo, bytes, &[entry]);
    (entry.0, pack, index)
}

// SR-29, SR-31: verified bytes serve one operation only. Later lookups with a new
// budget validate the files again.
#[test]
fn captured_packs_are_stable_and_never_shared_between_operations() {
    let repo = Repo::new();
    let (id, pack, index) = single_blob_pack(&repo, b"captured");
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let mut budget = ReadBudget::comparison();
    let read = |budget: &mut ReadBudget| {
        reader
            .read_object_budgeted(id, &cancelled, budget)
            .map(|object| object.data().to_vec())
    };
    assert_eq!(read(&mut budget).unwrap(), b"captured");
    fs::write(&pack, vec![0; fs::metadata(&pack).unwrap().len() as usize]).unwrap();
    assert_eq!(read(&mut budget).unwrap(), b"captured");
    assert_eq!(
        read(&mut ReadBudget::comparison()).unwrap_err(),
        ReaderError::InvalidPack
    );
    assert_eq!(
        reader.read_object(id, &cancelled).unwrap_err(),
        ReaderError::InvalidPack
    );
    fs::remove_file(pack).unwrap();
    fs::remove_file(index).unwrap();
    assert_eq!(read(&mut budget).unwrap(), b"captured");
    cancelled.store(true, Ordering::Relaxed);
    assert_eq!(read(&mut budget).unwrap_err(), ReaderError::Cancelled);
}

// SR-40: a concurrent repack may add packs, or move objects before their old pack is read.
#[test]
fn repacking_during_an_operation_is_rescanned() {
    let repo = Repo::new();
    let (first, ..) = single_blob_pack(&repo, b"first");
    let (moved, old_pack, old_index) = single_blob_pack(&repo, b"moved");
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let mut budget = ReadBudget::comparison();
    let mut read = |id| {
        reader
            .read_object_budgeted(id, &cancelled, &mut budget)
            .map(|object| object.data().to_vec())
    };
    assert_eq!(read(first).unwrap(), b"first");
    fs::remove_file(old_pack).unwrap();
    fs::remove_file(old_index).unwrap();
    let mut bytes = start_pack(2);
    let entries = [
        append_blob(&mut bytes, b"moved"),
        append_blob(&mut bytes, b"added"),
    ];
    write_pack(&repo, bytes, &entries);
    assert_eq!(read(moved).unwrap(), b"moved");
    assert_eq!(read(entries[1].0).unwrap(), b"added");
    let (later, ..) = single_blob_pack(&repo, b"later");
    assert_eq!(read(later).unwrap(), b"later");
    assert_eq!(
        read(blob_id(b"missing")).unwrap_err(),
        ReaderError::MissingObject
    );
    assert_eq!(read(first).unwrap(), b"first");
}

// SR-31: an invalid sibling index rejects the listing on every attempt.
#[test]
fn failed_pack_scan_is_not_cached() {
    let repo = Repo::new();
    let (id, ..) = single_blob_pack(&repo, b"valid");
    let (_, _, index) = single_blob_pack(&repo, b"invalid sibling");
    let valid = fs::read(&index).unwrap();
    let mut corrupt = valid.clone();
    corrupt[1032] ^= 1;
    fs::write(&index, corrupt).unwrap();
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let mut budget = ReadBudget::comparison();
    for _ in 0..2 {
        assert_eq!(
            reader
                .read_object_budgeted(id, &cancelled, &mut budget)
                .unwrap_err(),
            ReaderError::InvalidPack
        );
    }
    fs::write(&index, valid).unwrap();
    assert!(
        reader
            .read_object_budgeted(id, &cancelled, &mut budget)
            .is_ok()
    );
}

// SR-31, T-11: retained pack bytes are bounded, and recapture is charged again.
#[test]
fn retained_packs_are_bounded_and_recapture_is_charged() {
    let repo = Repo::new();
    let packs = [1, 2].map(|seed| single_blob_pack(&repo, &noise(seed, 8192)));
    let sizes = [0, 1].map(|n| fs::metadata(&packs[n].1).unwrap().len() as usize);
    let config = fs::metadata(repo.git.join("config")).unwrap().len() as usize;
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    assert_eq!(
        ReadBudget::comparison().packs.retained_limit,
        128 * 1024 * 1024
    );
    for (limit, recaptured) in [
        (sizes[0] + sizes[1], 0),
        (sizes[0] + sizes[1] - 1, sizes[0]),
    ] {
        let mut budget = ReadBudget::comparison();
        budget.packs.retained_limit = limit;
        for n in [0, 1] {
            reader
                .read_object_budgeted(packs[n].0, &cancelled, &mut budget)
                .unwrap();
            assert!(budget.packs.retained_bytes() <= limit);
        }
        let before = budget.files;
        reader
            .read_object_budgeted(packs[0].0, &cancelled, &mut budget)
            .unwrap();
        assert_eq!(before - budget.files, config + recaptured);
        assert!(budget.packs.retained_bytes() <= limit);
    }
}

// SR-31, T-11: retention is decided from the listed size, so a pack that grows
// afterwards must be refused before its bytes are read.
#[test]
fn pack_growth_after_listing_is_not_read() {
    let repo = Repo::new();
    let (first, ..) = single_blob_pack(&repo, b"first");
    let (grown, pack, _) = single_blob_pack(&repo, b"grown");
    let config = fs::metadata(repo.git.join("config")).unwrap().len() as usize;
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let mut budget = ReadBudget::comparison();
    reader
        .read_object_budgeted(first, &cancelled, &mut budget)
        .unwrap();
    let mut bytes = fs::read(&pack).unwrap();
    bytes.resize(1024 * 1024, 0);
    fs::write(&pack, bytes).unwrap();
    let before = budget.files;
    assert_eq!(
        reader
            .read_object_budgeted(grown, &cancelled, &mut budget)
            .unwrap_err(),
        ReaderError::LimitExceeded
    );
    assert_eq!(before - budget.files, config);
}

// SR-31, T-11: a rescan reads only what changed.
#[test]
fn rescan_keeps_unchanged_captures() {
    let repo = Repo::new();
    let (first, ..) = single_blob_pack(&repo, &noise(1, 8192));
    let config = fs::metadata(repo.git.join("config")).unwrap().len() as usize;
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let mut budget = ReadBudget::comparison();
    let mut charged = |id| {
        let before = budget.files;
        reader
            .read_object_budgeted(id, &cancelled, &mut budget)
            .unwrap();
        before - budget.files
    };
    charged(first);
    let (added, pack, index) = single_blob_pack(&repo, &noise(2, 8192));
    let added_bytes = [pack, index]
        .iter()
        .map(|path| fs::metadata(path).unwrap().len() as usize)
        .sum::<usize>();
    assert_eq!(charged(added), config + added_bytes);
    assert_eq!(charged(first), config);
}

// SR-31, T-11: byte limits also bound the allocation behind captured files.
#[test]
fn captured_files_allocate_only_their_size() {
    let repo = Repo::new();
    let (_, pack, _) = single_blob_pack(&repo, &noise(1, 100_000));
    let size = fs::metadata(&pack).unwrap().len() as usize;
    let reader = repo.open().unwrap();
    let bytes = ReadBudget::comparison()
        .read(
            &reader.objects.optional_pack_directory().unwrap().unwrap(),
            Path::new(pack.file_name().unwrap()),
            size,
            &AtomicBool::new(false),
        )
        .unwrap()
        .unwrap();
    assert_eq!((bytes.len(), bytes.capacity()), (size, size));
}

/// A delta from a base of `base` bytes to a result of `result` equal bytes, using
/// copies from the start of the base and at most one insertion.
fn copy_delta(base: usize, result: usize, tail: Option<u8>) -> Vec<u8> {
    let mut delta = Vec::new();
    encode_size(base, &mut delta);
    encode_size(result, &mut delta);
    let mut left = result - usize::from(tail.is_some());
    while left > 0 {
        let size = left.min(0xff_ffff).min(base);
        delta.push(0xf0);
        delta.extend_from_slice(&(size as u32).to_le_bytes()[..3]);
        left -= size;
    }
    if let Some(tail) = tail {
        delta.extend_from_slice(&[1, tail]);
    }
    delta
}

// ADR 0022, SR-31: the size of the result decides before anything is inflated,
// so an oversized object costs no work budget. The boundary itself is readable.
#[test]
fn oversized_packed_objects_have_their_own_result_and_cost_no_work() {
    let base = vec![0; 1024 * 1024];
    let mut bytes = start_pack(5);
    let base_entry = append_blob(&mut bytes, &base);
    let header = Header::RefDelta {
        base_id: base_entry.0,
    };
    let exact = vec![0; OBJECT_LIMIT];
    let over = vec![0; OBJECT_LIMIT + 1];
    let delta = |size| copy_delta(base.len(), size, None);
    let entries = [
        base_entry,
        append_entry(&mut bytes, blob_id(&exact), header, &delta(OBJECT_LIMIT)),
        append_entry(&mut bytes, blob_id(&over), header, &delta(OBJECT_LIMIT + 1)),
        {
            let whole = vec![1; OBJECT_LIMIT + 1];
            append_blob(&mut bytes, &whole)
        },
        // A small object stored against the oversized one cannot be rebuilt
        // within the object limit either.
        {
            let base_id = blob_id(&vec![1; OBJECT_LIMIT + 1]);
            let small = copy_delta(OBJECT_LIMIT + 1, 10, None);
            let header = Header::RefDelta { base_id };
            append_entry(&mut bytes, blob_id(&[1; 10]), header, &small)
        },
    ];
    let repo = Repo::new();
    write_pack(&repo, bytes, &entries);
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let object = reader.read_object(entries[1].0, &cancelled).unwrap();
    assert_eq!(object.data(), exact);
    for (id, _) in &entries[2..] {
        let mut budget = ReadBudget::comparison();
        budget.work = 0;
        assert!(matches!(
            reader.locate(*id, OBJECT_LIMIT, &cancelled, &mut budget),
            Ok(Located::TooLarge {
                kind: Kind::Blob,
                ..
            })
        ));
        assert_eq!(
            reader.read_object(*id, &cancelled).unwrap_err(),
            ReaderError::ObjectTooLarge
        );
    }
    // A lower limit answers from the headers, with the size of the result.
    for (position, limit, expected) in [
        (0, 0, base.len()),
        (1, 0, OBJECT_LIMIT),
        (1, OBJECT_LIMIT - 1, OBJECT_LIMIT),
        (2, 0, OBJECT_LIMIT + 1),
        (4, OBJECT_LIMIT, 10),
    ] {
        let mut budget = ReadBudget::comparison();
        budget.work = 0;
        let result = reader.locate(entries[position].0, limit, &cancelled, &mut budget);
        assert!(
            matches!(result, Ok(Located::TooLarge { kind: Kind::Blob, size }) if size == expected as u64),
            "entry {position} at {limit}"
        );
    }
    // Loading it on request would fail too, so it is not offered as deferred.
    let entry = content::Identity {
        path: b"file".to_vec(),
        id: entries[4].0,
        kind: CapturedEntryKind::Regular,
    };
    let store = content::ContentStore::new(1024, None);
    let mut budget = ReadBudget::comparison();
    let (_, target) =
        content::load(&reader, vec![], vec![entry], store, &cancelled, &mut budget).unwrap();
    assert!(target[0].size() == Some(10) && target[0].bytes().is_none() && !target[0].deferred());
    // A budget that runs out is still an operation failure for a normal object.
    let mut budget = ReadBudget::comparison();
    budget.work = OBJECT_LIMIT;
    assert!(matches!(
        reader.locate(entries[1].0, OBJECT_LIMIT, &cancelled, &mut budget),
        Err(ReaderError::LimitExceeded)
    ));
}

// T-14: damaged data must fail even when it claims to be oversized.
#[test]
fn corrupt_oversized_packed_objects_are_errors() {
    let small = b"small";
    for (base_size, corrupt_crc) in [(small.len() + 1, false), (small.len(), true)] {
        let repo = Repo::new();
        let mut bytes = start_pack(2);
        let base = append_blob(&mut bytes, small);
        let mut delta = Vec::new();
        encode_size(base_size, &mut delta);
        encode_size(OBJECT_LIMIT + 1, &mut delta);
        let header = Header::RefDelta { base_id: base.0 };
        let id = blob_id(b"claimed");
        let entry = append_entry(&mut bytes, id, header, &delta);
        let (_, index) = write_pack(&repo, bytes, &[base, entry]);
        if corrupt_crc {
            // Two object names, then their checksums.
            rewrite_index(&index, |bytes| {
                for at in [0, 4] {
                    bytes[8 + 1024 + 40 + at] ^= 1;
                }
            });
        }
        assert_eq!(
            read_packed(&repo, id).unwrap_err(),
            ReaderError::InvalidPack
        );
    }
}
