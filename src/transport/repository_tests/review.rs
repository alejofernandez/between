//! US-073: the route of a review and what the command prints (SR-44 to SR-47).
use super::*;
use crate::session::EndpointNames;
use crate::session::review::{MAX_BODY, MAX_REFUSALS};
use crate::transport::repository::Captured;
use crate::transport::review::run;
use std::cell::RefCell;

const REVIEWER: &[Scope] = &[Scope::SessionRead, Scope::DiffRead, Scope::ReviewSend];

fn feedback(id: &str, text: &str) -> String {
    let comment = json!({"fileId": "f1", "side": "new", "first": 1, "last": 1, "text": text});
    json!({"v": 11, "resource": id, "generation": 1, "comments": [comment], "general": null})
        .to_string()
}

/// Send exactly these bytes and return the status and the time it took.
fn raw(address: std::net::SocketAddr, request: String) -> (u16, Duration) {
    let start = Instant::now();
    let mut socket = std::net::TcpStream::connect(address).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(8)))
        .unwrap();
    socket.write_all(request.as_bytes()).unwrap();
    let mut reply = Vec::new();
    // A refused body can end the connection with a reset, after the reply.
    let _ = socket.read_to_end(&mut reply);
    let reply = String::from_utf8(reply).unwrap();
    let status = reply.split_whitespace().nth(1).unwrap_or("0").parse();
    (status.unwrap(), start.elapsed())
}

fn announced(fixture: &Fixture, path: &str, token: &str, length: usize) -> String {
    format!(
        "POST {path} HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n",
        fixture.server.authority, fixture.server.origin
    )
}

async fn status(fixture: &Fixture, request: String) -> (u16, Duration) {
    let address = fixture.address;
    let client = tokio::task::spawn_blocking(move || raw(address, request));
    client.await.unwrap()
}

// SR-44, TR-02: without the scope, nobody waits for a body.
#[tokio::test]
async fn a_reading_session_is_refused_before_the_body() {
    let (_repo, owner) = staged(&[(b"file", b"fixture\n")]);
    let fixture = Fixture::new(owner, ALL).await;
    let token = fixture.redeem().await;
    for length in [2, MAX_BYTES + 1, MAX_BODY, MAX_BODY + 1] {
        for token in [&token, &"0".repeat(64)] {
            let (status, took) = status(&fixture, announced(&fixture, REVIEW, token, length)).await;
            assert_eq!(status, 403);
            assert!(took < Duration::from_secs(2), "it waited for the body");
        }
    }
    let id = fixture.comparison(&token).await;
    let (status, _) = fixture
        .post(REVIEW, Some(&token), &feedback(&id, "x"))
        .await;
    assert_eq!(status, 403);
    assert_eq!(fixture.server.sessions.poll(), Ok(None));
    let policy = fixture.server.static_asset("/");
    let policy = policy.headers()["content-security-policy"]
        .to_str()
        .unwrap();
    assert!(!policy.contains("review"));
}

// SR-45: the larger limit is only for this route and only with the scope.
#[tokio::test]
async fn the_body_limit_is_64_kib_only_for_the_review() {
    let (_repo, owner) = staged(&[(b"file", b"fixture\n")]);
    let mut fixture = Fixture::new(owner, REVIEWER).await;
    let token = fixture.redeem().await;
    let id = fixture.comparison(&token).await;
    let (status_of_rpc, _) =
        status(&fixture, announced(&fixture, RPC, &token, MAX_BYTES + 1)).await;
    assert_eq!(status_of_rpc, 413);

    let mut body = feedback(&id, "x");
    body.push_str(&" ".repeat(MAX_BODY - body.len()));
    // Announced, and sent in chunks without a length.
    let (announced_large, took) =
        status(&fixture, announced(&fixture, REVIEW, &token, MAX_BODY + 1)).await;
    assert_eq!(announced_large, 413);
    assert!(took < Duration::from_secs(2));
    let head = announced(&fixture, REVIEW, &token, 0)
        .replace("Content-Length: 0", "Transfer-Encoding: chunked");
    let chunked = format!("{head}{:x}\r\n{body} \r\n0\r\n\r\n", body.len() + 1);
    assert_eq!(status(&fixture, chunked).await.0, 413);
    assert_eq!(fixture.server.sessions.poll(), Ok(None));

    let (status, reply) = fixture.post(REVIEW, Some(&token), &body).await;
    assert_eq!((status, reply), (200, json!({"received": true})));
    let ended = timeout(Duration::from_secs(2), &mut fixture.task).await;
    assert_eq!(ended.unwrap().unwrap(), Ok("feedback received"));
}

#[tokio::test]
async fn the_route_has_every_check_of_the_rpc_route() {
    let (_repo, owner) = staged(&[(b"file", b"fixture\n")]);
    let fixture = Fixture::new(owner, REVIEWER).await;
    let token = fixture.redeem().await;
    let id = fixture.comparison(&token).await;
    let body = feedback(&id, "x");
    let good = format!("{}{body}", announced(&fixture, REVIEW, &token, body.len()));
    let (authority, origin) = (&fixture.server.authority, &fixture.server.origin);
    for (from, to, expected) in [
        (
            format!("Host: {authority}"),
            "Host: localhost".to_owned(),
            403,
        ),
        (format!("Origin: {origin}"), "Origin: null".to_owned(), 403),
        (format!("Origin: {origin}\r\n"), String::new(), 403),
        ("application/json".to_owned(), "text/plain".to_owned(), 400),
        (
            format!("Bearer {token}"),
            format!("Bearer {}", fixture.ticket),
            403,
        ),
        (format!("Bearer {token}"), format!("Basic {token}"), 403),
        (
            format!("Authorization: Bearer {token}\r\n"),
            String::new(),
            403,
        ),
        ("POST ".to_owned(), "GET ".to_owned(), 405),
        ("POST ".to_owned(), "PUT ".to_owned(), 405),
        ("/api/review ".to_owned(), "/api/review?x ".to_owned(), 400),
        ("/api/review ".to_owned(), "/api/review/ ".to_owned(), 404),
    ] {
        let wrong = good.replacen(&from, &to, 1);
        assert_ne!(wrong, good);
        assert_eq!(status(&fixture, wrong).await.0, expected, "{from:?} {to:?}");
    }
    // None of them was counted, and an RPC cannot send feedback.
    let operation = json!({"v":11,"id":2,"op":"review:send","resource":id,"generation":1});
    fixture
        .reject(Some(&token), &operation.to_string(), 400)
        .await;
    fixture.reject(Some(&token), &body, 400).await;
    let (last, _) = fixture.post(REVIEW, Some(&token), &body).await;
    assert_eq!(last, 200);
}

#[tokio::test]
async fn five_refused_requests_end_the_session_without_a_report() {
    let (_repo, owner) = staged(&[(b"file", b"fixture\n")]);
    let mut fixture = Fixture::new(owner, REVIEWER).await;
    let token = fixture.redeem().await;
    let id = fixture.comparison(&token).await;
    for body in ["[]", "{", &feedback("demo-a", "x"), &feedback(&id, "")] {
        assert_eq!(fixture.post(REVIEW, Some(&token), body).await.0, 400);
    }
    assert_eq!(MAX_REFUSALS, 5);
    // The end of the session can cut the last reply.
    let last = format!("{}[]", announced(&fixture, REVIEW, &token, 2));
    status(&fixture, last).await;
    let ended = timeout(Duration::from_secs(2), &mut fixture.task).await;
    assert_eq!(
        ended.unwrap().unwrap(),
        Ok("too many wrong requests to send feedback")
    );
}

/// What a command wrote, for a client that runs while the session does.
#[derive(Clone, Default)]
struct Shared(std::rc::Rc<RefCell<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Closed;
impl Write for Closed {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn captured(owner: SnapshotOwner) -> Captured {
    Captured {
        owner,
        text: "fixture".to_owned(),
        names: EndpointNames {
            base: b"HEAD".to_vec(),
            target: b"INDEX".to_vec(),
        },
        more_ignored: true,
    }
}

/// Run the command with `client`, which gets the origin and the ticket.
async fn command(
    client: impl AsyncFnOnce(String, String),
    interrupt: impl Future<Output = Result<(), &'static str>>,
    limits: TimeLimits,
    stdout: &mut impl Write,
) -> (Result<Ended, String>, String) {
    let (_repo, owner) = staged(&[(b"file", b"fixture\n")]);
    let notices = Shared::default();
    let mut terminal = notices.clone();
    let url = async {
        loop {
            let text = String::from_utf8(notices.0.borrow().clone()).unwrap();
            if let Some((origin, ticket)) =
                text.lines().find_map(|line| line.split_once("/#ticket="))
            {
                break (origin.to_owned(), ticket.to_owned());
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let output = (stdout, &mut terminal);
    let session = run(
        move |_: &_| Ok(captured(owner)),
        interrupt,
        limits,
        false,
        output,
        |_| async { panic!("opener reached") },
    );
    let (result, ()) = tokio::join!(session, async {
        let (origin, ticket) = url.await;
        client(origin, ticket).await;
    });
    let said = String::from_utf8(notices.0.borrow().clone()).unwrap();
    (result, said)
}

fn call(origin: &str, path: &str, token: Option<&str>, body: &str) -> (u16, Value) {
    let authority = origin.strip_prefix("http://").unwrap();
    let auth = token
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    let mut socket = std::net::TcpStream::connect(authority).unwrap();
    write!(socket, "POST {path} HTTP/1.1\r\nHost: {authority}\r\nOrigin: {origin}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    let mut reply = String::new();
    socket.read_to_string(&mut reply).unwrap();
    let (head, body) = reply.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, serde_json::from_str(body).unwrap())
}

/// Redeem the ticket, and return the token with the ID of the comparison.
fn enter(origin: &str, ticket: &str) -> (String, String) {
    let ticket = json!({"ticket": ticket}).to_string();
    let (_, reply) = call(origin, REDEEM, None, &ticket);
    let token = reply["token"].as_str().unwrap().to_owned();
    let (_, reply) = call(origin, RPC, Some(&token), SUMMARY);
    let id = reply["result"]["comparison"].as_str().unwrap().to_owned();
    assert_eq!(
        reply["result"]["scopes"],
        json!(["session:read", "diff:read", "context:read", "review:send"])
    );
    let remaining = reply["result"]["review"]["remaining"].as_u64().unwrap();
    assert!((7190..=7200).contains(&remaining));
    (token, id)
}

#[tokio::test]
async fn only_the_report_goes_to_standard_output_after_the_reply_arrived() {
    let mut stdout = Vec::new();
    let client = async |origin: String, ticket: String| {
        let answered = tokio::task::spawn_blocking(move || {
            let (token, id) = enter(&origin, &ticket);
            let policy = |origin: &str| {
                let mut socket =
                    std::net::TcpStream::connect(origin.strip_prefix("http://").unwrap()).unwrap();
                write!(
                    socket,
                    "GET / HTTP/1.1\r\nHost: {}\r\n\r\n",
                    origin.strip_prefix("http://").unwrap()
                )
                .unwrap();
                let mut reply = String::new();
                socket.read_to_string(&mut reply).unwrap();
                reply
            };
            assert!(policy(&origin).contains(&format!(" {origin}/api/review; frame-src")));
            call(
                &origin,
                REVIEW,
                Some(&token),
                &feedback(&id, "Why?\nBecause."),
            )
        });
        assert_eq!(answered.await.unwrap(), (200, json!({"received": true})));
    };
    let limits = TimeLimits::default();
    let (result, said) = command(client, std::future::pending(), limits, &mut stdout).await;
    assert_eq!(result, Ok(Ended::Feedback));
    let report = String::from_utf8(stdout).unwrap();
    assert!(report.starts_with("# Review feedback\n"));
    assert!(report.ends_with("```text\nfixture\n```\n\n> Why?\n> Because.\n"));
    assert!(!report.contains("ticket"));
    assert_eq!(
        said.lines().count(),
        2,
        "the note and the launch URL: {said}"
    );
}

#[tokio::test]
async fn an_end_without_feedback_prints_none_and_differs_from_an_error() {
    let nobody = async |_: String, _: String| {};
    let short = TimeLimits {
        ticket: Duration::from_millis(100),
        ..TimeLimits::default()
    };
    let mut stdout = Vec::new();
    let (result, _) = command(nobody, std::future::pending(), short, &mut stdout).await;
    assert_eq!(result, Ok(Ended::NoFeedback("ticket expired")));
    let interrupt = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        Ok(())
    };
    let (result, _) = command(nobody, interrupt, TimeLimits::default(), &mut stdout).await;
    assert_eq!(result, Ok(Ended::NoFeedback("interrupted")));

    let run = |capture: Result<Captured, String>, interrupt: bool, stdout: &mut Vec<u8>| {
        let ready = std::future::poll_fn(move |_| match interrupt {
            true => std::task::Poll::Ready(Ok(())),
            false => std::task::Poll::Pending,
        });
        let mut out = std::mem::take(stdout);
        async move {
            let mut said = Vec::new();
            let output = (&mut out, &mut said);
            let limits = TimeLimits::default();
            let opener = |_| async { Err("browser launch failed") };
            let result = run(move |_: &_| capture, ready, limits, true, output, opener).await;
            assert!(out.is_empty());
            result
        }
    };
    let before = run(Err("x".into()), true, &mut stdout).await;
    let message = "interrupted before the comparison was ready";
    assert_eq!(before, Ok(Ended::NoFeedback(message)));
    let failed = run(Err("no such revision".into()), false, &mut stdout).await;
    assert_eq!(failed, Err("no such revision".to_owned()));
    let (_repo, owner) = staged(&[(b"file", b"fixture\n")]);
    let unopened = run(Ok(captured(owner)), false, &mut stdout).await;
    assert_eq!(unopened, Err("browser launch failed".to_owned()));
    assert!(stdout.is_empty());
}

#[tokio::test]
async fn a_closed_standard_output_is_an_error() {
    let client = async |origin: String, ticket: String| {
        let sent = tokio::task::spawn_blocking(move || {
            let (token, id) = enter(&origin, &ticket);
            call(&origin, REVIEW, Some(&token), &feedback(&id, "x"))
        });
        assert_eq!(sent.await.unwrap().0, 200);
    };
    let limits = TimeLimits::default();
    let (result, _) = command(client, std::future::pending(), limits, &mut Closed).await;
    assert_eq!(
        result,
        Err("the feedback was received, but could not be written".to_owned())
    );
}

// The page never reads the reply and then is gone. The session has the feedback.
// A page that is gone before Between has read the request has sent nothing.
#[tokio::test]
async fn a_lost_reply_does_not_lose_the_report() {
    let mut stdout = Vec::new();
    let start = Instant::now();
    let client = async |origin: String, ticket: String| {
        let gone = tokio::task::spawn_blocking(move || {
            let (token, id) = enter(&origin, &ticket);
            let authority = origin.strip_prefix("http://").unwrap();
            let body = feedback(&id, "x");
            let mut socket = std::net::TcpStream::connect(authority).unwrap();
            write!(socket, "POST {REVIEW} HTTP/1.1\r\nHost: {authority}\r\nOrigin: {origin}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            // An idle connection, as browsers open them, holds nothing up.
            let idle = std::net::TcpStream::connect(authority).unwrap();
            // The listener is closed when the session took the feedback.
            let limit = Instant::now() + Duration::from_secs(10);
            while std::net::TcpStream::connect(authority).is_ok() {
                assert!(Instant::now() < limit, "the feedback was not taken");
                std::thread::sleep(Duration::from_millis(20));
            }
            drop((socket, idle));
        });
        gone.await.unwrap();
    };
    let limits = TimeLimits::default();
    let (result, _) = command(client, std::future::pending(), limits, &mut stdout).await;
    assert_eq!(result, Ok(Ended::Feedback));
    assert!(String::from_utf8(stdout).unwrap().ends_with("> x\n"));
    assert!(start.elapsed() < CONNECTION_TIMEOUT + Duration::from_secs(2));
}

// Nothing is lost when Ctrl+C comes after the session took the feedback.
#[tokio::test]
async fn an_interruption_after_the_feedback_still_prints_it() {
    let (_repo, owner) = staged(&[(b"file", b"fixture\n")]);
    let (manager, ticket) = RepositorySessionManager::create_review(
        owner,
        String::new(),
        EndpointNames::default(),
        TimeLimits::default(),
        crate::session::Reach::Local,
    )
    .unwrap();
    let token = manager.redeem(&ticket.to_hex()).unwrap().to_hex();
    let call = request(SUMMARY);
    let reply: Value =
        serde_json::from_slice(&manager.dispatch_rpc(&token, &call).unwrap()).unwrap();
    let id = reply["result"]["comparison"].as_str().unwrap();
    manager
        .send_review(&token, feedback(id, "x").as_bytes())
        .unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let server = Arc::new(Server {
        sessions: Backend::Repository(Arc::new(manager)),
        busy: Arc::new(AtomicBool::new(false)),
        authority: String::new(),
        origin: String::new(),
        #[cfg(feature = "tunnel")]
        shared: false,
        #[cfg(feature = "tunnel")]
        confirm: false,
    });
    let ended = serve_loop(listener, server, std::future::ready(Ok(()))).await;
    assert_eq!(ended, Ok("feedback received"));
}
