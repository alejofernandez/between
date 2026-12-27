//! Whole comparisons stay inside the repository while its entries are being
//! replaced, and while the system denies everything outside it.
use super::packed::{append_blob, start_pack, write_pack};
use super::*;
use crate::diff::DiffManifest;
use crate::repository::reader::index::tests::index;
use crate::repository::tests::containment::{REPLACEMENTS, Replacement, Swap, bounded};
use crate::repository::unix::race::with_race_points;
use rustix::{fd::BorrowedFd, fs as raw};
use std::{
    cell::Cell,
    ffi::OsStr,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    rc::Rc,
};

/// Two repositories have the same shape and different content. The outside one
/// is never authorized. Using any of its files should change the result.
const INSIDE: &str = "inside";
const OUTSIDE: &str = "outside";
const PATHS: [&str; 3] = ["Cargo.lock", "a.txt", "sub/b.txt"];

fn content(owner: &str, state: &str, path: &str) -> Vec<u8> {
    format!("{owner} {state} {path}").into_bytes()
}

/// What the index or working copy of either repository can hold at a path.
fn local_content(path: &str) -> Vec<Vec<u8>> {
    let owners = [INSIDE, OUTSIDE];
    match path {
        "link" => owners.map(|owner| format!("{owner}-target").into()).into(),
        ".gitignore" | "sub/.gitignore" => vec![b"unused\n".to_vec(), b"*.txt\n".to_vec()],
        _ => ["staged", "work"]
            .into_iter()
            .flat_map(|state| owners.map(|owner| content(owner, state, path)))
            .collect(),
    }
}

fn blob_id(data: &[u8]) -> ObjectId {
    gix_object::compute_hash(HashKind::Sha1, Kind::Blob, data).unwrap()
}

/// The main worktree and a linked one are both below the fixture's directory.
struct World {
    repo: Repo,
    linked: bool,
    commits: Vec<(ObjectId, &'static str, &'static str)>,
}

impl World {
    fn new(owner: &str, linked: bool) -> Self {
        let root = Fixture::new();
        let git = root.0.join("main/.git");
        fs::create_dir_all(git.join("objects/info")).unwrap();
        let mut world = Self {
            repo: Repo { root, git },
            linked,
            commits: Vec::new(),
        };
        let repo = &world.repo;
        let private = if linked {
            let private = repo.git.join("worktrees/linked");
            fs::create_dir_all(&private).unwrap();
            fs::create_dir(world.worktree()).unwrap();
            let pointer = format!("gitdir: {}\n", private.display());
            fs::write(world.worktree().join(".git"), pointer).unwrap();
            fs::write(private.join("commondir"), b"../..\n").unwrap();
            let backlink = world.worktree().join(".git");
            fs::write(private.join("gitdir"), backlink.as_os_str().as_bytes()).unwrap();
            private
        } else {
            repo.git.clone()
        };

        // Both repositories hold the objects of both. A redirected reference or
        // index then leads to readable content instead of a missing object.
        let mut pack = start_pack(2);
        let packed = [INSIDE, OUTSIDE]
            .map(|name| append_blob(&mut pack, &content(name, "target", "sub/b.txt")));
        write_pack(repo, pack, &packed);
        for name in [INSIDE, OUTSIDE] {
            let base = write_commit(repo, name, "base", &[]);
            let target = write_commit(repo, name, "target", &[base]);
            world.commits.push((base, name, "base"));
            world.commits.push((target, name, "target"));
            let staged = PATHS.map(|path| {
                let id = repo.write_object(Kind::Blob, &content(name, "staged", path));
                (0o100755, id, path.as_bytes(), 0, None)
            });
            if name == owner {
                write_ref(
                    repo,
                    "packed-refs",
                    format!("{base} refs/heads/base\n").as_bytes(),
                );
                write_ref(repo, "refs/heads/main", target.to_string().as_bytes());
                fs::write(private.join("index"), index(2, &staged, b"")).unwrap();
            }
        }
        let inside = world.commits[0].0.to_string();
        assert_eq!(&inside[..SHORT_ID.len()], SHORT_ID, "update SHORT_ID");
        fs::write(private.join("HEAD"), b"ref: refs/heads/main\n").unwrap();

        // Other settings and ignore rules list other files or other modes.
        let work = world.worktree();
        fs::create_dir(work.join("sub")).unwrap();
        fs::create_dir(repo.git.join("info")).unwrap();
        let (settings, ignored) = match owner {
            INSIDE => ("", "unused\n"),
            _ => ("filemode = false\n", "*.txt\n"),
        };
        let config = [CONFIG, settings.as_bytes()].concat();
        fs::write(repo.git.join("config"), config).unwrap();
        for path in [
            repo.git.join("info/exclude"),
            work.join(".gitignore"),
            work.join("sub/.gitignore"),
        ] {
            fs::write(path, ignored).unwrap();
        }
        for path in PATHS.into_iter().chain(["new.txt", "sub/new.txt"]) {
            fs::write(work.join(path), content(owner, "work", path)).unwrap();
        }
        symlink(format!("{owner}-target"), work.join("link")).unwrap();
        world
    }

    fn root(&self) -> &Path {
        &self.repo.root.0
    }

    fn worktree(&self) -> PathBuf {
        worktree(self.root(), self.linked)
    }
}

fn write_commit(repo: &Repo, owner: &str, state: &str, parents: &[ObjectId]) -> ObjectId {
    let record = |mode: &str, name: &str, id: ObjectId| {
        [format!("{mode} {name}\0").as_bytes(), id.as_slice()].concat()
    };
    let [lock, file, nested] = PATHS.map(|path| {
        let data = content(owner, state, path);
        // This one is only in the pack.
        if (state, path) == ("target", "sub/b.txt") {
            return blob_id(&data);
        }
        repo.write_object(Kind::Blob, &data)
    });
    let sub = repo.write_object(Kind::Tree, &record("100644", "b.txt", nested));
    let tree = [
        record("100644", "Cargo.lock", lock),
        record("100644", "a.txt", file),
        record("40000", "sub", sub),
    ];
    let tree = repo.write_object(Kind::Tree, &tree.concat());
    commit(repo, tree, parents, state, 1)
}

fn worktree(root: &Path, linked: bool) -> PathBuf {
    root.join(if linked { "tree" } else { "main" })
}

fn open(root: &Path, linked: bool) -> Result<RepositoryReader, ReaderError> {
    let common = root.join("main/.git");
    let git = common.join("worktrees/linked");
    let layout = RepositoryLayout::authorize(RepositoryGrants {
        worktree: &worktree(root, linked),
        git_dir: linked.then_some(git.as_path()),
        common_dir: linked.then_some(common.as_path()),
    })?;
    RepositoryReader::new(layout)
}

type Endpoints = (&'static str, &'static str, Option<ComparisonMode>);
const MERGE_BASE: Endpoints = ("base", "HEAD", None);
const DIRECT: Endpoints = ("base", "HEAD", Some(ComparisonMode::Direct));
const INDEX: Endpoints = ("HEAD", "INDEX", None);
const WORK: Endpoints = ("HEAD", "WORK", None);
const INDEX_WORK: Endpoints = ("INDEX", "WORK", None);
/// The fixture has fixed content, so its commits have fixed IDs. This is `base`.
const SHORT_ID: &str = "d7d2aaf";
const NAMES: Endpoints = (SHORT_ID, "@~0", None);
const STEPS_WORK: Endpoints = ("HEAD~1", "WORK", None);
const COMPARISONS: [Endpoints; 7] = [
    MERGE_BASE, DIRECT, INDEX, WORK, INDEX_WORK, NAMES, STEPS_WORK,
];

fn capture(
    root: &Path,
    linked: bool,
    (base, target, mode): Endpoints,
) -> Result<SnapshotOwner, String> {
    let reader = open(root, linked).map_err(|error| error.to_string())?;
    let (base, target) = (base.as_bytes(), target.as_bytes());
    SnapshotOwner::new(reader, base, target, mode, &AtomicBool::new(false))
        .map_err(|error| error.to_string())
}

/// Everything a consumer can learn from one comparison.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Outcome {
    commits: [Option<ObjectId>; 2],
    entries: [Vec<Item>; 2],
}
type Item = (Vec<u8>, CapturedEntryKind, ObjectId, Option<Vec<u8>>);

fn item(entry: &CapturedEntry) -> Item {
    let bytes = entry.bytes().map(<[u8]>::to_vec);
    (entry.path().to_vec(), entry.kind(), entry.id(), bytes)
}

fn commits(owner: &SnapshotOwner) -> [Option<ObjectId>; 2] {
    let comparison = owner.current().comparison();
    [comparison.effective_base, comparison.target].map(|endpoint| match endpoint {
        SnapshotEndpoint::Committed(endpoint) => Some(endpoint.commit),
        _ => None,
    })
}

fn outcome(owner: &SnapshotOwner) -> Outcome {
    let snapshot = owner.current();
    Outcome {
        commits: commits(owner),
        entries: [snapshot.base(), snapshot.target()]
            .map(|entries| entries.iter().map(item).collect()),
    }
}

/// Load the closed content of every change on request.
fn load(owner: &SnapshotOwner) -> Result<Outcome, String> {
    let (snapshot, cancelled) = (owner.current(), AtomicBool::new(false));
    let manifest =
        DiffManifest::from_entries(1, snapshot.base(), snapshot.target(), &cancelled).unwrap();
    let mut entries = [Vec::new(), Vec::new()];
    for change in manifest.changes() {
        let sides = owner
            .load(change, &cancelled)
            .map_err(|error| format!("{error:?}"))?;
        for (entries, entry) in entries.iter_mut().zip(sides) {
            entries.extend(entry.as_ref().map(item));
        }
    }
    let commits = commits(owner);
    Ok(Outcome { commits, entries })
}

fn refresh(owner: &mut SnapshotOwner) -> Result<Outcome, String> {
    let generation = owner.current().generation();
    owner
        .refresh(generation, &AtomicBool::new(false))
        .map_err(|error| error.to_string())?;
    Ok(outcome(owner))
}

/// The race points of one operation that concern an entry of this repository.
struct Places {
    root: PathBuf,
    directories: Vec<((u64, u64), PathBuf)>,
}

impl Places {
    fn new(root: &Path) -> Self {
        let mut directories = Vec::new();
        let parent = root.parent().unwrap();
        let mut next = vec![root.to_path_buf()];
        while let Some(path) = next.pop() {
            for entry in fs::read_dir(&path).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    next.push(entry.path());
                }
            }
            directories.push(path);
        }
        directories.push(parent.to_path_buf());
        let identity = |path: PathBuf| {
            let entry = fs::metadata(&path).unwrap();
            ((entry.dev(), entry.ino()), path)
        };
        Self {
            root: root.to_path_buf(),
            directories: directories.into_iter().map(identity).collect(),
        }
    }

    /// The path of a checked entry. Never report one above the fixture.
    fn find(&self, parent: BorrowedFd<'_>, name: &OsStr) -> Option<PathBuf> {
        let path = if Path::new(name).is_absolute() {
            PathBuf::from(name)
        } else {
            let stat = raw::fstat(parent).unwrap();
            let id = (stat.st_dev as u64, stat.st_ino);
            let (_, path) = self.directories.iter().find(|(other, _)| *other == id)?;
            path.join(name)
        };
        path.starts_with(&self.root).then_some(path)
    }
}

/// Replays an operation once for each race point and replacement.
struct Matrix {
    inside: World,
    outside: World,
    spare: Fixture,
    places: Rc<Places>,
}

impl Matrix {
    fn new(linked: bool) -> Self {
        let inside = World::new(INSIDE, linked);
        let spare = Fixture::new();
        fs::create_dir(spare.0.join("directory")).unwrap();
        fs::write(spare.0.join("directory/a.txt"), b"outside").unwrap();
        Replacement::Fifo.create(&spare.0.join("fifo"), Path::new(""), Path::new(""));
        Self {
            places: Rc::new(Places::new(inside.root())),
            inside,
            outside: World::new(OUTSIDE, linked),
            spare,
        }
    }

    /// Put a replacement at `new`. It resembles the original as far as possible.
    fn prepare(&self, kind: Replacement, place: &Path) -> (PathBuf, PathBuf) {
        let twin = self
            .outside
            .root()
            .join(place.strip_prefix(self.inside.root()).unwrap());
        let found = fs::symlink_metadata(&twin).ok();
        let file = match &found {
            Some(entry) if entry.is_file() => twin.clone(),
            _ => self.outside.worktree().join("a.txt"),
        };
        let directory = match &found {
            Some(entry) if entry.is_dir() => twin,
            _ => self.spare.0.join("directory"),
        };
        let new = self.spare.0.join("new");
        if kind == Replacement::Fifo {
            fs::rename(self.spare.0.join("fifo"), &new).unwrap();
        } else {
            kind.create(&new, &file, &directory);
        }
        (new, directory)
    }

    fn run(
        &self,
        name: &str,
        selected: impl Fn(&Path) -> bool,
        mut operation: impl FnMut() -> Result<Outcome, String>,
    ) {
        let reached = Rc::new(std::cell::RefCell::new(Vec::new()));
        let (places, log) = (Rc::clone(&self.places), Rc::clone(&reached));
        let undisturbed = with_race_points(
            move |parent, name| log.borrow_mut().extend(places.find(parent, name)),
            &mut operation,
        )
        .unwrap();
        self.check(&undisturbed);
        let points = reached.take();
        let (mut runs, mut accepted) = (0, 0);
        for (number, place) in points.iter().enumerate() {
            if !selected(place) {
                continue;
            }
            for kind in REPLACEMENTS {
                let (new, directory) = self.prepare(kind, place);
                let swap = Rc::new(Cell::new(None));
                let (places, made) = (Rc::clone(&self.places), Rc::clone(&swap));
                let (expected, own) = (place.clone(), new.clone());
                let mut count = 0;
                let hook = move |parent: BorrowedFd<'_>, name: &OsStr| {
                    // Later points can be inside the replacement.
                    if count > number {
                        return;
                    }
                    if let Some(place) = places.find(parent, name) {
                        if count == number {
                            assert_eq!(place, expected);
                            made.set(Some(Swap::new(parent, name, &own)));
                        }
                        count += 1;
                    }
                };
                let (result, in_time) = bounded(vec![place.clone()], || {
                    with_race_points(hook, &mut operation)
                });
                let context = || format!("{name}: {kind:?} at point {number}, {place:?}");
                let made = swap.take();
                made.unwrap_or_else(|| panic!("no replacement: {}", context()))
                    .undo();
                match kind {
                    Replacement::Fifo => fs::rename(&new, self.spare.0.join("fifo")).unwrap(),
                    Replacement::Directory => fs::rename(&new, directory).unwrap(),
                    _ => fs::remove_file(&new).unwrap(),
                }
                assert!(in_time, "blocked: {}", context());
                runs += 1;
                if let Ok(result) = result {
                    accepted += 1;
                    if kind == Replacement::Directory {
                        self.check(&result);
                    } else {
                        assert_eq!(result, undisturbed, "{}", context());
                    }
                }
            }
        }
        assert!(runs > 0, "{name}: no race point was reached");
        assert_eq!(operation().unwrap(), undisturbed);
        eprintln!(
            "{name}: {} points, {runs} runs, {accepted} unaffected, {} errors",
            runs / REPLACEMENTS.len(),
            runs - accepted
        );
    }

    /// A directory that was moved into the repository is repository content, so
    /// it may be captured. The result must still be what it says it is: bytes
    /// match their ID, and a committed side has only files of its commit.
    fn check(&self, outcome: &Outcome) {
        for (commit, entries) in outcome.commits.iter().zip(&outcome.entries) {
            let known = &self.inside.commits;
            let states: Vec<_> = match commit {
                Some(id) => known.iter().filter(|(commit, ..)| commit == id).collect(),
                None => Vec::new(),
            };
            assert_eq!(states.len(), usize::from(commit.is_some()));
            for (path, _, id, bytes) in entries {
                assert!(bytes.as_ref().is_none_or(|bytes| blob_id(bytes) == *id));
                let name = std::str::from_utf8(path).unwrap();
                let expected = match states.first() {
                    Some((_, owner, state)) => vec![content(owner, state, name)],
                    None => local_content(name),
                };
                assert!(
                    expected.iter().any(|data| blob_id(data) == *id),
                    "{outcome:?}"
                );
            }
        }
    }

    fn capture(&self, name: &str, endpoints: Endpoints) {
        let (root, linked) = (self.inside.root(), self.inside.linked);
        self.run(
            name,
            |_| true,
            || capture(root, linked, endpoints).map(|owner| outcome(&owner)),
        );
    }

    fn owner(&self, endpoints: Endpoints) -> SnapshotOwner {
        capture(self.inside.root(), self.inside.linked, endpoints).unwrap()
    }
}

// SR-25 to SR-29, T-07: replacing any entry between a check and its use gives
// the original bytes or an error. Outside bytes and links are never read, and a
// FIFO never blocks the capture.
#[test]
fn committed_captures_survive_every_replacement() {
    let matrix = Matrix::new(false);
    matrix.capture("merge base", MERGE_BASE);
    matrix.capture("direct", DIRECT);
    matrix.capture("short ID and steps", NAMES);
}

#[test]
fn index_captures_survive_every_replacement() {
    Matrix::new(false).capture("index", INDEX);
}

#[test]
fn work_captures_survive_every_replacement() {
    let matrix = Matrix::new(false);
    matrix.capture("work", WORK);
    matrix.capture("index and work", INDEX_WORK);
}

#[test]
fn linked_captures_survive_every_replacement() {
    Matrix::new(true).capture("linked work", WORK);
}

#[test]
fn refreshes_survive_every_replacement() {
    let matrix = Matrix::new(false);
    for (name, endpoints) in [("refresh index", INDEX), ("refresh work", WORK)] {
        let mut owner = matrix.owner(endpoints);
        matrix.run(name, |_| true, || refresh(&mut owner));
    }
}

#[test]
fn requested_loads_survive_every_replacement() {
    let matrix = Matrix::new(false);
    for (name, endpoints) in [
        ("load committed", MERGE_BASE),
        ("load index", INDEX),
        ("load work", INDEX_WORK),
    ] {
        let owner = matrix.owner(endpoints);
        matrix.run(name, |_| true, || load(&owner));
    }
}

// A file above the object limit is hashed in chunks, which is a separate path.
#[test]
fn large_working_files_survive_every_replacement() {
    let matrix = Matrix::new(false);
    for world in [&matrix.inside, &matrix.outside] {
        let path = world.worktree().join("large");
        fs::File::create(&path)
            .unwrap()
            .set_len(OBJECT_LIMIT as u64 + 1)
            .unwrap();
    }
    // Only this file's own points: hashing it for every other one is slow.
    let (root, large) = (matrix.inside.root(), OsStr::new("large"));
    let id = |entries: &[CapturedEntry]| {
        let position = entries.iter().position(|entry| entry.path() == b"large");
        entries[position.unwrap()].id()
    };
    let expected = id(matrix.owner(INDEX_WORK).current().target());
    matrix.run(
        "large file",
        |place| place.file_name() == Some(large),
        || {
            let owner = capture(root, false, INDEX_WORK)?;
            assert_eq!(id(owner.current().target()), expected);
            let mut outcome = outcome(&owner);
            outcome.entries[1].retain(|(path, ..)| path != b"large");
            Ok(outcome)
        },
    );
}

// SR-29, T-07: without a chosen moment, only the safety property can be
// asserted. Nothing read during the exchanges came from outside.
#[test]
fn continuous_replacement_never_exposes_outside_content() {
    let matrix = Matrix::new(false);
    let (inside, outside) = (&matrix.inside, &matrix.outside);
    // A directory moved into the repository belongs to it, so it has other content.
    let mut entries = Vec::new();
    for (number, (path, kind)) in [
        "a.txt",
        "sub",
        "sub/b.txt",
        "link",
        ".gitignore",
        ".git/HEAD",
        ".git/index",
        ".git/config",
        ".git/refs",
        ".git/refs/heads/main",
        ".git/packed-refs",
        ".git/objects",
        ".git/objects/pack",
    ]
    .into_iter()
    .flat_map(|path| REPLACEMENTS.map(|kind| (path, kind)))
    .enumerate()
    {
        let twin = outside.worktree().join(path);
        let any = outside.worktree();
        let (mut file, mut directory) = (any.join("a.txt"), any.join("sub"));
        if kind == Replacement::Directory {
            directory = matrix.spare.0.join(format!("moved-{number}"));
            fs::create_dir(&directory).unwrap();
            fs::write(directory.join("b.txt"), b"moved").unwrap();
        } else if twin.is_dir() {
            directory = twin;
        } else if !twin.is_symlink() {
            file = twin;
        }
        let new = matrix.spare.0.join(format!("exchange-{number}"));
        kind.create(&new, &file, &directory);
        entries.push((new, inside.worktree().join(path)));
    }
    let owner = matrix.owner(INDEX_WORK);
    let fifos = entries.iter().map(|(_, place)| place.clone()).collect();
    let running = AtomicBool::new(true);
    let (mut finished, mut failed) = (Vec::new(), 0);
    let (exchanges, in_time) = bounded(fifos, || {
        std::thread::scope(|scope| {
            let exchange = scope.spawn(|| {
                let swap = |new: &Path, place: &Path| {
                    let flags = raw::RenameFlags::EXCHANGE;
                    raw::renameat_with(raw::CWD, new, raw::CWD, place, flags).unwrap();
                };
                let mut exchanges = 0u64;
                for (new, place) in entries.iter().cycle() {
                    if !running.load(Ordering::Relaxed) {
                        break;
                    }
                    swap(new, place);
                    std::thread::sleep(Duration::from_micros(exchanges % 7 * 50));
                    swap(new, place);
                    // Leave time in which a capture can succeed.
                    std::thread::sleep(Duration::from_micros(exchanges % 5 * 500));
                    exchanges += 1;
                }
                exchanges
            });
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(2) {
                let results = COMPARISONS
                    .map(|endpoints| {
                        capture(inside.root(), false, endpoints).map(|owner| outcome(&owner))
                    })
                    .into_iter()
                    .chain([load(&owner)]);
                for result in results {
                    match result {
                        Ok(result) => finished.push(result),
                        Err(_) => failed += 1,
                    }
                }
            }
            running.store(false, Ordering::Relaxed);
            exchange.join().unwrap()
        })
    });
    eprintln!(
        "stress: {exchanges} exchanges, {} results, {failed} errors",
        finished.len()
    );
    assert!(in_time, "a read was blocked");
    assert!(exchanges > 0 && finished.len() + failed > 0);
    let mut forbidden: Vec<_> = PATHS
        .into_iter()
        .chain(["new.txt", "sub/new.txt"])
        .flat_map(|path| {
            ["base", "target", "staged", "work"]
                .map(|state| blob_id(&content(OUTSIDE, state, path)))
        })
        .collect();
    let commits = inside.commits.iter();
    forbidden.extend(
        commits
            .filter(|(_, owner, _)| *owner == OUTSIDE)
            .map(|(id, ..)| *id),
    );
    for result in finished {
        // The IDs also cover content that stays closed.
        let ids = result.entries.iter().flatten().map(|(_, _, id, _)| id);
        for id in ids.chain(result.commits.iter().flatten()) {
            assert!(!forbidden.contains(id), "{result:?}");
        }
    }
}

// SR-26, SR-39, T-10: online-only content that a capture needs is an explicit
// error. An ignored entry is not opened, so it does not matter.
#[cfg(target_vendor = "apple")]
#[test]
fn online_only_content_is_reported_only_when_needed() {
    use crate::repository::unix::race::with_online_only;
    let world = World::new(INSIDE, false);
    let work = world.worktree();
    fs::write(work.join(".gitignore"), b"ignored\n").unwrap();
    fs::create_dir(work.join("ignored")).unwrap();
    let captured = |path: &str, endpoints| {
        let inode = fs::symlink_metadata(work.join(path)).unwrap().ino();
        with_online_only(inode, || capture(world.root(), false, endpoints).err())
    };
    let message = Some(LayoutError::OnlineOnly.to_string());
    for path in ["a.txt", "new.txt", "sub", ".gitignore", ".git/index"] {
        assert_eq!(captured(path, WORK), message, "{path}");
    }
    assert_eq!(captured("ignored", WORK), None);
    assert_eq!(captured("a.txt", INDEX), None);

    let owner = capture(world.root(), false, INDEX_WORK).unwrap();
    let inode = fs::metadata(work.join("Cargo.lock")).unwrap().ino();
    let loaded = with_online_only(inode, || load(&owner));
    assert_eq!(loaded.unwrap_err(), "Changed");
}

#[cfg(target_os = "macos")]
mod sandbox;

mod shared;
