use super::*;
use crate::repository::CapturedContent;

fn id(n: usize) -> ObjectId {
    let mut bytes = [1; 20];
    bytes[..8].copy_from_slice(&(n as u64).to_be_bytes());
    ObjectId::from_bytes_or_panic(&bytes)
}

fn position(n: usize) -> Position {
    let side = [SnapshotSide::Base, SnapshotSide::Target][n % 2];
    (format!("{:03}", n / 2).into_bytes(), side)
}

// SR-31, T-14: what is kept depends on the entries only, not on the order in
// which their content arrives, and the store never exceeds its limit.
#[test]
fn retained_content_is_a_prefix_whatever_the_insertion_order() {
    let mut state = 7u64;
    let mut random = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (state >> 33) as usize % bound
    };
    let mut closed = 0;
    for _ in 0..2000 {
        let objects = 1 + random(8);
        let sizes: Vec<_> = (0..objects).map(|_| random(5)).collect();
        let entries: Vec<_> = (0..random(20)).map(|_| random(objects)).collect();
        let limit = random(20);

        let mut expected = BTreeSet::new();
        let mut total = 0;
        for &object in &entries {
            if !expected.contains(&id(object)) {
                total += sizes[object];
                if total > limit {
                    closed += 1;
                    break;
                }
                expected.insert(id(object));
            }
        }
        let mut order: Vec<_> = (0..entries.len()).collect();
        for n in (1..order.len()).rev() {
            order.swap(n, random(n + 1));
        }
        let mut store = ContentStore::new(limit, None);
        for n in order {
            store.insert(position(n), id(entries[n]), vec![0; sizes[entries[n]]]);
            let held: usize = store.stored.values().map(|s| s.bytes.len()).sum();
            assert!(held == store.total && held <= limit);
            assert_eq!(store.order.len(), store.stored.len());
        }
        assert_eq!(
            store.stored.keys().copied().collect::<BTreeSet<_>>(),
            expected
        );
    }
    assert!(closed > 100);
}

fn listing(entries: &[(&str, usize, CapturedEntryKind)]) -> Vec<Identity> {
    entries
        .iter()
        .map(|&(path, n, kind)| Identity {
            path: path.as_bytes().to_vec(),
            id: id(n),
            kind,
        })
        .collect()
}

// M2-01: path, kind and object ID must all be equal.
#[test]
fn unchanged_means_equal_path_kind_and_id() {
    use CapturedEntryKind::*;
    let base = listing(&[("a", 1, Regular), ("b", 2, Regular), ("c", 3, Regular)]);
    let target = listing(&[
        ("a", 1, Regular),
        ("b", 2, Executable),
        ("c", 4, Regular),
        ("d", 1, Regular),
    ]);
    let cancelled = AtomicBool::new(false);
    let budget = ReadBudget::comparison();
    let (old, new) = differences(&base, &target, &cancelled, &budget).unwrap();
    assert!(old == base[1..] && new == target[1..]);
    cancelled.store(true, Ordering::Relaxed);
    assert!(differences(&base, &target, &cancelled, &budget).is_err());
}

// SR-40, T-11: a generation shares verified bytes instead of copying them.
#[test]
fn objects_and_generations_share_one_copy() {
    let repo = super::super::tests::Repo::new();
    let blob = repo.write_object(Kind::Blob, b"shared");
    let staged = |paths: &[&[u8]]| {
        let entries: Vec<_> = paths
            .iter()
            .map(|p| (0o100644, blob, *p, 0, None))
            .collect();
        std::fs::write(
            repo.git.join("index"),
            index::tests::index(2, &entries, b""),
        )
        .unwrap();
    };
    staged(&[b"a", b"b"]);
    let work = repo.git.parent().unwrap().join("w");
    std::fs::write(&work, b"shared").unwrap();
    let cancelled = AtomicBool::new(false);
    let reader = repo.open().unwrap();
    let mut owner = SnapshotOwner::new(reader, b"INDEX", b"WORK", None, &cancelled).unwrap();
    let copies = |owner: &SnapshotOwner| {
        let snapshot = owner.current();
        let entries = snapshot.base().iter().chain(snapshot.target());
        entries
            .map(|entry| Arc::clone(entry.shared_bytes().unwrap()))
            .collect::<Vec<_>>()
    };
    let first = copies(&owner);
    assert_eq!(first.len(), 3);
    std::fs::remove_file(repo.loose_path(blob)).unwrap();
    staged(&[b"b", b"c"]);
    assert_eq!(owner.refresh(1, &cancelled), Ok(2));
    let second = copies(&owner);
    assert_eq!(second.len(), 3);
    for copy in first.iter().chain(&second) {
        assert!(Arc::ptr_eq(copy, &first[0]));
    }
}

// SR-31, T-14: nothing is loaded for a comparison that cannot be listed. The
// count pairs renames exactly as the manifest does, so 2,001 differing pairs of
// paths can still be 2,000 changed files.
#[test]
fn unlisted_comparisons_load_nothing() {
    let repo = super::super::tests::Repo::new();
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let blob = repo.write_object(Kind::Blob, b"content");
    let moved = repo.write_object(Kind::Blob, b"moved");
    for (added, captured) in [(MAX_LISTED_FILES - 1, true), (MAX_LISTED_FILES, false)] {
        let file = |path: String, id| Identity {
            path: path.into_bytes(),
            id,
            kind: CapturedEntryKind::Regular,
        };
        let base = vec![file("old-name".into(), moved)];
        let mut target: Vec<_> = (0..added).map(|n| file(format!("f{n:04}"), blob)).collect();
        target.push(file("new-name".into(), moved));
        target.sort_by(|a, b| a.path.cmp(&b.path));
        let store = ContentStore::new(1024, None);
        let mut budget = ReadBudget::comparison();
        budget.lookups = if captured { 2 } else { 0 };
        let (base, target) = load(&reader, base, target, store, &cancelled, &mut budget).unwrap();
        let manifest = DiffManifest::from_entries(1, &base, &target, &cancelled).unwrap();
        assert_eq!(manifest.changes().len(), added + 1);
        for entry in base.iter().chain(&target) {
            assert_eq!(entry.content() != CapturedContent::NotCaptured, captured);
        }
    }
}

// SR-28, SR-38: an oversized object is accepted only where a blob is expected.
#[test]
fn oversized_objects_of_another_kind_are_errors() {
    let repo = super::super::tests::Repo::new();
    let reader = repo.open().unwrap();
    let cancelled = AtomicBool::new(false);
    let body = vec![b'x'; OBJECT_LIMIT + 1];
    for (kind, accepted) in [(Kind::Blob, true), (Kind::Tag, false)] {
        let entry = Identity {
            path: b"file".to_vec(),
            id: repo.write_object(kind, &body),
            kind: CapturedEntryKind::Regular,
        };
        let store = ContentStore::new(1024, None);
        let mut budget = ReadBudget::comparison();
        let result = load(&reader, vec![], vec![entry], store, &cancelled, &mut budget);
        match result {
            Ok((_, target)) => {
                assert!(accepted);
                assert_eq!(target[0].content(), CapturedContent::NotCaptured);
            }
            Err(error) => assert!(!accepted && error == ReaderError::InvalidObject),
        }
    }
}
