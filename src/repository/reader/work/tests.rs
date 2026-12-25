use super::super::{
    index::tests::index,
    tests::{Repo, commit, write_ref},
};
use super::*;
use crate::repository::CapturedContent;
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
    assert_eq!(entries[0].bytes(), Some(b"work".as_slice()));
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
    assert_eq!(entries[0].bytes(), Some(b"tracked".as_slice()));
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
    assert_eq!(entries[1].bytes(), Some(b"\0\xff".as_slice()));
    assert_eq!(entries[2].kind(), CapturedEntryKind::Symlink);
    assert_eq!(entries[2].bytes(), Some(b"../outside".as_slice()));
    assert_eq!(entries[3].kind(), CapturedEntryKind::Gitlink);
    assert_eq!(entries[3].id(), missing);
    assert!(entries[3].bytes().is_none());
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
        assert_eq!(forward.base()[0].bytes(), Some(b"index".as_slice()));
        put(&repo, "file", b"changed");
        assert_eq!(reverse.base()[0].bytes(), Some(b"work".as_slice()));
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

// SR-28, SR-39: a file marked with `git add -N` is tracked here, although its
// recorded ID says nothing about its content.
#[test]
fn marked_files_are_tracked_in_the_working_copy() {
    let repo = Repo::new();
    let unread = ObjectId::from_hex(b"5555555555555555555555555555555555555555").unwrap();
    let marked = |mode, path: &'static [u8]| (mode, unread, path, 0x4000, Some(0x2000));
    fs::write(
        repo.git.join("index"),
        index(
            3,
            &[
                marked(0o100644, b"a.log"),
                marked(0o100755, b"exe"),
                marked(0o100644, b"ignored/keep"),
                marked(0o100644, b"removed"),
            ],
            b"",
        ),
    )
    .unwrap();
    put(
        &repo,
        ".git/config",
        b"[core]\nrepositoryformatversion=0\nbare=false\nfilemode=false\n",
    );
    put(&repo, ".git/info/exclude", b"*.log\nignored/\n");
    put(&repo, "a.log", b"log");
    put(&repo, "exe", b"script");
    put(&repo, "ignored/keep", b"kept");
    put(&repo, "ignored/other", b"hidden");
    let entries = captured(&repo).unwrap();
    assert_eq!(
        names(&entries),
        [b"a.log".as_slice(), b"exe", b"ignored/keep"]
    );
    assert_eq!(entries[1].kind(), CapturedEntryKind::Executable);
    assert_eq!(entries[1].bytes(), Some(b"script".as_slice()));
}

// SR-28: the commit of a marked repository is not recorded, so its path counts
// as untracked.
#[test]
fn a_marked_repository_is_untracked() {
    let unread = ObjectId::from_hex(b"6666666666666666666666666666666666666666").unwrap();
    let repo = |path: &'static [u8]| {
        let repo = Repo::new();
        let entry = (0o160000, unread, path, 0x4000, Some(0x2000));
        fs::write(repo.git.join("index"), index(3, &[entry], b"")).unwrap();
        repo
    };
    let plain = repo(b"module");
    put(&plain, "module/file", b"content");
    assert_eq!(
        names(&captured(&plain).unwrap()),
        [b"module/file".as_slice()]
    );
    put(&plain, "module/.git", b"unread metadata");
    assert_eq!(captured(&plain).unwrap_err(), ReaderError::NestedRepository);
    put(&plain, ".gitignore", b"module/\n");
    assert_eq!(
        names(&captured(&plain).unwrap()),
        [b".gitignore".as_slice()]
    );
    // Nor does it make an ignored folder above it worth reading.
    let below = repo(b"vendor/module");
    put(&below, ".git/info/exclude", b"vendor/\n");
    put(&below, "vendor/.git", b"unread metadata");
    assert!(captured(&below).unwrap().is_empty());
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
    for extended in [0x4000, 0x6000] {
        let entry = (
            0o100644,
            missing,
            b"file".as_slice(),
            0x4000,
            Some(extended),
        );
        fs::write(repo.git.join("index"), index(3, &[entry], b"")).unwrap();
        assert_eq!(
            captured(&repo).unwrap_err(),
            ReaderError::UnsupportedWorktree
        );
    }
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
    assert_eq!(
        captured(&repo).unwrap()[0].content(),
        CapturedContent::NotCaptured
    );
    // A large file passes the same link and identity checks while it is hashed.
    let large = dir.work_stat(OsStr::new("large")).unwrap();
    let chunks = |stamp| dir.work_chunks(OsStr::new("large"), stamp, |_| Ok::<_, LayoutError>(()));
    assert_eq!(chunks(&large), Ok(()));
    assert_eq!(chunks(&old), Err(LayoutError::Unavailable));
    fs::hard_link(path(&repo, "large"), path(&repo, "large-alias")).unwrap();
    assert_eq!(
        captured(&repo).unwrap_err(),
        ReaderError::Layout(LayoutError::Unavailable)
    );
    assert_eq!(
        dir.work_stat(OsStr::new("a/b")).unwrap_err(),
        LayoutError::InvalidPath
    );
}

#[test]
fn cancellation_deadline_and_shared_capture_bounds() {
    let repo = Repo::new();
    put(&repo, "a", b"abc");
    put(&repo, "b", b"abd");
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
        capture_all(
            &reader,
            &[],
            &cancelled,
            &mut budget,
            &mut tree::TreeBudget::new()
        )
        .unwrap_err(),
        ReaderError::DeadlineExceeded
    );
    for (count, path_bytes, side_files) in [(2, 99, 99), (99, 2, 99), (99, 99, 1)] {
        let mut entries = tree::TreeBudget::new();
        entries.entries = count;
        entries.path_bytes = path_bytes;
        entries.side_files = side_files;
        assert_eq!(
            capture_all(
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
    assert_eq!(result.target()[1].bytes(), Some(b"target".as_slice()));
    // 2 staged entries + root metadata + directory + 2 working leaves; one staged
    // object of 3 bytes and 9 working bytes share a single content budget.
    let mut budget = tree::TreeBudget::new();
    budget.entries = 6;
    budget.content_bytes = 12;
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
    budget.content_bytes = 11;
    let limited = reader
        .capture_work_budgeted(
            b"INDEX",
            b"WORK",
            None,
            &cancel,
            ReadBudget::comparison(),
            budget,
        )
        .unwrap();
    // In path order only the larger link target no longer fits. The staged
    // object of the last path is already stored.
    assert_eq!(limited.target()[0].bytes(), Some(b"new".as_slice()));
    assert_eq!(limited.target()[1].content(), CapturedContent::NotCaptured);
    assert_eq!(limited.base()[1].bytes(), Some(b"old".as_slice()));
    let mut budget = tree::TreeBudget::new();
    budget.entries = 5;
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

// SR-29, SR-31, T-11: a file that is hashed in chunks counts against the file
// budget, and an edit while it is read is an error rather than a mixed identity.
#[test]
fn large_files_are_charged_and_verified_while_hashed() {
    let repo = Repo::new();
    let size = OBJECT_LIMIT + 1;
    let (one, two) = (vec![b'1'; size], vec![b'2'; size]);
    put(&repo, "one", &one);
    put(&repo, "two", &two);
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let capture = |files| {
        let mut budget = ReadBudget::comparison();
        budget.files = files;
        let mut entries = tree::TreeBudget::new();
        capture_all(&reader, &[], &cancelled, &mut budget, &mut entries)
            .map(|entries| (entries, budget.files))
    };
    // The configuration is read again before the walk.
    let used = 1 << 30;
    let used = used - capture(used).unwrap().1;
    assert!(used >= 2 * size && used < 2 * size + 1024);
    let (entries, left) = capture(used).unwrap();
    assert_eq!(left, 0);
    for (entry, bytes) in entries.iter().zip([&one, &two]) {
        let id = gix_object::compute_hash(HashKind::Sha1, Kind::Blob, bytes).unwrap();
        assert_eq!(entry.id(), id);
        assert_eq!(entry.content(), CapturedContent::NotCaptured);
    }
    assert_eq!(capture(used - 1).unwrap_err(), ReaderError::LimitExceeded);

    let dir = reader.layout.worktree();
    let stamp = dir.work_stat(OsStr::new("one")).unwrap();
    let mut chunks = 0;
    let result = dir.work_chunks(OsStr::new("one"), &stamp, |_| {
        chunks += 1;
        if chunks == 1 {
            // Same size, in a part that was already read.
            let file = fs::File::options().write(true).open(path(&repo, "one"));
            std::os::unix::fs::FileExt::write_all_at(&file.unwrap(), b"x", 0).unwrap();
        }
        Ok::<_, LayoutError>(())
    });
    assert!(chunks > 1);
    assert_eq!(result, Err(LayoutError::Unavailable));
}

/// The user's own ignore file, in a folder that is not authorized otherwise.
struct Personal(crate::repository::tests::Fixture);

impl Personal {
    fn new(rules: &[u8]) -> Self {
        let personal = Self(crate::repository::tests::Fixture::new());
        personal.write(rules);
        personal
    }
    fn file(&self) -> std::path::PathBuf {
        self.0.0.join("ignore")
    }
    fn write(&self, rules: &[u8]) {
        fs::write(self.file(), rules).unwrap();
    }
    fn open(&self, repo: &Repo) -> RepositoryReader {
        repo.open().unwrap().allow_personal_ignore(self.file())
    }
    fn captured(&self, repo: &Repo) -> Result<Vec<Vec<u8>>, ReaderError> {
        let entries = self.open(repo).capture_work(&AtomicBool::new(false))?;
        Ok(entries.iter().map(|entry| entry.path().to_vec()).collect())
    }
}

/// Run a capture, and call `act` at each race point of the personal file.
fn at_personal_file<T>(
    personal: &Personal,
    mut act: impl FnMut(usize) + 'static,
    run: impl FnOnce() -> T,
) -> (T, usize) {
    let (file, count) = (personal.file(), std::rc::Rc::new(std::cell::Cell::new(0)));
    let reached = std::rc::Rc::clone(&count);
    let result = crate::repository::unix::race::with_race_points(
        move |_, name| {
            if name == file {
                act(reached.get());
                reached.set(reached.get() + 1);
            }
        },
        run,
    );
    (result, count.get())
}

// SR-39: every rule inside the repository comes later, so it wins.
#[test]
fn the_personal_ignore_file_has_the_lowest_precedence() {
    let repo = Repo::new();
    put(&repo, ".git/info/exclude", b"!by-exclude\nexcluded\n");
    put(&repo, ".gitignore", b"!by-root\n.gitignore\n");
    put(&repo, "sub/.gitignore", b"!by-sub\n.gitignore\n");
    for name in [
        "by-exclude",
        "by-root",
        "sub/by-sub",
        "excluded",
        "hidden",
        "sub/hidden",
    ] {
        put(&repo, name, b"fixture");
    }
    let personal = Personal::new(b"by-*\nhidden\n!excluded\n!.gitignore\n");
    let expected = [b"by-exclude".as_slice(), b"by-root", b"sub/by-sub"];
    assert_eq!(personal.captured(&repo).unwrap(), expected);
    // The path of a rule starts at the top of the worktree.
    personal.write(b"/hidden\n");
    assert!(
        personal
            .captured(&repo)
            .unwrap()
            .contains(&b"sub/hidden".to_vec())
    );
}

// SR-38: only a comparison with `WORK` opens it, and again on each refresh.
#[test]
fn the_personal_ignore_file_is_read_only_for_the_working_copy() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"index");
    let mut body = b"100644 file\0".to_vec();
    body.extend_from_slice(blob.as_slice());
    let tree = repo.write_object(Kind::Tree, &body);
    let tip = commit(&repo, tree, &[], "fixture", 1);
    write_ref(&repo, "HEAD", tip.to_string().as_bytes());
    fs::write(repo.git.join("index"), index(2, &[], b"")).unwrap();
    put(&repo, "one", b"fixture");
    put(&repo, "two", b"fixture");
    let personal = Personal::new(b"one\n");
    let cancelled = AtomicBool::new(false);
    let direct = Some(ComparisonMode::Direct);
    for (base, target, mode, used) in [
        ("HEAD", "HEAD", None, false),
        ("HEAD", "HEAD", direct, false),
        ("HEAD", "INDEX", None, false),
        ("INDEX", "HEAD", None, false),
        ("HEAD", "WORK", None, true),
        ("WORK", "INDEX", None, true),
    ] {
        let reader = personal.open(&repo);
        let capture =
            || SnapshotOwner::new(reader, base.as_bytes(), target.as_bytes(), mode, &cancelled);
        let (owner, points) = at_personal_file(&personal, |_| (), capture);
        let mut owner = owner.unwrap();
        assert_eq!(points > 0, used, "{base} {target}");
        if [base, target] == ["HEAD", "HEAD"] {
            continue;
        }
        let refresh = || owner.refresh(1, &cancelled).unwrap();
        assert_eq!(at_personal_file(&personal, |_| (), refresh).1 > 0, used);
    }

    let mut owner =
        SnapshotOwner::new(personal.open(&repo), b"INDEX", b"WORK", None, &cancelled).unwrap();
    assert_eq!(names(owner.current().target()), [b"two"]);
    personal.write(b"two\n");
    owner.refresh(1, &cancelled).unwrap();
    assert_eq!(names(owner.current().target()), [b"one"]);
    // A failed refresh keeps the previous generation.
    personal.write(b"two\0\n");
    assert_eq!(
        owner.refresh(2, &cancelled).unwrap_err(),
        SnapshotError::Read(ReaderError::PersonalIgnore)
    );
    assert_eq!(names(owner.current().target()), [b"one"]);
}

// SR-31, SR-39: its rules use up the limits of the repository's rules.
#[test]
fn the_personal_ignore_file_shares_the_limits_of_ignore_rules() {
    let repo = Repo::new();
    put(&repo, "file", b"fixture");
    let error = Err(ReaderError::PersonalIgnore);
    let full = b"#\n".repeat(IGNORE_FILE_LIMIT / 2);
    let personal = Personal::new(&full);
    assert_eq!(personal.captured(&repo), Ok(vec![b"file".to_vec()]));
    for unusable in [
        [full.as_slice(), b"\n"].concat(),
        b"x\n".repeat(PATTERN_LIMIT + 1),
        [b"x".repeat(1025), b"\n".to_vec()].concat(),
        b"*a*b*c*d*e\n".to_vec(),
        b"x\0\n".to_vec(),
    ] {
        personal.write(&unusable);
        assert_eq!(personal.captured(&repo), error);
    }
    personal.write(&b"x\n".repeat(PATTERN_LIMIT));
    assert!(personal.captured(&repo).is_ok());
    put(&repo, ".git/info/exclude", b"y\n");
    assert_eq!(personal.captured(&repo), Err(ReaderError::LimitExceeded));
    fs::remove_file(path(&repo, ".git/info/exclude")).unwrap();
    // One rule that is too expensive for a long name.
    personal.write(b"*a*b*c*d\n");
    put(&repo, &"z".repeat(200), b"fixture");
    assert_eq!(personal.captured(&repo), error);

    // It also counts against the bytes that one operation reads.
    let repo = Repo::new();
    let used = |rules: &[u8]| {
        personal.write(rules);
        let mut budget = ReadBudget::comparison();
        let before = budget.files;
        let mut entries = tree::TreeBudget::new();
        let reader = personal.open(&repo);
        capture_all(
            &reader,
            &[],
            &AtomicBool::new(false),
            &mut budget,
            &mut entries,
        )
        .unwrap();
        before - budget.files
    };
    assert_eq!(used(b"12345\n") - used(b""), 6);
}

// SR-29, SR-39, T-07: at every point of the read, a change is an error. A pipe
// put in its place does not block.
#[test]
fn a_personal_ignore_file_that_changes_is_an_error() {
    let repo = Repo::new();
    put(&repo, "file", b"fixture");
    let personal = Personal::new(b"file\n");
    let capture = |act: Box<dyn Fn()>, point| {
        let (result, points) = at_personal_file(
            &personal,
            move |number| {
                if number == point {
                    act()
                }
            },
            || personal.captured(&repo),
        );
        assert!(points > point);
        result
    };
    let (_, points) = at_personal_file(&personal, |_| (), || personal.captured(&repo));
    assert!(points >= 2);
    for point in 0..points {
        for change in ["edit", "grow", "replace", "remove", "pipe"] {
            personal.write(b"file\n");
            let (file, new) = (personal.file(), personal.0.0.join("new"));
            let act = move || match change {
                "edit" => fs::write(&file, b"fil?\n").unwrap(),
                "grow" => fs::write(&file, b"file\nmore\n").unwrap(),
                "remove" => fs::remove_file(&file).unwrap(),
                "replace" => {
                    fs::write(&new, b"file\n").unwrap();
                    fs::rename(&new, &file).unwrap();
                }
                _ => {
                    let made = std::process::Command::new("mkfifo").arg(&new).status();
                    assert!(made.unwrap().success());
                    fs::rename(&new, &file).unwrap();
                }
            };
            let (result, in_time) =
                crate::repository::tests::containment::bounded(vec![personal.file()], || {
                    capture(Box::new(act), point)
                });
            assert!(in_time, "blocked: {change} at {point}");
            assert_eq!(
                result,
                Err(ReaderError::PersonalIgnore),
                "{change} at {point}"
            );
            fs::remove_file(personal.file()).ok();
        }
    }
    // Missing before it is looked up is not a change.
    assert_eq!(personal.captured(&repo), Ok(vec![b"file".to_vec()]));
}

// SR-26, SR-32: it is never downloaded, and its error does not hide the others.
#[test]
fn an_online_only_personal_file_and_a_cancelled_read() {
    let repo = Repo::new();
    let personal = Personal::new(b"file\n");
    #[cfg(target_vendor = "apple")]
    {
        use std::os::unix::fs::MetadataExt;
        let inode = fs::metadata(personal.file()).unwrap().ino();
        let captured = || personal.captured(&repo);
        let result = crate::repository::unix::race::with_online_only(inode, captured);
        assert_eq!(result, Err(ReaderError::PersonalIgnore));
    }
    let reader = personal.open(&repo);
    let cancelled = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&cancelled);
    let (result, points) = at_personal_file(
        &personal,
        move |_| flag.store(true, Ordering::Relaxed),
        || reader.capture_work(&cancelled),
    );
    assert!(points > 0);
    assert_eq!(result.unwrap_err(), ReaderError::Cancelled);
    // A relative path is not a grant, even if a file exists there.
    let reader = repo
        .open()
        .unwrap()
        .allow_personal_ignore("Cargo.toml".into());
    let result = reader.capture_work(&AtomicBool::new(false));
    assert_eq!(result.unwrap_err(), ReaderError::PersonalIgnore);
}
