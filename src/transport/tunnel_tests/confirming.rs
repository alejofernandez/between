//! US-061 through the adapter of the tunnel. SR-03, SR-05, SR-31, SR-41, SR-43.
use super::*;
use crate::session::device_key::fixture::Browser;
use serde_json::{Value, json};
use std::collections::HashSet;

const CHALLENGE: &str = "/api/session/challenge";
const CONTINUE: &str = "/api/session/continue";
const RPC: &str = "/api/rpc";
const SUMMARY: &str = r#"{"v":11,"id":1,"op":"session:read","resource":null}"#;
const SHARING_WITH_CODE: &str =
    "You are sharing Synthetic title with whoever opens this link and types the code first.\n";
const CODE_LINE: &str = "The visitor must type this code: ";
const CODE_WAY: &str = "Send the code another way than the link, for example in a call. The fifth wrong code ends the session.\n";
const IN_BROWSER_WITH_CODE: &str =
    "The link was opened in this browser. It is used up when the code is typed.\n";

struct Asking {
    gate: Gate,
    ticket: String,
    code: String,
}

impl Asking {
    fn new() -> Self {
        let (sessions, ticket) = create_demo(TimeLimits::default()).unwrap();
        let code = sessions.shared().require_code().unwrap().digits();
        let gate = Gate::new();
        let (server, _) = public_server(sessions, &ticket, HOST_NAME);
        assert!(gate.server.set(server).is_ok());
        Self {
            gate,
            ticket: ticket.to_hex(),
            code,
        }
    }

    /// The code with another last digit.
    fn wrong(&self) -> String {
        let last = if self.code.ends_with('0') { "1" } else { "0" };
        format!("{}{last}", &self.code[..5])
    }

    fn sessions(&self) -> &Backend {
        &self.gate.server.get().unwrap().sessions
    }

    /// With the right ticket in the header, so that `body` is read.
    async fn send(&self, body: &Value) -> (StatusCode, String) {
        let proof = format!("Ticket {}", self.ticket);
        post(&self.gate, REDEEM, &proof, &body.to_string()).await
    }

    async fn redeem(&self, code: Option<&str>) -> (StatusCode, String) {
        let mut body = json!({"ticket": self.ticket});
        if let Some(code) = code {
            body["code"] = code.into();
        }
        self.send(&body).await
    }
}

async fn post(gate: &Gate, path: &str, proof: &str, body: &str) -> (StatusCode, String) {
    let headers = [
        (ORIGIN, PUBLIC_ORIGIN),
        (CONTENT_TYPE, "application/json"),
        (AUTHORIZATION, proof),
    ];
    let uri = format!("{PUBLIC_ORIGIN}{path}");
    let sent = request(Method::POST, &uri, &headers, body.as_bytes());
    let mut reply = answer(gate, sent).await;
    assert_eq!(reply.headers[CACHE_CONTROL], "no-store");
    let bytes = reply.body.collect().await.unwrap();
    (reply.status, String::from_utf8(bytes.to_vec()).unwrap())
}

/// The whole reply, so nothing else is in it.
fn needed(left: u8) -> (StatusCode, String) {
    (StatusCode::OK, format!("{{\"attemptsLeft\":{left}}}"))
}

fn refused(status: StatusCode) -> (StatusCode, String) {
    (status, r#"{"error":"request rejected"}"#.into())
}

fn token((status, reply): (StatusCode, String)) -> String {
    assert_eq!(status, StatusCode::OK);
    let reply: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply.as_object().unwrap().len(), 1);
    reply["token"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn the_ticket_opens_nothing_without_the_code() {
    let asking = Asking::new();
    assert_eq!(asking.redeem(None).await, needed(5));
    assert_eq!(asking.redeem(Some(&asking.wrong())).await, needed(4));
    // Nothing of the comparison can be asked for yet, with anything known so far.
    let key = Browser::new().key();
    for (path, proof, body) in [
        (RPC, format!("Bearer {}", asking.ticket), SUMMARY.to_owned()),
        (RPC, format!("Bearer {}", asking.code), SUMMARY.to_owned()),
        (
            CHALLENGE,
            format!("Key {key}"),
            json!({"key": key}).to_string(),
        ),
        (
            CONTINUE,
            format!("Key {key}"),
            json!({"key": key, "signature": "0".repeat(128)}).to_string(),
        ),
    ] {
        let reply = post(&asking.gate, path, &proof, &body).await;
        assert_eq!(reply, refused(StatusCode::FORBIDDEN), "{path}");
    }
    assert_eq!(asking.sessions().redeemed(), Ok(false));
    // Another browser can ask meanwhile, and the attempts are those of the session.
    assert_eq!(asking.redeem(None).await, needed(4));
    let bearer = format!("Bearer {}", token(asking.redeem(Some(&asking.code)).await));
    let (status, _) = post(&asking.gate, RPC, &bearer, SUMMARY).await;
    assert_eq!(status, StatusCode::OK);
    for code in [None, Some(asking.code.clone()), Some(asking.wrong())] {
        let again = asking.redeem(code.as_deref()).await;
        assert_eq!(again, refused(StatusCode::FORBIDDEN));
    }
}

#[tokio::test]
async fn a_malformed_code_is_a_bad_request_and_uses_no_attempt() {
    let asking = Asking::new();
    let code = &asking.code;
    for wrong in [
        json!(null),
        json!(""),
        json!(123_456),
        json!([code]),
        json!({"code": code}),
        json!(true),
        json!(code[..5]),
        json!(format!("{code}0")),
        json!(format!(" {code}")),
        json!(format!("{} {}", &code[..3], &code[3..])),
        json!(format!("{code}\n")),
        json!("12345a"),
        json!("١٢٣"),
    ] {
        let body = json!({"ticket": asking.ticket, "code": wrong});
        let reply = asking.send(&body).await;
        assert_eq!(reply, refused(StatusCode::BAD_REQUEST), "{wrong}");
    }
    let body = json!({"ticket": asking.ticket, "code": code, "more": 1});
    assert_eq!(asking.send(&body).await.0, StatusCode::BAD_REQUEST);
    // A bad key is refused before the code is looked at.
    let body = json!({"ticket": asking.ticket, "code": asking.wrong(), "key": "04"});
    assert_eq!(asking.send(&body).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(asking.redeem(None).await, needed(5));
}

// The answers are those of a session without a code, so nothing tells that there is one.
#[tokio::test]
async fn a_stranger_without_the_ticket_learns_nothing() {
    let (plain, _) = open_gate();
    let asking = Asking::new();
    let other = "0".repeat(64);
    for proof in [
        String::new(),
        format!("Ticket {other}"),
        format!("Ticket {}", asking.code),
    ] {
        for code in [
            None,
            Some(asking.code.clone()),
            Some(asking.wrong()),
            Some("x".into()),
        ] {
            let mut body = json!({"ticket": other});
            if let Some(code) = code {
                body["code"] = code.into();
            }
            let body = body.to_string();
            let replies = [
                post(&asking.gate, REDEEM, &proof, &body).await,
                post(&plain, REDEEM, &proof, &body).await,
            ];
            assert_eq!(replies, [(); 2].map(|()| refused(StatusCode::FORBIDDEN)));
        }
    }
    // The ticket of the body counts too.
    for code in [asking.wrong(), asking.code.clone()] {
        let body = json!({"ticket": other, "code": code});
        assert_eq!(asking.send(&body).await, refused(StatusCode::FORBIDDEN));
    }
    assert_eq!(asking.redeem(None).await, needed(5));
    for path in ["/", "/host.js", "/style.css"] {
        let mut pages = Vec::new();
        for gate in [&asking.gate, &plain] {
            let mut reply = answer(gate, get(path)).await;
            let headers = format!("{:?}", reply.headers);
            pages.push((reply.status, headers, reply.body.collect().await.unwrap()));
        }
        assert!(pages[0] == pages[1], "{path}");
    }
}

#[tokio::test]
async fn a_session_without_the_option_refuses_a_code() {
    let (gate, body) = open_gate();
    let ticket: Value = serde_json::from_str(&body).unwrap();
    let ticket = ticket["ticket"].as_str().unwrap();
    let proof = format!("Ticket {ticket}");
    for code in [json!("123456"), json!("1"), json!(null)] {
        let with_code = json!({"ticket": ticket, "code": code}).to_string();
        let reply = post(&gate, REDEEM, &proof, &with_code).await;
        assert_eq!(reply, refused(StatusCode::BAD_REQUEST));
    }
    token(post(&gate, REDEEM, &proof, &body).await);
}

#[tokio::test]
async fn requests_at_the_same_time_get_five_attempts_together() {
    let asking = Asking::new();
    let wrong = asking.wrong();
    let all = (0..8).map(|_| asking.redeem(Some(&wrong)));
    let mut answers = futures_all(all).await;
    answers.sort();
    let mut expected: Vec<_> = (0..5).map(needed).collect();
    expected.extend([(); 3].map(|()| refused(StatusCode::FORBIDDEN)));
    expected.sort();
    assert_eq!(answers, expected);
    let reply = asking.redeem(Some(&asking.code)).await;
    assert_eq!(reply, refused(StatusCode::FORBIDDEN));
}

/// All of them admitted before the body of any is read.
async fn futures_all<T>(all: impl Iterator<Item = impl Future<Output = T>>) -> Vec<T> {
    let mut all: Vec<_> = all.map(|one| (Box::pin(one), None)).collect();
    std::future::poll_fn(|context| {
        for (one, done) in &mut all {
            if done.is_none()
                && let Poll::Ready(value) = one.as_mut().poll(context)
            {
                *done = Some(value);
            }
        }
        match all.iter().all(|(_, done)| done.is_some()) {
            true => Poll::Ready(()),
            false => Poll::Pending,
        }
    })
    .await;
    all.into_iter().filter_map(|(_, done)| done).collect()
}

// The page sends a request again after this answer, so it must not have counted.
#[tokio::test]
async fn a_request_without_a_place_uses_no_attempt() {
    let asking = Asking::new();
    let mut held = Vec::new();
    while let Ok(place) = Arc::clone(&asking.gate.entry).try_acquire_owned() {
        held.push(place);
    }
    for _ in 0..6 {
        let reply = asking.redeem(Some(&asking.wrong())).await;
        assert_eq!(reply, refused(StatusCode::SERVICE_UNAVAILABLE));
    }
    drop(held);
    assert_eq!(asking.redeem(None).await, needed(5));
}

#[tokio::test(start_paused = true)]
async fn the_terminal_shows_the_code_once_before_the_link() {
    let mut codes = HashSet::new();
    for open in [false, true, false] {
        let gate = Gate::new();
        let run = drive_with(&gate, after(0), async { true }, never(), (open, true)).await;
        assert_eq!(run.result, Ok("ticket expired"));
        let (_, rest) = run.notices.split_once(CODE_LINE).unwrap();
        let code = rest[..6].to_owned();
        assert!(code.bytes().all(|byte| byte.is_ascii_digit()));
        let carried = CARRIED.replace(
            "Whoever opens the link first gets in. Use --confirm to ask for a code too.\n",
            "",
        );
        let opened = if open { IN_BROWSER_WITH_CODE } else { "" };
        assert_eq!(
            run.notices,
            format!("{SHARING_WITH_CODE}{carried}{CODE_LINE}{code}\n{CODE_WAY}{opened}")
        );
        // Standard output has only the link, whose digits are the ticket.
        if open {
            assert!(run.stdout.is_empty());
        } else {
            let ticket = run
                .stdout
                .strip_prefix(&format!("{PUBLIC_ORIGIN}/#ticket="));
            assert_eq!(ticket.unwrap().trim_end().len(), 64);
            assert_eq!(run.stdout.lines().count(), 1);
        }
        codes.insert(code);
    }
    // Three equal codes would happen once in 10^12 runs.
    assert!(codes.len() > 1, "a new code for each session");
}

#[tokio::test(start_paused = true)]
async fn the_order_on_the_terminal_and_the_reason_after_wrong_codes() {
    let gate = Gate::new();
    let issued = RefCell::new(String::new());
    let create = || {
        let (sessions, ticket) = create_demo(TimeLimits::default())?;
        *issued.borrow_mut() = ticket.to_hex();
        Ok((sessions, ticket))
    };
    let terminal = Terminal::default();
    let (mut stdout, mut notices) = (terminal.clone(), terminal.clone());
    let delivery = Delivery {
        notice: demo_notice(),
        open: false,
        confirm: true,
        stdout: &mut stdout,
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
        sleep(Duration::from_secs(1)).await;
        let text = terminal.text();
        let (before, link) = text.split_once(PUBLIC_ORIGIN).unwrap();
        assert!(before.contains(CODE_LINE) && link.starts_with("/#ticket="));
        let (_, code) = before.split_once(CODE_LINE).unwrap();
        let wrong = if &code[..6] == "000000" {
            "111111"
        } else {
            "000000"
        };
        let proof = format!("Ticket {}", issued.borrow());
        let body = json!({"ticket": *issued.borrow(), "code": wrong}).to_string();
        for left in [4, 3, 2, 1, 0] {
            sleep(Duration::from_secs(1)).await;
            assert_eq!(post(&gate, REDEEM, &proof, &body).await, needed(left));
        }
        // No line says that the link was opened.
        assert_eq!(terminal.text(), text);
        std::future::pending::<()>().await;
    };
    let ended = tokio::select! {
        ended = session => ended,
        () = visitor => unreachable!(),
    };
    assert_eq!(ended, Ok("too many wrong codes"));
}
