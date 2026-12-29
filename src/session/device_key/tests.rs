//! SR-06 to SR-09, SR-41, SR-42; TD-03 to TD-07. All keys are synthetic.
use super::fixture::Browser;
use super::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU8, AtomicUsize},
};

const ORIGIN: &str = "https://synthetic-demo.trycloudflare.com";
/// Made once by WebCrypto in Node.js with a key that was not kept. The signed
/// challenge is 32 times the byte 3. The browser tests sign with real engines.
const WEB_KEY: &str = "04db4efdf42719ed993d1956ea72022e5eddd6118a56b60e33f598d61ce0a10c287e81f2d4d3bb8ba14df61f61d44c7a39908381216f6e3e3c94c7ee7aef1b138c";
const WEB_SIGNATURE: &str = "4bda96e4f3ea6389e009825fe41faa929b6976ef5c2453cfae683bdb4eb0aa108e7644ecb54ab386e4a9e9939e56bdeb7d8c3cb124918c3e628dd491f778ddc4";

struct Session {
    manager: Arc<SessionManager>,
    ticket: String,
    /// The key that the page sends with each signature.
    key: String,
    clock: Arc<Mutex<Instant>>,
    /// The number of the random value that fails, counted from 1.
    failing: Arc<AtomicUsize>,
    worker: AtomicBool,
}

impl Session {
    fn new() -> Self {
        let clock = Arc::new(Mutex::new(Instant::now()));
        let failing = Arc::new(AtomicUsize::new(usize::MAX));
        let (now, fails) = (Arc::clone(&clock), Arc::clone(&failing));
        let sequence = AtomicU8::new(1);
        let (manager, ticket) = SessionManager::create_with(
            Policy::new(ComparisonId::DemoA, &[Scope::SessionRead, Scope::DiffRead]),
            TimeLimits {
                ticket: Duration::from_secs(10),
                absolute: Duration::from_secs(200),
                idle: Duration::from_secs(60),
            },
            move || *now.lock().unwrap(),
            move || {
                let next = sequence.fetch_add(1, Ordering::SeqCst);
                if usize::from(next) == fails.load(Ordering::SeqCst) {
                    return Err(Error::CredentialUnavailable);
                }
                Ok([next; CREDENTIAL_BYTES])
            },
        )
        .unwrap();
        Self {
            manager: Arc::new(manager),
            ticket: ticket.to_hex(),
            key: String::new(),
            clock,
            failing,
            worker: AtomicBool::new(false),
        }
    }

    fn opened() -> (Self, Browser, String) {
        let (mut session, browser) = (Self::new(), Browser::new());
        session.key = browser.key();
        let token = session
            .manager
            .shared()
            .redeem(&session.ticket, Some(browser.device()), None);
        let token = token.unwrap().to_hex();
        (session, browser, token)
    }

    fn advance(&self, seconds: u64) {
        *self.clock.lock().unwrap() += Duration::from_secs(seconds);
    }

    fn challenge(&self, key: &str) -> Result<String, Error> {
        let challenge = self.manager.shared().challenge(key, &self.worker);
        challenge.map(|challenge| challenge.to_hex())
    }

    fn proceed(&self, signature: &str) -> Result<String, Error> {
        let token = self
            .manager
            .shared()
            .proceed(&self.key, signature, ORIGIN, &self.worker);
        token.map(|token| token.to_hex())
    }

    fn reload(&self, browser: &Browser) -> Result<String, Error> {
        let challenge = self.challenge(&browser.key())?;
        self.proceed(&browser.sign(ORIGIN, &challenge))
    }

    fn read(&self, token: &str) -> Result<Response, Error> {
        self.manager.dispatch(token, "session:read", None)
    }
}

#[test]
fn a_signature_continues_the_session_and_ends_the_old_token() {
    let (session, browser, first) = Session::opened();
    assert!(session.read(&first).is_ok());
    let second = session.reload(&browser).unwrap();
    assert!(second != first && second.len() == 64);
    assert_eq!(session.read(&first), Err(Error::Denied));
    let same = session.read(&second).unwrap();
    assert_eq!(
        same,
        Response::Session {
            comparison: ComparisonId::DemoA,
            scopes: vec![Scope::SessionRead, Scope::DiffRead]
        }
    );
    // As often as the visitor reloads. The key stays the one of the session.
    let third = session.reload(&browser).unwrap();
    assert_eq!(session.read(&second), Err(Error::Denied));
    assert!(session.read(&third).is_ok());
    assert_eq!(session.manager.shared().continued(), 2);
}

// US-071: the check before the body is only a filter.
#[test]
fn asking_for_a_proof_changes_nothing() {
    fn proves(session: &Session, proof: Proof<'_>) -> bool {
        session.manager.shared().proves(proof)
    }
    let state = |session: &Session, is: fn(&State) -> bool| {
        let state = session.manager.lifecycle.lock().unwrap();
        is(&state)
    };
    let (session, browser) = (Session::new(), Browser::new());
    let ticket = session.ticket.clone();
    for _ in 0..3 {
        assert!(proves(&session, Proof::Ticket(&ticket)));
        assert!(!proves(&session, Proof::Token(&ticket)));
        assert!(!proves(&session, Proof::Key(&browser.key())));
    }
    session.advance(10);
    assert!(!proves(&session, Proof::Ticket(&ticket)), "expired");
    // The one who watches the session ends it, not the one who asks.
    assert!(state(&session, |state| matches!(
        state,
        State::Pending { .. }
    )));
    assert_eq!(session.manager.poll(), Ok(Some(EndReason::TicketExpired)));

    let (session, browser, token) = Session::opened();
    let key = browser.key();
    let challenge = session.challenge(&key).unwrap();
    for _ in 0..3 {
        session.advance(9);
        assert!(proves(&session, Proof::Token(&token)));
        assert!(proves(&session, Proof::Key(&key)));
        assert!(!proves(&session, Proof::Key(&Browser::new().key())));
        assert!(!proves(&session, Proof::Ticket(&session.ticket)));
        assert!(!proves(&session, Proof::Ticket(&token)));
        assert!(!proves(&session, Proof::Token(&challenge)));
    }
    let signature = browser.sign(ORIGIN, &challenge);
    let next = session
        .proceed(&signature)
        .expect("the challenge is still there");
    assert!(!proves(&session, Proof::Token(&token)), "replaced");
    assert!(proves(&session, Proof::Token(&next)));
    // 27 seconds have passed, and nothing of the above was activity.
    session.advance(33);
    assert!(!proves(&session, Proof::Token(&next)) && !proves(&session, Proof::Key(&key)));
    assert!(state(&session, |state| matches!(
        state,
        State::Active { .. }
    )));
    assert_eq!(session.manager.poll(), Ok(Some(EndReason::IdleTimeout)));

    // A session without a key has no proof by key.
    let without = Session::new();
    without.manager.redeem(&without.ticket).unwrap();
    assert!(!proves(&without, Proof::Key(&key)));
    assert_eq!(format!("{:?}", Proof::Ticket(&ticket)), "<redacted proof>");
}

#[test]
fn a_signature_of_webcrypto_is_accepted() {
    let mut session = Session::new();
    session.key = WEB_KEY.into();
    let key = DeviceKey::parse(WEB_KEY).unwrap();
    let shared = session.manager.shared();
    shared.redeem(&session.ticket, Some(key), None).unwrap();
    assert_eq!(session.challenge(WEB_KEY).unwrap(), "03".repeat(32));
    assert!(session.proceed(WEB_SIGNATURE).is_ok());
}

#[test]
fn only_the_exact_text_and_key_are_accepted_and_a_failure_uses_the_challenge() {
    let (session, browser, token) = Session::opened();
    let other = Browser::new();
    let sign = |challenge: &str, case: usize| match case {
        0 => other.sign(ORIGIN, challenge),
        1 => browser.sign(ORIGIN, &"ab".repeat(32)),
        2 => browser.sign("https://other.trycloudflare.com", challenge),
        3 => browser.sign("http://synthetic-demo.trycloudflare.com", challenge),
        4 => browser.sign_text(&format!(
            "between continue-session v2\n{ORIGIN}\n{challenge}"
        )),
        5 => browser.sign_text(challenge),
        6 => browser.sign_text(&format!("{ORIGIN}\n{challenge}")),
        7 => browser.sign_text(&format!("between continue-session v1{ORIGIN}{challenge}")),
        8 => browser.sign_text(&format!(
            "between continue-session v1\n{ORIGIN}\n{challenge}\n"
        )),
        9 => String::new(),
        10 => "0".repeat(128),
        11 => "f".repeat(128),
        12 => "g".repeat(128),
        13 => browser.sign(ORIGIN, challenge).to_uppercase(),
        14 => browser.sign(ORIGIN, challenge)[..126].to_owned(),
        15 => browser.sign(ORIGIN, challenge) + "00",
        _ => "0".repeat(100_000),
    };
    for case in 0..=16 {
        let challenge = session.challenge(&browser.key()).unwrap();
        let wrong = sign(&challenge, case);
        assert_eq!(session.proceed(&wrong), Err(Error::Denied), "case {case}");
        let right = browser.sign(ORIGIN, &challenge);
        assert_eq!(session.proceed(&right), Err(Error::Denied), "used {case}");
        assert!(session.read(&token).is_ok(), "the session goes on {case}");
    }
    assert_eq!(session.manager.shared().continued(), 0);
    assert!(session.reload(&browser).is_ok());
}

// TD-03: the origin is the one of the server that checks, whatever the page signed.
#[test]
fn a_signature_for_one_address_is_refused_at_another() {
    const OTHER: &str = "https://other.trycloudflare.com";
    let (session, browser, _) = Session::opened();
    let shared = session.manager.shared();
    let signature = |signed: &str| {
        let challenge = session.challenge(&browser.key()).unwrap();
        browser.sign(signed, &challenge)
    };
    let wrong = shared.proceed(&session.key, &signature(ORIGIN), OTHER, &session.worker);
    assert!(matches!(wrong, Err(Error::Denied)));
    let right = shared.proceed(&session.key, &signature(OTHER), OTHER, &session.worker);
    assert!(right.is_ok());
}

#[test]
fn a_challenge_works_once_for_thirty_seconds_and_only_the_latest() {
    let (session, browser, _) = Session::opened();
    let key = browser.key();
    let signed = |challenge: &str| browser.sign(ORIGIN, challenge);
    assert_eq!(
        session.proceed(&signed(&"0".repeat(64))),
        Err(Error::Denied)
    );

    let used = session.challenge(&key).unwrap();
    let token = session.proceed(&signed(&used)).unwrap();
    assert_eq!(session.proceed(&signed(&used)), Err(Error::Denied));
    assert!(session.read(&token).is_ok());

    let replaced = session.challenge(&key).unwrap();
    let latest = session.challenge(&key).unwrap();
    assert!(replaced != latest);
    assert_eq!(session.proceed(&signed(&replaced)), Err(Error::Denied));
    // The wrong one used it up.
    assert_eq!(session.proceed(&signed(&latest)), Err(Error::Denied));
    session.challenge(&key).unwrap();
    let latest = session.challenge(&key).unwrap();
    assert!(session.proceed(&signed(&latest)).is_ok());

    let late = session.challenge(&key).unwrap();
    session.advance(30);
    assert_eq!(session.proceed(&signed(&late)), Err(Error::Denied));
    let last_moment = session.challenge(&key).unwrap();
    session.advance(29);
    assert!(session.proceed(&signed(&last_moment)).is_ok());
}

#[test]
fn only_the_registered_key_gets_a_challenge_and_it_cannot_change() {
    let (session, browser, _) = Session::opened();
    let other = Browser::new();
    let mine = session.challenge(&browser.key()).unwrap();
    for wrong in [
        other.key(),
        browser.key().to_uppercase(),
        browser.key()[..128].to_owned(),
        String::new(),
        "0".repeat(130),
    ] {
        assert_eq!(session.challenge(&wrong), Err(Error::Denied));
    }
    // The ticket is used, so no other key can be registered.
    let again = session
        .manager
        .shared()
        .redeem(&session.ticket, Some(other.device()), None);
    assert!(matches!(again, Err(Error::Denied)));
    // A stranger did not replace the challenge.
    assert!(session.proceed(&browser.sign(ORIGIN, &mine)).is_ok());
}

// TD-04: the open challenge can be used up only with the registered key.
#[test]
fn another_key_does_not_use_up_the_challenge() {
    let (session, browser, _) = Session::opened();
    let other = Browser::new();
    let challenge = session.challenge(&browser.key()).unwrap();
    let right = browser.sign(ORIGIN, &challenge);
    let shared = session.manager.shared();
    for busy in [false, true] {
        session.worker.store(busy, Ordering::Release);
        for key in [
            other.key(),
            String::new(),
            browser.key().to_uppercase(),
            browser.key()[..128].to_owned(),
            "0".repeat(130),
        ] {
            for signature in [&other.sign(ORIGIN, &challenge), &right, "junk"] {
                let refused = shared.proceed(&key, signature, ORIGIN, &session.worker);
                assert!(matches!(refused, Err(Error::Denied)));
            }
        }
    }
    session.worker.store(false, Ordering::Release);
    assert!(session.proceed(&right).is_ok());
}

#[test]
fn malformed_keys_and_points_are_refused() {
    let key = Browser::new().key();
    assert!(DeviceKey::parse(&key).is_some());
    let mut moved = key.clone().into_bytes();
    moved[129] = if moved[129] == b'0' { b'1' } else { b'0' };
    let not_on_curve = String::from_utf8(moved).unwrap();
    for wrong in [
        String::new(),
        "0".repeat(130),
        format!("04{}", "0".repeat(128)),
        format!("04{}", "f".repeat(128)),
        format!("00{}", &key[2..]),
        format!("06{}", &key[2..]),
        // Compressed, too short, too long, another spelling.
        format!("02{}", &key[2..66]),
        key[..128].to_owned(),
        format!("{key}00"),
        format!("{key} "),
        key.to_uppercase(),
        format!("é{}", &key[2..]),
        not_on_curve,
    ] {
        assert!(DeviceKey::parse(&wrong).is_none(), "{wrong}");
    }
}

#[test]
fn a_session_without_a_key_cannot_continue() {
    let browser = Browser::new();
    let pending = Session::new();
    assert_eq!(pending.reload(&browser), Err(Error::Denied));
    for local in [true, false] {
        let mut session = Session::new();
        session.key = browser.key();
        let token = if local {
            session.manager.redeem(&session.ticket)
        } else {
            session.manager.shared().redeem(&session.ticket, None, None)
        };
        let token = token.unwrap().to_hex();
        assert_eq!(session.reload(&browser), Err(Error::Denied));
        assert_eq!(
            session.proceed(&browser.sign(ORIGIN, &"0".repeat(64))),
            Err(Error::Denied)
        );
        assert!(session.read(&token).is_ok());
    }
}

// SR-42: the new page has what was left of the time.
#[test]
fn continuing_is_no_activity_and_extends_nothing() {
    let (session, browser, _) = Session::opened();
    session.advance(40);
    let token = session.reload(&browser).unwrap();
    session.advance(19);
    assert_eq!(session.manager.poll(), Ok(None));
    let _ = session.reload(&browser).unwrap();
    session.advance(1);
    assert_eq!(session.manager.poll(), Ok(Some(EndReason::IdleTimeout)));
    assert_eq!(session.read(&token), Err(Error::Denied));

    let (session, browser, _) = Session::opened();
    for _ in 0..4 {
        session.advance(49);
        let token = session.reload(&browser).unwrap();
        assert!(session.read(&token).is_ok());
    }
    session.advance(3);
    let token = session.reload(&browser).unwrap();
    session.advance(1);
    assert_eq!(session.read(&token), Err(Error::Denied));
    assert_eq!(
        session.manager.poll(),
        Ok(Some(EndReason::AbsoluteLifetime))
    );
}

#[test]
fn an_ended_session_does_not_continue() {
    for ended in [true, false] {
        let (session, browser, _) = Session::opened();
        let challenge = session.challenge(&browser.key()).unwrap();
        if ended {
            session.manager.revoke().unwrap();
        } else {
            // The challenge itself is still fresh.
            session.advance(59);
            assert_eq!(session.challenge(&browser.key()).map(|_| ()), Ok(()));
            session.advance(1);
        }
        let signature = browser.sign(ORIGIN, &challenge);
        assert_eq!(session.proceed(&signature), Err(Error::Denied));
        assert_eq!(session.challenge(&browser.key()), Err(Error::Denied));
        assert_eq!(session.manager.shared().continued(), 0);
    }
}

#[test]
fn a_running_request_delays_only_a_valid_request_and_changes_nothing() {
    let (session, browser, token) = Session::opened();
    let key = browser.key();
    let challenge = session.challenge(&key).unwrap();
    session.manager.reserve(&token, &session.worker).unwrap();

    assert_eq!(session.challenge(&key), Err(Error::Busy));
    assert_eq!(session.challenge(&Browser::new().key()), Err(Error::Denied));
    let signature = browser.sign(ORIGIN, &challenge);
    for _ in 0..3 {
        assert_eq!(session.proceed(&signature), Err(Error::Busy));
    }
    assert!(session.read(&token).is_ok());
    assert_eq!(session.manager.shared().continued(), 0);
    session.worker.store(false, Ordering::Release);
    let next = session.proceed(&signature).unwrap();
    assert_eq!(session.read(&token), Err(Error::Denied));
    assert!(session.read(&next).is_ok());

    // A wrong signature is told nothing, and uses the challenge as always.
    let challenge = session.challenge(&key).unwrap();
    session.worker.store(true, Ordering::Release);
    let wrong = browser.sign(ORIGIN, &"0".repeat(64));
    assert_eq!(session.proceed(&wrong), Err(Error::Denied));
    session.worker.store(false, Ordering::Release);
    let right = browser.sign(ORIGIN, &challenge);
    assert_eq!(session.proceed(&right), Err(Error::Denied));
}

// Between the challenge and the signature the old page can still read. After it,
// a request with the old token never takes the worker from the new page.
#[test]
fn an_old_request_has_the_worker_before_or_never() {
    let (session, browser, old) = Session::opened();
    let challenge = session.challenge(&browser.key()).unwrap();
    session.manager.reserve(&old, &session.worker).unwrap();
    let signature = browser.sign(ORIGIN, &challenge);
    assert_eq!(session.proceed(&signature), Err(Error::Busy));
    session.worker.store(false, Ordering::Release);

    let new = session.proceed(&signature).unwrap();
    let refused = session.manager.reserve(&old, &session.worker);
    assert_eq!(refused, Err(Error::Denied));
    assert!(!session.worker.load(Ordering::Acquire));
    session.manager.reserve(&new, &session.worker).unwrap();
    let taken = session.manager.reserve(&new, &session.worker);
    assert_eq!(taken, Err(Error::Unavailable));
}

#[test]
fn work_of_the_demo_counts_as_running_and_its_old_result_is_refused() {
    let call = || {
        serde_json::from_value::<DemoRpcRequest>(
            serde_json::json!({"v":11,"id":1,"op":"session:read","resource":null}),
        )
        .unwrap()
    };
    let (session, browser, old) = Session::opened();
    let work = session.manager.prepare_demo_rpc(old.clone(), call());
    let work = work.unwrap();
    assert_eq!(session.reload(&browser), Err(Error::Busy));
    // Without the worker check, the result would still be refused.
    let lifecycle = &session.manager.lifecycle;
    let challenge = lifecycle.challenge(&browser.key(), || false).unwrap();
    let signature = browser.sign(ORIGIN, &challenge.to_hex());
    let new = lifecycle
        .proceed(&session.key, &signature, ORIGIN, || false)
        .unwrap();
    assert!(matches!(work.run(), Err(Error::Denied)));
    let work = session.manager.prepare_demo_rpc(new.to_hex(), call());
    assert!(work.unwrap().run().is_ok());
}

#[test]
fn two_pages_at_once_have_one_winner() {
    for _ in 0..10 {
        let (session, browser, _) = Session::opened();
        let challenge = session.challenge(&browser.key()).unwrap();
        // Two different signatures of one challenge are both correct.
        let signatures = [(); 8].map(|()| browser.sign(ORIGIN, &challenge));
        let tokens: Vec<_> = std::thread::scope(|scope| {
            let pages: Vec<_> = signatures
                .iter()
                .map(|signature| scope.spawn(|| session.proceed(signature)))
                .collect();
            pages.into_iter().map(|page| page.join().unwrap()).collect()
        });
        let won: Vec<_> = tokens
            .iter()
            .filter_map(|token| token.as_ref().ok())
            .collect();
        assert_eq!(won.len(), 1);
        assert!(session.read(won[0]).is_ok());
    }
}

#[test]
fn no_credential_works_in_the_place_of_another() {
    let (session, browser, token) = Session::opened();
    let challenge = session.challenge(&browser.key()).unwrap();
    let signature = browser.sign(ORIGIN, &challenge);
    let key = browser.key();
    for wrong in [&session.ticket, &challenge, &signature, &key] {
        assert_eq!(session.read(wrong), Err(Error::Denied));
    }
    for wrong in [&session.ticket, &challenge, &signature, &token] {
        assert_eq!(session.challenge(wrong), Err(Error::Denied));
    }
    // Each of these uses up a challenge.
    for wrong in [&session.ticket, &key, &token] {
        session.challenge(&key).unwrap();
        assert_eq!(session.proceed(wrong), Err(Error::Denied));
    }
    let fresh = Session::new();
    for wrong in [&token, &challenge, &signature, &key] {
        assert!(matches!(fresh.manager.redeem(wrong), Err(Error::Denied)));
    }
}

#[test]
fn a_failed_random_source_ends_the_session() {
    for (failing, at_challenge) in [(3, true), (4, false)] {
        let (session, browser, token) = Session::opened();
        session.failing.store(failing, Ordering::SeqCst);
        if at_challenge {
            let failed = session.challenge(&browser.key());
            assert_eq!(failed, Err(Error::CredentialUnavailable));
        } else {
            let failed = session.reload(&browser);
            assert_eq!(failed, Err(Error::CredentialUnavailable));
        }
        assert_eq!(
            session.manager.poll(),
            Ok(Some(EndReason::CredentialFailure))
        );
        assert_eq!(session.read(&token), Err(Error::Denied));
        assert_eq!(session.manager.shared().continued(), 0);
    }
}

#[test]
fn nothing_secret_is_in_debug_or_error_text() {
    let (session, browser, token) = Session::opened();
    let challenge = session.manager.shared();
    let challenge = challenge.challenge(&browser.key(), &session.worker);
    let challenge = challenge.unwrap();
    let error = session.proceed(&token).unwrap_err();
    let text = format!(
        "{challenge:?} {:?} {error:?} {error} {:?} {}",
        browser.device(),
        Error::Busy,
        Error::Busy
    );
    for secret in [challenge.to_hex(), browser.key(), token] {
        assert!(!text.contains(&secret));
    }
    assert!(!text.contains("[4, "), "bytes of the key");
}
