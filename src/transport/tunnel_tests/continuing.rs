//! US-070 through the adapter of the tunnel. SR-06 to SR-09, SR-41, SR-42.
use super::*;
use crate::session::device_key::fixture::Browser;
use serde_json::{Value, json};

const CHALLENGE: &str = "/api/session/challenge";
const CONTINUE: &str = "/api/session/continue";
const RPC: &str = "/api/rpc";
const SUMMARY: &str = r#"{"v":11,"id":1,"op":"session:read","resource":null}"#;
const CONTINUED: &str = "The visitor continued the session after a reload.\n";

struct Visitor {
    gate: Arc<Gate>,
    ticket: String,
    browser: Browser,
}

impl Visitor {
    fn new() -> Self {
        let (sessions, ticket) = create_demo(TimeLimits::default()).unwrap();
        let gate = Gate::new();
        let (server, _) = public_server(sessions, &ticket, HOST_NAME);
        assert!(gate.server.set(server).is_ok());
        Self {
            gate: Arc::new(gate),
            ticket: ticket.to_hex(),
            browser: Browser::new(),
        }
    }

    fn server(&self) -> &Arc<Server> {
        self.gate.server.get().unwrap()
    }

    /// What the page of this visitor proves in the headers of `path`.
    fn proof(&self, path: &str) -> String {
        match path {
            REDEEM => format!("Ticket {}", self.ticket),
            _ => format!("Key {}", self.browser.key()),
        }
    }

    /// With the right proof, so that `body` is read and checked.
    async fn post(&self, path: &str, body: &Value) -> (StatusCode, Value) {
        post(&self.gate, path, &self.proof(path), body).await
    }

    async fn read(&self, token: &str) -> StatusCode {
        let body = serde_json::from_str(SUMMARY).unwrap();
        post(&self.gate, RPC, &format!("Bearer {token}"), &body)
            .await
            .0
    }

    async fn open(&self) -> String {
        let body = json!({"ticket": self.ticket, "key": self.browser.key()});
        credential(self.post(REDEEM, &body).await, "token")
    }

    async fn challenge(&self) -> String {
        let body = json!({"key": self.browser.key()});
        credential(self.post(CHALLENGE, &body).await, "challenge")
    }

    fn with_key(&self, signature: &str) -> Value {
        json!({"key": self.browser.key(), "signature": signature})
    }

    async fn signature(&self) -> Value {
        let challenge = self.challenge().await;
        self.with_key(&self.browser.sign(PUBLIC_ORIGIN, &challenge))
    }

    async fn reload(&self) -> String {
        let signature = self.signature().await;
        credential(self.post(CONTINUE, &signature).await, "token")
    }
}

async fn post(gate: &Gate, path: &str, proof: &str, body: &Value) -> (StatusCode, Value) {
    let headers = [
        (ORIGIN, PUBLIC_ORIGIN),
        (CONTENT_TYPE, "application/json"),
        (AUTHORIZATION, proof),
    ];
    let uri = format!("{PUBLIC_ORIGIN}{path}");
    let sent = request(Method::POST, &uri, &headers, body.to_string().as_bytes());
    let mut reply = answer(gate, sent).await;
    assert_eq!(reply.headers[CACHE_CONTROL], "no-store");
    let bytes = reply.body.collect().await.unwrap();
    (reply.status, serde_json::from_slice(&bytes).unwrap())
}

/// The only field of a successful reply.
fn credential((status, reply): (StatusCode, Value), field: &str) -> String {
    assert_eq!(status, StatusCode::OK);
    let fields = reply.as_object().unwrap();
    assert_eq!(fields.len(), 1);
    let value = fields[field].as_str().unwrap();
    assert!(value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()));
    value.to_owned()
}

fn refused(status: StatusCode) -> (StatusCode, Value) {
    (status, json!({"error": "request rejected"}))
}

#[tokio::test]
async fn a_visitor_continues_after_a_reload() {
    let visitor = Visitor::new();
    let first = visitor.open().await;
    assert_eq!(visitor.read(&first).await, StatusCode::OK);
    let second = visitor.reload().await;
    assert_eq!(visitor.read(&first).await, StatusCode::FORBIDDEN);
    assert_eq!(visitor.read(&second).await, StatusCode::OK);
    // The key is optional, and without it nothing can continue.
    let without = Visitor::new();
    let reply = without
        .post(REDEEM, &json!({"ticket": without.ticket}))
        .await;
    assert_eq!(without.read(&credential(reply, "token")).await, 200);
    let key = json!({"key": without.browser.key()});
    let denied = without.post(CHALLENGE, &key).await;
    assert_eq!(denied, refused(StatusCode::FORBIDDEN));
}

#[tokio::test]
async fn a_malformed_key_does_not_use_the_ticket() {
    let visitor = Visitor::new();
    let key = visitor.browser.key();
    for wrong in [
        json!(null),
        json!(""),
        json!(1),
        json!([key]),
        json!(key.to_uppercase()),
        json!("0".repeat(130)),
        json!(format!("04{}", "0".repeat(128))),
        json!(key[..128]),
    ] {
        let body = json!({"ticket": visitor.ticket, "key": wrong});
        let reply = visitor.post(REDEEM, &body).await;
        assert_eq!(reply, refused(StatusCode::BAD_REQUEST), "{wrong}");
    }
    let wrong = json!({"ticket": "0".repeat(64), "key": key});
    let reply = visitor.post(REDEEM, &wrong).await;
    assert_eq!(reply, refused(StatusCode::FORBIDDEN));
    visitor.open().await;
}

#[tokio::test]
async fn the_routes_have_the_checks_of_the_redemption() {
    let visitor = Visitor::new();
    let token = visitor.open().await;
    let json_type = "application/json";
    let bodies = [
        (CHALLENGE, json!({"key": visitor.browser.key()})),
        (CONTINUE, visitor.signature().await),
    ];
    for (path, valid) in &bodies {
        let send = |authority: &str, origin: Option<&str>, kind: Option<&str>, body: &[u8]| {
            let uri = format!("https://{authority}{path}");
            let proof = visitor.proof(path);
            let mut headers = vec![(AUTHORIZATION, proof.as_str())];
            headers.extend(origin.map(|origin| (ORIGIN, origin)));
            headers.extend(kind.map(|kind| (CONTENT_TYPE, kind)));
            request(Method::POST, &uri, &headers, body)
        };
        let text = valid.to_string();
        let body = text.as_bytes();
        let (origin, kind) = (Some(PUBLIC_ORIGIN), Some(json_type));
        for (authority, origin) in [
            ("127.0.0.1:1234", origin),
            ("other.trycloudflare.com", origin),
            (HOST_NAME, None),
            (HOST_NAME, Some("null")),
            (HOST_NAME, Some("http://synthetic-demo.trycloudflare.com")),
            (HOST_NAME, Some("https://other.trycloudflare.com")),
        ] {
            let sent = send(authority, origin, kind, body);
            assert_eq!(status(&visitor.gate, sent).await, StatusCode::FORBIDDEN);
        }
        let mut twice = send(HOST_NAME, origin, kind, body);
        let value = PUBLIC_ORIGIN.parse().unwrap();
        twice.headers.append(ORIGIN, value);
        assert_eq!(status(&visitor.gate, twice).await, StatusCode::FORBIDDEN);
        for kind in [None, Some("text/plain"), Some("application/json; a=b")] {
            let sent = send(HOST_NAME, origin, kind, body);
            assert_eq!(status(&visitor.gate, sent).await, StatusCode::BAD_REQUEST);
        }
        let with = |field: &str, value: Value| {
            let mut body = valid.clone();
            body[field] = value;
            body
        };
        let values: Vec<_> = valid.as_object().unwrap().values().collect();
        let mut wrong = vec![
            json!({}),
            json!(values),
            json!(values[0]),
            json!({"other": values[0]}),
            with("origin", json!(PUBLIC_ORIGIN)),
            with("token", json!(token)),
        ];
        for field in valid.as_object().unwrap().keys() {
            wrong.extend([with(field, json!(null)), with(field, json!(1))]);
            let mut missing = valid.clone();
            missing.as_object_mut().unwrap().remove(field);
            wrong.push(missing);
        }
        for body in wrong {
            let reply = visitor.post(path, &body).await;
            assert_eq!(reply, refused(StatusCode::BAD_REQUEST), "{path}");
        }
        for body in [&b""[..], b"{", b"\xff", &text.as_bytes()[1..]] {
            let sent = send(HOST_NAME, origin, kind, body);
            assert_eq!(status(&visitor.gate, sent).await, StatusCode::BAD_REQUEST);
        }
        let doubled = format!("{{{0},{0}}}", &text[1..text.len() - 1]);
        let sent = send(HOST_NAME, origin, kind, doubled.as_bytes());
        assert_eq!(status(&visitor.gate, sent).await, StatusCode::BAD_REQUEST);
        let large = format!("{text}{}", " ".repeat(MAX_BYTES));
        let sent = send(HOST_NAME, origin, kind, large.as_bytes());
        let result = status(&visitor.gate, sent).await;
        assert_eq!(result, StatusCode::PAYLOAD_TOO_LARGE);
        for method in [Method::GET, Method::PUT, Method::OPTIONS, Method::DELETE] {
            let mut sent = send(HOST_NAME, origin, kind, body);
            sent.method = method;
            let result = status(&visitor.gate, sent).await;
            assert_eq!(result, StatusCode::METHOD_NOT_ALLOWED);
        }
        let query = format!("{PUBLIC_ORIGIN}{path}?a=1");
        let sent = request(Method::POST, &query, &[], body);
        assert_eq!(status(&visitor.gate, sent).await, StatusCode::BAD_REQUEST);
    }
    // None of these changed the session or used the challenge.
    assert_eq!(visitor.read(&token).await, StatusCode::OK);
    let reply = visitor.post(CONTINUE, &bodies[1].1).await;
    credential(reply, "token");
}

// TD-04: what a stranger can send who knows the address.
#[tokio::test]
async fn junk_with_another_key_does_not_hurt_the_visitor() {
    let visitor = Visitor::new();
    visitor.open().await;
    let valid = visitor.signature().await;
    let denied = refused(StatusCode::FORBIDDEN);
    for key in [Browser::new().key(), "0".repeat(130), "junk".into()] {
        let junk = json!({"key": key, "signature": "0".repeat(128)});
        assert_eq!(visitor.post(CONTINUE, &junk).await, denied);
    }
    credential(visitor.post(CONTINUE, &valid).await, "token");
}

#[tokio::test]
async fn only_the_page_of_the_tunnel_may_connect_to_the_routes() {
    let visitor = Visitor::new();
    let sources = |policy: &str| {
        let list = policy
            .split("; ")
            .find(|part| part.starts_with("connect-src "));
        list.unwrap()["connect-src ".len()..].to_owned()
    };
    let reply = answer(&visitor.gate, get("/")).await;
    let policy = reply.headers["content-security-policy"].to_str().unwrap();
    let expected = [REDEEM, RPC, CHALLENGE, CONTINUE].map(|path| format!("{PUBLIC_ORIGIN}{path}"));
    assert_eq!(sources(policy), expected.join(" "));
    let reply = answer(&visitor.gate, get("/viewer")).await;
    let policy = reply.headers["content-security-policy"].to_str().unwrap();
    assert!(!policy.contains("connect-src"));

    // The same build, for a local session.
    let (sessions, _) = create_demo(TimeLimits::default()).unwrap();
    let local = Server {
        sessions,
        busy: Arc::new(AtomicBool::new(false)),
        authority: "127.0.0.1:1".into(),
        origin: "http://127.0.0.1:1".into(),
        shared: false,
        confirm: false,
    };
    let policy = local.static_asset("/").headers()["content-security-policy"].clone();
    let expected = [REDEEM, RPC].map(|path| format!("http://127.0.0.1:1{path}"));
    assert_eq!(sources(policy.to_str().unwrap()), expected.join(" "));
}

#[tokio::test]
async fn a_local_session_refuses_a_key_and_has_no_such_routes() {
    let (sessions, ticket) = create_demo(TimeLimits::default()).unwrap();
    let origin = "http://127.0.0.1:1";
    let local = Server {
        sessions,
        busy: Arc::new(AtomicBool::new(false)),
        authority: "127.0.0.1:1".into(),
        origin: origin.into(),
        shared: false,
        confirm: false,
    };
    let send = async |path: &str, body: Value| {
        let sent = Request::post(path)
            .header(HOST, "127.0.0.1:1")
            .header(ORIGIN, origin)
            .header(CONTENT_TYPE, "application/json")
            .body(http_body_util::Full::new(Bytes::from(body.to_string())))
            .unwrap();
        local.handle(sent, &AtomicBool::new(false)).await.status()
    };
    let key = Browser::new().key();
    let with_key = json!({"ticket": ticket.to_hex(), "key": key});
    assert_eq!(send(REDEEM, with_key).await, StatusCode::BAD_REQUEST);
    for path in [CHALLENGE, CONTINUE, "/api/session/other"] {
        assert_eq!(send(path, json!({"key": key})).await, StatusCode::NOT_FOUND);
    }
    let without = json!({"ticket": ticket.to_hex()});
    assert_eq!(send(REDEEM, without).await, StatusCode::OK);
}

/// With one worker thread that is occupied, an admitted request waits.
#[test]
fn a_running_request_is_waited_for() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let visitor = Visitor::new();
        let old = visitor.open().await;
        let signature = visitor.signature().await;
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let occupied = tokio::task::spawn_blocking(move || wait.recv().unwrap());
        let (gate, token) = (Arc::clone(&visitor.gate), old.clone());
        let running = tokio::spawn(async move {
            let body = serde_json::from_str(SUMMARY).unwrap();
            post(&gate, RPC, &format!("Bearer {token}"), &body).await.0
        });
        while !visitor
            .server()
            .busy
            .load(std::sync::atomic::Ordering::Acquire)
        {
            tokio::task::yield_now().await;
        }
        let busy = refused(StatusCode::SERVICE_UNAVAILABLE);
        let key = json!({"key": visitor.browser.key()});
        for _ in 0..3 {
            assert_eq!(visitor.post(CHALLENGE, &key).await, busy);
            assert_eq!(visitor.post(CONTINUE, &signature).await, busy);
        }
        // Everything invalid is told the same as without a running request.
        let denied = refused(StatusCode::FORBIDDEN);
        let stranger = json!({"key": Browser::new().key()});
        assert_eq!(visitor.post(CHALLENGE, &stranger).await, denied);

        release.send(()).unwrap();
        occupied.await.unwrap();
        // The page that asked is gone, but nothing was taken from it.
        assert_eq!(running.await.unwrap(), StatusCode::OK);
        let reply = visitor.post(CONTINUE, &signature).await;
        let new = credential(reply, "token");
        assert_eq!(visitor.read(&old).await, StatusCode::FORBIDDEN);
        assert_eq!(visitor.read(&new).await, StatusCode::OK);

        // A wrong signature during a request is no `503`, and uses the challenge.
        let signature = visitor.signature().await;
        let busy = &visitor.server().busy;
        busy.store(true, std::sync::atomic::Ordering::Release);
        let wrong = visitor.with_key(&"0".repeat(128));
        assert_eq!(visitor.post(CONTINUE, &wrong).await, denied);
        busy.store(false, std::sync::atomic::Ordering::Release);
        assert_eq!(visitor.post(CONTINUE, &signature).await, denied);
    });
}

#[tokio::test]
async fn an_ended_session_gives_the_same_answer_as_a_wrong_key() {
    let visitor = Visitor::new();
    visitor.open().await;
    let signature = visitor.signature().await;
    visitor.server().sessions.revoke().unwrap();
    let denied = refused(StatusCode::FORBIDDEN);
    let key = json!({"key": visitor.browser.key()});
    assert_eq!(visitor.post(CHALLENGE, &key).await, denied);
    assert_eq!(visitor.post(CONTINUE, &signature).await, denied);
}

#[test]
fn many_reloads_become_few_lines() {
    let start = Instant::now();
    let at = |seconds| Some(start + Duration::from_secs(seconds));
    let mut continued = Continued::default();
    assert_eq!(continued.line(0, at(0)), None);
    let one = CONTINUED.trim_end().to_owned();
    assert_eq!(continued.line(1, at(1)), Some(one.clone()));
    assert_eq!(continued.line(1, at(2)), None);
    assert_eq!(continued.line(2, at(3)), None);
    assert_eq!(continued.line(500, at(10)), None);
    let many = "The visitor continued the session after a reload 499 times.";
    assert_eq!(continued.line(500, at(11)), Some(many.into()));
    assert_eq!(continued.line(500, at(60)), None);
    assert_eq!(continued.line(501, at(60)), Some(one.clone()));
    // The end of the session does not wait.
    assert_eq!(continued.line(502, at(61)), None);
    assert_eq!(continued.line(502, None), Some(one));
}

#[tokio::test(start_paused = true)]
async fn the_terminal_says_that_the_session_continued() {
    let gate = Arc::new(Gate::new());
    let issued = RefCell::new(String::new());
    let create = || {
        let (sessions, ticket) = create_demo(TimeLimits::default())?;
        *issued.borrow_mut() = ticket.to_hex();
        Ok((sessions, ticket))
    };
    let terminal = Terminal::default();
    let (mut stdout, mut notices) = (Terminal::default(), terminal.clone());
    let delivery = Delivery {
        notice: demo_notice(),
        open: false,
        confirm: false,
        stdout: &mut stdout,
        notices: &mut notices,
    };
    let (ready, name) = (async { Ok(()) }, async { true });
    let opener = |_| async { Ok(()) };
    let session = session(&gate, HOST_NAME, ready, name, create, delivery, opener);
    let visits = async {
        sleep(Duration::from_secs(1)).await;
        let visitor = Visitor {
            gate: Arc::clone(&gate),
            ticket: issued.borrow().clone(),
            browser: Browser::new(),
        };
        let mut secrets = vec![visitor.ticket.clone(), visitor.browser.key()];
        secrets.push(visitor.open().await);
        let wrong = visitor.with_key(&"0".repeat(128));
        visitor.challenge().await;
        assert_eq!(visitor.post(CONTINUE, &wrong).await.0, 403);
        sleep(Duration::from_secs(1)).await;
        let opened = format!("{SHARING}{CARRIED}{USED}");
        assert_eq!(terminal.text(), opened);
        secrets.push(visitor.reload().await);
        sleep(Duration::from_secs(1)).await;
        assert_eq!(terminal.text(), format!("{opened}{CONTINUED}"));
        for _ in 0..3 {
            secrets.push(visitor.reload().await);
        }
        sleep(Duration::from_secs(5)).await;
        assert_eq!(terminal.text(), format!("{opened}{CONTINUED}"));
        sleep(Duration::from_secs(5)).await;
        let times = "The visitor continued the session after a reload 3 times.\n";
        assert_eq!(terminal.text(), format!("{opened}{CONTINUED}{times}"));
        visitor.reload().await;
        visitor.server().sessions.revoke().unwrap();
        secrets
    };
    let (ended, secrets) = tokio::join!(session, visits);
    assert_eq!(ended, Ok("session revoked"));
    let text = terminal.text();
    assert!(text.ends_with(&format!(" 3 times.\n{CONTINUED}")), "{text}");
    assert!(secrets.iter().all(|secret| !text.contains(secret)));
}
