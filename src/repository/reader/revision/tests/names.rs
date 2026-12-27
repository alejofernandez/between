//! US-046: short commit IDs and parent steps. M1-03, M1-07, SR-25 to SR-32, T-11, T-14.
use super::*;
use crate::repository::reader::tests::{
    commit as write_commit,
    packed::{append_entry, start_pack, write_pack},
    with_capture_clock, with_interrupt,
};
use crate::repository::unix::race::with_race_points;
use gix_pack::data::entry::Header;
use std::{cell::Cell, collections::HashMap, path::PathBuf, rc::Rc};

type Object = (Kind, Vec<u8>);

fn id(object: &Object) -> ObjectId {
    gix_object::compute_hash(HashKind::Sha1, object.0, &object.1).unwrap()
}

fn commit_object(tree: ObjectId, n: u32) -> Object {
    let person = "Fixture <fixture@example.invalid> 1 +0000";
    let body = format!("tree {tree}\nauthor {person}\ncommitter {person}\n\n{n}\n");
    (Kind::Commit, body.into_bytes())
}

fn tag_object(kind: &str, target: ObjectId, n: u32) -> Object {
    let body = format!("object {target}\ntype {kind}\ntag fixture\n\n{n}\n");
    (Kind::Tag, body.into_bytes())
}

fn blob_object(n: u32) -> Object {
    (Kind::Blob, n.to_string().into_bytes())
}

fn tree_object(n: u32) -> Object {
    let mut body = format!("100644 {n}\0").into_bytes();
    body.extend_from_slice(&[7; 20]);
    (Kind::Tree, body)
}

/// Two objects whose IDs share exactly this many digits.
fn colliding(
    digits: usize,
    first: impl Fn(u32) -> Object,
    second: impl Fn(u32) -> Object,
) -> [Object; 2] {
    let mut seen = [HashMap::new(), HashMap::new()];
    for n in 0.. {
        let pair = [first(n), second(n)];
        for side in [0, 1] {
            let own = id(&pair[side]).to_string();
            seen[side].insert(own[..digits].to_owned(), (own.clone(), n));
            let Some((other, m)) = seen[1 - side].get(&own[..digits]) else {
                continue;
            };
            if own[digits..=digits] != other[digits..=digits] {
                let numbers = if side == 0 { [n, *m] } else { [*m, n] };
                return [first(numbers[0]), second(numbers[1])];
            }
        }
    }
    unreachable!()
}

fn store_loose(repo: &Repo, object: &Object) {
    repo.write_object(object.0, &object.1);
}

fn store_packed(repo: &Repo, objects: &[&Object]) -> (PathBuf, PathBuf) {
    let mut pack = start_pack(objects.len() as u32);
    let entries: Vec<_> = objects
        .iter()
        .map(|object| {
            let header = match object.0 {
                Kind::Blob => Header::Blob,
                Kind::Tree => Header::Tree,
                Kind::Commit => Header::Commit,
                Kind::Tag => Header::Tag,
            };
            append_entry(&mut pack, id(object), header, &object.1)
        })
        .collect();
    write_pack(repo, pack, &entries)
}

fn repo_with_tree() -> (Repo, ObjectId) {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    (repo, tree)
}

fn budgeted(
    repo: &Repo,
    name: &[u8],
    budget: ReadBudget,
    cancelled: &AtomicBool,
) -> Result<ObjectId, ReaderError> {
    let reader = repo.open().unwrap();
    resolve_one(&reader, name, cancelled, budget).map(|(endpoint, _)| endpoint.commit)
}

fn resolve(repo: &Repo, name: impl AsRef<[u8]>) -> Result<ObjectId, ReaderError> {
    let cancelled = AtomicBool::new(false);
    budgeted(repo, name.as_ref(), ReadBudget::comparison(), &cancelled)
}

/// Every way to store two objects.
fn placements(tree: &Object, pair: &[Object; 2]) -> Vec<(&'static str, Repo)> {
    let [first, second] = pair;
    type Store<'a> = &'a dyn Fn(&Repo);
    let stores: [(&str, Store); 7] = [
        ("loose", &|repo| {
            store_loose(repo, first);
            store_loose(repo, second);
        }),
        ("first packed", &|repo| {
            store_packed(repo, &[first]);
            store_loose(repo, second);
        }),
        ("second packed", &|repo| {
            store_loose(repo, first);
            store_packed(repo, &[second]);
        }),
        ("one pack", &|repo| {
            store_packed(repo, &[first, second]);
        }),
        ("two packs", &|repo| {
            store_packed(repo, &[first]);
            store_packed(repo, &[second]);
        }),
        ("everywhere", &|repo| {
            store_loose(repo, first);
            store_loose(repo, second);
            store_packed(repo, &[first, second]);
            store_packed(repo, &[second]);
            store_packed(repo, &[first]);
        }),
        ("beside others", &|repo| {
            let others: Vec<_> = (9_000_000..9_000_300).map(blob_object).collect();
            store_packed(repo, &others.iter().chain([first]).collect::<Vec<_>>());
            store_loose(repo, second);
        }),
    ];
    stores
        .into_iter()
        .map(|(name, store)| {
            let repo = Repo::new();
            store_loose(&repo, tree);
            store(&repo);
            (name, repo)
        })
        .collect()
}

const EMPTY_TREE: Object = (Kind::Tree, Vec::new());

// An object that is stored several times is one object.
#[test]
fn short_ids_find_a_commit_wherever_it_is_stored() {
    let tree = id(&EMPTY_TREE);
    let pair = [commit_object(tree, 1), commit_object(tree, 2)];
    for (place, repo) in placements(&EMPTY_TREE, &pair) {
        for object in &pair {
            let full = id(object).to_string();
            for digits in 4..40 {
                let short = &full[..digits];
                assert_eq!(resolve(&repo, short), Ok(id(object)), "{place}: {short}");
                let upper = short.to_uppercase();
                assert_eq!(resolve(&repo, upper), Ok(id(object)), "{place}: {short}");
            }
            assert_eq!(
                resolve(&repo, &full[..3]),
                Err(ReaderError::MissingRevision)
            );
            // One wrong digit at the end, for odd and even lengths.
            for digits in [5, 6, 39] {
                let last = if full.as_bytes()[digits - 1] == b'0' {
                    '1'
                } else {
                    '0'
                };
                let wrong = format!("{}{last}", &full[..digits - 1]);
                assert_eq!(resolve(&repo, wrong), Err(ReaderError::MissingCommitId));
            }
        }
    }
}

#[test]
fn commits_that_share_digits_need_more_of_them() {
    let tree = id(&EMPTY_TREE);
    for digits in [4, 5] {
        let make = |n| commit_object(tree, n);
        let pair = colliding(digits, make, |n| commit_object(tree, n + 1_000_000));
        for (place, repo) in placements(&EMPTY_TREE, &pair) {
            for object in &pair {
                let full = id(object).to_string();
                for shared in 4..=digits {
                    let result = resolve(&repo, &full[..shared]);
                    assert_eq!(result, Err(ReaderError::AmbiguousCommitId), "{place}");
                }
                let result = resolve(&repo, &full[..=digits]);
                assert_eq!(result, Ok(id(object)), "{place}: {digits}");
            }
        }
    }
}

#[test]
fn only_matches_that_lead_to_a_commit_count() {
    let tree = id(&EMPTY_TREE);
    let commit = |n| commit_object(tree, n);
    let target = commit_object(tree, 5_000_000);
    let tag = |n| tag_object("commit", id(&target), n);
    let tree_tag = |n| tag_object("tree", tree, n);
    let check = |pair: [Object; 2],
                 expected: &dyn Fn(&[Object; 2]) -> Result<ObjectId, ReaderError>| {
        for (place, repo) in placements(&EMPTY_TREE, &pair) {
            store_loose(&repo, &target);
            let short = &id(&pair[0]).to_string()[..4];
            assert_eq!(resolve(&repo, short), expected(&pair), "{place}");
        }
    };
    check(colliding(4, commit, blob_object), &|pair| Ok(id(&pair[0])));
    check(colliding(4, commit, tree_object), &|pair| Ok(id(&pair[0])));
    check(colliding(4, commit, tree_tag), &|pair| Ok(id(&pair[0])));
    check(colliding(4, tag, blob_object), &|_| Ok(id(&target)));
    check(colliding(4, commit, tag), &|_| {
        Err(ReaderError::AmbiguousCommitId)
    });
    check(colliding(4, blob_object, tree_object), &|_| {
        Err(ReaderError::NonCommitRevision)
    });

    let (repo, _) = repo_with_tree();
    store_loose(&repo, &blob_object(1));
    let short = &id(&blob_object(1)).to_string()[..7];
    assert_eq!(resolve(&repo, short), Err(ReaderError::NonCommitRevision));
}

/// A commit whose ID starts with the same four digits as this one.
fn neighbor(tree: ObjectId, other: ObjectId) -> Object {
    let digits = other.as_slice()[..2].to_vec();
    (0..)
        .map(|n| commit_object(tree, n))
        .find(|object| id(object).as_slice()[..2] == digits)
        .unwrap()
}

// A blob above the limit cannot be a commit. A commit or tag above it can lead
// to one, but cannot be read, so it is never left out.
#[test]
fn matches_above_the_object_limit() {
    let tree = id(&EMPTY_TREE);
    let padding = vec![b'x'; OBJECT_LIMIT + 1];
    let large_commit = [commit_object(tree, 1).1, padding.clone()].concat();
    let large_tag = [tag_object("commit", tree, 1).1, padding.clone()].concat();
    for (large, leads) in [
        ((Kind::Blob, padding), false),
        ((Kind::Commit, large_commit), true),
        ((Kind::Tag, large_tag), true),
    ] {
        let (repo, _) = repo_with_tree();
        store_loose(&repo, &large);
        let short = id(&large).to_string()[..4].to_owned();
        let alone = if leads {
            ReaderError::ObjectTooLarge
        } else {
            ReaderError::NonCommitRevision
        };
        assert_eq!(resolve(&repo, &short), Err(alone));
        let commit = neighbor(tree, id(&large));
        store_loose(&repo, &commit);
        let expected = if leads {
            Err(ReaderError::ObjectTooLarge)
        } else {
            Ok(id(&commit))
        };
        assert_eq!(resolve(&repo, &short), expected);
    }
}

// SR-28, T-14: what cannot be read could be a second match.
#[test]
fn damage_never_leaves_a_single_match() {
    let tree = id(&EMPTY_TREE);
    let make = |n| commit_object(tree, n);
    let [commit, blob] = colliding(4, make, blob_object);
    let short = id(&commit).to_string()[..4].to_owned();
    let unavailable = || Err(ReaderError::Layout(LayoutError::Unavailable));
    let start = || {
        let (repo, _) = repo_with_tree();
        store_loose(&repo, &commit);
        assert_eq!(resolve(&repo, &short), Ok(id(&commit)));
        repo
    };

    let repo = start();
    store_loose(&repo, &blob);
    let path = repo.loose_path(id(&blob));
    fs::write(&path, b"damaged").unwrap();
    assert_eq!(resolve(&repo, &short), Err(ReaderError::InvalidObject));
    fs::remove_file(&path).unwrap();
    symlink(repo.loose_path(id(&commit)), &path).unwrap();
    assert_eq!(resolve(&repo, &short), unavailable());
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(resolve(&repo, &short), unavailable());

    // The other object is in a pack that cannot be used. The short ID of the
    // commit in the loose directory alone would be unique.
    type Damage = fn(&Path, &Path);
    let damages: [(Damage, ReaderError); 5] = [
        (
            |_, index| fs::write(index, b"damaged").unwrap(),
            ReaderError::InvalidPack,
        ),
        (
            |_, index| fs::remove_file(index).unwrap(),
            ReaderError::PackUnavailable,
        ),
        (
            |pack, _| fs::remove_file(pack).unwrap(),
            ReaderError::PackUnavailable,
        ),
        // Git reads every index in the folder, whatever its name.
        (
            |pack, index| {
                fs::rename(index, index.with_file_name("other.idx")).unwrap();
                fs::rename(pack, pack.with_file_name("other.pack")).unwrap();
            },
            ReaderError::PackUnavailable,
        ),
        (
            |pack, _| {
                let folder = pack.parent().unwrap();
                fs::rename(folder, folder.with_file_name("moved")).unwrap();
                symlink("moved", folder).unwrap();
            },
            ReaderError::Layout(LayoutError::Unavailable),
        ),
    ];
    for (damage, expected) in damages {
        let repo = start();
        let (pack, index) = store_packed(&repo, &[&blob]);
        assert_eq!(resolve(&repo, &short), Ok(id(&commit)));
        damage(&pack, &index);
        assert_eq!(resolve(&repo, &short), Err(expected));
    }

    // The folder of the loose objects.
    let repo = Repo::new();
    store_packed(&repo, &[&commit, &EMPTY_TREE]);
    assert_eq!(resolve(&repo, &short), Ok(id(&commit)));
    let folder = repo.git.join("objects").join(&short[..2]);
    let elsewhere = repo.git.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    symlink(&elsewhere, &folder).unwrap();
    assert_eq!(resolve(&repo, &short), unavailable());
    fs::remove_file(&folder).unwrap();
    fs::write(&folder, b"").unwrap();
    assert_eq!(resolve(&repo, &short), unavailable());
}

#[test]
fn names_that_are_not_object_names_are_ignored() {
    let (repo, tree) = repo_with_tree();
    let commit = commit_object(tree, 1);
    store_loose(&repo, &commit);
    let full = id(&commit).to_string();
    let folder = repo.loose_path(id(&commit)).parent().unwrap().to_owned();
    let mut last = full[2..39].to_owned();
    last.push('g');
    for name in [
        "tmp_obj_abcdef",
        &full[2..39],
        &format!("{}0", &full[2..]),
        &last,
        ".DS_Store",
        "é",
    ] {
        fs::write(folder.join(name), b"unrelated").unwrap();
    }
    symlink("missing", folder.join("link")).unwrap();
    for digits in [4, 7, 39] {
        assert_eq!(resolve(&repo, &full[..digits]), Ok(id(&commit)));
    }
}

// SR-31, T-11: going over a limit is an error, not a choice among the first.
#[test]
fn the_number_of_matches_and_entries_is_limited() {
    let (repo, _) = repo_with_tree();
    let folder = repo.git.join("objects/ab");
    fs::create_dir(&folder).unwrap();
    let name = |n: usize| format!("cd{n:036}");
    for n in 0..64 {
        fs::write(folder.join(name(n)), b"damaged").unwrap();
    }
    // All of these are examined.
    assert_eq!(resolve(&repo, "abcd"), Err(ReaderError::InvalidObject));
    fs::write(folder.join(name(64)), b"damaged").unwrap();
    assert_eq!(resolve(&repo, "abcd"), Err(ReaderError::AmbiguousCommitId));
    assert_eq!(resolve(&repo, "abce"), Err(ReaderError::MissingCommitId));

    // The listing includes the two entries for the folder and its parent.
    for n in 65..4094 {
        fs::write(folder.join(name(n)), b"").unwrap();
    }
    assert_eq!(resolve(&repo, "abce"), Err(ReaderError::MissingCommitId));
    fs::write(folder.join("more"), b"").unwrap();
    assert_eq!(resolve(&repo, "abce"), Err(ReaderError::LimitExceeded));

    let (repo, _) = repo_with_tree();
    let mut pack = start_pack(65);
    let entries: Vec<_> = (0..65)
        .map(|n| {
            let id = ObjectId::from_hex(format!("ab{}", name(n)).as_bytes()).unwrap();
            append_entry(&mut pack, id, Header::Blob, b"other")
        })
        .collect();
    write_pack(&repo, pack, &entries);
    assert_eq!(resolve(&repo, "abcd"), Err(ReaderError::AmbiguousCommitId));
    let one = resolve(&repo, format!("ab{}", name(3)).split_at(39).0);
    assert_eq!(one, Err(ReaderError::InvalidPack));
}

/// Two commits that share four digits, and that short ID.
fn twins(tree: ObjectId) -> ([Object; 2], String) {
    let make = |n| commit_object(tree, n);
    let pair = colliding(4, make, |n| commit_object(tree, n + 1_000_000));
    let short = id(&pair[0]).to_string()[..4].to_owned();
    (pair, short)
}

// SR-31, SR-32, T-11: the search shares the budget, deadline and cancellation.
#[test]
fn searches_observe_budgets_deadline_and_cancellation() {
    let (repo, tree) = repo_with_tree();
    let commit = commit_object(tree, 1);
    store_loose(&repo, &commit);
    let short = id(&commit).to_string()[..7].to_owned();
    let folder = repo.loose_path(id(&commit)).parent().unwrap().to_owned();
    for n in 0..200 {
        fs::write(folder.join(format!("junk{n}")), b"").unwrap();
    }
    let (_, index) = store_packed(&repo, &[&blob_object(1)]);
    let run = |budget| budgeted(&repo, short.as_bytes(), budget, &AtomicBool::new(false));
    let (result, checks) = with_capture_clock(usize::MAX, || run(ReadBudget::comparison()));
    assert_eq!(result, Ok(id(&commit)));
    // Each entry of the listing is a checkpoint.
    assert!(checks > 200, "{checks}");
    for expires in 1..checks {
        let (result, _) = with_capture_clock(expires, || run(ReadBudget::comparison()));
        assert_eq!(result, Err(ReaderError::DeadlineExceeded), "{expires}");
    }
    for at in (1..checks).step_by(7) {
        let cancelled = Rc::new(AtomicBool::new(false));
        let flag = Rc::clone(&cancelled);
        let result = with_interrupt(
            at,
            move || flag.store(true, Ordering::Relaxed),
            || {
                budgeted(
                    &repo,
                    short.as_bytes(),
                    ReadBudget::comparison(),
                    &cancelled,
                )
            },
        );
        assert_eq!(result, Err(ReaderError::Cancelled), "{at}");
    }

    let size = |path: &Path| fs::metadata(path).unwrap().len() as usize;
    let files = size(&repo.git.join("config")) + size(&index) + size(&repo.loose_path(id(&commit)));
    let budget = |files, lookups| ReadBudget {
        files,
        lookups,
        ..ReadBudget::comparison()
    };
    assert_eq!(run(budget(files, 1)), Ok(id(&commit)));
    assert_eq!(run(budget(files - 1, 1)), Err(ReaderError::LimitExceeded));
    assert_eq!(run(budget(files, 0)), Err(ReaderError::LimitExceeded));
}

// SR-29, SR-40: Git moves objects between loose files and packs. At no moment
// can that hide one of two matches.
#[test]
fn objects_that_move_during_the_search_are_never_missed() {
    let tree = id(&EMPTY_TREE);
    let ([first, second], short) = twins(tree);
    let (first, second) = (Rc::new(first), Rc::new(second));
    type Move = fn(&Repo, &Object);
    fn remove_pack(files: [PathBuf; 2]) {
        for file in files {
            fs::remove_file(file).unwrap();
        }
    }
    fn packs(repo: &Repo) -> [PathBuf; 2] {
        let mut files: Vec<_> = fs::read_dir(repo.git.join("objects/pack"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        files.sort();
        files.try_into().unwrap()
    }
    // Whether each of the two is in a pack at first.
    fn replace_folder(repo: &Repo, folder: &Path) {
        let other = repo.git.join("objects/new");
        fs::create_dir(&other).unwrap();
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            fs::rename(entry.path(), other.join(entry.file_name())).unwrap();
        }
        fs::rename(folder, repo.git.join("objects/old")).unwrap();
        fs::rename(&other, folder).unwrap();
    }
    let moves: [(&str, [bool; 2], Move); 5] = [
        ("unpack", [false, true], |repo, object| {
            let old = packs(repo);
            store_loose(repo, object);
            remove_pack(old);
        }),
        ("pack", [false, false], |repo, object| {
            store_packed(repo, &[object]);
            fs::remove_file(repo.loose_path(id(object))).unwrap();
        }),
        ("repack", [false, true], |repo, object| {
            let old = packs(repo);
            store_packed(repo, &[object, &blob_object(1)]);
            remove_pack(old);
        }),
        // The folder that was opened is empty, and another one has its name.
        ("replace the packs", [false, true], |repo, _| {
            replace_folder(repo, &repo.git.join("objects/pack"));
        }),
        ("replace the loose folder", [true, false], |repo, object| {
            replace_folder(repo, repo.loose_path(id(object)).parent().unwrap());
        }),
    ];
    for (name, packed, act) in moves {
        let start = || {
            let repo = Repo::new();
            store_loose(&repo, &EMPTY_TREE);
            for (object, packed) in [&first, &second].into_iter().zip(packed) {
                if packed {
                    store_packed(&repo, &[object]);
                } else {
                    store_loose(&repo, object);
                }
            }
            Rc::new(repo)
        };
        let repo = start();
        let (_, checks) = with_capture_clock(usize::MAX, || resolve(&repo, &short));
        let (mut ambiguous, mut changed) = (0, 0);
        for at in 0..checks {
            let repo = start();
            let (inside, object) = (Rc::clone(&repo), Rc::clone(&second));
            let result =
                with_interrupt(at, move || act(&inside, &object), || resolve(&repo, &short));
            match result {
                Err(ReaderError::AmbiguousCommitId) => ambiguous += 1,
                Err(
                    ReaderError::Layout(LayoutError::Unavailable)
                    | ReaderError::PackUnavailable
                    | ReaderError::MissingObject,
                ) => changed += 1,
                other => panic!("{name} at {at}: {other:?}"),
            }
        }
        assert!(
            ambiguous > 0 && changed > 0,
            "{name}: {ambiguous} {changed}"
        );
    }
}

// The search lists the folder again, also when its packs were read before.
#[test]
fn packs_added_during_the_operation_are_seen() {
    let (repo, tree) = repo_with_tree();
    let ([first, second], short) = twins(tree);
    store_packed(&repo, &[&first]);
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let mut resolution =
        Resolution::new(&reader, &cancelled, ReadBudget::comparison(), PARENT_LIMIT).unwrap();
    assert_eq!(
        resolution.resolve(short.as_bytes()).unwrap().commit,
        id(&first)
    );
    store_packed(&repo, &[&second]);
    assert_eq!(
        resolution.resolve(short.as_bytes()),
        Err(ReaderError::AmbiguousCommitId)
    );
}

// Git never searches objects when a reference has the name.
#[test]
fn an_exact_reference_wins_over_a_short_id() {
    let (repo, tree) = repo_with_tree();
    let commit = commit_object(tree, 1);
    store_loose(&repo, &commit);
    let root = write_commit(&repo, tree, &[], "root", 1);
    let tip = write_commit(&repo, tree, &[root], "tip", 1);
    let full = id(&commit).to_string();
    let short = &full[..7];
    let tip_name = tip.to_string();
    for namespace in ["heads", "tags", "remotes"] {
        let name = format!("refs/{namespace}/{short}");
        write_ref(&repo, &name, tip_name.as_bytes());
        assert_eq!(resolve(&repo, short), Ok(tip));
        assert_eq!(resolve(&repo, format!("{short}~1")), Ok(root));
        assert_eq!(resolve(&repo, &full[..8]), Ok(id(&commit)));
        fs::remove_file(repo.git.join(&name)).unwrap();
        write_ref(&repo, "packed-refs", format!("{tip} {name}\n").as_bytes());
        assert_eq!(resolve(&repo, short), Ok(tip));
        fs::remove_file(repo.git.join("packed-refs")).unwrap();
    }
    write_ref(&repo, &format!("refs/heads/{short}"), tip_name.as_bytes());
    write_ref(&repo, &format!("refs/tags/{short}"), tip_name.as_bytes());
    assert_eq!(resolve(&repo, short), Err(ReaderError::AmbiguousRevision));
    fs::remove_file(repo.git.join(format!("refs/tags/{short}"))).unwrap();
    // A damaged reference is an error too.
    write_ref(&repo, &format!("refs/heads/{short}"), b"damaged");
    assert_eq!(resolve(&repo, short), Err(ReaderError::InvalidRevision));
    // A name of 40 digits is always an object ID.
    write_ref(&repo, &format!("refs/heads/{full}"), tip_name.as_bytes());
    assert_eq!(resolve(&repo, &full), Ok(id(&commit)));
    assert_eq!(resolve(&repo, format!("{full}~0")), Ok(id(&commit)));
}

// Git also takes these for a short name. Between does not support them, and
// must not take an object instead.
#[test]
fn references_in_other_places_are_not_passed_over() {
    let (repo, tree) = repo_with_tree();
    let commit = commit_object(tree, 1);
    store_loose(&repo, &commit);
    let short = &id(&commit).to_string()[..7];
    for place in [short.to_owned(), format!("refs/{short}")] {
        write_ref(&repo, &place, id(&commit).to_string().as_bytes());
        assert_eq!(resolve(&repo, short), Err(ReaderError::AmbiguousRevision));
        fs::remove_file(repo.git.join(place)).unwrap();
        assert_eq!(resolve(&repo, short), Ok(id(&commit)));
    }
    for name in [
        format!("refs/{short}"),
        format!("refs/remotes/{short}/HEAD"),
    ] {
        let line = format!("{} {name}\n", id(&commit));
        write_ref(&repo, "packed-refs", line.as_bytes());
        assert_eq!(resolve(&repo, short), Err(ReaderError::AmbiguousRevision));
    }
}

/// `octopus` has the parents `left`, `right` and `other`, which is a root.
struct Graph {
    repo: Repo,
    root: ObjectId,
    left: [ObjectId; 2],
    right: ObjectId,
    other: ObjectId,
    octopus: ObjectId,
    tip: ObjectId,
}

fn graph() -> Graph {
    let (repo, tree) = repo_with_tree();
    let commit = |parents: &[ObjectId], name: &str| write_commit(&repo, tree, parents, name, 1);
    let root = commit(&[], "root");
    let first = commit(&[root], "first");
    let second = commit(&[first], "second");
    let right = commit(&[root], "right");
    let other = commit(&[], "other");
    let octopus = commit(&[second, right, other], "octopus");
    let tip = commit(&[octopus], "tip");
    write_ref(&repo, "refs/heads/main", tip.to_string().as_bytes());
    write_ref(&repo, "HEAD", b"ref: refs/heads/main\n");
    Graph {
        repo,
        root,
        left: [first, second],
        right,
        other,
        octopus,
        tip,
    }
}

#[test]
fn steps_follow_the_parents_from_left_to_right() {
    let graph = graph();
    let inner = tag(&graph.repo, "commit", graph.tip);
    let outer = tag(&graph.repo, "tag", inner);
    write_ref(&graph.repo, "refs/tags/v1.2", outer.to_string().as_bytes());
    let full = graph.tip.to_string();
    let [first, second] = graph.left;
    for name in [
        "HEAD",
        "@",
        "main",
        "refs/heads/main",
        "v1.2",
        &full,
        &full[..9],
    ] {
        for (steps, expected) in [
            ("", graph.tip),
            ("~0", graph.tip),
            ("^0", graph.tip),
            ("~0^0~0", graph.tip),
            ("~", graph.octopus),
            ("^", graph.octopus),
            ("~1", graph.octopus),
            ("^1", graph.octopus),
            ("~01", graph.octopus),
            ("~2", second),
            ("~~", second),
            ("^^", second),
            ("~1^1", second),
            ("~^2", graph.right),
            ("^^3", graph.other),
            ("~3", first),
            ("~2~1", first),
            ("~4", graph.root),
            ("^^2~1", graph.root),
            ("~1^2^", graph.root),
            ("~00000000000000000000000000004", graph.root),
        ] {
            let revision = format!("{name}{steps}");
            assert_eq!(resolve(&graph.repo, &revision), Ok(expected), "{revision}");
        }
        for steps in ["~5", "^2", "^^4", "~1^3~1", "~4^", "~4^2", "~4294967295"] {
            let revision = format!("{name}{steps}");
            let result = resolve(&graph.repo, &revision);
            assert_eq!(result, Err(ReaderError::MissingAncestor), "{revision}");
        }
    }
}

#[test]
fn everything_else_after_a_name_is_refused() {
    let repo = graph().repo;
    for revision in [
        "HEAD^{commit}",
        "HEAD^{}",
        "HEAD^{/tip}",
        "HEAD~1^{tree}",
        "HEAD@{0}",
        "HEAD@{1}~1",
        "@{0}",
        "@{-1}",
        "@{upstream}",
        "main@{0}^",
        "HEAD:file",
        "HEAD~1:file",
        ":file",
        ":/tip",
        "HEAD..main",
        "HEAD~1..main",
        "HEAD...main",
        "HEAD^!",
        "HEAD^@",
        "HEAD^-",
        "HEAD^-1",
        "HEAD~-1",
        "HEAD~+1",
        "HEAD~1 ",
        "HEAD~ 1",
        "HEAD~1x",
        "HEAD~x",
        "HEAD~1\n",
        "HEAD~١",
        "~1",
        "^HEAD",
        "^",
        "~",
        "INDEX",
        "WORK",
        "INDEX~0",
        "INDEX^",
        "WORK~1",
        "WORK^0",
    ] {
        let result = resolve(&repo, revision);
        assert_eq!(result, Err(ReaderError::InvalidRevision), "{revision:?}");
    }
    // The limit on a name includes its steps.
    let long = |length: usize| format!("HEAD{}", "~0".repeat(length));
    assert!(resolve(&repo, long(510)).is_ok());
    assert_eq!(resolve(&repo, long(511)), Err(ReaderError::InvalidRevision));
}

// SR-31, T-11: other parents, and history behind the result, are not read.
#[test]
fn steps_read_only_the_commits_on_the_way() {
    let (repo, tree) = repo_with_tree();
    let missing = ObjectId::from_hex(b"1111111111111111111111111111111111111111").unwrap();
    let old = write_commit(&repo, tree, &[missing], "old", 1);
    let middle = write_commit(&repo, tree, &[missing, old], "middle", 1);
    let tip = write_commit(&repo, tree, &[middle, missing], "tip", 1);
    write_ref(&repo, "HEAD", tip.to_string().as_bytes());
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let read = |revision: &str, lookups, edges| {
        let budget = ReadBudget {
            lookups,
            ..ReadBudget::comparison()
        };
        let mut resolution = Resolution::new(&reader, &cancelled, budget, edges).unwrap();
        let result = resolution.resolve(revision.as_bytes());
        (
            result.map(|endpoint| endpoint.commit),
            resolution.commits.len(),
        )
    };
    assert_eq!(read("HEAD~1^2", 3, 5), (Ok(old), 3));
    assert_eq!(read("HEAD~1^2", 2, 5).0, Err(ReaderError::LimitExceeded));
    assert_eq!(read("HEAD~1^2", 3, 4).0, Err(ReaderError::LimitExceeded));
    assert_eq!(read("HEAD~2", 9, 9), (Err(ReaderError::MissingObject), 2));
    assert_eq!(read("HEAD^3", 9, 9), (Err(ReaderError::MissingAncestor), 1));
    // A number that no history reaches is refused before anything is read.
    for number in ["4294967296", "999999999999999999999999999999"] {
        for revision in [format!("HEAD~{number}"), format!("HEAD^{number}")] {
            assert_eq!(
                read(&revision, 9, 9),
                (Err(ReaderError::MissingAncestor), 0)
            );
        }
    }
    // The walk ends with the history.
    let history = chain(&repo, &[], 5, "history", 1);
    let revision = format!("{}~4000000000", history[4]);
    assert_eq!(
        read(&revision, 5, 5),
        (Err(ReaderError::MissingAncestor), 5)
    );

    let mut resolution =
        Resolution::new(&reader, &cancelled, ReadBudget::comparison(), PARENT_LIMIT).unwrap();
    let revision = format!("{}~4", history[4]);
    let start = resolution.resolve(revision.as_bytes()).unwrap();
    assert_eq!(start.commit, history[0]);
    // Nothing is left to read, so only the steps themselves can notice.
    cancelled.store(true, Ordering::Relaxed);
    assert_eq!(
        resolution.step(history[4], Step::Ancestor(4)),
        Err(ReaderError::Cancelled)
    );
}

#[test]
fn a_parent_that_is_not_a_commit_is_an_error() {
    let (repo, tree) = repo_with_tree();
    let blob = repo.write_object(Kind::Blob, b"fixture");
    let tip = write_commit(&repo, tree, &[blob], "tip", 1);
    assert_eq!(
        resolve(&repo, format!("{tip}~1")),
        Err(ReaderError::InvalidObject)
    );
}

// These files change what a parent is in Git.
#[test]
fn steps_are_refused_in_shallow_and_grafted_history() {
    let graph = graph();
    let cancelled = AtomicBool::new(false);
    let reader = graph.repo.open().unwrap();
    for path in ["shallow", "info/grafts"] {
        write_ref(&graph.repo, path, b"");
        for steps in ["~1", "^", "^2", "~0~1", "^0^1", "~5"] {
            let revision = format!("HEAD{steps}");
            let refused = Err(ReaderError::UnsupportedHistory);
            assert_eq!(resolve(&graph.repo, &revision), refused, "{revision}");
            let result = direct(&reader, b"HEAD", revision.as_bytes());
            assert_eq!(result.unwrap_err(), ReaderError::UnsupportedHistory);
            for local in [b"INDEX".as_slice(), b"WORK"] {
                let result = SnapshotOwner::new(
                    graph.repo.open().unwrap(),
                    revision.as_bytes(),
                    local,
                    None,
                    &cancelled,
                );
                assert_eq!(result.unwrap_err(), ReaderError::UnsupportedHistory);
            }
        }
        for steps in ["", "~0", "^0", "~0^0"] {
            assert_eq!(resolve(&graph.repo, format!("HEAD{steps}")), Ok(graph.tip));
        }
        let short = &graph.tip.to_string()[..8];
        assert_eq!(resolve(&graph.repo, short), Ok(graph.tip));
        fs::remove_file(graph.repo.git.join(path)).unwrap();
    }
}

// SR-25: objects come from the common directory, and `HEAD` from the worktree.
#[test]
fn linked_worktrees_support_the_same_names() {
    let graph = graph();
    let worktree = Fixture::new();
    let git = graph.repo.git.join("worktrees/linked");
    fs::create_dir_all(&git).unwrap();
    let pointer = worktree.0.join(".git");
    fs::write(&pointer, format!("gitdir: {}\n", git.display())).unwrap();
    fs::write(git.join("commondir"), b"../..\n").unwrap();
    fs::write(git.join("gitdir"), pointer.as_os_str().as_encoded_bytes()).unwrap();
    fs::write(git.join("HEAD"), graph.octopus.to_string()).unwrap();
    let packed = commit_object(graph.tip, 1);
    store_packed(&graph.repo, &[&packed]);
    let reader = RepositoryReader::new(
        RepositoryLayout::authorize(RepositoryGrants {
            worktree: &worktree.0,
            git_dir: Some(&git),
            common_dir: Some(&graph.repo.git),
        })
        .unwrap(),
    )
    .unwrap();
    let resolve = |revision: &str| {
        direct(&reader, revision.as_bytes(), b"HEAD").map(|result| result.requested_base.commit)
    };
    assert_eq!(resolve("@^2"), Ok(graph.right));
    assert_eq!(resolve("main~1"), Ok(graph.octopus));
    let short = &graph.right.to_string()[..7];
    assert_eq!(resolve(short), Ok(graph.right));
    assert_eq!(resolve(&id(&packed).to_string()[..7]), Ok(id(&packed)));
    // Git looks for a reference outside `refs` in either directory.
    fs::write(git.join(short), b"").unwrap();
    assert_eq!(resolve(short), Err(ReaderError::AmbiguousRevision));
    fs::remove_file(git.join(short)).unwrap();
    fs::write(graph.repo.git.join(short), b"").unwrap();
    assert_eq!(resolve(short), Err(ReaderError::AmbiguousRevision));
    fs::remove_file(graph.repo.git.join(short)).unwrap();
    fs::write(git.join("shallow"), b"").unwrap();
    assert_eq!(resolve("HEAD~1"), Err(ReaderError::UnsupportedHistory));
    assert_eq!(resolve("HEAD~0"), Ok(graph.octopus));
}

// SR-27, SR-29, T-07: a replaced folder of loose objects gives the same commit
// or an error, and an online-only one is not opened.
#[test]
fn the_searched_folder_is_opened_without_following_links() {
    let (repo, tree) = repo_with_tree();
    let commit = commit_object(tree, 1);
    store_loose(&repo, &commit);
    let short = id(&commit).to_string()[..7].to_owned();
    let folder = repo.loose_path(id(&commit)).parent().unwrap().to_owned();
    let moved = repo.git.join("moved");
    let name = folder.file_name().unwrap().to_owned();
    let count = Rc::new(Cell::new(0));
    let (seen, counted) = (name.clone(), Rc::clone(&count));
    let result = with_race_points(
        move |_, name| counted.set(counted.get() + usize::from(name == seen)),
        || resolve(&repo, &short),
    );
    assert_eq!(result, Ok(id(&commit)));
    let points = count.get();
    // The search opens the folder, and then the lookup of the object does.
    assert!(points >= 2);
    for point in 0..points {
        let (seen, from, to) = (name.clone(), folder.clone(), moved.clone());
        let mut reached = 0;
        let result = with_race_points(
            move |_, name| {
                if name == seen {
                    if reached == point {
                        fs::rename(&from, &to).unwrap();
                        symlink(&to, &from).unwrap();
                    }
                    reached += 1;
                }
            },
            || resolve(&repo, &short),
        );
        assert_eq!(result, Err(ReaderError::Layout(LayoutError::Unavailable)));
        fs::remove_file(&folder).unwrap();
        fs::rename(&moved, &folder).unwrap();
    }
    #[cfg(target_vendor = "apple")]
    {
        use crate::repository::unix::race::with_online_only;
        use std::os::unix::fs::MetadataExt;
        let inode = fs::metadata(&folder).unwrap().ino();
        let result = with_online_only(inode, || resolve(&repo, &short));
        assert_eq!(result, Err(ReaderError::Layout(LayoutError::OnlineOnly)));
    }
}

#[test]
fn errors_do_not_repeat_the_name() {
    let (repo, _) = repo_with_tree();
    let error = resolve(&repo, "abcdef0123").unwrap_err();
    assert_eq!(error, ReaderError::MissingCommitId);
    assert!(!format!("{error} {error:?}").contains("abcdef"));
}
