//! Offline tests. Nothing here creates a tunnel or opens a connection.
use super::*;
use hyper::HeaderMap;
use hyper::header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, HeaderName, ORIGIN};
use std::cell::RefCell;
use std::rc::Rc;
use tokio::time::sleep;

const HOST_NAME: &str = "synthetic-demo.trycloudflare.com";
const PUBLIC_ORIGIN: &str = "https://synthetic-demo.trycloudflare.com";
const REDEEM: &str = "/api/session/redeem";

/// A body that never sends anything.
struct Stalled;

impl AsyncRead for Stalled {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        _: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        Poll::Pending
    }
}

fn request(
    method: Method,
    uri: &str,
    headers: &[(HeaderName, &str)],
    body: &[u8],
) -> libcfd::Request {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        map.append(name.clone(), value.parse().unwrap());
    }
    libcfd::Request::new(
        method,
        uri.parse().unwrap(),
        map,
        libcfd::Body::from_bytes(body.to_vec()),
    )
}

fn get(path: &str) -> libcfd::Request {
    let uri = format!("{PUBLIC_ORIGIN}{path}");
    request(Method::GET, &uri, &[], b"")
}

fn redeem(authority: &str, origin: &str, body: &[u8]) -> libcfd::Request {
    let uri = format!("https://{authority}{REDEEM}");
    let proof = ticket_proof(body);
    let mut headers = vec![(ORIGIN, origin), (CONTENT_TYPE, "application/json")];
    headers.extend(proof.as_deref().map(|proof| (AUTHORIZATION, proof)));
    request(Method::POST, &uri, &headers, body)
}

/// The header with which the page proves the ticket that is in `body`.
fn ticket_proof(body: &[u8]) -> Option<String> {
    let body: serde_json::Value = serde_json::from_slice(body).ok()?;
    Some(format!("Ticket {}", body["ticket"].as_str()?))
}

fn open_gate() -> (Gate, String) {
    let (sessions, ticket) = create_demo(TimeLimits::default()).unwrap();
    let ticket_body = format!("{{\"ticket\":\"{}\"}}", ticket.to_hex());
    let gate = Gate::new();
    let (server, _) = public_server(sessions, &ticket, HOST_NAME);
    assert!(gate.server.set(server).is_ok());
    (gate, ticket_body)
}

async fn status(gate: &Gate, request: libcfd::Request) -> StatusCode {
    answer(gate, request).await.status
}

#[test]
fn only_one_plain_label_of_the_quick_tunnel_domain_is_a_host() {
    let longest = format!("{}.trycloudflare.com", "a".repeat(63));
    for host in [HOST_NAME, "a.trycloudflare.com", "a-1.trycloudflare.com"] {
        assert!(valid_host(host), "{host}");
    }
    assert!(valid_host(&longest));
    let too_long = format!("a{longest}");
    for host in [
        "",
        "trycloudflare.com",
        ".trycloudflare.com",
        "-a.trycloudflare.com",
        "a-.trycloudflare.com",
        "a.b.trycloudflare.com",
        "A.trycloudflare.com",
        "a.TryCloudflare.com",
        "a b.trycloudflare.com",
        " a.trycloudflare.com",
        "a.trycloudflare.com ",
        "a;b.trycloudflare.com",
        "a'b.trycloudflare.com",
        "a\"b.trycloudflare.com",
        "a_b.trycloudflare.com",
        "é.trycloudflare.com",
        "a\n.trycloudflare.com",
        "a.trycloudflare.com\r\n",
        "a\0.trycloudflare.com",
        "a\u{1b}[2J.trycloudflare.com",
        "a.trycloudflare.com.",
        "a.trycloudflare.com.example.org",
        "a.example.org",
        "a.eviltrycloudflare.com",
        "atrycloudflare.com",
        "a.trycloudflare.com:443",
        "https://a.trycloudflare.com",
        "a.trycloudflare.com/x",
        "user@a.trycloudflare.com",
        "example.org/.trycloudflare.com",
        "example.org#.trycloudflare.com",
        &too_long,
    ] {
        assert!(!valid_host(host), "{host:?}");
    }
}

#[tokio::test]
async fn edge_requests_get_one_host_and_a_plain_target() {
    let uri = format!("{PUBLIC_ORIGIN}/viewer");
    for (uri, headers) in [
        (uri.as_str(), vec![]),
        (uri.as_str(), vec![(HOST, HOST_NAME)]),
        ("/viewer", vec![(HOST, HOST_NAME)]),
    ] {
        let adapted = adapt(request(Method::GET, uri, &headers, b"")).unwrap();
        assert_eq!(adapted.uri().to_string(), "/viewer");
        assert_eq!(adapted.version(), Version::HTTP_11);
        assert_eq!(adapted.headers().get_all(HOST).iter().count(), 1);
        assert_eq!(adapted.headers()[HOST], HOST_NAME);
    }
    for (uri, headers) in [
        (uri.as_str(), vec![(HOST, "other.example.org")]),
        (
            uri.as_str(),
            vec![(HOST, "Synthetic-demo.trycloudflare.com")],
        ),
        (uri.as_str(), vec![(HOST, HOST_NAME), (HOST, HOST_NAME)]),
        ("/viewer", vec![(HOST, HOST_NAME), (HOST, HOST_NAME)]),
        ("/viewer", vec![]),
    ] {
        let result = adapt(request(Method::GET, uri, &headers, b""));
        assert_eq!(result.err(), Some(StatusCode::BAD_REQUEST), "{headers:?}");
    }
}

#[tokio::test]
async fn edge_headers_are_limited_in_number_and_size() {
    let name = HeaderName::from_static("x-a");
    let uri = format!("{PUBLIC_ORIGIN}/");
    let too_large = Some(StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE);
    for (count, expected) in [(64, None), (65, too_large)] {
        let headers = vec![(name.clone(), "1"); count];
        let result = adapt(request(Method::GET, &uri, &headers, b""));
        assert_eq!(result.err(), expected);
    }
    for (length, expected) in [(MAX_BYTES - 3, None), (MAX_BYTES - 2, too_large)] {
        let value = "a".repeat(length);
        let headers = [(name.clone(), value.as_str())];
        let result = adapt(request(Method::GET, &uri, &headers, b""));
        assert_eq!(result.err(), expected);
    }
}

#[tokio::test]
async fn a_body_is_passed_through_whole() {
    let sent = vec![b'x'; 10_000];
    let uri = format!("{PUBLIC_ORIGIN}{REDEEM}");
    let adapted = adapt(request(Method::POST, &uri, &[], &sent)).unwrap();
    assert!(!adapted.body().is_end_stream());
    let received = adapted.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(received, sent);
}

#[tokio::test]
async fn the_page_and_its_policy_use_the_public_origin() {
    let (gate, _) = open_gate();
    for path in ["/", "/viewer"] {
        let mut reply = answer(&gate, get(path)).await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.headers[CACHE_CONTROL], "no-store");
        let policy = reply.headers["content-security-policy"].to_str().unwrap();
        assert!(policy.contains(PUBLIC_ORIGIN));
        assert!(!policy.contains("http://") && !policy.contains("127.0.0.1"));
        let body = reply.body.collect().await.unwrap();
        assert!(!body.is_empty());
        assert_eq!(reply.headers[CONTENT_LENGTH], body.len().to_string());
    }
    let mut with_body = get("/");
    with_body.body = libcfd::Body::from_bytes(b"x".to_vec());
    assert_eq!(status(&gate, with_body).await, StatusCode::BAD_REQUEST);
    assert_eq!(status(&gate, get("/?a=1")).await, StatusCode::BAD_REQUEST);

    let mut head = get("/");
    head.method = Method::HEAD;
    let mut reply = answer(&gate, head).await;
    assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
    assert!(reply.body.collect().await.unwrap().is_empty());
}

#[tokio::test]
async fn only_the_public_authority_and_origin_redeem_and_only_once() {
    let (gate, ticket) = open_gate();
    let body = ticket.as_bytes();
    for (authority, origin) in [
        ("127.0.0.1:1234", "http://127.0.0.1:1234"),
        ("127.0.0.1:1234", PUBLIC_ORIGIN),
        ("localhost", PUBLIC_ORIGIN),
        (HOST_NAME, "http://synthetic-demo.trycloudflare.com"),
        (HOST_NAME, "http://127.0.0.1:1234"),
        (HOST_NAME, "https://other.trycloudflare.com"),
        (HOST_NAME, "null"),
        ("other.trycloudflare.com", PUBLIC_ORIGIN),
    ] {
        let refused = redeem(authority, origin, body);
        assert_eq!(status(&gate, refused).await, StatusCode::FORBIDDEN);
    }
    // Headers that a proxy adds give no authority.
    let mut forwarded = redeem("127.0.0.1:1234", PUBLIC_ORIGIN, body);
    forwarded
        .headers
        .insert("x-forwarded-host", HOST_NAME.parse().unwrap());
    assert_eq!(status(&gate, forwarded).await, StatusCode::FORBIDDEN);

    let too_large = vec![b'{'; MAX_BYTES + 1];
    let refused = redeem(HOST_NAME, PUBLIC_ORIGIN, &too_large);
    assert_eq!(status(&gate, refused).await, StatusCode::PAYLOAD_TOO_LARGE);

    let first = redeem(HOST_NAME, PUBLIC_ORIGIN, body);
    assert_eq!(status(&gate, first).await, StatusCode::OK);
    let second = redeem(HOST_NAME, PUBLIC_ORIGIN, body);
    assert_eq!(status(&gate, second).await, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn nothing_is_served_before_the_session_exists() {
    let gate = Gate::new();
    for path in ["/", "/viewer", "/host.js", "/missing"] {
        let reply = answer(&gate, get(path)).await;
        assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(reply.headers[CACHE_CONTROL], "no-store");
    }
}

/// Standard output and standard error in one place, to see their order.
#[derive(Clone, Default)]
struct Terminal(Rc<RefCell<Vec<u8>>>);

impl Terminal {
    fn text(&self) -> String {
        String::from_utf8(self.0.borrow().clone()).unwrap()
    }
}

impl Write for Terminal {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Run {
    result: Result<&'static str, &'static str>,
    stdout: String,
    notices: String,
    /// Access had already ended when the tunnel was told to stop.
    revoked_first: bool,
}

fn demo_notice() -> Notice {
    Notice {
        title: "Synthetic title".into(),
        work: false,
        more_ignored: false,
        review: false,
    }
}

fn demo_session() -> Result<(Backend, Credential), crate::session::Error> {
    create_demo(TimeLimits {
        ticket: Duration::from_millis(200),
        ..TimeLimits::default()
    })
}

/// Run the lifecycle with a stand-in for the connector.
async fn drive(
    gate: &Gate,
    ready: impl Future<Output = Result<(), &'static str>>,
    name: impl Future<Output = bool>,
    interrupt: impl Future<Output = Result<(), &'static str>>,
    open: bool,
) -> Run {
    drive_with(gate, ready, name, interrupt, (open, false)).await
}

/// The same with the choice of `--confirm`.
async fn drive_with(
    gate: &Gate,
    ready: impl Future<Output = Result<(), &'static str>>,
    name: impl Future<Output = bool>,
    interrupt: impl Future<Output = Result<(), &'static str>>,
    (open, confirm): (bool, bool),
) -> Run {
    let (stop, stopped) = oneshot::channel::<()>();
    let mut revoked_first = false;
    let tunnel = async {
        let _ = stopped.await;
        revoked_first = gate.is_closed()
            && gate
                .server
                .get()
                .is_none_or(|server| matches!(server.sessions.poll(), Ok(Some(_))));
    };
    let (mut stdout, mut notices) = (Terminal::default(), Terminal::default());
    let delivery = Delivery {
        notice: demo_notice(),
        open,
        confirm,
        link: &mut stdout,
        notices: &mut notices,
    };
    let opener = |_| async { Ok(()) };
    let session = session(gate, HOST_NAME, ready, name, demo_session, delivery, opener);
    let result = lifecycle(gate, tunnel, stop, interrupt, session).await;
    Run {
        result,
        stdout: stdout.text(),
        notices: notices.text(),
        revoked_first,
    }
}

async fn never() -> Result<(), &'static str> {
    std::future::pending().await
}

async fn after(milliseconds: u64) -> Result<(), &'static str> {
    sleep(Duration::from_millis(milliseconds)).await;
    Ok(())
}

const SHARING: &str = "You are sharing Synthetic title with whoever opens this link first.\n";
const WORKING: &str =
    "This includes your working copy, also new files that were never committed.\n";
const MORE_IGNORED: &str = "Git may ignore files that this comparison shows: Between does not follow includes in your Git configuration, or variables that replace it.\n";
const CARRIED: &str = "Cloudflare carries the connection and can technically read and change it.\n\
     What to know before you share: https://github.com/alejofernandez/between/blob/main/docs/SAFETY.md\n\
     Press Ctrl+C to stop sharing. What was already seen cannot be taken back.\n\
     Whoever opens the link first gets in. Use --confirm to ask for a code too.\n";
const IN_BROWSER: &str = "The link was opened in this browser and cannot be used again.\n";
const USED: &str = "The link was opened. Nobody else can use it.\n";

#[tokio::test(start_paused = true)]
async fn the_url_is_delivered_once_and_the_session_ends_the_tunnel() {
    let gate = Gate::new();
    let run = drive(&gate, after(0), async { true }, never(), false).await;
    assert_eq!(run.result, Ok("ticket expired"));
    assert!(run.stdout.starts_with(&format!("{PUBLIC_ORIGIN}/#ticket=")));
    assert_eq!(run.stdout.lines().count(), 1);
    assert_eq!(run.notices, format!("{SHARING}{CARRIED}"));
    assert!(run.revoked_first);

    let gate = Gate::new();
    let run = drive(&gate, after(0), async { true }, never(), true).await;
    assert!(run.stdout.is_empty());
    assert_eq!(run.notices, format!("{SHARING}{CARRIED}{IN_BROWSER}"));
}

#[tokio::test(start_paused = true)]
async fn the_notice_is_exact_and_comes_before_the_link() {
    for (work, more_ignored) in [(false, false), (true, false), (true, true)] {
        let gate = Gate::new();
        let terminal = Terminal::default();
        let (mut stdout, mut notices) = (terminal.clone(), terminal.clone());
        let delivery = Delivery {
            notice: Notice {
                work,
                more_ignored,
                ..demo_notice()
            },
            open: false,
            confirm: false,
            link: &mut stdout,
            notices: &mut notices,
        };
        let session = session(
            &gate,
            HOST_NAME,
            async { Ok(()) },
            async { true },
            demo_session,
            delivery,
            |_| async { panic!("no browser without --open") },
        );
        assert_eq!(session.await, Ok("ticket expired"));
        let working = if work { WORKING } else { "" };
        let more = if more_ignored { MORE_IGNORED } else { "" };
        let expected = format!("{SHARING}{working}{more}{CARRIED}{PUBLIC_ORIGIN}/#ticket=");
        let text = terminal.text();
        assert!(text.starts_with(&expected), "{text}");
        assert_eq!(text.lines().count(), expected.lines().count());
    }
}

#[tokio::test]
async fn untrusted_titles_cannot_change_the_terminal() {
    for (title, shown) in [
        ("a\u{1b}[2Jb", r"a\u{1b}[2Jb"),
        ("a\nb\rc\td\0", r"a\nb\rc\td\0"),
        ("a\u{202e}b", r"a\u{202e}b"),
        ("a\u{200b}b\u{200c}\u{200d}", r"a\u{200b}b\u{200c}\u{200d}"),
        ("a\u{85}b\u{9b}", r"a\u{85}b\u{9b}"),
        (
            "\u{2028}\u{2029}\u{2066}\u{feff}",
            r"\u{2028}\u{2029}\u{2066}\u{feff}",
        ),
        (
            "\u{a0}\u{3000}\u{ad}\u{e0041}",
            r"\u{a0}\u{3000}\u{ad}\u{e0041}",
        ),
        (
            "\u{115f}\u{1160}\u{2800}\u{3164}\u{ffa0}",
            r"\u{115f}\u{1160}\u{2800}\u{3164}\u{ffa0}",
        ),
        (r"a\u{1b}", r"a\\u{1b}"),
        (
            "it's \"é\": main → HEAD …\u{fffd}",
            "it's \"é\": main → HEAD …\u{fffd}",
        ),
    ] {
        assert_eq!(visible(title), shown);
        let mut output = Vec::new();
        let notice = Notice {
            title: title.into(),
            work: false,
            more_ignored: false,
            review: false,
        };
        notice.write(None, &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert_eq!(
            text,
            format!("You are sharing {shown} with whoever opens this link first.\n{CARRIED}")
        );
    }
}

const SLOW: &str = "The address of this link may need a minute before it works.\n";

/// A name that is never seen, with the real limit and no network.
fn unseen() -> impl Future<Output = bool> {
    name::wait(std::future::pending())
}

#[tokio::test(start_paused = true)]
async fn no_session_or_link_exists_while_the_name_is_checked() {
    let gate = Gate::new();
    let name = name::wait(sleep(Duration::from_secs(3)));
    let run = drive(&gate, after(0), name, after(3_900), false).await;
    assert!(run.stdout.is_empty() && run.notices.is_empty());
    assert!(gate.server.get().is_none() && run.revoked_first);

    let gate = Gate::new();
    let name = name::wait(sleep(Duration::from_secs(3)));
    let run = drive(&gate, after(0), name, after(4_100), false).await;
    assert_eq!(run.stdout.lines().count(), 1);
    assert_eq!(run.notices, format!("{SHARING}{CARRIED}"));

    // The check starts at the connection, not at the start.
    let gate = Gate::new();
    let run = drive(&gate, after(20_000), unseen(), after(44_900), false).await;
    assert!(run.stdout.is_empty() && gate.server.get().is_none());
}

#[tokio::test(start_paused = true)]
async fn an_unseen_name_adds_a_line_and_the_link_is_still_shown() {
    let gate = Gate::new();
    let run = drive(&gate, after(0), unseen(), after(25_100), false).await;
    assert_eq!(run.stdout.lines().count(), 1);
    assert_eq!(run.notices, format!("{SHARING}{CARRIED}{SLOW}"));

    // Before the link, and only then before the line of `--open`.
    let gate = Gate::new();
    let run = drive(&gate, after(0), unseen(), after(25_100), true).await;
    assert_eq!(run.notices, format!("{SHARING}{CARRIED}{SLOW}{IN_BROWSER}"));
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_or_the_end_of_the_tunnel_stops_the_name_check() {
    let start = Instant::now();
    let gate = Gate::new();
    let run = drive(&gate, after(0), unseen(), after(2_000), false).await;
    assert_eq!(run.result, Ok("interrupted"));
    assert_eq!(start.elapsed(), Duration::from_secs(2));
    assert!(run.stdout.is_empty() && run.notices.is_empty());
    assert!(gate.server.get().is_none() && run.revoked_first);

    let start = Instant::now();
    let (stop, _stopped) = oneshot::channel();
    let (mut stdout, mut notices) = (Terminal::default(), Terminal::default());
    let delivery = Delivery {
        notice: demo_notice(),
        open: false,
        confirm: false,
        link: &mut stdout,
        notices: &mut notices,
    };
    let session = session(
        &gate,
        HOST_NAME,
        after(0),
        unseen(),
        demo_session,
        delivery,
        |_| async { Ok(()) },
    );
    let ended = sleep(Duration::from_secs(2));
    let result = lifecycle(&gate, ended, stop, never(), session).await;
    assert_eq!(result, Err(FAILED));
    assert_eq!(start.elapsed(), Duration::from_secs(2));
    assert!(stdout.text().is_empty() && notices.text().is_empty());
    assert!(gate.server.get().is_none());
}

#[tokio::test(start_paused = true)]
async fn creating_the_tunnel_can_be_interrupted_and_has_a_deadline() {
    let pending = std::future::pending::<Result<(), ()>>;
    let start = Instant::now();
    let deadline = start + SETUP_TIMEOUT;
    let interrupt = pin!(after(100));
    assert_eq!(setup(interrupt, deadline, pending()).await, Ok(None));

    let interrupt = pin!(never());
    let result = setup(interrupt, deadline, pending()).await;
    assert_eq!(result, Err(FAILED));
    assert_eq!(start.elapsed(), Duration::from_secs(30));

    let interrupt = pin!(never());
    let refused = async { Err::<(), _>("text from the network") };
    assert_eq!(setup(interrupt, deadline, refused).await, Err(FAILED));
    let interrupt = pin!(never());
    let created = async { Ok::<_, ()>(1) };
    let deadline = Instant::now() + SETUP_TIMEOUT;
    assert_eq!(setup(interrupt, deadline, created).await, Ok(Some(1)));
}

#[tokio::test(start_paused = true)]
async fn no_session_exists_without_a_connection_or_after_an_early_interrupt() {
    let gate = Gate::new();
    let run = drive(&gate, async { Err(FAILED) }, async { true }, never(), false).await;
    assert_eq!(run.result, Err(FAILED));
    assert!(run.stdout.is_empty() && run.notices.is_empty() && run.revoked_first);
    assert!(gate.server.get().is_none());

    let gate = Gate::new();
    let run = drive(&gate, never(), async { true }, async { Ok(()) }, false).await;
    assert_eq!(run.result, Ok("interrupted"));
    assert!(run.stdout.is_empty() && run.revoked_first);
    assert!(gate.server.get().is_none());
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_revokes_before_the_tunnel_stops() {
    let gate = Gate::new();
    let run = drive(&gate, after(0), async { true }, after(20), false).await;
    assert_eq!(run.result, Ok("interrupted"));
    assert!(gate.server.get().is_some() && run.revoked_first);
}

#[tokio::test]
async fn a_tunnel_that_returns_revokes_the_session_with_a_fixed_error() {
    let gate = Gate::new();
    let (stop, _stopped) = oneshot::channel();
    let (sessions, ticket) = create_demo(TimeLimits::default()).unwrap();
    let (server, _) = public_server(sessions, &ticket, HOST_NAME);
    assert!(gate.server.set(server).is_ok());
    let session = std::future::pending();
    let result = lifecycle(&gate, async {}, stop, never(), session).await;
    assert_eq!(result, Err(FAILED));
    let server = gate.server.get().unwrap();
    assert!(matches!(server.sessions.poll(), Ok(Some(_))));
    assert_eq!(
        status(&gate, get("/")).await,
        StatusCode::SERVICE_UNAVAILABLE
    );
}

#[tokio::test(start_paused = true)]
async fn the_terminal_says_once_that_the_link_was_used() {
    let gate = Gate::new();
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
        link: &mut stdout,
        notices: &mut notices,
    };
    let session = session(
        &gate,
        HOST_NAME,
        async { Ok(()) },
        async { true },
        create,
        delivery,
        |_| async { Ok(()) },
    );
    let visitor = async {
        sleep(Duration::from_secs(6)).await;
        let wrong = format!("{{\"ticket\":\"{}\"}}", "0".repeat(64));
        let refused = redeem(HOST_NAME, PUBLIC_ORIGIN, wrong.as_bytes());
        assert_eq!(status(&gate, refused).await, StatusCode::FORBIDDEN);
        sleep(Duration::from_secs(1)).await;
        assert!(!terminal.text().contains(USED), "said for a wrong ticket");

        let body = format!("{{\"ticket\":\"{}\"}}", issued.borrow());
        let first = redeem(HOST_NAME, PUBLIC_ORIGIN, body.as_bytes());
        let reply = answer(&gate, first).await;
        assert_eq!(reply.status, StatusCode::OK);
        sleep(Duration::from_secs(1)).await;
        assert_eq!(terminal.text(), format!("{SHARING}{CARRIED}{USED}"));
        let second = redeem(HOST_NAME, PUBLIC_ORIGIN, body.as_bytes());
        assert_eq!(status(&gate, second).await, StatusCode::FORBIDDEN);
        sleep(Duration::from_secs(1)).await;
        assert_eq!(terminal.text(), format!("{SHARING}{CARRIED}{USED}"));
    };
    tokio::select! {
        ended = session => panic!("the session ended: {ended:?}"),
        () = visitor => {}
    }
}

/// A repository session through the adapter, made as `--public` makes it.
#[cfg(unix)]
mod repository {
    use super::*;
    use crate::repository::session_fixtures::{Repo, commit, index, write_ref};
    use crate::transport::repository::capture;
    use crate::transport::{Mode, RepositoryOptions, UserEnvironment};
    use gix_object::Kind;
    use serde_json::{Value, json};

    /// Six hundred lines that are committed and staged, and one more in the file.
    fn fixture() -> (Repo, String) {
        let repo = Repo::new();
        let lines: String = (1..=600).map(|n| format!("line {n}\n")).collect();
        let blob = repo.write_object(Kind::Blob, lines.as_bytes());
        let mut tree = b"100644 file\0".to_vec();
        tree.extend_from_slice(blob.as_slice());
        let tree = repo.write_object(Kind::Tree, &tree);
        let head = commit(&repo, tree, &[], "fixture", 1);
        write_ref(&repo, "HEAD", head.to_string().as_bytes());
        let entries = [(0o100644, blob, b"file".as_slice(), 0, None)];
        std::fs::write(repo.git.join("index"), index(2, &entries, b"")).unwrap();
        let work = lines.clone() + "more\n";
        std::fs::write(repo.git.parent().unwrap().join("file"), work).unwrap();
        (repo, lines)
    }

    fn options(repo: &Repo, base: &str, target: &str) -> RepositoryOptions {
        RepositoryOptions {
            base: base.into(),
            target: target.into(),
            repo: repo.git.parent().unwrap().to_owned(),
            mode: Some(Mode::Direct),
            git_dir: None,
            common_dir: None,
        }
    }

    async fn call(
        gate: &Gate,
        authority: &str,
        origin: &str,
        path: &str,
        token: Option<&str>,
        body: &str,
    ) -> (StatusCode, Value) {
        let bearer = match token {
            Some(token) => Some(format!("Bearer {token}")),
            None => ticket_proof(body.as_bytes()),
        };
        let mut headers = vec![(ORIGIN, origin), (CONTENT_TYPE, "application/json")];
        if let Some(bearer) = &bearer {
            headers.push((AUTHORIZATION, bearer));
        }
        let uri = format!("https://{authority}{path}");
        let sent = request(Method::POST, &uri, &headers, body.as_bytes());
        let mut reply = answer(gate, sent).await;
        let bytes = reply.body.collect().await.unwrap();
        (reply.status, serde_json::from_slice(&bytes).unwrap())
    }

    // SR-10 to SR-14, SR-40: a shared session reads, and never captures again.
    #[tokio::test]
    async fn a_shared_repository_session_reads_but_never_refreshes() {
        for (base, target, work) in [
            ("INDEX", "WORK", true),
            ("HEAD", "WORK", true),
            ("WORK", "HEAD", true),
            ("HEAD", "INDEX", false),
            ("HEAD", "HEAD", false),
        ] {
            let (repo, lines) = fixture();
            // No test may read the real configuration of Git.
            let nobody = UserEnvironment::default();
            let options = options(&repo, base, target);
            let Ok(captured) = capture(&options, &nobody, &AtomicBool::new(false)) else {
                panic!("not captured: {base} {target}")
            };
            let notice = captured.notice(false);
            assert_eq!(notice.work, work, "{base} {target}");
            assert!(notice.title.contains('→'));
            let (sessions, ticket) = captured.shared_session(TimeLimits::default()).unwrap();
            let gate = Gate::new();
            let (server, _) = public_server(sessions, &ticket, HOST_NAME);
            assert!(gate.server.set(server).is_ok());
            let used = || gate.server.get().unwrap().sessions.redeemed();
            assert_eq!(used(), Ok(false));
            let ticket = json!({"ticket": ticket.to_hex()}).to_string();

            let public = |path, token, body: String| {
                let gate = &gate;
                async move { call(gate, HOST_NAME, PUBLIC_ORIGIN, path, token, &body).await }
            };
            let (status, redeemed) = public(REDEEM, None, ticket.clone()).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(used(), Ok(true));
            let token = redeemed["token"].as_str().unwrap();
            let rpc = |body: Value| public("/api/rpc", Some(token), body.to_string());

            let summary = json!({"v":11,"id":1,"op":"session:read","resource":null});
            let (status, session) = rpc(summary).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(
                session["result"]["scopes"],
                json!(["session:read", "diff:read", "context:read"])
            );
            let id = session["result"]["comparison"].as_str().unwrap();
            let list =
                json!({"v":11,"id":2,"op":"diff:manifest","resource":id,"generation":1,"after":0});
            let (status, manifest) = rpc(list.clone()).await;
            assert_eq!(status, StatusCode::OK);
            let changed = base == "WORK" || target == "WORK";
            assert_eq!(manifest["result"]["total"], u64::from(changed));
            if changed {
                let detail = json!({"v":11,"id":3,"op":"diff:detail","resource":id,"generation":1,"fileId":"f1","open":false,"after":0});
                let (status, detail) = rpc(detail).await;
                assert_eq!(status, StatusCode::OK);
                assert_eq!(detail["result"]["detail"]["kind"], "text");
                let context = json!({"v":11,"id":4,"op":"context:read","resource":id,"generation":1,"fileId":"f1","open":false,"start":10,"count":2,"edge":"end"});
                // Line 10 has the same number on both sides.
                let (status, context) = rpc(context).await;
                assert_eq!(status, StatusCode::OK);
                assert_eq!(context["result"]["context"]["rows"][0]["text"], "line 10");
            }

            // SR-44: without `--review` there is no way to send feedback.
            let feedback =
                json!({"v":11,"resource":id,"generation":1,"comments":[],"general":null});
            let (status, _) = public("/api/review", Some(token), feedback.to_string()).await;
            assert_eq!(status, StatusCode::FORBIDDEN);

            // Later changes are not read, and a refresh cannot ask for them.
            std::fs::write(repo.git.parent().unwrap().join("file"), &lines).unwrap();
            std::fs::write(repo.git.parent().unwrap().join("later"), "new\n").unwrap();
            let refresh = json!({"v":11,"id":5,"op":"diff:refresh","resource":id,"generation":1});
            let (status, refused) = rpc(refresh).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{base} {target}");
            assert_eq!(refused, json!({"error":"request rejected"}));
            assert_eq!(rpc(list.clone()).await, (StatusCode::OK, manifest));

            let (status, _) = public(REDEEM, None, ticket.clone()).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
            for (authority, origin) in [
                ("127.0.0.1:1234", "http://127.0.0.1:1234"),
                ("127.0.0.1:1234", PUBLIC_ORIGIN),
                (HOST_NAME, "http://127.0.0.1:1234"),
            ] {
                let body = list.to_string();
                let (status, _) =
                    call(&gate, authority, origin, "/api/rpc", Some(token), &body).await;
                assert_eq!(status, StatusCode::FORBIDDEN);
            }
        }
    }
}

#[path = "tunnel_tests/browser.rs"]
mod browser;
#[path = "tunnel_tests/confirming.rs"]
mod confirming;
#[path = "tunnel_tests/continuing.rs"]
mod continuing;
#[path = "tunnel_tests/places.rs"]
mod places;
#[cfg(unix)]
#[path = "tunnel_tests/reviewing.rs"]
mod reviewing;
