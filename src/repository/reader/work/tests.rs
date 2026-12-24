use super::super::{
    index::tests::index,
    tests::{Repo, commit, write_ref},
};
use super::*;
use std::{
    fs,
    os::unix::{
        ffi::OsStrExt,
        fs::{PermissionsExt, symlink},
    },
    time::Instant,
};

fn path(repo: &Repo, name: &str) -> std::path::PathBuf {
    repo.git.parent().unwrap().join(name)
}
fn put(repo: &Repo, name: &str, data: &[u8]) {
    let path = path(repo, name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}
fn captured(repo: &Repo) -> Result<Vec<CapturedEntry>, ReaderError> {
    repo.open().unwrap().capture_work(&AtomicBool::new(false))
}
fn names(entries: &[CapturedEntry]) -> Vec<&[u8]> {
    entries.iter().map(CapturedEntry::path).collect()
}

#[test]
fn captures_work_bytes() {
    let repo = Repo::new();
    put(&repo, "file", b"work");
    let entries = captured(&repo).unwrap();
    assert_eq!(entries[0].path(), b"file");
    assert_eq!(entries[0].content(), Some(b"work".as_slice()));
}

// SR-28, SR-39: repository-local precedence; ignored content including an oversized file is never opened.
#[test]
fn ignore_precedence_and_tracked_descendants() {
    let repo = Repo::new();
    let missing = ObjectId::from_hex(b"1111111111111111111111111111111111111111").unwrap();
    fs::write(
        repo.git.join("index"),
        index(
            2,
            &[
                (0o100644, missing, b"ignored/keep", 0, None),
                (0o100644, missing, b"tracked.log", 0, None),
            ],
            b"",
        ),
    )
    .unwrap();
    put(
        &repo,
        ".gitignore",
        b"*.log\nignored/\n/onlyroot\n!saved.log\n**/temp\n.gitignore\n",
    );
    put(&repo, ".git/info/exclude", b"excluded\n*.txt\n");
    put(&repo, "ignored/.gitignore", b"!other\n");
    put(&repo, "ignored/keep", b"tracked");
    put(&repo, "ignored/other", b"secret");
    put(&repo, "tracked.log", b"tracked despite rule");
    put(&repo, "saved.log", b"negation");
    put(&repo, "excluded", b"excluded");
    put(&repo, "onlyroot", b"excluded");
    put(&repo, "nested/.gitignore", b"!ok.txt\n");
    put(&repo, "nested/ok.txt", b"allowed");
    put(&repo, "nested/no.txt", b"excluded");
    put(&repo, "nested/onlyroot", b"allowed");
    put(&repo, "nested/temp", b"excluded");
    fs::File::create(path(&repo, "big.log"))
        .unwrap()
        .set_len((OBJECT_LIMIT + 1) as u64)
        .unwrap();
    let entries = captured(&repo).unwrap();
    assert_eq!(
        names(&entries),
        vec![
            b"ignored/keep".as_slice(),
            b"nested/ok.txt",
            b"nested/onlyroot",
            b"saved.log",
            b"tracked.log"
        ]
    );
    assert_eq!(entries[0].content(), Some(b"tracked".as_slice()));
}

#[test]
fn working_modes_symlinks_gitlinks_and_raw_names() {
    let repo = Repo::new();
    let missing = ObjectId::from_hex(b"2222222222222222222222222222222222222222").unwrap();
    fs::write(
        repo.git.join("index"),
        index(
            2,
            &[
                (0o100755, missing, b"exe", 0, None),
                (0o160000, missing, b"module", 0, None),
                (0o100644, missing, b"removed", 0, None),
            ],
            b"",
        ),
    )
    .unwrap();
    put(
        &repo,
        ".git/config",
        b"[core]\nrepositoryformatversion=0\nbare=false\nfilemode=false\nignorecase=true\n",
    );
    put(&repo, ".gitignore", b"*.LOG\n");
    put(&repo, "secret.log", b"hidden");
    put(&repo, "exe", b"\0\xff");
    fs::set_permissions(path(&repo, "exe"), fs::Permissions::from_mode(0o644)).unwrap();
    put(&repo, "module/.git", b"unread metadata");
    put(&repo, "module/private", b"unread content");
    symlink("../outside", path(&repo, "link")).unwrap();
    fs::write(
        repo.git
            .parent()
            .unwrap()
            .join(OsStr::from_bytes(b"raw\\name")),
        b"",
    )
    .unwrap();
    let entries = captured(&repo).unwrap();
    assert_eq!(
        names(&entries),
        vec![
            b".gitignore".as_slice(),
            b"exe",
            b"link",
            b"module",
            b"raw\\name"
        ]
    );
    assert_eq!(entries[1].kind(), CapturedEntryKind::Executable);
    assert_eq!(entries[1].content(), Some(b"\0\xff".as_slice()));
    assert_eq!(entries[2].kind(), CapturedEntryKind::Symlink);
    assert_eq!(entries[2].content(), Some(b"../outside".as_slice()));
    assert_eq!(entries[3].kind(), CapturedEntryKind::Gitlink);
    assert_eq!(entries[3].id(), missing);
    assert!(entries[3].content().is_none());
}

#[test]
fn compares_pinned_work_and_index_or_commit_both_directions() {
    let repo = Repo::new();
    let staged = repo.write_object(Kind::Blob, b"index");
    let mut body = b"100644 file\0".to_vec();
    body.extend_from_slice(staged.as_slice());
    let tree = repo.write_object(Kind::Tree, &body);
    let tip = commit(&repo, tree, &[], "fixture", 1);
    write_ref(&repo, "HEAD", tip.to_string().as_bytes());
    fs::write(
        repo.git.join("index"),
        index(2, &[(0o100644, staged, b"file", 0, None)], b""),
    )
    .unwrap();
    put(&repo, "file", b"work");
    let reader = repo.open().unwrap();
    let cancel = AtomicBool::new(false);
    for other in [b"INDEX".as_slice(), b"HEAD"] {
        let forward = reader
            .capture_work_comparison(other, b"WORK", None, &cancel)
            .unwrap();
        let reverse = reader
            .capture_work_comparison(b"WORK", other, Some(ComparisonMode::Direct), &cancel)
            .unwrap();
        assert_eq!(forward.mode(), ComparisonMode::Direct);
        assert_eq!(forward.target_endpoint(), WorkComparisonEndpoint::Work);
        assert_eq!(reverse.base_endpoint(), WorkComparisonEndpoint::Work);
        assert_eq!(forward.base()[0].content(), Some(b"index".as_slice()));
        put(&repo, "file", b"changed");
        assert_eq!(reverse.base()[0].content(), Some(b"work".as_slice()));
        put(&repo, "file", b"work");
    }
    let missing = ObjectId::from_hex(b"3333333333333333333333333333333333333333").unwrap();
    fs::write(
        repo.git.join("index"),
        index(2, &[(0o100644, missing, b"file", 0, None)], b""),
    )
    .unwrap();
    assert!(
        reader
            .capture_work_comparison(b"HEAD", b"WORK", None, &cancel)
            .is_ok()
    );
    assert_eq!(
        reader
            .capture_work_comparison(b"INDEX", b"WORK", None, &cancel)
            .unwrap_err(),
        ReaderError::MissingObject
    );
    assert_eq!(
        reader
            .capture_work_comparison(b"HEAD", b"WORK", Some(ComparisonMode::MergeBase), &cancel)
            .unwrap_err(),
        ReaderError::UnsupportedComparison
    );
}

#[test]
fn rejects_unsupported_worktree_states_and_nested_repositories() {
    for (name, data, error) in [
        (
            "nested/.git",
            b"fixture".as_slice(),
            ReaderError::NestedRepository,
        ),
        ("nested/HEAD", b"fixture", ReaderError::NestedRepository),
        (
            ".git/config",
            b"[core]\nexcludesFile=/outside\n",
            ReaderError::UnsupportedIgnore,
        ),
        (
            ".git/config",
            b"[core]\nsymlinks=false\n",
            ReaderError::UnsupportedWorktree,
        ),
        (
            ".gitignore",
            b"*a*b*c*d*e*f\n",
            ReaderError::UnsupportedIgnore,
        ),
    ] {
        let repo = Repo::new();
        put(&repo, name, data);
        if name == "nested/HEAD" {
            fs::create_dir(path(&repo, "nested/objects")).unwrap();
        }
        assert_eq!(captured(&repo).unwrap_err(), error);
    }
    let repo = Repo::new();
    put(&repo, ".gitignore", b"nested/\n");
    put(&repo, "nested/.git", b"fixture");
    assert!(captured(&repo).is_ok());
    let missing = ObjectId::from_hex(b"4444444444444444444444444444444444444444").unwrap();
    fs::write(
        repo.git.join("index"),
        index(
            3,
            &[(0o100644, missing, b"file", 0x4000, Some(0x4000))],
            b"",
        ),
    )
    .unwrap();
    assert_eq!(
        captured(&repo).unwrap_err(),
        ReaderError::UnsupportedWorktree
    );
}

#[test]
fn rejects_unsafe_or_changed_eligible_entries() {
    let repo = Repo::new();
    put(&repo, "original", b"fixture");
    fs::hard_link(path(&repo, "original"), path(&repo, "alias")).unwrap();
    assert_eq!(
        captured(&repo).unwrap_err(),
        ReaderError::Layout(LayoutError::Unavailable)
    );
    fs::remove_file(path(&repo, "alias")).unwrap();
    let reader = repo.open().unwrap();
    let dir = reader.layout.worktree();
    let old = dir.work_stat(OsStr::new("original")).unwrap();
    fs::remove_file(path(&repo, "original")).unwrap();
    symlink("../outside", path(&repo, "original")).unwrap();
    assert_eq!(
        dir.work_file(OsStr::new("original"), &old, 1024)
            .unwrap_err(),
        LayoutError::Unavailable
    );
    fs::File::create(path(&repo, "large"))
        .unwrap()
        .set_len((OBJECT_LIMIT + 1) as u64)
        .unwrap();
    assert_eq!(captured(&repo).unwrap_err(), ReaderError::LimitExceeded);
    assert_eq!(
        dir.work_stat(OsStr::new("a/b")).unwrap_err(),
        LayoutError::InvalidPath
    );
}

#[test]
fn cancellation_deadline_and_shared_capture_bounds() {
    let repo = Repo::new();
    put(&repo, "a", b"abc");
    put(&repo, "b", b"abc");
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(true);
    assert_eq!(
        reader.capture_work(&cancelled).unwrap_err(),
        ReaderError::Cancelled
    );
    cancelled.store(false, Ordering::Relaxed);
    let mut budget = ReadBudget::comparison();
    budget.deadline = Some(Instant::now());
    assert_eq!(
        capture(
            &reader,
            &[],
            &cancelled,
            &mut budget,
            &mut tree::TreeBudget::new()
        )
        .unwrap_err(),
        ReaderError::DeadlineExceeded
    );
    for (count, path_bytes, content_bytes) in [(2, 99, 99), (99, 2, 99), (99, 99, 5)] {
        let mut entries = tree::TreeBudget::new();
        entries.entries = count;
        entries.path_bytes = path_bytes;
        entries.content_bytes = content_bytes;
        assert_eq!(
            capture(
                &reader,
                &[],
                &cancelled,
                &mut ReadBudget::comparison(),
                &mut entries
            )
            .unwrap_err(),
            ReaderError::LimitExceeded
        );
    }
}

#[test]
fn linked_worktree_uses_local_index_and_common_excludes() {
    use crate::repository::{RepositoryGrants, tests::Fixture};
    let repo = Repo::new();
    let missing = ObjectId::from_hex(b"5555555555555555555555555555555555555555").unwrap();
    let root = Fixture::new();
    let git = repo.git.join("worktrees/linked");
    fs::create_dir_all(&git).unwrap();
    fs::write(root.0.join(".git"), format!("gitdir: {}\n", git.display())).unwrap();
    fs::write(git.join("commondir"), b"../..\n").unwrap();
    fs::write(
        git.join("gitdir"),
        root.0.join(".git").as_os_str().as_encoded_bytes(),
    )
    .unwrap();
    fs::write(
        repo.git.join("index"),
        index(2, &[(0o100644, missing, b"common.log", 0, None)], b""),
    )
    .unwrap();
    fs::write(
        git.join("index"),
        index(2, &[(0o100644, missing, b"tracked.log", 0, None)], b""),
    )
    .unwrap();
    put(&repo, ".git/info/exclude", b"*.log\n");
    fs::write(root.0.join("common.log"), b"excluded").unwrap();
    fs::write(root.0.join("tracked.log"), b"included").unwrap();
    put(&repo, "private", b"other worktree");
    let reader = RepositoryReader::new(
        RepositoryLayout::authorize(RepositoryGrants {
            worktree: &root.0,
            git_dir: Some(&git),
            common_dir: Some(&repo.git),
        })
        .unwrap(),
    )
    .unwrap();
    let entries = reader.capture_work(&AtomicBool::new(false)).unwrap();
    assert_eq!(names(&entries), vec![b"tracked.log".as_slice()]);
}

#[test]
fn ignore_sources_are_bounded_and_symlink_rules_are_not_followed() {
    let repo = Repo::new();
    let outside = crate::repository::tests::Fixture::new();
    fs::write(outside.0.join("rules"), b"file\n").unwrap();
    symlink(outside.0.join("rules"), path(&repo, ".gitignore")).unwrap();
    put(&repo, "file", b"included");
    let entries = captured(&repo).unwrap();
    assert_eq!(names(&entries), vec![b".gitignore".as_slice(), b"file"]);
    assert_eq!(entries[0].kind(), CapturedEntryKind::Symlink);
    fs::remove_file(path(&repo, ".gitignore")).unwrap();
    put(&repo, ".GITIGNORE", b"file\n");
    assert_eq!(captured(&repo).unwrap_err(), ReaderError::UnsupportedIgnore);
    fs::remove_file(path(&repo, ".GITIGNORE")).unwrap();
    put(
        &repo,
        ".gitignore",
        &b"#\n".repeat(IGNORE_FILE_LIMIT / 2 + 1),
    );
    assert_eq!(captured(&repo).unwrap_err(), ReaderError::LimitExceeded);
    put(&repo, ".gitignore", &b"x\n".repeat(PATTERN_LIMIT + 1));
    assert_eq!(captured(&repo).unwrap_err(), ReaderError::LimitExceeded);
    put(&repo, ".gitignore", b"*a*b*c*d\n");
    put(&repo, &"z".repeat(200), b"fixture");
    assert_eq!(captured(&repo).unwrap_err(), ReaderError::LimitExceeded);
}

#[test]
fn directory_identity_is_verified_before_descent() {
    let repo = Repo::new();
    put(&repo, "sub/file", b"fixture");
    let reader = repo.open().unwrap();
    let root = reader.layout.worktree();
    let expected = root.work_stat(OsStr::new("sub")).unwrap();
    fs::rename(path(&repo, "sub"), path(&repo, "moved")).unwrap();
    symlink("moved", path(&repo, "sub")).unwrap();
    assert!(matches!(
        root.work_child(OsStr::new("sub"), &expected),
        Err(LayoutError::Unavailable)
    ));
}

#[test]
fn captures_tracked_type_changes_and_shared_comparison_budget() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"old");
    fs::write(
        repo.git.join("index"),
        index(
            2,
            &[
                (0o100644, blob, b"directory", 0, None),
                (0o100644, blob, b"file/nested", 0, None),
            ],
            b"",
        ),
    )
    .unwrap();
    put(&repo, "directory/new", b"new");
    symlink("target", path(&repo, "file")).unwrap();
    fs::set_permissions(
        path(&repo, "directory/new"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let reader = repo.open().unwrap();
    let cancel = AtomicBool::new(false);
    let result = reader
        .capture_work_comparison(b"INDEX", b"WORK", None, &cancel)
        .unwrap();
    assert_eq!(
        names(result.target()),
        vec![b"directory/new".as_slice(), b"file"]
    );
    assert_eq!(result.target()[0].kind(), CapturedEntryKind::Executable);
    assert_eq!(result.target()[1].kind(), CapturedEntryKind::Symlink);
    assert_eq!(result.target()[1].content(), Some(b"target".as_slice()));
    // 2 staged entries + root metadata + directory + 2 working leaves; 6 staged
    // bytes and 9 working bytes share a single content budget.
    let mut budget = tree::TreeBudget::new();
    budget.entries = 6;
    budget.content_bytes = 15;
    assert!(
        reader
            .capture_work_budgeted(
                b"INDEX",
                b"WORK",
                None,
                &cancel,
                ReadBudget::comparison(),
                budget
            )
            .is_ok()
    );
    let mut budget = tree::TreeBudget::new();
    budget.entries = 6;
    budget.content_bytes = 14;
    assert_eq!(
        reader
            .capture_work_budgeted(
                b"INDEX",
                b"WORK",
                None,
                &cancel,
                ReadBudget::comparison(),
                budget
            )
            .unwrap_err(),
        ReaderError::LimitExceeded
    );
    let mut budget = tree::TreeBudget::new();
    budget.entries = 5;
    budget.content_bytes = 15;
    assert_eq!(
        reader
            .capture_work_budgeted(
                b"INDEX",
                b"WORK",
                None,
                &cancel,
                ReadBudget::comparison(),
                budget
            )
            .unwrap_err(),
        ReaderError::LimitExceeded
    );
}

#[test]
fn worktree_config_requires_explicit_activation() {
    let repo = Repo::new();
    put(
        &repo,
        ".git/config.worktree",
        b"[core]\nignorecase=true\nfilemode=false\n",
    );
    put(&repo, ".gitignore", b"*.LOG\n");
    put(&repo, "hidden.log", b"excluded");
    assert_eq!(
        captured(&repo).unwrap_err(),
        ReaderError::UnsupportedWorktree
    );
    put(&repo,".git/config",b"[core]\nrepositoryformatversion=1\nbare=false\nignorecase=false\n[extensions]\nworktreeConfig=true\n");
    let entries = captured(&repo).unwrap();
    assert_eq!(names(&entries), vec![b".gitignore".as_slice()]);
}
