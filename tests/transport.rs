//! Tests only the child processes and synthetic data created by this suite.
#[cfg(target_os = "macos")]
mod repository;

use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Barrier, Mutex};
use std::time::{Duration, Instant};

// On macOS, Rust 1.85 creates a pipe and sets close-on-exec on its
// descriptors in separate calls. Serialize child creation in this test process
// so one synthetic child cannot inherit another child's temporary pipe writer.
static CHILD_CREATION: Mutex<()> = Mutex::new(());
const OUTPUT_TIMEOUT: Duration = Duration::from_secs(3);

fn spawn_child(command: &mut Command) -> io::Result<Child> {
    let _guard = CHILD_CREATION.lock().expect("child creation lock");
    command.spawn()
}

enum StdoutEvent {
    Line(String),
    Eof,
    ReadError(ErrorKind),
}

struct Demo {
    child: Child,
    output: Receiver<StdoutEvent>,
    diagnostics: Receiver<Result<String, ErrorKind>>,
    authority: String,
    ticket: String,
}

impl Demo {
    fn start(options: &[&str]) -> Self {
        Self::launch(
            Command::new(env!("CARGO_BIN_EXE_between"))
                .arg("--demo")
                .args(options),
        )
    }

    fn launch(command: &mut Command) -> Self {
        let mut child = spawn_child(command.stdout(Stdio::piped()).stderr(Stdio::piped()))
            .expect("start local process");
        let stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let (output_sender, output) = mpsc::channel();
        let (diagnostics_sender, diagnostics) = mpsc::channel();
        let mut demo = Self {
            child,
            output,
            diagnostics,
            authority: String::new(),
            ticket: String::new(),
        };
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(line) => {
                        if output_sender.send(StdoutEvent::Line(line)).is_err() {
                            return;
                        }
                    }
                    Err(error) => {
                        let _ = output_sender.send(StdoutEvent::ReadError(error.kind()));
                        return;
                    }
                }
            }
            let _ = output_sender.send(StdoutEvent::Eof);
        });
        std::thread::spawn(move || {
            let mut text = String::new();
            let result = stderr
                .read_to_string(&mut text)
                .map(|_| text)
                .map_err(|error| error.kind());
            let _ = diagnostics_sender.send(result);
        });
        let url = match demo.output.recv_timeout(OUTPUT_TIMEOUT) {
            Ok(StdoutEvent::Line(url)) => url,
            Ok(StdoutEvent::Eof) => panic!("demo stdout closed before launch URL"),
            Ok(StdoutEvent::ReadError(kind)) => panic!("demo stdout read error: {kind:?}"),
            Err(error) => panic!("demo launch output unavailable: {error}"),
        };
        let remainder = url
            .strip_prefix("http://127.0.0.1:")
            .expect("IPv4 loopback URL");
        let (port, ticket) = remainder.split_once("/#ticket=").expect("fragment ticket");
        let port = port.parse::<u16>().expect("numerical loopback port");
        assert!(port > 0);
        assert!(is_credential(ticket));
        demo.authority = format!("127.0.0.1:{port}");
        demo.ticket = ticket.to_owned();
        demo
    }

    fn roundtrip(&self, method: &str, path: &str, headers: &str, body: &str) -> String {
        self.raw_roundtrip(&format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n{headers}Content-Length: {}\r\n\r\n{body}", body.len()))
    }

    fn connect(&self) -> TcpStream {
        let address = self
            .authority
            .parse()
            .expect("numerical loopback authority");
        let stream =
            TcpStream::connect_timeout(&address, Duration::from_secs(2)).expect("connect to demo");
        stream
            .set_read_timeout(Some(Duration::from_secs(6)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream
    }

    fn raw_roundtrip(&self, request: &str) -> String {
        let mut stream = self.connect();
        stream
            .write_all(request.as_bytes())
            .expect("send local request");
        let mut reply = String::new();
        stream.read_to_string(&mut reply).expect("read response");
        reply
    }

    // The parser can reject before reading an entire oversized request. TCP
    // may reset such a connection because unread bytes remain in its buffer.
    // Still require the expected status whenever it survives that reset.
    fn assert_early_rejection(&self, request: &str, expected: u16) {
        let mut stream = self.connect();
        if let Err(error) = stream.write_all(request.as_bytes()) {
            assert!(
                matches!(
                    error.kind(),
                    ErrorKind::ConnectionReset | ErrorKind::BrokenPipe
                ),
                "unexpected send failure"
            );
        }
        let mut reply = String::new();
        let reset = match stream.read_to_string(&mut reply) {
            Ok(_) => false,
            Err(error) if error.kind() == ErrorKind::ConnectionReset => true,
            Err(error) => panic!("unexpected receive failure: {error}"),
        };
        let expected_status = format!("HTTP/1.1 {expected} ");
        if reset && reply.len() < expected_status.len() {
            assert!(
                expected_status.starts_with(&reply),
                "partial response must agree with rejection status"
            );
            return;
        }
        assert!(
            reply.starts_with(&expected_status),
            "expected HTTP {expected} rejection"
        );
        if expected == 413 && reply.contains("\r\n\r\n") {
            status(&reply, expected);
        }
    }

    fn headers(&self) -> String {
        format!(
            "Host: {}\r\nOrigin: http://{}\r\nContent-Type: application/json\r\n",
            self.authority, self.authority
        )
    }

    fn redeem(&self) -> String {
        let reply = self.roundtrip(
            "POST",
            "/api/session/redeem",
            &self.headers(),
            &format!(r#"{{"ticket":"{}"}}"#, self.ticket),
        );
        redemption_token(&reply)
    }

    fn exit(&mut self, reason: &str, token: Option<&str>) {
        self.exit_within(reason, token, Duration::from_secs(4));
    }

    fn exit_within(&mut self, reason: &str, token: Option<&str>, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(result) = self.child.try_wait().unwrap() {
                assert!(result.success(), "controlled termination");
                break;
            }
            assert!(Instant::now() < deadline, "demo did not stop");
            std::thread::sleep(Duration::from_millis(20));
        }
        match self.output.recv_timeout(OUTPUT_TIMEOUT) {
            Ok(StdoutEvent::Eof) => (),
            Ok(StdoutEvent::Line(_)) => panic!("unexpected extra stdout ({reason})"),
            Ok(StdoutEvent::ReadError(kind)) => panic!("stdout read error ({reason}): {kind:?}"),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!("stdout reader disconnected without EOF ({reason})")
            }
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("stdout EOF timed out ({reason})"),
        }
        let diagnostics = match self.diagnostics.recv_timeout(OUTPUT_TIMEOUT) {
            Ok(Ok(text)) => text,
            Ok(Err(kind)) => panic!("stderr read error ({reason}): {kind:?}"),
            Err(error) => panic!("stderr capture unavailable ({reason}): {error}"),
        };
        assert!(diagnostics.contains(reason), "termination cause missing");
        assert!(!diagnostics.contains(&self.ticket));
        if let Some(token) = token {
            assert!(!diagnostics.contains(token), "session token in diagnostics");
        }
        let address = self.authority.parse().unwrap();
        let failure = TcpStream::connect_timeout(&address, Duration::from_millis(500))
            .expect_err("terminated listener must be closed");
        assert_eq!(failure.kind(), ErrorKind::ConnectionRefused);
    }
}

fn redemption_token(reply: &str) -> String {
    status(reply, 200);
    let token = reply
        .split_once("\r\n\r\n")
        .unwrap()
        .1
        .strip_prefix(r#"{"token":""#)
        .and_then(|body| body.strip_suffix(r#""}"#))
        .expect("redemption response has token");
    assert!(is_credential(token));
    token.to_owned()
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn is_credential(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn status(reply: &str, expected: u16) {
    assert!(
        reply.starts_with(&format!("HTTP/1.1 {expected} ")),
        "unexpected HTTP status; expected {expected}"
    );
    let headers = reply.split_once("\r\n\r\n").unwrap().0.to_ascii_lowercase();
    for header in [
        "cache-control: no-store",
        "referrer-policy: no-referrer",
        "x-content-type-options: nosniff",
        "x-dns-prefetch-control: off",
    ] {
        assert!(headers.contains(header), "missing response header");
    }
    for header in ["access-control-allow-origin:", "set-cookie:", "location:"] {
        assert!(!headers.contains(header), "unexpected response header");
    }
}

// SR-15–SR-24: route-specific policies and exact static exposure.
#[test]
fn static_viewer_routes_and_policies() {
    let demo = Demo::start(&[]);
    let headers = demo.headers();
    let host = demo.roundtrip("GET", "/", &headers, "");
    status(&host, 200);
    assert!(host.contains("<script src=\"/host.js\" defer></script>"));
    assert!(host.contains("frame-ancestors 'none'"));
    assert!(host.contains(&format!("script-src http://{}/host.js", demo.authority)));
    assert!(host.contains(&format!("frame-src http://{}/viewer", demo.authority)));
    assert!(host.contains(&format!(
        "connect-src http://{0}/api/session/redeem http://{0}/api/rpc;",
        demo.authority
    )));
    let viewer = demo.roundtrip("GET", "/viewer", &headers, "");
    status(&viewer, 200);
    assert!(viewer.contains("<script src=\"/viewer.js\" defer></script>"));
    assert!(viewer.contains("<link rel=\"stylesheet\" href=\"/style.css\">"));
    assert!(viewer.contains(&format!("style-src http://{}/style.css", demo.authority)));
    assert!(host.contains(&format!("style-src http://{}/style.css", demo.authority)));
    let css = demo.roundtrip("GET", "/style.css", &headers, "");
    status(&css, 200);
    assert!(
        css.to_ascii_lowercase()
            .contains("content-type: text/css; charset=utf-8")
    );
    status(&demo.roundtrip("POST", "/style.css", &headers, ""), 405);
    status(
        &demo.roundtrip("GET", "/style.css?unexpected", &headers, ""),
        400,
    );
    assert!(viewer.contains(&format!("script-src http://{}/viewer.js", demo.authority)));
    assert!(viewer.contains(&format!("frame-ancestors http://{}", demo.authority)));
    assert!(!viewer.contains("connect-src"));
    // Isolates the viewer even when it is opened directly. The host needs its origin.
    assert!(viewer.contains("; sandbox allow-scripts\r\n"));
    assert!(!host.contains("sandbox"));
    for page in [host, viewer] {
        let (response_headers, _) = page.split_once("\r\n\r\n").unwrap();
        assert!(
            response_headers
                .to_ascii_lowercase()
                .contains("content-type: text/html; charset=utf-8")
        );
        for required in [
            "default-src 'none'",
            "base-uri 'none'",
            "form-action 'none'",
            "object-src 'none'",
            "require-trusted-types-for 'script'",
            "trusted-types 'none'",
        ] {
            assert!(response_headers.contains(required));
        }
        assert!(!response_headers.contains("unsafe-inline"));
        assert!(!response_headers.contains("unsafe-eval"));
        assert!(!page.contains(&demo.ticket));
    }
    for path in ["/host.js", "/viewer.js"] {
        let script = demo.roundtrip("GET", path, &headers, "");
        status(&script, 200);
        assert!(
            script
                .to_ascii_lowercase()
                .contains("content-type: text/javascript; charset=utf-8")
        );
        assert!(!script.contains(&demo.ticket));
        status(&demo.roundtrip("POST", path, &headers, ""), 405);
        status(
            &demo.roundtrip("GET", &format!("{path}?unexpected"), &headers, ""),
            400,
        );
    }
    status(&demo.roundtrip("POST", "/viewer", &headers, ""), 405);
    status(
        &demo.roundtrip("GET", "/viewer?unexpected", &headers, ""),
        400,
    );
    status(&demo.roundtrip("GET", "/assets/host.js", &headers, ""), 404);
}

#[test]
fn synthetic_session_and_rpc() {
    let demo = Demo::start(&[]);
    let page = demo.roundtrip("GET", "/", &demo.headers(), "");
    status(&page, 200);
    assert!(page.contains("frame-ancestors 'none'"));
    assert!(!page.contains(&demo.ticket));
    let token = demo.redeem();
    let headers = format!("{}Authorization: Bearer {token}\r\n", demo.headers());
    let reply = demo.roundtrip(
        "POST",
        "/api/rpc",
        &headers,
        r#"{"v":11,"id":1,"op":"diff:manifest","resource":"demo-a","generation":1,"after":0}"#,
    );
    status(&reply, 200);
    assert!(reply.contains("Synthetic comparison A"));
    let (_, body) = reply.split_once("\r\n\r\n").unwrap();
    let response: serde_json::Value = serde_json::from_str(body).unwrap();
    let result = &response["result"];
    assert_eq!(result["generation"], 1);
    assert!(
        result["files"]
            .as_array()
            .is_some_and(|files| files.len() >= 8)
    );
    assert!(!reply.contains(&token));
    let files = result["files"].as_array().unwrap();
    assert!(files.iter().all(|file| file.get("detail").is_none()));
    let greeting_path = "7372632f6772656574696e672e7473";
    let greeting = files
        .iter()
        .find(|file| file["newPath"] == greeting_path)
        .unwrap();
    let request = serde_json::json!({"v":11,"id":2,"op":"diff:detail","resource":"demo-a","generation":1,"fileId":greeting["id"],"open":false,"after":0});
    let detail = demo.roundtrip("POST", "/api/rpc", &headers, &request.to_string());
    status(&detail, 200);
    let (_, body) = detail.split_once("\r\n\r\n").unwrap();
    let detail: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(detail["result"]["fileId"], greeting["id"]);
    assert_eq!(detail["result"]["detail"]["kind"], "text");
    assert_eq!(
        detail["result"]["detail"]["hunks"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let metadata = demo.roundtrip(
        "POST",
        "/api/rpc",
        &headers,
        r#"{"v":11,"id":2,"op":"session:read","resource":null}"#,
    );
    status(&metadata, 200);
    assert!(metadata.contains("session:read") && metadata.contains("demo-a"));
    let replay = demo.roundtrip(
        "POST",
        "/api/session/redeem",
        &demo.headers(),
        &format!(r#"{{"ticket":"{}"}}"#, demo.ticket),
    );
    status(&replay, 403);
    assert!(!replay.contains(&demo.ticket) && !replay.contains(&token));
}

#[test]
fn lifecycle_reports_cause() {
    let mut pending = Demo::start(&["--ticket-ttl", "1s"]);
    pending.exit("ticket expired", None);
    let mut idle = Demo::start(&["--idle-timeout", "1s"]);
    let token = idle.redeem();
    idle.exit("idle timeout", Some(&token));
    let mut expired = Demo::start(&["--session-ttl", "1s"]);
    let token = expired.redeem();
    expired.exit("absolute lifetime", Some(&token));
}

// SR-05, SR-10, SR-14, SR-36: authority, credentials and strict JSON are required.
#[test]
fn rejects_invalid_request_headers_and_envelopes() {
    let demo = Demo::start(&[]);
    let headers = demo.headers();
    let ticket_body = format!(r#"{{"ticket":"{}"}}"#, demo.ticket);
    for (headers, expected) in [
        ("Content-Type: application/json\r\n".to_owned(), 403),
        (format!("{headers}Host: {}\r\n", demo.authority), 403),
        (
            format!(
                "Host: localhost\r\nOrigin: http://{}\r\nContent-Type: application/json\r\nX-Forwarded-Host: {}\r\n",
                demo.authority, demo.authority
            ),
            403,
        ),
        (
            format!(
                "Host: {}\r\nContent-Type: application/json\r\n",
                demo.authority
            ),
            403,
        ),
        (
            format!(
                "Host: {}\r\nContent-Type: application/json\r\nOrigin: null\r\n",
                demo.authority
            ),
            403,
        ),
        (
            format!("{headers}Origin: http://{}\r\n", demo.authority),
            403,
        ),
        (format!("{headers}Content-Type: application/json\r\n"), 400),
    ] {
        let reply = demo.roundtrip("POST", "/api/session/redeem", &headers, &ticket_body);
        status(&reply, expected);
        assert!(!reply.contains(&demo.ticket));
    }
    for (body, expected) in [
        ("{".to_owned(), 400),
        (
            format!(r#"{{"ticket":"{}","extra":true}}"#, demo.ticket),
            400,
        ),
        (
            format!(
                r#"{{"ticket":"{}","ticket":"{}"}}"#,
                demo.ticket, demo.ticket
            ),
            400,
        ),
        (r#"["invalid-ticket"]"#.to_owned(), 400),
        (r#"{"ticket":"invalid-ticket"}"#.to_owned(), 403),
    ] {
        let reply = demo.roundtrip("POST", "/api/session/redeem", &headers, &body);
        status(&reply, expected);
        assert!(!reply.contains(&demo.ticket) && !reply.contains("invalid-ticket"));
    }
    let token = demo.redeem();
    let authorized = format!("{headers}Authorization: Bearer {token}\r\n");
    let valid = r#"{"v":11,"id":1,"op":"session:read","resource":null}"#;
    for headers in [
        headers.clone(),
        format!("{headers}Authorization: Bearer invalid-token\r\n"),
        format!("{authorized}Authorization: Bearer {token}\r\n"),
    ] {
        status(&demo.roundtrip("POST", "/api/rpc", &headers, valid), 403);
    }
    for (body, expected) in [
        (r#"{"v":11,"id":1,"op":"session:read"}"#, 400),
        (r#"{"v":9,"id":1,"op":"session:read","resource":null}"#, 400),
        (
            r#"{"v":11,"id":0,"op":"session:read","resource":null}"#,
            400,
        ),
        (
            r#"{"v":11,"id":9007199254740992,"op":"session:read","resource":null}"#,
            400,
        ),
        (
            r#"{"v":11,"id":1,"id":2,"op":"session:read","resource":null}"#,
            400,
        ),
        (
            r#"{"v":11,"id":1,"op":"session:read","resource":null,"resource":null}"#,
            400,
        ),
        (
            r#"{"v":11,"id":1,"op":"diff:manifest","resource":"demo-a","generation":2,"after":0}"#,
            403,
        ),
        (
            r#"{"v":11,"id":1,"op":"diff:detail","resource":"demo-a","generation":1,"fileId":"f2000","open":false,"after":0}"#,
            403,
        ),
        (
            r#"{"v":11,"id":1,"op":"diff:detail","resource":"demo-a","generation":1,"fileId":"f01","open":false,"after":0}"#,
            400,
        ),
        (
            r#"{"v":11,"id":1,"op":"diff:detail","resource":"demo-a","generation":1,"fileId":"f1","after":0}"#,
            400,
        ),
        (
            r#"{"v":11,"id":1,"op":"diff:detail","resource":"demo-a","generation":1,"fileId":"f1","open":false}"#,
            400,
        ),
        (
            r#"{"v":11,"id":1,"op":"diff:detail","resource":"demo-a","generation":1,"fileId":"f1","open":false,"after":-1}"#,
            400,
        ),
        (
            r#"{"v":11,"id":1,"op":"diff:detail","resource":"demo-a","generation":1,"fileId":"f1","open":false,"after":262144}"#,
            400,
        ),
        (
            r#"{"v":11,"id":1,"op":"diff:detail","resource":"demo-a","generation":1,"fileId":"f1","open":false,"after":262143}"#,
            403,
        ),
        (
            r#"{"v":11,"id":1,"op":"diff:detail","resource":"demo-a","generation":1,"fileId":"f1","open":1,"after":0}"#,
            400,
        ),
        (
            r#"{"v":11,"id":1,"op":"diff:detail","resource":"demo-a","generation":1,"fileId":"f1","open":"true","after":0}"#,
            400,
        ),
        (
            r#"{"v":11,"id":1,"op":"diff:detail","resource":"demo-a","generation":1,"fileId":"f1","open":true,"after":0}"#,
            403,
        ),
        (r#"{"v":11,"id":-1,"op":"session:read"}"#, 400),
        (r#"{"v":11,"id":1,"op":"session:read","extra":true}"#, 400),
        (r#"{"v":11,"id":1,"op":"session:read","resource":1}"#, 400),
        (r#"[1,1,"session:read",null]"#, 400),
        (
            r#"{"v":11,"id":1,"op":"diff:manifest","resource":"demo-b","generation":1,"after":0}"#,
            403,
        ),
        (r#"{"v":11,"id":1,"op":"diff:manifest"}"#, 400),
        // US-033: synthetic data has no refresh, whatever the request says.
        (
            r#"{"v":11,"id":1,"op":"diff:refresh","resource":"demo-a","generation":1}"#,
            403,
        ),
        (
            r#"{"v":11,"id":1,"op":"diff:refresh","resource":"demo-a","generation":0}"#,
            400,
        ),
        (
            r#"{"v":11,"id":1,"op":"diff:refresh","resource":"demo-a","generation":1,"after":0}"#,
            400,
        ),
        (
            r#"{"v":11,"id":1,"op":"session:read","resource":"demo-a"}"#,
            400,
        ),
        (r#"{"v":11,"id":1,"op":"unknown"}"#, 400),
    ] {
        let reply = demo.roundtrip("POST", "/api/rpc", &authorized, body);
        status(&reply, expected);
        assert!(!reply.contains(&token) && !reply.contains(&demo.ticket));
    }
    status(&demo.roundtrip("POST", "/api/rpc", &authorized, valid), 200);
    status(&demo.roundtrip("GET", "/other", &headers, ""), 404);
    status(&demo.roundtrip("GET", "/api/rpc", &headers, ""), 405);
    status(&demo.roundtrip("GET", "/?unexpected", &headers, ""), 400);
    status(
        &demo.roundtrip("GET", &format!("http://{}/", demo.authority), &headers, ""),
        400,
    );
}

// SR-31, SR-32: exercise the request budgets on this test's demo only.
#[test]
fn request_budgets_are_enforced() {
    const LIMIT: usize = 16 * 1024;
    let demo = Demo::start(&[]);
    let headers = demo.headers();
    let mut body = format!(r#"{{"ticket":"{}"}}"#, demo.ticket);
    body.push_str(&" ".repeat(LIMIT + 1 - body.len()));

    // Declared size alone is enough for early rejection. No bytes can be left
    // unread in the TCP receive buffer, so require a complete 413 response.
    let reply = demo.raw_roundtrip(&format!("POST /api/session/redeem HTTP/1.1\r\nConnection: close\r\n{headers}Content-Length: {}\r\n\r\n", body.len()));
    status(&reply, 413);

    // Send the whole oversized chunk's data, but no trailing framing. The
    // streaming budget must reject as soon as the extra body byte arrives.
    let reply = demo.raw_roundtrip(&format!("POST /api/session/redeem HTTP/1.1\r\nConnection: close\r\n{headers}Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}", body.len()));
    status(&reply, 413);

    let prefix = format!("GET / HTTP/1.1\r\nConnection: close\r\n{headers}X-Size: ");
    // A complete header section of exactly LIMIT bytes is accepted.
    let reply = demo.raw_roundtrip(&format!(
        "{prefix}{}\r\n\r\n",
        "a".repeat(LIMIT - prefix.len() - 4)
    ));
    status(&reply, 200);
    // An incomplete section at that same byte count cannot fit the required
    // terminator. All bytes sent are within the parser buffer; expect 431.
    let reply = demo.raw_roundtrip(&format!("{prefix}{}", "a".repeat(LIMIT - prefix.len())));
    assert!(reply.starts_with("HTTP/1.1 431 "), "header bytes rejected");

    let reply = demo.roundtrip(
        "GET",
        "/",
        &format!("{headers}{}", "X-Extra: a\r\n".repeat(32)),
        "",
    );
    assert!(reply.starts_with("HTTP/1.1 431 "), "header count rejected");

    // A client may already have transmitted the full oversized request when
    // rejection occurs. Exercise this with a valid redemption ticket, then
    // prove the rejected requests did not consume it.
    demo.assert_early_rejection(&format!("POST /api/session/redeem HTTP/1.1\r\nConnection: close\r\n{headers}Content-Length: {}\r\n\r\n{body}", body.len()), 413);
    demo.assert_early_rejection(&format!("POST /api/session/redeem HTTP/1.1\r\nConnection: close\r\n{headers}Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n", body.len()), 413);
    let valid_body = format!(r#"{{"ticket":"{}"}}"#, demo.ticket);
    demo.assert_early_rejection(&format!("POST /api/session/redeem HTTP/1.1\r\nConnection: close\r\n{headers}X-Size: {}\r\nContent-Length: {}\r\n\r\n{valid_body}", "a".repeat(LIMIT), valid_body.len()), 431);

    let reply = demo.raw_roundtrip(&format!("GET / HTTP/1.0\r\n{headers}\r\n"));
    assert!(
        reply.starts_with("HTTP/1.0 400 "),
        "old HTTP version rejected"
    );
    let mut stream = TcpStream::connect(&demo.authority).expect("connect to demo");
    stream
        .set_read_timeout(Some(Duration::from_secs(7)))
        .unwrap();
    write!(
        stream,
        "POST /api/session/redeem HTTP/1.1\r\n{headers}Content-Length: 100\r\n\r\n{{"
    )
    .unwrap();
    let start = Instant::now();
    let mut reply = String::new();
    stream
        .read_to_string(&mut reply)
        .expect("overdue connection closes");
    assert!(start.elapsed() < Duration::from_secs(7));
    assert!(!reply.contains("200 OK"));
    // The padded JSON body is valid at exactly the accepted byte limit. A
    // successful single redemption proves none of the rejections consumed it.
    let reply = demo.roundtrip("POST", "/api/session/redeem", &headers, &body[..LIMIT]);
    status(&reply, 200);
}

#[test]
fn connection_slots_are_bounded_and_reusable() {
    let demo = Demo::start(&[]);
    let blocked = (0..32)
        .map(|_| {
            let mut stream = demo.connect();
            stream.write_all(b"GET / HTTP/1.1\r\n").unwrap();
            stream
        })
        .collect::<Vec<_>>();
    let mut next = demo.connect();
    next.set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    write!(
        next,
        "GET / HTTP/1.1\r\nConnection: close\r\nHost: {}\r\n\r\n",
        demo.authority
    )
    .unwrap();
    let mut buffer = [0; 1];
    let error = next
        .read(&mut buffer)
        .expect_err("next connection waits for a slot");
    assert!(matches!(
        error.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ));
    drop(blocked);
    next.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut reply = String::new();
    next.read_to_string(&mut reply).unwrap();
    status(&reply, 200);
    demo.redeem();
}

#[cfg(unix)]
#[test]
fn foreground_interruption_closes_connections() {
    let mut demo = Demo::start(&[]);
    let token = demo.redeem();
    let mut stream = TcpStream::connect(&demo.authority).expect("connect to demo");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\n").unwrap();
    let signal = spawn_child(
        Command::new("/bin/kill")
            .arg("-INT")
            .arg(demo.child.id().to_string()),
    )
    .unwrap()
    .wait()
    .unwrap();
    assert!(signal.success());
    demo.exit("interrupted", Some(&token));
    let mut buffer = [0; 1];
    match stream.read(&mut buffer) {
        Ok(0) => {}
        Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
        _ => panic!("interrupted server did not close connection"),
    }
}

// SR-02, SR-03, SR-06, SR-10, SR-14: two simultaneous, complete HTTP requests
// for the same synthetic demo can produce only one authorized session.
#[test]
fn concurrent_http_redemption_creates_one_session() {
    let demo = Demo::start(&[]);
    let body = format!(r#"{{"ticket":"{}"}}"#, demo.ticket);
    let request = format!(
        "POST /api/session/redeem HTTP/1.1\r\nConnection: close\r\n{}Content-Length: {}\r\n\r\n{body}",
        demo.headers(),
        body.len()
    );
    let start = Barrier::new(2);
    let replies = std::thread::scope(|scope| {
        let handles = [demo.connect(), demo.connect()].map(|mut stream| {
            let start = &start;
            let request = &request;
            scope.spawn(move || {
                start.wait();
                stream
                    .write_all(request.as_bytes())
                    .expect("send redemption");
                let mut reply = String::new();
                stream
                    .read_to_string(&mut reply)
                    .expect("receive redemption");
                reply
            })
        });
        handles.map(|handle| handle.join().expect("redemption worker"))
    });
    let winners = replies
        .iter()
        .filter(|reply| reply.starts_with("HTTP/1.1 200 "))
        .count();
    assert_eq!(winners, 1, "exactly one redemption succeeds");
    for reply in &replies {
        assert!(!reply.contains(&demo.ticket));
        if reply.starts_with("HTTP/1.1 200 ") {
            let token = redemption_token(reply);
            status(
                &demo.roundtrip("POST", "/api/rpc", &authorized(&demo, &token), READ_SESSION),
                200,
            );
        } else {
            status(reply, 403);
            assert!(!reply.contains("token"));
        }
    }
}

const READ_SESSION: &str = r#"{"v":11,"id":1,"op":"session:read","resource":null}"#;
const READ_OTHER: &str =
    r#"{"v":11,"id":1,"op":"diff:manifest","resource":"demo-b","generation":1,"after":0}"#;

fn authorized(demo: &Demo, token: &str) -> String {
    format!("{}Authorization: Bearer {token}\r\n", demo.headers())
}

// SR-02, SR-03, SR-06, SR-10, SR-14: each process has its own authority.
#[test]
fn independent_demo_processes_require_their_own_credentials() {
    let first = Demo::start(&[]);
    let second = Demo::start(&[]);
    assert!(first.authority != second.authority);
    assert!(first.ticket != second.ticket);
    for (demo, other) in [(&first, &second), (&second, &first)] {
        let response = demo.roundtrip(
            "POST",
            "/api/session/redeem",
            &demo.headers(),
            &format!(r#"{{"ticket":"{}"}}"#, other.ticket),
        );
        status(&response, 403);
        assert!(!response.contains(&other.ticket));
    }
    let first_token = first.redeem();
    let second_token = second.redeem();
    assert!(first_token != second_token);
    for (demo, own, other) in [
        (&first, &first_token, &second_token),
        (&second, &second_token, &first_token),
    ] {
        let response = demo.roundtrip("POST", "/api/rpc", &authorized(demo, other), READ_SESSION);
        status(&response, 403);
        assert!(!response.contains(other));
        assert!(!response.contains("demo-a"));
        status(
            &demo.roundtrip("POST", "/api/rpc", &authorized(demo, own), READ_SESSION),
            200,
        );
    }
}

// SR-08, SR-09, T-11: use generous whole-second windows. Precise time
// boundaries are covered by the deterministic session-core tests.
#[test]
fn authorized_reads_extend_idle_but_denied_and_public_requests_do_not() {
    let mut demo = Demo::start(&["--idle-timeout", "3s"]);
    let token = demo.redeem();
    let headers = authorized(&demo, &token);
    let pause = Duration::from_secs(2);
    std::thread::sleep(pause);
    status(
        &demo.roundtrip("POST", "/api/rpc", &headers, READ_SESSION),
        200,
    );
    std::thread::sleep(pause);
    // The original idle deadline has passed, but the successful read renewed it.
    status(
        &demo.roundtrip("POST", "/api/rpc", &headers, READ_SESSION),
        200,
    );
    std::thread::sleep(pause);
    status(
        &demo.roundtrip("POST", "/api/rpc", &headers, READ_OTHER),
        403,
    );
    status(&demo.roundtrip("GET", "/", &demo.headers(), ""), 200);
    // At most about one second remains. Renewing on either request would
    // leave three seconds, beyond this two-second upper bound.
    demo.exit_within("idle timeout", Some(&token), Duration::from_secs(2));
}
