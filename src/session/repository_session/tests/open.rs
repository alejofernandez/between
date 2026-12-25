//! US-024: opening closed content through the authorized dispatcher.
use super::diff::*;
use super::*;
use serde_json::{Value, json};

const LIMIT: usize = 4 * 1024 * 1024;
const OLD_LOCK: &[u8] = b"old lock\n";
const NEW_LOCK: &[u8] = b"new lock\n";

/// An index and a working copy with one changed file for every rule.
fn mixed() -> (Repo, Arc<RepositorySessionManager>, String, TestClock) {
    let repo = Repo::new();
    let entries: Vec<_> = [
        b"Cargo.lock".as_slice(),
        b"cargo.lock.txt",
        b"exact",
        b"huge",
        b"plain",
    ]
    .iter()
    .map(|path| {
        let lockfile = *path == b"Cargo.lock";
        let id = repo.write_object(Kind::Blob, if lockfile { OLD_LOCK } else { b"old\n" });
        (0o100644, id, *path, 0, None)
    })
    .collect();
    fs::write(repo.git.join("index"), index(2, &entries, b"")).unwrap();
    let put = |name: &str, bytes: &[u8]| fs::write(root(&repo).join(name), bytes).unwrap();
    put(".gitattributes", b"* binary linguist-generated -diff\n");
    put("Cargo.lock", NEW_LOCK);
    put("cargo.lock.txt", b"new\n");
    put("exact", &vec![0; LIMIT]);
    put("huge", &vec![0; LIMIT + 1]);
    put("plain", b"new\n");
    let (manager, token, clock) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    (repo, manager, token, clock)
}

fn content(bytes: &[u8]) -> Value {
    let id = gix_object::compute_hash(gix_hash::Kind::Sha1, Kind::Blob, bytes).unwrap();
    json!({"size": bytes.len(), "oid": id.to_string()})
}

fn detail_of(response: RepositoryResponse) -> Value {
    json_response(response)["result"]["detail"].clone()
}

// ADR 0022, SR-31: a closed file is described from the snapshot. Its content is
// read only for an explicit request, and not kept.
#[test]
fn closed_files_are_described_and_then_opened() {
    let (_repo, manager, token, clock) = mixed();
    let id = manager.comparison_id.clone();
    let list = files(&manager, &token, &id, 1);
    assert_eq!(list.as_array().unwrap().len(), 6);
    for (path, reason) in [
        (b".gitattributes".as_slice(), Value::Null),
        (b"Cargo.lock", json!("lockfile")),
        (b"cargo.lock.txt", Value::Null),
        (b"exact", json!("large")),
        (b"huge", json!("large")),
        (b"plain", Value::Null),
    ] {
        assert_eq!(file(&list, path)["closed"], reason);
    }
    let describe = |path| {
        let request = detail(&id, 1, selection(&list, path));
        let (response, reads) =
            with_capture_clock(usize::MAX, || manager.dispatch(&token, request));
        assert_eq!(reads, 0, "a description read the repository");
        detail_of(response.unwrap())
    };
    let lockfile = json!({
        "kind":"closed","reason":"lockfile","openable":true,
        "old":content(OLD_LOCK),"new":content(NEW_LOCK),
    });
    assert_eq!(describe(b"Cargo.lock"), lockfile);
    let huge = describe(b"huge");
    assert_eq!(huge["openable"], false);
    assert_eq!(huge["new"], content(&vec![0; LIMIT + 1]));

    // A description and an opened file are both activity.
    clock.advance(4);
    let request = open(&id, 1, selection(&list, b"Cargo.lock"));
    let opened = detail_of(manager.dispatch(&token, request).unwrap());
    assert_eq!(reconstructed(&opened, "old"), OLD_LOCK);
    assert_eq!(reconstructed(&opened, "new"), NEW_LOCK);
    clock.advance(4);
    assert_eq!(describe(b"Cargo.lock"), lockfile);
    clock.advance(4);
    let request = open(&id, 1, selection(&list, b"exact"));
    let opened = detail_of(manager.dispatch(&token, request).unwrap());
    let binary = json!({
        "kind":"binary","old":content(b"old\n"),"new":content(&vec![0; LIMIT]),
    });
    assert_eq!(opened, binary);
}

// SR-10–SR-14: only a listed, closed and openable file can be opened, and every
// other request is denied before it can read the repository.
#[test]
fn denied_opens_never_read_the_repository() {
    let (_repo, manager, token, _) = mixed();
    let id = manager.comparison_id.clone();
    let list = files(&manager, &token, &id, 1);
    let closed = selection(&list, b"Cargo.lock");
    let (summary_only, summary_token, _) = {
        let (repo, _) = staged_and_work();
        redeemed(
            owner(&repo, b"INDEX", b"WORK"),
            &[Scope::SessionRead],
            limits(),
            3,
        )
    };
    let (results, reads) = with_capture_clock(usize::MAX, || {
        let other = summary_only.comparison_id.clone();
        [
            manager.dispatch(&token, open(&id, 1, selection(&list, b"plain"))),
            manager.dispatch(&token, open(&id, 1, selection(&list, b"huge"))),
            manager.dispatch(&token, open(&id, 1, "f7")),
            manager.dispatch(&token, open(&id, 1, "f0")),
            manager.dispatch(&token, open(&other, 1, closed)),
            manager.dispatch("wrong", open(&id, 1, closed)),
            summary_only.dispatch(&summary_token, open(&other, 1, "f1")),
        ]
    });
    for (n, result) in results.into_iter().enumerate() {
        assert_eq!(result, Err(DENIED), "request {n}");
    }
    let (stale, stale_reads) = with_capture_clock(usize::MAX, || {
        manager.dispatch(&token, open(&id, 2, closed))
    });
    assert!(stale.is_err());
    assert_eq!((reads, stale_reads), (0, 0));
    assert!(manager.dispatch(&token, open(&id, 1, closed)).is_ok());
    manager.revoke().unwrap();
    let (revoked, reads) = with_capture_clock(usize::MAX, || {
        manager.dispatch(&token, open(&id, 1, closed))
    });
    assert_eq!((revoked, reads), (Err(DENIED), 0));
}

// T-14, SR-40: each failure names its reason, affects one file and is not activity.
#[test]
fn failed_opens_are_explicit_and_do_not_renew_idle() {
    let (repo, manager, token, clock) = mixed();
    let id = manager.comparison_id.clone();
    let list = files(&manager, &token, &id, 1);
    let lockfile = selection(&list, b"Cargo.lock");
    let fails = |reason: &str| {
        let response = manager.dispatch(&token, open(&id, 1, lockfile)).unwrap();
        let unavailable = matches!(
            response,
            RepositoryResponse::Detail {
                unavailable: true,
                ..
            }
        );
        assert!(unavailable);
        let expected = json!({"kind":"unavailable","reason":reason});
        assert_eq!(detail_of(response), expected);
    };
    clock.advance(4);
    let (_, _) = with_capture_clock(2, || fails("limit"));
    fs::write(root(&repo).join("Cargo.lock"), b"NEW lock\n").unwrap();
    fails("changed");
    fs::write(root(&repo).join("Cargo.lock"), NEW_LOCK).unwrap();
    let old = gix_object::compute_hash(gix_hash::Kind::Sha1, Kind::Blob, OLD_LOCK).unwrap();
    fs::remove_file(repo.loose_path(old)).unwrap();
    fails("unreadable");
    // Captured files and the list do not depend on the missing object.
    let plain = selected_detail(&manager, &token, &id, 1, selection(&list, b"plain"));
    assert_eq!(reconstructed(&plain, "old"), b"old\n");
    clock.advance(4);
    fails("unreadable");
    clock.advance(1);
    assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));
}

// SR-08, SR-32: ending the session stops a read and is not a file's failure.
#[test]
fn ending_the_session_during_an_open_is_not_a_file_failure() {
    let (_repo, manager, token, _) = mixed();
    let id = manager.comparison_id.clone();
    let list = files(&manager, &token, &id, 1);
    let ending = Arc::clone(&manager);
    let result = with_interrupt(
        3,
        move || {
            ending.revoke().unwrap();
        },
        || manager.dispatch(&token, open(&id, 1, selection(&list, b"Cargo.lock"))),
    );
    assert_eq!(result, Err(DENIED));
}

// US-029, SR-10–SR-14, SR-40: the backend keeps nothing between pages. Each one
// needs `open`, reads and verifies the content again, and can find it changed.
#[test]
fn every_page_reads_and_verifies_the_content_again() {
    let (repo, manager, token, _) = mixed();
    let long: Vec<u8> = (0..3000)
        .flat_map(|n| format!("lock {n}\n").into_bytes())
        .collect();
    fs::write(root(&repo).join("Cargo.lock"), &long).unwrap();
    let id = manager.comparison_id.clone();
    assert!(manager.dispatch(&token, refresh(&id, 1)).is_ok());
    let list = files(&manager, &token, &id, 2);
    let lockfile = selection(&list, b"Cargo.lock");
    let read = |open, after| {
        let request = detail_page(&id, 2, lockfile, open, after);
        with_capture_clock(usize::MAX, || manager.dispatch(&token, request))
    };
    let (first, first_reads) = read(true, 0);
    let first = detail_of(first.unwrap());
    assert_eq!(
        (&first["total"], &first["after"]),
        (&json!(3001), &json!(0))
    );
    let (second, second_reads) = read(true, 2048);
    let second = detail_of(second.unwrap());
    assert_eq!(
        (&second["total"], &second["after"]),
        (&json!(3001), &json!(2048))
    );
    assert!(first_reads > 0 && second_reads == first_reads);
    let rows = [&first, &second]
        .map(|page| reconstructed(page, "new"))
        .concat();
    assert_eq!(rows, long);

    // A later page without `open` is denied before any read.
    assert_eq!(read(false, 2048), (Err(DENIED), 0));
    let (beyond, _) = read(true, 3001);
    assert_eq!(beyond, Err(DENIED));

    let mut changed = long.clone();
    changed[0] = b'L';
    fs::write(root(&repo).join("Cargo.lock"), &changed).unwrap();
    let unavailable = json!({"kind":"unavailable","reason":"changed"});
    assert_eq!(detail_of(read(true, 2048).0.unwrap()), unavailable);
    fs::write(root(&repo).join("Cargo.lock"), &long).unwrap();
    assert_eq!(detail_of(read(true, 2048).0.unwrap()), second);
}

// US-036, SR-31: both sides are read, compared and shortened within the limit.
#[test]
fn a_line_of_almost_4_mib_opens_with_its_first_difference() {
    let repo = Repo::new();
    let mut line = vec![b'x'; LIMIT - 8];
    let old = repo.write_object(Kind::Blob, &line);
    let entry = (0o100644, old, b"bundle.js".as_slice(), 0, None);
    fs::write(repo.git.join("index"), index(2, &[entry], b"")).unwrap();
    line[LIMIT - 1000] = b'y';
    line.extend_from_slice(b"\nnext\n");
    fs::write(root(&repo).join("bundle.js"), &line).unwrap();
    let (manager, token, _) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let id = manager.comparison_id.clone();
    let opened = detail_of(manager.dispatch(&token, open(&id, 1, "f1")).unwrap());
    let rows = opened["hunks"][0]["rows"].as_array().unwrap();
    let cut = json!({"before": LIMIT - 1032, "after": 512});
    for (row, middle) in [(&rows[0], "x"), (&rows[1], "y")] {
        let text = "x".repeat(32) + middle + &"x".repeat(479);
        assert_eq!((&row["text"], &row["cut"]), (&json!(text), &cut));
    }
    assert_eq!(
        (&rows[2]["text"], &rows[2]["cut"]),
        (&json!("next"), &Value::Null)
    );
}
