//! US-019: disposable Git objects and one local listener per case.
use super::*;
use crate::session::Error;
use crate::{
    repository::{
        SnapshotOwner,
        session_fixtures::{Repo, commit, index, write_ref},
    },
    session::RepositorySessionManager,
};
use gix_object::Kind;
use serde_json::{Value, json};
use std::{io::Read, sync::Mutex, time::Instant};

const SUMMARY: &str = r#"{"v":11,"id":1,"op":"session:read","resource":null}"#;
const READS: &[Scope] = &[Scope::SessionRead, Scope::DiffRead];
const ALL: &[Scope] = &[Scope::SessionRead, Scope::DiffRead, Scope::DiffRefresh];

fn staged(entries: &[(&[u8], &[u8])]) -> (Repo, SnapshotOwner) {
    let repo = Repo::new();
    let tree = repo.write_object(Kind::Tree, b"");
    let base = commit(&repo, tree, &[], "fixture", 1);
    write_ref(&repo, "HEAD", base.to_string().as_bytes());
    let entries: Vec<_> = entries
        .iter()
        .map(|(path, bytes)| {
            (
                0o100644,
                repo.write_object(Kind::Blob, bytes),
                *path,
                0,
                None,
            )
        })
        .collect();
    std::fs::write(repo.git.join("index"), index(2, &entries, b"")).unwrap();
    let owner = SnapshotOwner::new(
        repo.open().unwrap(),
        b"HEAD",
        b"INDEX",
        None,
        &AtomicBool::new(false),
    )
    .unwrap();
    (repo, owner)
}

struct Fixture {
    server: Arc<Server>,
    address: std::net::SocketAddr,
    task: tokio::task::JoinHandle<Result<&'static str, &'static str>>,
    now: Arc<Mutex<Instant>>,
    ticket: String,
}

impl Fixture {
    async fn new(owner: SnapshotOwner, scopes: &[Scope]) -> Self {
        let now = Arc::new(Mutex::new(Instant::now()));
        let clock = Arc::clone(&now);
        let limits = TimeLimits {
            idle: Duration::from_secs(5),
            absolute: Duration::from_secs(30),
            ..TimeLimits::default()
        };
        let (manager, ticket) =
            RepositorySessionManager::fixture_with_clock(owner, scopes, limits, move || {
                *clock.lock().unwrap()
            })
            .unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let authority = address.to_string();
        let server = Arc::new(Server {
            sessions: Backend::Repository(Arc::new(manager)),
            busy: Arc::new(AtomicBool::new(false)),
            origin: format!("http://{authority}"),
            authority,
            #[cfg(feature = "tunnel")]
            shared: false,
            #[cfg(feature = "tunnel")]
            confirm: false,
        });
        let task = tokio::spawn(serve_loop(
            listener,
            Arc::clone(&server),
            std::future::pending(),
        ));
        Self {
            server,
            address,
            task,
            now,
            ticket: ticket.to_hex(),
        }
    }

    async fn post(&self, path: &str, token: Option<&str>, body: &str) -> (u16, Value) {
        let auth = token
            .map(|token| format!("Authorization: Bearer {token}\r\n"))
            .unwrap_or_default();
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.server.authority,
            self.server.origin,
            body.len()
        );
        let address = self.address;
        // Its own thread, so that a client never takes the place of a worker.
        let (finish, client) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let mut socket =
                std::net::TcpStream::connect_timeout(&address, Duration::from_secs(2)).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            socket.write_all(request.as_bytes()).unwrap();
            let mut bytes = Vec::new();
            socket.read_to_end(&mut bytes).unwrap();
            let _ = finish.send(bytes);
        });
        let bytes = timeout(Duration::from_secs(3), client)
            .await
            .unwrap()
            .unwrap();
        let response = std::str::from_utf8(&bytes).unwrap();
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        assert!(headers.contains("cache-control: no-store"));
        assert!(headers.contains("referrer-policy: no-referrer"));
        assert!(headers.contains("x-content-type-options: nosniff"));
        let status = headers.split_whitespace().nth(1).unwrap().parse().unwrap();
        assert!(body.len() <= MAX_RESPONSE_BYTES);
        let value = serde_json::from_str(body).unwrap();
        (status, value)
    }

    fn advance(&self, seconds: u64) {
        *self.now.lock().unwrap() += Duration::from_secs(seconds);
    }

    async fn reject(&self, token: Option<&str>, body: &str, expected: u16) {
        let (status, response) = self.post("/api/rpc", token, body).await;
        assert_eq!(status, expected);
        assert!(response == json!({"error":"request rejected"}));
    }

    async fn redeem(&self) -> String {
        let (status, data) = self
            .post(
                "/api/session/redeem",
                None,
                &json!({"ticket":self.ticket}).to_string(),
            )
            .await;
        assert_eq!(status, 200);
        data["token"].as_str().unwrap().to_owned()
    }
    async fn rpc(&self, token: &str, body: &str) -> Value {
        let (status, result) = self.post("/api/rpc", Some(token), body).await;
        assert_eq!(status, 200);
        let encoded = result.to_string();
        assert!(!encoded.contains(token) && !encoded.contains(&self.ticket));
        result
    }
    async fn comparison(&self, token: &str) -> String {
        self.rpc(token, SUMMARY).await["result"]["comparison"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.server.sessions.revoke();
        self.task.abort();
    }
}

fn page(id: &str, after: usize) -> String {
    json!({"v":11,"id":2,"op":"diff:manifest","resource":id,"generation":1,"after":after})
        .to_string()
}

fn manifest(id: &str) -> String {
    page(id, 0)
}

fn detail(id: &str, file: &str) -> String {
    json!({"v":11,"id":3,"op":"diff:detail","resource":id,"generation":1,"fileId":file,"open":false,"after":0})
        .to_string()
}

fn refresh(id: &str, generation: u64) -> String {
    json!({"v":11,"id":4,"op":"diff:refresh","resource":id,"generation":generation}).to_string()
}

fn request(body: &str) -> RpcRequest {
    serde_json::from_str(body).unwrap()
}

// SR-01–07, SR-10–14, SR-24, SR-36: actual redemption and authorized summary.
#[tokio::test]
async fn repository_session_summary_uses_prepared_scope_and_identity() {
    let (_repo, owner) = staged(&[(b"file", b"fixture\n")]);
    let fixture = Fixture::new(owner, READS).await;
    let token = fixture.redeem().await;
    let response = fixture.rpc(&token, SUMMARY).await;
    let id = response["result"]["comparison"].as_str().unwrap();
    assert!(
        id.len() == 32
            && id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    assert!(
        response
            == json!({"v":11,"id":1,"result":{"comparison":id,"generation":1,"scopes":["session:read","diff:read"]}})
    );
}

// SR-10–14, SR-40: serving a pinned committed comparison never reopens refs.
#[tokio::test]
async fn committed_manifest_and_detail_stay_pinned_after_refs_move() {
    let repo = Repo::new();
    let empty = repo.write_object(Kind::Tree, b"");
    let base = commit(&repo, empty, &[], "base", 1);
    let blob = repo.write_object(Kind::Blob, b"fixture line\r\nlast");
    let mut tree = b"100644 file\0".to_vec();
    tree.extend_from_slice(blob.as_slice());
    let target = commit(
        &repo,
        repo.write_object(Kind::Tree, &tree),
        &[base],
        "target",
        2,
    );
    write_ref(&repo, "refs/heads/main", base.to_string().as_bytes());
    write_ref(&repo, "refs/heads/topic", target.to_string().as_bytes());
    let owner = SnapshotOwner::new(
        repo.open().unwrap(),
        b"main",
        b"topic",
        None,
        &AtomicBool::new(false),
    )
    .unwrap();
    let fixture = Fixture::new(owner, READS).await;
    write_ref(&repo, "refs/heads/topic", base.to_string().as_bytes());
    let token = fixture.redeem().await;
    let id = fixture.comparison(&token).await;
    let result = fixture.rpc(&token, &manifest(&id)).await;
    assert!(
        result
            == json!({"v":11,"id":2,"result":{
                "id":id,"generation":1,"text":"Repository comparison","listed":true,"total":1,"after":0,"files":[{
                    "id":"f1","change":"added","oldPath":null,"newPath":"66696c65","oldMode":null,"newMode":"100644","closed":null
                }]
            }})
    );
    let result = fixture.rpc(&token, &detail(&id, "f1")).await;
    assert!(
        result
            == json!({"v":11,"id":3,"result":{"id":id,"generation":1,"fileId":"f1","detail":{
                "kind":"text","total":2,"after":0,"outline":null,"rest":0,"hunks":[{"oldStart":0,"oldCount":0,"newStart":1,"newCount":2,"continues":false,"rows":[
                    {"kind":"addition","old":null,"new":1,"text":"fixture line","ending":"crlf","cut":null},
                    {"kind":"addition","old":null,"new":2,"text":"last","ending":"none","cut":null}
                ]}]
            }}})
    );
}

// SR-08, SR-31, SR-40: a bounded unavailable detail is not activity.
#[tokio::test]
async fn staged_detail_limits_renew_only_after_success_and_shutdown_on_idle() {
    // One line more than a text diff can have.
    let large = vec![b'\n'; 131_073];
    let (repo, owner) = staged(&[(b"empty", b""), (b"large", &large)]);
    let mut fixture = Fixture::new(owner, READS).await;
    std::fs::write(repo.git.join("index"), b"changed after capture").unwrap();
    let token = fixture.redeem().await;
    let id = fixture.comparison(&token).await;
    let result = fixture.rpc(&token, &manifest(&id)).await;
    assert_eq!(result["result"]["files"].as_array().unwrap().len(), 2);
    fixture.advance(4);
    let result = fixture.rpc(&token, &detail(&id, "f1")).await;
    assert!(
        result["result"]["detail"]
            == json!({"kind":"text","total":0,"after":0,"outline":null,"rest":0,"hunks":[]})
    );
    fixture.advance(4);
    let result = fixture.rpc(&token, &detail(&id, "f2")).await;
    assert!(
        result
            == json!({"v":11,"id":3,"result":{"id":id,"generation":1,"fileId":"f2","detail":{"kind":"unavailable","reason":"limit"}}})
    );
    fixture.reject(Some(&token), &detail(&id, "f3"), 403).await;
    fixture
        .reject(Some(&token), &manifest(&"0".repeat(32)), 403)
        .await;
    fixture.advance(1);
    let outcome = timeout(Duration::from_secs(2), &mut fixture.task).await;
    assert_eq!(outcome.unwrap().unwrap(), Ok("idle timeout"));
}

// M2-01, M2-05, SR-31: follow every page over HTTP and read a later detail.
#[tokio::test]
async fn large_manifest_is_paged_over_http() {
    // 150 long paths cannot fit one response, but stay within 2 MiB of hex.
    let directory = vec!["x".repeat(250); 8].join("/");
    let names: Vec<_> = (0..150)
        .map(|i| format!("{directory}/file-{i:03}"))
        .collect();
    let entries: Vec<_> = names
        .iter()
        .map(|name| (name.as_bytes(), b"text\n".as_slice()))
        .collect();
    let (_repo, owner) = staged(&entries);
    let large = Fixture::new(owner, READS).await;
    let token = large.redeem().await;
    let id = large.comparison(&token).await;
    let mut after = 0;
    let mut pages = 0;
    while after < names.len() {
        let result = large.rpc(&token, &page(&id, after)).await["result"].clone();
        assert!(result["listed"] == true && result["total"] == 150 && result["after"] == after);
        let files = result["files"].as_array().unwrap();
        assert!(!files.is_empty());
        for file in files {
            assert!(file["id"] == format!("f{}", after + 1));
            assert!(file["newPath"].as_str().unwrap().len() == 2 * names[after].len());
            after += 1;
        }
        pages += 1;
    }
    assert!(pages > 2);
    let result = large.rpc(&token, &detail(&id, "f150")).await;
    assert!(result["result"]["detail"]["hunks"][0]["rows"][0]["text"] == "text");
    large.reject(Some(&token), &page(&id, 150), 403).await;
    large.reject(Some(&token), &page(&id, 2000), 400).await;
    large.reject(Some(&token), &detail(&id, "f151"), 403).await;
    large.reject(Some(&token), &detail(&id, "f2001"), 400).await;
    large
        .reject(
            Some(&token),
            &manifest(&id).replace("\"after\":0,", ""),
            400,
        )
        .await;
}

// ADR 0022: closed content crosses HTTP only for an explicit, allowed request.
#[tokio::test]
async fn closed_content_is_opened_over_http() {
    let (_repo, owner) = staged(&[(b"Cargo.lock", b"locked"), (b"plain", b"text\n")]);
    let fixture = Fixture::new(owner, READS).await;
    let token = fixture.redeem().await;
    let id = fixture.comparison(&token).await;
    let list = fixture.rpc(&token, &manifest(&id)).await;
    assert!(list["result"]["files"][0]["closed"] == "lockfile");
    let closed = fixture.rpc(&token, &detail(&id, "f1")).await["result"]["detail"].clone();
    assert!(closed["kind"] == "closed" && closed["old"].is_null() && closed["new"]["size"] == 6);
    let open = |file| detail(&id, file).replace("\"open\":false", "\"open\":true");
    let opened = fixture.rpc(&token, &open("f1")).await["result"]["detail"].clone();
    assert!(opened["hunks"][0]["rows"][0]["text"] == "locked");
    fixture.reject(Some(&token), &open("f2"), 403).await;
    let missing = detail(&id, "f1").replace(",\"open\":false", "");
    assert!(missing != detail(&id, "f1"));
    fixture.reject(Some(&token), &missing, 400).await;
}

// US-029, SR-31: follow every page of one file over HTTP.
#[tokio::test]
async fn long_detail_is_paged_over_http() {
    let lines: Vec<_> = (0..5000).map(|n| format!("line {n}")).collect();
    let content = lines.join("\n");
    let (_repo, owner) = staged(&[(b"long", content.as_bytes()), (b"short", b"text\n")]);
    let fixture = Fixture::new(owner, READS).await;
    let token = fixture.redeem().await;
    let id = fixture.comparison(&token).await;
    let at = |file: &str, after: &str| {
        detail(&id, file).replace("\"after\":0", &format!("\"after\":{after}"))
    };
    let mut received = Vec::new();
    let mut pages = 0;
    while received.len() < lines.len() {
        let after = received.len().to_string();
        let page = fixture.rpc(&token, &at("f1", &after)).await["result"]["detail"].clone();
        assert!(page["total"] == 5000 && page["after"] == received.len());
        assert!(page["hunks"][0]["continues"] == (pages > 0));
        for row in page["hunks"][0]["rows"].as_array().unwrap() {
            received.push(row["text"].as_str().unwrap().to_owned());
        }
        pages += 1;
    }
    assert!(received == lines && pages == 3);
    for (file, after, status) in [
        ("f1", "5000", 403),
        ("f1", "262143", 403),
        ("f2", "1", 403),
        ("f1", "262144", 400),
        ("f1", "-1", 400),
        ("f1", "1.0", 400),
        ("f1", "\"0\"", 400),
        ("f1", "null", 400),
    ] {
        fixture.reject(Some(&token), &at(file, after), status).await;
    }
    let missing = detail(&id, "f1").replace("\"after\":0,", "");
    assert!(missing != detail(&id, "f1"));
    fixture.reject(Some(&token), &missing, 400).await;
}

#[tokio::test]
async fn empty_and_unlisted_manifests_are_distinct() {
    let (_repo, owner) = staged(&[]);
    let empty = Fixture::new(owner, READS).await;
    let token = empty.redeem().await;
    let id = empty.comparison(&token).await;
    let result = empty.rpc(&token, &manifest(&id)).await;
    assert!(result["result"]["listed"] == true && result["result"]["total"] == 0);
    empty.reject(Some(&token), &detail(&id, "f1"), 403).await;

    let names: Vec<_> = (0..2001).map(|i| format!("file-{i:04}")).collect();
    let entries: Vec<_> = names
        .iter()
        .map(|name| (name.as_bytes(), b"text".as_slice()))
        .collect();
    let (_repo, owner) = staged(&entries);
    let large = Fixture::new(owner, READS).await;
    let token = large.redeem().await;
    let id = large.comparison(&token).await;
    let result = large.rpc(&token, &manifest(&id)).await;
    assert!(result["result"]["listed"] == false && result["result"]["total"] == 2001);
    large.reject(Some(&token), &page(&id, 1), 403).await;
    large.reject(Some(&token), &detail(&id, "f1"), 403).await;
}

// SR-10–14, SR-17, SR-36: malformed syntax and independent grants.
#[tokio::test]
async fn strict_rpc_and_cross_session_denials_are_redacted() {
    let (_a, owner) = staged(&[(b"file", b"fixture")]);
    let a = Fixture::new(owner, READS).await;
    let (_b, owner) = staged(&[]);
    let b = Fixture::new(owner, &[Scope::SessionRead]).await;
    let (_c, owner) = staged(&[]);
    let c = Fixture::new(owner, &[Scope::DiffRead]).await;
    let token = a.redeem().await;
    let other = b.redeem().await;
    let diff_only = c.redeem().await;
    let id = a.comparison(&token).await;
    let other_id = b.comparison(&other).await;
    let (status, result) = a
        .post(
            "/api/session/redeem",
            None,
            &json!({"ticket":a.ticket}).to_string(),
        )
        .await;
    assert_eq!(status, 403);
    assert!(result == json!({"error":"request rejected"}));
    a.reject(None, SUMMARY, 403).await;
    a.reject(Some(&a.ticket), SUMMARY, 403).await;
    a.reject(Some(&other), &manifest(&id), 403).await;
    a.reject(Some(&token), &manifest(&other_id), 403).await;
    a.reject(Some(&token), &detail(&other_id, "f1"), 403).await;
    b.reject(Some(&other), &manifest(&other_id), 403).await;
    b.reject(Some(&other), &detail(&other_id, "f1"), 403).await;
    c.reject(Some(&diff_only), SUMMARY, 403).await;
    a.reject(
        Some(&token),
        &manifest(&id).replace("\"generation\":1", "\"generation\":2"),
        403,
    )
    .await;
    a.reject(
        Some(&token),
        &detail(&id, "f1").replace("\"generation\":1", "\"generation\":2"),
        403,
    )
    .await;
    a.reject(Some(&token), &detail(&id, "f2000"), 403).await;
    for resource in [
        "demo-a".to_owned(),
        "a".repeat(31),
        "a".repeat(33),
        "A".repeat(32),
        "g".repeat(32),
        "a".repeat(31) + "\n",
    ] {
        a.reject(Some(&token), &manifest(&resource), 400).await;
    }
    for body in [
        r#"{"v":11,"id":1,"op":"session:read"}"#,
        r#"{"v":11,"id":1,"op":"session:read","resource":null,"resource":null}"#,
        r#"{"v":11,"id":1,"op":"session:read","resource":null,"path":"fixture"}"#,
        r#"{"v":9,"id":1,"op":"session:read","resource":null}"#,
        r#"{"v":11,"id":0,"op":"session:read","resource":null}"#,
        r#"{"v":11,"id":9007199254740992,"op":"session:read","resource":null}"#,
        r#"{"v":11,"id":1,"op":"diff:refresh","resource":null}"#,
        r#"{"v":11,"id":1,"op":"entry:read","resource":null}"#,
        r#"{"v":11,"id":1,"op":"diff:read","resource":null}"#,
        r#"{"v":11,"id":1,"op":"comparison:read","resource":null}"#,
        r#"[]"#,
    ] {
        a.reject(Some(&token), body, 400).await;
    }
    for file in ["f01", "f0", "f2001", "f1\n", "file"] {
        a.reject(Some(&token), &detail(&id, file), 400).await;
    }
    a.reject(
        Some(&token),
        &detail(&id, "f1").replace("\"generation\":1", "\"generation\":0"),
        400,
    )
    .await;
    a.reject(
        Some(&token),
        &detail(&id, "f1").replace("\"generation\":1", "\"generation\":2147483648"),
        400,
    )
    .await;
    a.reject(
        Some(&token),
        &detail(&id, "f1").replace("\"generation\":1", "\"generation\":1,\"generation\":1"),
        400,
    )
    .await;
    a.reject(Some(&token), &"x".repeat(MAX_BYTES + 1), 413)
        .await;
    assert!(a.rpc(&token, &detail(&id, "f1")).await["result"]["detail"]["kind"] == "text");
}

// SR-08, SR-10–14, SR-31: preflight auth always precedes admission.
#[tokio::test]
async fn busy_worker_and_inflight_response_release_only_on_drop() {
    let (_repo, owner) = staged(&[(b"file", b"fixture")]);
    let fixture = Fixture::new(owner, READS).await;
    let token = fixture.redeem().await;
    let id = fixture.comparison(&token).await;
    let server = &fixture.server;
    let call = || request(&detail(&id, "f1"));
    let pending = server.prepare_rpc(&token, call()).unwrap();
    assert!(matches!(
        server.prepare_rpc(&token, call()),
        Err(Error::Unavailable)
    ));
    assert!(matches!(
        server.prepare_rpc(&fixture.ticket, call()),
        Err(Error::Denied)
    ));
    assert!(matches!(
        server.prepare_rpc(&token, request(&manifest(&"0".repeat(32)))),
        Err(Error::Denied)
    ));
    assert!(matches!(
        server.prepare_rpc(&token, request(&detail(&id, "f0"))),
        Err(Error::Denied)
    ));
    assert!(matches!(
        server.prepare_rpc(
            &token,
            request(&manifest(&id).replace("\"generation\":1", "\"generation\":2"))
        ),
        Err(Error::Denied)
    ));
    fixture.reject(Some(&token), &detail(&id, "f1"), 403).await;
    drop(pending);
    let work = server.prepare_rpc(&token, call()).unwrap();
    let reply = server.deliver_rpc(&token, work.run().unwrap());
    assert_eq!(reply.status(), StatusCode::OK);
    let bytes = reply.into_body().collect().await.unwrap().to_bytes();
    let second = bytes.clone();
    drop(bytes);
    assert!(matches!(
        server.prepare_rpc(&token, call()),
        Err(Error::Unavailable)
    ));
    drop(second);
    assert!(server.prepare_rpc(&token, call()).is_ok());
}

// SR-09, SR-32: abandonment cannot release a still-running blocking worker.
// The worker's final check denies the pending request after shutdown.
#[tokio::test]
async fn abandoned_worker_keeps_permit_until_terminal_cancellation() {
    let (_repo, owner) = staged(&[(b"file", b"fixture")]);
    let mut fixture = Fixture::new(owner, READS).await;
    let token = fixture.redeem().await;
    let id = fixture.comparison(&token).await;
    let work = fixture
        .server
        .prepare_rpc(&token, request(&detail(&id, "f1")))
        .unwrap();
    let (started, ready) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let (finished, done) = std::sync::mpsc::channel();
    let task = tokio::task::spawn_blocking(move || {
        started.send(()).unwrap();
        wait.recv_timeout(Duration::from_secs(3)).unwrap();
        let denied = matches!(work.run(), Err(Error::Denied));
        finished.send(denied).unwrap();
    });
    timeout(
        Duration::from_secs(2),
        tokio::task::spawn_blocking(move || ready.recv().unwrap()),
    )
    .await
    .unwrap()
    .unwrap();
    drop(task);
    fixture.reject(Some(&token), &manifest(&id), 403).await;
    assert!(fixture.server.busy.load(Ordering::Acquire));
    fixture.advance(5);
    assert_eq!(
        timeout(Duration::from_secs(2), &mut fixture.task)
            .await
            .unwrap()
            .unwrap(),
        Ok("idle timeout")
    );
    assert!(fixture.server.busy.load(Ordering::Acquire));
    release.send(()).unwrap();
    assert!(
        tokio::task::spawn_blocking(move || done.recv_timeout(Duration::from_secs(2)).unwrap())
            .await
            .unwrap()
    );
    assert!(!fixture.server.busy.load(Ordering::Acquire));
}

// SR-08, SR-09, SR-14: even a completed reply must pass delivery validation.
#[tokio::test]
async fn terminal_transition_before_delivery_suppresses_success_and_unavailable() {
    for expired in [true, false] {
        // One line more than a text diff can have.
        let large = vec![b'\n'; 131_073];
        let (_repo, owner) = staged(&[(b"file", &large)]);
        let fixture = Fixture::new(owner, READS).await;
        let token = fixture.redeem().await;
        let id = fixture.comparison(&token).await;
        let call = if expired {
            manifest(&id)
        } else {
            detail(&id, "f1")
        };
        let work = fixture.server.prepare_rpc(&token, request(&call)).unwrap();
        let output = work.run().unwrap();
        if expired {
            fixture.advance(30);
        } else {
            assert_eq!(fixture.server.sessions.revoke(), Ok(EndReason::Revoked));
        }
        let response = fixture.server.deliver_rpc(&token, output);
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(
            response.into_body().collect().await.unwrap().to_bytes()
                == r#"{"error":"request rejected"}"#
        );
        assert!(!fixture.server.busy.load(Ordering::Acquire));
    }
}

// SR-08, SR-31: delivery only checks the deadline and never extends it.
#[tokio::test]
async fn delivery_recheck_does_not_renew_idle_or_retain_work_after_failure() {
    let (_repo, owner) = staged(&[(b"file", b"fixture")]);
    let fixture = Fixture::new(owner, READS).await;
    let token = fixture.redeem().await;
    let id = fixture.comparison(&token).await;
    let work = fixture
        .server
        .prepare_rpc(&token, request(&detail(&id, "f2000")))
        .unwrap();
    assert!(matches!(work.run(), Err(Error::Denied)));
    let work = fixture
        .server
        .prepare_rpc(&token, request(&manifest(&id)))
        .unwrap();
    let output = work.run().unwrap();
    fixture.advance(4);
    let response = fixture.server.deliver_rpc(&token, output);
    assert_eq!(response.status(), StatusCode::OK);
    drop(response);
    fixture.advance(1);
    assert_eq!(
        fixture.server.sessions.poll(),
        Ok(Some(EndReason::IdleTimeout))
    );
}

// SR-31: unwinding a blocking job drops the reservation and does not retain
// its protected request in a subsequent worker.
#[tokio::test]
async fn failed_worker_releases_its_reservation() {
    let (_repo, owner) = staged(&[(b"file", b"fixture")]);
    let fixture = Fixture::new(owner, READS).await;
    let token = fixture.redeem().await;
    let work = fixture
        .server
        .prepare_rpc(&token, request(SUMMARY))
        .unwrap();
    let result = tokio::task::spawn_blocking(move || {
        let _work = work;
        panic!("synthetic worker failure");
    })
    .await;
    assert!(matches!(result, Err(error) if error.is_panic()));
    assert!(!fixture.server.busy.load(Ordering::Acquire));
    assert!(fixture.rpc(&token, SUMMARY).await["result"]["generation"] == 1);
}

// US-033, SR-10 to SR-14, SR-17, SR-40: one refresh, and every way to be denied.
#[tokio::test]
async fn refresh_over_http_replaces_the_comparison_only_when_authorized() {
    let (repo, owner) = staged(&[(b"file", b"first\n")]);
    let fixture = Fixture::new(owner, ALL).await;
    let token = fixture.redeem().await;
    let session = fixture.rpc(&token, SUMMARY).await["result"].clone();
    assert_eq!(
        session["scopes"],
        json!(["session:read", "diff:read", "diff:refresh"])
    );
    let id = session["comparison"].as_str().unwrap().to_owned();
    let entry = (0o100644, repo.write_object(Kind::Blob, b"second\n"));
    let entries = [(entry.0, entry.1, b"other".as_slice(), 0, None)];
    std::fs::write(repo.git.join("index"), index(2, &entries, b"")).unwrap();
    let before = fixture.rpc(&token, &manifest(&id)).await;
    for (body, status) in [
        (refresh(&id, 2), 403),
        (refresh(&"0".repeat(32), 1), 403),
        (refresh("demo-a", 1), 400),
        (refresh(&id, 0), 400),
        (refresh(&id, 2_147_483_647), 400),
        (refresh(&id, 1).replace("\"v\":11", "\"v\":9"), 400),
        (refresh(&id, 1).replace("\"id\":4", "\"id\":0"), 400),
        (refresh(&id, 1).replace("\"generation\":1,", ""), 400),
        (refresh(&id, 1).replace('}', ",\"after\":0}"), 400),
        (refresh(&id, 1).replace('}', ",\"base\":\"HEAD\"}"), 400),
    ] {
        fixture.reject(Some(&token), &body, status).await;
    }
    fixture.reject(None, &refresh(&id, 1), 403).await;
    assert!(fixture.rpc(&token, &manifest(&id)).await == before);

    let reply = fixture.rpc(&token, &refresh(&id, 1)).await;
    assert_eq!(
        reply,
        json!({"v":11,"id":4,"result":{"id":id,"generation":2,"outcome":"refreshed"}})
    );
    for old in [manifest(&id), detail(&id, "f1"), refresh(&id, 1)] {
        fixture.reject(Some(&token), &old, 403).await;
    }
    let list = manifest(&id).replace("\"generation\":1", "\"generation\":2");
    let files = fixture.rpc(&token, &list).await["result"]["files"].clone();
    assert_eq!(files.as_array().unwrap().len(), 1);
    assert_eq!(files[0]["newPath"], "6f74686572");

    // Without the scope, also when only the launch omitted it.
    let (_repo, owner) = staged(&[(b"file", b"first\n")]);
    let reader = Fixture::new(owner, READS).await;
    let token = reader.redeem().await;
    let id = reader.comparison(&token).await;
    reader.reject(Some(&token), &refresh(&id, 1), 403).await;
}

// US-041, SR-10 to SR-14, SR-17, SR-32: unchanged lines, every way to be denied,
// and the end of the session after repeated early requests.
#[tokio::test]
async fn context_over_http_needs_its_scope_and_ends_the_session_when_abused() {
    let lines: Vec<_> = (1..=600).map(|n| format!("line {n}\n")).collect();
    let lines = lines.concat();
    let (repo, _) = staged(&[(b"file", lines.as_bytes())]);
    let work = lines + "more\n";
    std::fs::write(repo.git.parent().unwrap().join("file"), &work).unwrap();
    let owner = || {
        let cancelled = AtomicBool::new(false);
        SnapshotOwner::new(repo.open().unwrap(), b"INDEX", b"WORK", None, &cancelled).unwrap()
    };
    let context = |id: &str, start: u64, count: u64| {
        json!({"v":11,"id":5,"op":"context:read","resource":id,"generation":1,"fileId":"f1","open":false,"start":start,"count":count,"edge":"end"})
            .to_string()
    };
    let mut fixture = Fixture::new(owner(), &[Scope::SessionRead, Scope::ContextRead]).await;
    let token = fixture.redeem().await;
    let id = fixture.comparison(&token).await;
    let valid = context(&id, 596, 2);
    for (body, status) in [
        (context(&id, 597, 2), 403),
        (context(&id, 602, 1), 403),
        (context(&"0".repeat(32), 596, 2), 403),
        (valid.replace("\"generation\":1", "\"generation\":2"), 403),
        (valid.replace("\"f1\"", "\"f2\""), 403),
        (valid.replace("false", "true"), 403),
        (detail(&id, "f1"), 403),
        (context("demo-a", 596, 2), 400),
        (context(&id, 0, 2), 400),
        (context(&id, 1, 0), 400),
        (context(&id, 1, 501), 400),
        (context(&id, 131_073, 1), 400),
        (context(&id, u64::MAX, 1), 400),
        (context(&id, 1, u64::MAX), 400),
        (valid.replace("596", "-1"), 400),
        (valid.replace("596", "1.5"), 400),
        (valid.replace("\"end\"", "\"both\""), 400),
        (valid.replace("\"edge\":\"end\",", ""), 400),
        (valid.replace("\"f1\"", "\"file\""), 400),
        (valid.replace('}', ",\"path\":\"file\"}"), 400),
    ] {
        fixture.reject(Some(&token), &body, status).await;
    }
    fixture.reject(None, &valid, 403).await;
    let row = |n: usize| json!({"kind":"context","old":n,"new":n,"text":format!("line {n}"),"ending":"lf","cut":null});
    assert_eq!(
        fixture.rpc(&token, &valid).await,
        json!({"v":11,"id":5,"result":{"id":id,"generation":1,"fileId":"f1","start":596,"context":{"kind":"lines","rows":[row(596),row(597)]}}})
    );
    // Five requests over the allowance: the first is refused, four are early.
    // The denied ones above that reached the file cost 20 lines each.
    let large = context(&id, 98, 500);
    for _ in 0..3 {
        let reply = fixture.rpc(&token, &large).await;
        assert_eq!(reply["result"]["context"]["kind"], "lines");
    }
    for seconds in [20, 20, 20, 40, 80] {
        let reply = fixture.rpc(&token, &large).await;
        let expected = json!({"kind":"wait","seconds":seconds});
        assert_eq!(reply["result"]["context"], expected);
    }
    fixture.reject(Some(&token), &large, 403).await;
    let outcome = timeout(Duration::from_secs(2), &mut fixture.task).await;
    assert_eq!(outcome.unwrap().unwrap(), Ok("session revoked"));

    let reader = Fixture::new(owner(), ALL).await;
    let token = reader.redeem().await;
    let id = reader.comparison(&token).await;
    reader
        .reject(Some(&token), &context(&id, 596, 2), 403)
        .await;
}

/// Send one request without waiting, and report the reply and how long it took.
fn send(fixture: &Fixture, token: &str, body: &str) -> std::thread::JoinHandle<(String, Duration)> {
    let request = format!(
        "POST /api/rpc HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        fixture.server.authority,
        fixture.server.origin,
        body.len()
    );
    let address = fixture.address;
    std::thread::spawn(move || {
        let started = Instant::now();
        let mut socket = std::net::TcpStream::connect(address).unwrap();
        let limit = Some(Duration::from_secs(20));
        socket.set_read_timeout(limit).unwrap();
        socket.write_all(request.as_bytes()).unwrap();
        let mut reply = Vec::new();
        // A connection that is cut can end with a reset instead of an end.
        let _ = socket.read_to_end(&mut reply);
        (String::from_utf8(reply).unwrap(), started.elapsed())
    })
}

/// A runtime whose only worker thread can be occupied, so that admitted work waits.
fn one_worker<T>(test: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(test)
}

async fn admitted(fixture: &Fixture) {
    let busy = async {
        while !fixture.server.busy.load(Ordering::Acquire) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(Duration::from_secs(2), busy).await.unwrap();
}

// US-033: a refresh that takes longer than the usual connection limit is still
// answered. Every other request keeps that limit.
#[test]
fn only_a_refresh_outlives_the_connection_limit() {
    one_worker(async {
        let (_repo, owner) = staged(&[(b"file", b"fixture\n")]);
        let slow = Fixture::new(owner, ALL).await;
        let slow_token = slow.redeem().await;
        let slow_id = slow.comparison(&slow_token).await;
        let (_other, owner) = staged(&[(b"file", b"fixture\n")]);
        let read = Fixture::new(owner, ALL).await;
        let read_token = read.redeem().await;
        let read_id = read.comparison(&read_token).await;
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let occupied = tokio::task::spawn_blocking(move || wait.recv().unwrap());

        let refreshed = send(&slow, &slow_token, &refresh(&slow_id, 1));
        let cut = send(&read, &read_token, &manifest(&read_id));
        admitted(&slow).await;
        admitted(&read).await;
        tokio::time::sleep(CONNECTION_TIMEOUT + Duration::from_secs(1)).await;
        assert!(!refreshed.is_finished(), "the refresh was cut");
        assert!(cut.is_finished(), "a read outlived its limit");
        release.send(()).unwrap();
        occupied.await.unwrap();
        while !refreshed.is_finished() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let (reply, took) = refreshed.join().unwrap();
        assert!(reply.starts_with("HTTP/1.1 200 "), "{reply}");
        assert!(reply.ends_with("\"outcome\":\"refreshed\"}}"), "{reply}");
        assert!(took > CONNECTION_TIMEOUT);
        let (reply, took) = cut.join().unwrap();
        assert!(reply.is_empty(), "{reply}");
        assert!(took < CONNECTION_TIMEOUT + Duration::from_secs(1));
    });
}

// SR-09, SR-32: the longer limit does not delay the end of the session.
#[test]
fn the_end_of_the_session_closes_a_running_refresh() {
    one_worker(async {
        let (_repo, owner) = staged(&[(b"file", b"fixture\n")]);
        let mut fixture = Fixture::new(owner, ALL).await;
        let token = fixture.redeem().await;
        let id = fixture.comparison(&token).await;
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let occupied = tokio::task::spawn_blocking(move || wait.recv().unwrap());
        let pending = send(&fixture, &token, &refresh(&id, 1));
        admitted(&fixture).await;
        fixture.advance(5);
        let ended = timeout(Duration::from_secs(2), &mut fixture.task).await;
        assert_eq!(ended.unwrap().unwrap(), Ok("idle timeout"));
        while !pending.is_finished() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let (reply, took) = pending.join().unwrap();
        assert!(reply.is_empty(), "{reply}");
        assert!(took < Duration::from_secs(3));
        release.send(()).unwrap();
        occupied.await.unwrap();
        admitted_work_ends(&fixture).await;
    });
}

async fn admitted_work_ends(fixture: &Fixture) {
    let idle = async {
        while fixture.server.busy.load(Ordering::Acquire) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(Duration::from_secs(2), idle).await.unwrap();
}

#[path = "repository_tests/review.rs"]
mod review;
