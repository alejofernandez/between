use super::super::tests::{Repo, commit, write_ref};
use super::*;
use crate::repository::{CapturedContent, RepositoryGrants, tests::Fixture};
use std::{fs, os::unix::fs::symlink};

fn checksum(mut bytes: Vec<u8>) -> Vec<u8> {
    let mut hash = gix_hash::hasher(HashKind::Sha1);
    hash.update(&bytes);
    bytes.extend_from_slice(hash.try_finalize().unwrap().as_slice());
    bytes
}

type FixtureEntry<'a> = (u32, ObjectId, &'a [u8], u16, Option<u16>);

pub(crate) fn index(version: u32, entries: &[FixtureEntry<'_>], extensions: &[u8]) -> Vec<u8> {
    let mut data = b"DIRC".to_vec();
    data.extend_from_slice(&version.to_be_bytes());
    data.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    for (mode, id, path, flags, extended) in entries {
        let start = data.len();
        data.extend_from_slice(&[0; 24]);
        data.extend_from_slice(&mode.to_be_bytes());
        data.extend_from_slice(&[0; 12]);
        data.extend_from_slice(id.as_slice());
        data.extend_from_slice(&(flags | path.len().min(0xfff) as u16).to_be_bytes());
        if let Some(extended) = extended {
            data.extend_from_slice(&extended.to_be_bytes());
        }
        data.extend_from_slice(path);
        data.push(0);
        let padding = (8 - (data.len() - start) % 8) % 8;
        data.resize(data.len() + padding, 0);
    }
    data.extend_from_slice(extensions);
    checksum(data)
}

#[test]
fn captures_staged_blob() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"staged");
    std::fs::write(
        repo.git.join("index"),
        index(2, &[(0o100644, blob, b"file", 0, None)], b""),
    )
    .unwrap();
    let entries = repo
        .open()
        .unwrap()
        .capture_index(&AtomicBool::new(false))
        .unwrap();
    assert_eq!(entries[0].path(), b"file");
    assert_eq!(entries[0].bytes(), Some(b"staged".as_slice()));
}

fn capture_bytes(repo: &Repo, bytes: Vec<u8>) -> Result<Vec<CapturedEntry>, ReaderError> {
    fs::write(repo.git.join("index"), bytes).unwrap();
    repo.open().unwrap().capture_index(&AtomicBool::new(false))
}

fn rehash(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.truncate(bytes.len() - HASH_LEN);
    checksum(bytes)
}

// SR-28, SR-29, SR-30: staged raw data is captured, never traversed as a worktree path.
#[test]
fn captures_modes_paths_and_optional_extensions() {
    let repo = Repo::new();
    let file = repo.write_object(Kind::Blob, b"binary\0\xff");
    let empty = repo.write_object(Kind::Blob, b"");
    let link = repo.write_object(Kind::Blob, b"../../outside-fixture");
    let gitlink = ObjectId::from_hex(b"1111111111111111111111111111111111111111").unwrap();
    let entries = [
        (0o100644, file, b"File".as_slice(), 0x8000, None),
        (0o100755, empty, b"dir/file", 0x4000, Some(0x4000)),
        (0o100644, file, b"file", 0, None),
        (0o120000, link, b"link", 0, None),
        (0o160000, gitlink, b"module", 0, None),
        (0o100644, empty, b"raw\\\xff", 0, None),
    ];
    let captured = capture_bytes(
        &repo,
        index(3, &entries, b"TREE\0\0\0\x03badFSMN\0\0\0\x04data"),
    )
    .unwrap();
    assert_eq!(captured.len(), entries.len());
    for (entry, fixture) in captured.iter().zip(entries) {
        assert_eq!(entry.path(), fixture.2);
        assert_eq!(entry.id(), fixture.1);
    }
    assert_eq!(captured[0].bytes(), Some(b"binary\0\xff".as_slice()));
    assert_eq!(captured[1].kind(), CapturedEntryKind::Executable);
    assert_eq!(captured[1].bytes(), Some(b"".as_slice()));
    assert_eq!(captured[3].kind(), CapturedEntryKind::Symlink);
    assert_eq!(
        captured[3].bytes(),
        Some(b"../../outside-fixture".as_slice())
    );
    assert_eq!(captured[4].kind(), CapturedEntryKind::Gitlink);
    assert_eq!(captured[4].bytes(), None);
    assert!(!format!("{:?}", captured[3]).contains("outside-fixture"));
}

#[test]
fn absent_and_empty_index_are_valid() {
    let repo = Repo::new();
    let reader = repo.open().unwrap();
    let cancel = AtomicBool::new(false);
    assert!(reader.capture_index(&cancel).unwrap().is_empty());
    assert!(capture_bytes(&repo, index(2, &[], b"")).unwrap().is_empty());
    fs::write(repo.git.join("index"), b"").unwrap();
    assert_eq!(
        reader.capture_index(&cancel).unwrap_err(),
        ReaderError::InvalidIndex
    );
}

// SR-12, SR-40: pin both sets of bytes, not worktree files, refs or later index reads.
#[test]
fn captures_both_direct_directions_and_pins_content() {
    let repo = Repo::new();
    let old = repo.write_object(Kind::Blob, b"old");
    let staged = repo.write_object(Kind::Blob, b"staged");
    let mut body = b"100644 removed\0".to_vec();
    body.extend_from_slice(old.as_slice());
    let tree = repo.write_object(Kind::Tree, &body);
    let tip = commit(&repo, tree, &[], "fixture", 1);
    write_ref(&repo, "HEAD", tip.to_string().as_bytes());
    fs::write(
        repo.git.join("index"),
        index(2, &[(0o100644, staged, b"added", 0, None)], b""),
    )
    .unwrap();
    fs::write(repo.git.parent().unwrap().join("added"), b"not staged").unwrap();
    let reader = repo.open().unwrap();
    let cancel = AtomicBool::new(false);
    let forward = reader
        .capture_index_comparison(b"HEAD", b"INDEX", None, &cancel)
        .unwrap();
    let reverse = reader
        .capture_index_comparison(b"INDEX", b"HEAD", Some(ComparisonMode::Direct), &cancel)
        .unwrap();
    assert_eq!(forward.mode(), ComparisonMode::Direct);
    assert_eq!(
        forward.base_endpoint(),
        IndexComparisonEndpoint::Committed(CommittedEndpoint { commit: tip, tree })
    );
    assert_eq!(forward.target_endpoint(), IndexComparisonEndpoint::Index);
    assert_eq!(reverse.base_endpoint(), IndexComparisonEndpoint::Index);
    assert_eq!(reverse.target_endpoint(), forward.base_endpoint());
    fs::remove_file(repo.loose_path(staged)).unwrap();
    fs::remove_file(repo.git.join("index")).unwrap();
    write_ref(&repo, "HEAD", old.to_string().as_bytes());
    assert_eq!(forward.base()[0].path(), b"removed");
    assert_eq!(forward.target()[0].path(), b"added");
    assert_eq!(forward.target()[0].bytes(), Some(b"staged".as_slice()));
    assert_eq!(reverse.base()[0].bytes(), forward.target()[0].bytes());
    assert!(!format!("{forward:?}").contains(&tip.to_string()));
    for (base, target, mode) in [
        (b"INDEX".as_slice(), b"INDEX".as_slice(), None),
        (b"INDEX", b"WORK", None),
        (b"HEAD", b"INDEX", Some(ComparisonMode::MergeBase)),
        (b"HEAD", b"HEAD", None),
    ] {
        assert_eq!(
            reader
                .capture_index_comparison(base, target, mode, &cancel)
                .unwrap_err(),
            ReaderError::UnsupportedComparison
        );
    }
}

#[test]
fn linked_worktree_uses_only_its_index() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"fixture");
    let worktree = Fixture::new();
    let git = repo.git.join("worktrees/linked");
    fs::create_dir_all(&git).unwrap();
    fs::write(
        worktree.0.join(".git"),
        format!("gitdir: {}\n", git.display()),
    )
    .unwrap();
    fs::write(git.join("commondir"), b"../..\n").unwrap();
    fs::write(
        git.join("gitdir"),
        worktree.0.join(".git").as_os_str().as_encoded_bytes(),
    )
    .unwrap();
    fs::write(
        repo.git.join("index"),
        index(2, &[(0o100644, blob, b"common", 0, None)], b""),
    )
    .unwrap();
    fs::write(
        git.join("index"),
        index(2, &[(0o100644, blob, b"linked", 0, None)], b""),
    )
    .unwrap();
    let reader = RepositoryReader::new(
        RepositoryLayout::authorize(RepositoryGrants {
            worktree: &worktree.0,
            git_dir: Some(&git),
            common_dir: Some(&repo.git),
        })
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        reader.capture_index(&AtomicBool::new(false)).unwrap()[0].path(),
        b"linked"
    );
    fs::remove_file(git.join("index")).unwrap();
    assert!(
        reader
            .capture_index(&AtomicBool::new(false))
            .unwrap()
            .is_empty()
    );
}

// SR-29, SR-38: missing differs from inaccessible, no-follow and hardlink guards apply.
#[test]
fn denies_symlink_hardlink_and_oversized_index() {
    let repo = Repo::new();
    let outside = Fixture::new();
    let external = outside.0.join("index");
    fs::write(&external, index(2, &[], b"")).unwrap();
    let path = repo.git.join("index");
    let reader = repo.open().unwrap();
    let cancel = AtomicBool::new(false);
    symlink(&external, &path).unwrap();
    assert_eq!(
        reader.capture_index(&cancel).unwrap_err(),
        ReaderError::Layout(LayoutError::Unavailable)
    );
    fs::remove_file(&path).unwrap();
    fs::hard_link(&external, &path).unwrap();
    assert_eq!(
        reader.capture_index(&cancel).unwrap_err(),
        ReaderError::Layout(LayoutError::Unavailable)
    );
    fs::remove_file(&path).unwrap();
    fs::File::create(&path)
        .unwrap()
        .set_len((INDEX_LIMIT + 1) as u64)
        .unwrap();
    assert_eq!(
        reader.capture_index(&cancel).unwrap_err(),
        ReaderError::LimitExceeded
    );
}

#[test]
fn rejects_malformed_headers_checksum_counts_flags_and_extensions() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"fixture");
    let fixture = || index(2, &[(0o100644, blob, b"a", 0, None)], b"");
    let mut cases = Vec::new();
    let mut bad = fixture();
    bad[0] = b'X';
    cases.push((rehash(bad), ReaderError::InvalidIndex));
    let mut bad = fixture();
    bad[0] = b'X';
    cases.push((bad, ReaderError::InvalidIndex));
    let mut bad = fixture();
    let end = bad.len() - HASH_LEN;
    bad[end..].fill(0);
    cases.push((bad, ReaderError::InvalidIndex));
    let mut bad = fixture();
    bad[8..12].copy_from_slice(&32769u32.to_be_bytes());
    cases.push((rehash(bad), ReaderError::LimitExceeded));
    let mut bad = fixture();
    bad[8..12].copy_from_slice(&2u32.to_be_bytes());
    cases.push((rehash(bad), ReaderError::InvalidIndex));
    let mut bad = fixture();
    bad[74] = b'b';
    bad[75] = b'c';
    cases.push((rehash(bad), ReaderError::InvalidIndex));
    let mut bad = fixture();
    bad[73] = 2;
    cases.push((rehash(bad), ReaderError::InvalidIndex));
    let mut bad = fixture();
    bad.remove(74);
    cases.push((rehash(bad), ReaderError::InvalidIndex));
    cases.push((checksum(b"DIRC".to_vec()), ReaderError::InvalidIndex));
    cases.push((index(4, &[], b""), ReaderError::UnsupportedIndex));
    cases.push((index(1, &[], b""), ReaderError::UnsupportedIndex));
    for extension in [b"link\0\0\0\0".as_slice(), b"sdir\0\0\0\0"] {
        cases.push((index(2, &[], extension), ReaderError::UnsupportedIndex));
    }
    cases.push((index(2, &[], b"TREE\0\0\0\x01"), ReaderError::InvalidIndex));
    cases.push((index(2, &[], b"TREE"), ReaderError::InvalidIndex));
    cases.push((
        index(2, &[], &b"TEST\0\0\0\0".repeat(1025)),
        ReaderError::LimitExceeded,
    ));
    cases.push((
        index(2, &[(0o100644, blob, b"a", 0x1000, None)], b""),
        ReaderError::UnmergedIndex,
    ));
    cases.push((
        index(2, &[(0o100644, blob, b"a", 0x4000, Some(0x4000))], b""),
        ReaderError::UnsupportedIndex,
    ));
    // Intent-to-add needs extended flags, which only version 3 has.
    cases.push((
        index(2, &[(0o100644, blob, b"a", 0x4000, Some(0x2000))], b""),
        ReaderError::UnsupportedIndex,
    ));
    for extended in [1, 0x1000, 0x8000, 0x2001, 0xa000] {
        cases.push((
            index(3, &[(0o100644, blob, b"a", 0x4000, Some(extended))], b""),
            ReaderError::UnsupportedIndex,
        ));
    }
    cases.push((
        index(3, &[(0o040000, blob, b"a", 0x4000, Some(0x4000))], b""),
        ReaderError::UnsupportedIndex,
    ));
    cases.push((
        index(2, &[(0o100664, blob, b"a", 0, None)], b""),
        ReaderError::UnsupportedIndex,
    ));
    let null = ObjectId::from_hex(b"0000000000000000000000000000000000000000").unwrap();
    cases.push((
        index(2, &[(0o160000, null, b"a", 0, None)], b""),
        ReaderError::InvalidIndex,
    ));
    // The intent-to-add flag relaxes no other check.
    cases.push((
        index(3, &[(0o040000, blob, b"a", 0x4000, Some(0x2000))], b""),
        ReaderError::UnsupportedIndex,
    ));
    cases.push((
        index(3, &[(0o100644, null, b"a", 0x4000, Some(0x2000))], b""),
        ReaderError::InvalidIndex,
    ));
    cases.push((
        index(3, &[(0o100644, blob, b"a", 0x5000, Some(0x2000))], b""),
        ReaderError::UnmergedIndex,
    ));
    cases.push((
        index(3, &[(0o100644, blob, b"a/../b", 0x4000, Some(0x2000))], b""),
        ReaderError::InvalidIndex,
    ));
    for (bytes, expected) in cases {
        assert_eq!(capture_bytes(&repo, bytes).unwrap_err(), expected);
    }
}

// SR-28, SR-31: a file marked with `git add -N` has no staged content, so its
// object ID is never read. It still counts against the limits.
#[test]
fn marked_entries_are_not_staged() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"old");
    let unread = ObjectId::from_hex(b"2222222222222222222222222222222222222222").unwrap();
    let mut body = b"100644 again\0".to_vec();
    body.extend_from_slice(blob.as_slice());
    let tree = repo.write_object(Kind::Tree, &body);
    let tip = commit(&repo, tree, &[], "fixture", 1);
    write_ref(&repo, "HEAD", tip.to_string().as_bytes());
    let entries = [
        (0o100644, unread, b"again".as_slice(), 0x4000, Some(0x2000)),
        (0o160000, unread, b"module", 0x4000, Some(0x2000)),
        // Skip-worktree does not change the staged side.
        (0o100755, unread, b"skipped", 0x4000, Some(0x6000)),
        (0o100644, blob, b"staged", 0, None),
    ];
    let staged = capture_bytes(&repo, index(3, &entries, b"")).unwrap();
    let paths: Vec<_> = staged.iter().map(CapturedEntry::path).collect();
    assert_eq!(paths, [b"staged".as_slice()]);
    let reader = repo.open().unwrap();
    let cancel = AtomicBool::new(false);
    let comparison = reader
        .capture_index_comparison(b"HEAD", b"INDEX", None, &cancel)
        .unwrap();
    assert_eq!(comparison.base()[0].path(), b"again");
    let paths: Vec<_> = comparison
        .target()
        .iter()
        .map(CapturedEntry::path)
        .collect();
    assert_eq!(paths, [b"staged".as_slice()]);
    let mut budget = tree::TreeBudget::new();
    budget.entries = entries.len(); // one tree leaf and four index entries
    assert_eq!(
        reader
            .capture_index_budgeted(
                b"HEAD",
                b"INDEX",
                None,
                &cancel,
                ReadBudget::comparison(),
                budget,
            )
            .unwrap_err(),
        ReaderError::LimitExceeded
    );
}

#[test]
fn rejects_invalid_paths_and_object_references() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"fixture");
    for path in [
        b"".as_slice(),
        b"/a",
        b"a/",
        b"a//b",
        b"a/../b",
        b"a/./b",
        b"a/.GiT/b",
    ] {
        assert_eq!(
            capture_bytes(&repo, index(2, &[(0o100644, blob, path, 0, None)], b"")).unwrap_err(),
            ReaderError::InvalidIndex
        );
    }
    for paths in [
        vec![b"a".as_slice(), b"a"],
        vec![b"b".as_slice(), b"a"],
        vec![b"a".as_slice(), b"a.c", b"a/x"],
    ] {
        let entries: Vec<_> = paths
            .into_iter()
            .map(|p| (0o100644, blob, p, 0, None))
            .collect();
        assert_eq!(
            capture_bytes(&repo, index(2, &entries, b"")).unwrap_err(),
            ReaderError::InvalidIndex
        );
    }
    let missing = ObjectId::from_hex(b"2222222222222222222222222222222222222222").unwrap();
    assert_eq!(
        capture_bytes(&repo, index(2, &[(0o100644, missing, b"a", 0, None)], b"")).unwrap_err(),
        ReaderError::MissingObject
    );
    let tree = repo.write_object(Kind::Tree, b"");
    assert_eq!(
        capture_bytes(&repo, index(2, &[(0o120000, tree, b"a", 0, None)], b"")).unwrap_err(),
        ReaderError::InvalidObject
    );
    for path in [
        vec![b'a'; 256],
        b"a/".repeat(64).into_iter().chain([b'a']).collect(),
    ] {
        assert_eq!(
            capture_bytes(&repo, index(2, &[(0o100644, blob, &path, 0, None)], b"")).unwrap_err(),
            ReaderError::LimitExceeded
        );
    }
    let mut path = vec![];
    for i in 0..16 {
        if i > 0 {
            path.push(b'/');
        }
        path.extend_from_slice(&[b'a'; 255]);
    }
    path.push(b'/');
    path.push(b'b'); // 4097 bytes, 4095 before final component
    assert_eq!(
        capture_bytes(&repo, index(2, &[(0o100644, blob, &path, 0, None)], b"")).unwrap_err(),
        ReaderError::LimitExceeded
    );
    path.truncate(4095);
    assert!(capture_bytes(&repo, index(2, &[(0o100644, blob, &path, 0, None)], b"")).is_ok());
}

#[test]
fn exact_name_length_and_nonzero_padding() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"fixture");
    let mut name = Vec::new();
    for i in 0..16 {
        if i > 0 {
            name.push(b'/');
        }
        name.extend_from_slice(&[b'a'; 255]);
    }
    assert_eq!(name.len(), 4095);
    assert!(capture_bytes(&repo, index(2, &[(0o100644, blob, &name, 0, None)], b"")).is_ok());
    name.pop();
    name.extend_from_slice(b"/b");
    assert_eq!(name.len(), 4096);
    assert!(capture_bytes(&repo, index(2, &[(0o100644, blob, &name, 0, None)], b"")).is_ok());
    let mut invalid = index(2, &[(0o100644, blob, b"ab", 0, None)], b"");
    invalid[77] = 1; // first padding byte after 62-byte header, two-byte path and NUL
    assert_eq!(
        capture_bytes(&repo, rehash(invalid)).unwrap_err(),
        ReaderError::InvalidIndex
    );
    let extensions = b"TEST\0\0\0\0".repeat(1024);
    assert!(capture_bytes(&repo, index(2, &[], &extensions)).is_ok());
}

#[test]
fn comparison_shares_reduced_read_and_leaf_limits() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"abc");
    let mut body = b"100644 a\0".to_vec();
    body.extend_from_slice(blob.as_slice());
    let tree = repo.write_object(Kind::Tree, &body);
    let tip = commit(&repo, tree, &[], "fixture", 1).to_string();
    fs::write(
        repo.git.join("index"),
        index(2, &[(0o100644, blob, b"b", 0, None)], b""),
    )
    .unwrap();
    let reader = repo.open().unwrap();
    let cancel = AtomicBool::new(false);
    let capture_with = |reads, entries| {
        reader.capture_index_budgeted(tip.as_bytes(), b"INDEX", None, &cancel, reads, entries)
    };
    let exact = || {
        let mut b = tree::TreeBudget::new();
        b.entries = 2;
        b.path_bytes = 2;
        b.content_bytes = 3;
        b
    };
    let mut reads = ReadBudget::comparison();
    // One commit, one tree and the only distinct blob, which was renamed.
    reads.lookups = 3;
    assert!(capture_with(reads, exact()).is_ok());
    let mut reads = ReadBudget::comparison();
    reads.lookups = 2;
    assert_eq!(
        capture_with(reads, exact()).unwrap_err(),
        ReaderError::LimitExceeded
    );
    for budget in [
        {
            let mut b = exact();
            b.entries = 1;
            b
        },
        {
            let mut b = exact();
            b.path_bytes = 1;
            b
        },
        {
            let mut b = exact();
            b.side_files = 0;
            b
        },
    ] {
        assert_eq!(
            capture_with(ReadBudget::comparison(), budget).unwrap_err(),
            ReaderError::LimitExceeded
        );
    }
    let tip_id = ObjectId::from_hex(tip.as_bytes()).unwrap();
    // Retained content is a separate limit, which never fails the comparison.
    let mut budget = exact();
    budget.content_bytes = 2;
    let captured = capture_with(ReadBudget::comparison(), budget).unwrap();
    for entry in [&captured.base()[0], &captured.target()[0]] {
        assert_eq!(entry.content(), CapturedContent::NotCaptured);
    }
    let ids = [tip_id, tree, blob];
    let files_exact = fs::metadata(repo.git.join("config")).unwrap().len() as usize
        + fs::metadata(repo.git.join("index")).unwrap().len() as usize
        + ids
            .iter()
            .map(|&id| fs::metadata(repo.loose_path(id)).unwrap().len() as usize)
            .sum::<usize>();
    let work_exact = ids
        .iter()
        .map(|&id| {
            let object = reader.read_object(id, &cancel).unwrap();
            let size = object.data().len();
            gix_object::encode::loose_header(object.kind(), size as u64).len() + size
        })
        .sum::<usize>();
    let mut reads = ReadBudget::comparison();
    reads.files = files_exact;
    reads.work = work_exact;
    assert!(capture_with(reads, exact()).is_ok());
    let mut reads = ReadBudget::comparison();
    reads.files = files_exact - 1;
    assert_eq!(
        capture_with(reads, exact()).unwrap_err(),
        ReaderError::LimitExceeded
    );
    let mut reads = ReadBudget::comparison();
    reads.work = work_exact - 1;
    assert_eq!(
        capture_with(reads, exact()).unwrap_err(),
        ReaderError::LimitExceeded
    );
    cancel.store(true, Ordering::Relaxed);
    assert_eq!(
        capture_with(ReadBudget::comparison(), exact()).unwrap_err(),
        ReaderError::Cancelled
    );
}

// SR-31, SR-32: cancellation and deadline checks must run inside the index
// parser, including when a single read supplies the entire index.
#[test]
fn index_parser_checks_deadline_during_checksum_and_entries() {
    use super::super::tests::with_capture_clock;

    let id = ObjectId::from_bytes_or_panic(&[1; 20]);
    let entries: Vec<_> = (0..1024).map(|i| format!("file-{i:04}")).collect();
    let entries: Vec<_> = entries
        .iter()
        .map(|name| (0o100644, id, name.as_bytes(), 0, None))
        .collect();
    let bytes = index(2, &entries, b"");
    let cancelled = AtomicBool::new(false);
    // The test fixture spans two checksum chunks. Tick zero creates the
    // budget, then the parser checks each chunk and each entry in turn.
    assert!(bytes.len() > 64 * 1024 && bytes.len() < 128 * 1024);
    for expires_at in [2, 5] {
        let mut tree_budget = tree::TreeBudget::new();
        let initial = tree_budget.entries;
        let (result, _) = with_capture_clock(expires_at, || {
            decode(
                &bytes,
                &cancelled,
                &ReadBudget::comparison(),
                &mut tree_budget,
            )
        });
        assert!(matches!(result, Err(ReaderError::DeadlineExceeded)));
        if expires_at == 2 {
            assert_eq!(tree_budget.entries, initial);
        } else {
            assert!(tree_budget.entries < initial && tree_budget.entries > initial - entries.len());
        }
    }
}
