//! Synthetic repository-session evidence for SR-02–SR-14, SR-31–SR-32 and SR-40.
use super::*;
use crate::repository::{
    ComparisonMode, ReaderError,
    session_fixtures::{Repo, commit, index, with_capture_clock, with_interrupt, write_ref},
};
use gix_object::Kind;
use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicUsize},
        mpsc,
    },
    thread,
};

const SCOPES: &[Scope] = &[
    Scope::SessionRead,
    Scope::DiffRead,
    Scope::ContextRead,
    Scope::DiffRefresh,
];
const DENIED: RepositorySessionError = RepositorySessionError::Session(Error::Denied);

#[derive(Clone)]
struct TestClock(Arc<Mutex<Instant>>);
impl TestClock {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }
    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }
    fn advance(&self, seconds: u64) {
        *self.0.lock().unwrap() += Duration::from_secs(seconds);
    }
}

fn limits() -> TimeLimits {
    TimeLimits {
        ticket: Duration::from_secs(10),
        absolute: Duration::from_secs(30),
        idle: Duration::from_secs(5),
    }
}

fn owner(repo: &Repo, base: &[u8], target: &[u8]) -> SnapshotOwner {
    SnapshotOwner::new(
        repo.open().unwrap(),
        base,
        target,
        None,
        &AtomicBool::new(false),
    )
    .unwrap()
}

fn setup(
    owner: SnapshotOwner,
    scopes: &[Scope],
    time: TimeLimits,
    seed: u8,
) -> (Arc<RepositorySessionManager>, String, TestClock) {
    let clock = TestClock::new();
    let c = clock.clone();
    let sequence = AtomicU8::new(seed);
    let (manager, ticket) = RepositorySessionManager::create_with(
        owner,
        String::new(),
        scopes,
        time,
        [seed + 100; COMPARISON_ID_BYTES],
        move || c.now(),
        move || Ok([sequence.fetch_add(1, Ordering::SeqCst); CREDENTIAL_BYTES]),
    )
    .unwrap();
    (Arc::new(manager), ticket.to_hex(), clock)
}

fn redeemed(
    owner: SnapshotOwner,
    scopes: &[Scope],
    time: TimeLimits,
    seed: u8,
) -> (Arc<RepositorySessionManager>, String, TestClock) {
    let (manager, ticket, clock) = setup(owner, scopes, time, seed);
    let token = manager.redeem(&ticket).unwrap().to_hex();
    (manager, token, clock)
}

fn root(repo: &Repo) -> &std::path::Path {
    repo.git.parent().unwrap()
}

fn staged_and_work() -> (Repo, ObjectId) {
    let repo = Repo::new();
    let staged = repo.write_object(Kind::Blob, b"fixture-staged");
    fs::write(
        repo.git.join("index"),
        index(2, &[(0o100644, staged, b"file", 0, None)], b""),
    )
    .unwrap();
    fs::write(root(&repo).join("file"), b"fixture-work").unwrap();
    (repo, staged)
}

fn write_stage(repo: &Repo, staged: ObjectId) {
    fs::write(
        repo.git.join("index"),
        index(2, &[(0o100644, staged, b"file", 0, None)], b""),
    )
    .unwrap();
}

fn make_commit(repo: &Repo, entries: &[(u32, &[u8], ObjectId)], parents: &[ObjectId]) -> ObjectId {
    let mut body = Vec::new();
    for (mode, name, id) in entries {
        body.extend_from_slice(format!("{mode:o} ").as_bytes());
        body.extend_from_slice(name);
        body.push(0);
        body.extend_from_slice(id.as_slice());
    }
    let tree = repo.write_object(Kind::Tree, &body);
    commit(repo, tree, parents, "synthetic-session", 1)
}

fn summary(manager: &RepositorySessionManager, token: &str) -> (String, Vec<Scope>, u64) {
    match manager.dispatch(token, RepositoryRequest::Session).unwrap() {
        RepositoryResponse::Session {
            comparison_id,
            scopes,
            generation,
        } => (comparison_id, scopes, generation),
        _ => panic!("expected session summary"),
    }
}

fn comparison(id: &str, generation: u64) -> RepositoryRequest<'_> {
    RepositoryRequest::Comparison {
        comparison_id: id,
        generation,
    }
}

fn entry<'a>(
    id: &'a str,
    generation: u64,
    side: SnapshotSide,
    path: &'a [u8],
) -> RepositoryRequest<'a> {
    RepositoryRequest::Entry {
        comparison_id: id,
        generation,
        side,
        path,
    }
}

fn refresh(id: &str, generation: u64) -> RepositoryRequest<'_> {
    RepositoryRequest::Refresh {
        comparison_id: id,
        generation,
    }
}

fn entry_bytes(response: RepositoryResponse) -> Vec<u8> {
    match response {
        RepositoryResponse::Entry {
            content: Some(bytes),
            ..
        } => bytes,
        _ => panic!("expected entry bytes"),
    }
}

// SR-03, SR-06, SR-10–SR-14: an active token authorizes its own prepared comparison.
#[test]
fn authenticates_prepared_repository_session() {
    let (repo, _) = staged_and_work();
    let (manager, ticket) = RepositorySessionManager::create(
        owner(&repo, b"INDEX", b"WORK"),
        String::new(),
        SCOPES,
        TimeLimits::default(),
    )
    .unwrap();
    let ticket = ticket.to_hex();
    assert_eq!(
        manager.dispatch(&ticket, RepositoryRequest::Session),
        Err(DENIED)
    );
    assert!(matches!(manager.redeem("incorrect"), Err(Error::Denied)));
    let token = manager.redeem(&ticket).unwrap().to_hex();
    assert_ne!(token, ticket);
    assert!(matches!(manager.redeem(&ticket), Err(Error::Denied)));
    let (id, scopes, generation) = summary(&manager, &token);
    assert_eq!(scopes, SCOPES);
    assert_eq!(generation, 1);
    assert_eq!(id.len(), 32);
    assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(id, ticket[..32]);
    assert_ne!(id, token[..32]);
    assert_eq!(
        manager.dispatch(&id, RepositoryRequest::Session),
        Err(DENIED)
    );
    assert_eq!(manager.dispatch(&ticket, comparison(&id, 1)), Err(DENIED));
    assert!(matches!(
        manager.dispatch(&token, comparison(&id, 1)),
        Ok(RepositoryResponse::Comparison {
            generation: 1,
            base_entries: 1,
            target_entries: 1,
            ..
        })
    ));
    assert_eq!(
        entry_bytes(
            manager
                .dispatch(&token, entry(&id, 1, SnapshotSide::Target, b"file"))
                .unwrap()
        ),
        b"fixture-work"
    );
}

// SR-10–SR-14, SR-28, SR-31: only exact, changed logical paths and selected sides are returned.
#[test]
fn entry_reads_changed_paths_modes_and_raw_bytes() {
    let repo = Repo::new();
    let unchanged = repo.write_object(Kind::Blob, b"unchanged-content");
    let original = repo.write_object(Kind::Blob, b"before-content");
    let changed = repo.write_object(Kind::Blob, b"after-content\0\xff");
    let link = repo.write_object(Kind::Blob, b"../fixture-target");
    let gitlink = ObjectId::from_hex(b"3333333333333333333333333333333333333333").unwrap();
    let base = make_commit(
        &repo,
        &[
            (0o100644, b"changed", original),
            (0o100644, b"deleted", original),
            (0o100644, b"mode", unchanged),
            (0o100644, b"raw\xff", original),
            (0o100644, b"same", unchanged),
        ],
        &[],
    );
    write_ref(&repo, "HEAD", base.to_string().as_bytes());
    fs::write(
        repo.git.join("index"),
        index(
            2,
            &[
                (0o100644, changed, b"added", 0, None),
                (0o100644, changed, b"changed", 0, None),
                (0o120000, link, b"link", 0, None),
                (0o100755, unchanged, b"mode", 0, None),
                (0o100644, changed, b"raw\xff", 0, None),
                (0o100644, unchanged, b"same", 0, None),
                (0o160000, gitlink, b"submodule", 0, None),
            ],
            b"",
        ),
    )
    .unwrap();
    let (manager, token, _) = redeemed(owner(&repo, b"HEAD", b"INDEX"), SCOPES, limits(), 1);
    let (id, _, _) = summary(&manager, &token);
    assert_eq!(
        entry_bytes(
            manager
                .dispatch(&token, entry(&id, 1, SnapshotSide::Base, b"changed"))
                .unwrap()
        ),
        b"before-content"
    );
    assert_eq!(
        entry_bytes(
            manager
                .dispatch(&token, entry(&id, 1, SnapshotSide::Target, b"raw\xff"))
                .unwrap()
        ),
        b"after-content\0\xff"
    );
    assert_eq!(
        manager
            .dispatch(&token, entry(&id, 1, SnapshotSide::Target, b"mode"))
            .unwrap(),
        RepositoryResponse::Entry {
            generation: 1,
            side: SnapshotSide::Target,
            kind: CapturedEntryKind::Executable,
            id: unchanged,
            content: Some(b"unchanged-content".to_vec())
        }
    );
    assert_eq!(
        manager
            .dispatch(&token, entry(&id, 1, SnapshotSide::Target, b"link"))
            .unwrap(),
        RepositoryResponse::Entry {
            generation: 1,
            side: SnapshotSide::Target,
            kind: CapturedEntryKind::Symlink,
            id: link,
            content: Some(b"../fixture-target".to_vec())
        }
    );
    assert_eq!(
        manager
            .dispatch(&token, entry(&id, 1, SnapshotSide::Target, b"submodule"))
            .unwrap(),
        RepositoryResponse::Entry {
            generation: 1,
            side: SnapshotSide::Target,
            kind: CapturedEntryKind::Gitlink,
            id: gitlink,
            content: None
        }
    );
    for (side, path) in [
        (SnapshotSide::Base, b"added".as_slice()),
        (SnapshotSide::Target, b"deleted"),
        (SnapshotSide::Base, b"same"),
        (SnapshotSide::Target, b"same"),
        (SnapshotSide::Target, b"absent"),
    ] {
        assert_eq!(
            manager.dispatch(&token, entry(&id, 1, side, path)),
            Err(DENIED)
        );
    }
    assert_eq!(
        entry_bytes(
            manager
                .dispatch(&token, entry(&id, 1, SnapshotSide::Base, b"deleted"))
                .unwrap()
        ),
        b"before-content"
    );
    assert_eq!(
        entry_bytes(
            manager
                .dispatch(&token, entry(&id, 1, SnapshotSide::Target, b"added"))
                .unwrap()
        ),
        b"after-content\0\xff"
    );
    let raw = changed.to_string();
    assert_eq!(
        manager.dispatch(&token, entry(&id, 1, SnapshotSide::Target, raw.as_bytes())),
        Err(DENIED)
    );
    let response = manager
        .dispatch(&token, entry(&id, 1, SnapshotSide::Target, b"raw\xff"))
        .unwrap();
    let debug = format!("{response:?}");
    for sentinel in ["after-content", "raw", &raw, &token, &id] {
        assert!(!debug.contains(sentinel));
    }
    let response = manager.dispatch(&token, comparison(&id, 1)).unwrap();
    assert!(!format!("{response:?}").contains(&base.to_string()));
    assert!(
        matches!(response, RepositoryResponse::Comparison { comparison: SnapshotComparison { mode: ComparisonMode::Direct, requested_base: SnapshotEndpoint::Committed(pinned), target: SnapshotEndpoint::Index, .. }, .. } if pinned.commit == base)
    );
}

// SR-31: response ownership is limited to one bounded captured object.
#[test]
fn reads_one_entry_at_captured_size_limit() {
    let repo = Repo::new();
    let bytes = vec![b'x'; 512 * 1024];
    fs::write(root(&repo).join("large"), &bytes).unwrap();
    fs::write(root(&repo).join("other"), b"other-fixture").unwrap();
    let (manager, token, _) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let (id, _, _) = summary(&manager, &token);
    assert_eq!(
        entry_bytes(
            manager
                .dispatch(&token, entry(&id, 1, SnapshotSide::Target, b"large"))
                .unwrap()
        ),
        bytes
    );
    assert_eq!(
        entry_bytes(
            manager
                .dispatch(&token, entry(&id, 1, SnapshotSide::Target, b"other"))
                .unwrap()
        ),
        b"other-fixture"
    );
}

// T-03, T-06, SR-10–SR-14: no resource lock or stale detail for unauthorized requests.
#[test]
fn scope_resource_and_path_checks_precede_owner_access() {
    let (repo, _) = staged_and_work();
    let (only_session, token, _) = redeemed(
        owner(&repo, b"INDEX", b"WORK"),
        &[Scope::SessionRead],
        limits(),
        1,
    );
    let (id, scopes, _) = summary(&only_session, &token);
    assert_eq!(scopes, vec![Scope::SessionRead]);
    {
        let _locked = only_session.owner.lock().unwrap();
        assert_eq!(
            only_session.dispatch(&token, comparison(&id, 999)),
            Err(DENIED)
        );
        assert_eq!(
            only_session.dispatch(&token, entry(&id, 1, SnapshotSide::Target, b"file")),
            Err(DENIED)
        );
        assert_eq!(
            only_session.dispatch(&token, refresh(&id, 999)),
            Err(DENIED)
        );
    }
    let (read_only, token, _) = redeemed(
        owner(&repo, b"INDEX", b"WORK"),
        &[Scope::DiffRead],
        limits(),
        3,
    );
    let id = read_only.comparison_id.clone();
    assert_eq!(
        read_only.dispatch(&token, RepositoryRequest::Session),
        Err(DENIED)
    );
    assert!(read_only.dispatch(&token, comparison(&id, 1)).is_ok());
    let _locked = read_only.owner.lock().unwrap();
    assert_eq!(
        read_only.dispatch(&token, comparison("unrelated-resource", 999)),
        Err(DENIED)
    );
    assert_eq!(read_only.dispatch(&token, refresh(&id, 1)), Err(DENIED));
    assert_eq!(
        read_only.dispatch("invalid-token", comparison(&id, 1)),
        Err(DENIED)
    );
    let oversized = vec![b'a'; 4097];
    let oversized_component = vec![b'a'; 256];
    let deep = b"a/".repeat(65);
    for malformed in [
        b"".as_slice(),
        b"/file",
        b"file/",
        b"./file",
        b"a//b",
        b"../file",
        b"a/../file",
        b".GIT/file",
        b"file\0x",
        &oversized,
        &oversized_component,
        &deep,
    ] {
        let result = read_only.dispatch(&token, entry(&id, 1, SnapshotSide::Target, malformed));
        assert_eq!(result, Err(DENIED));
    }
    assert_eq!(
        read_only.dispatch(&token, comparison(&id, 1)),
        Err(RepositorySessionError::Busy)
    );
}

#[test]
fn refresh_scope_does_not_grant_summary_or_entry_reads() {
    let (repo, _) = staged_and_work();
    let (manager, token, _) = redeemed(
        owner(&repo, b"INDEX", b"WORK"),
        &[Scope::DiffRefresh],
        limits(),
        1,
    );
    let id = manager.comparison_id.clone();
    assert_eq!(
        manager.dispatch(&token, RepositoryRequest::Session),
        Err(DENIED)
    );
    assert_eq!(manager.dispatch(&token, comparison(&id, 1)), Err(DENIED));
    assert_eq!(
        manager.dispatch(&token, entry(&id, 1, SnapshotSide::Target, b"file")),
        Err(DENIED)
    );
    assert_eq!(
        manager.dispatch(&token, refresh(&id, 1)),
        Ok(RepositoryResponse::Refreshed { generation: 2 })
    );
}

#[test]
fn independent_managers_reject_cross_session_tokens_and_resources() {
    let (repo, _) = staged_and_work();
    let (a, a_token, _) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let (b, b_token, _) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 3);
    let (a_id, _, _) = summary(&a, &a_token);
    let (b_id, _, _) = summary(&b, &b_token);
    assert_ne!(a_id, b_id);
    assert_ne!(a_token, b_token);
    assert_eq!(a.dispatch(&b_token, comparison(&a_id, 1)), Err(DENIED));
    assert_eq!(a.dispatch(&a_token, comparison(&b_id, 1)), Err(DENIED));
    assert_eq!(
        b.dispatch(&a_token, RepositoryRequest::Session),
        Err(DENIED)
    );
    assert_eq!(b.dispatch(&b_token, refresh(&a_id, 1)), Err(DENIED));
    assert!(a.dispatch(&a_token, comparison(&a_id, 1)).is_ok());
    assert!(b.dispatch(&b_token, comparison(&b_id, 1)).is_ok());
}

#[test]
fn committed_only_cannot_advertise_or_execute_refresh() {
    let repo = Repo::new();
    let a = repo.write_object(Kind::Blob, b"first");
    let b = repo.write_object(Kind::Blob, b"second");
    let base = make_commit(&repo, &[(0o100644, b"file", a)], &[]);
    let tip = make_commit(&repo, &[(0o100644, b"file", b)], &[base]);
    let (manager, token, _) = redeemed(
        owner(
            &repo,
            base.to_string().as_bytes(),
            tip.to_string().as_bytes(),
        ),
        SCOPES,
        limits(),
        1,
    );
    let (id, scopes, generation) = summary(&manager, &token);
    let reads = [Scope::SessionRead, Scope::DiffRead, Scope::ContextRead];
    assert_eq!(scopes, reads);
    assert_eq!(generation, 1);
    let _locked = manager.owner.lock().unwrap();
    assert_eq!(manager.dispatch(&token, refresh(&id, 999)), Err(DENIED));
    let (demo, ticket) =
        SessionManager::create(Policy::new(ComparisonId::DemoA, SCOPES), limits()).unwrap();
    let token = demo.redeem(&ticket.to_hex()).unwrap().to_hex();
    assert_eq!(
        demo.dispatch(&token, "session:read", None),
        Ok(Response::Session {
            comparison: ComparisonId::DemoA,
            scopes: vec![Scope::SessionRead, Scope::DiffRead]
        })
    );
    assert_eq!(
        demo.dispatch(&token, "diff:refresh", Some("demo-a")),
        Err(Error::Denied)
    );
    assert_eq!(
        demo.dispatch(&token, "context:read", Some("demo-a")),
        Err(Error::Denied)
    );
}

// SR-12, SR-40: refresh uses the original pinned captured bytes even if refs and objects change.
#[test]
fn refresh_retains_original_committed_comparison() {
    let repo = Repo::new();
    let old = repo.write_object(Kind::Blob, b"original");
    let base = make_commit(&repo, &[(0o100644, b"file", old)], &[]);
    write_ref(&repo, "HEAD", base.to_string().as_bytes());
    let staged = repo.write_object(Kind::Blob, b"staged");
    write_stage(&repo, staged);
    let (manager, token, _) = redeemed(owner(&repo, b"HEAD", b"INDEX"), SCOPES, limits(), 1);
    let (id, _, _) = summary(&manager, &token);
    let before = manager.dispatch(&token, comparison(&id, 1)).unwrap();
    let updated = repo.write_object(Kind::Blob, b"updated");
    write_stage(&repo, updated);
    write_ref(&repo, "HEAD", b"invalid-ref-fixture");
    fs::remove_file(repo.loose_path(base)).unwrap();
    fs::remove_file(repo.loose_path(old)).unwrap();
    assert_eq!(
        manager.dispatch(&token, refresh(&id, 1)),
        Ok(RepositoryResponse::Refreshed { generation: 2 })
    );
    let after = manager.dispatch(&token, comparison(&id, 2)).unwrap();
    match (before, after) {
        (
            RepositoryResponse::Comparison {
                comparison: first, ..
            },
            RepositoryResponse::Comparison {
                comparison: second, ..
            },
        ) => assert_eq!(first, second),
        _ => panic!("expected comparison responses"),
    }
    assert_eq!(
        entry_bytes(
            manager
                .dispatch(&token, entry(&id, 2, SnapshotSide::Base, b"file"))
                .unwrap()
        ),
        b"original"
    );
    assert_eq!(
        entry_bytes(
            manager
                .dispatch(&token, entry(&id, 2, SnapshotSide::Target, b"file"))
                .unwrap()
        ),
        b"updated"
    );
    for request in [
        comparison(&id, 1),
        entry(&id, 1, SnapshotSide::Base, b"file"),
        refresh(&id, 1),
    ] {
        assert_eq!(
            manager.dispatch(&token, request),
            Err(RepositorySessionError::Snapshot(
                SnapshotError::StaleGeneration
            ))
        );
    }
}

#[test]
fn failed_refresh_preserves_both_sides_then_retry_advances_once() {
    let (repo, _) = staged_and_work();
    let (manager, token, _) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let (id, _, _) = summary(&manager, &token);
    fs::write(root(&repo).join("file"), b"new-work").unwrap();
    let missing = ObjectId::from_hex(b"4444444444444444444444444444444444444444").unwrap();
    write_stage(&repo, missing);
    assert_eq!(
        manager.dispatch(&token, refresh(&id, 1)),
        Err(RepositorySessionError::Snapshot(SnapshotError::Read(
            ReaderError::MissingObject
        )))
    );
    assert_eq!(summary(&manager, &token).2, 1);
    assert_eq!(
        entry_bytes(
            manager
                .dispatch(&token, entry(&id, 1, SnapshotSide::Base, b"file"))
                .unwrap()
        ),
        b"fixture-staged"
    );
    assert_eq!(
        entry_bytes(
            manager
                .dispatch(&token, entry(&id, 1, SnapshotSide::Target, b"file"))
                .unwrap()
        ),
        b"fixture-work"
    );
    let staged = repo.write_object(Kind::Blob, b"new-index");
    write_stage(&repo, staged);
    assert_eq!(
        manager.dispatch(&token, refresh(&id, 1)),
        Ok(RepositoryResponse::Refreshed { generation: 2 })
    );
    assert_eq!(
        entry_bytes(
            manager
                .dispatch(&token, entry(&id, 2, SnapshotSide::Base, b"file"))
                .unwrap()
        ),
        b"new-index"
    );
    assert_eq!(
        entry_bytes(
            manager
                .dispatch(&token, entry(&id, 2, SnapshotSide::Target, b"file"))
                .unwrap()
        ),
        b"new-work"
    );
}

#[test]
fn pending_ticket_expires_and_sets_cancellation() {
    let repo = Repo::new();
    let (manager, ticket, clock) = setup(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    assert_eq!(
        manager.dispatch(&ticket, RepositoryRequest::Session),
        Err(DENIED)
    );
    clock.advance(10);
    assert_eq!(manager.poll(), Ok(Some(EndReason::TicketExpired)));
    assert!(manager.lifecycle.cancelled.load(Ordering::Acquire));
    assert!(matches!(manager.redeem(&ticket), Err(Error::Denied)));
    assert_eq!(manager.revoke(), Ok(EndReason::TicketExpired));
}

// SR-08, SR-09: failed authorized operations cannot maintain the session.
#[test]
fn denied_failed_stale_and_busy_operations_do_not_renew_idle_deadline() {
    let (repo, _) = staged_and_work();
    let (manager, token, clock) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let (id, _, _) = summary(&manager, &token);
    clock.advance(4);
    assert_eq!(
        manager.dispatch(&token, comparison("other", 1)),
        Err(DENIED)
    );
    assert_eq!(
        manager.dispatch(&token, entry(&id, 1, SnapshotSide::Target, b"unknown")),
        Err(DENIED)
    );
    assert_eq!(
        manager.dispatch(&token, comparison(&id, 9)),
        Err(RepositorySessionError::Snapshot(
            SnapshotError::StaleGeneration
        ))
    );
    {
        let _locked = manager.owner.lock().unwrap();
        assert_eq!(
            manager.dispatch(&token, comparison(&id, 1)),
            Err(RepositorySessionError::Busy)
        );
    }
    fs::write(repo.git.join("index"), b"invalid-index").unwrap();
    assert_eq!(
        manager.dispatch(&token, refresh(&id, 1)),
        Err(RepositorySessionError::Snapshot(SnapshotError::Read(
            ReaderError::InvalidIndex
        )))
    );
    clock.advance(1);
    assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));
    assert!(manager.lifecycle.cancelled.load(Ordering::Acquire));
    assert_eq!(manager.dispatch(&token, comparison(&id, 1)), Err(DENIED));
}

#[test]
fn successful_reads_and_refresh_renew_idle_but_never_absolute_lifetime() {
    let (repo, _) = staged_and_work();
    let time = TimeLimits {
        absolute: Duration::from_secs(12),
        ..limits()
    };
    let (manager, token, clock) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, time, 1);
    let (id, _, _) = summary(&manager, &token);
    clock.advance(4);
    assert!(manager.dispatch(&token, comparison(&id, 1)).is_ok());
    clock.advance(4);
    assert_eq!(
        manager.dispatch(&token, refresh(&id, 1)),
        Ok(RepositoryResponse::Refreshed { generation: 2 })
    );
    clock.advance(3);
    assert!(
        manager
            .dispatch(&token, entry(&id, 2, SnapshotSide::Target, b"file"))
            .is_ok()
    );
    clock.advance(1);
    assert_eq!(manager.dispatch(&token, comparison(&id, 2)), Err(DENIED));
    assert_eq!(manager.poll(), Ok(Some(EndReason::AbsoluteLifetime)));
    assert!(manager.lifecycle.cancelled.load(Ordering::Acquire));
}

#[test]
fn rechecks_session_after_owner_lock_before_authorized_work() {
    let repo = Repo::new();
    let start = Instant::now();
    let expire = Arc::new(AtomicBool::new(false));
    let calls = AtomicUsize::new(0);
    let flag = Arc::clone(&expire);
    let random = AtomicU8::new(1);
    let (manager, ticket) = RepositorySessionManager::create_with(
        owner(&repo, b"INDEX", b"WORK"),
        String::new(),
        SCOPES,
        limits(),
        [0; COMPARISON_ID_BYTES],
        move || {
            if flag.load(Ordering::Acquire) && calls.fetch_add(1, Ordering::Relaxed) > 0 {
                start + Duration::from_secs(5)
            } else {
                start
            }
        },
        move || Ok([random.fetch_add(1, Ordering::Relaxed); 32]),
    )
    .unwrap();
    let token = manager.redeem(&ticket.to_hex()).unwrap().to_hex();
    expire.store(true, Ordering::Release);
    assert_eq!(
        manager.dispatch_with(&token, RepositoryRequest::Session, |_, _| panic!(
            "expired session reached owner work"
        )),
        Err(DENIED)
    );
    assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));
}

// SR-08–SR-14, SR-32: lock ownership does not keep a session alive or block revocation.
#[test]
fn in_flight_success_and_repository_failure_are_denied_after_terminal_transition() {
    for revoked in [true, false] {
        for successful in [true, false] {
            let (repo, _) = staged_and_work();
            let (manager, token, clock) =
                redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
            let (id, _, _) = summary(&manager, &token);
            fs::write(root(&repo).join("file"), b"candidate-work").unwrap();
            if !successful {
                fs::write(repo.git.join("index"), b"invalid-index-fixture").unwrap();
            }
            let (started_tx, started_rx) = mpsc::channel();
            let (resume_tx, resume_rx) = mpsc::channel();
            let worker = Arc::clone(&manager);
            let worker_token = token.clone();
            let worker_id = id.clone();
            let operation = thread::spawn(move || {
                worker.dispatch_with(&worker_token, refresh(&worker_id, 1), |owner, request| {
                    let outcome = worker.execute(owner, request);
                    assert_eq!(outcome.is_ok(), successful);
                    started_tx.send(()).unwrap();
                    resume_rx.recv().unwrap();
                    assert!(worker.lifecycle.cancelled.load(Ordering::Acquire));
                    outcome
                })
            });
            started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert_eq!(
                manager.dispatch(&token, comparison(&id, 1)),
                Err(RepositorySessionError::Busy)
            );
            assert_eq!(
                manager.dispatch("incorrect", comparison(&id, 1)),
                Err(DENIED)
            );
            assert_eq!(
                manager.dispatch(&token, comparison("other-resource", 1)),
                Err(DENIED)
            );
            let (finished_tx, finished_rx) = mpsc::channel();
            let ending = Arc::clone(&manager);
            let termination = thread::spawn(move || {
                let reason = if revoked {
                    ending.revoke().unwrap()
                } else {
                    clock.advance(5);
                    ending.poll().unwrap().unwrap()
                };
                finished_tx.send(reason).unwrap();
            });
            let reason = finished_rx.recv_timeout(Duration::from_secs(2));
            resume_tx.send(()).unwrap();
            termination.join().unwrap();
            assert_eq!(
                reason.unwrap(),
                if revoked {
                    EndReason::Revoked
                } else {
                    EndReason::IdleTimeout
                }
            );
            assert_eq!(operation.join().unwrap(), Err(DENIED));
            assert_eq!(
                manager.dispatch(&token, RepositoryRequest::Session),
                Err(DENIED)
            );
        }
    }
}

#[test]
fn final_clock_recheck_denies_expired_result_without_poll() {
    let (repo, _) = staged_and_work();
    let (manager, token, clock) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let (id, _, _) = summary(&manager, &token);
    let result = manager.dispatch_with(&token, refresh(&id, 1), |owner, request| {
        let result = manager.execute(owner, request);
        assert!(result.is_ok());
        clock.advance(5);
        result
    });
    assert_eq!(result, Err(DENIED));
    assert!(manager.lifecycle.cancelled.load(Ordering::Acquire));
    assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));
}

#[test]
fn active_refresh_observes_terminal_cancellation_without_publication() {
    let (repo, _) = staged_and_work();
    let (manager, token, _) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let (id, _, _) = summary(&manager, &token);
    let outcome = manager.dispatch_with(&token, refresh(&id, 1), |owner, request| {
        assert_eq!(manager.revoke(), Ok(EndReason::Revoked));
        assert!(manager.lifecycle.cancelled.load(Ordering::Acquire));
        let outcome = manager.execute(owner, request);
        assert_eq!(
            outcome,
            Err(RepositorySessionError::Snapshot(SnapshotError::Read(
                ReaderError::Cancelled
            )))
        );
        assert_eq!(owner.current().generation(), 1);
        outcome
    });
    assert_eq!(outcome, Err(DENIED));
    assert_eq!(manager.poll(), Ok(Some(EndReason::Revoked)));
}

#[test]
fn poisoned_owner_or_lifecycle_lock_fails_closed() {
    let repo = Repo::new();
    let (manager, token, _) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let (id, _, _) = summary(&manager, &token);
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _owner = manager.owner.lock().unwrap();
        panic!("synthetic owner poison");
    }));
    assert!(panic.is_err());
    assert_eq!(
        manager.dispatch("invalid-token", comparison(&id, 1)),
        Err(DENIED)
    );
    assert_eq!(
        manager.dispatch(&token, comparison("wrong-resource", 1)),
        Err(DENIED)
    );
    assert_eq!(
        manager.dispatch(&token, comparison(&id, 1)),
        Err(RepositorySessionError::Session(Error::Unavailable))
    );
    assert_eq!(manager.poll(), Ok(None));
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _state = manager.lifecycle.state.lock().unwrap();
        panic!("synthetic lifecycle poison");
    }));
    assert!(panic.is_err());
    assert_eq!(
        manager.dispatch(&token, comparison(&id, 1)),
        Err(RepositorySessionError::Session(Error::Unavailable))
    );
    assert!(manager.lifecycle.cancelled.load(Ordering::Acquire));
}

mod changed;
mod context;
mod diff;
mod open;
mod refresh;
mod review;

// SR-08, SR-31, SR-40: a deadline-limited refresh must not renew inactivity.
#[test]
fn staged_refresh_deadline_does_not_renew_idle() {
    let (repo, _) = staged_and_work();
    let tree = repo.write_object(Kind::Tree, b"");
    let base = commit(&repo, tree, &[], "base", 1);
    write_ref(&repo, "HEAD", base.to_string().as_bytes());
    let (manager, token, clock) = redeemed(owner(&repo, b"HEAD", b"INDEX"), SCOPES, limits(), 1);
    let (id, _, _) = summary(&manager, &token);
    clock.advance(4);
    let (result, _) = with_capture_clock(1, || manager.dispatch(&token, refresh(&id, 1)));
    assert_eq!(
        result,
        Err(RepositorySessionError::Snapshot(SnapshotError::Read(
            ReaderError::DeadlineExceeded
        )))
    );
    clock.advance(1);
    assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));
}
