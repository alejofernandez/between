use super::super::tests::{Repo, commit, write_ref};
use super::*;
use crate::repository::{RepositoryGrants, tests::Fixture};
use std::{fs, os::unix::fs::symlink};

fn compare(
    reader: &RepositoryReader,
    base: ObjectId,
    target: ObjectId,
) -> Result<CommittedComparison, ReaderError> {
    reader.resolve_comparison(
        base.to_string().as_bytes(),
        target.to_string().as_bytes(),
        None,
        &AtomicBool::new(false),
    )
}

fn direct(
    reader: &RepositoryReader,
    base: &[u8],
    target: &[u8],
) -> Result<CommittedComparison, ReaderError> {
    reader.resolve_comparison(
        base,
        target,
        Some(ComparisonMode::Direct),
        &AtomicBool::new(false),
    )
}

fn tag(repo: &Repo, kind: &str, target: ObjectId) -> ObjectId {
    repo.write_object(
        Kind::Tag,
        format!("object {target}\ntype {kind}\ntag fixture\n\nmessage\n").as_bytes(),
    )
}

// M1-03: all parents participate, timestamps cannot change the best common ancestor.
#[test]
fn resolves_ancestor_equal_and_non_first_parent_merge() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let root = commit(&repo, tree, &[], "root", 90);
    let first = commit(&repo, tree, &[root], "first", 80);
    let second = commit(&repo, tree, &[root], "second", 10);
    let merge = commit(&repo, tree, &[first, second], "merge", 1);
    let reader = repo.open().unwrap();
    for (left, right, base) in [
        (root, root, root),
        (root, merge, root),
        (merge, root, root),
        (second, merge, second),
        (merge, second, second),
    ] {
        assert_eq!(
            compare(&reader, left, right).unwrap().effective_base.commit,
            base
        );
    }
}

#[test]
fn unrelated_and_criss_cross_are_distinct_errors() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let root = commit(&repo, tree, &[], "root", 1);
    let other = commit(&repo, tree, &[], "other", 1);
    let left = commit(&repo, tree, &[root], "left", 2);
    let right = commit(&repo, tree, &[root], "right", 3);
    let merge1 = commit(&repo, tree, &[left, right], "merge1", 4);
    let merge2 = commit(&repo, tree, &[right, left], "merge2", 5);
    let reader = repo.open().unwrap();
    assert_eq!(compare(&reader, root, other), Err(ReaderError::NoMergeBase));
    assert_eq!(
        compare(&reader, merge1, merge2),
        Err(ReaderError::MultipleMergeBases)
    );
}

// SR-28, SR-31, SR-38: missing or malformed parents must fail the whole traversal.
#[test]
fn invalid_ancestry_fails_merge_base_even_with_equal_endpoints() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let malformed = repo.write_object(Kind::Commit, b"not a commit");
    let blob = repo.write_object(Kind::Blob, b"not a commit");
    let missing = ObjectId::from_hex(b"1111111111111111111111111111111111111111").unwrap();
    let reader = repo.open().unwrap();
    for (parent, expected) in [
        (malformed, ReaderError::InvalidObject),
        (blob, ReaderError::InvalidObject),
        (missing, ReaderError::MissingObject),
    ] {
        let child = commit(&repo, tree, &[parent], "child", 1);
        assert_eq!(compare(&reader, child, child), Err(expected));
        assert!(
            direct(
                &reader,
                child.to_string().as_bytes(),
                child.to_string().as_bytes()
            )
            .is_ok()
        );
    }
    let dup = repo.write_object(Kind::Commit, format!("tree {tree}\nauthor Fixture <fixture@example.invalid> 1 +0000\ncommitter Fixture <fixture@example.invalid> 1 +0000\nparent {missing}\n\nfixture\n").as_bytes());
    assert_eq!(compare(&reader, dup, dup), Err(ReaderError::InvalidObject));
}

#[test]
fn shallow_and_grafts_only_block_merge_base() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let root = commit(&repo, tree, &[], "root", 1);
    let name = root.to_string();
    let reader = repo.open().unwrap();
    for path in ["shallow", "info/grafts"] {
        write_ref(&repo, path, b"fixture");
        assert_eq!(
            compare(&reader, root, root),
            Err(ReaderError::UnsupportedHistory)
        );
        assert!(direct(&reader, name.as_bytes(), name.as_bytes()).is_ok());
        fs::remove_file(repo.git.join(path)).unwrap();
    }
}

// SR-25, SR-26, SR-29, SR-38: refs are a restricted namespace and validated bytes.
#[test]
fn rejects_unsupported_revision_names_and_accepts_raw_ref_bytes() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let root = commit(&repo, tree, &[], "root", 1);
    let name = root.to_string();
    let reader = repo.open().unwrap();
    let oversized = vec![b'x'; 1025];
    let deep = b"x/".repeat(64);
    for invalid in [
        b"".as_slice(),
        b"/main",
        b"./main",
        b"../main",
        b"main/../x",
        b"main//x",
        b"main\0x",
        b"refs/replace/x",
        b"refs/notes/x",
        b"main...HEAD",
        b"HEAD^",
        b"HEAD~1",
        b"main@{0}",
        b"1234abcd",
        b"INDEX",
        b"WORK",
        b"@",
        b"main ",
        &oversized,
        &deep,
    ] {
        assert_eq!(
            direct(&reader, invalid, name.as_bytes()),
            Err(ReaderError::InvalidRevision)
        );
    }
    assert!(validate_qualified(b"refs/heads/raw-\xff").is_ok());
    write_ref(&repo, "refs/heads/1234abcd", name.as_bytes());
    assert_eq!(
        direct(&reader, b"1234abcd", name.as_bytes())
            .unwrap()
            .requested_base
            .commit,
        root
    );
    assert_eq!(
        direct(&reader, b"refs/heads/1234abcd", name.as_bytes())
            .unwrap()
            .requested_base
            .commit,
        root
    );
    let raw = "refs/heads/café".as_bytes();
    let path = repo.git.join(OsStr::from_bytes(raw));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, &name).unwrap();
    assert_eq!(
        direct(&reader, raw, name.as_bytes())
            .unwrap()
            .requested_base
            .commit,
        root
    );
}

#[test]
fn packed_and_loose_precedence_ambiguity_and_missing_refs() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let root = commit(&repo, tree, &[], "root", 1);
    let tip = commit(&repo, tree, &[root], "tip", 2);
    write_ref(
        &repo,
        "packed-refs",
        format!("{root} refs/heads/main\n{root} refs/remotes/upstream/main\n").as_bytes(),
    );
    write_ref(&repo, "HEAD", format!("{tip}\r\n").as_bytes());
    let reader = repo.open().unwrap();
    assert_eq!(
        direct(&reader, b"main", b"HEAD")
            .unwrap()
            .requested_base
            .commit,
        root
    );
    assert_eq!(
        direct(&reader, b"upstream/main", b"HEAD")
            .unwrap()
            .requested_base
            .commit,
        root
    );
    write_ref(&repo, "refs/heads/main", tip.to_string().as_bytes());
    assert_eq!(
        direct(&reader, b"main", b"HEAD")
            .unwrap()
            .requested_base
            .commit,
        tip
    );
    write_ref(&repo, "refs/tags/main", tip.to_string().as_bytes());
    assert_eq!(
        direct(&reader, b"main", b"HEAD"),
        Err(ReaderError::AmbiguousRevision)
    );
    assert_eq!(
        direct(&reader, b"refs/heads/main", b"HEAD")
            .unwrap()
            .requested_base
            .commit,
        tip
    );
    write_ref(&repo, "HEAD", b"ref: refs/heads/unborn\n");
    assert_eq!(
        direct(&reader, b"refs/heads/main", b"HEAD"),
        Err(ReaderError::MissingRevision)
    );
    write_ref(
        &repo,
        "packed-refs",
        format!("{root} refs/heads/main\n{tip} refs/heads/main\n").as_bytes(),
    );
    assert_eq!(
        direct(&reader, b"main", b"HEAD"),
        Err(ReaderError::InvalidPackedRefs)
    );
    for malformed in [
        format!("{root} refs/heads/main extra\n"),
        format!("{root} refs/heads/main\ntrailing\n"),
        format!("{root} refs/heads/main\n^{tip} trailing\n"),
        format!("{root} refs/heads/main\n^{tip}\n^{root}\n"),
    ] {
        write_ref(&repo, "packed-refs", malformed.as_bytes());
        assert_eq!(
            direct(&reader, b"main", b"HEAD"),
            Err(ReaderError::InvalidPackedRefs)
        );
    }
    write_ref(
        &repo,
        "packed-refs",
        format!("{root} refs/replace/fixture\n").as_bytes(),
    );
    assert_eq!(
        direct(&reader, b"main", b"HEAD"),
        Err(ReaderError::UnsupportedMetadata)
    );
}

#[test]
fn malformed_or_unsafe_loose_reference_never_falls_back_to_packed() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let root = commit(&repo, tree, &[], "root", 1);
    let name = root.to_string();
    write_ref(
        &repo,
        "packed-refs",
        format!("{root} refs/heads/main\n").as_bytes(),
    );
    let reader = repo.open().unwrap();
    let path = repo.git.join("refs/heads/main");
    for malformed in [
        format!("{root}\ntrailing"),
        format!("{root} \n"),
        "ref: refs/heads/main\ntrailing".into(),
        "ref: HEAD\n".into(),
        "ref: refs/replace/fixture\n".into(),
        "ref: refs/heads/../fixture\n".into(),
    ] {
        write_ref(&repo, "refs/heads/main", malformed.as_bytes());
        assert_eq!(
            direct(&reader, b"main", name.as_bytes()),
            Err(ReaderError::InvalidRevision)
        );
    }
    write_ref(&repo, "refs/heads/main", &vec![b'x'; 1032]);
    assert_eq!(
        direct(&reader, b"main", name.as_bytes()),
        Err(ReaderError::LimitExceeded)
    );
    fs::remove_file(&path).unwrap();
    let other = repo.git.join("other");
    fs::write(&other, &name).unwrap();
    symlink(&other, &path).unwrap();
    assert_eq!(
        direct(&reader, b"main", name.as_bytes()),
        Err(ReaderError::Layout(LayoutError::Unavailable))
    );
    fs::remove_file(&path).unwrap();
    fs::hard_link(&other, &path).unwrap();
    assert_eq!(
        direct(&reader, b"main", name.as_bytes()),
        Err(ReaderError::Layout(LayoutError::Unavailable))
    );
    fs::remove_file(&path).unwrap();
    assert!(direct(&reader, b"main", name.as_bytes()).is_ok());
}

#[test]
fn symbolic_ref_chains_and_cycles() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let root = commit(&repo, tree, &[], "root", 1);
    let name = root.to_string();
    let reader = repo.open().unwrap();
    for n in 0..8 {
        write_ref(
            &repo,
            &format!("refs/heads/r{n}"),
            format!("ref: refs/heads/r{}\n", n + 1).as_bytes(),
        );
    }
    write_ref(&repo, "refs/heads/r8", name.as_bytes());
    assert!(direct(&reader, b"r0", name.as_bytes()).is_ok());
    write_ref(&repo, "refs/heads/r8", b"ref: refs/heads/r9\n");
    write_ref(&repo, "refs/heads/r9", name.as_bytes());
    assert_eq!(
        direct(&reader, b"r0", name.as_bytes()),
        Err(ReaderError::LimitExceeded)
    );
    write_ref(&repo, "refs/heads/r1", b"ref: refs/heads/r0\n");
    assert_eq!(
        direct(&reader, b"r0", name.as_bytes()),
        Err(ReaderError::InvalidRevision)
    );
}

#[test]
fn tags_peel_actual_objects_and_ignore_packed_hints() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let root = commit(&repo, tree, &[], "root", 1);
    let other = commit(&repo, tree, &[], "other", 2);
    let first = tag(&repo, "commit", root);
    let second = tag(&repo, "tag", first);
    let name = root.to_string();
    write_ref(
        &repo,
        "packed-refs",
        format!("# pack-refs with: peeled\n{second} refs/tags/release\n^{other}\n").as_bytes(),
    );
    let reader = repo.open().unwrap();
    assert_eq!(
        direct(&reader, b"release", name.as_bytes())
            .unwrap()
            .requested_base
            .commit,
        root
    );
    let wrong = tag(&repo, "commit", first);
    assert_eq!(
        direct(&reader, wrong.to_string().as_bytes(), name.as_bytes()),
        Err(ReaderError::InvalidObject)
    );
    let noncommit = tag(&repo, "tree", tree);
    assert_eq!(
        direct(&reader, noncommit.to_string().as_bytes(), name.as_bytes()),
        Err(ReaderError::NonCommitRevision)
    );
    let mut latest = first;
    for _ in 1..8 {
        latest = tag(&repo, "tag", latest);
    }
    assert!(direct(&reader, latest.to_string().as_bytes(), name.as_bytes()).is_ok());
    latest = tag(&repo, "tag", latest);
    assert_eq!(
        direct(&reader, latest.to_string().as_bytes(), name.as_bytes()),
        Err(ReaderError::LimitExceeded)
    );
}

#[test]
fn linked_head_is_only_read_from_the_authorized_worktree() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let main = commit(&repo, tree, &[], "main", 1);
    let topic = commit(&repo, tree, &[main], "topic", 2);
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
    write_ref(&repo, "HEAD", main.to_string().as_bytes());
    write_ref(&repo, "refs/heads/topic", topic.to_string().as_bytes());
    fs::write(git.join("HEAD"), b"ref: refs/heads/topic\n").unwrap();
    fs::create_dir_all(git.join("refs/heads")).unwrap();
    fs::write(git.join("refs/heads/topic"), main.to_string()).unwrap();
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
        direct(&reader, b"HEAD", b"topic")
            .unwrap()
            .requested_base
            .commit,
        topic
    );
    fs::remove_file(git.join("HEAD")).unwrap();
    assert_eq!(
        direct(&reader, b"HEAD", b"topic"),
        Err(ReaderError::MissingRevision)
    );
}

// M1-07, SR-31, SR-32: aggregate limits count repeated metadata, files and decoding.
#[test]
fn resolution_uses_one_budget_and_one_compact_commit_cache() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let root = commit(&repo, tree, &[], "root", 1);
    let tip = commit(&repo, tree, &[root], "tip", 2);
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let root_name = root.to_string();
    let tip_name = tip.to_string();
    let resolve = |budget, edges| {
        Resolution::new(&reader, &cancelled, budget, edges)?.compare(
            root_name.as_bytes(),
            tip_name.as_bytes(),
            ComparisonMode::MergeBase,
        )
    };
    let config_bytes = fs::metadata(repo.git.join("config")).unwrap().len() as usize;
    let file_bytes = 3 * config_bytes
        + fs::metadata(repo.loose_path(root)).unwrap().len() as usize
        + fs::metadata(repo.loose_path(tip)).unwrap().len() as usize;
    let mut measured = Resolution::new(&reader, &cancelled, ReadBudget::comparison(), 1).unwrap();
    measured.resolve(root_name.as_bytes()).unwrap();
    measured.resolve(tip_name.as_bytes()).unwrap();
    let object_work = ReadBudget::comparison().work - measured.budget.work;
    assert_eq!(
        ReadBudget::comparison().files - measured.budget.files,
        file_bytes
    );
    assert_eq!(
        ReadBudget::comparison().lookups - measured.budget.lookups,
        2
    );
    let budget = |files, work, lookups| ReadBudget {
        files,
        work,
        lookups,
        deadline: None,
        packs: Default::default(),
    };
    assert!(resolve(budget(file_bytes, object_work, 2), 1).is_ok());
    assert_eq!(
        resolve(budget(file_bytes - 1, object_work, 2), 1),
        Err(ReaderError::LimitExceeded)
    );
    assert_eq!(
        resolve(budget(file_bytes, object_work - 1, 2), 1),
        Err(ReaderError::LimitExceeded)
    );
    assert_eq!(
        resolve(budget(file_bytes, object_work, 1), 1),
        Err(ReaderError::LimitExceeded)
    );
    assert_eq!(
        resolve(budget(file_bytes, object_work, 2), 0),
        Err(ReaderError::LimitExceeded)
    );
    let mut cancelled_resolution =
        Resolution::new(&reader, &cancelled, ReadBudget::comparison(), 1).unwrap();
    cancelled_resolution.resolve(root_name.as_bytes()).unwrap();
    cancelled.store(true, Ordering::Relaxed);
    assert_eq!(
        cancelled_resolution.resolve(tip_name.as_bytes()),
        Err(ReaderError::Cancelled)
    );
    assert!(matches!(
        Resolution::new(&reader, &cancelled, ReadBudget::comparison(), 1),
        Err(ReaderError::Cancelled)
    ));
}
