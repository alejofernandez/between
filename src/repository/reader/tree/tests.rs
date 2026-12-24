use super::super::tests::{Repo, commit, write_ref};
use super::*;
use crate::repository::{RepositoryGrants, tests::Fixture};
use std::fs;

fn tree(repo: &Repo, entries: &[(&[u8], &[u8], ObjectId)]) -> ObjectId {
    let mut body = Vec::new();
    for &(mode, name, id) in entries {
        body.extend_from_slice(mode);
        body.push(b' ');
        body.extend_from_slice(name);
        body.push(0);
        body.extend_from_slice(id.as_slice());
    }
    repo.write_object(Kind::Tree, &body)
}

fn capture_ids(
    reader: &RepositoryReader,
    base: ObjectId,
    target: ObjectId,
    mode: Option<ComparisonMode>,
) -> Result<CommittedSnapshot, ReaderError> {
    reader.capture_committed_comparison(
        base.to_string().as_bytes(),
        target.to_string().as_bytes(),
        mode,
        &AtomicBool::new(false),
    )
}

/// Compare a tree with an empty one, so that all of its entries differ.
fn capture_tree(repo: &Repo, root: ObjectId) -> Result<CommittedSnapshot, ReaderError> {
    let base = commit(repo, tree(repo, &[]), &[], "base", 1);
    let tip = commit(repo, root, &[base], "tip", 1);
    capture_ids(&repo.open().unwrap(), base, tip, None)
}

// SR-28, SR-29, SR-30: only content addresses are read, never logical paths.
#[test]
fn raw_paths_modes_and_content_are_captured() {
    let repo = Repo::new();
    let file = repo.write_object(Kind::Blob, b"binary\0\xff");
    let empty = repo.write_object(Kind::Blob, b"");
    let link = repo.write_object(Kind::Blob, b"../../outside-fixture\n");
    let unavailable_gitlink =
        ObjectId::from_hex(b"1111111111111111111111111111111111111111").unwrap();
    let subtree = tree(&repo, &[(b"100755", b"script", file)]);
    let empty_tree = tree(&repo, &[]);
    let root = tree(
        &repo,
        &[
            (b"40000", b"a", subtree),
            (b"40000", b"b", subtree),
            (b"100644", b"binary", file),
            (b"100644", b"case", empty),
            (b"100644", b"case\\path", empty),
            (b"100644", b"case\xff", empty),
            (b"40000", b"empty", empty_tree),
            (b"120000", b"link", link),
            (b"160000", b"module", unavailable_gitlink),
        ],
    );
    let result = capture_tree(&repo, root).unwrap();
    let comparison = result.comparison();
    let reverse = capture_ids(
        &repo.open().unwrap(),
        comparison.target.commit,
        comparison.effective_base.commit,
        Some(ComparisonMode::Direct),
    )
    .unwrap();
    assert!(result.base().is_empty() && reverse.target().is_empty());
    let expected = [
        (
            b"a/script".as_slice(),
            CapturedEntryKind::Executable,
            file,
            Some(b"binary\0\xff".as_slice()),
        ),
        (
            b"b/script",
            CapturedEntryKind::Executable,
            file,
            Some(b"binary\0\xff"),
        ),
        (
            b"binary",
            CapturedEntryKind::Regular,
            file,
            Some(b"binary\0\xff"),
        ),
        (b"case", CapturedEntryKind::Regular, empty, Some(b"")),
        (b"case\\path", CapturedEntryKind::Regular, empty, Some(b"")),
        (b"case\xff", CapturedEntryKind::Regular, empty, Some(b"")),
        (
            b"link",
            CapturedEntryKind::Symlink,
            link,
            Some(b"../../outside-fixture\n"),
        ),
        (
            b"module",
            CapturedEntryKind::Gitlink,
            unavailable_gitlink,
            None,
        ),
    ];
    for entries in [result.target(), reverse.base()] {
        assert_eq!(entries.len(), expected.len());
        for (entry, (path, kind, id, bytes)) in entries.iter().zip(expected) {
            assert_eq!(entry.path(), path);
            assert_eq!(entry.kind(), kind);
            assert_eq!(entry.id(), id);
            assert_eq!(entry.bytes(), bytes);
        }
    }
    assert!(capture_tree(&repo, empty_tree).unwrap().target().is_empty());
}

// SR-12, SR-40: effective base and target are frozen. An unneeded tree is not read.
#[test]
fn merge_base_capture_uses_only_effective_tree_and_pins_content() {
    let repo = Repo::new();
    let old = repo.write_object(Kind::Blob, b"old-fixture");
    let new = repo.write_object(Kind::Blob, b"new-fixture");
    let base_tree = tree(&repo, &[(b"100644", b"file", old)]);
    let target_subtree = tree(&repo, &[(b"100644", b"nested", new)]);
    let target_tree = tree(&repo, &[(b"40000", b"file", target_subtree)]);
    let missing_tree = ObjectId::from_hex(b"2222222222222222222222222222222222222222").unwrap();
    let root = commit(&repo, base_tree, &[], "root", 1);
    let requested = commit(&repo, missing_tree, &[root], "requested", 2);
    let tip = commit(&repo, target_tree, &[root], "target", 3);
    write_ref(&repo, "refs/heads/main", requested.to_string().as_bytes());
    write_ref(&repo, "HEAD", tip.to_string().as_bytes());
    let reader = repo.open().unwrap();
    let cancel = AtomicBool::new(false);
    let snapshot = reader
        .capture_committed_comparison(b"main", b"HEAD", None, &cancel)
        .unwrap();
    assert_eq!(snapshot.comparison().requested_base.commit, requested);
    assert_eq!(snapshot.comparison().effective_base.commit, root);
    assert_eq!(snapshot.comparison().target.commit, tip);
    assert_eq!(snapshot.base()[0].path(), b"file");
    assert_eq!(snapshot.target()[0].path(), b"file/nested");
    assert_eq!(
        reader
            .capture_committed_comparison(b"main", b"HEAD", Some(ComparisonMode::Direct), &cancel)
            .unwrap_err(),
        ReaderError::MissingObject
    );
    let direct = capture_ids(&reader, root, tip, Some(ComparisonMode::Direct)).unwrap();
    assert_eq!(direct.comparison().effective_base.commit, root);
    write_ref(&repo, "HEAD", root.to_string().as_bytes());
    fs::remove_file(repo.loose_path(new)).unwrap();
    assert_eq!(
        snapshot.target()[0].bytes(),
        Some(b"new-fixture".as_slice())
    );
    assert_eq!(snapshot.comparison().target.commit, tip);
}

// SR-28, SR-29, SR-38: missing or mismatched objects fail the complete capture.
#[test]
fn tree_and_blob_kinds_and_presence_are_checked() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"fixture");
    let empty_tree = tree(&repo, &[]);
    let missing = ObjectId::from_hex(b"3333333333333333333333333333333333333333").unwrap();
    for (mode, id, error) in [
        (b"40000".as_slice(), blob, ReaderError::InvalidObject),
        (b"100644", empty_tree, ReaderError::InvalidObject),
        (b"120000", empty_tree, ReaderError::InvalidObject),
        (b"40000", missing, ReaderError::MissingObject),
        (b"100755", missing, ReaderError::MissingObject),
        (b"120000", missing, ReaderError::MissingObject),
    ] {
        let root = tree(&repo, &[(mode, b"file", id)]);
        assert_eq!(capture_tree(&repo, root).unwrap_err(), error);
    }
    assert_eq!(
        capture_tree(&repo, blob).unwrap_err(),
        ReaderError::InvalidObject
    );
    assert_eq!(
        capture_tree(&repo, missing).unwrap_err(),
        ReaderError::MissingObject
    );
}

// SR-29, SR-31, T-14: malformed modes, components, duplicate names and order.
#[test]
fn rejects_malformed_tree_records() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"fixture");
    let empty_tree = tree(&repo, &[]);
    let null = ObjectId::from_hex(b"0000000000000000000000000000000000000000").unwrap();
    for name in [
        b"".as_slice(),
        b".",
        b"..",
        b"a/b",
        b"/file",
        b".GiT",
        b"bad\0name",
    ] {
        let root = tree(&repo, &[(b"100644", name, blob)]);
        assert_eq!(
            capture_tree(&repo, root).unwrap_err(),
            ReaderError::InvalidObject
        );
    }
    for mode in [
        b"040000".as_slice(),
        b"100664",
        b"100700",
        b"1000644",
        b"1777777",
        b"100643",
        b"100648",
        b"10064",
        b"",
    ] {
        let root = tree(&repo, &[(mode, b"file", blob)]);
        assert_eq!(
            capture_tree(&repo, root).unwrap_err(),
            ReaderError::InvalidObject
        );
    }
    for entries in [
        vec![
            (b"100644".as_slice(), b"z".as_slice(), blob),
            (b"100644", b"a", blob),
        ],
        vec![
            (b"100644".as_slice(), b"a".as_slice(), blob),
            (b"100755", b"a", blob),
        ],
        // Canonical tree order places a file named a before a.c before a/.
        vec![
            (b"100644".as_slice(), b"a".as_slice(), blob),
            (b"100644", b"a.c", blob),
            (b"40000", b"a", empty_tree),
        ],
        vec![
            (b"40000".as_slice(), b"a".as_slice(), empty_tree),
            (b"100644", b"a.c", blob),
        ],
        vec![(b"160000".as_slice(), b"module".as_slice(), null)],
    ] {
        let root = tree(&repo, &entries);
        assert_eq!(
            capture_tree(&repo, root).unwrap_err(),
            ReaderError::InvalidObject
        );
    }
    for body in [
        b"100644 missing-nul".as_slice(),
        b"100644 short-oid\0ab",
        b"100644 file\0",
        b"trailing",
    ] {
        assert_eq!(
            capture_tree(&repo, repo.write_object(Kind::Tree, body)).unwrap_err(),
            ReaderError::InvalidObject
        );
    }
    let valid = tree(
        &repo,
        &[(b"100644", b"a.c", blob), (b"40000", b"a", empty_tree)],
    );
    assert!(capture_tree(&repo, valid).is_ok());
}

#[test]
fn path_and_depth_limits_are_exact() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"");
    let mut root = tree(&repo, &[(b"100644", b"f", blob)]);
    for _ in 1..MAX_DEPTH {
        root = tree(&repo, &[(b"40000", b"d", root)]);
    }
    assert!(capture_tree(&repo, root).is_ok());
    root = tree(&repo, &[(b"40000", b"d", root)]);
    assert_eq!(
        capture_tree(&repo, root).unwrap_err(),
        ReaderError::LimitExceeded
    );
    assert!(
        capture_tree(
            &repo,
            tree(&repo, &[(b"100644", &[b'a'; MAX_COMPONENT], blob)])
        )
        .is_ok()
    );
    assert_eq!(
        capture_tree(
            &repo,
            tree(&repo, &[(b"100644", &[b'a'; MAX_COMPONENT + 1], blob)])
        )
        .unwrap_err(),
        ReaderError::LimitExceeded
    );

    let mut limit = TreeBudget::new();
    assert_eq!(
        limit.path(&[b'a'; MAX_PATH - 2], b"b", 17).unwrap().len(),
        MAX_PATH
    );
    assert_eq!(
        limit.path(&[b'a'; MAX_PATH - 1], b"b", 17).unwrap_err(),
        ReaderError::LimitExceeded
    );
}

#[test]
fn tree_limits_and_read_budget_are_shared_across_both_sides() {
    let repo = Repo::new();
    // Each side repeats one subtree, and all four files hold the same object.
    let blob = repo.write_object(Kind::Blob, b"abc");
    let side = |mode: &[u8], parents: &[ObjectId]| {
        let child = tree(&repo, &[(mode, b"f", blob)]);
        let root = tree(&repo, &[(b"40000", b"a", child), (b"40000", b"b", child)]);
        (root, child, commit(&repo, root, parents, "tip", 1))
    };
    let (root, child, base) = side(b"100644", &[]);
    let (_, _, tip) = side(b"100755", &[]);
    let (base, tip) = (base.to_string(), tip.to_string());
    let reader = repo.open().unwrap();
    let cancel = AtomicBool::new(false);
    let capture_with = |read_budget, tree_budget| {
        reader.capture_budgeted(
            base.as_bytes(),
            tip.as_bytes(),
            Some(ComparisonMode::Direct),
            &cancel,
            read_budget,
            tree_budget,
        )
    };
    // Both trees at one path are open together, on every level.
    let active = 2
        * (reader.read_object(root, &cancel).unwrap().data().len()
            + reader.read_object(child, &cancel).unwrap().data().len());
    let exact = || TreeBudget {
        entries: 8,
        path_bytes: 16,
        content_bytes: 3,
        side_files: 2,
        active_tree_bytes: active,
    };
    let mut reads = ReadBudget::comparison();
    // Two commits, three tree reads per side including the repeated subtree, and
    // the only distinct blob once.
    reads.lookups = 9;
    // The executable bit makes the last mode digit differ, not the tree sizes.
    let captured = capture_with(reads, exact()).unwrap();
    assert_eq!((captured.base().len(), captured.target().len()), (2, 2));
    for entry in captured.base().iter().chain(captured.target()) {
        assert_eq!(entry.bytes(), Some(b"abc".as_slice()));
    }
    for tree_budget in [
        TreeBudget {
            entries: 7,
            ..exact()
        },
        TreeBudget {
            path_bytes: 15,
            ..exact()
        },
        TreeBudget {
            side_files: 1,
            ..exact()
        },
        TreeBudget {
            active_tree_bytes: active - 1,
            ..exact()
        },
    ] {
        assert_eq!(
            capture_with(ReadBudget::comparison(), tree_budget).unwrap_err(),
            ReaderError::LimitExceeded
        );
    }
    let mut reads = ReadBudget::comparison();
    reads.lookups = 8;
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

#[test]
fn linked_layout_captures_common_tree_objects() {
    let repo = Repo::new();
    let file = repo.write_object(Kind::Blob, b"shared-fixture");
    let root = tree(&repo, &[(b"100644", b"file", file)]);
    let base = commit(&repo, tree(&repo, &[]), &[], "base", 1).to_string();
    let main = commit(&repo, root, &[], "main", 1);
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
    fs::write(git.join("HEAD"), main.to_string()).unwrap();
    let reader = RepositoryReader::new(
        RepositoryLayout::authorize(RepositoryGrants {
            worktree: &worktree.0,
            git_dir: Some(&git),
            common_dir: Some(&repo.git),
        })
        .unwrap(),
    )
    .unwrap();
    let result = reader
        .capture_committed_comparison(
            base.as_bytes(),
            b"HEAD",
            Some(ComparisonMode::Direct),
            &AtomicBool::new(false),
        )
        .unwrap();
    assert_eq!(
        result.target()[0].bytes(),
        Some(b"shared-fixture".as_slice())
    );
}

#[test]
fn snapshot_diagnostics_redact_paths_ids_and_content() {
    let repo = Repo::new();
    let file = repo.write_object(Kind::Blob, b"fixture-private-content");
    let root = tree(&repo, &[(b"100644", b"fixture-private-path", file)]);
    let result = capture_tree(&repo, root).unwrap();
    for debug in [format!("{result:?}"), format!("{:?}", result.target()[0])] {
        assert!(!debug.contains("fixture-private"));
        assert!(!debug.contains(&file.to_string()));
    }
}

// SR-31: every occurrence of a subtree is one lookup, up to the operation limit.
#[test]
fn object_lookups_are_bounded_per_operation() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"file");
    let child = tree(&repo, &[(b"100644", b"f", blob)]);
    // Two commits and two roots also need a lookup.
    for (directories, accepted) in [(16_380, true), (16_381, false)] {
        let names: Vec<_> = (0..directories).map(|n| format!("d{n:05}")).collect();
        let entries: Vec<_> = names
            .iter()
            .map(|name| (b"40000".as_slice(), name.as_bytes(), child))
            .collect();
        let result = capture_tree(&repo, tree(&repo, &entries));
        match result {
            Ok(result) => assert!(accepted && result.target().len() == directories),
            Err(error) => assert!(!accepted && error == ReaderError::LimitExceeded),
        }
    }
}

// SR-28, T-14: equal but invalid roots are not equal content, and a blob is not
// a directory even when its bytes would parse as one.
#[test]
fn equal_null_roots_and_disguised_trees_are_rejected() {
    let repo = Repo::new();
    let null = ObjectId::null(HashKind::Sha1);
    let base = commit(&repo, null, &[], "base", 1);
    let tip = commit(&repo, null, &[base], "tip", 1);
    assert_eq!(
        capture_ids(&repo.open().unwrap(), base, tip, None).unwrap_err(),
        ReaderError::InvalidObject
    );
    let blob = repo.write_object(Kind::Blob, b"file");
    let bytes = [b"100644 f\0".as_slice(), blob.as_slice()].concat();
    let disguised = repo.write_object(Kind::Blob, &bytes);
    let root = tree(&repo, &[(b"40000", b"dir", disguised)]);
    assert_eq!(
        capture_tree(&repo, root).unwrap_err(),
        ReaderError::InvalidObject
    );
}
