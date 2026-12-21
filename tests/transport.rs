//! Tests only the child processes and synthetic data created by this suite.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

struct Demo {
    child: Child,
    output: Receiver<String>,
    authority: String,
    ticket: String,
}

impl Demo {
    fn start(options: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_between"))
            .arg("--demo")
            .args(options)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start local demo");
        let stdout = child.stdout.take().unwrap();
        let (sender, output) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut demo = Self {
            child,
            output,
            authority: String::new(),
            ticket: String::new(),
        };
        let url = demo
            .output
            .recv_timeout(Duration::from_secs(3))
            .expect("demo emits one launch URL");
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
        status(&reply, 200);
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

    fn exit(&mut self, reason: &str) {
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            if let Some(result) = self.child.try_wait().unwrap() {
                assert!(result.success(), "controlled termination");
                break;
            }
            assert!(Instant::now() < deadline, "demo did not stop");
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut diagnostics = String::new();
        self.child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut diagnostics)
            .unwrap();
        assert!(diagnostics.contains(reason), "termination cause missing");
        assert!(!diagnostics.contains(&self.ticket));
        assert!(
            self.output.recv_timeout(Duration::from_secs(1)).is_err(),
            "unexpected extra stdout"
        );
    }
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
    ] {
        assert!(headers.contains(header), "missing response header");
    }
    for header in ["access-control-allow-origin:", "set-cookie:", "location:"] {
        assert!(!headers.contains(header), "unexpected response header");
    }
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
        r#"{"v":1,"id":1,"op":"diff:read","resource":"demo-a"}"#,
    );
    status(&reply, 200);
    assert!(reply.contains("Synthetic comparison A"));
    assert!(!reply.contains(&token));
    let metadata = demo.roundtrip(
        "POST",
        "/api/rpc",
        &headers,
        r#"{"v":1,"id":2,"op":"session:read"}"#,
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
    pending.exit("ticket expired");
    let mut idle = Demo::start(&["--idle-timeout", "1s"]);
    idle.redeem();
    idle.exit("idle timeout");
    let mut expired = Demo::start(&["--session-ttl", "1s"]);
    expired.redeem();
    expired.exit("absolute lifetime");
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
    let valid = r#"{"v":1,"id":1,"op":"session:read","resource":null}"#;
    for headers in [
        headers.clone(),
        format!("{headers}Authorization: Bearer invalid-token\r\n"),
        format!("{authorized}Authorization: Bearer {token}\r\n"),
    ] {
        status(&demo.roundtrip("POST", "/api/rpc", &headers, valid), 403);
    }
    for (body, expected) in [
        (r#"{"v":2,"id":1,"op":"session:read"}"#, 400),
        (r#"{"v":1,"id":-1,"op":"session:read"}"#, 400),
        (r#"{"v":1,"id":1,"op":"session:read","extra":true}"#, 400),
        (r#"{"v":1,"id":1,"op":"session:read","resource":1}"#, 400),
        (r#"[1,1,"session:read",null]"#, 400),
        (
            r#"{"v":1,"id":1,"op":"diff:read","resource":"demo-b"}"#,
            403,
        ),
        (r#"{"v":1,"id":1,"op":"diff:read"}"#, 403),
        (
            r#"{"v":1,"id":1,"op":"session:read","resource":"demo-a"}"#,
            403,
        ),
        (r#"{"v":1,"id":1,"op":"unknown"}"#, 403),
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
    let demo = Demo::start(&[]);
    let headers = demo.headers();
    let mut body = format!(r#"{{"ticket":"{}"}}"#, demo.ticket);
    body.push_str(&" ".repeat(16 * 1024));
    let reply = demo.roundtrip("POST", "/api/session/redeem", &headers, &body);
    status(&reply, 413);
    let reply = demo.raw_roundtrip(&format!("POST /api/session/redeem HTTP/1.1\r\nConnection: close\r\n{headers}Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n", body.len()));
    status(&reply, 413);
    let reply = demo.roundtrip(
        "GET",
        "/",
        &format!("{headers}X-Size: {}\r\n", "a".repeat(16 * 1024)),
        "",
    );
    assert!(reply.starts_with("HTTP/1.1 431 "), "header bytes rejected");
    let reply = demo.roundtrip(
        "GET",
        "/",
        &format!("{headers}{}", "X-Extra: a\r\n".repeat(32)),
        "",
    );
    assert!(reply.starts_with("HTTP/1.1 431 "), "header count rejected");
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
    demo.redeem();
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
    let mut stream = TcpStream::connect(&demo.authority).expect("connect to demo");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\n").unwrap();
    let signal = Command::new("/bin/kill")
        .arg("-INT")
        .arg(demo.child.id().to_string())
        .status()
        .unwrap();
    assert!(signal.success());
    demo.exit("interrupted");
    let mut buffer = [0; 1];
    match stream.read(&mut buffer) {
        Ok(0) => {}
        Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
        _ => panic!("interrupted server did not close connection"),
    }
}
