//! US-023: comparisons whose cost and failures follow the change, not the
//! repository. Every case goes through the authorized dispatcher.
use super::diff::*;
use super::*;
use serde_json::json;

const LIMIT: usize = 4 * 1024 * 1024;
const FILE: u32 = 0o100644;

fn blob_id(bytes: &[u8]) -> ObjectId {
    gix_object::compute_hash(gix_hash::Kind::Sha1, Kind::Blob, bytes).unwrap()
}

fn stage(repo: &Repo, entries: &[(u32, ObjectId, &[u8])]) {
    let entries: Vec<_> = entries
        .iter()
        .map(|(mode, id, path)| (*mode, *id, *path, 0, None))
        .collect();
    fs::write(repo.git.join("index"), index(2, &entries, b"")).unwrap();
}

/// All six comparisons of two commits, the index and the working copy.
fn owners(repo: &Repo, base: ObjectId, tip: ObjectId) -> Vec<(SnapshotOwner, bool)> {
    let (base, tip) = (base.to_string(), tip.to_string());
    let (base, tip) = (base.as_bytes(), tip.as_bytes());
    [
        (base, tip, false),
        (tip, base, true),
        (base, b"INDEX", false),
        (b"INDEX", base, true),
        (base, b"WORK", false),
        (b"WORK", base, true),
    ]
    .into_iter()
    .map(|(old, new, reversed)| {
        let owner = SnapshotOwner::new(
            repo.open().unwrap(),
            old,
            new,
            Some(ComparisonMode::Direct),
            &AtomicBool::new(false),
        );
        (owner.expect("comparison captured"), reversed)
    })
    .collect()
}

// M1-07, SR-31: content that is equal on both sides is neither read nor needed.
#[test]
fn unchanged_objects_are_never_read() {
    let repo = Repo::new();
    let old = repo.write_object(Kind::Blob, b"old\n");
    let new = repo.write_object(Kind::Blob, b"new\n");
    let same = repo.write_object(Kind::Blob, b"same\n");
    let entries = |id| [(FILE, b"file".as_slice(), id), (FILE, b"same", same)];
    let base = make_commit(&repo, &entries(old), &[]);
    let tip = make_commit(&repo, &entries(new), &[base]);
    stage(&repo, &[(FILE, new, b"file"), (FILE, same, b"same")]);
    fs::write(root(&repo).join("file"), b"new\n").unwrap();
    fs::write(root(&repo).join("same"), b"same\n").unwrap();
    // Corrupt, then missing: either would fail a capture that reads it.
    fs::write(repo.loose_path(same), b"not an object").unwrap();
    for missing in [false, true] {
        if missing {
            fs::remove_file(repo.loose_path(same)).unwrap();
        }
        for (owner, reversed) in owners(&repo, base, tip) {
            let (manager, token, _) = redeemed(owner, SCOPES, limits(), 1);
            let id = manager.comparison_id.clone();
            let list = files(&manager, &token, &id, 1);
            assert_eq!(list.as_array().unwrap().len(), 1);
            let detail = selected_detail(&manager, &token, &id, 1, "f1");
            let (before, after) = if reversed {
                ("new", "old")
            } else {
                ("old", "new")
            };
            assert_eq!(reconstructed(&detail, before), b"old\n");
            assert_eq!(reconstructed(&detail, after), b"new\n");
            for side in [SnapshotSide::Base, SnapshotSide::Target] {
                assert_eq!(
                    manager.dispatch(&token, entry(&id, 1, side, b"same")),
                    Err(DENIED)
                );
            }
        }
    }
}

// M1-04, M1-07: an equal tree at the same path is skipped without being read.
// The same tree at a different path is a change and must be walked.
#[test]
fn identical_subtrees_are_not_read_but_moved_ones_are() {
    let repo = Repo::new();
    let leaf = repo.write_object(Kind::Blob, b"leaf\n");
    let leaf_tree = [b"100644 leaf\0".as_slice(), leaf.as_slice()].concat();
    let subtree = repo.write_object(Kind::Tree, &leaf_tree);
    let old = repo.write_object(Kind::Blob, b"old\n");
    let new = repo.write_object(Kind::Blob, b"new\n");
    let base = make_commit(
        &repo,
        &[(0o40000, b"dir", subtree), (FILE, b"file", old)],
        &[],
    );
    let tip = make_commit(
        &repo,
        &[(0o40000, b"dir", subtree), (FILE, b"file", new)],
        &[],
    );
    let moved = make_commit(
        &repo,
        &[(FILE, b"file", old), (0o40000, b"moved", subtree)],
        &[],
    );
    let compare = |tip: ObjectId| {
        SnapshotOwner::new(
            repo.open().unwrap(),
            base.to_string().as_bytes(),
            tip.to_string().as_bytes(),
            Some(ComparisonMode::Direct),
            &AtomicBool::new(false),
        )
    };
    let (manager, token, _) = redeemed(compare(moved).unwrap(), SCOPES, limits(), 1);
    let list = files(&manager, &token, &manager.comparison_id, 1);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["change"], "renamed");
    assert_eq!(list[0]["oldPath"], encode_hex(b"dir/leaf"));
    assert_eq!(list[0]["newPath"], encode_hex(b"moved/leaf"));
    fs::remove_file(repo.loose_path(subtree)).unwrap();
    let (manager, token, _) = redeemed(compare(tip).unwrap(), SCOPES, limits(), 1);
    let list = files(&manager, &token, &manager.comparison_id, 1);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["newPath"], encode_hex(b"file"));
    assert_eq!(compare(moved).unwrap_err(), ReaderError::MissingObject);
}

// ADR 0022, T-14: an unchanged large file is irrelevant. A changed one affects
// only its own detail, and equal identities still give a metadata result.
#[test]
fn files_above_the_object_limit_affect_only_their_own_detail() {
    let repo = Repo::new();
    let large = |byte| vec![byte; LIMIT + 1];
    let write = |bytes: &[u8]| repo.write_object(Kind::Blob, bytes);
    let same = write(&large(b's'));
    let (old, new) = (write(&large(b'a')), write(&large(b'b')));
    let exact = vec![b'e'; LIMIT];
    let exact_id = write(&exact);
    let (small_old, small_new) = (write(b"old\n"), write(b"new\n"));
    let moved = write(&large(b'm'));
    let base = make_commit(
        &repo,
        &[
            (FILE, b"changed", old),
            (FILE, b"grown", small_old),
            (FILE, b"mode", same),
            (FILE, b"moved-from", moved),
            (FILE, b"same", same),
            (FILE, b"small", small_old),
        ],
        &[],
    );
    let after: [(u32, &[u8], ObjectId, &[u8]); 7] = [
        (FILE, b"changed", new, &large(b'b')),
        (FILE, b"exact", exact_id, &exact),
        (FILE, b"grown", new, &large(b'b')),
        (0o100755, b"mode", same, &large(b's')),
        (FILE, b"moved-to", moved, &large(b'm')),
        (FILE, b"same", same, &large(b's')),
        (FILE, b"small", small_new, b"new\n"),
    ];
    let tip = make_commit(
        &repo,
        &after.map(|(mode, path, id, _)| (mode, path, id)),
        &[],
    );
    stage(&repo, &after.map(|(mode, path, id, _)| (mode, id, path)));
    for (mode, path, _, bytes) in after {
        use std::os::unix::fs::PermissionsExt;
        let path = root(&repo).join(std::str::from_utf8(path).unwrap());
        fs::write(&path, bytes).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }
    for (owner, reversed) in owners(&repo, base, tip) {
        let (manager, token, _) = redeemed(owner, SCOPES, limits(), 1);
        let id = manager.comparison_id.clone();
        let list = files(&manager, &token, &id, 1);
        assert_eq!(list.as_array().unwrap().len(), 6);
        assert_eq!(file(&list, b"moved-to")["change"], "renamed");
        for (path, kind) in [
            (b"changed".as_slice(), "closed"),
            (b"exact", "closed"),
            (b"grown", "closed"),
            (b"mode", "metadata"),
            (b"moved-to", "metadata"),
            (b"small", "text"),
        ] {
            let detail = selected_detail(&manager, &token, &id, 1, selection(&list, path));
            assert_eq!(detail["kind"], kind, "{}", String::from_utf8_lossy(path));
            let closed = &file(&list, path)["closed"];
            if kind == "closed" {
                assert_eq!((closed, &detail["reason"]), (&json!("large"), closed));
                assert_eq!(detail["openable"], path == b"exact");
            } else {
                assert!(closed.is_null());
            }
        }
        // Content that was not captured is an error, never an empty file.
        let (old_side, new_side) = if reversed {
            (SnapshotSide::Target, SnapshotSide::Base)
        } else {
            (SnapshotSide::Base, SnapshotSide::Target)
        };
        let read = |side, path| manager.dispatch(&token, entry(&id, 1, side, path));
        assert_eq!(entry_bytes(read(old_side, b"grown").unwrap()), b"old\n");
        for path in [
            b"changed".as_slice(),
            b"exact",
            b"grown",
            b"mode",
            b"moved-to",
        ] {
            assert!(!matches!(read(new_side, path), Ok(_) | Err(DENIED)));
        }
    }
}

// ADR 0022: unchanged files do not consume object lookups.
#[test]
fn more_files_than_object_lookups_can_be_compared() {
    const FILES: usize = 17_000;
    let repo = Repo::new();
    let names: Vec<_> = (0..FILES).map(|n| format!("file-{n:05}")).collect();
    let (old, new) = (blob_id(b"old\n"), blob_id(b"new\n"));
    let mut entries: Vec<_> = names.iter().map(|n| (FILE, n.as_bytes(), old)).collect();
    repo.write_object(Kind::Blob, b"old\n");
    repo.write_object(Kind::Blob, b"new\n");
    let base = make_commit(&repo, &entries, &[]);
    entries[FILES / 2].2 = new;
    let tip = make_commit(&repo, &entries, &[]);
    let staged: Vec<_> = entries
        .iter()
        .map(|&(mode, path, id)| (mode, id, path))
        .collect();
    stage(&repo, &staged);
    for target in [tip.to_string().as_bytes(), b"INDEX"] {
        let owner = SnapshotOwner::new(
            repo.open().unwrap(),
            base.to_string().as_bytes(),
            target,
            Some(ComparisonMode::Direct),
            &AtomicBool::new(false),
        );
        let (manager, token, _) = redeemed(owner.unwrap(), SCOPES, limits(), 1);
        let id = manager.comparison_id.clone();
        let list = files(&manager, &token, &id, 1);
        assert_eq!(list.as_array().unwrap().len(), 1);
        assert_eq!(
            selected_detail(&manager, &token, &id, 1, "f1")["kind"],
            "text"
        );
    }
}

// SR-31, T-14: the total stays true up to the listing limit of both sides.
#[test]
fn every_difference_is_counted_up_to_the_listing_limits() {
    for per_side in [5_000, 32_768] {
        let repo = Repo::new();
        let blob = |bytes: &[u8]| repo.write_object(Kind::Blob, bytes);
        let (old, new) = (blob(b"old\n"), blob(b"new\n"));
        let side = |prefix: &str, id| {
            let names: Vec<_> = (0..per_side).map(|n| format!("{prefix}{n:05}")).collect();
            let entries: Vec<_> = names.iter().map(|n| (FILE, n.as_bytes(), id)).collect();
            make_commit(&repo, &entries, &[])
        };
        let (base, tip) = (side("a", old), side("b", new));
        let owner = SnapshotOwner::new(
            repo.open().unwrap(),
            base.to_string().as_bytes(),
            tip.to_string().as_bytes(),
            Some(ComparisonMode::Direct),
            &AtomicBool::new(false),
        );
        let (manager, token, _) = redeemed(owner.unwrap(), SCOPES, limits(), 1);
        let id = manager.comparison_id.clone();
        let result = json_response(manager.dispatch(&token, page(&id, 1, 0)).unwrap());
        assert_eq!(result["result"]["listed"], false);
        assert_eq!(result["result"]["total"], 2 * per_side);
        assert_eq!(result["result"]["files"], json!([]));
        assert_eq!(manager.dispatch(&token, detail(&id, 1, "f1")), Err(DENIED));
    }
}

// M1-05, T-14: size and time are not evidence. The index claims exactly the
// size and time of the edited file, and a refresh sees a same-size, same-time edit.
#[test]
fn working_edits_with_matching_size_and_time_are_detected() {
    let repo = Repo::new();
    let path = root(&repo).join("file");
    let time = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let write = |bytes: &[u8]| {
        fs::write(&path, bytes).unwrap();
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(time).unwrap();
    };
    let staged = repo.write_object(Kind::Blob, b"AAAA");
    let mut bytes = index(2, &[(FILE, staged, b"file", 0, None)], b"");
    let seconds = 1_000_000_000u32.to_be_bytes();
    bytes[12 + 8..12 + 12].copy_from_slice(&seconds);
    bytes[12 + 36..12 + 40].copy_from_slice(&4u32.to_be_bytes());
    bytes.truncate(bytes.len() - 20);
    let mut hash = gix_hash::hasher(gix_hash::Kind::Sha1);
    hash.update(&bytes);
    bytes.extend_from_slice(hash.try_finalize().unwrap().as_slice());
    fs::write(repo.git.join("index"), bytes).unwrap();
    write(b"BBBB");
    let base = make_commit(&repo, &[(FILE, b"file", staged)], &[]);
    for other in [b"INDEX".to_vec(), base.to_string().into_bytes()] {
        write(b"BBBB");
        let (manager, token, _) = redeemed(owner(&repo, &other, b"WORK"), SCOPES, limits(), 1);
        let id = manager.comparison_id.clone();
        let shown = |generation| {
            let detail = selected_detail(&manager, &token, &id, generation, "f1");
            reconstructed(&detail, "new")
        };
        assert_eq!(shown(1), b"BBBB");
        for (generation, content) in [(2, b"CCCC"), (3, b"AAAA"), (4, b"DDDD")] {
            write(content);
            manager
                .dispatch(&token, refresh(&id, generation - 1))
                .unwrap();
            if content == b"AAAA" {
                assert_eq!(files(&manager, &token, &id, generation), json!([]));
            } else {
                assert_eq!(shown(generation), content);
            }
        }
    }
}

// M1-06, SR-40: a pinned commit still reveals files that only start to differ
// at a refresh, and later become equal again.
#[test]
fn refresh_finds_newly_changed_and_deleted_files() {
    let repo = Repo::new();
    let one = repo.write_object(Kind::Blob, b"one\n");
    let two = repo.write_object(Kind::Blob, b"two\n");
    let base = make_commit(&repo, &[(FILE, b"one", one), (FILE, b"two", two)], &[]);
    write_ref(&repo, "HEAD", base.to_string().as_bytes());
    stage(&repo, &[(FILE, one, b"one"), (FILE, two, b"two")]);
    let put = |name: &str, bytes: &[u8]| fs::write(root(&repo).join(name), bytes).unwrap();
    put("one", b"one\n");
    put("two", b"two\n");
    let (manager, token, _) = redeemed(owner(&repo, b"HEAD", b"WORK"), SCOPES, limits(), 1);
    let id = manager.comparison_id.clone();
    assert_eq!(files(&manager, &token, &id, 1), json!([]));
    write_ref(&repo, "HEAD", b"invalid-ref-fixture");
    put("one", b"ONE\n");
    fs::remove_file(root(&repo).join("two")).unwrap();
    manager.dispatch(&token, refresh(&id, 1)).unwrap();
    let list = files(&manager, &token, &id, 2);
    assert_eq!(file(&list, b"one")["change"], "modified");
    assert_eq!(file(&list, b"two")["change"], "deleted");
    let detail = selected_detail(&manager, &token, &id, 2, selection(&list, b"two"));
    assert_eq!(reconstructed(&detail, "old"), b"two\n");
    put("one", b"one\n");
    put("two", b"two\n");
    manager.dispatch(&token, refresh(&id, 2)).unwrap();
    assert_eq!(files(&manager, &token, &id, 3), json!([]));
}
