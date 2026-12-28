use super::*;
use crate::repository::{RepositoryGrants, tests::Fixture};
use gix_zlib::{Compression, stream::deflate};
use std::{fs, io::Write, os::unix::fs::symlink, path::PathBuf};

const CONFIG: &[u8] = b"[core]\nrepositoryformatversion = 0\nbare = false\n";

pub(crate) struct Repo {
    root: Fixture,
    pub(crate) git: PathBuf,
}
impl Repo {
    pub(crate) fn new() -> Self {
        let root = Fixture::new();
        let git = root.0.join(".git");
        fs::create_dir_all(git.join("objects")).unwrap();
        fs::write(git.join("config"), CONFIG).unwrap();
        Self { root, git }
    }
    pub(crate) fn open(&self) -> Result<RepositoryReader, ReaderError> {
        let layout = RepositoryLayout::authorize(RepositoryGrants {
            worktree: &self.root.0,
            git_dir: None,
            common_dir: None,
        })
        .unwrap();
        RepositoryReader::new(layout)
    }
    pub(crate) fn loose_path(&self, id: ObjectId) -> PathBuf {
        let id = id.to_string();
        self.git.join("objects").join(&id[..2]).join(&id[2..])
    }
    fn write_compressed(&self, id: ObjectId, compressed: &[u8]) -> PathBuf {
        let path = self.loose_path(id);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, compressed).unwrap();
        path
    }
    pub(crate) fn write_object(&self, kind: Kind, body: &[u8]) -> ObjectId {
        let id = gix_object::compute_hash(HashKind::Sha1, kind, body).unwrap();
        let mut bytes = gix_object::encode::loose_header(kind, body.len() as u64).to_vec();
        bytes.extend_from_slice(body);
        self.write_compressed(id, &compress(&bytes));
        id
    }
}
fn compress(data: &[u8]) -> Vec<u8> {
    let mut writer = deflate::Write::new(Vec::new(), Compression::default());
    writer.write_all(data).unwrap();
    writer.flush().unwrap();
    writer.into_inner()
}
fn expect_open_error(repo: &Repo, expected: ReaderError) {
    match repo.open() {
        Ok(_) => panic!("repository unexpectedly accepted"),
        Err(error) => assert_eq!(error, expected),
    }
}
fn read(reader: &RepositoryReader, id: ObjectId) -> Result<LooseObject, ReaderError> {
    reader.read_loose_object(id, &AtomicBool::new(false))
}

// SR-25, SR-26, SR-38: config values are data, never execution or external includes.
#[test]
fn ordinary_repository_metadata_is_accepted() {
    let repo = Repo::new();
    assert!(repo.open().is_ok());
    fs::write(repo.git.join("config"), b"[core]\nrepositoryformatversion=1\nbare=no\n[extensions]\nobjectformat=sha1\nworktreeconfig=true\n[filter \"demo\"]\nclean=ignored-fixture-text\n[diff \"demo\"]\ntextconv=ignored-fixture-text\n").unwrap();
    fs::write(
        repo.git.join("config.worktree"),
        b"[core]\nfilemode=false\n",
    )
    .unwrap();
    assert!(repo.open().is_ok());
}

#[test]
fn config_includes_redirections_and_unsupported_formats_are_rejected() {
    let repo = Repo::new();
    for input in [
        b"[InClUdE]\npath=unused-fixture-path\n".as_slice(),
        b"[includeIf \"gitdir:unused-fixture-path\"]\npath=unused-fixture-path\n",
        b"[core]\nworktree=unused-fixture-path\n",
        b"[core]\nbare=true\n",
        b"[core]\nbare\n",
        b"[core]\nrepositoryformatversion=2\n",
        b"[core]\nrepositoryformatversion=1\n[extensions]\nobjectformat=sha256\n",
        b"[extensions]\nunknown=true\n",
    ] {
        fs::write(repo.git.join("config"), input).unwrap();
        expect_open_error(&repo, ReaderError::UnsupportedMetadata);
    }
    for input in [
        b"[core]\nbare=invalid\n".as_slice(),
        b"[core]\nbare=false\nBARE=false\n",
        b"[core]\nrepositoryformatversion=0\n[CORE]\nRepositoryFormatVersion=1\n",
        b"[core\n",
    ] {
        fs::write(repo.git.join("config"), input).unwrap();
        expect_open_error(&repo, ReaderError::InvalidConfig);
    }
}

// Gitoxide reads more than it did. These forms were refused before and stay so.
#[test]
fn config_forms_that_were_refused_stay_refused() {
    let repo = Repo::new();
    for input in [
        b"[core]\nbare=0x0\n".as_slice(),
        b"[core]\nbare=0b0\n",
        b"[core]\nbare=0k\n",
        b"[core]\nbare=false\n\x0c\n",
        b"[core]\nbare=false\nkey=\x0b\x0c\n\x0c\n",
        b"[core]\nbare=\rfalse\n",
        b"[core]\nbare=false\nkey=\r\n\r",
    ] {
        fs::write(repo.git.join("config"), input).unwrap();
        expect_open_error(&repo, ReaderError::InvalidConfig);
    }
    fs::write(repo.git.join("config"), b"[core]\r\nbare=0\r\n").unwrap();
    assert!(repo.open().is_ok());
}

#[test]
fn worktree_specific_config_is_validated_through_explicit_grants() {
    let fixture = Fixture::new();
    let worktree = fixture.0.join("linked-tree");
    let common = fixture.0.join("main-tree/.git");
    let git = common.join("worktrees/linked");
    fs::create_dir_all(&worktree).unwrap();
    fs::create_dir_all(&git).unwrap();
    fs::create_dir_all(common.join("objects")).unwrap();
    fs::write(
        worktree.join(".git"),
        format!("gitdir: {}\n", git.display()),
    )
    .unwrap();
    fs::write(git.join("commondir"), b"../..\n").unwrap();
    fs::write(
        git.join("gitdir"),
        worktree.join(".git").as_os_str().as_encoded_bytes(),
    )
    .unwrap();
    fs::write(common.join("config"), CONFIG).unwrap();
    let open = || {
        RepositoryReader::new(
            RepositoryLayout::authorize(RepositoryGrants {
                worktree: &worktree,
                git_dir: Some(&git),
                common_dir: Some(&common),
            })
            .unwrap(),
        )
    };
    fs::write(git.join("config.worktree"), b"[core]\nfilemode=false\n").unwrap();
    let reader = open().unwrap();
    let body = b"linked shared object";
    let id = gix_object::compute_hash(HashKind::Sha1, Kind::Blob, body).unwrap();
    let hex = id.to_string();
    let path = common.join("objects").join(&hex[..2]).join(&hex[2..]);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut bytes = gix_object::encode::loose_header(Kind::Blob, body.len() as u64).to_vec();
    bytes.extend_from_slice(body);
    fs::write(path, compress(&bytes)).unwrap();
    assert_eq!(read(&reader, id).unwrap().data(), body);
    fs::write(
        git.join("config.worktree"),
        b"[core]\nrepositoryformatversion=1\n",
    )
    .unwrap();
    assert!(matches!(open(), Err(ReaderError::UnsupportedMetadata)));
    fs::write(
        git.join("config.worktree"),
        b"[include]\npath=unused-fixture-path\n",
    )
    .unwrap();
    assert!(matches!(open(), Err(ReaderError::UnsupportedMetadata)));
}

// SR-29, SR-38: optional absence differs from unsafe paths, no alternate or replacement is followed.
#[test]
fn alternate_and_replacement_metadata_is_rejected() {
    let repo = Repo::new();
    fs::create_dir(repo.git.join("objects/info")).unwrap();
    for name in ["alternates", "http-alternates"] {
        let path = repo.git.join("objects/info").join(name);
        fs::write(&path, b"unused-fixture-path\n").unwrap();
        expect_open_error(&repo, ReaderError::UnsupportedMetadata);
        fs::remove_file(&path).unwrap();
        symlink(repo.git.join("missing"), &path).unwrap();
        expect_open_error(&repo, ReaderError::UnsupportedMetadata);
        fs::remove_file(path).unwrap();
    }
    fs::create_dir_all(repo.git.join("refs/replace")).unwrap();
    expect_open_error(&repo, ReaderError::UnsupportedMetadata);
    fs::remove_dir(repo.git.join("refs/replace")).unwrap();
    symlink(repo.git.join("missing"), repo.git.join("refs/replace")).unwrap();
    expect_open_error(&repo, ReaderError::UnsupportedMetadata);
    fs::remove_file(repo.git.join("refs/replace")).unwrap();
    fs::write(
        repo.git.join("packed-refs"),
        format!("{} refs/heads/test\n", "1".repeat(40)),
    )
    .unwrap();
    assert!(repo.open().is_ok());
    fs::write(
        repo.git.join("packed-refs"),
        format!("{} refs/replace/{}\n", "1".repeat(40), "2".repeat(40)),
    )
    .unwrap();
    expect_open_error(&repo, ReaderError::UnsupportedMetadata);
    fs::write(repo.git.join("packed-refs"), b"malformed\n").unwrap();
    expect_open_error(&repo, ReaderError::InvalidPackedRefs);
    fs::remove_file(repo.git.join("packed-refs")).unwrap();
    symlink(repo.git.join("missing"), repo.git.join("packed-refs")).unwrap();
    expect_open_error(&repo, ReaderError::Layout(LayoutError::Unavailable));
    fs::remove_file(repo.git.join("packed-refs")).unwrap();
    symlink(repo.git.join("missing"), repo.git.join("config.worktree")).unwrap();
    expect_open_error(&repo, ReaderError::Layout(LayoutError::Unavailable));
    fs::remove_file(repo.git.join("config.worktree")).unwrap();
    fs::remove_dir(repo.git.join("objects/info")).unwrap();
    symlink(repo.git.join("missing"), repo.git.join("objects/info")).unwrap();
    expect_open_error(&repo, ReaderError::Layout(LayoutError::Unavailable));
}

// SR-31: bound config and packed refs before parsing.
#[test]
fn metadata_size_limits_are_enforced() {
    let repo = Repo::new();
    fs::write(repo.git.join("config"), vec![b' '; CONFIG_LIMIT + 1]).unwrap();
    expect_open_error(&repo, ReaderError::LimitExceeded);
    fs::write(repo.git.join("config"), CONFIG).unwrap();
    fs::write(
        repo.git.join("packed-refs"),
        vec![b' '; PACKED_REFS_LIMIT + 1],
    )
    .unwrap();
    expect_open_error(&repo, ReaderError::LimitExceeded);
}

// SR-28, T-14: raw data, including symlink blob and gitlink metadata, remains data.
#[test]
fn loose_blob_tree_commit_and_tag_are_verified_as_bytes() {
    let repo = Repo::new();
    let binary = b"a\0\xffb";
    let link = b"synthetic-target";
    let binary_id = repo.write_object(Kind::Blob, binary);
    let link_id = repo.write_object(Kind::Blob, link);
    let mut tree = b"100644 binary\0".to_vec();
    tree.extend_from_slice(binary_id.as_bytes());
    tree.extend_from_slice(b"120000 link\0");
    tree.extend_from_slice(link_id.as_bytes());
    tree.extend_from_slice(b"160000 module\0");
    tree.extend_from_slice(&[1; 20]);
    let tree_id = repo.write_object(Kind::Tree, &tree);
    let commit = format!(
        "tree {tree_id}\nauthor Fixture <fixture@example.invalid> 0 +0000\ncommitter Fixture <fixture@example.invalid> 0 +0000\n\nsynthetic commit\n"
    );
    let commit_id = repo.write_object(Kind::Commit, commit.as_bytes());
    let tag = format!(
        "object {commit_id}\ntype commit\ntag demo\ntagger Fixture <fixture@example.invalid> 0 +0000\n\nsynthetic tag\n"
    );
    let tag_id = repo.write_object(Kind::Tag, tag.as_bytes());
    let reader = repo.open().unwrap();
    for (id, kind, bytes) in [
        (binary_id, Kind::Blob, binary.as_slice()),
        (link_id, Kind::Blob, link.as_slice()),
        (tree_id, Kind::Tree, &tree),
        (commit_id, Kind::Commit, commit.as_bytes()),
        (tag_id, Kind::Tag, tag.as_bytes()),
    ] {
        let object = read(&reader, id).unwrap();
        assert_eq!(object.id(), id);
        assert_eq!(object.kind(), kind);
        assert_eq!(object.data(), bytes);
    }
}

#[test]
fn missing_mismatched_malformed_and_trailing_objects_fail_closed() {
    let repo = Repo::new();
    let id = gix_object::compute_hash(HashKind::Sha1, Kind::Blob, b"ok").unwrap();
    let reader = repo.open().unwrap();
    assert_eq!(
        read(&reader, id).unwrap_err(),
        ReaderError::MissingOrPackedObject
    );
    for data in [
        b"blob 02\0ok".as_slice(),
        b"blob 3\0ok",
        b"blob 1\0ok",
        b"blob 2\0no",
        b"unrecognised 2\0ok",
        b"blob 2ok",
    ] {
        repo.write_compressed(id, &compress(data));
        assert_eq!(read(&reader, id).unwrap_err(), ReaderError::InvalidObject);
    }
    let malformed_tree = repo.write_object(Kind::Tree, b"malformed tree");
    assert_eq!(
        read(&reader, malformed_tree).unwrap_err(),
        ReaderError::InvalidObject
    );
    let mut trailing = compress(b"blob 2\0ok");
    trailing.push(0);
    repo.write_compressed(id, &trailing);
    assert_eq!(read(&reader, id).unwrap_err(), ReaderError::InvalidObject);
    let mut truncated = compress(b"blob 2\0ok");
    truncated.pop();
    repo.write_compressed(id, &truncated);
    assert_eq!(read(&reader, id).unwrap_err(), ReaderError::InvalidObject);
    repo.write_compressed(id, b"not zlib");
    assert_eq!(read(&reader, id).unwrap_err(), ReaderError::InvalidObject);
}

#[test]
fn compressed_and_decoded_size_limits_and_cancellation() {
    let repo = Repo::new();
    let reader = repo.open().unwrap();
    let id = repo.write_object(Kind::Blob, &vec![0; OBJECT_LIMIT]);
    assert_eq!(read(&reader, id).unwrap().data().len(), OBJECT_LIMIT);
    let huge = repo.write_object(Kind::Blob, &vec![0; OBJECT_LIMIT + 1]);
    assert_eq!(
        read(&reader, huge).unwrap_err(),
        ReaderError::ObjectTooLarge
    );
    repo.write_compressed(id, &vec![0; OBJECT_LIMIT + 1]);
    assert_eq!(read(&reader, id).unwrap_err(), ReaderError::InvalidObject);
    assert_eq!(
        reader
            .read_loose_object(id, &AtomicBool::new(true))
            .unwrap_err(),
        ReaderError::Cancelled
    );
    assert_eq!(
        inflate(&compress(b"blob 2\0ok"), &AtomicBool::new(true)),
        Err(ReaderError::Cancelled)
    );
}

// SR-29: anchor the object store and reject links in descendant paths.
#[test]
fn anchored_object_store_does_not_follow_replacement() {
    let repo = Repo::new();
    let id = repo.write_object(Kind::Blob, b"original");
    let reader = repo.open().unwrap();
    let moved = repo.git.join("objects-original");
    fs::rename(repo.git.join("objects"), &moved).unwrap();
    let alternate = repo.git.join("other-objects");
    fs::create_dir(&alternate).unwrap();
    symlink(&alternate, repo.git.join("objects")).unwrap();
    assert_eq!(read(&reader, id).unwrap().data(), b"original");
}

#[test]
fn unsafe_object_and_config_links_are_rejected() {
    let repo = Repo::new();
    let id = repo.write_object(Kind::Blob, b"fixture");
    let reader = repo.open().unwrap();
    let path = repo.loose_path(id);
    let saved = repo.git.join("saved");
    fs::rename(&path, &saved).unwrap();
    fs::hard_link(&saved, &path).unwrap();
    assert_eq!(read(&reader, id).unwrap().data(), b"fixture");
    fs::remove_file(&path).unwrap();
    symlink(&saved, &path).unwrap();
    assert_eq!(
        read(&reader, id).unwrap_err(),
        ReaderError::Layout(LayoutError::Unavailable)
    );
    fs::remove_file(&path).unwrap();
    let parent = path.parent().unwrap();
    fs::remove_dir(parent).unwrap();
    symlink(repo.git.join("missing"), parent).unwrap();
    assert_eq!(
        read(&reader, id).unwrap_err(),
        ReaderError::Layout(LayoutError::Unavailable)
    );
    fs::hard_link(repo.git.join("config"), repo.git.join("config-copy")).unwrap();
    expect_open_error(&repo, ReaderError::Layout(LayoutError::Unavailable));
}

#[test]
fn new_alternate_metadata_after_open_does_not_enable_object_access() {
    let repo = Repo::new();
    let id = repo.write_object(Kind::Blob, b"fixture");
    let reader = repo.open().unwrap();
    fs::create_dir(repo.git.join("objects/info")).unwrap();
    fs::write(
        repo.git.join("objects/info/alternates"),
        b"unused-fixture-path\n",
    )
    .unwrap();
    assert_eq!(
        read(&reader, id).unwrap_err(),
        ReaderError::UnsupportedMetadata
    );
}

#[test]
fn repository_data_is_not_in_debug_or_error_messages() {
    let repo = Repo::new();
    let id = repo.write_object(Kind::Blob, b"synthetic-private-object-marker");
    let reader = repo.open().unwrap();
    let object = read(&reader, id).unwrap();
    let debug = format!("{object:?}");
    assert!(!debug.contains("data:"));
    assert!(!debug.contains("synthetic-private-object-marker"));
    assert!(!debug.contains(&format!("{:?}", object.data())));
    fs::write(
        repo.git.join("config"),
        b"[include]\npath=synthetic-private-config-marker\n",
    )
    .unwrap();
    let error = read(&reader, id).unwrap_err();
    assert!(!format!("{error:?} {error}").contains("synthetic-private-config-marker"));
}

mod containment;
pub(crate) mod packed;

// M1-03, SR-25, SR-32: endpoints resolve from authorized ref and object bytes.
#[test]
fn resolves_diverging_commits_with_both_modes() {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let root = commit(&repo, tree, &[], "root", 10);
    let left = commit(&repo, tree, &[root], "left", 1);
    let right = commit(&repo, tree, &[root], "right", 2);
    write_ref(&repo, "refs/heads/main", left.to_string().as_bytes());
    write_ref(&repo, "refs/heads/topic", right.to_string().as_bytes());
    write_ref(&repo, "HEAD", b"ref: refs/heads/topic\n");
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let comparison = reader
        .resolve_comparison(b"main", b"HEAD", None, &cancelled)
        .unwrap();
    assert_eq!(comparison.requested_base.commit, left);
    assert_eq!(comparison.target.commit, right);
    assert_eq!(
        comparison.effective_base,
        CommittedEndpoint { commit: root, tree }
    );
    assert_eq!(comparison.mode, ComparisonMode::MergeBase);
    let direct = reader
        .resolve_comparison(b"main", b"HEAD", Some(ComparisonMode::Direct), &cancelled)
        .unwrap();
    assert_eq!(direct.effective_base.commit, left);
    write_ref(&repo, "refs/heads/topic", left.to_string().as_bytes());
    assert_eq!(comparison.target.commit, right);
}

pub(crate) fn commit(
    repo: &Repo,
    tree: ObjectId,
    parents: &[ObjectId],
    message: &str,
    time: u32,
) -> ObjectId {
    let mut body = format!("tree {tree}\n");
    for parent in parents {
        body.push_str(&format!("parent {parent}\n"));
    }
    body.push_str(&format!("author Fixture <fixture@example.invalid> {time} +0000\ncommitter Fixture <fixture@example.invalid> {time} +0000\n\n{message}\n"));
    repo.write_object(Kind::Commit, body.as_bytes())
}
pub(crate) fn write_ref(repo: &Repo, path: &str, body: &[u8]) {
    let path = repo.git.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

// M1-04: committed capture resolves both endpoints and reads their trees.
#[test]
fn captures_committed_comparison() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"fixture");
    let mut body = b"100644 file\0".to_vec();
    body.extend_from_slice(blob.as_slice());
    let tree = repo.write_object(Kind::Tree, &body);
    let base = commit(&repo, repo.write_object(Kind::Tree, b""), &[], "base", 1);
    let tip = commit(&repo, tree, &[base], "tip", 1);
    let (base, name) = (base.to_string(), tip.to_string());
    let captured = repo.open().unwrap().capture_committed_comparison(
        base.as_bytes(),
        name.as_bytes(),
        None,
        &AtomicBool::new(false),
    );
    let captured = captured.unwrap();
    assert!(captured.base().is_empty());
    assert_eq!(captured.target()[0].path(), b"file");
    assert_eq!(captured.target()[0].bytes(), Some(b"fixture".as_slice()));
}

// SR-31, SR-32, T-11: the shared comparison budget has one 30-second
// monotonic deadline. Cancellation takes precedence at the boundary.
#[test]
fn comparison_budget_has_shared_deadline_and_cancellation_precedence() {
    let start = Instant::now();
    let mut budget = ReadBudget::comparison();
    let deadline = budget.deadline.expect("comparison must have a deadline");
    assert!(deadline >= start + Duration::from_secs(30));
    assert!(deadline <= Instant::now() + Duration::from_secs(30));
    assert!(ReadBudget::unlimited().deadline.is_none());

    let cancelled = AtomicBool::new(false);
    budget.deadline = Some(Instant::now());
    assert_eq!(budget.check(&cancelled), Err(ReaderError::DeadlineExceeded));
    cancelled.store(true, Ordering::Relaxed);
    assert_eq!(budget.check(&cancelled), Err(ReaderError::Cancelled));
}

// The first reading starts the operation. Later readings can reach the exact
// deadline at a chosen checkpoint, independently of other test threads.
thread_local! {
    static CLOCK: std::cell::Cell<Option<(Instant, usize, usize)>> = const { std::cell::Cell::new(None) };
    static INTERRUPT: Interrupt = const { std::cell::RefCell::new(None) };
}
type Interrupt = std::cell::RefCell<Option<(usize, Box<dyn FnOnce()>)>>;

pub(super) fn clock_time() -> Option<Instant> {
    let (start, reads, expires_at) = CLOCK.get()?;
    CLOCK.set(Some((start, reads + 1, expires_at)));
    if let Some((_, act)) = INTERRUPT.with_borrow_mut(|next| next.take_if(|(at, _)| *at == reads)) {
        act();
    }
    Some(if reads < expires_at {
        start
    } else {
        start + Duration::from_secs(30)
    })
}

pub(crate) fn with_capture_clock<T>(expires_at: usize, run: impl FnOnce() -> T) -> (T, usize) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            CLOCK.set(None);
        }
    }
    assert!(CLOCK.get().is_none());
    CLOCK.set(Some((Instant::now(), 0, expires_at)));
    let _reset = Reset;
    let result = run();
    (result, CLOCK.get().unwrap().1)
}

/// Act at a chosen checkpoint of `run`, as another process or thread could.
pub(crate) fn with_interrupt<T>(
    at: usize,
    act: impl FnOnce() + 'static,
    run: impl FnOnce() -> T,
) -> T {
    INTERRUPT.set(Some((at, Box::new(act))));
    let (result, _) = with_capture_clock(usize::MAX, run);
    assert!(INTERRUPT.take().is_none(), "the checkpoint was not reached");
    result
}

// SR-31, SR-32, T-11: expiration must apply both during individual
// operations and at their final checkpoint. Count checks on the same fixture
// instead of depending on a particular implementation's number of reads.
fn assert_deadline<T>(mut read: impl FnMut() -> Result<T, ReaderError>) -> usize {
    let (result, checks) = with_capture_clock(usize::MAX, &mut read);
    assert!(result.is_ok());
    assert!(checks > 2);
    for expires_at in [1, checks / 2, checks - 1] {
        let (result, reads) = with_capture_clock(expires_at, &mut read);
        assert!(matches!(result, Err(ReaderError::DeadlineExceeded)));
        assert_eq!(reads, expires_at + 1);
    }
    checks
}

#[test]
fn deadlines_cover_resolution_capture_and_snapshot_creation() {
    let repo = Repo::new();
    let empty = repo.write_object(Kind::Tree, b"");
    let base = commit(&repo, empty, &[], "base", 1);
    let blob = repo.write_object(Kind::Blob, b"committed");
    let mut tree = b"100644 file\0".to_vec();
    tree.extend_from_slice(blob.as_slice());
    let tip = commit(
        &repo,
        repo.write_object(Kind::Tree, &tree),
        &[base],
        "tip",
        2,
    );
    write_ref(&repo, "refs/heads/main", base.to_string().as_bytes());
    write_ref(&repo, "HEAD", tip.to_string().as_bytes());
    let index = super::index::tests::index(2, &[(0o100644, blob, b"file", 0, None)], b"");
    fs::write(repo.git.join("index"), index).unwrap();
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let assert_publication = |checks, base: &[u8], target: &[u8], mode| {
        // Expire only after the underlying capture has returned. This check
        // must be made by the snapshot owner before publishing generation 1.
        let (result, reads) = with_capture_clock(checks, || {
            SnapshotOwner::new(repo.open().unwrap(), base, target, mode, &cancelled)
        });
        assert!(matches!(result, Err(ReaderError::DeadlineExceeded)));
        assert_eq!(reads, checks + 1);
    };
    for mode in [ComparisonMode::Direct, ComparisonMode::MergeBase] {
        assert_deadline(|| reader.resolve_comparison(b"main", b"HEAD", Some(mode), &cancelled));
        let checks = assert_deadline(|| {
            reader.capture_committed_comparison(b"main", b"HEAD", Some(mode), &cancelled)
        });
        assert_publication(checks, b"main", b"HEAD", Some(mode));
    }
    assert_deadline(|| reader.capture_index(&cancelled));
    for (base, target) in [
        (b"HEAD".as_slice(), b"INDEX".as_slice()),
        (b"INDEX", b"HEAD"),
    ] {
        let checks =
            assert_deadline(|| reader.capture_index_comparison(base, target, None, &cancelled));
        assert_publication(checks, base, target, None);
    }

    // Reader preparation and standalone object lookups use per-lookup limits.
    let (object, reads) =
        with_capture_clock(0, || repo.open().unwrap().read_object(blob, &cancelled));
    assert_eq!(object.unwrap().data(), b"committed");
    assert_eq!(reads, 0);
}

// ADR 0022, SR-31: a loose object declares its size in the first bytes, so an
// oversized one is neither read nor inflated. The kind is still known.
#[test]
fn oversized_loose_objects_are_recognised_from_their_header() {
    let repo = Repo::new();
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let large = repo.write_object(Kind::Blob, &vec![0; OBJECT_LIMIT + 1]);
    let config = CONFIG.len();
    let stored = fs::metadata(repo.loose_path(large)).unwrap().len() as usize;
    assert!(stored > LOOSE_PREFIX);
    let mut budget = ReadBudget::comparison();
    budget.files = config + LOOSE_PREFIX;
    budget.work = 0;
    assert!(matches!(
        reader.locate(large, OBJECT_LIMIT, &cancelled, &mut budget),
        Ok(Located::TooLarge {
            kind: Kind::Blob,
            ..
        })
    ));
    assert_eq!(budget.files, 0);
    let mut budget = ReadBudget::comparison();
    budget.files = config + LOOSE_PREFIX - 1;
    assert!(matches!(
        reader.locate(large, OBJECT_LIMIT, &cancelled, &mut budget),
        Err(ReaderError::LimitExceeded)
    ));
    // A lower limit has the same effect, exactly above it.
    let ten = repo.write_object(Kind::Blob, b"ten bytes.");
    for limit in [0, 9] {
        let mut budget = ReadBudget::comparison();
        budget.work = 0;
        assert!(matches!(
            reader.locate(ten, limit, &cancelled, &mut budget),
            Ok(Located::TooLarge {
                kind: Kind::Blob,
                size: 10
            })
        ));
    }
    assert!(matches!(
        reader.locate(ten, 10, &cancelled, &mut ReadBudget::comparison()),
        Ok(Located::Object(_))
    ));
    let tag = repo.write_object(Kind::Tag, &vec![b'x'; OBJECT_LIMIT + 1]);
    assert!(matches!(
        reader.locate(tag, OBJECT_LIMIT, &cancelled, &mut ReadBudget::comparison()),
        Ok(Located::TooLarge {
            kind: Kind::Tag,
            ..
        })
    ));

    // An object at the limit that does not compress is stored above it.
    let mut state = 1u64;
    let noise: Vec<u8> = (0..OBJECT_LIMIT)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 56) as u8
        })
        .collect();
    let id = repo.write_object(Kind::Blob, &noise);
    assert!(fs::metadata(repo.loose_path(id)).unwrap().len() as usize > OBJECT_LIMIT);
    assert_eq!(read(&reader, id).unwrap_err(), ReaderError::ObjectTooLarge);

    // Anything else that is stored above the limit is not an honest encoding.
    let mut padded = compress(b"blob 2\0ok");
    padded.resize(OBJECT_LIMIT + 1, 0);
    repo.write_compressed(id, &padded);
    assert_eq!(read(&reader, id).unwrap_err(), ReaderError::LimitExceeded);
    // Only a canonical header can make an object too large.
    repo.write_compressed(id, &compress(b"blob 04194305\0"));
    assert_eq!(read(&reader, id).unwrap_err(), ReaderError::InvalidObject);
    // A body longer than its declared size stops at that size, before it can
    // use up a budget and look like an exhausted operation.
    repo.write_compressed(id, &compress(&[b"blob 2\0", &[0; 1024][..]].concat()));
    let mut budget = ReadBudget::comparison();
    budget.work = 512;
    assert!(matches!(
        reader.locate(id, OBJECT_LIMIT, &cancelled, &mut budget),
        Err(ReaderError::InvalidObject)
    ));
    // An exhausted work budget is not an oversized object.
    let small = repo.write_object(Kind::Blob, b"small");
    let mut budget = ReadBudget::comparison();
    budget.work = 5;
    assert!(matches!(
        reader.locate(small, OBJECT_LIMIT, &cancelled, &mut budget),
        Err(ReaderError::LimitExceeded)
    ));
}
