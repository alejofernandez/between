//! US-071: only a request that proves something can make Between wait.
//! SR-31, SR-41, SR-42; TD-04.
use super::*;
use crate::session::device_key::fixture::Browser;
use serde_json::json;

const CHALLENGE: &str = "/api/session/challenge";
const CONTINUE: &str = "/api/session/continue";
const RPC: &str = "/api/rpc";
const SUMMARY: &str = r#"{"v":11,"id":1,"op":"session:read","resource":null}"#;
/// Far more than every place together.
const MANY: usize = 100;

/// A body whose bytes arrive when the test sends them.
pub(super) struct Later(oneshot::Receiver<Vec<u8>>, io::Cursor<Vec<u8>>);

impl Later {
    pub(super) fn new(bytes: oneshot::Receiver<Vec<u8>>) -> Self {
        Self(bytes, io::Cursor::default())
    }
}

impl AsyncRead for Later {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        if !self.0.is_terminated() {
            let Poll::Ready(bytes) = Pin::new(&mut self.0).poll(context) else {
                return Poll::Pending;
            };
            self.1 = io::Cursor::new(bytes.unwrap());
        }
        Poll::Ready(io::Read::read(&mut self.1, buffer))
    }
}

fn post(path: &str, proof: Option<&str>, body: libcfd::Body) -> libcfd::Request {
    let mut headers = vec![(ORIGIN, PUBLIC_ORIGIN), (CONTENT_TYPE, "application/json")];
    headers.extend(proof.map(|proof| (AUTHORIZATION, proof)));
    let uri = format!("{PUBLIC_ORIGIN}{path}");
    let mut sent = request(Method::POST, &uri, &headers, b"");
    sent.body = body;
    sent
}

fn stalled(path: &str, proof: Option<&str>) -> libcfd::Request {
    post(path, proof, libcfd::Body::from_reader(Stalled))
}

fn whole(path: &str, proof: &str, body: &str) -> libcfd::Request {
    let body = libcfd::Body::from_bytes(body.as_bytes().to_vec());
    post(path, Some(proof), body)
}

/// Fails if the answer needs any time.
async fn at_once(gate: &Gate, request: libcfd::Request) -> StatusCode {
    let start = Instant::now();
    let status = status(gate, request).await;
    assert_eq!(start.elapsed(), Duration::ZERO, "it waited: {status}");
    status
}

/// The visitor of a new session.
struct Visitor {
    gate: Gate,
    ticket: String,
    browser: Browser,
}

impl Visitor {
    fn new() -> Self {
        let (gate, body) = open_gate();
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        Self {
            gate,
            ticket: body["ticket"].as_str().unwrap().to_owned(),
            browser: Browser::new(),
        }
    }

    fn ticket_proof(&self) -> String {
        format!("Ticket {}", self.ticket)
    }

    fn key_proof(&self) -> String {
        format!("Key {}", self.browser.key())
    }

    fn redemption(&self) -> String {
        json!({"ticket": self.ticket, "key": self.browser.key()}).to_string()
    }

    async fn field(&self, request: libcfd::Request, name: &str) -> String {
        let mut reply = answer(&self.gate, request).await;
        assert_eq!(reply.status, StatusCode::OK);
        let bytes = reply.body.collect().await.unwrap();
        let reply: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        reply[name].as_str().unwrap().to_owned()
    }

    /// Redeem the ticket. This is the header value with the new token.
    async fn open(&self) -> String {
        let sent = whole(REDEEM, &self.ticket_proof(), &self.redemption());
        format!("Bearer {}", self.field(sent, "token").await)
    }

    async fn signature(&self) -> String {
        let key = json!({"key": self.browser.key()}).to_string();
        let sent = whole(CHALLENGE, &self.key_proof(), &key);
        let challenge = self.field(sent, "challenge").await;
        let signature = self.browser.sign(PUBLIC_ORIGIN, &challenge);
        json!({"key": self.browser.key(), "signature": signature}).to_string()
    }

    async fn reload(&self) -> String {
        let sent = whole(CONTINUE, &self.key_proof(), &self.signature().await);
        format!("Bearer {}", self.field(sent, "token").await)
    }

    async fn read(&self, bearer: &str) -> StatusCode {
        status(&self.gate, whole(RPC, bearer, SUMMARY)).await
    }

    async fn first_load(&self) -> String {
        for path in ["/", "/style.css", "/host.js"] {
            assert_eq!(status(&self.gate, get(path)).await, StatusCode::OK);
        }
        let bearer = self.open().await;
        for path in ["/viewer", "/viewer.js"] {
            assert_eq!(status(&self.gate, get(path)).await, StatusCode::OK);
        }
        assert_eq!(self.read(&bearer).await, StatusCode::OK);
        bearer
    }
}

/// Everything that a stranger can send, with a body that never arrives.
fn unproven(more: &[&str]) -> Vec<libcfd::Request> {
    let wrong_ticket = format!("Ticket {}", "0".repeat(64));
    let wrong_token = format!("Bearer {}", "0".repeat(64));
    let wrong_key = format!("Key {}", Browser::new().key());
    let no_point = format!("Key {}", "0".repeat(130));
    let mut proofs = vec![
        None,
        Some(""),
        Some("Ticket"),
        Some("Bearer "),
        Some("Key "),
    ];
    proofs.extend([&wrong_ticket, &wrong_token, &wrong_key, &no_point].map(|p| Some(p.as_str())));
    proofs.extend(more.iter().map(|proof| Some(*proof)));
    let paths = [REDEEM, CHALLENGE, CONTINUE, RPC];
    let all = paths
        .iter()
        .flat_map(|path| proofs.iter().map(|proof| stalled(path, *proof)));
    all.collect()
}

#[tokio::test(start_paused = true)]
async fn a_request_without_proof_is_refused_before_its_body() {
    let visitor = Visitor::new();
    // The key is known to nobody before the redemption, and proves nothing yet.
    let early = [visitor.key_proof()];
    let early: Vec<_> = early.iter().map(String::as_str).collect();
    for request in unproven(&early) {
        assert_eq!(at_once(&visitor.gate, request).await, StatusCode::FORBIDDEN);
    }
    let old = visitor.open().await;
    let new = visitor.reload().await;
    // The ticket was used and the first token was replaced.
    let ticket = visitor.ticket_proof();
    for request in unproven(&[&ticket, &old]) {
        assert_eq!(at_once(&visitor.gate, request).await, StatusCode::FORBIDDEN);
    }
    // Every proof is for its own routes only.
    let key = visitor.key_proof();
    for (path, proof) in [
        (REDEEM, &new),
        (REDEEM, &key),
        (CHALLENGE, &new),
        (CONTINUE, &new),
        (RPC, &key),
    ] {
        let request = stalled(path, Some(proof));
        assert_eq!(at_once(&visitor.gate, request).await, StatusCode::FORBIDDEN);
    }
    assert_eq!(visitor.read(&new).await, StatusCode::OK);
    // After the end nothing proves anything.
    let _ = visitor.gate.server.get().unwrap().sessions.revoke();
    for request in unproven(&[&ticket, &old, &new, &key]) {
        assert_eq!(at_once(&visitor.gate, request).await, StatusCode::FORBIDDEN);
    }
}

#[tokio::test(start_paused = true)]
async fn an_expired_ticket_proves_nothing() {
    let limits = TimeLimits {
        ticket: Duration::from_millis(1),
        ..TimeLimits::default()
    };
    let (sessions, ticket) = create_demo(limits).unwrap();
    let gate = Gate::new();
    let (server, _) = public_server(sessions, &ticket, HOST_NAME);
    assert!(gate.server.set(server).is_ok());
    // The clock of the session is the real one.
    std::thread::sleep(Duration::from_millis(5));
    let proof = format!("Ticket {}", ticket.to_hex());
    let request = stalled(REDEEM, Some(&proof));
    assert_eq!(at_once(&gate, request).await, StatusCode::FORBIDDEN);
}

#[tokio::test(start_paused = true)]
async fn what_the_headers_already_refuse_waits_for_no_body() {
    let visitor = Visitor::new();
    let proof = visitor.ticket_proof();
    let change = |act: fn(&mut libcfd::Request)| {
        let mut request = stalled(REDEEM, Some(&proof));
        act(&mut request);
        request
    };
    for (request, expected) in [
        (
            change(|r| r.uri = format!("{PUBLIC_ORIGIN}/other").parse().unwrap()),
            404,
        ),
        (
            change(|r| r.uri = format!("{PUBLIC_ORIGIN}{REDEEM}?a").parse().unwrap()),
            400,
        ),
        (
            change(|r| r.uri = format!("https://other.example{REDEEM}").parse().unwrap()),
            403,
        ),
        (change(|r| r.method = Method::PUT), 405),
        (change(|r| drop(r.headers.remove(ORIGIN))), 403),
        (change(|r| drop(r.headers.remove(CONTENT_TYPE))), 400),
        (
            change(|r| drop(r.headers.insert(CONTENT_LENGTH, "16385".parse().unwrap()))),
            413,
        ),
        (
            change(|r| assert!(!r.headers.append(HOST, "x".parse().unwrap()))),
            400,
        ),
    ] {
        assert_eq!(at_once(&visitor.gate, request).await.as_u16(), expected);
    }
}

#[tokio::test(start_paused = true)]
async fn a_visitor_loads_and_reloads_while_strangers_stall() {
    let visitor = Visitor::new();
    let mut waiting = Vec::new();
    let mut flood = |more: &[&str]| {
        for _ in 0..3 {
            let requests = unproven(more).into_iter();
            waiting.extend(requests.map(|request| Box::pin(answer(&visitor.gate, request))));
            // Few of these, because they use up what the page needs, see below.
            waiting.extend((0..2).map(|_| {
                let mut request = get("/viewer.js");
                request.body = libcfd::Body::from_reader(Stalled);
                Box::pin(answer(&visitor.gate, request))
            }));
        }
    };
    flood(&[]);
    let old = visitor.first_load().await;
    flood(&[&visitor.ticket_proof(), &old]);
    let new = visitor.reload().await;
    flood(&[&visitor.ticket_proof(), &old]);
    assert_eq!(visitor.read(&new).await, StatusCode::OK);
}

/// A GET never waits. What announces or already has a body is refused, as on a
/// loopback connection.
#[tokio::test(start_paused = true)]
async fn a_static_file_is_sent_without_waiting_for_a_body() {
    let (gate, _) = open_gate();
    for (length, expected) in [
        (None, 200),
        (Some("0"), 200),
        (Some("1"), 400),
        (Some("99999"), 413),
    ] {
        let mut request = get("/");
        request.body = libcfd::Body::from_reader(Stalled);
        if let Some(length) = length {
            request
                .headers
                .insert(CONTENT_LENGTH, length.parse().unwrap());
        }
        assert_eq!(
            at_once(&gate, request).await.as_u16(),
            expected,
            "{length:?}"
        );
    }
    let mut request = get("/");
    request.body = libcfd::Body::from_bytes(b"x".to_vec());
    assert_eq!(at_once(&gate, request).await, StatusCode::BAD_REQUEST);
}

/// Fill the places of `proof` and return the requests that hold them.
fn fill(
    gate: &Gate,
    path: &str,
    proof: &str,
) -> Vec<impl Future<Output = libcfd::Response> + use<>> {
    (0..8)
        .map(|_| answer(gate, stalled(path, Some(proof))))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn proven_requests_have_a_bound_a_time_limit_and_separate_places() {
    let visitor = Visitor::new();
    let gate = &visitor.gate;
    let ticket = visitor.ticket_proof();
    // Somebody who has the link can delay its use, for as long as a body may take.
    let mut held = fill(gate, REDEEM, &ticket);
    let next = whole(REDEEM, &ticket, &visitor.redemption());
    assert_eq!(at_once(gate, next).await, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(at_once(gate, get("/")).await, StatusCode::OK);
    let start = Instant::now();
    assert_eq!(
        held.pop().unwrap().await.status,
        StatusCode::REQUEST_TIMEOUT
    );
    assert_eq!(start.elapsed(), Duration::from_secs(5));
    let bearer = visitor.open().await;

    // The public key is no secret, and cannot delay the visitor who is there.
    drop(held);
    let held = fill(gate, CHALLENGE, &visitor.key_proof());
    let request = stalled(CONTINUE, Some(&visitor.key_proof()));
    assert_eq!(
        at_once(gate, request).await,
        StatusCode::SERVICE_UNAVAILABLE
    );
    for _ in 0..20 {
        assert_eq!(visitor.read(&bearer).await, StatusCode::OK);
    }
    drop(held);
    let mut held = fill(gate, RPC, &bearer);
    let request = whole(RPC, &bearer, SUMMARY);
    assert_eq!(
        at_once(gate, request).await,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let start = Instant::now();
    assert_eq!(
        held.pop().unwrap().await.status,
        StatusCode::REQUEST_TIMEOUT
    );
    assert_eq!(start.elapsed(), Duration::from_secs(5));
    visitor.reload().await;
}

/// The first check is a filter. The one after the body decides.
#[tokio::test(start_paused = true)]
async fn a_proof_that_ends_while_the_body_arrives_is_refused() {
    let later = |path: &str, proof: &str| {
        let (send, receive) = oneshot::channel();
        let body = libcfd::Body::from_reader(Later::new(receive));
        (post(path, Some(proof), body), send)
    };
    let visitor = Visitor::new();
    let gate = &visitor.gate;
    // A slow phone: the body needs most of the time.
    let slow = Visitor::new();
    let (request, send) = later(REDEEM, &slow.ticket_proof());
    let reply = answer(&slow.gate, request);
    sleep(Duration::from_millis(4_500)).await;
    send.send(slow.redemption().into_bytes()).unwrap();
    assert_eq!(reply.await.status, StatusCode::OK);

    let (request, send) = later(REDEEM, &visitor.ticket_proof());
    let reply = answer(gate, request);
    let old = visitor.open().await;
    send.send(visitor.redemption().into_bytes()).unwrap();
    assert_eq!(reply.await.status, StatusCode::FORBIDDEN);

    let (request, send) = later(RPC, &old);
    let reply = answer(gate, request);
    let new = visitor.reload().await;
    send.send(SUMMARY.into()).unwrap();
    assert_eq!(reply.await.status, StatusCode::FORBIDDEN);
    assert_eq!(visitor.read(&new).await, StatusCode::OK);

    // The body is still checked: a proof in the headers does not replace it.
    let wrong = json!({"key": Browser::new().key()}).to_string();
    let request = whole(CHALLENGE, &visitor.key_proof(), &wrong);
    assert_eq!(status(gate, request).await, StatusCode::FORBIDDEN);
    let other = Visitor::new();
    let wrong = json!({"ticket": "0".repeat(64)}).to_string();
    let request = whole(REDEEM, &other.ticket_proof(), &wrong);
    assert_eq!(status(&other.gate, request).await, StatusCode::FORBIDDEN);
    other.open().await;
}

#[tokio::test(start_paused = true)]
async fn a_proof_has_one_spelling() {
    let visitor = Visitor::new();
    let ticket = visitor.ticket.clone();
    let check = async |path: &str, name: &str, value: &str| {
        for wrong in [
            value.to_owned(),
            format!("{} {value}", name.to_lowercase()),
            format!("{} {value}", name.to_uppercase()),
            format!("{name}  {value}"),
            format!("{name}\t{value}"),
            format!("{name}:{value}"),
            format!("{name} {value}0"),
            format!("{name} {value} {value}"),
            format!("{name} {}", &value[1..]),
            format!("{name} {}", value.to_uppercase()),
            format!("{name} \"{value}\""),
        ] {
            let request = stalled(path, Some(&wrong));
            assert_eq!(at_once(&visitor.gate, request).await, StatusCode::FORBIDDEN);
        }
        let proof = format!("{name} {value}");
        let mut twice = stalled(path, Some(&proof));
        twice.headers.append(AUTHORIZATION, proof.parse().unwrap());
        assert_eq!(at_once(&visitor.gate, twice).await, StatusCode::FORBIDDEN);
    };
    // A ticket of digits only would have no other case.
    assert!(ticket.bytes().any(|byte| byte.is_ascii_lowercase()));
    check(REDEEM, "Ticket", &ticket).await;
    let bearer = visitor.open().await;
    check(CHALLENGE, "Key", &visitor.browser.key()).await;
    check(CONTINUE, "Key", &visitor.browser.key()).await;
    check(RPC, "Bearer", &bearer["Bearer ".len()..]).await;
}

/// TD-04: a reply keeps its place until it was sent.
#[tokio::test(start_paused = true)]
async fn replies_that_wait_are_bounded() {
    let visitor = Visitor::new();
    let gate = &visitor.gate;
    let bearer = visitor.open().await;
    let mut unsent = Vec::new();
    for _ in 0..8 {
        let reply = answer(gate, whole(RPC, &bearer, SUMMARY)).await;
        assert_eq!(reply.status, StatusCode::OK);
        unsent.push(reply);
    }
    let next = || whole(RPC, &bearer, SUMMARY);
    assert_eq!(at_once(gate, next()).await, StatusCode::SERVICE_UNAVAILABLE);
    // The page can still continue, and a sent reply frees its place.
    visitor.signature().await;
    let mut sent = unsent.pop().unwrap();
    assert!(!sent.body.collect().await.unwrap().is_empty());
    drop(sent);
    assert_eq!(status(gate, next()).await, StatusCode::OK);

    // What a stranger can leave unsent takes no place.
    for _ in 0..MANY {
        unsent.push(answer(gate, get("/viewer.js")).await);
        unsent.push(answer(gate, stalled(RPC, None)).await);
    }
    assert_eq!(status(gate, next()).await, StatusCode::OK);
}

const FILES: [&str; 5] = ["/", "/viewer", "/host.js", "/viewer.js", "/style.css"];

/// A visit with all files, and whether every one of them was sent.
async fn load(gate: &Gate) -> bool {
    let mut sent = true;
    for path in FILES {
        sent &= at_once(gate, get(path)).await == StatusCode::OK;
    }
    sent
}

/// TP-02: the files are the only thing that a request without a proof gets.
#[tokio::test(start_paused = true)]
async fn the_files_of_the_page_have_one_limit_for_everybody() {
    let (gate, _) = open_gate();
    for visit in 1..=12 {
        assert!(load(&gate).await, "visit {visit}");
    }
    for path in FILES {
        let mut reply = answer(&gate, get(path)).await;
        assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS, "{path}");
        assert_eq!(reply.headers["retry-after"], "1");
        assert_eq!(reply.headers[CACHE_CONTROL], "no-store");
        assert_eq!(reply.headers["x-content-type-options"], "nosniff");
        let body = reply.body.collect().await.unwrap();
        assert_eq!(body, br#"{"error":"request rejected"}"#);
    }
    // A refusal costs nothing, and one file is earned in 200 milliseconds.
    tokio::time::advance(Duration::from_millis(200) - Duration::from_nanos(1)).await;
    assert_eq!(
        at_once(&gate, get("/")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    tokio::time::advance(Duration::from_nanos(1)).await;
    assert_eq!(at_once(&gate, get("/")).await, StatusCode::OK);
    assert_eq!(
        at_once(&gate, get("/")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(load(&gate).await);
    assert!(!load(&gate).await);
    // Never more than the first amount is saved.
    tokio::time::advance(Duration::from_secs(3600)).await;
    for _ in 0..12 {
        assert!(load(&gate).await);
    }
    assert_eq!(
        at_once(&gate, get("/")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test(start_paused = true)]
async fn proven_requests_and_junk_do_not_touch_the_limit_of_the_files() {
    let visitor = Visitor::new();
    let gate = &visitor.gate;
    for _ in 0..3 {
        for request in unproven(&[]) {
            assert_eq!(at_once(gate, request).await, StatusCode::FORBIDDEN);
        }
        // Requests that are refused for another reason are no files either.
        let mut head = get("/");
        head.method = Method::HEAD;
        assert_eq!(at_once(gate, head).await, StatusCode::METHOD_NOT_ALLOWED);
        for path in ["/missing", "/?a", "/favicon.ico"] {
            assert_ne!(at_once(gate, get(path)).await, StatusCode::OK);
        }
        let mut with_body = get("/");
        with_body.body = libcfd::Body::from_bytes(b"x".to_vec());
        assert_eq!(at_once(gate, with_body).await, StatusCode::BAD_REQUEST);
    }
    let mut bearer = visitor.open().await;
    for _ in 0..12 {
        assert!(load(gate).await);
    }
    // The visitor who is there goes on while nobody can load the page.
    for _ in 0..MANY {
        assert_eq!(at_once(gate, get("/")).await, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(visitor.read(&bearer).await, StatusCode::OK);
    }
    bearer = visitor.reload().await;
    assert_eq!(visitor.read(&bearer).await, StatusCode::OK);
}

#[tokio::test]
async fn a_local_session_has_no_limit_for_its_files() {
    let (sessions, _) = create_demo(TimeLimits::default()).unwrap();
    let local = Server {
        sessions,
        busy: Arc::new(AtomicBool::new(false)),
        authority: "127.0.0.1:1".into(),
        origin: "http://127.0.0.1:1".into(),
        shared: false,
        confirm: false,
    };
    for _ in 0..MANY {
        for path in FILES {
            let sent = Request::get(path).header(HOST, "127.0.0.1:1");
            let sent = sent.body(http_body_util::Empty::<Bytes>::new()).unwrap();
            let reply = local.handle(sent, &AtomicBool::new(false)).await;
            assert_eq!(reply.status(), StatusCode::OK);
        }
    }
}

#[tokio::test]
async fn static_replies_share_the_bytes_of_the_program() {
    let bytes = |place| async {
        let reply = crate::transport::response(
            StatusCode::OK,
            "text/javascript",
            Bytes::from_static(crate::transport::HOST_SCRIPT.as_bytes()),
        );
        unsent(reply, place).await.1.bytes
    };
    let program = crate::transport::HOST_SCRIPT.as_ptr();
    assert!(std::ptr::eq(bytes(None).await.as_ptr(), program));
    let place = Arc::new(Semaphore::new(1)).try_acquire_owned().unwrap();
    assert!(!std::ptr::eq(bytes(Some(place)).await.as_ptr(), program));
}
