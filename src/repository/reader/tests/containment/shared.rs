//! Object files that another local clone shares through hard links.
use super::super::packed::append_entry;
use super::*;
use gix_pack::data::entry::Header;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;

/// The loose objects, packs and pack indices below this repository.
fn object_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut next = vec![root.join("main/.git/objects")];
    while let Some(path) = next.pop() {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                next.push(entry.path());
            } else {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    let extension = |name: &str| {
        files
            .iter()
            .filter(|path| path.extension() == Some(OsStr::new(name)))
            .count()
    };
    assert_eq!((extension("pack"), extension("idx")), (1, 1));
    assert!(files.len() > 2, "no loose objects");
    files
}

/// Names outside the repository, as a local clone of it would have.
struct Clone {
    directory: Fixture,
    files: Vec<PathBuf>,
}

impl Clone {
    fn of(world: &World) -> Self {
        Self {
            directory: Fixture::new(),
            files: object_files(world.root()),
        }
    }

    fn name(&self, number: usize) -> PathBuf {
        self.directory.0.join(number.to_string())
    }

    fn link(&self) {
        for (number, file) in self.files.iter().enumerate() {
            fs::hard_link(file, self.name(number)).unwrap();
        }
    }

    fn unlink(&self) {
        for number in 0..self.files.len() {
            fs::remove_file(self.name(number)).unwrap();
        }
    }

    fn toggle(&self) {
        if self.name(0).exists() {
            self.unlink();
        } else {
            self.link();
        }
    }

    fn links(&self) -> Vec<u64> {
        let links = |file: &PathBuf| fs::metadata(file).unwrap().nlink();
        self.files.iter().map(links).collect()
    }
}

/// Everything from a capture, a load of each change and, where the comparison
/// has a local side, a refresh.
fn all(root: &Path, linked: bool, endpoints: Endpoints) -> Result<Vec<Outcome>, String> {
    let mut owner = capture(root, linked, endpoints)?;
    let mut results = vec![outcome(&owner), load(&owner)?];
    if matches!(endpoints.1, "INDEX" | "WORK") {
        results.push(refresh(&mut owner)?);
    }
    Ok(results)
}

// M1-01, SR-25, SR-28: a repository and its local clone share object files.
#[test]
fn shared_object_files_give_the_same_comparisons() {
    for linked in [false, true] {
        let world = World::new(INSIDE, linked);
        let run = |endpoints| all(world.root(), linked, endpoints);
        let alone = COMPARISONS.map(|endpoints| run(endpoints).unwrap());
        let clone = Clone::of(&world);
        clone.link();
        for (endpoints, expected) in COMPARISONS.into_iter().zip(alone) {
            assert_eq!(run(endpoints), Ok(expected), "{endpoints:?}");
        }
        assert!(clone.links().iter().all(|&links| links == 2));
        // And a second clone.
        let second = Clone::of(&world);
        second.link();
        assert!(run(WORK).is_ok());
    }
}

// SR-29: making or removing a clone changes the link count and status change
// time of shared files. Here that happens at every check during the reads.
#[test]
fn links_added_and_removed_during_the_reads_are_accepted() {
    let world = World::new(INSIDE, false);
    let clone = Rc::new(Clone::of(&world));
    for endpoints in COMPARISONS {
        let run = || all(world.root(), false, endpoints);
        let expected = run().unwrap();
        // Start once with and once without the other names.
        for _ in 0..2 {
            let toggled = Rc::new(Cell::new(0));
            let (other, count) = (Rc::clone(&clone), Rc::clone(&toggled));
            let hook = move |_: BorrowedFd<'_>, _: &OsStr| {
                other.toggle();
                count.set(count.get() + 1);
            };
            let result = with_race_points(hook, run);
            assert_eq!(result, Ok(expected.clone()), "{endpoints:?}");
            assert!(toggled.get() > 0);
            clone.toggle();
        }
    }
}

// SR-25, SR-27, T-07: every file other than an object file keeps one name.
#[test]
fn other_files_with_a_second_name_are_refused() {
    let refused = Some(LayoutError::Unavailable.to_string());
    for linked in [false, true] {
        let world = World::new(INSIDE, linked);
        let (git, work) = (world.repo.git.clone(), world.worktree());
        let private = if linked {
            git.join("worktrees/linked")
        } else {
            git.clone()
        };
        let config = [CONFIG, b"[extensions]\nworktreeconfig = true\n"].concat();
        fs::write(git.join("config"), config).unwrap();
        fs::write(private.join("config.worktree"), b"").unwrap();
        let mut files = vec![
            git.join("config"),
            git.join("packed-refs"),
            git.join("refs/heads/main"),
            git.join("info/exclude"),
            private.join("config.worktree"),
            private.join("HEAD"),
            private.join("index"),
            work.join(".gitignore"),
            work.join("sub/.gitignore"),
            work.join("a.txt"),
            work.join("new.txt"),
        ];
        if linked {
            files.extend([
                work.join(".git"),
                private.join("commondir"),
                private.join("gitdir"),
            ]);
        }
        let run =
            || [INDEX_WORK, WORK].map(|endpoints| capture(world.root(), linked, endpoints).err());
        assert_eq!(run(), [None, None]);
        let other = Fixture::new();
        for file in files {
            fs::hard_link(&file, other.0.join("name")).unwrap();
            // Only the second comparison reads the branch that HEAD names.
            assert!(run().contains(&refused), "{file:?}");
            fs::remove_file(other.0.join("name")).unwrap();
            assert_eq!(run(), [None, None], "{file:?}");
        }
    }
}

/// Put a second name of `outside` at `place` while `check` runs.
fn in_place_of(place: &Path, outside: &Path, check: impl FnOnce()) {
    let mut saved = outside.as_os_str().to_owned();
    saved.push(".saved");
    let saved = PathBuf::from(saved);
    fs::rename(place, &saved).unwrap();
    fs::hard_link(outside, place).unwrap();
    check();
    fs::remove_file(place).unwrap();
    fs::rename(saved, place).unwrap();
}

/// A repository with one loose and one packed blob.
struct Objects {
    repo: Repo,
    loose: ObjectId,
    packed: ObjectId,
    pack: PathBuf,
    index: PathBuf,
}

const MARKER: &str = "synthetic-outside-marker";

impl Objects {
    fn new() -> Self {
        let repo = Repo::new();
        let loose = repo.write_object(Kind::Blob, b"loose fixture");
        let mut bytes = start_pack(1);
        let entry = append_blob(&mut bytes, b"packed fixture");
        let (pack, index) = write_pack(&repo, bytes, &[entry]);
        Self {
            repo,
            loose,
            packed: entry.0,
            pack,
            index,
        }
    }

    fn read(&self, id: ObjectId) -> Result<GitObject, ReaderError> {
        let reader = self.repo.open().unwrap();
        reader.read_object(id, &AtomicBool::new(false))
    }

    /// The read fails as expected, and says nothing about the content.
    fn refuses(&self, id: ObjectId, expected: &[ReaderError]) {
        let error = self.read(id).unwrap_err();
        assert!(expected.contains(&error), "{error:?}");
        let text = format!("{error} {error:?}");
        assert!(!text.contains(MARKER), "{text}");
    }
}

// SR-25, SR-28, T-07, T-08: an outside file linked in place of an object file
// is an error. The content of an object has to match the requested ID.
#[test]
fn an_outside_file_in_place_of_an_object_file_is_an_error() {
    let objects = Objects::new();
    let other = Repo::new();
    let outside = |name: &str, bytes: &[u8]| {
        let path = other.git.join(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    let loose = objects.repo.loose_path(objects.loose);
    let text = outside("text", MARKER.as_bytes());
    in_place_of(&loose, &text, || {
        objects.refuses(objects.loose, &[ReaderError::InvalidObject]);
    });
    // A well-formed object with other content.
    let object = other.loose_path(other.write_object(Kind::Blob, MARKER.as_bytes()));
    in_place_of(&loose, &object, || {
        objects.refuses(objects.loose, &[ReaderError::InvalidObject]);
    });

    let mut bytes = start_pack(1);
    let entry = append_blob(&mut bytes, MARKER.as_bytes());
    let (pack, index) = write_pack(&other, bytes, &[entry]);
    for (place, file) in [
        (&objects.pack, &text),
        (&objects.pack, &pack),
        (&objects.index, &text),
        (&objects.index, &index),
    ] {
        in_place_of(place, file, || {
            objects.refuses(objects.packed, &[ReaderError::InvalidPack]);
        });
    }
    assert_eq!(
        objects.read(objects.loose).unwrap().data(),
        b"loose fixture"
    );
    assert_eq!(
        objects.read(objects.packed).unwrap().data(),
        b"packed fixture"
    );
}

// SR-28, T-08: an outside pack and index that agree with every checksum still
// cannot give other content for an ID.
#[test]
fn an_outside_pack_that_agrees_with_the_index_fails_the_object_hash() {
    let objects = Objects::new();
    let other = Repo::new();
    let mut bytes = start_pack(1);
    let header = Header::Blob;
    let entry = append_entry(&mut bytes, objects.packed, header, MARKER.as_bytes());
    let (pack, index) = write_pack(&other, bytes, &[entry]);
    // Name both after the real pack. Its trailer is not a checksum of all bytes
    // that are read here.
    let real = fs::read(&objects.pack).unwrap();
    let id = &real[real.len() - 20..];
    let mut pack_bytes = fs::read(&pack).unwrap();
    let end = pack_bytes.len() - 20;
    pack_bytes[end..].copy_from_slice(id);
    fs::write(&pack, pack_bytes).unwrap();
    let mut index_bytes = fs::read(&index).unwrap();
    let end = index_bytes.len() - 40;
    index_bytes[end..end + 20].copy_from_slice(id);
    let mut hash = gix_hash::hasher(HashKind::Sha1);
    hash.update(&index_bytes[..end + 20]);
    let checksum = hash.try_finalize().unwrap();
    index_bytes[end + 20..].copy_from_slice(checksum.as_slice());
    fs::write(&index, index_bytes).unwrap();
    in_place_of(&objects.pack, &pack, || {
        in_place_of(&objects.index, &index, || {
            objects.refuses(objects.packed, &[ReaderError::InvalidPack]);
        });
    });
}

// SR-27, SR-29, T-07: sharing changes nothing about other kinds of entries.
#[test]
fn links_and_special_files_in_place_of_object_files_are_refused() {
    let objects = Objects::new();
    let loose = objects.repo.loose_path(objects.loose);
    let other = Fixture::new();
    let (file, directory) = (other.0.join("file"), other.0.join("directory"));
    fs::create_dir(&directory).unwrap();
    for (place, id) in [
        (&loose, objects.loose),
        (&objects.pack, objects.packed),
        (&objects.index, objects.packed),
    ] {
        // The link's target has the right content.
        fs::copy(place, &file).unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
        let saved = other.0.join("saved");
        fs::rename(place, &saved).unwrap();
        for kind in [
            Replacement::FileLink,
            Replacement::DirectoryLink,
            Replacement::Fifo,
            Replacement::Directory,
        ] {
            kind.create(place, &file, &directory);
            let (error, in_time) = bounded(vec![place.clone()], || objects.read(id));
            assert!(in_time, "{kind:?} at {place:?} blocked");
            assert_eq!(
                error.unwrap_err(),
                ReaderError::Layout(LayoutError::Unavailable),
                "{kind:?} at {place:?}"
            );
            if kind == Replacement::Directory {
                fs::rename(place, &directory).unwrap();
            } else {
                fs::remove_file(place).unwrap();
            }
        }
        fs::rename(&saved, place).unwrap();
        assert!(objects.read(id).is_ok());
    }
}
