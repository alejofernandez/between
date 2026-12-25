//! Containment of the filesystem primitives, and the tools to replace entries
//! between a check and the use that relies on it.
use super::*;
use crate::repository::unix::{Links, race::with_race_points};
use rustix::{
    fd::{BorrowedFd, OwnedFd},
    fs as raw,
};
use std::{
    cell::Cell,
    ffi::{OsStr, OsString},
    os::unix::fs::MetadataExt,
    rc::Rc,
    sync::mpsc,
    thread,
    time::Duration,
};

/// What another process could put in the place of a checked entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::repository) enum Replacement {
    FileLink,
    DirectoryLink,
    HardLink,
    Fifo,
    Directory,
}

pub(in crate::repository) const REPLACEMENTS: [Replacement; 5] = [
    Replacement::FileLink,
    Replacement::DirectoryLink,
    Replacement::HardLink,
    Replacement::Fifo,
    Replacement::Directory,
];

impl Replacement {
    /// Create the replacement at `path`. A directory is moved there, so that it
    /// can be a large one.
    pub(in crate::repository) fn create(self, path: &Path, file: &Path, directory: &Path) {
        match self {
            Self::FileLink => symlink(file, path).unwrap(),
            Self::DirectoryLink => symlink(directory, path).unwrap(),
            Self::HardLink => fs::hard_link(file, path).unwrap(),
            // Rustix has no FIFO call for macOS.
            Self::Fifo => {
                let status = std::process::Command::new("mkfifo").arg(path).status();
                assert!(status.unwrap().success());
            }
            Self::Directory => fs::rename(directory, path).unwrap(),
        }
    }
}

/// One replaced entry. The original is kept beside the replacement.
pub(in crate::repository) struct Swap {
    parent: OwnedFd,
    name: OsString,
    replacement: PathBuf,
    original: PathBuf,
}

impl Swap {
    pub(in crate::repository) fn new(
        parent: BorrowedFd<'_>,
        name: &OsStr,
        replacement: &Path,
    ) -> Self {
        // An absolute name does not depend on the directory, which may then be
        // the marker for the current directory. That cannot be duplicated.
        let parent = if Path::new(name).is_absolute() {
            fs::File::open("/").unwrap().into()
        } else {
            parent.try_clone_to_owned().unwrap()
        };
        let original = replacement.with_extension("original");
        raw::renameat(&parent, name, raw::CWD, &original).unwrap();
        raw::renameat(raw::CWD, replacement, &parent, name).unwrap();
        Self {
            parent,
            name: name.to_owned(),
            replacement: replacement.to_owned(),
            original,
        }
    }

    pub(in crate::repository) fn undo(self) {
        raw::renameat(&self.parent, &self.name, raw::CWD, &self.replacement).unwrap();
        raw::renameat(raw::CWD, &self.original, &self.parent, &self.name).unwrap();
    }
}

/// Run `act`, and report whether it finished in time. An open that waits for a
/// FIFO is released by opening its other end, so that the test can fail.
pub(in crate::repository) fn bounded<T>(fifos: Vec<PathBuf>, act: impl FnOnce() -> T) -> (T, bool) {
    let (finished, wait) = mpsc::channel::<()>();
    thread::scope(|scope| {
        let watchdog = scope.spawn(move || {
            let mut limit = Duration::from_secs(10);
            let mut in_time = true;
            while wait.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
                in_time = false;
                limit = Duration::from_millis(20);
                for path in &fifos {
                    // This never waits. It fails while nothing else has it open.
                    let flags = raw::OFlags::WRONLY | raw::OFlags::NONBLOCK;
                    let _ = raw::open(path, flags, raw::Mode::empty());
                }
            }
            in_time
        });
        let result = act();
        drop(finished);
        (result, watchdog.join().unwrap())
    })
}

/// Call `act` at the numbered race point for the entry called `name`.
fn at_point<T>(
    name: &OsStr,
    number: usize,
    act: impl FnOnce(BorrowedFd<'_>) + 'static,
    run: impl FnOnce() -> T,
) -> T {
    let (name, reached) = (name.to_owned(), Rc::new(Cell::new(0)));
    let (counter, mut act) = (Rc::clone(&reached), Some(act));
    let result = with_race_points(
        move |parent, current| {
            if current == name {
                if counter.get() == number {
                    act.take().unwrap()(parent);
                }
                counter.set(counter.get() + 1);
            }
        },
        run,
    );
    assert!(reached.get() > number, "the race point was not reached");
    result
}

fn points(name: &OsStr, run: impl FnOnce()) -> usize {
    let (name, reached) = (name.to_owned(), Rc::new(Cell::new(0)));
    let counter = Rc::clone(&reached);
    with_race_points(
        move |_, current| counter.set(counter.get() + usize::from(current == name)),
        run,
    );
    reached.get()
}

fn repository() -> (Fixture, PathBuf, RepositoryLayout) {
    let fixture = Fixture::new();
    let root = fixture.0.join("worktree");
    fs::create_dir_all(root.join(".git")).unwrap();
    let layout = authorize(&root).unwrap();
    (fixture, root, layout)
}

// SR-27, SR-29, T-07: a filesystem can find an entry by more spellings than
// ASCII case. No spelling of a reserved name may open it.
#[test]
fn aliases_of_reserved_names_are_rejected() {
    let linked = Linked::new();
    fs::create_dir_all(linked.common_dir.join("modules/linked")).unwrap();
    fs::write(linked.common_dir.join("modules/linked/HEAD"), b"module").unwrap();
    fs::write(linked.git_dir.join("HEAD"), b"head").unwrap();
    let main = linked.common_dir.parent().unwrap();
    let layout = authorize(main).unwrap();
    let mut folded = Vec::new();
    for (directory, root, name) in [
        (layout.common_dir(), &linked.common_dir, "worktrees"),
        (layout.common_dir(), &linked.common_dir, "modules"),
        (layout.worktree(), &main.to_path_buf(), ".git"),
    ] {
        let mut aliases = vec![name.replace('k', "\u{212a}"), name.replace('s', "\u{17f}")];
        // Code points that some filesystems ignore in a name.
        for ignored in ["\u{200c}", "\u{200d}", "\u{2060}", "\u{feff}"] {
            aliases.push(format!("{ignored}{name}"));
            aliases.push(name.replacen('t', &format!("{ignored}t"), 1));
        }
        let expected = fs::symlink_metadata(root.join(name)).unwrap().ino();
        for alias in aliases {
            let found = fs::symlink_metadata(root.join(&alias));
            if alias.is_ascii() || found.map(|entry| entry.ino()).ok() != Some(expected) {
                continue;
            }
            assert_rejected(directory, &Path::new(&alias).join("linked/HEAD"));
            assert_rejected(directory, Path::new(&alias));
            if name == ".git" {
                let found = directory.work_stat(OsStr::new(&alias));
                assert_eq!(found.err(), Some(LayoutError::InvalidPath));
            }
            folded.push(alias);
        }
    }
    // A case-sensitive filesystem folds nothing. The next test covers it.
    eprintln!("aliases folded by this filesystem: {folded:?}");
}

fn assert_rejected(directory: &AuthorizedDirectory, path: &Path) {
    let invalid = Some(LayoutError::InvalidPath);
    assert_eq!(directory.read_file(path, 64).err(), invalid);
    assert_eq!(directory.read_optional_file(path, 64).err(), invalid);
    assert_eq!(directory.open_optional_file(path).err(), invalid);
    assert_eq!(directory.entry_exists(path).err(), invalid);
}

// SR-27, SR-29, T-07: the comparison uses the entry's identity, so a hard link
// shows the same behavior on every filesystem.
#[test]
fn another_name_for_a_reserved_entry_is_rejected() {
    let linked = Linked::new();
    let layout = linked.all().unwrap();
    let alias = OsStr::new("\u{e9}");
    fs::hard_link(linked.worktree.join(".git"), linked.worktree.join(alias)).unwrap();
    assert_rejected(layout.worktree(), Path::new(alias));
    let invalid = Some(LayoutError::InvalidPath);
    assert_eq!(layout.worktree().work_stat(alias).err(), invalid);
    let name = std::ffi::CString::new(alias.as_bytes()).unwrap();
    let found = layout.worktree().check_regular_entry(&name, Links::One);
    assert_eq!(found.err(), invalid);

    // The top of a metadata directory has more reserved names than those below.
    let refs = linked.common_dir.join("refs");
    fs::create_dir(&refs).unwrap();
    for directory in [&linked.common_dir, &refs] {
        fs::write(directory.join("modules"), b"data").unwrap();
        fs::hard_link(directory.join("modules"), directory.join(alias)).unwrap();
    }
    assert_rejected(layout.common_dir(), Path::new(alias));
    let below = Path::new("refs").join(alias);
    assert_eq!(layout.common_dir().entry_exists(&below), Ok(true));
}

// SR-29: only an existing entry can be an alias. Other names keep working.
#[test]
fn ordinary_non_ascii_names_are_accepted() {
    let (_fixture, root, layout) = repository();
    let directory = "\u{fc}n\u{ef}/wor\u{212a}trees";
    let file = Path::new(directory).join("\u{6587}");
    for top in [&root, &root.join(".git/refs/heads")] {
        fs::create_dir_all(top.join(directory)).unwrap();
        fs::write(top.join(&file), b"data").unwrap();
    }
    assert_eq!(layout.worktree().read_file(&file, 4).unwrap(), b"data");
    assert_eq!(layout.worktree().entry_exists(&file), Ok(true));
    let file = Path::new("refs/heads").join(&file);
    assert_eq!(layout.git_dir().read_file(&file, 4).unwrap(), b"data");
    assert_eq!(layout.git_dir().entry_exists(&file), Ok(true));
    // Neither reserved directory exists here.
    let missing = Path::new("module\u{17f}/file");
    assert_eq!(layout.git_dir().entry_exists(missing), Ok(false));
    assert_eq!(layout.git_dir().read_optional_file(missing, 4), Ok(None));
}

// SR-27, SR-29, T-07: the opened root is the one that the caller's path names.
#[test]
fn a_root_replaced_during_selection_is_rejected() {
    // Before opening the resolved path, then before comparing it.
    for number in [0, 1] {
        let fixture = Fixture::new();
        for name in ["first", "second"] {
            fs::create_dir_all(fixture.0.join(name).join(".git")).unwrap();
        }
        let link = fixture.0.join("link");
        symlink("first", &link).unwrap();
        // Selecting through a link works, also when an ancestor is the link.
        for path in [link.clone(), link.join("../link")] {
            let layout = authorize(&path).unwrap();
            assert_eq!(layout.worktree().display_path(), fixture.0.join("first"));
        }
        let path = link.clone();
        let retarget = move |_: BorrowedFd<'_>| {
            fs::remove_file(&path).unwrap();
            symlink("second", &path).unwrap();
        };
        let result = at_point(link.as_os_str(), number, retarget, || authorize(&link));
        assert_error(result, LayoutError::Unavailable);
    }

    // The path itself becomes another directory after it was opened.
    let (fixture, root, _) = repository();
    let (path, moved) = (root.clone(), fixture.0.join("moved"));
    let replace = move |_: BorrowedFd<'_>| {
        fs::rename(&path, &moved).unwrap();
        fs::create_dir_all(path.join(".git")).unwrap();
    };
    let result = at_point(root.as_os_str(), 1, replace, || authorize(&root));
    assert_error(result, LayoutError::Unavailable);
}

// SR-27, SR-29, T-07: the opened Git directory is the one that the common
// directory contains, also if it is replaced after it was opened.
#[test]
fn a_linked_git_directory_replaced_during_selection_is_rejected() {
    let linked = Linked::new();
    let (path, moved) = (linked.git_dir.clone(), linked._fixture.0.join("moved"));
    let replace = move |_: BorrowedFd<'_>| {
        fs::rename(&path, &moved).unwrap();
        fs::create_dir(&path).unwrap();
    };
    // The last use of this name is opening the common directory.
    let name = OsStr::new(".git");
    let last = points(name, || drop(linked.all().unwrap())) - 1;
    let result = at_point(name, last, replace, || linked.all());
    assert_error(result, LayoutError::GrantMismatch);
}

// SR-29: a platform alias, such as the system's temporary directory, is not a
// replacement.
#[test]
fn a_root_below_a_platform_alias_is_accepted() {
    let (_fixture, root, _) = repository();
    let below = root.strip_prefix(std::env::temp_dir().canonicalize().unwrap());
    let path = std::env::temp_dir().join(below.unwrap());
    let layout = authorize(&path).unwrap();
    assert_eq!(layout.worktree().display_path(), root);
}

// SR-29, T-07: every replacement between a check and its use is an error, and
// opening a FIFO never waits for its other end.
#[test]
fn replacement_between_check_and_use_is_rejected() {
    type Read = fn(&AuthorizedDirectory) -> Result<(), LayoutError>;
    fn work(
        directory: &AuthorizedDirectory,
        name: &str,
        run: impl FnOnce(&OsStr, &raw::Stat) -> Result<(), LayoutError>,
    ) -> Result<(), LayoutError> {
        let name = OsStr::new(name);
        run(name, &directory.work_stat(name)?)
    }
    let reads: [(&str, usize, Read); 10] = [
        ("sub", 1, |d| {
            d.read_file(Path::new("sub/file"), 9).map(drop)
        }),
        ("file", 2, |d| {
            d.read_file(Path::new("sub/file"), 9).map(drop)
        }),
        // The first bytes are only used after the final verification.
        ("top", 2, |d| {
            let file = d.open_optional_file(Path::new("top"))?.unwrap();
            file.prefix(4)?;
            file.verify()
        }),
        // Sharing relaxes nothing about which file is read.
        ("file", 2, |d| {
            d.read_shared_index(Path::new("sub/file"), 9).map(drop)
        }),
        ("top", 2, |d| {
            let file = d.open_shared_object(Path::new("top"))?.unwrap();
            file.prefix(4)?;
            file.verify()
        }),
        ("sub", 1, |d| {
            d.entry_exists(Path::new("sub/file")).map(drop)
        }),
        ("sub", 2, |d| {
            work(d, "sub", |name, stamp| d.work_child(name, stamp).map(drop))
        }),
        ("top", 4, |d| {
            work(d, "top", |name, stamp| {
                d.work_file(name, stamp, 9).map(drop)
            })
        }),
        ("top", 4, |d| {
            work(d, "top", |name, stamp| {
                d.work_chunks(name, stamp, |_| Ok(()))
            })
        }),
        ("link", 3, |d| {
            work(d, "link", |name, stamp| {
                d.work_file(name, stamp, 9).map(drop)
            })
        }),
    ];
    for (case, (name, count, read)) in reads.into_iter().enumerate() {
        let name = OsStr::new(name);
        for number in 0..count {
            for kind in REPLACEMENTS {
                let (fixture, root, layout) = repository();
                fs::create_dir(root.join("sub")).unwrap();
                fs::write(root.join("sub/file"), b"data").unwrap();
                fs::write(root.join("top"), b"data").unwrap();
                symlink("top", root.join("link")).unwrap();
                assert_eq!(points(name, || read(layout.worktree()).unwrap()), count);

                let (file, directory) = (fixture.0.join("outside"), fixture.0.join("directory"));
                fs::write(&file, b"data").unwrap();
                fs::create_dir(&directory).unwrap();
                fs::write(directory.join("file"), b"data").unwrap();
                let new = fixture.0.join("new");
                kind.create(&new, &file, &directory);
                let place = if name == "file" {
                    "sub/file"
                } else {
                    name.to_str().unwrap()
                };
                let own = name.to_owned();
                let replace = move |parent: BorrowedFd<'_>| drop(Swap::new(parent, &own, &new));
                let (result, in_time) = bounded(vec![root.join(place)], || {
                    at_point(name, number, replace, || read(layout.worktree()))
                });
                // After the last check of a path, its replacement has no effect.
                let last_check = case >= 7 && number + 1 == count;
                assert!(in_time, "case {case}, point {number}, {kind:?} blocked");
                assert_eq!(
                    result.is_err(),
                    !last_check,
                    "case {case}, point {number}, {kind:?}"
                );
            }
        }
    }
}

// SR-27, SR-29, T-07: a strict file with a second name is not opened, and one
// that gets a second name before it is opened is not read.
#[test]
fn a_second_name_is_refused_before_and_after_opening() {
    let name = OsStr::new("file");
    let (_fixture, root, layout) = repository();
    let (path, other) = (root.join("file"), root.join("other"));
    fs::write(&path, b"data").unwrap();
    let read = || layout.worktree().read_file(Path::new("file"), 9);

    fs::hard_link(&path, &other).unwrap();
    let opening = points(name, || assert_eq!(read(), Err(LayoutError::Unavailable)));
    assert_eq!(opening, 0);
    fs::remove_file(&other).unwrap();

    let link = move |_: BorrowedFd<'_>| fs::hard_link(&path, &other).unwrap();
    let result = at_point(name, 0, link, read);
    assert_eq!(result, Err(LayoutError::Unavailable));
}

// SR-29: for a shared object file, only the link count and status change time
// may differ. Each other part of its state still has to be the same.
#[test]
fn a_changed_shared_file_fails_verification() {
    type Change = fn(&Path);
    fn set_time(path: &Path, time: std::time::SystemTime) {
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    }
    fn modified(path: &Path) -> std::time::SystemTime {
        fs::metadata(path).unwrap().modified().unwrap()
    }
    let changes: [(&str, Change, bool); 5] = [
        (
            "another name",
            |path| fs::hard_link(path, path.with_extension("other")).unwrap(),
            true,
        ),
        (
            "mode",
            |path| {
                let mode = std::os::unix::fs::PermissionsExt::from_mode(0o700);
                fs::set_permissions(path, mode).unwrap();
            },
            false,
        ),
        (
            "size",
            |path| {
                let time = modified(path);
                fs::write(path, b"longer").unwrap();
                set_time(path, time);
            },
            false,
        ),
        (
            "modification time",
            |path| set_time(path, std::time::UNIX_EPOCH),
            false,
        ),
        (
            "identity",
            |path| {
                let new = path.with_extension("new");
                fs::copy(path, &new).unwrap();
                set_time(&new, modified(path));
                fs::rename(new, path).unwrap();
            },
            false,
        ),
    ];
    for (name, change, accepted) in changes {
        let (_fixture, root, layout) = repository();
        let path = root.join("file");
        fs::write(&path, b"data").unwrap();
        let file = layout.worktree().open_shared_object(Path::new("file"));
        let file = file.unwrap().unwrap();
        change(&path);
        // Unlike `read`, this has no other check on the length.
        let result = file.verify();
        let expected = if accepted {
            Ok(())
        } else {
            Err(LayoutError::Unavailable)
        };
        assert_eq!(result, expected, "{name}");
    }
}

// SR-29, T-14: another ordinary file belongs to the repository, but it is not
// the one that was checked.
#[test]
fn a_different_regular_file_is_not_the_checked_one() {
    let (fixture, root, layout) = repository();
    fs::write(root.join("file"), b"data").unwrap();
    let new = fixture.0.join("new");
    fs::write(&new, b"other").unwrap();
    let replace = move |parent: BorrowedFd<'_>| drop(Swap::new(parent, OsStr::new("file"), &new));
    let result = at_point(OsStr::new("file"), 0, replace, || {
        layout.worktree().read_file(Path::new("file"), 9)
    });
    assert_eq!(result, Err(LayoutError::Unavailable));
}

// SR-26, T-10: online-only content is refused before anything opens it.
#[cfg(target_vendor = "apple")]
#[test]
fn online_only_entries_are_never_opened() {
    use crate::repository::unix::race::with_online_only;
    let (_fixture, root, layout) = repository();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("sub/file"), b"data").unwrap();
    symlink("sub", root.join("link")).unwrap();
    let sub = layout.worktree();
    let online_only = Some(LayoutError::OnlineOnly);
    let inode = |path: &str| fs::symlink_metadata(root.join(path)).unwrap().ino();

    for entry in ["sub", "sub/file"] {
        let name = Path::new(entry).file_name().unwrap();
        with_online_only(inode(entry), || {
            let opened = points(name, || {
                let read = sub.read_file(Path::new("sub/file"), 9);
                assert_eq!(read.err(), online_only);
            });
            assert_eq!(opened, 0);
        });
    }
    let stamp = |directory: &AuthorizedDirectory, name| directory.work_stat(OsStr::new(name));
    let (sub_stamp, link_stamp) = (stamp(sub, "sub").unwrap(), stamp(sub, "link").unwrap());
    with_online_only(inode("sub"), || {
        let child = sub.work_child(OsStr::new("sub"), &sub_stamp);
        assert_eq!(child.err(), online_only);
    });
    let child = sub.work_child(OsStr::new("sub"), &sub_stamp).unwrap();
    let file_stamp = stamp(&child, "file").unwrap();
    with_online_only(inode("sub/file"), || {
        let name = OsStr::new("file");
        assert_eq!(child.work_file(name, &file_stamp, 9).err(), online_only);
        let chunks = child.work_chunks(name, &file_stamp, |_| Ok::<_, LayoutError>(()));
        assert_eq!(chunks.err(), online_only);
    });
    with_online_only(inode("link"), || {
        let target = sub.work_file(OsStr::new("link"), &link_stamp, 9);
        assert_eq!(target.err(), online_only);
    });

    // Each component of a selected root, and the Git directory.
    for path in [root.parent().unwrap(), &root, &root.join(".git")] {
        with_online_only(fs::metadata(path).unwrap().ino(), || {
            assert_error(authorize(&root), LayoutError::OnlineOnly);
        });
    }
    let message = LayoutError::OnlineOnly.to_string();
    assert!(message.contains("must be downloaded first"));
}

#[cfg(target_vendor = "apple")]
#[test]
fn only_the_dataless_flag_means_online_only() {
    use crate::repository::unix::check_local;
    let fixture = Fixture::new();
    let mut entry = raw::stat(&fixture.0).unwrap();
    entry.st_flags = !0x4000_0000;
    assert_eq!(check_local(&entry), Ok(()));
    entry.st_flags = 0x4000_0000;
    assert_eq!(check_local(&entry), Err(LayoutError::OnlineOnly));
}
