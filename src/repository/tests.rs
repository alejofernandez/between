use super::*;
use std::{fs, path::PathBuf};

pub(super) mod containment;

pub(super) struct Fixture(pub(super) PathBuf);
impl Fixture {
    pub(super) fn new() -> Self {
        let mut random = [0; 16];
        getrandom::fill(&mut random).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "between-layout-{:032x}",
            u128::from_ne_bytes(random)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

// SR-27, SR-29, SR-30: a normal working directory authorizes only its local metadata.
#[test]
fn regular_worktree_layout_is_authorized() {
    let fixture = Fixture::new();
    let root = fixture.0.join("worktree");
    fs::create_dir_all(root.join(".git")).unwrap();
    assert!(
        RepositoryLayout::authorize(RepositoryGrants {
            worktree: &root,
            git_dir: None,
            common_dir: None
        })
        .is_ok()
    );
}

use std::os::unix::{
    ffi::{OsStrExt, OsStringExt},
    fs::symlink,
};

fn authorize(root: &Path) -> Result<RepositoryLayout, LayoutError> {
    RepositoryLayout::authorize(RepositoryGrants {
        worktree: root,
        git_dir: None,
        common_dir: None,
    })
}

fn assert_error(result: Result<RepositoryLayout, LayoutError>, expected: LayoutError) {
    match result {
        Err(actual) => assert_eq!(actual, expected),
        Ok(_) => panic!("layout unexpectedly authorized"),
    }
}

struct Linked {
    _fixture: Fixture,
    worktree: PathBuf,
    git_dir: PathBuf,
    common_dir: PathBuf,
}
impl Linked {
    fn new() -> Self {
        Self::with_id(std::ffi::OsStr::new("linked"))
    }
    fn with_id(id: &std::ffi::OsStr) -> Self {
        let fixture = Fixture::new();
        let worktree = fixture.0.join("linked-tree");
        let common_dir = fixture.0.join("main-tree/.git");
        let git_dir = common_dir.join("worktrees").join(id);
        fs::create_dir_all(&worktree).unwrap();
        fs::create_dir_all(&git_dir).unwrap();
        let mut gitfile = b"gitdir: ".to_vec();
        gitfile.extend_from_slice(git_dir.as_os_str().as_bytes());
        gitfile.push(b'\n');
        fs::write(worktree.join(".git"), gitfile).unwrap();
        fs::write(git_dir.join("commondir"), b"../..\n").unwrap();
        fs::write(
            git_dir.join("gitdir"),
            worktree.join(".git").as_os_str().as_bytes(),
        )
        .unwrap();
        Self {
            _fixture: fixture,
            worktree,
            git_dir,
            common_dir,
        }
    }
    fn authorize(
        &self,
        git_dir: Option<&Path>,
        common_dir: Option<&Path>,
    ) -> Result<RepositoryLayout, LayoutError> {
        RepositoryLayout::authorize(RepositoryGrants {
            worktree: &self.worktree,
            git_dir,
            common_dir,
        })
    }
    fn all(&self) -> Result<RepositoryLayout, LayoutError> {
        self.authorize(Some(&self.git_dir), Some(&self.common_dir))
    }
}

// SR-27, SR-29: pointers provide grant information, never authority.
#[test]
fn linked_worktree_requires_separate_matching_grants() {
    let linked = Linked::new();
    assert_error(
        linked.authorize(None, None),
        LayoutError::MissingGitGrant(linked.git_dir.clone()),
    );
    assert_error(
        linked.authorize(Some(&linked.git_dir), None),
        LayoutError::MissingCommonGrant(linked.common_dir.clone()),
    );
    assert_error(
        linked.authorize(Some(&linked.common_dir), Some(&linked.common_dir)),
        LayoutError::GrantMismatch,
    );
    assert_error(
        linked.authorize(Some(&linked.git_dir), Some(&linked.worktree)),
        LayoutError::GrantMismatch,
    );
    let layout = linked.all().unwrap();
    assert!(layout.is_linked());
    assert_eq!(layout.worktree().display_path(), linked.worktree);
    assert_eq!(layout.git_dir().display_path(), linked.git_dir);
    assert_eq!(layout.common_dir().display_path(), linked.common_dir);
    fs::write(linked.worktree.join("file"), b"worktree").unwrap();
    fs::write(linked.git_dir.join("HEAD"), b"head").unwrap();
    fs::write(linked.common_dir.join("config"), b"config").unwrap();
    assert_eq!(
        layout.worktree().read_file(Path::new("file"), 8).unwrap(),
        b"worktree"
    );
    assert_eq!(
        layout.git_dir().read_file(Path::new("HEAD"), 4).unwrap(),
        b"head"
    );
    assert_eq!(
        layout
            .common_dir()
            .read_file(Path::new("config"), 6)
            .unwrap(),
        b"config"
    );
}

#[test]
fn missing_grant_does_not_require_pointer_target_to_exist() {
    let fixture = Fixture::new();
    let missing = fixture.0.join("missing");
    fs::write(
        fixture.0.join(".git"),
        format!("gitdir: {}\n", missing.display()),
    )
    .unwrap();
    let error = authorize(&fixture.0).err().unwrap();
    assert_eq!(error.required_directory(), Some(missing.as_path()));
    assert_eq!(error, LayoutError::MissingGitGrant(missing));
    assert_eq!(
        format!("{error:?}"),
        "explicit Git directory grant required"
    );
}

#[test]
fn unsupported_regular_layouts_and_backlinks_fail_closed() {
    let fixture = Fixture::new();
    assert_error(authorize(&fixture.0), LayoutError::UnsupportedLayout);
    fs::create_dir(fixture.0.join(".git")).unwrap();
    fs::write(fixture.0.join(".git/commondir"), b"..\n").unwrap();
    assert_error(authorize(&fixture.0), LayoutError::UnsupportedLayout);
    let linked = Linked::new();
    fs::write(linked.git_dir.join("gitdir"), b"../sibling/.git\n").unwrap();
    assert_error(linked.all(), LayoutError::GrantMismatch);
    fs::remove_file(linked.git_dir.join("commondir")).unwrap();
    assert_error(linked.all(), LayoutError::UnsupportedLayout);
}

// SR-29, SR-31: parse bounded pointer files strictly, without lossy conversions.
#[test]
fn malformed_gitfiles_and_commondir_are_rejected() {
    let fixture = Fixture::new();
    let gitfile = fixture.0.join(".git");
    for input in [
        b"".as_slice(),
        b"gitdir:",
        b"gitdir: \n",
        b"gitdir: a\nb",
        b"gitdir: a\0b",
    ] {
        fs::write(&gitfile, input).unwrap();
        assert_error(authorize(&fixture.0), LayoutError::InvalidPointer);
    }
    let linked = Linked::new();
    for input in [b"".as_slice(), b"\n", b"../..\nextra", b"a\0b"] {
        fs::write(linked.git_dir.join("commondir"), input).unwrap();
        assert_error(linked.all(), LayoutError::InvalidPointer);
    }
}

#[test]
fn pointer_size_limit_has_an_exact_boundary() {
    let fixture = Fixture::new();
    let gitfile = fixture.0.join(".git");
    let mut pointer = b"gitdir: ".to_vec();
    pointer.resize(4096, b'x');
    fs::write(&gitfile, &pointer).unwrap();
    assert!(matches!(
        authorize(&fixture.0),
        Err(LayoutError::MissingGitGrant(_))
    ));
    pointer.push(b'x');
    fs::write(&gitfile, pointer).unwrap();
    assert_error(authorize(&fixture.0), LayoutError::LimitExceeded);
    let linked = Linked::new();
    fs::write(linked.git_dir.join("commondir"), vec![b'x'; 4097]).unwrap();
    assert_error(linked.all(), LayoutError::LimitExceeded);
}

#[test]
fn non_utf8_pointer_bytes_are_preserved_without_opening_target() {
    let fixture = Fixture::new();
    let name = std::ffi::OsString::from_vec(b"linked-\xff".to_vec());
    let pointed = fixture.0.join(name);
    let mut pointer = b"gitdir: ".to_vec();
    pointer.extend_from_slice(pointed.as_os_str().as_bytes());
    fs::write(fixture.0.join(".git"), pointer).unwrap();
    assert_error(authorize(&fixture.0), LayoutError::MissingGitGrant(pointed));
}

#[test]
fn linked_metadata_grants_cannot_follow_symlinked_paths() {
    let linked = Linked::new();
    let moved = linked._fixture.0.join("moved-metadata");
    fs::rename(&linked.git_dir, &moved).unwrap();
    symlink(&moved, &linked.git_dir).unwrap();
    // The target has a valid commondir pointer, but it must never be read.
    let error = linked.authorize(Some(&linked.git_dir), None).err().unwrap();
    assert_eq!(error, LayoutError::Unavailable);
    assert!(error.required_directory().is_none());

    let linked = Linked::new();
    let moved = linked._fixture.0.join("moved-common");
    fs::rename(&linked.common_dir, &moved).unwrap();
    symlink(&moved, &linked.common_dir).unwrap();
    assert_error(linked.all(), LayoutError::Unavailable);
}

// SR-27, SR-28, SR-29: metadata and worktree access stay in their granted roots.
#[test]
fn symlinked_metadata_and_descendants_are_rejected() {
    let fixture = Fixture::new();
    let root = fixture.0.join("root");
    let target = fixture.0.join("target");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&target).unwrap();
    symlink(&target, root.join(".git")).unwrap();
    assert_error(authorize(&root), LayoutError::UnsupportedLayout);
    fs::remove_file(root.join(".git")).unwrap();
    fs::create_dir(root.join(".git")).unwrap();
    let layout = authorize(&root).unwrap();
    fs::write(target.join("data"), b"outside").unwrap();
    symlink(target.join("data"), root.join("link")).unwrap();
    symlink(&target, root.join("directory-link")).unwrap();
    assert!(layout.worktree().read_file(Path::new("link"), 16).is_err());
    assert!(
        layout
            .worktree()
            .read_file(Path::new("directory-link/data"), 16)
            .is_err()
    );
    let linked = Linked::new();
    fs::remove_file(linked.git_dir.join("commondir")).unwrap();
    symlink(target.join("data"), linked.git_dir.join("commondir")).unwrap();
    assert_error(linked.all(), LayoutError::UnsupportedLayout);
}

#[test]
fn sibling_worktree_metadata_is_not_accessible() {
    let linked = Linked::new();
    fs::create_dir(linked.common_dir.join("worktrees/sibling")).unwrap();
    fs::write(linked.common_dir.join("worktrees/sibling/HEAD"), b"sibling").unwrap();
    let layout = linked.all().unwrap();
    assert_eq!(
        layout
            .common_dir()
            .read_file(Path::new("worktrees/sibling/HEAD"), 10),
        Err(LayoutError::InvalidPath)
    );
    assert_eq!(
        layout.git_dir().read_file(Path::new("../sibling/HEAD"), 10),
        Err(LayoutError::InvalidPath)
    );
    assert_eq!(
        layout.worktree().read_file(Path::new(".git"), 4096),
        Err(LayoutError::InvalidPath)
    );
    assert_eq!(
        layout
            .worktree()
            .read_file(&linked.git_dir.join("HEAD"), 10),
        Err(LayoutError::InvalidPath)
    );
}

#[test]
fn directory_replacement_does_not_redirect_anchored_reads() {
    let fixture = Fixture::new();
    let root = fixture.0.join("worktree");
    let replacement = fixture.0.join("replacement");
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::create_dir_all(replacement.join(".git")).unwrap();
    fs::write(root.join(".git/HEAD"), b"original").unwrap();
    fs::write(replacement.join(".git/HEAD"), b"replacement").unwrap();
    let layout = authorize(&root).unwrap();
    fs::rename(&root, fixture.0.join("moved")).unwrap();
    symlink(&replacement, &root).unwrap();
    assert_eq!(
        layout.git_dir().read_file(Path::new("HEAD"), 16).unwrap(),
        b"original"
    );
}

#[test]
fn authorized_reads_are_bounded_and_do_not_accept_nonregular_files() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.0.join(".git")).unwrap();
    fs::write(fixture.0.join("data"), b"four").unwrap();
    fs::create_dir(fixture.0.join("directory")).unwrap();
    let layout = authorize(&fixture.0).unwrap();
    assert_eq!(
        layout.worktree().read_file(Path::new("data"), 4).unwrap(),
        b"four"
    );
    assert_eq!(
        layout.worktree().read_file(Path::new("data"), 3),
        Err(LayoutError::LimitExceeded)
    );
    assert_eq!(
        layout.worktree().read_file(Path::new("directory"), 4096),
        Err(LayoutError::Unavailable)
    );
    assert!(!layout.is_linked());
    assert_eq!(
        layout.git_dir().display_path(),
        layout.common_dir().display_path()
    );
}

#[test]
fn ordinary_nested_metadata_names_remain_accessible() {
    let fixture = Fixture::new();
    let git = fixture.0.join(".git");
    fs::create_dir_all(git.join("refs/heads/worktrees")).unwrap();
    fs::create_dir_all(git.join("refs/heads/modules")).unwrap();
    fs::write(git.join("refs/heads/worktrees/topic"), b"first").unwrap();
    fs::write(git.join("refs/heads/modules/topic"), b"second").unwrap();
    let layout = authorize(&fixture.0).unwrap();
    assert_eq!(
        layout
            .git_dir()
            .read_file(Path::new("refs/heads/worktrees/topic"), 8)
            .unwrap(),
        b"first"
    );
    assert_eq!(
        layout
            .common_dir()
            .read_file(Path::new("refs/heads/modules/topic"), 8)
            .unwrap(),
        b"second"
    );
}

// SR-29, SR-30, T-14: a decision based on the first bytes of a file holds only
// while the open file and its name are still the ones that were checked.
#[test]
fn opened_files_detect_changes_and_replacement() {
    let fixture = Fixture::new();
    let root = fixture.0.join("worktree");
    fs::create_dir_all(root.join(".git")).unwrap();
    let layout = authorize(&root).unwrap();
    let path = root.join("file");
    let open = || {
        fs::write(&path, b"content").unwrap();
        let file = layout.worktree().open_optional_file(Path::new("file"));
        file.unwrap().unwrap()
    };
    let file = open();
    assert_eq!(file.prefix(4).unwrap(), b"cont");
    assert_eq!(file.prefix(99).unwrap(), b"content");
    assert_eq!(file.verify(), Ok(()));
    assert_eq!(file.read(7).unwrap(), b"content");

    let file = open();
    fs::write(&path, b"changed content").unwrap();
    assert_eq!(file.verify(), Err(LayoutError::Unavailable));
    let file = open();
    fs::write(root.join("other"), b"content").unwrap();
    fs::rename(root.join("other"), &path).unwrap();
    assert_eq!(file.verify(), Err(LayoutError::Unavailable));
}
