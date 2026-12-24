use super::super::tests::{Repo, commit, write_ref};
use super::*;
use crate::repository::{RepositoryGrants, tests::Fixture};
use std::{collections::BTreeSet, fs, os::unix::fs::symlink};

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

// SR-28, SR-31, SR-38: missing or malformed parents fail a walk that reads them.
#[test]
fn invalid_ancestry_fails_merge_base_only_when_read() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let other = commit(&repo, tree, &[], "other", 1);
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
        let expected = Err(expected);
        assert_eq!(compare(&reader, child, other), expected);
        assert_eq!(compare(&reader, other, child), expected);
        // Equal endpoints are their own merge base, so no parent is read.
        assert_eq!(
            compare(&reader, child, child)
                .unwrap()
                .effective_base
                .commit,
            child
        );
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

/// The merge base, and how many commits were read to find it.
fn walk(
    reader: &RepositoryReader,
    base: ObjectId,
    target: ObjectId,
) -> (Result<ObjectId, ReaderError>, usize) {
    let cancelled = AtomicBool::new(false);
    let mut resolution =
        Resolution::new(reader, &cancelled, ReadBudget::comparison(), PARENT_LIMIT).unwrap();
    let result = resolution
        .compare(
            base.to_string().as_bytes(),
            target.to_string().as_bytes(),
            ComparisonMode::MergeBase,
        )
        .map(|comparison| comparison.effective_base.commit);
    (result, resolution.commits.len())
}

fn limited(
    reader: &RepositoryReader,
    base: ObjectId,
    target: ObjectId,
    lookups: usize,
    edges: usize,
) -> Result<ObjectId, ReaderError> {
    let cancelled = AtomicBool::new(false);
    let budget = ReadBudget {
        lookups,
        deadline: None,
        ..ReadBudget::comparison()
    };
    Resolution::new(reader, &cancelled, budget, edges)?
        .compare(
            base.to_string().as_bytes(),
            target.to_string().as_bytes(),
            ComparisonMode::MergeBase,
        )
        .map(|comparison| comparison.effective_base.commit)
}

/// A linear history, oldest first, whose oldest parent is `parents`.
fn chain(
    repo: &Repo,
    parents: &[ObjectId],
    length: u32,
    name: &str,
    first_date: u32,
) -> Vec<ObjectId> {
    let tree = repo.write_object(Kind::Tree, b"");
    let mut parents = parents.to_vec();
    (0..length)
        .map(|n| {
            let id = commit(repo, tree, &parents, &format!("{name}{n}"), first_date + n);
            parents = vec![id];
            id
        })
        .collect()
}

// M1-07, SR-31, T-14: history older than the merge base costs nothing.
#[test]
fn long_history_resolves_near_its_tip_at_exact_limits() {
    let repo = Repo::new();
    let missing = ObjectId::from_hex(b"1111111111111111111111111111111111111111").unwrap();
    let history = chain(&repo, &[missing], 300, "history", 0);
    let reader = repo.open().unwrap();
    let (base, tip) = (history[297], history[299]);
    for (left, right) in [(base, tip), (tip, base)] {
        assert_eq!(walk(&reader, left, right), (Ok(base), 3));
        assert_eq!(limited(&reader, left, right, 3, 3), Ok(base));
        assert_eq!(
            limited(&reader, left, right, 2, 3),
            Err(ReaderError::LimitExceeded)
        );
        assert_eq!(
            limited(&reader, left, right, 3, 2),
            Err(ReaderError::LimitExceeded)
        );
    }
    assert_eq!(walk(&reader, tip, tip), (Ok(tip), 1));

    // Both sides moved: their new commits and the fork point are read.
    let fork = history[299];
    let left = chain(&repo, &[fork], 5, "left", 300);
    let right = chain(&repo, &[fork], 7, "right", 300);
    let (left, right) = (left[4], right[6]);
    for (left, right) in [(left, right), (right, left)] {
        assert_eq!(walk(&reader, left, right), (Ok(fork), 13));
        assert_eq!(limited(&reader, left, right, 13, 13), Ok(fork));
        assert_eq!(
            limited(&reader, left, right, 12, 13),
            Err(ReaderError::LimitExceeded)
        );
    }
}

// SR-31, T-11: repository content controls dates. They change the cost, not the result.
#[test]
fn misleading_dates_cost_reads_and_then_fail_explicitly() {
    let repo = Repo::new();
    let history = chain(&repo, &[], 200, "history", 100);
    let fork = history[199];
    let tree = repo.write_object(Kind::Tree, b"");
    let left = commit(&repo, tree, &[fork], "left", 1000);
    // Older than all history, so the walk reads everything before expanding it.
    let right = commit(&repo, tree, &[fork], "right", 0);
    let reader = repo.open().unwrap();
    for (left, right) in [(left, right), (right, left)] {
        assert_eq!(walk(&reader, left, right), (Ok(fork), 202));
        assert_eq!(limited(&reader, left, right, 202, 201), Ok(fork));
        assert_eq!(
            limited(&reader, left, right, 201, 201),
            Err(ReaderError::LimitExceeded)
        );
        assert_eq!(
            limited(&reader, left, right, 202, 200),
            Err(ReaderError::LimitExceeded)
        );
    }
}

fn dated(repo: &Repo, parents: &[ObjectId], message: &str, date: &str) -> ObjectId {
    let tree = repo.write_object(Kind::Tree, b"");
    let mut body = format!("tree {tree}\n");
    for parent in parents {
        body.push_str(&format!("parent {parent}\n"));
    }
    body.push_str(&format!("author Fixture <fixture@example.invalid> {date}\ncommitter Fixture <fixture@example.invalid> {date}\n\n{message}\n"));
    repo.write_object(Kind::Commit, body.as_bytes())
}

// Commits with these pass object validation, but the date cannot be parsed.
const BAD_DATES: [&str; 2] = ["", "99999999999999999999 +0000"];

#[test]
fn unreadable_date_sorts_as_oldest_and_is_not_an_error() {
    let repo = Repo::new();
    let root = dated(&repo, &[], "root", "-20 +0000");
    let fork = dated(&repo, &[root], "fork", "-10 +0000");
    let reader = repo.open().unwrap();
    for date in BAD_DATES {
        let tip = dated(&repo, &[fork], "tip", date);
        // The fork is newer than the tip, so its parent is read first.
        assert_eq!(walk(&reader, fork, tip), (Ok(fork), 3), "{date:?}");
        // A newer tip is expanded first and the parent is never needed.
        let readable = dated(&repo, &[fork], "readable", "0 +0000");
        assert_eq!(walk(&reader, fork, readable), (Ok(fork), 2));
    }
}

// The older common ancestor is found first and must later be ruled out, through
// a commit that had already been expanded.
#[test]
fn later_marks_pass_through_expanded_commits() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let root = commit(&repo, tree, &[], "root", 7);
    let older = commit(&repo, tree, &[root], "older", 8);
    let best = commit(&repo, tree, &[older], "best", 9);
    let left = commit(&repo, tree, &[best], "left", 10);
    let right = commit(&repo, tree, &[older, best], "right", 1);
    let reader = repo.open().unwrap();
    assert_eq!(walk(&reader, left, right).0, Ok(best));
    assert_eq!(walk(&reader, right, left).0, Ok(best));
}

// A commit is expanded again only for a new mark. Otherwise parents dated after
// their children would be walked once per path, doubling with every merge.
#[test]
fn stacked_merges_with_reversed_dates_are_not_walked_once_per_path() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let root = commit(&repo, tree, &[], "root", 1000);
    let mut tip = root;
    for n in 0..30 {
        let left = commit(&repo, tree, &[tip], &format!("left{n}"), 999 - 2 * n);
        let right = commit(&repo, tree, &[tip], &format!("right{n}"), 999 - 2 * n);
        tip = commit(
            &repo,
            tree,
            &[left, right],
            &format!("merge{n}"),
            998 - 2 * n,
        );
    }
    let side = commit(&repo, tree, &[root], "side", 0);
    let reader = repo.open().unwrap();
    assert_eq!(walk(&reader, tip, side), (Ok(root), 92));
}

#[test]
fn walk_observes_cancellation_between_graph_steps() {
    let repo = Repo::new();
    let history = chain(&repo, &[], 3, "history", 1);
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let mut resolution =
        Resolution::new(&reader, &cancelled, ReadBudget::comparison(), PARENT_LIMIT).unwrap();
    for &id in &history {
        resolution.commit(id).unwrap();
    }
    // Nothing is left to read, so only the walk itself can notice.
    cancelled.store(true, Ordering::Relaxed);
    assert_eq!(
        resolution.merge_base(history[0], history[2]),
        Err(ReaderError::Cancelled)
    );
}

// The complete traversal that the bounded walk replaced, kept as its oracle.
impl Resolution<'_> {
    // Traverse every parent. Explicit entry/exit marks detect cycles without recursion.
    // The operation retains only parsed IDs and bounded edges, not commit bodies.
    fn ancestors(&mut self, start: ObjectId) -> Result<BTreeSet<ObjectId>, ReaderError> {
        let mut complete = BTreeSet::new();
        let mut active = BTreeSet::new();
        let mut pending = vec![(start, false)];
        while let Some((id, exit)) = pending.pop() {
            self.budget.check(self.cancelled)?;
            if exit {
                active.remove(&id);
                complete.insert(id);
            } else if !complete.contains(&id) {
                if !active.insert(id) {
                    return Err(ReaderError::InvalidObject);
                }
                pending.push((id, true));
                let node = self.commit(id)?;
                pending.extend(node.parents.iter().map(|&parent| (parent, false)));
            }
        }
        Ok(complete)
    }

    fn complete_merge_base(
        &mut self,
        left: ObjectId,
        right: ObjectId,
    ) -> Result<CommittedEndpoint, ReaderError> {
        let left = self.ancestors(left)?;
        let right = self.ancestors(right)?;
        self.budget.check(self.cancelled)?;
        let mut best: BTreeSet<ObjectId> = left.intersection(&right).copied().collect();
        self.budget.check(self.cancelled)?;
        // Every parent of a common ancestor is common as well. Removing parents
        // of all common nodes leaves exactly the maximal common ancestors.
        for id in left.intersection(&right) {
            self.budget.check(self.cancelled)?;
            for parent in &self
                .commits
                .get(id)
                .ok_or(ReaderError::InvalidObject)?
                .parents
            {
                self.budget.check(self.cancelled)?;
                best.remove(parent);
            }
        }
        match best.len() {
            0 => Err(ReaderError::NoMergeBase),
            1 => Ok(self
                .commit(*best.first().ok_or(ReaderError::NoMergeBase)?)?
                .endpoint),
            _ => Err(ReaderError::MultipleMergeBases),
        }
    }
}

struct Random(u64);
impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % bound as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

/// A parent, usually a recent commit so that histories grow long and tangled.
fn pick(random: &mut Random, length: usize) -> usize {
    if random.chance(60) {
        length - 1 - random.below(length.min(4))
    } else {
        random.below(length)
    }
}

/// The parents of each commit, as positions of earlier commits.
fn random_graph(random: &mut Random) -> Vec<Vec<usize>> {
    let size = 3 + random.below(28);
    let mut graph: Vec<Vec<usize>> = vec![Vec::new()];
    while graph.len() < size {
        let length = graph.len();
        match random.below(12) {
            0 => graph.push(Vec::new()),
            1..=5 => {
                graph.push(vec![pick(random, length)]);
                for _ in 0..random.below(5) {
                    graph.push(vec![graph.len() - 1]);
                }
            }
            kind @ 6..=8 => {
                // Two parents, or three to five for an octopus merge.
                let wanted = if kind == 8 { 3 + random.below(3) } else { 2 };
                let mut parents = Vec::new();
                for _ in 0..wanted {
                    let parent = pick(random, length);
                    if !parents.contains(&parent) {
                        parents.push(parent);
                    }
                }
                graph.push(parents);
            }
            _ => {
                let (a, b) = (pick(random, length), pick(random, length));
                if a != b {
                    graph.push(vec![a, b]);
                    graph.push(vec![b, a]);
                }
            }
        }
    }
    graph
}

fn random_date(random: &mut Random, style: u64, position: usize, size: usize) -> String {
    let seconds = match style {
        0 => position,
        1 => 7,
        2 => size - position,
        // A narrow range, so that ties are common.
        3 => random.below(8),
        // Mostly ordinary, with a few unreadable or far from their neighbors.
        _ => match random.below(10) {
            0 => return BAD_DATES[random.below(BAD_DATES.len())].into(),
            1 => return format!("-{} +0000", random.below(100)),
            2 => random.below(100),
            _ => position,
        },
    };
    format!("{seconds} +0000")
}

// M1-03: any history and any dates give the result of the complete traversal.
#[test]
fn bounded_walk_equals_the_complete_traversal() {
    let number = |name| {
        std::env::var(name)
            .ok()
            .map(|value| value.parse::<u64>().expect("a number"))
    };
    let seeds = match number("BETWEEN_MERGE_BASE_SEED") {
        Some(seed) => seed..seed + 1,
        None => 0..number("BETWEEN_MERGE_BASE_SEEDS").unwrap_or(40),
    };
    let complete = seeds.end - seeds.start >= 40;
    let (mut found, mut none, mut multiple) = (0, 0, 0);
    for seed in seeds {
        let mut random = Random(seed);
        let repo = Repo::new();
        let graph = random_graph(&mut random);
        let style = seed % 5;
        let mut ids: Vec<ObjectId> = Vec::new();
        for (position, parents) in graph.iter().enumerate() {
            let parents: Vec<_> = parents.iter().map(|&parent| ids[parent]).collect();
            let date = random_date(&mut random, style, position, graph.len());
            ids.push(dated(&repo, &parents, &position.to_string(), &date));
        }
        let reader = repo.open().unwrap();
        let cancelled = AtomicBool::new(false);
        let last = ids.len() - 1;
        let mut pairs = vec![(last, last - 1), (last, last), (last, 0)];
        pairs.extend((0..12).map(|_| (pick(&mut random, ids.len()), pick(&mut random, ids.len()))));
        for (a, b) in pairs {
            let expected =
                Resolution::new(&reader, &cancelled, ReadBudget::comparison(), PARENT_LIMIT)
                    .unwrap()
                    .complete_merge_base(ids[a], ids[b])
                    .map(|endpoint| endpoint.commit);
            match expected {
                Ok(_) => found += 1,
                Err(ReaderError::NoMergeBase) => none += 1,
                Err(ReaderError::MultipleMergeBases) => multiple += 1,
                Err(error) => panic!("seed {seed}: oracle failed: {error}"),
            }
            for (left, right) in [(a, b), (b, a)] {
                assert_eq!(
                    walk(&reader, ids[left], ids[right]).0,
                    expected,
                    "seed {seed}: commits {left} and {right} of {graph:?}"
                );
            }
        }
    }
    if complete {
        assert!(
            found > 0 && none > 0 && multiple > 0,
            "{found} {none} {multiple}"
        );
    }
}
