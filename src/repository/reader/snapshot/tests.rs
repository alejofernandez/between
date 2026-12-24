use super::super::{
    index::tests::index,
    tests::{Repo, commit, write_ref},
};
use super::*;
use crate::repository::{CapturedContent, RepositoryGrants, tests::Fixture};
use std::{fs, os::unix::fs::symlink, path::Path, time::Instant};

fn file_commit(
    repo: &Repo,
    path: &[u8],
    contents: &[u8],
    parents: &[ObjectId],
    message: &str,
) -> (CommittedEndpoint, ObjectId) {
    let blob = repo.write_object(Kind::Blob, contents);
    let mut body = b"100644 ".to_vec();
    body.extend_from_slice(path);
    body.push(0);
    body.extend_from_slice(blob.as_slice());
    let tree = repo.write_object(Kind::Tree, &body);
    let commit = commit(repo, tree, parents, message, 1);
    (CommittedEndpoint { commit, tree }, blob)
}

fn write_index(git: &Path, path: &[u8], blob: ObjectId) {
    fs::write(
        git.join("index"),
        index(2, &[(0o100644, blob, path, 0, None)], b""),
    )
    .unwrap();
}

fn content<'a>(
    owner: &'a SnapshotOwner,
    generation: u64,
    side: SnapshotSide,
    path: &[u8],
) -> &'a [u8] {
    owner
        .entry(generation, side, path)
        .unwrap()
        .bytes()
        .unwrap()
}

#[test]
fn creates_snapshot_owner_for_local_comparison() {
    let repo = Repo::new();
    let owner = SnapshotOwner::new(
        repo.open().unwrap(),
        b"INDEX",
        b"WORK",
        None,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(owner.current().generation(), 1);
    assert_eq!(
        owner.current().comparison().effective_base,
        SnapshotEndpoint::Index
    );
    assert_eq!(owner.current().comparison().target, SnapshotEndpoint::Work);
    assert!(owner.current().base().is_empty());
}

// SR-12, SR-40, T-14: the requested and effective bases remain distinct and pinned.
#[test]
fn committed_modes_and_raw_generation_lookup_are_stable() {
    let repo = Repo::new();
    let name = b"fixture-raw\xff";
    let (root, root_blob) = file_commit(&repo, name, b"root-content", &[], "root");
    let (left, left_blob) = file_commit(&repo, name, b"left-content", &[root.commit], "left");
    let (right, right_blob) = file_commit(&repo, name, b"right-content", &[root.commit], "right");
    write_ref(&repo, "refs/heads/main", left.commit.to_string().as_bytes());
    write_ref(
        &repo,
        "refs/heads/topic",
        right.commit.to_string().as_bytes(),
    );
    write_ref(&repo, "HEAD", b"ref: refs/heads/topic\n");
    let cancel = AtomicBool::new(false);
    let mut merge =
        SnapshotOwner::new(repo.open().unwrap(), b"main", b"HEAD", None, &cancel).unwrap();
    let direct = SnapshotOwner::new(
        repo.open().unwrap(),
        b"main",
        b"HEAD",
        Some(ComparisonMode::Direct),
        &cancel,
    )
    .unwrap();
    let initial = merge.current().comparison();
    assert_eq!(
        initial,
        SnapshotComparison {
            mode: ComparisonMode::MergeBase,
            requested_base: SnapshotEndpoint::Committed(left),
            effective_base: SnapshotEndpoint::Committed(root),
            target: SnapshotEndpoint::Committed(right),
        }
    );
    assert_eq!(
        direct.current().comparison().effective_base,
        SnapshotEndpoint::Committed(left)
    );
    assert_eq!(direct.current().comparison().mode, ComparisonMode::Direct);
    assert_eq!(
        content(&merge, 1, SnapshotSide::Base, name),
        b"root-content"
    );
    assert_eq!(
        content(&direct, 1, SnapshotSide::Base, name),
        b"left-content"
    );
    assert_eq!(
        merge
            .snapshot(1)
            .unwrap()
            .entry(SnapshotSide::Target, name)
            .unwrap()
            .id(),
        right_blob
    );
    for wrong in [
        b"fixture-raw".as_slice(),
        b"./fixture-raw\xff",
        b"../fixture-raw\xff",
        b"/fixture-raw\xff",
        b"fixture-raw\xff/",
        b"fixture-raw\xff\0",
    ] {
        assert_eq!(
            merge.entry(1, SnapshotSide::Base, wrong).unwrap_err(),
            SnapshotError::MissingEntry
        );
    }
    let diag = format!("{merge:?}");
    for value in [
        root.commit.to_string(),
        root_blob.to_string(),
        "fixture-raw".to_string(),
        "root-content".to_string(),
    ] {
        assert!(!diag.contains(&value));
    }
    write_ref(&repo, "HEAD", root.commit.to_string().as_bytes());
    for id in [
        root.commit,
        root.tree,
        root_blob,
        left.commit,
        left.tree,
        left_blob,
        right.commit,
        right.tree,
        right_blob,
    ] {
        fs::remove_file(repo.loose_path(id)).unwrap();
    }
    fs::write(repo.git.join("config"), b"malformed fixture").unwrap();
    assert_eq!(
        content(&merge, 1, SnapshotSide::Target, name),
        b"right-content"
    );
    assert_eq!(merge.current().comparison(), initial);
    // Even invalid metadata does not change a committed-only or stale rejection.
    assert_eq!(
        merge.refresh(2, &cancel),
        Err(SnapshotError::StaleGeneration)
    );
    assert_eq!(merge.refresh(1, &cancel), Err(SnapshotError::CommittedOnly));
    assert_eq!(merge.current().generation(), 1);
}

#[test]
fn local_endpoint_modes_keep_existing_rejections() {
    let repo = Repo::new();
    let (tip, _) = file_commit(&repo, b"file", b"pinned", &[], "tip");
    write_ref(&repo, "HEAD", tip.commit.to_string().as_bytes());
    let cancel = AtomicBool::new(false);
    let committed = SnapshotEndpoint::Committed(tip);
    for (base, target, expected_base, expected_target) in [
        (
            b"HEAD".as_slice(),
            b"INDEX".as_slice(),
            committed,
            SnapshotEndpoint::Index,
        ),
        (b"INDEX", b"HEAD", SnapshotEndpoint::Index, committed),
        (b"HEAD", b"WORK", committed, SnapshotEndpoint::Work),
        (b"WORK", b"HEAD", SnapshotEndpoint::Work, committed),
        (
            b"INDEX",
            b"WORK",
            SnapshotEndpoint::Index,
            SnapshotEndpoint::Work,
        ),
        (
            b"WORK",
            b"INDEX",
            SnapshotEndpoint::Work,
            SnapshotEndpoint::Index,
        ),
    ] {
        for mode in [None, Some(ComparisonMode::Direct)] {
            let owner =
                SnapshotOwner::new(repo.open().unwrap(), base, target, mode, &cancel).unwrap();
            assert_eq!(
                owner.current().comparison(),
                SnapshotComparison::direct(expected_base, expected_target)
            );
        }
        assert_eq!(
            SnapshotOwner::new(
                repo.open().unwrap(),
                base,
                target,
                Some(ComparisonMode::MergeBase),
                &cancel
            )
            .unwrap_err(),
            ReaderError::UnsupportedComparison
        );
    }
    for local in [b"INDEX".as_slice(), b"WORK"] {
        assert_eq!(
            SnapshotOwner::new(repo.open().unwrap(), local, local, None, &cancel).unwrap_err(),
            ReaderError::UnsupportedComparison
        );
    }
}

#[test]
fn index_refresh_keeps_committed_bytes_in_both_directions() {
    let repo = Repo::new();
    let (tip, old_blob) = file_commit(&repo, b"file", b"original", &[], "tip");
    let (new_tip, _) = file_commit(&repo, b"file", b"new-commit", &[tip.commit], "new-tip");
    write_ref(&repo, "HEAD", tip.commit.to_string().as_bytes());
    let staged = repo.write_object(Kind::Blob, b"staged");
    write_index(&repo.git, b"stage", staged);
    let cancel = AtomicBool::new(false);
    let mut forward =
        SnapshotOwner::new(repo.open().unwrap(), b"HEAD", b"INDEX", None, &cancel).unwrap();
    let mut reverse =
        SnapshotOwner::new(repo.open().unwrap(), b"INDEX", b"HEAD", None, &cancel).unwrap();
    let changed = repo.write_object(Kind::Blob, b"changed-index");
    write_index(&repo.git, b"stage", changed);
    write_ref(&repo, "HEAD", new_tip.commit.to_string().as_bytes());
    for id in [tip.commit, tip.tree, old_blob, staged] {
        fs::remove_file(repo.loose_path(id)).unwrap();
    }
    for (owner, pinned_side, mutable_side) in [
        (&mut forward, SnapshotSide::Base, SnapshotSide::Target),
        (&mut reverse, SnapshotSide::Target, SnapshotSide::Base),
    ] {
        let comparison = owner.current().comparison();
        assert_eq!(content(owner, 1, mutable_side, b"stage"), b"staged");
        assert_eq!(owner.refresh(1, &cancel), Ok(2));
        assert_eq!(
            owner.snapshot(1).unwrap_err(),
            SnapshotError::StaleGeneration
        );
        assert_eq!(
            owner.entry(1, pinned_side, b"file").unwrap_err(),
            SnapshotError::StaleGeneration
        );
        assert_eq!(owner.current().comparison(), comparison);
        assert_eq!(content(owner, 2, pinned_side, b"file"), b"original");
        assert_eq!(content(owner, 2, mutable_side, b"stage"), b"changed-index");
    }
}

// SR-28, SR-39: refreshed WORK evaluates the same authorized repository-local rules.
#[test]
fn work_refresh_keeps_pinned_content_and_applies_eligibility() {
    let repo = Repo::new();
    let root = repo.git.parent().unwrap();
    let (tip, old_blob) = file_commit(&repo, b"file", b"pinned-content", &[], "tip");
    write_ref(&repo, "HEAD", tip.commit.to_string().as_bytes());
    fs::write(root.join("old-work"), b"old-work-bytes").unwrap();
    fs::write(root.join(".gitignore"), b"excluded\nnew-work\n").unwrap();
    symlink("first-target", root.join("link")).unwrap();
    let cancel = AtomicBool::new(false);
    let mut forward =
        SnapshotOwner::new(repo.open().unwrap(), b"HEAD", b"WORK", None, &cancel).unwrap();
    let mut reverse =
        SnapshotOwner::new(repo.open().unwrap(), b"WORK", b"HEAD", None, &cancel).unwrap();
    write_ref(&repo, "HEAD", b"invalid-ref-fixture");
    for id in [tip.commit, tip.tree, old_blob] {
        fs::remove_file(repo.loose_path(id)).unwrap();
    }
    fs::remove_file(root.join("old-work")).unwrap();
    fs::write(root.join("excluded"), b"ignored").unwrap();
    fs::write(root.join("new-work"), b"new").unwrap();
    fs::write(root.join(".gitignore"), b"excluded\n").unwrap();
    fs::remove_file(root.join("link")).unwrap();
    symlink("second-target", root.join("link")).unwrap();
    for (owner, pinned_side, mutable_side) in [
        (&mut forward, SnapshotSide::Base, SnapshotSide::Target),
        (&mut reverse, SnapshotSide::Target, SnapshotSide::Base),
    ] {
        let comparison = owner.current().comparison();
        assert_eq!(
            content(owner, 1, mutable_side, b"old-work"),
            b"old-work-bytes"
        );
        assert_eq!(content(owner, 1, mutable_side, b"link"), b"first-target");
        assert_eq!(
            owner.entry(1, mutable_side, b"new-work").unwrap_err(),
            SnapshotError::MissingEntry
        );
        assert_eq!(owner.refresh(1, &cancel), Ok(2));
        assert_eq!(owner.current().comparison(), comparison);
        assert_eq!(content(owner, 2, mutable_side, b"new-work"), b"new");
        assert_eq!(content(owner, 2, mutable_side, b"link"), b"second-target");
        assert_eq!(
            owner.entry(2, mutable_side, b"link").unwrap().kind(),
            CapturedEntryKind::Symlink
        );
        assert_eq!(
            owner.entry(2, mutable_side, b"excluded").unwrap_err(),
            SnapshotError::MissingEntry
        );
        assert_eq!(
            owner.entry(2, mutable_side, b"old-work").unwrap_err(),
            SnapshotError::MissingEntry
        );
        assert_eq!(content(owner, 2, pinned_side, b"file"), b"pinned-content");
    }
}

// SR-12, SR-39, SR-40: initial and refreshed INDEX/WORK use the staged plan for tracking.
#[test]
fn index_and_work_refresh_together_in_both_directions() {
    let repo = Repo::new();
    let root = repo.git.parent().unwrap();
    let blob = repo.write_object(Kind::Blob, b"initial-stage");
    write_index(&repo.git, b"file", blob);
    fs::write(root.join("file"), b"initial-work").unwrap();
    fs::write(root.join(".gitignore"), b"*.tmp\n").unwrap();
    fs::write(root.join("tracked-later.tmp"), b"initial-ignored").unwrap();
    let cancel = AtomicBool::new(false);
    let mut forward =
        SnapshotOwner::new(repo.open().unwrap(), b"INDEX", b"WORK", None, &cancel).unwrap();
    let mut reverse =
        SnapshotOwner::new(repo.open().unwrap(), b"WORK", b"INDEX", None, &cancel).unwrap();
    let new_blob = repo.write_object(Kind::Blob, b"new-stage");
    write_index(&repo.git, b"tracked-later.tmp", new_blob);
    fs::remove_file(root.join("file")).unwrap();
    fs::write(root.join("tracked-later.tmp"), b"new-work").unwrap();
    fs::write(root.join("ignored.tmp"), b"ignored").unwrap();
    for (owner, index_side, work_side) in [
        (&mut forward, SnapshotSide::Base, SnapshotSide::Target),
        (&mut reverse, SnapshotSide::Target, SnapshotSide::Base),
    ] {
        assert_eq!(content(owner, 1, index_side, b"file"), b"initial-stage");
        assert_eq!(content(owner, 1, work_side, b"file"), b"initial-work");
        assert_eq!(
            owner.entry(1, work_side, b"tracked-later.tmp").unwrap_err(),
            SnapshotError::MissingEntry
        );
        assert_eq!(owner.refresh(1, &cancel), Ok(2));
        assert_eq!(
            content(owner, 2, index_side, b"tracked-later.tmp"),
            b"new-stage"
        );
        assert_eq!(
            content(owner, 2, work_side, b"tracked-later.tmp"),
            b"new-work"
        );
        assert_eq!(
            owner.entry(2, work_side, b"ignored.tmp").unwrap_err(),
            SnapshotError::MissingEntry
        );
        assert_eq!(
            owner.entry(2, index_side, b"file").unwrap_err(),
            SnapshotError::MissingEntry
        );
        assert_eq!(
            owner.entry(2, work_side, b"file").unwrap_err(),
            SnapshotError::MissingEntry
        );
    }
}

// SR-40: a missing staged blob after a successful WORK candidate cannot partially publish.
#[test]
fn failed_second_side_preserves_both_sides_and_retry_advances_once() {
    let repo = Repo::new();
    let root = repo.git.parent().unwrap();
    let blob = repo.write_object(Kind::Blob, b"previous-stage");
    write_index(&repo.git, b"file", blob);
    fs::write(root.join("file"), b"previous-work").unwrap();
    let cancel = AtomicBool::new(false);
    let mut owner =
        SnapshotOwner::new(repo.open().unwrap(), b"INDEX", b"WORK", None, &cancel).unwrap();
    let original = owner.current().comparison();
    fs::write(root.join("file"), b"candidate-work").unwrap();
    let missing = ObjectId::from_hex(b"3333333333333333333333333333333333333333").unwrap();
    write_index(&repo.git, b"file", missing);
    assert_eq!(
        owner.refresh(1, &cancel),
        Err(SnapshotError::Read(ReaderError::MissingObject))
    );
    assert_eq!(owner.current().generation(), 1);
    assert_eq!(owner.current().comparison(), original);
    assert_eq!(
        content(&owner, 1, SnapshotSide::Base, b"file"),
        b"previous-stage"
    );
    assert_eq!(
        content(&owner, 1, SnapshotSide::Target, b"file"),
        b"previous-work"
    );
    fs::write(repo.git.join("index"), b"bad-index").unwrap();
    assert_eq!(
        owner.refresh(1, &cancel),
        Err(SnapshotError::Read(ReaderError::InvalidIndex))
    );
    let stage = repo.write_object(Kind::Blob, b"candidate-stage");
    write_index(&repo.git, b"file", stage);
    fs::write(root.join(".gitignore"), b"*a*b*c*d*e*f\n").unwrap();
    assert_eq!(
        owner.refresh(1, &cancel),
        Err(SnapshotError::Read(ReaderError::UnsupportedIgnore))
    );
    fs::remove_file(root.join(".gitignore")).unwrap();
    cancel.store(true, Ordering::Relaxed);
    assert_eq!(
        owner.refresh(1, &cancel),
        Err(SnapshotError::Read(ReaderError::Cancelled))
    );
    cancel.store(false, Ordering::Relaxed);
    assert_eq!(owner.current().generation(), 1);
    assert_eq!(
        content(&owner, 1, SnapshotSide::Target, b"file"),
        b"previous-work"
    );
    assert_eq!(owner.refresh(1, &cancel), Ok(2));
    assert_eq!(
        owner.refresh(1, &cancel),
        Err(SnapshotError::StaleGeneration)
    );
    assert_eq!(
        content(&owner, 2, SnapshotSide::Base, b"file"),
        b"candidate-stage"
    );
    assert_eq!(
        content(&owner, 2, SnapshotSide::Target, b"file"),
        b"candidate-work"
    );
    assert_eq!(owner.current().comparison(), original);
}

#[test]
fn stale_and_overflow_requests_fail_before_repository_read() {
    let repo = Repo::new();
    let cancel = AtomicBool::new(false);
    let mut owner =
        SnapshotOwner::new(repo.open().unwrap(), b"INDEX", b"WORK", None, &cancel).unwrap();
    fs::write(repo.git.join("config"), b"malformed fixture config").unwrap();
    fs::write(repo.git.join("index"), b"malformed fixture index").unwrap();
    assert_eq!(
        owner.refresh(0, &cancel),
        Err(SnapshotError::StaleGeneration)
    );
    assert_eq!(
        owner.refresh(2, &cancel),
        Err(SnapshotError::StaleGeneration)
    );
    owner.snapshot.generation = u64::MAX;
    assert_eq!(
        owner.refresh(u64::MAX, &cancel),
        Err(SnapshotError::GenerationOverflow)
    );
    assert_eq!(owner.current().generation(), u64::MAX);
    assert!(owner.current().base().is_empty());
}

// SR-31, SR-40: retained verified leaves consume candidate caps but no object lookups.
#[test]
fn refresh_counts_immutable_leaves_paths_and_blob_bytes() {
    let repo = Repo::new();
    let (tip, original_blob) = file_commit(&repo, b"base", b"original", &[], "tip");
    write_ref(&repo, "HEAD", tip.commit.to_string().as_bytes());
    let staged = repo.write_object(Kind::Blob, b"old");
    write_index(&repo.git, b"stage", staged);
    let cancel = AtomicBool::new(false);
    let mut owner =
        SnapshotOwner::new(repo.open().unwrap(), b"HEAD", b"INDEX", None, &cancel).unwrap();
    let changed = repo.write_object(Kind::Blob, b"new");
    write_index(&repo.git, b"stage", changed);
    for id in [tip.commit, tip.tree, original_blob] {
        fs::remove_file(repo.loose_path(id)).unwrap();
    }
    for (entry_count, path_bytes, content_bytes) in [(1, 9, 11), (2, 8, 11)] {
        let mut budget = tree::TreeBudget::new();
        budget.entries = entry_count;
        budget.path_bytes = path_bytes;
        budget.content_bytes = content_bytes;
        let mut reads = ReadBudget::comparison();
        reads.lookups = 1;
        assert_eq!(
            owner.refresh_budgeted(1, &cancel, reads, budget),
            Err(SnapshotError::Read(ReaderError::LimitExceeded))
        );
        assert_eq!(content(&owner, 1, SnapshotSide::Target, b"stage"), b"old");
    }
    let mut budget = tree::TreeBudget::new();
    budget.entries = 2;
    budget.path_bytes = 9;
    budget.content_bytes = 11;
    let mut reads = ReadBudget::comparison();
    reads.lookups = 1;
    assert_eq!(owner.refresh_budgeted(1, &cancel, reads, budget), Ok(2));
    assert_eq!(content(&owner, 2, SnapshotSide::Base, b"base"), b"original");
    assert_eq!(content(&owner, 2, SnapshotSide::Target, b"stage"), b"new");
    // Reused bytes count too, and the later path is the one left out.
    let mut budget = tree::TreeBudget::new();
    budget.content_bytes = 10;
    let mut reads = ReadBudget::comparison();
    reads.lookups = 0;
    assert_eq!(owner.refresh_budgeted(2, &cancel, reads, budget), Ok(3));
    assert_eq!(content(&owner, 3, SnapshotSide::Base, b"base"), b"original");
    let entry = owner.entry(3, SnapshotSide::Target, b"stage").unwrap();
    assert_eq!(entry.content(), CapturedContent::NotCaptured);
}

#[test]
fn refresh_shares_mutable_limits_and_deadline() {
    let repo = Repo::new();
    let root = repo.git.parent().unwrap();
    let staged = repo.write_object(Kind::Blob, b"old");
    write_index(&repo.git, b"file", staged);
    fs::write(root.join("file"), b"work").unwrap();
    let cancel = AtomicBool::new(false);
    let mut owner =
        SnapshotOwner::new(repo.open().unwrap(), b"WORK", b"INDEX", None, &cancel).unwrap();
    fs::write(root.join("file"), b"data").unwrap();
    let staged = repo.write_object(Kind::Blob, b"new");
    write_index(&repo.git, b"file", staged);
    // One staged entry, root metadata marker, one work leaf; path bytes 4+4+4.
    for (entry_count, path_bytes, content_bytes) in [(2, 12, 7), (3, 11, 7)] {
        let mut budget = tree::TreeBudget::new();
        budget.entries = entry_count;
        budget.path_bytes = path_bytes;
        budget.content_bytes = content_bytes;
        assert_eq!(
            owner.refresh_budgeted(1, &cancel, ReadBudget::comparison(), budget),
            Err(SnapshotError::Read(ReaderError::LimitExceeded))
        );
        assert_eq!(content(&owner, 1, SnapshotSide::Base, b"file"), b"work");
        assert_eq!(content(&owner, 1, SnapshotSide::Target, b"file"), b"old");
    }
    let mut expired = ReadBudget::comparison();
    expired.deadline = Some(Instant::now());
    assert_eq!(
        owner.refresh_budgeted(1, &cancel, expired, tree::TreeBudget::new()),
        Err(SnapshotError::Read(ReaderError::DeadlineExceeded))
    );
    let mut budget = tree::TreeBudget::new();
    budget.entries = 3;
    budget.path_bytes = 12;
    budget.content_bytes = 7;
    assert_eq!(
        owner.refresh_budgeted(1, &cancel, ReadBudget::comparison(), budget),
        Ok(2)
    );
    assert_eq!(content(&owner, 2, SnapshotSide::Base, b"file"), b"data");
    assert_eq!(content(&owner, 2, SnapshotSide::Target, b"file"), b"new");
}

// SR-27, SR-29, SR-40: refresh is bound to the retained descriptor rather than its old path.
#[test]
fn refresh_uses_original_root_after_path_replacement() {
    let repo = Repo::new();
    let root = repo.git.parent().unwrap();
    fs::write(root.join("file"), b"original-work").unwrap();
    let cancel = AtomicBool::new(false);
    let mut owner =
        SnapshotOwner::new(repo.open().unwrap(), b"INDEX", b"WORK", None, &cancel).unwrap();
    let relocation = Fixture::new();
    let moved = relocation.0.join("original");
    fs::rename(root, &moved).unwrap();
    fs::create_dir(root).unwrap();
    fs::write(root.join("replacement"), b"replacement-content").unwrap();
    fs::write(moved.join("file"), b"updated-original").unwrap();
    assert_eq!(owner.refresh(1, &cancel), Ok(2));
    assert_eq!(
        content(&owner, 2, SnapshotSide::Target, b"file"),
        b"updated-original"
    );
    assert_eq!(
        owner
            .entry(2, SnapshotSide::Target, b"replacement")
            .unwrap_err(),
        SnapshotError::MissingEntry
    );
}

#[test]
fn linked_refresh_uses_its_own_index_and_worktree() {
    let common = Repo::new();
    let linked = Fixture::new();
    let git = common.git.join("worktrees/linked");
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
    let blob = common.write_object(Kind::Blob, b"old-linked-stage");
    write_index(&git, b"file", blob);
    fs::write(linked.0.join("file"), b"old-linked-work").unwrap();
    let reader = RepositoryReader::new(
        RepositoryLayout::authorize(RepositoryGrants {
            worktree: &linked.0,
            git_dir: Some(&git),
            common_dir: Some(&common.git),
        })
        .unwrap(),
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    let mut owner = SnapshotOwner::new(reader, b"INDEX", b"WORK", None, &cancel).unwrap();
    let changed = common.write_object(Kind::Blob, b"new-linked-stage");
    write_index(&git, b"file", changed);
    fs::write(linked.0.join("file"), b"new-linked-work").unwrap();
    fs::write(common.git.join("index"), b"malformed common index").unwrap();
    fs::write(
        common.git.parent().unwrap().join("outside-file"),
        b"outside-fixture",
    )
    .unwrap();
    assert_eq!(owner.refresh(1, &cancel), Ok(2));
    assert_eq!(
        content(&owner, 2, SnapshotSide::Base, b"file"),
        b"new-linked-stage"
    );
    assert_eq!(
        content(&owner, 2, SnapshotSide::Target, b"file"),
        b"new-linked-work"
    );
    assert_eq!(
        owner
            .entry(2, SnapshotSide::Target, b"outside-file")
            .unwrap_err(),
        SnapshotError::MissingEntry
    );
}

// SR-32, SR-40, T-14: even expiry at the last checkpoint must leave the
// original captured bytes available for an authorized retry.
#[test]
fn staged_refresh_expiry_preserves_both_sides_and_allows_retry() {
    use super::super::tests::with_capture_clock;

    let repo = Repo::new();
    let (committed, _) = file_commit(&repo, b"file", b"original", &[], "base");
    write_ref(&repo, "HEAD", committed.commit.to_string().as_bytes());
    let old = repo.write_object(Kind::Blob, b"staged");
    let new = repo.write_object(Kind::Blob, b"updated");
    let cancelled = AtomicBool::new(false);
    for (base, target, staged, pinned) in [
        (
            b"HEAD".as_slice(),
            b"INDEX".as_slice(),
            SnapshotSide::Target,
            SnapshotSide::Base,
        ),
        (b"INDEX", b"HEAD", SnapshotSide::Base, SnapshotSide::Target),
    ] {
        write_index(&repo.git, b"file", old);
        let prepare =
            || SnapshotOwner::new(repo.open().unwrap(), base, target, None, &cancelled).unwrap();
        let mut owner = prepare();
        let mut reference = prepare();
        write_index(&repo.git, b"file", new);
        let (result, checks) = with_capture_clock(usize::MAX, || reference.refresh(1, &cancelled));
        assert_eq!(result, Ok(2));
        for expires_at in [checks / 2, checks - 1] {
            let (result, _) = with_capture_clock(expires_at, || owner.refresh(1, &cancelled));
            assert_eq!(
                result,
                Err(SnapshotError::Read(ReaderError::DeadlineExceeded))
            );
            assert_eq!(owner.current().generation(), 1);
            assert_eq!(content(&owner, 1, pinned, b"file"), b"original");
            assert_eq!(content(&owner, 1, staged, b"file"), b"staged");
        }
        assert_eq!(owner.refresh(1, &cancelled), Ok(2));
        assert_eq!(content(&owner, 2, pinned, b"file"), b"original");
        assert_eq!(content(&owner, 2, staged, b"file"), b"updated");
    }
}

mod open;
mod oracle;
mod scale;

// ADR 0022, T-14: a damaged object or an exhausted budget is a failed refresh,
// never missing content, and the published generation stays complete.
#[test]
fn failures_while_loading_changed_content_preserve_the_generation() {
    let repo = Repo::new();
    let (base, one) = file_commit(&repo, b"file", b"one", &[], "base");
    let name = base.commit.to_string();
    write_index(&repo.git, b"file", one);
    let file = repo.git.parent().unwrap().join("file");
    fs::write(&file, b"one").unwrap();
    let cancel = AtomicBool::new(false);
    let reader = repo.open().unwrap();
    let mut owner = SnapshotOwner::new(reader, name.as_bytes(), b"WORK", None, &cancel).unwrap();
    assert!(owner.current().base().is_empty() && owner.current().target().is_empty());

    fs::write(&file, b"two").unwrap();
    let object = fs::read(repo.loose_path(one)).unwrap();
    fs::write(repo.loose_path(one), b"damaged").unwrap();
    assert_eq!(
        owner.refresh(1, &cancel),
        Err(SnapshotError::Read(ReaderError::InvalidObject))
    );
    fs::write(repo.loose_path(one), object).unwrap();
    for (lookups, work) in [(0, usize::MAX), (1, 0)] {
        let mut budget = ReadBudget::comparison();
        budget.lookups = lookups;
        budget.work = work;
        assert_eq!(
            owner.refresh_budgeted(1, &cancel, budget, tree::TreeBudget::new()),
            Err(SnapshotError::Read(ReaderError::LimitExceeded))
        );
    }
    assert_eq!(owner.current().generation(), 1);
    assert!(owner.current().base().is_empty() && owner.current().target().is_empty());
    assert_eq!(owner.refresh(1, &cancel), Ok(2));
    assert_eq!(content(&owner, 2, SnapshotSide::Base, b"file"), b"one");
    assert_eq!(content(&owner, 2, SnapshotSide::Target, b"file"), b"two");
}

// SR-31: an index and a working listing share one per-side file limit.
#[test]
fn each_side_has_its_own_file_limit() {
    let repo = Repo::new();
    let (base, blob) = file_commit(&repo, b"a", b"one", &[], "base");
    let name = base.commit.to_string();
    write_index(&repo.git, b"a", blob);
    let root = repo.git.parent().unwrap();
    fs::write(root.join("a"), b"one").unwrap();
    let capture = |files| {
        let mut entries = tree::TreeBudget::new();
        entries.side_files = files;
        repo.open()
            .unwrap()
            .capture_work_budgeted(
                name.as_bytes(),
                b"WORK",
                None,
                &AtomicBool::new(false),
                ReadBudget::comparison(),
                entries,
            )
            .map(|_| ())
    };
    assert_eq!(capture(1), Ok(()));
    fs::write(root.join("b"), b"two").unwrap();
    assert_eq!(capture(1), Err(ReaderError::LimitExceeded));
    assert_eq!(capture(2), Ok(()));
}

// SR-34: the state itself, not the path or object, appears in Debug output.
#[test]
fn uncaptured_entries_are_redacted() {
    let id = ObjectId::from_bytes_or_panic(&[0xab; 20]);
    let entry = CapturedEntry::not_captured(b"private".to_vec(), id, CapturedEntryKind::Regular);
    let debug = format!("{entry:?} {:?}", entry.content());
    assert!(debug.contains("NotCaptured"));
    for secret in ["private", "abab", "112, 114"] {
        assert!(!debug.contains(secret));
    }
    let secret = CapturedContent::Bytes(b"private");
    assert_eq!(format!("{secret:?}"), "Bytes(7)");
    assert!(
        !ReaderError::ObjectTooLarge
            .to_string()
            .contains(char::is_numeric)
    );
}
