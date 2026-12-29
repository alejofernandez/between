//! US-033: refresh through the RPC adapter. SR-08 to SR-14, SR-31, SR-32, SR-40.
use super::*;
use serde_json::{Value, json};

const FILE: u32 = 0o100644;
const HEAD: &[u8] = b"HEAD";

/// A base commit with one file, and an index that changes it.
fn staged() -> (Repo, ObjectId) {
    let repo = Repo::new();
    let old = repo.write_object(Kind::Blob, b"old\n");
    let base = make_commit(&repo, &[(FILE, b"file", old)], &[]);
    write_ref(&repo, "HEAD", base.to_string().as_bytes());
    write_stage(&repo, repo.write_object(Kind::Blob, b"staged\n"));
    (repo, old)
}

fn call(id: &str, op: &str, generation: u64) -> RpcRequest {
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
    Ok(serde_json::from_slice(&bytes).unwrap())
}

fn reply(id: &str, generation: u64, outcome: &str) -> Result<Value, Error> {
    Ok(
        json!({"v": 11, "id": 7, "result": {"id": id, "generation": generation, "outcome": outcome}}),
    )
}

// An ordinary failure is a reply. The earlier comparison stays complete.
#[test]
fn failures_are_replies_that_keep_the_earlier_comparison() {
    let (repo, old) = staged();
    let (manager, token, _) = redeemed(owner(&repo, HEAD, b"INDEX"), SCOPES, limits(), 1);
    let id = manager.comparison_id.clone();
    let path = repo.git.join("index");
    let shown = || {
        ["diff:manifest", "diff:detail"].map(|op| rpc(&manager, &token, &call(&id, op, 1)).unwrap())
    };
    let before = shown();
    let refresh = || rpc(&manager, &token, &call(&id, "diff:refresh", 1));

    let stages = [1, 2, 3].map(|stage| (FILE, old, b"file".as_slice(), stage << 12, None));
    fs::write(&path, index(2, &stages, b"")).unwrap();
    assert_eq!(refresh(), reply(&id, 1, "unsupported"));
    assert!(shown() == before);

    fs::write(&path, b"damaged").unwrap();
    assert_eq!(refresh(), reply(&id, 1, "unreadable"));
    let missing = ObjectId::from_hex(b"4444444444444444444444444444444444444444").unwrap();
    write_stage(&repo, missing);
    assert_eq!(refresh(), reply(&id, 1, "unreadable"));
    assert!(shown() == before);

    write_stage(&repo, repo.write_object(Kind::Blob, b"next\n"));
    let (expired, _) = with_capture_clock(1, refresh);
    assert_eq!(expired, reply(&id, 1, "limit"));
    assert!(shown() == before);

    // The index is replaced while it is read, or is not a regular file.
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink("elsewhere", &path).unwrap();
    assert_eq!(refresh(), reply(&id, 1, "changed"));
    assert!(shown() == before);

    fs::remove_file(&path).unwrap();
    write_stage(&repo, repo.write_object(Kind::Blob, b"next\n"));
    assert_eq!(refresh(), reply(&id, 2, "refreshed"));
    for op in ["diff:manifest", "diff:detail", "diff:refresh"] {
        assert_eq!(rpc(&manager, &token, &call(&id, op, 1)), Err(Error::Denied));
        // The dispatcher denies a stale generation without the preflight too.
        let stale = manager.dispatch_rpc(&token, &call(&id, op, 1));
        assert_eq!(stale, Err(Error::Denied));
    }
    let detail = rpc(&manager, &token, &call(&id, "diff:detail", 2)).unwrap();
    assert!(detail.to_string().contains("next"));
}

// SR-08: a failed refresh is delivered, but it is not activity.
#[test]
fn only_a_successful_refresh_renews_the_idle_time() {
    let (repo, _) = staged();
    let (manager, token, clock) = redeemed(owner(&repo, HEAD, b"INDEX"), SCOPES, limits(), 1);
    let id = manager.comparison_id.clone();
    clock.advance(4);
    let refreshed = rpc(&manager, &token, &call(&id, "diff:refresh", 1));
    assert_eq!(refreshed, reply(&id, 2, "refreshed"));
    clock.advance(4);
    fs::write(repo.git.join("index"), b"damaged").unwrap();
    let failed = rpc(&manager, &token, &call(&id, "diff:refresh", 2));
    assert_eq!(failed, reply(&id, 2, "unreadable"));
    clock.advance(1);
    assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));
}

// SR-09, SR-32: ending the session stops the capture at its next check. The
// result is a denial, whether the capture was going to succeed or fail.
#[test]
fn the_end_of_the_session_stops_a_running_refresh() {
    for expires in [false, true] {
        for damaged in [false, true] {
            let (repo, _) = staged();
            let (manager, token, clock) =
                redeemed(owner(&repo, HEAD, b"INDEX"), SCOPES, limits(), 1);
            let id = manager.comparison_id.clone();
            if damaged {
                fs::write(repo.git.join("index"), b"damaged").unwrap();
            }
            let request = call(&id, "diff:refresh", 1);
            manager.authorize_rpc(&token, &request).unwrap();
            let ending = Arc::clone(&manager);
            let result = with_interrupt(
                3,
                move || {
                    if expires {
                        clock.advance(5);
                        assert_eq!(ending.poll(), Ok(Some(EndReason::IdleTimeout)));
                    } else {
                        assert_eq!(ending.revoke(), Ok(EndReason::Revoked));
                    }
                },
                || manager.dispatch_rpc(&token, &request),
            );
            assert_eq!(result, Err(Error::Denied));
            assert_eq!(manager.owner.lock().unwrap().current().generation(), 1);
        }
    }
}

// SR-10 to SR-13: every denial comes before the repository is read.
#[test]
fn denied_refreshes_never_read_the_repository() {
    let (repo, _) = staged();
    let (manager, token, _) = redeemed(owner(&repo, HEAD, b"INDEX"), SCOPES, limits(), 1);
    let id = manager.comparison_id.clone();
    let reads = &[Scope::SessionRead, Scope::DiffRead];
    let (reader, reader_token, _) = redeemed(owner(&repo, HEAD, b"INDEX"), reads, limits(), 3);
    let (committed, committed_token, _) = redeemed(owner(&repo, HEAD, HEAD), SCOPES, limits(), 5);
    let other = committed.comparison_id.clone();
    let (results, checks) = with_capture_clock(usize::MAX, || {
        [
            rpc(&manager, &token, &call(&id, "diff:refresh", 2)),
            rpc(&manager, &token, &call(&other, "diff:refresh", 1)),
            rpc(&manager, "wrong", &call(&id, "diff:refresh", 1)),
            // No generation can follow the last one.
            rpc(&manager, &token, &call(&id, "diff:refresh", 2_147_483_647)),
            rpc(
                &reader,
                &reader_token,
                &call(&reader.comparison_id, "diff:refresh", 1),
            ),
            rpc(
                &committed,
                &committed_token,
                &call(&other, "diff:refresh", 1),
            ),
        ]
    });
    for (n, result) in results.into_iter().enumerate() {
        assert_eq!(result, Err(Error::Denied), "request {n}");
    }
    assert_eq!(checks, 0);
    assert_eq!(summary(&manager, &token).2, 1);
}

// The complete mapping. The match itself is exhaustive, without a default.
#[test]
fn every_error_is_an_outcome_or_a_denial() {
    use crate::repository::LayoutError as L;
    use ReaderError as R;
    use RefreshOutcome::*;
    let path = std::path::PathBuf::new;
    let outcome = |error| {
        super::rpc::refresh_failure(&RepositorySessionError::Snapshot(SnapshotError::Read(
            error,
        )))
    };
    for error in [
        R::UnsupportedMetadata,
        R::UnsupportedHistory,
        R::UnsupportedIndex,
        R::UnmergedIndex,
        R::UnsupportedComparison,
        R::UnsupportedWorktree,
        R::UnsupportedIgnore,
        R::NestedRepository,
        R::NoMergeBase,
        R::MultipleMergeBases,
        R::Layout(L::UnsupportedPlatform),
        R::Layout(L::UnsupportedLayout),
        R::Layout(L::MissingGitGrant(path())),
        R::Layout(L::MissingCommonGrant(path())),
        R::Layout(L::GrantMismatch),
        R::Layout(L::OnlineOnly),
    ] {
        assert_eq!(outcome(error), Some(Unsupported));
    }
    for error in [
        R::InvalidConfig,
        R::InvalidPackedRefs,
        R::MissingOrPackedObject,
        R::InvalidObject,
        R::InvalidPack,
        R::PackUnavailable,
        R::MissingObject,
        R::InvalidRevision,
        R::MissingRevision,
        R::AmbiguousRevision,
        R::MissingCommitId,
        R::AmbiguousCommitId,
        R::MissingAncestor,
        R::NonCommitRevision,
        R::InvalidIndex,
        R::Layout(L::InvalidPath),
        R::Layout(L::InvalidPointer),
    ] {
        assert_eq!(outcome(error), Some(Unreadable));
    }
    for error in [
        R::LimitExceeded,
        R::ObjectTooLarge,
        R::DeadlineExceeded,
        R::Layout(L::LimitExceeded),
    ] {
        assert_eq!(outcome(error), Some(Limit));
    }
    for error in [R::Layout(L::Unavailable), R::PersonalIgnore] {
        assert_eq!(outcome(error), Some(Changed));
    }
    assert_eq!(outcome(R::Cancelled), None);
    for error in [
        SnapshotError::StaleGeneration.into(),
        SnapshotError::MissingEntry.into(),
        SnapshotError::ContentNotCaptured.into(),
        SnapshotError::CommittedOnly.into(),
        SnapshotError::GenerationOverflow.into(),
        Error::Denied.into(),
        Error::Unavailable.into(),
        RepositorySessionError::Busy,
        RepositorySessionError::DiffLimit,
        RepositorySessionError::DiffCancelled,
    ] {
        assert_eq!(super::rpc::refresh_failure(&error), None);
    }
}

// docs/API.md is the contract. The demo has no refresh, so its examples run here.
#[test]
fn api_document_refresh_examples_match_the_backend() {
    let document = include_str!("../../../../docs/API.md");
    let examples: Vec<(&str, Value)> = document
        .split("\n```json ")
        .skip(1)
        .filter_map(|part| {
            let (label, rest) = part.split_once('\n').unwrap();
            let (text, _) = rest.split_once("\n```").unwrap();
            let value = || serde_json::from_str(text).expect(text);
            label.starts_with("refresh_").then(|| (label, value()))
        })
        .collect();
    let labels: Vec<_> = examples.iter().map(|(label, _)| *label).collect();
    let pair = ["refresh_request", "refresh_reply"];
    assert_eq!(labels, [pair, pair].concat());

    let (repo, old) = staged();
    // The fixture gives the comparison the ID of the examples.
    let (manager, token, _) = redeemed(owner(&repo, HEAD, b"INDEX"), SCOPES, limits(), 1);
    assert_eq!(examples[0].1["resource"], manager.comparison_id);
    for (n, example) in examples.chunks(2).enumerate() {
        if n == 1 {
            let unmerged = [(FILE, old, b"file".as_slice(), 1 << 12, None)];
            fs::write(repo.git.join("index"), index(2, &unmerged, b"")).unwrap();
        }
        let request = serde_json::from_value(example[0].1.clone()).unwrap();
        assert_eq!(rpc(&manager, &token, &request).as_ref(), Ok(&example[1].1));
    }
}
