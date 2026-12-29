//! US-061; SR-03, SR-05, SR-43. All codes and tickets are synthetic.
use super::*;
use crate::session::device_key::fixture::Browser;
use std::sync::{
    Arc, Barrier, Mutex,
    atomic::{AtomicU8, AtomicUsize},
};

/// The second random value has only the byte 2, which is 0x02020202.
const CODE: &str = "686018";
const WRONG: &str = "000000";

struct Session {
    manager: Arc<SessionManager>,
    ticket: String,
    clock: Arc<Mutex<Instant>>,
    /// The number of the random value that fails, counted from 1.
    failing: Arc<AtomicUsize>,
}

impl Session {
    fn new() -> Self {
        let clock = Arc::new(Mutex::new(Instant::now()));
        let failing = Arc::new(AtomicUsize::new(usize::MAX));
        let (now, fails) = (Arc::clone(&clock), Arc::clone(&failing));
        let sequence = AtomicU8::new(1);
        let (manager, ticket) = SessionManager::create_with(
            Policy::new(ComparisonId::DemoA, &[Scope::SessionRead]),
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
            clock,
            failing,
        }
    }

    fn asking() -> Self {
        let session = Self::new();
        let code = session.manager.shared().require_code().unwrap();
        assert_eq!(code.digits(), CODE);
        session
    }

    fn redeem(&self, ticket: &str, code: Option<&str>) -> Result<String, Error> {
        let code = code.map(|code| Code::parse(code).unwrap());
        let token = self.manager.shared().redeem(ticket, None, code.as_ref());
        token.map(|token| token.to_hex())
    }

    fn try_code(&self, code: &str) -> Result<String, Error> {
        self.redeem(&self.ticket, Some(code))
    }

    fn advance(&self, seconds: u64) {
        *self.clock.lock().unwrap() += Duration::from_secs(seconds);
    }
}

const fn needed<T>(left: u8) -> Result<T, Error> {
    Err(Error::CodeNeeded { left })
}

#[test]
fn a_code_is_six_digits_and_every_code_is_equally_likely() {
    fn from(numbers: &[u32]) -> Option<String> {
        let mut bytes = [0xff; CREDENTIAL_BYTES];
        for (number, place) in numbers.iter().zip(bytes.as_chunks_mut::<4>().0) {
            *place = number.to_le_bytes();
        }
        Code::from_random(bytes).map(|code| code.digits())
    }
    assert_eq!(FAIR, 4_294_000_000);
    for (numbers, code) in [
        (&[0][..], "000000"),
        (&[42], "000042"),
        (&[999_999], "999999"),
        (&[1_000_000], "000000"),
        (&[FAIR - 1], "999999"),
        // These would come out as 0 and 967,295, once more often than the rest.
        (&[FAIR, 7], "000007"),
        (&[u32::MAX, u32::MAX, 12_345], "012345"),
        (&[FAIR, FAIR, FAIR, FAIR, FAIR, FAIR, FAIR, 8], "000008"),
    ] {
        assert_eq!(from(numbers).as_deref(), Some(code));
    }
    assert_eq!(from(&[]), None, "no fair number");
    for text in [
        "", "12345", "1234567", "12345a", " 12345", "123 456", "+12345", "-12345", "12345\n",
        "١٢٣", "１２",
    ] {
        assert!(Code::parse(text).is_none(), "{text:?}");
    }
}

#[test]
fn nothing_that_holds_a_code_shows_it() {
    let code = Code::parse("012345").unwrap();
    assert_eq!(
        format!("{code:?} {:?}", Some(&code)),
        "<redacted code> Some(<redacted code>)"
    );
    let error = Error::CodeNeeded { left: 4 };
    assert_eq!(
        format!("{error} {error:?}"),
        "code needed CodeNeeded { left: 4 }"
    );
}

#[test]
fn only_a_wrong_code_uses_an_attempt_and_the_last_one_can_be_right() {
    let session = Session::asking();
    for _ in 0..10 {
        assert_eq!(session.redeem(&session.ticket, None), needed(5));
    }
    for left in [4, 3, 2, 1] {
        assert_eq!(session.try_code(WRONG), needed(left));
        assert_eq!(session.redeem(&session.ticket, None), needed(left));
        assert_eq!(session.manager.redeemed(), Ok(false));
    }
    let token = session.try_code(CODE).unwrap();
    assert!(
        session
            .manager
            .dispatch(&token, "session:read", None)
            .is_ok()
    );
    // Used up, with and without the code.
    assert_eq!(session.try_code(CODE), Err(Error::Denied));
    assert_eq!(session.redeem(&session.ticket, None), Err(Error::Denied));
}

#[test]
fn the_fifth_wrong_code_ends_the_session_with_its_own_reason() {
    let session = Session::asking();
    for left in [4, 3, 2, 1, 0] {
        assert_eq!(session.manager.poll(), Ok(None));
        assert_eq!(session.try_code(WRONG), needed(left));
    }
    assert_eq!(session.manager.poll(), Ok(Some(EndReason::WrongCodes)));
    assert!(session.manager.lifecycle.cancelled.load(Ordering::Acquire));
    assert_eq!(session.try_code(CODE), Err(Error::Denied));
    assert!(
        !session
            .manager
            .shared()
            .proves(Proof::Ticket(&session.ticket))
    );
    assert_eq!(session.manager.revoke(), Ok(EndReason::WrongCodes));
}

#[test]
fn a_code_without_the_ticket_says_and_uses_nothing() {
    let session = Session::asking();
    let wrong = "0".repeat(64);
    for ticket in [wrong.as_str(), "", CODE, &session.ticket[1..]] {
        for code in [None, Some(WRONG), Some(CODE)] {
            for _ in 0..6 {
                assert_eq!(session.redeem(ticket, code), Err(Error::Denied));
            }
        }
    }
    assert_eq!(session.redeem(&session.ticket, None), needed(5));
}

#[test]
fn parallel_wrong_codes_get_no_additional_attempts() {
    const PAGES: usize = 32;
    for _ in 0..50 {
        let session = Session::asking();
        let barrier = Barrier::new(PAGES);
        let mut lefts = std::thread::scope(|scope| {
            let pages: Vec<_> = (0..PAGES)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        session.try_code(WRONG)
                    })
                })
                .collect();
            let answers = pages.into_iter().map(|page| page.join().unwrap());
            answers
                .filter_map(|answer| match answer {
                    Err(Error::CodeNeeded { left }) => Some(left),
                    Err(Error::Denied) => None,
                    other => panic!("unexpected answer {}", other.is_ok()),
                })
                .collect::<Vec<_>>()
        });
        lefts.sort_unstable();
        assert_eq!(lefts, [0, 1, 2, 3, 4]);
        assert_eq!(session.manager.poll(), Ok(Some(EndReason::WrongCodes)));
    }
}

#[test]
fn parallel_right_codes_give_one_token() {
    for _ in 0..50 {
        let session = Session::asking();
        let barrier = Barrier::new(8);
        let tokens = std::thread::scope(|scope| {
            let pages: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        session.try_code(CODE).is_ok()
                    })
                })
                .collect();
            let answers = pages.into_iter().map(|page| page.join().unwrap());
            answers.filter(|opened| *opened).count()
        });
        assert_eq!(tokens, 1);
    }
}

#[test]
fn the_time_of_the_ticket_is_the_time_of_the_code() {
    let session = Session::asking();
    session.advance(9);
    assert_eq!(session.try_code(WRONG), needed(4));
    session.advance(1);
    assert_eq!(session.try_code(CODE), Err(Error::Denied));
    assert_eq!(session.manager.poll(), Ok(Some(EndReason::TicketExpired)));

    // The time of the session starts with the code and not with the link.
    let session = Session::asking();
    session.advance(9);
    let token = session.try_code(CODE).unwrap();
    session.advance(59);
    assert!(
        session
            .manager
            .dispatch(&token, "session:read", None)
            .is_ok()
    );
}

#[test]
fn a_random_source_that_fails_ends_the_session() {
    let session = Session::new();
    session.failing.store(2, Ordering::SeqCst);
    let code = session.manager.shared().require_code();
    assert_eq!(code.err(), Some(Error::CredentialUnavailable));
    let ended = Ok(Some(EndReason::CredentialFailure));
    assert_eq!(session.manager.poll(), ended);
    assert_eq!(session.redeem(&session.ticket, None), Err(Error::Denied));
}

#[test]
fn a_code_is_asked_for_only_before_the_ticket_is_used() {
    let session = Session::new();
    assert!(!session.manager.shared().requires_code());
    session.redeem(&session.ticket, None).unwrap();
    let late = session.manager.shared().require_code();
    assert_eq!(late.err(), Some(Error::Denied));
    let session = Session::asking();
    assert!(session.manager.shared().requires_code());
    // The way of a local session has no code, so it never opens this one.
    let local = session.manager.redeem(&session.ticket);
    assert_eq!(local.err(), Some(Error::CodeNeeded { left: 5 }));
}

#[test]
fn only_the_key_that_came_with_the_right_code_is_registered() {
    let session = Session::asking();
    let (guesser, visitor) = (Browser::new(), Browser::new());
    let worker = AtomicBool::new(false);
    let shared = session.manager.shared();
    let [wrong, right] = [WRONG, CODE].map(|code| Code::parse(code).unwrap());
    let refused = shared.redeem(&session.ticket, Some(guesser.device()), Some(&wrong));
    assert_eq!(refused.err(), Some(Error::CodeNeeded { left: 4 }));
    assert!(shared.challenge(&guesser.key(), &worker).is_err());
    let token = shared.redeem(&session.ticket, Some(visitor.device()), Some(&right));
    assert!(token.is_ok());
    assert!(shared.challenge(&guesser.key(), &worker).is_err());
    assert!(shared.challenge(&visitor.key(), &worker).is_ok());
}
