//! US-074: feedback of a visitor, without a tunnel. SR-44, SR-45, SR-49; TR-02,
//! TR-07, TR-11.
use super::*;
use crate::repository::session_fixtures::{Repo, commit, index, write_ref};
use crate::session::device_key::fixture::Browser;
use crate::session::review::{MAX_BODY, MAX_REFUSALS};
use crate::transport::repository::capture;
use crate::transport::review::{Kept, finish};
use crate::transport::{Ended, Mode, RepositoryOptions, UserEnvironment};
use gix_object::Kind;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

const CHALLENGE: &str = "/api/session/challenge";
const CONTINUE: &str = "/api/session/continue";
const SUMMARY: &str = r#"{"v":11,"id":1,"op":"session:read","resource":null}"#;
const SENDS: &str = "Whoever opens the link can also send text to this command, once.\n";

/// A changed file, long new ones after it, and one that is far below.
pub(super) fn review_repository() -> Repo {
    let repo = Repo::new();
    let lines = |word: &str| -> String {
        (1..=120)
            .map(|n| match n {
                40..=43 => format!("const value_{n} = {word};\n"),
                _ => format!("const value_{n} = {n};\n"),
            })
            .collect()
    };
    let blob = repo.write_object(Kind::Blob, lines("before").as_bytes());
    let mut tree = b"100644 cart.ts\0".to_vec();
    tree.extend_from_slice(blob.as_slice());
    let tree = repo.write_object(Kind::Tree, &tree);
    let head = commit(&repo, tree, &[], "fixture", 1);
    write_ref(&repo, "HEAD", head.to_string().as_bytes());
    let entries = [(0o100644, blob, b"cart.ts".as_slice(), 0, None)];
    std::fs::write(repo.git.join("index"), index(2, &entries, b"")).unwrap();
    let folder = repo.git.parent().unwrap();
    std::fs::write(folder.join("cart.ts"), lines("after")).unwrap();
    let long: String = (1..=200).map(|n| format!("line {n}\n")).collect();
    for name in ["m1.txt", "m2.txt", "m3.txt", "m4.txt", "m5.txt"] {
        std::fs::write(folder.join(name), &long).unwrap();
    }
    std::fs::write(folder.join("zone.ts"), "one\ntwo\nthree\n").unwrap();
    repo
}

/// The session that `--public --review` creates, or `--public` alone.
pub(super) fn create(
    repo: &Repo,
    review: bool,
    kept: &Kept,
) -> Result<(Backend, Credential), crate::session::Error> {
    let options = RepositoryOptions {
        base: "HEAD".into(),
        target: "WORK".into(),
        repo: repo.git.parent().unwrap().to_owned(),
        mode: Some(Mode::Direct),
        git_dir: None,
        common_dir: None,
    };
    // No test may read the real configuration of Git.
    let nobody = UserEnvironment::default();
    let Ok(captured) = capture(&options, &nobody, &AtomicBool::new(false)) else {
        panic!("not captured")
    };
    assert_eq!(captured.notice(review).review, review);
    match review {
        true => captured.review_session(TimeLimits::default(), kept, reach(false)),
        false => captured.shared_session(TimeLimits::default()),
    }
}

/// A visitor who opened the link, with the current header value.
struct Reviewer {
    gate: Arc<Gate>,
    kept: Kept,
    browser: Browser,
    ticket: String,
    bearer: String,
    id: String,
    scopes: Value,
    _repo: Repo,
}

fn post(path: &str, proof: Option<&str>, body: libcfd::Body) -> libcfd::Request {
    let mut headers = vec![(ORIGIN, PUBLIC_ORIGIN), (CONTENT_TYPE, "application/json")];
    headers.extend(proof.map(|proof| (AUTHORIZATION, proof)));
    let uri = format!("{PUBLIC_ORIGIN}{path}");
    let mut sent = request(Method::POST, &uri, &headers, b"");
    sent.body = body;
    sent
}

fn stalled(path: &str, proof: &str) -> libcfd::Request {
    post(path, Some(proof), libcfd::Body::from_reader(Stalled))
}

fn whole(path: &str, proof: &str, body: &str) -> libcfd::Request {
    let body = libcfd::Body::from_bytes(body.as_bytes().to_vec());
    post(path, Some(proof), body)
}

async fn read(mut reply: libcfd::Response) -> (StatusCode, Value) {
    let bytes = reply.body.collect().await.unwrap();
    (reply.status, serde_json::from_slice(&bytes).unwrap())
}

fn refused(status: StatusCode) -> (StatusCode, Value) {
    (status, json!({"error": "request rejected"}))
}

impl Reviewer {
    async fn new(review: bool) -> Self {
        let repo = review_repository();
        let kept = Kept::new();
        let (sessions, ticket) = create(&repo, review, &kept).unwrap();
        let gate = Gate::new();
        let (server, _) = public_server(sessions, &ticket, HOST_NAME);
        assert!(gate.server.set(server).is_ok());
        let mut visitor = Self {
            gate: Arc::new(gate),
            kept,
            browser: Browser::new(),
            ticket: format!("Ticket {}", ticket.to_hex()),
            bearer: String::new(),
            id: String::new(),
            scopes: Value::Null,
            _repo: repo,
        };
        let body = json!({"ticket": ticket.to_hex(), "key": visitor.browser.key()});
        let sent = whole(REDEEM, &visitor.ticket, &body.to_string());
        visitor.bearer = visitor.token(sent).await;
        let (_, summary) = visitor.call(RPC, &visitor.bearer, SUMMARY).await;
        let result = &summary["result"];
        visitor.id = result["comparison"].as_str().unwrap().to_owned();
        visitor.scopes = result["scopes"].clone();
        visitor
    }

    async fn call(&self, path: &str, proof: &str, body: &str) -> (StatusCode, Value) {
        read(answer(&self.gate, whole(path, proof, body)).await).await
    }

    async fn token(&self, sent: libcfd::Request) -> String {
        let (status, reply) = read(answer(&self.gate, sent).await).await;
        assert_eq!(status, StatusCode::OK);
        format!("Bearer {}", reply["token"].as_str().unwrap())
    }

    fn key(&self) -> String {
        format!("Key {}", self.browser.key())
    }

    /// Continue as a reloaded page. Returns the earlier header value.
    async fn reload(&mut self) -> String {
        let key = json!({"key": self.browser.key()}).to_string();
        let (_, reply) = self.call(CHALLENGE, &self.key(), &key).await;
        let signature = self
            .browser
            .sign(PUBLIC_ORIGIN, reply["challenge"].as_str().unwrap());
        let body = json!({"key": self.browser.key(), "signature": signature}).to_string();
        let new = self.token(whole(CONTINUE, &self.key(), &body)).await;
        std::mem::replace(&mut self.bearer, new)
    }

    fn feedback(&self, text: &str) -> String {
        let comment = json!({"fileId": "f1", "side": "new", "first": 41, "last": 41, "text": text});
        json!({"v": 11, "resource": self.id, "generation": 1, "comments": [comment], "general": null})
            .to_string()
    }

    async fn send(&self, proof: &str, text: &str) -> (StatusCode, Value) {
        self.call(REVIEW, proof, &self.feedback(text)).await
    }

    /// End as the program does, with a stand-in for the connector.
    async fn end(
        &self,
        tunnel: impl Future,
        interrupt: impl Future<Output = Result<(), &'static str>>,
    ) -> (Result<Ended, String>, String) {
        let (stop, _stopped) = oneshot::channel();
        let server = Arc::clone(self.gate.server.get().unwrap());
        let session = async {
            loop {
                if let Ok(Some(reason)) = server.sessions.poll() {
                    return Ok(termination_message(reason));
                }
                sleep(Duration::from_millis(50)).await;
            }
        };
        let served = lifecycle(&self.gate, tunnel, stop, interrupt, session).await;
        let mut stdout = Vec::new();
        let ended = finish(&self.kept, served.map_err(String::from), &mut stdout);
        // There is nothing to print a second time.
        let mut again = Vec::new();
        let _ = finish(&self.kept, Err("again".into()), &mut again);
        assert!(again.is_empty());
        (ended, String::from_utf8(stdout).unwrap())
    }
}

fn printed(report: &str, text: &str) -> bool {
    report.starts_with("# Review feedback\n")
        && report.contains("from an untrusted source")
        && report.contains("`--confirm`")
        && report.ends_with(&format!("\n> {text}\n"))
}

// SR-46: the report of a public link is never that of a local review.
#[test]
fn a_public_link_is_not_trusted_with_or_without_a_code() {
    use crate::session::Reach;
    assert_eq!(reach(false), Reach::Link);
    assert_eq!(reach(true), Reach::LinkAndCode);
}

#[tokio::test]
async fn a_visitor_of_a_review_can_read_and_send_once() {
    let reviewer = Reviewer::new(true).await;
    let scopes = json!(["session:read", "diff:read", "context:read", "review:send"]);
    assert_eq!(reviewer.scopes, scopes);
    let policy = answer(&reviewer.gate, get("/")).await;
    let policy = policy.headers["content-security-policy"].to_str().unwrap();
    assert!(policy.contains(&format!(" {PUBLIC_ORIGIN}{REVIEW};")));
    let refresh = json!({"v":11,"id":5,"op":"diff:refresh","resource":reviewer.id,"generation":1});
    let refresh = refresh.to_string();
    let reply = reviewer.call(RPC, &reviewer.bearer, &refresh).await;
    assert_eq!(reply, refused(StatusCode::FORBIDDEN));

    let sent = reviewer.send(&reviewer.bearer, "Why?").await;
    assert_eq!(sent, (StatusCode::OK, json!({"received": true})));
    let second = reviewer.send(&reviewer.bearer, "Again").await;
    assert_eq!(second, refused(StatusCode::FORBIDDEN));
    let (ended, report) = reviewer.end(never(), never()).await;
    assert_eq!(ended, Ok(Ended::Feedback));
    assert!(printed(&report, "Why?"), "{report}");
    assert!(report.contains("const value_41 = after;") && !report.contains("Again"));
}

// SR-44, SR-49, TR-02: the same request, once without the scope.
#[tokio::test(start_paused = true)]
async fn only_the_current_token_of_a_review_makes_between_wait() {
    let at_once = async |reviewer: &Reviewer, proof: &str| {
        let start = Instant::now();
        let status = status(&reviewer.gate, stalled(REVIEW, proof)).await;
        (status, start.elapsed())
    };
    let denied = (StatusCode::FORBIDDEN, Duration::ZERO);
    let reader = Reviewer::new(false).await;
    let scopes = json!(["session:read", "diff:read", "context:read"]);
    assert_eq!(reader.scopes, scopes);
    let policy = answer(&reader.gate, get("/")).await;
    let policy = policy.headers["content-security-policy"].to_str().unwrap();
    assert!(!policy.contains("review"));
    assert_eq!(at_once(&reader, &reader.bearer).await, denied);
    // The scope is decided before a place, so all places in use change nothing.
    let held: Vec<_> = (0..8)
        .map(|_| answer(&reader.gate, stalled(RPC, &reader.bearer)))
        .collect();
    let (full, _) = reader.call(RPC, &reader.bearer, SUMMARY).await;
    assert_eq!(full, StatusCode::SERVICE_UNAVAILABLE);
    let sent = reader.send(&reader.bearer, "x").await;
    assert_eq!(sent, refused(StatusCode::FORBIDDEN));
    drop(held);

    let mut reviewer = Reviewer::new(true).await;
    let old = reviewer.reload().await;
    let token = &reviewer.bearer["Bearer ".len()..];
    for wrong in [
        old.clone(),
        reviewer.ticket.clone(),
        reviewer.key(),
        format!("Bearer {}", "0".repeat(64)),
        format!("Ticket {token}"),
        format!("bearer {token}"),
        token.to_owned(),
        String::new(),
    ] {
        assert_eq!(at_once(&reviewer, &wrong).await, denied);
    }
    let none = post(REVIEW, None, libcfd::Body::from_reader(Stalled));
    assert_eq!(status(&reviewer.gate, none).await, StatusCode::FORBIDDEN);
    assert_eq!(
        reviewer.send(&old, "Old").await,
        refused(StatusCode::FORBIDDEN)
    );
    // The current token may wait for its body, but not longer than others.
    let waited = (StatusCode::REQUEST_TIMEOUT, CONNECTION_TIMEOUT);
    assert_eq!(at_once(&reviewer, &reviewer.bearer).await, waited);
    // None of these was counted as a refusal of the review.
    for _ in 1..MAX_REFUSALS {
        let (status, _) = reviewer.call(REVIEW, &reviewer.bearer, "{}").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    assert_eq!(reviewer.send(&reviewer.bearer, "New").await.0, 200);
}

#[tokio::test(start_paused = true)]
async fn an_earlier_token_fails_also_after_its_headers_were_accepted() {
    let mut reviewer = Reviewer::new(true).await;
    let (send, receive) = oneshot::channel();
    let body = libcfd::Body::from_reader(places::Later::new(receive));
    let sent = post(REVIEW, Some(&reviewer.bearer), body);
    let waiting = answer(&reviewer.gate, sent);
    reviewer.reload().await;
    send.send(reviewer.feedback("Too late").into_bytes())
        .unwrap();
    assert_eq!(read(waiting.await).await, refused(StatusCode::FORBIDDEN));
    assert_eq!(reviewer.send(&reviewer.bearer, "New").await.0, 200);
    let (_, report) = reviewer.end(never(), never()).await;
    assert!(printed(&report, "New") && !report.contains("Too late"));
}

#[tokio::test(start_paused = true)]
async fn feedback_uses_the_places_of_the_visitor() {
    let reviewer = Reviewer::new(true).await;
    let gate = &reviewer.gate;
    let fill = |path: &'static str, proof: &str| {
        (0..8)
            .map(|_| answer(gate, stalled(path, proof)))
            .collect::<Vec<_>>()
    };
    let busy = refused(StatusCode::SERVICE_UNAVAILABLE);
    for path in [RPC, REVIEW] {
        let held = fill(path, &reviewer.bearer);
        assert_eq!(reviewer.send(&reviewer.bearer, "x").await, busy);
        drop(held);
    }
    // Everybody can know the public key.
    let _held = fill(CHALLENGE, &reviewer.key());
    let key = json!({"key": reviewer.browser.key()}).to_string();
    let full = reviewer.call(CHALLENGE, &reviewer.key(), &key).await;
    assert_eq!(full, busy);
    assert_eq!(reviewer.send(&reviewer.bearer, "x").await.0, 200);
}

// SR-45: the larger body only here, also through the adapter.
#[tokio::test]
async fn the_body_limit_of_a_review_holds_through_the_adapter() {
    let reviewer = Reviewer::new(true).await;
    let padded = |length: usize| {
        let body = reviewer.feedback("x");
        body.clone() + &" ".repeat(length - body.len())
    };
    let large = refused(StatusCode::PAYLOAD_TOO_LARGE);
    let bearer = &reviewer.bearer;
    let rpc = SUMMARY.to_owned() + &" ".repeat(MAX_BYTES);
    assert_eq!(reviewer.call(RPC, bearer, &rpc).await, large);
    let long = padded(MAX_BODY + 1);
    assert_eq!(reviewer.call(REVIEW, bearer, &long).await, large);
    let mut announced = stalled(REVIEW, bearer);
    let length = (MAX_BODY + 1).to_string().parse().unwrap();
    announced.headers.insert(CONTENT_LENGTH, length);
    assert_eq!(read(answer(&reviewer.gate, announced).await).await, large);
    let exact = padded(MAX_BODY);
    assert_eq!(reviewer.call(REVIEW, bearer, &exact).await.0, 200);
}

/// The reply leaves before the tunnel is told to stop, and nobody can hold it up
/// for longer than its time.
#[tokio::test(start_paused = true)]
async fn the_answer_leaves_before_the_tunnel_stops() {
    for (leaves, expected) in [
        (Some(Duration::from_secs(1)), Duration::from_secs(1)),
        (None, CONNECTION_TIMEOUT),
    ] {
        let reviewer = Reviewer::new(true).await;
        let body = reviewer.feedback("Slow");
        let reply = answer(&reviewer.gate, whole(REVIEW, &reviewer.bearer, &body)).await;
        assert_eq!(reply.status, StatusCode::OK);
        let start = Instant::now();
        let gate = Arc::clone(&reviewer.gate);
        let reader = tokio::spawn(async move {
            match leaves {
                Some(time) => sleep(time).await,
                None => std::future::pending().await,
            }
            assert!(!gate.is_closed(), "closed before the reply left");
            assert_eq!(read(reply).await.1, json!({"received": true}));
        });
        let (stop, stopped) = oneshot::channel();
        let tunnel = async {
            let _ = stopped.await;
            // Told to stop only after that, and access had already ended.
            assert!(reviewer.gate.is_closed());
            start.elapsed()
        };
        let session = async { Ok("feedback received") };
        let mut tunnel = pin!(tunnel);
        let mut stopped_after = None;
        let watched = async { stopped_after = Some(tunnel.as_mut().await) };
        let served = lifecycle(&reviewer.gate, watched, stop, never(), session).await;
        assert_eq!(stopped_after, Some(expected));
        let mut stdout = Vec::new();
        let ended = finish(&reviewer.kept, served.map_err(String::from), &mut stdout);
        assert_eq!(ended, Ok(Ended::Feedback));
        assert!(printed(&String::from_utf8(stdout).unwrap(), "Slow"));
        reader.abort();
    }
}

// Whatever ends the command after the session took the feedback, it is printed.
#[tokio::test(start_paused = true)]
async fn accepted_feedback_is_printed_once_however_the_command_ends() {
    let accepted = async || {
        let reviewer = Reviewer::new(true).await;
        // The page that sent it is gone, or heard of a time limit.
        let sent = reviewer.send(&reviewer.bearer, "Kept").await;
        assert_eq!(sent.0, 200);
        reviewer
    };
    let feedback = |(ended, report): (Result<Ended, String>, String)| {
        assert_eq!(ended, Ok(Ended::Feedback));
        assert!(printed(&report, "Kept"));
    };
    feedback(accepted().await.end(async {}, never()).await);
    feedback(accepted().await.end(never(), after(0)).await);
    let dies_later = sleep(Duration::from_millis(10));
    feedback(accepted().await.end(dies_later, never()).await);

    // The same ends without feedback.
    let nothing = String::new();
    let failed = Reviewer::new(true).await.end(async {}, never()).await;
    assert_eq!(failed, (Err(FAILED.to_owned()), nothing.clone()));
    let interrupted = Reviewer::new(true).await.end(never(), after(0)).await;
    let reason = Ok(Ended::NoFeedback("interrupted"));
    assert_eq!(interrupted, (reason, nothing.clone()));
    let refusing = Reviewer::new(true).await;
    for _ in 0..MAX_REFUSALS {
        refusing.call(REVIEW, &refusing.bearer, "{}").await;
    }
    let reason = Ok(Ended::NoFeedback(
        "too many wrong requests to send feedback",
    ));
    assert_eq!(refusing.end(never(), never()).await, (reason, nothing));
}

/// Let a request go as far as it can, and then drop it, as the edge does when the
/// requester is gone.
async fn dropped(request: impl Future<Output = libcfd::Response>) {
    let mut request = Box::pin(request);
    let ready = std::future::poll_fn(|context| {
        std::task::Poll::Ready(request.as_mut().poll(context).is_ready())
    });
    assert!(!ready.await, "answered before it was dropped");
}

/// SR-49: nobody is there for the answer, or the time of the request ended. Before
/// the end of its body nothing is taken, and after it the feedback is.
#[tokio::test]
async fn a_requester_who_is_gone_loses_only_an_incomplete_request() {
    let reviewer = Reviewer::new(true).await;
    let gate = &reviewer.gate;
    let server = Arc::clone(gate.server.get().unwrap());
    let (send, receive) = oneshot::channel();
    let body = libcfd::Body::from_reader(places::Later::new(receive));
    dropped(answer(gate, post(REVIEW, Some(&reviewer.bearer), body))).await;
    assert!(send.send(Vec::new()).is_err(), "the body is gone too");
    assert_eq!(gate.visitor.available_permits(), 8);
    assert!(!server.busy.load(Ordering::Acquire));
    assert_eq!(server.sessions.poll(), Ok(None));

    let body = reviewer.feedback("Nobody waits");
    dropped(answer(gate, whole(REVIEW, &reviewer.bearer, &body))).await;
    // `end` waits until the session took it.
    let ended = timeout(Duration::from_secs(10), reviewer.end(never(), never()));
    let (ended, report) = ended.await.expect("the feedback was not taken");
    assert_eq!(ended, Ok(Ended::Feedback));
    assert!(printed(&report, "Nobody waits"));
}

// Standard output is for the report. The terminal says what the visitor can do.
#[tokio::test(start_paused = true)]
async fn the_link_and_the_notices_of_a_review_are_on_standard_error() {
    for confirm in [false, true] {
        let gate = Gate::new();
        let repo = review_repository();
        let kept = Kept::new();
        let terminal = Terminal::default();
        let (mut link, mut notices) = (terminal.clone(), terminal.clone());
        let delivery = Delivery {
            notice: Notice {
                review: true,
                work: true,
                ..demo_notice()
            },
            open: false,
            confirm,
            link: &mut link,
            notices: &mut notices,
        };
        let session = session(
            &gate,
            HOST_NAME,
            async { Ok(()) },
            async { true },
            || create(&repo, true, &kept),
            delivery,
            |_| async { panic!("no browser without --open") },
        );
        let (stop, stopped) = oneshot::channel();
        let served = lifecycle(&gate, stopped, stop, after(1000), session).await;
        let mut stdout = Vec::new();
        let ended = finish(&kept, served.map_err(String::from), &mut stdout);
        assert_eq!(ended, Ok(Ended::NoFeedback("interrupted")));
        assert!(stdout.is_empty());
        let text = terminal.text();
        let (before, link) = text.split_once(PUBLIC_ORIGIN).unwrap();
        assert!(before.contains(&format!("{WORKING}{SENDS}")), "{before}");
        assert_eq!(before.contains(CODE_NOTICE), confirm);
        assert!(link.starts_with("/#ticket=") && link.lines().count() == 1);
    }
}
