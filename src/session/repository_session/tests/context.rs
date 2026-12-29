//! US-041: unchanged lines through the RPC adapter. SR-10 to SR-14, SR-31,
//! SR-32, SR-40.
use super::*;
use serde_json::{Value, json};

const FILE: u32 = 0o100644;
const CONTEXT: &[Scope] = &[Scope::ContextRead];

fn text(change: &str) -> Vec<u8> {
    let line = |n| format!("line {n}\n");
    ((1..=600).map(line).collect::<String>() + change + &(601..=700).map(line).collect::<String>())
        .into_bytes()
}

/// A base commit, and an index and a working copy that each change line 601.
fn changed() -> Repo {
    let repo = Repo::new();
    let old = repo.write_object(Kind::Blob, &text("old\n"));
    let base = make_commit(&repo, &[(FILE, b"file", old)], &[]);
    write_ref(&repo, "HEAD", base.to_string().as_bytes());
    write_stage(&repo, repo.write_object(Kind::Blob, &text("staged\n")));
    fs::write(root(&repo).join("file"), text("work\n")).unwrap();
    repo
}

/// The limits of a real session, which are longer than every wait.
fn session(scopes: &[Scope]) -> (Repo, Arc<RepositorySessionManager>, String, TestClock) {
    let repo = changed();
    let owner = owner(&repo, b"HEAD", b"INDEX");
    let (manager, token, clock) = redeemed(owner, scopes, TimeLimits::default(), 1);
    (repo, manager, token, clock)
}

fn read(id: &str, generation: u64, start: u32, count: u32) -> RpcRequest {
    serde_json::from_value(json!({
        "v": 11, "id": 7, "op": "context:read", "resource": id, "generation": generation,
        "fileId": "f1", "open": false, "start": start, "count": count, "edge": "start",
    }))
    .unwrap()
}

fn other(id: &str, op: &str, generation: u64) -> RpcRequest {
    let mut request = json!({"v": 11, "id": 7, "op": op, "resource": id, "generation": generation});
    if op != "diff:refresh" {
        request["after"] = json!(0);
    }
    if op == "diff:detail" {
        request["fileId"] = json!("f1");
        request["open"] = json!(false);
    }
    serde_json::from_value(request).unwrap()
}

/// What the transport does for one request: preflight, then the work.
fn rpc(
    manager: &RepositorySessionManager,
    token: &str,
    request: &RpcRequest,
) -> Result<Value, Error> {
    manager.authorize_rpc(token, request)?;
    let bytes = manager.dispatch_rpc(token, request)?;
    let reply: Value = serde_json::from_slice(&bytes).unwrap();
    Ok(reply["result"].clone())
}

/// The number of lines, or the seconds to wait.
fn outcome(result: Result<Value, Error>) -> Result<usize, u64> {
    let context = result.unwrap()["context"].clone();
    match context["kind"].as_str().unwrap() {
        "lines" => Ok(context["rows"].as_array().unwrap().len()),
        "wait" => Err(context["seconds"].as_u64().unwrap()),
        kind => panic!("{kind}"),
    }
}

/// How many lines the allowance still has, by reading it empty.
fn left(manager: &RepositorySessionManager, token: &str, generation: u64) -> usize {
    let request = read(&manager.comparison_id, generation, 1, 20);
    let mut lines = 0;
    while let Ok(count) = outcome(rpc(manager, token, &request)) {
        lines += count;
        assert!(lines <= 2000, "no limit");
    }
    lines
}

#[test]
fn a_scope_gives_only_its_own_operation() {
    let (_repo, manager, token, _) = session(CONTEXT);
    let id = manager.comparison_id.clone();
    let result = rpc(&manager, &token, &read(&id, 1, 101, 2)).unwrap();
    let row = |n: usize| json!({"kind": "context", "old": n, "new": n, "text": format!("line {n}"), "ending": "lf", "cut": null});
    let expected = json!({
        "id": id, "generation": 1, "fileId": "f1", "start": 101,
        "context": {"kind": "lines", "rows": [row(101), row(102)]},
    });
    assert_eq!(result, expected);
    for op in ["diff:manifest", "diff:detail", "diff:refresh"] {
        assert_eq!(
            rpc(&manager, &token, &other(&id, op, 1)),
            Err(Error::Denied),
            "{op}"
        );
    }
    assert_eq!(
        manager.dispatch(&token, RepositoryRequest::Session),
        Err(DENIED)
    );

    let without = [Scope::SessionRead, Scope::DiffRead, Scope::DiffRefresh];
    for scopes in [without.as_slice(), &[Scope::DiffRead]] {
        let (_repo, manager, token, _) = session(scopes);
        let request = read(&manager.comparison_id, 1, 101, 2);
        assert_eq!(rpc(&manager, &token, &request), Err(Error::Denied));
        assert_eq!(manager.dispatch_rpc(&token, &request), Err(Error::Denied));
        assert!(
            rpc(
                &manager,
                &token,
                &other(&manager.comparison_id, "diff:detail", 1)
            )
            .is_ok()
        );
    }
}

// A request that is denied by its scope, resource, generation or form costs
// nothing. One that starts the diff computation is charged once before it.
#[test]
fn denied_requests_are_charged_only_for_work() {
    let (_repo, manager, token, _) = session(SCOPES);
    let id = manager.comparison_id.clone();
    let (_other_repo, reader, reader_token, _) = session(&[Scope::DiffRead]);
    let denied = |request: &RpcRequest| {
        assert_eq!(rpc(&manager, &token, request), Err(Error::Denied));
        assert_eq!(manager.dispatch_rpc(&token, request), Err(Error::Denied));
    };
    for _ in 0..200 {
        denied(&read(&"0".repeat(32), 1, 101, 500));
        denied(&read(&id, 2, 101, 500));
        denied(&read(&id, 1, 0, 1));
        denied(&read(&id, 1, 1, 0));
        denied(&read(&id, 1, 1, 501));
        denied(&read(&id, 1, u32::MAX, u32::MAX));
        assert_eq!(
            rpc(&manager, "wrong", &read(&id, 1, 101, 500)),
            Err(Error::Denied)
        );
        assert!(
            rpc(
                &reader,
                &reader_token,
                &read(&reader.comparison_id, 1, 101, 500)
            )
            .is_err()
        );
    }
    assert_eq!(left(&manager, &token, 1), 2000);

    let (_repo, manager, token, _) = session(SCOPES);
    let id = manager.comparison_id.clone();
    // Over the hunk, after the last line, and a file that is not listed.
    let mut unlisted = json!({"v": 11, "id": 7, "op": "context:read", "resource": id, "generation": 1, "fileId": "f2", "open": false, "start": 1, "count": 100, "edge": "end"});
    for request in [
        read(&id, 1, 550, 100),
        read(&id, 1, 700, 100),
        serde_json::from_value(unlisted.take()).unwrap(),
    ] {
        assert_eq!(rpc(&manager, &token, &request), Err(Error::Denied));
    }
    assert_eq!(left(&manager, &token, 1), 1700);
}

// One allowance and one wait for the session. Reading the diff goes on.
#[test]
fn a_wait_affects_only_unchanged_lines_and_survives_a_refresh() {
    let (repo, manager, token, clock) = session(SCOPES);
    let id = manager.comparison_id.clone();
    let lines =
        |generation, count| outcome(rpc(&manager, &token, &read(&id, generation, 1, count)));
    for _ in 0..4 {
        assert_eq!(lines(1, 500), Ok(500));
    }
    assert_eq!(lines(1, 500), Err(100));
    for op in ["diff:manifest", "diff:detail"] {
        assert!(rpc(&manager, &token, &other(&id, op, 1)).is_ok());
    }
    // Another file and a new generation, during the wait.
    write_stage(&repo, repo.write_object(Kind::Blob, &text("next\n")));
    let refreshed = rpc(&manager, &token, &other(&id, "diff:refresh", 1)).unwrap();
    assert_eq!(refreshed["outcome"], "refreshed");
    assert!(rpc(&manager, &token, &other(&id, "diff:detail", 2)).is_ok());
    clock.advance(90);
    // Enough for this request, but the wait has not ended: early.
    assert_eq!(lines(2, 20), Err(10));
    clock.advance(10);
    assert_eq!(lines(2, 500), Ok(500));
    assert_eq!(lines(2, 1), Err(20));
}

// `wait` comes before any work, and tells nothing about the file.
#[test]
fn a_wait_does_no_diff_work() {
    let (_repo, manager, token, _) = session(SCOPES);
    let id = manager.comparison_id.clone();
    assert_eq!(left(&manager, &token, 1), 2000);
    // An invalid range would be denied by the diff.
    let result = rpc(&manager, &token, &read(&id, 1, 590, 100)).unwrap();
    let expected = json!({"id": id, "generation": 1, "fileId": "f1", "start": 590, "context": {"kind": "wait", "seconds": 20}});
    assert_eq!(result, expected);
}

#[test]
fn the_fifth_early_request_ends_the_session() {
    let (_repo, manager, token, clock) = session(SCOPES);
    let id = manager.comparison_id.clone();
    assert_eq!(left(&manager, &token, 1), 2000);
    let early = || rpc(&manager, &token, &read(&id, 1, 1, 1));
    for seconds in [10, 20, 40, 80] {
        // Requests without authority are not early requests.
        for _ in 0..5 {
            assert_eq!(
                rpc(&manager, "wrong", &read(&id, 1, 1, 1)),
                Err(Error::Denied)
            );
            assert_eq!(
                rpc(&manager, &token, &read(&id, 2, 1, 1)),
                Err(Error::Denied)
            );
        }
        assert_eq!(outcome(early()), Err(seconds));
        clock.advance(1);
    }
    assert_eq!(manager.poll(), Ok(None));
    assert!(rpc(&manager, &token, &other(&id, "diff:detail", 1)).is_ok());
    // The same denial as any other, and then the session is over.
    assert_eq!(early(), Err(Error::Denied));
    assert_eq!(manager.poll(), Ok(Some(EndReason::Revoked)));
    assert!(manager.lifecycle.cancelled.load(Ordering::Acquire));
    assert_eq!(
        rpc(&manager, &token, &other(&id, "diff:detail", 1)),
        Err(Error::Denied)
    );
    assert_eq!(
        manager.dispatch(&token, RepositoryRequest::Session),
        Err(DENIED)
    );
}

#[test]
fn a_wait_does_not_renew_idle_and_an_ended_session_gives_nothing() {
    let (_repo, manager, token, clock) = session(SCOPES);
    let request = read(&manager.comparison_id, 1, 1, 20);
    for _ in 0..2 {
        clock.advance(899);
        assert_eq!(outcome(rpc(&manager, &token, &request)), Ok(20));
    }

    // Only a wait since the last activity.
    let (_repo, manager, token, clock) = session(SCOPES);
    assert_eq!(left(&manager, &token, 1), 2000);
    clock.advance(4);
    let request = read(&manager.comparison_id, 1, 1, 20);
    assert_eq!(outcome(rpc(&manager, &token, &request)), Err(10));
    clock.advance(896);
    assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));

    let (_repo, manager, token, _) = session(SCOPES);
    let request = read(&manager.comparison_id, 1, 1, 20);
    manager.revoke().unwrap();
    assert_eq!(rpc(&manager, &token, &request), Err(Error::Denied));
}

// SR-40: a session that ends during the work gets no lines.
#[test]
fn a_session_that_ends_during_the_read_gets_no_lines() {
    let (_repo, manager, token, _) = session(SCOPES);
    let id = manager.comparison_id.clone();
    let request = read(&id, 1, 1, 20);
    let result = manager.dispatch_with(
        &token,
        request.repository_request().unwrap(),
        |owner, request| {
            let result = manager.execute(owner, request);
            assert!(matches!(
                result,
                Ok(RepositoryResponse::Context { read: true, .. })
            ));
            assert!(!format!("{result:?}").contains("line"));
            manager.revoke().unwrap();
            result
        },
    );
    assert_eq!(result, Err(DENIED));
}

// Two requests at once: the second one is busy, and neither is charged twice.
#[test]
fn a_parallel_request_is_busy_and_costs_nothing() {
    let (_repo, manager, token, _) = session(SCOPES);
    let id = manager.comparison_id.clone();
    let request = read(&id, 1, 1, 500);
    let result = manager.dispatch_with(
        &token,
        request.repository_request().unwrap(),
        |owner, first| {
            for _ in 0..5 {
                let second = request.repository_request().unwrap();
                assert_eq!(
                    manager.dispatch(&token, second),
                    Err(RepositorySessionError::Busy)
                );
                assert_eq!(
                    manager.authorize_rpc(&token, &request),
                    Err(Error::Unavailable)
                );
            }
            manager.execute(owner, first)
        },
    );
    assert!(result.is_ok());
    assert_eq!(left(&manager, &token, 1), 1500);
}

// The captured lines, whatever happens to the working copy.
#[test]
fn lines_come_from_the_snapshot() {
    let repo = changed();
    let owner = owner(&repo, b"INDEX", b"WORK");
    let (manager, token, _) = redeemed(owner, SCOPES, TimeLimits::default(), 1);
    let request = read(&manager.comparison_id, 1, 101, 20);
    let before = rpc(&manager, &token, &request).unwrap();
    fs::write(root(&repo).join("file"), b"something else").unwrap();
    let (after, reads) = with_capture_clock(usize::MAX, || rpc(&manager, &token, &request));
    assert_eq!((after.unwrap(), reads), (before.clone(), 0));
    fs::remove_file(root(&repo).join("file")).unwrap();
    assert_eq!(rpc(&manager, &token, &request).unwrap(), before);
    assert_eq!(before["context"]["rows"][0]["text"], "line 101");
}

// A closed file is loaded again for each request, by the rules of its detail.
#[test]
fn a_closed_file_that_changed_is_unavailable_and_still_charged() {
    let repo = Repo::new();
    let old = repo.write_object(Kind::Blob, &text("old\n"));
    fs::write(
        repo.git.join("index"),
        index(2, &[(FILE, old, b"yarn.lock", 0, None)], b""),
    )
    .unwrap();
    let path = root(&repo).join("yarn.lock");
    fs::write(&path, text("work\n")).unwrap();
    let owner = owner(&repo, b"INDEX", b"WORK");
    let (manager, token, clock) = redeemed(owner, SCOPES, TimeLimits::default(), 1);
    let id = manager.comparison_id.clone();
    let request = |open: bool| -> RpcRequest {
        serde_json::from_value(json!({
            "v": 11, "id": 7, "op": "context:read", "resource": id, "generation": 1,
            "fileId": "f1", "open": open, "start": 1, "count": 500, "edge": "end",
        }))
        .unwrap()
    };
    assert_eq!(rpc(&manager, &token, &request(false)), Err(Error::Denied));
    assert_eq!(outcome(rpc(&manager, &token, &request(true))), Ok(500));
    fs::write(&path, text("later\n")).unwrap();
    clock.advance(1);
    let result = rpc(&manager, &token, &request(true)).unwrap();
    assert_eq!(
        result["context"],
        json!({"kind": "unavailable", "reason": "changed"})
    );
    // Four requests were charged, whatever their result was.
    let again = rpc(&manager, &token, &request(true)).unwrap();
    assert_eq!(again["context"], result["context"]);
    assert_eq!(outcome(rpc(&manager, &token, &request(true))), Err(99));
    // Not activity: only the successful read counts, a second earlier.
    clock.advance(899);
    assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));
}

// docs/API.md is the contract. The demo has no unchanged lines to read.
#[test]
fn api_document_context_examples_match_the_backend() {
    let document = include_str!("../../../../docs/API.md");
    let example = |label: &str| -> Vec<Value> {
        document
            .split(&format!("\n```json {label}\n"))
            .skip(1)
            .map(|part| serde_json::from_str(part.split_once("\n```").unwrap().0).unwrap())
            .collect()
    };
    let (requests, replies) = (example("context_request"), example("context_reply"));
    assert_eq!((requests.len(), replies.len()), (2, 2));
    let (_repo, manager, token, _) = session(SCOPES);
    assert_eq!(requests[0]["resource"], manager.comparison_id);
    for (n, (request, reply)) in requests.iter().zip(&replies).enumerate() {
        if n == 1 {
            // The second example asks after most of the allowance was read.
            for _ in 0..3 {
                let more = read(&manager.comparison_id, 1, 1, 500);
                assert_eq!(outcome(rpc(&manager, &token, &more)), Ok(500));
            }
        }
        let request: RpcRequest = serde_json::from_value(request.clone()).unwrap();
        manager.authorize_rpc(&token, &request).unwrap();
        let bytes = manager.dispatch_rpc(&token, &request).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), *reply);
    }
}

// SR-42: a reload is no way around the allowance, a wait or the last early request.
#[cfg(feature = "tunnel")]
#[test]
fn continuing_keeps_the_allowance_and_the_wait() {
    use crate::session::device_key::fixture::Browser;
    const ORIGIN: &str = "https://synthetic-demo.trycloudflare.com";
    let repo = changed();
    let owner = owner(&repo, b"HEAD", b"INDEX");
    let (manager, ticket, clock) = setup(owner, SCOPES, TimeLimits::default(), 1);
    let (browser, worker) = (Browser::new(), AtomicBool::new(false));
    let shared = manager.shared();
    let first = shared
        .redeem(&ticket, Some(browser.device()), None)
        .unwrap();
    let reload = || {
        let challenge = shared.challenge(&browser.key(), &worker).unwrap();
        let signature = browser.sign(ORIGIN, &challenge.to_hex());
        let token = shared.proceed(&browser.key(), &signature, ORIGIN, &worker);
        token.unwrap().to_hex()
    };
    let (id, scopes, _) = summary(&manager, &first.to_hex());
    let request = read(&id, 1, 1, 500);
    assert_eq!(outcome(rpc(&manager, &first.to_hex(), &request)), Ok(500));

    let token = reload();
    assert_eq!(rpc(&manager, &first.to_hex(), &request), Err(Error::Denied));
    assert_eq!(summary(&manager, &token), (id.clone(), scopes, 1));
    assert_eq!(left(&manager, &token, 1), 1500);
    // That emptied the allowance and started a wait of five seconds. Requests
    // during a wait are counted for the session, and the fifth one ends it.
    let request = read(&id, 1, 1, 20);
    let mut last = Ok(json!(null));
    for _ in 0..5 {
        let token = reload();
        clock.advance(1);
        last = rpc(&manager, &token, &request);
        assert!(last.is_err() || outcome(last.clone()).is_err());
    }
    assert_eq!(last, Err(Error::Denied));
    assert_eq!(manager.poll(), Ok(Some(EndReason::Revoked)));
}

// SR-42: the result of work that ran with the old token is not delivered.
#[cfg(feature = "tunnel")]
#[test]
fn work_of_the_earlier_page_is_refused_when_it_completes() {
    use crate::session::device_key::fixture::Browser;
    const ORIGIN: &str = "https://synthetic-demo.trycloudflare.com";
    for successful in [true, false] {
        let repo = changed();
        let owner = owner(&repo, b"HEAD", b"INDEX");
        let (manager, ticket, clock) = setup(owner, SCOPES, limits(), 1);
        let (browser, idle) = (Browser::new(), AtomicBool::new(false));
        let shared = manager.shared();
        let old = shared
            .redeem(&ticket, Some(browser.device()), None)
            .unwrap();
        let mut new = None;
        let call = read(&manager.comparison_id, 1, 1, 20);
        clock.advance(4);
        let call = call.repository_request().unwrap();
        let result = manager.dispatch_with(&old.to_hex(), call, |owner, request| {
            let result = manager.execute(owner, request);
            assert!(result.is_ok());
            // The transport would answer that the worker is busy.
            let challenge = shared.challenge(&browser.key(), &idle).unwrap();
            let signature = browser.sign(ORIGIN, &challenge.to_hex());
            new = Some(
                shared
                    .proceed(&browser.key(), &signature, ORIGIN, &idle)
                    .unwrap(),
            );
            if successful {
                result
            } else {
                Err(RepositorySessionError::DiffLimit)
            }
        });
        assert_eq!(result, Err(DENIED));
        // Nor did it renew the time of the session.
        clock.advance(1);
        let token = new.unwrap().to_hex();
        let ended = manager.dispatch(&token, RepositoryRequest::Session);
        assert_eq!(ended, Err(DENIED));
        assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));
    }
}
