//! Synthetic lifecycle evidence for SR-02–SR-14 (T-02, T-03, T-06).
use super::*;
use std::sync::{
    Arc, Barrier, Mutex,
    atomic::{AtomicU8, Ordering},
};
use std::thread;

#[derive(Clone)]
struct TestClock(Arc<Mutex<Instant>>);
impl TestClock {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }
    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }
    fn advance(&self, seconds: u64) {
        *self.0.lock().unwrap() += Duration::from_secs(seconds);
    }
}
fn limits() -> TimeLimits {
    TimeLimits {
        ticket: Duration::from_secs(10),
        absolute: Duration::from_secs(30),
        idle: Duration::from_secs(5),
    }
}
fn setup(comparison: ComparisonId, scopes: &[Scope]) -> (Arc<SessionManager>, String, TestClock) {
    let clock = TestClock::new();
    let c = clock.clone();
    let sequence = AtomicU8::new(1);
    let (manager, ticket) = SessionManager::create_with(
        Policy::new(comparison, scopes),
        limits(),
        move || c.now(),
        move || Ok([sequence.fetch_add(1, Ordering::SeqCst); 32]),
    )
    .expect("create synthetic session");
    (Arc::new(manager), ticket.to_hex(), clock)
}
fn both() -> (Arc<SessionManager>, String, TestClock) {
    setup(ComparisonId::DemoA, &[Scope::SessionRead, Scope::DiffRead])
}

#[test]
fn redeem_and_authorize_one_comparison() {
    let (manager, ticket, _) = both();
    assert_eq!(ticket.len(), 64);
    assert!(matches!(
        manager.dispatch(&ticket, "diff:read", Some("demo-a")),
        Err(Error::Denied)
    ));
    let credential = manager.redeem(&ticket).expect("redeem");
    let token = credential.to_hex();
    assert_eq!(token.len(), 64);
    assert!(token != ticket);
    assert_eq!(
        manager.dispatch(&token, "session:read", None),
        Ok(Response::Session {
            comparison: ComparisonId::DemoA,
            scopes: vec![Scope::SessionRead, Scope::DiffRead]
        })
    );
    assert!(matches!(
        manager.dispatch(&token, "diff:read", Some("demo-a")),
        Ok(Response::Comparison {
            id: ComparisonId::DemoA,
            ..
        })
    ));
    assert!(matches!(manager.redeem(&ticket), Err(Error::Denied)));
}

#[test]
fn concurrent_redemption_has_one_winner() {
    for _ in 0..10 {
        let (manager, ticket, _) = both();
        let barrier = Arc::new(Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let (manager, ticket, barrier) = (manager.clone(), ticket.clone(), barrier.clone());
                thread::spawn(move || {
                    barrier.wait();
                    manager.redeem(&ticket).is_ok()
                })
            })
            .collect();
        assert_eq!(
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .filter(|x| *x)
                .count(),
            1
        );
    }
}

#[test]
fn invalid_credentials_and_resource_parameters_are_denied() {
    let (manager, ticket, _) = both();
    for wrong in [
        "",
        "AA",
        &"ff".repeat(32),
        &"0".repeat(100_000),
        &"GG".repeat(32),
    ] {
        assert!(matches!(manager.redeem(wrong), Err(Error::Denied)));
    }
    let token = manager.redeem(&ticket).unwrap().to_hex();
    for (operation, resource) in [
        ("unknown", None),
        ("diff:read", None),
        ("diff:read", Some("demo-b")),
        ("diff:read", Some("../demo-a")),
        ("session:read", Some("demo-a")),
    ] {
        assert_eq!(
            manager.dispatch(&token, operation, resource),
            Err(Error::Denied)
        );
    }
    assert_eq!(
        manager.dispatch(&ticket, "session:read", None),
        Err(Error::Denied)
    );
    assert_eq!(
        manager.dispatch("", "session:read", None),
        Err(Error::Denied)
    );
}

#[test]
fn scope_and_resource_are_independent() {
    let (manager, ticket, _) = setup(ComparisonId::DemoA, &[Scope::SessionRead]);
    let token = manager.redeem(&ticket).unwrap().to_hex();
    assert_eq!(
        manager.dispatch(&token, "diff:read", Some("demo-a")),
        Err(Error::Denied)
    );
    let (b, ticket, _) = setup(ComparisonId::DemoB, &[Scope::DiffRead]);
    let token = b.redeem(&ticket).unwrap().to_hex();
    assert_eq!(b.dispatch(&token, "session:read", None), Err(Error::Denied));
    assert_eq!(
        b.dispatch(&token, "diff:read", Some("demo-a")),
        Err(Error::Denied)
    );
    let b_data = b.dispatch(&token, "diff:read", Some("demo-b")).unwrap();
    let (a, ticket, _) = both();
    let token = a.redeem(&ticket).unwrap().to_hex();
    let a_data = a.dispatch(&token, "diff:read", Some("demo-a")).unwrap();
    match (a_data, b_data) {
        (Response::Comparison { text: a, .. }, Response::Comparison { text: b, .. }) => {
            assert_ne!(a, b)
        }
        _ => panic!("unexpected response type"),
    }
}

#[test]
fn ticket_boundary_and_terminal_state() {
    let (manager, ticket, clock) = both();
    clock.advance(10);
    assert!(matches!(manager.redeem(&ticket), Err(Error::Denied)));
    assert_eq!(manager.poll(), Ok(Some(EndReason::TicketExpired)));
    assert_eq!(manager.revoke(), Ok(EndReason::TicketExpired));
}

#[test]
fn deadline_starts_at_redemption_and_denials_do_not_renew() {
    let (manager, ticket, clock) = both();
    clock.advance(9);
    let token = manager.redeem(&ticket).unwrap().to_hex();
    clock.advance(4);
    assert_eq!(manager.poll(), Ok(None));
    assert_eq!(
        manager.dispatch(&token, "diff:read", Some("demo-b")),
        Err(Error::Denied)
    );
    assert_eq!(
        manager.dispatch("", "session:read", None),
        Err(Error::Denied)
    );
    clock.advance(1);
    assert_eq!(
        manager.dispatch(&token, "session:read", None),
        Err(Error::Denied)
    );
    assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));
}

#[test]
fn only_success_renews_idle_and_absolute_wins_tie() {
    let (manager, ticket, clock) = both();
    let token = manager.redeem(&ticket).unwrap().to_hex();
    for seconds in [4, 4, 4, 4, 4, 4, 1] {
        clock.advance(seconds);
        assert!(manager.dispatch(&token, "session:read", None).is_ok());
    }
    clock.advance(5);
    assert_eq!(manager.poll(), Ok(Some(EndReason::AbsoluteLifetime)));
    assert_eq!(
        manager.dispatch(&token, "session:read", None),
        Err(Error::Denied)
    );
}

#[test]
fn explicit_revocation_is_terminal_in_pending_and_active_states() {
    let (manager, ticket, _) = both();
    assert_eq!(manager.revoke(), Ok(EndReason::Revoked));
    assert!(matches!(manager.redeem(&ticket), Err(Error::Denied)));
    let (manager, ticket, _) = both();
    let token = manager.redeem(&ticket).unwrap().to_hex();
    assert_eq!(manager.revoke(), Ok(EndReason::Revoked));
    assert_eq!(
        manager.dispatch(&token, "session:read", None),
        Err(Error::Denied)
    );
    assert!(matches!(manager.redeem(&ticket), Err(Error::Denied)));
}

#[test]
fn invalid_durations_and_random_failure_fail_closed() {
    let policy = || Policy::new(ComparisonId::DemoA, &[Scope::SessionRead]);
    for bad in [
        TimeLimits {
            ticket: Duration::ZERO,
            ..limits()
        },
        TimeLimits {
            absolute: Duration::MAX,
            ..limits()
        },
        TimeLimits {
            idle: Duration::ZERO,
            ..limits()
        },
    ] {
        assert!(matches!(
            SessionManager::create(policy(), bad),
            Err(Error::InvalidDuration)
        ));
    }
    assert!(matches!(
        SessionManager::create_with(policy(), limits(), Instant::now, || Err(
            Error::CredentialUnavailable
        )),
        Err(Error::CredentialUnavailable)
    ));
    let n = AtomicU8::new(0);
    let (manager, ticket) =
        SessionManager::create_with(policy(), limits(), Instant::now, move || {
            if n.fetch_add(1, Ordering::SeqCst) == 0 {
                Ok([1; 32])
            } else {
                Err(Error::CredentialUnavailable)
            }
        })
        .unwrap();
    assert!(matches!(
        manager.redeem(&ticket.to_hex()),
        Err(Error::CredentialUnavailable)
    ));
    assert_eq!(manager.poll(), Ok(Some(EndReason::CredentialFailure)));
    assert!(matches!(
        manager.redeem(&ticket.to_hex()),
        Err(Error::Denied)
    ));
}

#[test]
fn defaults_and_real_random_credentials_are_opaque() {
    let defaults = TimeLimits::default();
    assert_eq!(defaults.ticket, Duration::from_secs(60));
    assert_eq!(defaults.absolute, Duration::from_secs(7200));
    assert_eq!(defaults.idle, Duration::from_secs(900));
    let (manager, ticket) = SessionManager::create(
        Policy::new(ComparisonId::DemoA, &[Scope::SessionRead]),
        defaults,
    )
    .unwrap();
    let text = ticket.to_hex();
    let token = manager.redeem(&text).unwrap();
    assert!(text != token.to_hex());
    for credential in [ticket, token] {
        let hex = credential.to_hex();
        assert_eq!(hex.len(), 64);
        assert!(
            hex.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        assert!(!format!("{credential:?}").contains(&hex));
    }
}

#[test]
fn malformed_session_tokens_and_errors_do_not_echo_inputs() {
    let (manager, ticket, _) = both();
    let token = manager.redeem(&ticket).unwrap().to_hex();
    let sentinel = "ab".repeat(32);
    for denied in [
        &sentinel,
        &sentinel.to_uppercase(),
        &"a".repeat(63),
        &"a".repeat(65),
    ] {
        let error = manager.dispatch(denied, "session:read", None).unwrap_err();
        assert_eq!(error, Error::Denied);
        assert!(!format!("{error} {error:?}").contains(denied));
    }
    let error = manager.redeem(&ticket).unwrap_err();
    assert!(!format!("{error} {error:?}").contains(&ticket));
    let summary = manager.dispatch(&token, "session:read", None).unwrap();
    assert!(!format!("{summary:?}").contains(&token));
}

#[test]
fn absolute_lifetime_expires_even_with_recent_activity() {
    let clock = TestClock::new();
    let c = clock.clone();
    let sequence = AtomicU8::new(1);
    let time = TimeLimits {
        absolute: Duration::from_secs(8),
        ..limits()
    };
    let (manager, ticket) = SessionManager::create_with(
        Policy::new(ComparisonId::DemoA, &[Scope::SessionRead]),
        time,
        move || c.now(),
        move || Ok([sequence.fetch_add(1, Ordering::SeqCst); 32]),
    )
    .unwrap();
    let token = manager.redeem(&ticket.to_hex()).unwrap().to_hex();
    clock.advance(4);
    assert!(manager.dispatch(&token, "session:read", None).is_ok());
    clock.advance(3);
    assert!(manager.dispatch(&token, "session:read", None).is_ok());
    clock.advance(1);
    assert_eq!(
        manager.dispatch(&token, "session:read", None),
        Err(Error::Denied)
    );
    assert_eq!(manager.poll(), Ok(Some(EndReason::AbsoluteLifetime)));
}

#[test]
fn equal_random_credentials_are_rejected() {
    let (manager, ticket) = SessionManager::create_with(
        Policy::new(ComparisonId::DemoA, &[Scope::SessionRead]),
        limits(),
        Instant::now,
        || Ok([1; 32]),
    )
    .unwrap();
    assert!(matches!(
        manager.redeem(&ticket.to_hex()),
        Err(Error::CredentialUnavailable)
    ));
    assert_eq!(manager.poll(), Ok(Some(EndReason::CredentialFailure)));
}

#[test]
fn credentials_authorize_only_their_issuing_invocation() {
    let policy = || Policy::new(ComparisonId::DemoA, &[Scope::DiffRead]);
    let (a, a_ticket) = SessionManager::create(policy(), TimeLimits::default()).unwrap();
    let (b, b_ticket) = SessionManager::create(policy(), TimeLimits::default()).unwrap();
    let a_ticket = a_ticket.to_hex();
    let b_ticket = b_ticket.to_hex();
    assert!(matches!(a.redeem(&b_ticket), Err(Error::Denied)));
    assert!(matches!(b.redeem(&a_ticket), Err(Error::Denied)));

    let a_token = a.redeem(&a_ticket).unwrap().to_hex();
    let b_token = b.redeem(&b_ticket).unwrap().to_hex();
    assert!(matches!(a.redeem(&a_ticket), Err(Error::Denied)));
    assert!(matches!(b.redeem(&b_ticket), Err(Error::Denied)));

    // Both invocations have the same policy, so only credential ownership
    // distinguishes these requests (SR-02, SR-06, SR-10).
    for (manager, own, other) in [(&a, &a_token, &b_token), (&b, &b_token, &a_token)] {
        assert_eq!(
            manager.dispatch(other, "diff:read", Some("demo-a")),
            Err(Error::Denied)
        );
        assert!(matches!(
            manager.dispatch(own, "diff:read", Some("demo-a")),
            Ok(Response::Comparison {
                id: ComparisonId::DemoA,
                ..
            })
        ));
    }
}
