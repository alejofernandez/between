//! US-024: what a capture omits, and what loading it again may read.
use super::*;
use crate::{
    diff::{ClosedReason, DiffManifest, FileChange},
    repository::reader::tests::{with_capture_clock, with_interrupt},
};
use std::path::PathBuf;

const LARGE: usize = 512 * 1024;
const FILE: u32 = 0o100644;
type Files<'a> = [(&'a str, &'a [u8])];

fn write_commit(repo: &Repo, files: &Files<'_>) -> String {
    let mut body = Vec::new();
    for (name, bytes) in files {
        body.extend(format!("{FILE:o} {name}\0").bytes());
        body.extend_from_slice(repo.write_object(Kind::Blob, bytes).as_slice());
    }
    let tree = repo.write_object(Kind::Tree, &body);
    commit(repo, tree, &[], "fixture", 1).to_string()
}

fn write_staged(repo: &Repo, files: &Files<'_>) {
    let entries: Vec<_> = files
        .iter()
        .map(|(name, bytes)| {
            let id = repo.write_object(Kind::Blob, bytes);
            (FILE, id, name.as_bytes(), 0, None)
        })
        .collect();
    fs::write(repo.git.join("index"), index(2, &entries, b"")).unwrap();
}

fn path(repo: &Repo, name: &str) -> PathBuf {
    repo.git.parent().unwrap().join(name)
}

fn put(repo: &Repo, name: &str, bytes: &[u8]) {
    fs::create_dir_all(path(repo, name).parent().unwrap()).unwrap();
    fs::write(path(repo, name), bytes).unwrap();
}

fn blob_id(bytes: &[u8]) -> ObjectId {
    gix_object::compute_hash(HashKind::Sha1, Kind::Blob, bytes).unwrap()
}

fn owner(repo: &Repo, base: &str, target: &str, content: usize) -> SnapshotOwner {
    let mut entries = tree::TreeBudget::new();
    entries.content_bytes = content;
    capture(repo, base, target, ReadBudget::comparison(), entries).unwrap()
}

/// Capture with chosen budgets.
fn capture(
    repo: &Repo,
    base: &str,
    target: &str,
    budget: ReadBudget,
    entries: tree::TreeBudget,
) -> Result<SnapshotOwner, ReaderError> {
    SnapshotOwner::new_budgeted(
        repo.open().unwrap(),
        base.as_bytes(),
        target.as_bytes(),
        Some(ComparisonMode::Direct),
        &AtomicBool::new(false),
        budget,
        entries,
    )
}

fn with_change<T>(owner: &SnapshotOwner, name: &str, run: impl FnOnce(&FileChange<'_>) -> T) -> T {
    let cancelled = AtomicBool::new(false);
    let manifest = DiffManifest::new(owner.current(), &cancelled).unwrap();
    let change = manifest.changes().iter().find(|change| {
        let entry = change.target().or(change.base()).unwrap();
        entry.path() == name.as_bytes()
    });
    run(change.expect("a listed change"))
}

fn closed(owner: &SnapshotOwner, name: &str) -> Option<ClosedReason> {
    with_change(owner, name, |change| change.closed())
}

type Loaded = Result<[Option<Vec<u8>>; 2], LoadError>;

fn load(owner: &SnapshotOwner, name: &str) -> Loaded {
    with_change(owner, name, |change| {
        let sides = owner.load(change, &AtomicBool::new(false))?;
        Ok(sides.map(|entry| entry.map(|entry| entry.bytes().expect("loaded").to_vec())))
    })
}

fn is_captured(owner: &SnapshotOwner, side: SnapshotSide, name: &str) -> bool {
    let entry = owner.current().entry(side, name.as_bytes()).unwrap();
    entry.bytes().is_some()
}

/// Every pair of endpoints that compares the two versions, old side first.
fn endpoints(repo: &Repo, old: &Files<'_>, new: &Files<'_>) -> Vec<(String, String)> {
    let (base, tip) = (write_commit(repo, old), write_commit(repo, new));
    write_staged(repo, old);
    for (name, bytes) in new {
        put(repo, name, bytes);
    }
    let local = |name: &str| name.to_owned();
    vec![
        (base.clone(), tip.clone()),
        (local("INDEX"), tip),
        (base, local("WORK")),
        (local("INDEX"), local("WORK")),
    ]
}

/// Flip the final checksum byte. The header stays readable, the content does not.
fn damage_body(repo: &Repo, bytes: &[u8]) {
    let path = repo.loose_path(blob_id(bytes));
    let mut stored = fs::read(&path).unwrap();
    *stored.last_mut().unwrap() ^= 1;
    fs::write(path, stored).unwrap();
}

// ADR 0022, SR-31: closed content is not read from the object database, its
// size is recorded, and loading it returns both sides of every comparison type.
#[test]
fn closed_content_is_omitted_until_it_is_loaded() {
    let repo = Repo::new();
    let text = |byte: u8, size: usize| vec![byte; size];
    let exact = [text(b'a', LARGE), text(b'b', LARGE)];
    let large = [text(b'c', LARGE + 1), text(b'd', 4 * 1024 * 1024)];
    let lock = [text(b'e', 200), text(b'f', 300)];
    let huge = text(b'g', 4 * 1024 * 1024 + 1);
    let old: &Files<'_> = &[
        ("Cargo.lock", &lock[0]),
        ("exact", &exact[0]),
        ("huge", b"small"),
        ("large", &large[0]),
    ];
    let new: &Files<'_> = &[
        ("Cargo.lock", &lock[1]),
        ("exact", &exact[1]),
        ("huge", &huge),
        ("large", &large[1]),
    ];
    let mut pairs = Vec::new();
    for (base, target) in endpoints(&repo, old, new) {
        pairs.push((base.clone(), target.clone(), false));
        pairs.push((target, base, true));
    }
    let bodies = [&lock[0], &lock[1], &large[0], &large[1]];
    let objects: Vec<_> = bodies
        .iter()
        .map(|bytes| fs::read(repo.loose_path(blob_id(bytes))).unwrap())
        .collect();
    for bytes in bodies {
        damage_body(&repo, bytes);
    }
    let owners: Vec<_> = pairs
        .iter()
        .map(|(base, target, reversed)| (owner(&repo, base, target, usize::MAX), *reversed))
        .collect();
    for (bytes, object) in bodies.iter().zip(objects) {
        fs::write(repo.loose_path(blob_id(bytes)), object).unwrap();
    }
    for (owner, reversed) in owners {
        assert_eq!(closed(&owner, "Cargo.lock"), Some(ClosedReason::Lockfile));
        assert_eq!(closed(&owner, "large"), Some(ClosedReason::Large));
        assert_eq!(closed(&owner, "huge"), Some(ClosedReason::Large));
        assert_eq!(closed(&owner, "exact"), None);
        assert!(!with_change(&owner, "huge", |change| change.openable()));
        let sides = if reversed { [new, old] } else { [old, new] };
        for (side, files) in [SnapshotSide::Base, SnapshotSide::Target].iter().zip(sides) {
            for (name, bytes) in files {
                let entry = owner.current().entry(*side, name.as_bytes()).unwrap();
                assert_eq!(entry.size(), Some(bytes.len() as u64), "{name}");
                let kept = bytes.len() <= LARGE && *name != "Cargo.lock";
                assert_eq!(entry.bytes().is_some(), kept, "{name}");
            }
        }
        for name in ["Cargo.lock", "large"] {
            let expected = sides.map(|files| {
                let (_, bytes) = files.iter().find(|(other, _)| *other == name).unwrap();
                Some(bytes.to_vec())
            });
            assert!(load(&owner, name) == Ok(expected), "{name}");
            assert!(!is_captured(&owner, SnapshotSide::Base, name));
        }
    }
}

// Closed files no longer use up the retained content that others need.
#[test]
fn closed_files_do_not_displace_ordinary_content() {
    let repo = Repo::new();
    let large = [vec![b'a'; LARGE + 1], vec![b'b'; LARGE + 1]];
    let old: &Files<'_> = &[
        ("Cargo.lock", b"old lock"),
        ("large", &large[0]),
        ("n", b"old"),
        ("z", b"1234"),
    ];
    let new: &Files<'_> = &[
        ("Cargo.lock", b"new lock"),
        ("large", &large[1]),
        ("n", b"new"),
        ("z", b"5678"),
    ];
    for (base, target) in endpoints(&repo, old, new) {
        for (limit, captured) in [(14, [true, true]), (13, [true, false]), (9, [false; 2])] {
            let owner = owner(&repo, &base, &target, limit);
            assert!(is_captured(&owner, SnapshotSide::Base, "n"));
            assert!(is_captured(&owner, SnapshotSide::Target, "n"));
            for (side, expected) in [SnapshotSide::Base, SnapshotSide::Target]
                .into_iter()
                .zip(captured)
            {
                assert_eq!(is_captured(&owner, side, "z"), expected);
                let entry = owner.current().entry(side, b"z").unwrap();
                assert_eq!(entry.size(), Some(4));
            }
            let reason = (limit < 14).then_some(ClosedReason::Deferred);
            assert_eq!(closed(&owner, "z"), reason);
            assert_eq!(closed(&owner, "n"), None);
            let expected = [Some(b"1234".to_vec()), Some(b"5678".to_vec())];
            assert_eq!(load(&owner, "z"), Ok(expected));
        }
    }
}

// An object that an ordinary file needs is captured, also when a lockfile with
// the same bytes comes first and the object exists only in the working copy.
#[test]
fn an_object_shared_with_a_lockfile_is_captured() {
    let repo = Repo::new();
    write_staged(&repo, &[("Cargo.lock", b"old"), ("copy", b"before")]);
    for name in ["Cargo.lock", "copy"] {
        put(&repo, name, b"shared");
    }
    assert!(!repo.loose_path(blob_id(b"shared")).exists());
    for (base, target, side) in [
        ("INDEX", "WORK", SnapshotSide::Target),
        ("WORK", "INDEX", SnapshotSide::Base),
    ] {
        let mut owner = owner(&repo, base, target, usize::MAX);
        for generation in 1..=2 {
            assert!(is_captured(&owner, side, "copy"));
            assert_eq!(closed(&owner, "copy"), None);
            assert_eq!(closed(&owner, "Cargo.lock"), Some(ClosedReason::Lockfile));
            let loaded = load(&owner, "Cargo.lock").unwrap();
            assert!(loaded.contains(&Some(b"shared".to_vec())));
            let result = owner.refresh(generation, &AtomicBool::new(false));
            assert_eq!(result, Ok(generation + 1));
        }
    }
    // The other direction: the ordinary file is only on the committed side.
    let old: &Files<'_> = &[("a", b"shared"), ("b", b"shared")];
    let base = write_commit(&repo, old);
    let tip = write_commit(&repo, &[("Cargo.lock", b"shared")]);
    fs::remove_file(path(&repo, "copy")).unwrap();
    for target in [tip.as_str(), "WORK"] {
        let owner = owner(&repo, &base, target, usize::MAX);
        assert!(is_captured(&owner, SnapshotSide::Base, "a"));
        assert_eq!(closed(&owner, "a"), None);
    }
}

// SR-31: learning a size costs one lookup per distinct object and no
// inflation, and never repeats the lookup that read the content.
#[test]
fn each_object_is_looked_up_once() {
    let repo = Repo::new();
    let old: &Files<'_> = &[("Cargo.lock", b"one"), ("a", b"one"), ("b", b"two")];
    let new: &Files<'_> = &[("Cargo.lock", b"lock"), ("a", b"3"), ("b", b"lock 2")];
    let (base, tip) = (write_commit(&repo, old), write_commit(&repo, new));
    // Two commits, their two trees, and six distinct blobs less the shared one.
    for (lookups, accepted) in [(9, true), (8, false)] {
        let mut budget = ReadBudget::comparison();
        budget.lookups = lookups;
        let result = capture(&repo, &base, &tip, budget, tree::TreeBudget::new());
        assert_eq!(result.is_ok(), accepted, "{lookups}");
    }
}

// SR-28, SR-38: the header of closed content must still belong to a blob.
#[test]
fn closed_objects_must_be_blobs() {
    let repo = Repo::new();
    for body in [vec![b'x'; 10], vec![b'x'; LARGE + 1]] {
        let tag = repo.write_object(Kind::Tag, &body);
        let mut tree = b"100644 Cargo.lock\0".to_vec();
        tree.extend_from_slice(tag.as_slice());
        let tree = repo.write_object(Kind::Tree, &tree);
        let tip = commit(&repo, tree, &[], "tag", 1).to_string();
        let base = write_commit(&repo, &[]);
        let (budget, entries) = (ReadBudget::comparison(), tree::TreeBudget::new());
        let result = capture(&repo, &base, &tip, budget, entries);
        assert_eq!(result.unwrap_err(), ReaderError::InvalidObject);
    }
}

// T-14: damage that appears after the capture is explicit and affects one file.
#[test]
fn missing_and_damaged_objects_are_unreadable() {
    let repo = Repo::new();
    let old: &Files<'_> = &[("Cargo.lock", b"old lock"), ("go.sum", b"old sum")];
    let new: &Files<'_> = &[("Cargo.lock", b"new lock"), ("go.sum", b"new sum")];
    let (base, tip) = (write_commit(&repo, old), write_commit(&repo, new));
    let mut owners = vec![owner(&repo, &base, &tip, usize::MAX)];
    for (name, bytes) in new {
        put(&repo, name, bytes);
    }
    owners.push(owner(&repo, &base, "WORK", usize::MAX));
    write_staged(&repo, old);
    owners.push(owner(&repo, "INDEX", "WORK", usize::MAX));
    let object = repo.loose_path(blob_id(b"old lock"));
    let original = fs::read(&object).unwrap();
    let other = fs::read(repo.loose_path(blob_id(b"new sum"))).unwrap();
    for replacement in [None, Some(b"damaged".to_vec()), Some(other)] {
        match replacement {
            Some(bytes) => fs::write(&object, bytes).unwrap(),
            None => fs::remove_file(&object).unwrap(),
        }
        for owner in &owners {
            assert_eq!(load(owner, "Cargo.lock"), Err(LoadError::Unreadable));
            assert!(load(owner, "go.sum").is_ok());
        }
    }
    fs::write(&object, original).unwrap();
    for owner in &owners {
        assert!(load(owner, "Cargo.lock").is_ok());
    }
}

// A refresh reuses recorded sizes, so a closed object that disappeared does not
// fail it. Loading that object still reports the problem.
#[test]
fn refresh_keeps_recorded_sizes() {
    let repo = Repo::new();
    write_staged(&repo, &[("Cargo.lock", b"old lock")]);
    put(&repo, "Cargo.lock", b"new lock");
    let mut owner = owner(&repo, "INDEX", "WORK", usize::MAX);
    fs::remove_file(repo.loose_path(blob_id(b"old lock"))).unwrap();
    put(&repo, "Cargo.lock", b"newer lock");
    assert_eq!(load(&owner, "Cargo.lock"), Err(LoadError::Unreadable));
    assert_eq!(owner.refresh(1, &AtomicBool::new(false)), Ok(2));
    let sizes = [SnapshotSide::Base, SnapshotSide::Target].map(|side| {
        let entry = owner.current().entry(side, b"Cargo.lock").unwrap();
        entry.size().unwrap()
    });
    assert_eq!(sizes, [8, 10]);
    assert_eq!(load(&owner, "Cargo.lock"), Err(LoadError::Unreadable));
}

const NESTED: &str = "outer/inner/Cargo.lock";
const CONTENT: &[u8] = b"working lock";

fn nested_work() -> (Repo, SnapshotOwner) {
    let repo = Repo::new();
    put(&repo, NESTED, CONTENT);
    put(&repo, "go.sum", b"other");
    let owner = owner(&repo, "INDEX", "WORK", usize::MAX);
    (repo, owner)
}

// SR-27–SR-29, T-07: the recorded path is opened again under the checks of the
// capture. Every replacement is reported as a change, without any content.
#[test]
fn a_replaced_working_file_is_changed() {
    type Replace = fn(&Repo);
    let replace: [(&str, Replace); 16] = [
        ("edited", |repo| put(repo, NESTED, b"WORKING LOCK")),
        ("grown", |repo| put(repo, NESTED, b"working lock plus")),
        ("shortened", |repo| put(repo, NESTED, b"working")),
        ("above the limit", |repo| {
            put(repo, NESTED, &vec![b'x'; 4 * 1024 * 1024 + 1])
        }),
        ("deleted", |repo| {
            fs::remove_file(path(repo, NESTED)).unwrap()
        }),
        ("symlink to equal bytes", |repo| {
            put(repo, "elsewhere", CONTENT);
            fs::remove_file(path(repo, NESTED)).unwrap();
            symlink(path(repo, "elsewhere"), path(repo, NESTED)).unwrap();
        }),
        ("symlink whose target is the content", |repo| {
            fs::remove_file(path(repo, NESTED)).unwrap();
            symlink("working lock", path(repo, NESTED)).unwrap();
        }),
        ("hard link", |repo| {
            fs::hard_link(path(repo, NESTED), path(repo, "alias")).unwrap();
        }),
        ("directory", |repo| {
            fs::remove_file(path(repo, NESTED)).unwrap();
            fs::create_dir(path(repo, NESTED)).unwrap();
        }),
        ("fifo", |repo| {
            fs::remove_file(path(repo, NESTED)).unwrap();
            let status = std::process::Command::new("mkfifo")
                .arg(path(repo, NESTED))
                .status();
            assert!(status.unwrap().success());
        }),
        ("parent is a symlink to equal files", |repo| {
            fs::rename(path(repo, "outer/inner"), path(repo, "moved")).unwrap();
            symlink("../moved", path(repo, "outer/inner")).unwrap();
        }),
        ("first parent is a symlink to equal files", |repo| {
            fs::rename(path(repo, "outer"), path(repo, "moved")).unwrap();
            symlink("moved", path(repo, "outer")).unwrap();
        }),
        ("parent is another directory", |repo| {
            fs::rename(path(repo, "outer"), path(repo, "moved")).unwrap();
            put(repo, NESTED, b"WORKING LOCK");
        }),
        ("parent is a file", |repo| {
            fs::remove_dir_all(path(repo, "outer")).unwrap();
            put(repo, "outer", CONTENT);
        }),
        ("parent is missing", |repo| {
            fs::remove_dir_all(path(repo, "outer")).unwrap();
        }),
        ("parent became a repository", |repo| {
            fs::create_dir(path(repo, "outer/.git")).unwrap();
        }),
    ];
    for (name, replace) in replace {
        let (repo, owner) = nested_work();
        assert_eq!(load(&owner, NESTED), Ok([None, Some(CONTENT.to_vec())]));
        replace(&repo);
        assert_eq!(load(&owner, NESTED), Err(LoadError::Changed), "{name}");
        assert!(load(&owner, "go.sum").is_ok(), "{name}");
    }
}

// SR-31: a file that grew above the object limit is refused by its size alone.
#[test]
fn a_working_file_above_the_limit_is_not_read() {
    let (repo, owner) = nested_work();
    let entry = &owner.current().target()[1];
    assert_eq!(entry.path(), NESTED.as_bytes());
    let read =
        |budget: &mut ReadBudget| work::read(&owner.reader, entry, &AtomicBool::new(false), budget);
    let files = ReadBudget::load().files;
    for (size, cost) in [(OBJECT_LIMIT, OBJECT_LIMIT), (OBJECT_LIMIT + 1, 0)] {
        put(&repo, NESTED, &vec![b'x'; size]);
        let mut budget = ReadBudget::load();
        assert!(read(&mut budget).is_err());
        assert_eq!(files - budget.files, cost);
    }
}

// The same replacements between any two checkpoints of the read. A result is
// either the captured bytes or a reported change.
#[test]
fn a_file_replaced_while_it_is_loaded_is_never_mixed() {
    // Each replacement with the checkpoints at which it is too late to matter:
    // the bytes were read, and the replaced name was verified for the last time.
    type Race = fn(&PathBuf);
    let races: [(&str, usize, Race); 4] = [
        ("content", 3, |root| {
            fs::write(root.join(NESTED), b"WORKING LOCK").unwrap();
        }),
        ("file", 2, |root| {
            fs::write(root.join("new"), CONTENT).unwrap();
            fs::remove_file(root.join(NESTED)).unwrap();
            symlink(root.join("new"), root.join(NESTED)).unwrap();
        }),
        ("parent", 1, |root| {
            fs::rename(root.join("outer/inner"), root.join("moved")).unwrap();
            symlink("../moved", root.join("outer/inner")).unwrap();
        }),
        ("first parent", 1, |root| {
            fs::rename(root.join("outer"), root.join("moved")).unwrap();
            symlink("moved", root.join("outer")).unwrap();
        }),
    ];
    let (_repo, owner) = nested_work();
    let (_, checks) = with_capture_clock(usize::MAX, || load(&owner, NESTED));
    assert!(checks >= 5, "{checks}");
    for (name, late, race) in races {
        let mut changed = 0;
        for at in 1..checks {
            let (repo, owner) = nested_work();
            let root = path(&repo, "");
            match with_interrupt(at, move || race(&root), || load(&owner, NESTED)) {
                Ok(sides) => assert_eq!(sides, [None, Some(CONTENT.to_vec())]),
                Err(error) => {
                    assert_eq!(error, LoadError::Changed, "{name} at {at}");
                    changed += 1;
                }
            }
        }
        assert_eq!(changed + late, checks - 1, "{name}");
    }
}

// SR-32: three seconds and the session's cancellation bound every read.
#[test]
fn loading_observes_its_deadline_and_cancellation() {
    let repo = Repo::new();
    let old: &Files<'_> = &[("Cargo.lock", b"old lock")];
    let new: &Files<'_> = &[("Cargo.lock", b"new lock")];
    for (base, target) in endpoints(&repo, old, new) {
        let owner = owner(&repo, &base, &target, usize::MAX);
        let (result, checks) = with_capture_clock(usize::MAX, || load(&owner, "Cargo.lock"));
        assert!(result.is_ok() && checks > 5);
        for at in 1..checks {
            let (result, _) = with_capture_clock(at, || load(&owner, "Cargo.lock"));
            assert_eq!(result, Err(LoadError::Limit), "expired at {at}");
            let cancelled = std::rc::Rc::new(AtomicBool::new(false));
            let flag = std::rc::Rc::clone(&cancelled);
            let result = with_interrupt(
                at - 1,
                move || flag.store(true, Ordering::Relaxed),
                || with_change(&owner, "Cargo.lock", |c| owner.load(c, &cancelled).err()),
            );
            assert_eq!(result, Some(LoadError::Cancelled), "cancelled at {at}");
        }
    }
    let now = Instant::now();
    let deadline = ReadBudget::load().deadline.unwrap();
    assert!(deadline >= now + Duration::from_secs(3) && deadline < now + Duration::from_secs(4));
}
