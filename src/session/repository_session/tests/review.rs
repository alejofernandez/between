//! US-073: SR-44 to SR-46 and TR-01 to TR-06 at the session manager.
use super::*;
use crate::session::review::{MAX_REFUSALS, report::Side};
use serde_json::{Value, json};

const REVIEW: &[Scope] = &[
    Scope::SessionRead,
    Scope::DiffRead,
    Scope::ContextRead,
    Scope::DiffRefresh,
    Scope::ReviewSend,
];

fn names(
    manager: Arc<RepositorySessionManager>,
    base: &str,
    target: &str,
) -> RepositorySessionManager {
    let mut manager = Arc::into_inner(manager).unwrap();
    manager.names = EndpointNames {
        base: base.into(),
        target: target.into(),
    };
    manager
}

fn review(
    owner: SnapshotOwner,
    base: &str,
    target: &str,
) -> (RepositorySessionManager, String, TestClock) {
    let (manager, token, clock) = redeemed(owner, REVIEW, limits(), 1);
    (names(manager, base, target), token, clock)
}

fn body(manager: &RepositorySessionManager, comments: Value, general: Value) -> Vec<u8> {
    json!({
        "v": wire::VERSION,
        "resource": manager.comparison_id,
        "generation": 1,
        "comments": comments,
        "general": general,
    })
    .to_string()
    .into_bytes()
}

fn on(file: &str, side: &str, first: usize, last: usize) -> Value {
    json!({"fileId": file, "side": side, "first": first, "last": last, "text": "x"})
}

fn blob(bytes: &[u8]) -> String {
    gix_object::compute_hash(gix_hash::Kind::Sha1, Kind::Blob, bytes)
        .unwrap()
        .to_string()
}

/// HEAD, INDEX and WORK have different versions of one file.
fn three_versions() -> (Repo, ObjectId, [&'static [u8]; 3]) {
    let versions: [&[u8]; 3] = [b"one\ncommitted\n", b"one\nstaged\n", b"one\nwork\nlast"];
    let repo = Repo::new();
    let old = repo.write_object(Kind::Blob, versions[0]);
    let id = make_commit(&repo, &[(0o100644, b"file", old)], &[]);
    write_ref(&repo, "HEAD", id.to_string().as_bytes());
    let staged = repo.write_object(Kind::Blob, versions[1]);
    write_stage(&repo, staged);
    fs::write(root(&repo).join("file"), versions[2]).unwrap();
    (repo, id, versions)
}

#[test]
fn the_report_has_the_version_and_lines_of_each_side() {
    let (repo, commit, [committed, staged, work]) = three_versions();
    for (base, target, old, new, new_state) in [
        ("HEAD", "WORK", (committed, ""), work, ", not committed"),
        (
            "HEAD",
            "INDEX",
            (committed, ""),
            staged,
            ", staged, not committed",
        ),
        (
            "INDEX",
            "WORK",
            (staged, ", staged, not committed"),
            work,
            ", not committed",
        ),
    ] {
        let (manager, token, _) = review(
            owner(&repo, base.as_bytes(), target.as_bytes()),
            base,
            target,
        );
        let comments = json!([on("f1", "new", 2, 2), on("f1", "old", 1, 2)]);
        let sent = body(&manager, comments, Value::Null);
        assert_eq!(manager.send_review(&token, &sent), Ok(()));
        let report = manager.take_report().unwrap();
        let line =
            |bytes: &'static [u8]| std::str::from_utf8(bytes).unwrap().lines().nth(1).unwrap();
        for expected in [
            format!(
                "## `file`, old lines 1-2\n\nVersion: `{}`{}\n\n```text\none\n{}\n```\n\n> x\n",
                blob(old.0),
                old.1,
                line(old.0)
            ),
            format!(
                "## `file`, new line 2\n\nVersion: `{}`{new_state}\n\n```text\n{}\n```\n\n> x\n",
                blob(new),
                line(new)
            ),
        ] {
            assert!(report.contains(&expected), "{expected}\n---\n{report}");
        }
        if base == "HEAD" {
            assert!(report.contains(&format!("- Old: `HEAD`, commit `{commit}`\n")));
        }
        assert_eq!(manager.take_report(), None, "only once");
    }
}

// TR-06: the version and the lines are those of the captured state.
#[test]
fn a_later_change_of_the_file_does_not_reach_the_report() {
    let (repo, _, [_, _, work]) = three_versions();
    let (manager, token, _) = review(owner(&repo, b"HEAD", b"WORK"), "HEAD", "WORK");
    fs::write(root(&repo).join("file"), b"one\nlater\n").unwrap();
    let sent = body(&manager, json!([on("f1", "new", 2, 2)]), Value::Null);
    assert_eq!(manager.send_review(&token, &sent), Ok(()));
    let report = manager.take_report().unwrap();
    assert!(report.contains(&blob(work)) && report.contains("\nwork\n"));
    assert!(!report.contains("later") && !report.contains(&blob(b"one\nlater\n")));
}

#[test]
fn a_merge_base_is_not_called_by_the_name_of_a_branch() {
    let repo = Repo::new();
    let blobs = [b"a\n", b"b\n", b"c\n"].map(|bytes| repo.write_object(Kind::Blob, bytes));
    let commit = |id, parents: &[ObjectId]| make_commit(&repo, &[(0o100644, b"file", id)], parents);
    let base = commit(blobs[0], &[]);
    let (left, right) = (commit(blobs[1], &[base]), commit(blobs[2], &[base]));
    write_ref(&repo, "HEAD", right.to_string().as_bytes());
    let owner = owner(&repo, left.to_string().as_bytes(), b"HEAD");
    let (manager, token, _) = review(owner, "main", "HEAD");
    assert_eq!(
        manager.send_review(&token, &body(&manager, json!([]), Value::Null)),
        Ok(())
    );
    let report = manager.take_report().unwrap();
    assert!(report.contains(&format!(
        "- Old: where `main` and `HEAD` diverged, commit `{base}`\n- New: `HEAD`, commit `{right}`\n"
    )), "{report}");
}

// SR-44, TR-02.
#[test]
fn only_the_scope_can_send_and_it_replaces_the_refresh() {
    let (repo, _, _) = three_versions();
    let (reading, token, _) = redeemed(owner(&repo, b"HEAD", b"WORK"), SCOPES, limits(), 1);
    let sent = body(&reading, json!([]), Value::Null);
    assert!(!reading.is_review());
    for _ in 0..2 * MAX_REFUSALS {
        assert_eq!(reading.authorize_review(&token), Err(Error::Denied));
        assert_eq!(reading.send_review(&token, &sent), Err(ReviewError::Denied));
        assert_eq!(reading.refuse_review(&token), ReviewError::Denied);
    }
    assert_eq!(
        reading.poll(),
        Ok(None),
        "a reading session does not count them"
    );
    assert_eq!(reading.take_report(), None);

    let (manager, ticket, _) = setup(owner(&repo, b"HEAD", b"WORK"), REVIEW, limits(), 1);
    let sent = body(&manager, json!([]), Value::Null);
    assert_eq!(
        manager.send_review(&ticket, &sent),
        Err(ReviewError::Denied)
    );
    let token = manager.redeem(&ticket).unwrap().to_hex();
    assert_eq!(
        manager.send_review(&ticket, &sent),
        Err(ReviewError::Denied)
    );
    let (_, scopes, _) = summary(&manager, &token);
    assert!(scopes.contains(&Scope::ReviewSend) && !scopes.contains(&Scope::DiffRefresh));
    let refresh = RepositoryRequest::Refresh {
        comparison_id: &manager.comparison_id,
        generation: 1,
    };
    assert_eq!(manager.dispatch(&token, refresh), Err(DENIED));

    let shared = RepositorySessionManager::create_shared(
        owner(&repo, b"HEAD", b"WORK"),
        String::new(),
        limits(),
    )
    .unwrap()
    .0;
    assert!(!shared.is_review());
}

#[test]
fn a_position_that_does_not_exist_refuses_the_whole_request() {
    let repo = Repo::new();
    let text = repo.write_object(Kind::Blob, b"a\nb\n");
    let binary = repo.write_object(Kind::Blob, b"a\0\n");
    let latin = repo.write_object(Kind::Blob, b"\xff\n");
    let empty = repo.write_object(Kind::Blob, b"");
    let id = make_commit(&repo, &[], &[]);
    write_ref(&repo, "HEAD", id.to_string().as_bytes());
    let entries = [
        (0o100644, text, b"1".as_slice(), 0, None),
        (0o100644, binary, b"2".as_slice(), 0, None),
        (0o100644, latin, b"3".as_slice(), 0, None),
        (0o100644, empty, b"4".as_slice(), 0, None),
        (0o120000, text, b"5".as_slice(), 0, None),
    ];
    fs::write(repo.git.join("index"), index(2, &entries, b"")).unwrap();
    for wrong in [
        on("f1", "new", 3, 3),
        on("f1", "new", 1, 3),
        on("f1", "old", 1, 1),
        on("f2", "new", 1, 1),
        on("f3", "new", 1, 1),
        on("f4", "new", 1, 1),
        on("f5", "new", 1, 1),
        on("f6", "new", 1, 1),
    ] {
        let (manager, token, _) = review(owner(&repo, b"HEAD", b"INDEX"), "HEAD", "INDEX");
        let sent = body(&manager, json!([on("f1", "new", 1, 2), wrong]), Value::Null);
        assert_eq!(
            manager.send_review(&token, &sent),
            Err(ReviewError::Refused),
            "{wrong}"
        );
        assert_eq!(manager.take_report(), None);
        // The session stays, and a right request still works.
        let sent = body(&manager, json!([on("f1", "new", 1, 2)]), Value::Null);
        assert_eq!(manager.send_review(&token, &sent), Ok(()));
    }
    let (manager, token, _) = review(owner(&repo, b"HEAD", b"INDEX"), "HEAD", "INDEX");
    let good = String::from_utf8(body(&manager, json!([]), Value::Null)).unwrap();
    for (from, to) in [
        (manager.comparison_id.as_str(), "demo-a"),
        ("\"generation\":1", "\"generation\":2"),
    ] {
        let sent = good.replace(from, to);
        assert_ne!(sent, good);
        assert_eq!(
            manager.send_review(&token, sent.as_bytes()),
            Err(ReviewError::Refused)
        );
    }
}

// SR-45, TR-03.
#[test]
fn the_fifth_refused_request_ends_the_session() {
    let (repo, _, _) = three_versions();
    let (manager, token, _) = review(owner(&repo, b"HEAD", b"WORK"), "HEAD", "WORK");
    let good = body(&manager, json!([]), Value::Null);
    for left in (0..MAX_REFUSALS).rev() {
        // Without the token nothing is counted.
        assert_eq!(
            manager.send_review(&"0".repeat(64), b"{"),
            Err(ReviewError::Denied)
        );
        assert_eq!(manager.poll(), Ok(None));
        assert_eq!(manager.send_review(&token, b"{"), Err(ReviewError::Refused));
        assert_eq!(manager.poll().unwrap().is_some(), left == 0);
    }
    assert_eq!(manager.poll(), Ok(Some(EndReason::RefusedFeedback)));
    assert_eq!(manager.send_review(&token, &good), Err(ReviewError::Denied));
    assert_eq!(manager.take_report(), None);
}

#[test]
fn a_busy_comparison_is_not_counted() {
    let (repo, _, _) = three_versions();
    let (manager, token, _) = review(owner(&repo, b"HEAD", b"WORK"), "HEAD", "WORK");
    let sent = body(&manager, json!([]), Value::Null);
    let working = manager.owner.lock().unwrap();
    for _ in 0..2 * MAX_REFUSALS {
        assert_eq!(manager.send_review(&token, &sent), Err(ReviewError::Busy));
    }
    drop(working);
    assert_eq!(manager.send_review(&token, &sent), Ok(()));
}

#[test]
fn of_two_requests_at_the_same_time_one_succeeds() {
    let (repo, _, _) = three_versions();
    for _ in 0..20 {
        let (manager, token, _) = review(owner(&repo, b"HEAD", b"WORK"), "HEAD", "WORK");
        let sent = ["first", "second"].map(|text| body(&manager, json!([]), json!(text)));
        let barrier = std::sync::Barrier::new(2);
        let results = thread::scope(|scope| {
            let threads = sent.each_ref().map(|sent| {
                let (manager, token, barrier) = (&manager, &token, &barrier);
                scope.spawn(move || {
                    barrier.wait();
                    manager.send_review(token, sent)
                })
            });
            threads.map(|thread| thread.join().unwrap())
        });
        assert_eq!(
            results.iter().filter(|result| result.is_ok()).count(),
            1,
            "{results:?}"
        );
        let report = manager.take_report().unwrap();
        let winner = if results[0].is_ok() {
            "> first\n"
        } else {
            "> second\n"
        };
        assert!(
            report.ends_with(winner),
            "the report is the one that was accepted"
        );
        assert_eq!(manager.poll(), Ok(Some(EndReason::FeedbackSent)));
        for sent in &sent {
            assert_eq!(manager.send_review(&token, sent), Err(ReviewError::Denied));
        }
        assert_eq!(
            manager.dispatch(&token, RepositoryRequest::Session),
            Err(DENIED)
        );
        assert_eq!(
            manager.revoke(),
            Ok(EndReason::FeedbackSent),
            "nothing replaces the reason"
        );
    }
}

#[test]
fn nothing_can_be_sent_after_the_end() {
    let (repo, _, _) = three_versions();
    let (manager, token, clock) = review(owner(&repo, b"HEAD", b"WORK"), "HEAD", "WORK");
    let sent = body(&manager, json!([]), Value::Null);
    clock.advance(5);
    assert_eq!(manager.send_review(&token, &sent), Err(ReviewError::Denied));
    assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));
    assert_eq!(manager.take_report(), None);
}

#[test]
fn a_closed_file_is_quoted_or_the_report_says_why_not() {
    for change in [false, true] {
        let repo = Repo::new();
        let old = repo.write_object(Kind::Blob, b"old\n");
        let id = make_commit(&repo, &[(0o100644, b"Cargo.lock", old)], &[]);
        write_ref(&repo, "HEAD", id.to_string().as_bytes());
        fs::write(
            repo.git.join("index"),
            index(2, &[(0o100644, old, b"Cargo.lock", 0, None)], b""),
        )
        .unwrap();
        let path = root(&repo).join("Cargo.lock");
        fs::write(&path, b"new\nlock\n").unwrap();
        let (manager, token, _) = review(owner(&repo, b"HEAD", b"WORK"), "HEAD", "WORK");
        if change {
            fs::write(&path, b"changed afterwards\n").unwrap();
        }
        let sent = body(&manager, json!([on("f1", "new", 2, 2)]), Value::Null);
        assert_eq!(manager.send_review(&token, &sent), Ok(()));
        let report = manager.take_report().unwrap();
        assert!(
            report.contains(&blob(b"new\nlock\n")),
            "the version that was compared"
        );
        assert_eq!(report.contains("```text\nlock\n```"), !change);
        assert_eq!(report.contains("The lines are not quoted"), change);
        assert!(!report.contains("afterwards"));
    }
}

#[test]
fn the_session_reply_tells_only_a_reviewer_how_long_it_lasts() {
    let (repo, _, _) = three_versions();
    let call: crate::session::RpcRequest = serde_json::from_value(
        json!({"v": wire::VERSION, "id": 1, "op": "session:read", "resource": null}),
    )
    .unwrap();
    for (scopes, expected) in [(REVIEW, Some(json!({"remaining": 26}))), (SCOPES, None)] {
        let (manager, token, clock) = redeemed(owner(&repo, b"HEAD", b"WORK"), scopes, limits(), 1);
        clock.advance(4);
        let reply: Value =
            serde_json::from_slice(&manager.dispatch_rpc(&token, &call).unwrap()).unwrap();
        assert_eq!(reply["result"].get("review").cloned(), expected);
    }
}

// Keep the sides of the wire and of the report apart from each other.
#[test]
fn sides_are_not_swapped() {
    let old = br#"{"v":11,"resource":"r","generation":1,"comments":[{"fileId":"f1","side":"old","first":1,"last":1,"text":"x"}],"general":null}"#;
    assert_eq!(
        crate::session::review::parse(old).unwrap().comments[0].side,
        Side::Old
    );
}
