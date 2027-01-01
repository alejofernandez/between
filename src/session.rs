//! One invocation's in-memory authority. Transport code must use the dispatcher.
use std::fmt;
#[cfg(feature = "tunnel")]
use std::sync::atomic::AtomicU64;
use std::sync::{
    Mutex, MutexGuard,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

const CREDENTIAL_BYTES: usize = 32;

#[derive(Clone, Copy, Debug)]
pub struct TimeLimits {
    pub ticket: Duration,
    pub absolute: Duration,
    pub idle: Duration,
}

impl Default for TimeLimits {
    fn default() -> Self {
        Self {
            ticket: Duration::from_secs(60),
            absolute: Duration::from_secs(7200),
            idle: Duration::from_secs(900),
        }
    }
}

impl TimeLimits {
    fn validate(self, now: Instant) -> Result<(), Error> {
        for duration in [self.ticket, self.absolute, self.idle] {
            if duration.is_zero() || now.checked_add(duration).is_none() {
                return Err(Error::InvalidDuration);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope {
    SessionRead,
    DiffRead,
    ContextRead,
    DiffRefresh,
    /// Send the feedback of a review, once. Only `--review` grants it.
    ReviewSend,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComparisonId {
    DemoA,
    DemoB,
}

impl ComparisonId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DemoA => "demo-a",
            Self::DemoB => "demo-b",
        }
    }

    pub(crate) fn synthetic_text(self) -> &'static str {
        match self {
            Self::DemoA => "Synthetic comparison A: added greeting",
            Self::DemoB => "Synthetic comparison B: changed example count",
        }
    }
}

/// Created by trusted launch code and moved into the manager before issuance.
#[derive(Debug, Eq, PartialEq)]
pub struct Policy {
    comparison: ComparisonId,
    session_read: bool,
    diff_read: bool,
}

impl Policy {
    pub fn new(comparison: ComparisonId, scopes: &[Scope]) -> Self {
        Self {
            comparison,
            session_read: scopes.contains(&Scope::SessionRead),
            diff_read: scopes.contains(&Scope::DiffRead),
        }
    }

    fn scopes(&self) -> Vec<Scope> {
        let mut scopes = Vec::new();
        if self.session_read {
            scopes.push(Scope::SessionRead);
        }
        if self.diff_read {
            scopes.push(Scope::DiffRead);
        }
        scopes
    }

    fn authorize(&self, operation: &str, resource: Option<&str>) -> Result<Response, Error> {
        match (operation, resource) {
            ("session:read", None) if self.session_read => Ok(Response::Session {
                comparison: self.comparison,
                scopes: self.scopes(),
            }),
            ("diff:read", Some(id)) if self.diff_read && id == self.comparison.as_str() => {
                Ok(Response::Comparison {
                    id: self.comparison,
                    text: self.comparison.synthetic_text(),
                })
            }
            _ => Err(Error::Denied),
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum Response {
    Session {
        comparison: ComparisonId,
        scopes: Vec<Scope>,
    },
    Comparison {
        id: ComparisonId,
        text: &'static str,
    },
}

/// Credential-free reasons for the later transport to stop the process.
#[derive(Debug, Eq, PartialEq, Clone, Copy)]
pub enum EndReason {
    TicketExpired,
    AbsoluteLifetime,
    IdleTimeout,
    Revoked,
    CredentialFailure,
    InvalidDeadline,
    /// The session took the feedback of the reviewer.
    FeedbackSent,
    /// Too many wrong requests to send feedback.
    RefusedFeedback,
    /// Every attempt to type the code was used up.
    #[cfg(feature = "tunnel")]
    WrongCodes,
}

#[derive(Debug, Eq, PartialEq, Clone, Copy)]
pub enum Error {
    InvalidDuration,
    CredentialUnavailable,
    Denied,
    /// A valid request to continue, while a request of the session still runs.
    #[cfg(feature = "tunnel")]
    Busy,
    /// The ticket is right, and the session also asks for its code.
    #[cfg(feature = "tunnel")]
    CodeNeeded {
        /// How many wrong codes are left. With 0, the session has ended.
        left: u8,
    },
    Unavailable,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidDuration => "invalid session duration",
            Self::CredentialUnavailable => "credential generation unavailable",
            Self::Denied => "request denied",
            #[cfg(feature = "tunnel")]
            Self::Busy => "session busy",
            #[cfg(feature = "tunnel")]
            Self::CodeNeeded { .. } => "code needed",
            Self::Unavailable => "session unavailable",
        })
    }
}

impl std::error::Error for Error {}

/// Expose only when delivering a ticket, a session token or a challenge.
pub struct Credential([u8; CREDENTIAL_BYTES]);

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted credential>")
    }
}

impl Credential {
    pub fn to_hex(&self) -> String {
        encode_hex(&self.0)
    }

    fn matches(&self, text: &str) -> bool {
        decode_hex::<CREDENTIAL_BYTES>(text)
            .is_some_and(|decoded| bool::from(self.0.ct_eq(&decoded)))
    }
}

/// Exactly `N` bytes as lowercase hexadecimal digits.
fn decode_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    fn nibble(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        }
    }

    if text.len() != N * 2 {
        return None;
    }
    let mut decoded = [0; N];
    for (pair, output) in text.as_bytes().as_chunks::<2>().0.iter().zip(&mut decoded) {
        *output = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(decoded)
}

enum State {
    Pending {
        ticket: Credential,
        deadline: Instant,
        /// Only a shared session with `--confirm` has one.
        #[cfg(feature = "tunnel")]
        confirmation: Option<confirmation::Confirmation>,
    },
    Active {
        token: Credential,
        absolute: Instant,
        idle: Instant,
        /// Only a shared session can have one.
        #[cfg(feature = "tunnel")]
        device: Option<device_key::Device>,
    },
    Terminal(EndReason),
}

impl State {
    fn expire(&mut self, now: Instant) {
        let reason = match self {
            Self::Pending { deadline, .. } if now >= *deadline => EndReason::TicketExpired,
            Self::Active { absolute, .. } if now >= *absolute => EndReason::AbsoluteLifetime,
            Self::Active { idle, .. } if now >= *idle => EndReason::IdleTimeout,
            _ => return,
        };
        *self = Self::Terminal(reason);
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        text.push(char::from(HEX[usize::from(byte >> 4)]));
        text.push(char::from(HEX[usize::from(byte & 15)]));
    }
    text
}

type RandomSource = dyn Fn() -> Result<[u8; CREDENTIAL_BYTES], Error> + Send + Sync;

fn random_bytes<const N: usize>() -> Result<[u8; N], Error> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| Error::CredentialUnavailable)?;
    Ok(bytes)
}

/// The ticket and active-session lifecycle shared by both session managers.
/// The cancellation flag is monotonic for this invocation.
struct Lifecycle {
    limits: TimeLimits,
    state: Mutex<State>,
    clock: Box<dyn Fn() -> Instant + Send + Sync>,
    random: Box<RandomSource>,
    cancelled: AtomicBool,
    /// How often a page continued the session with its device key.
    #[cfg(feature = "tunnel")]
    continued: AtomicU64,
}

impl Lifecycle {
    fn create_with(
        limits: TimeLimits,
        clock: impl Fn() -> Instant + Send + Sync + 'static,
        random: impl Fn() -> Result<[u8; CREDENTIAL_BYTES], Error> + Send + Sync + 'static,
    ) -> Result<(Self, Credential), Error> {
        limits.validate(clock())?;
        let bytes = random()?;
        let now = clock();
        limits.validate(now)?;
        let deadline = now
            .checked_add(limits.ticket)
            .ok_or(Error::InvalidDuration)?;
        Ok((
            Self {
                limits,
                state: Mutex::new(State::Pending {
                    ticket: Credential(bytes),
                    deadline,
                    #[cfg(feature = "tunnel")]
                    confirmation: None,
                }),
                clock: Box::new(clock),
                random: Box::new(random),
                cancelled: AtomicBool::new(false),
                #[cfg(feature = "tunnel")]
                continued: AtomicU64::new(0),
            },
            Credential(bytes),
        ))
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, Error> {
        self.state.lock().map_err(|_| {
            self.cancelled.store(true, Ordering::Release);
            Error::Unavailable
        })
    }

    fn expire(&self, state: &mut State, now: Instant) {
        state.expire(now);
        if matches!(state, State::Terminal(_)) {
            self.cancelled.store(true, Ordering::Release);
        }
    }

    fn terminate(&self, state: &mut State, reason: EndReason) {
        *state = State::Terminal(reason);
        self.cancelled.store(true, Ordering::Release);
    }

    /// For the terminal of the person who started Between. No reply tells this.
    fn redeemed(&self) -> Result<bool, Error> {
        Ok(matches!(*self.lock()?, State::Active { .. }))
    }

    fn redeem(&self, presented: &str) -> Result<Credential, Error> {
        self.redeem_with(
            presented,
            #[cfg(feature = "tunnel")]
            None,
            #[cfg(feature = "tunnel")]
            None,
        )
    }

    /// The ticket, the code and the attempt are one step under the lock.
    fn redeem_with(
        &self,
        presented: &str,
        #[cfg(feature = "tunnel")] key: Option<DeviceKey>,
        #[cfg(feature = "tunnel")] code: Option<&Code>,
    ) -> Result<Credential, Error> {
        let mut state = self.lock()?;
        self.expire(&mut state, (self.clock)());
        let State::Pending {
            ticket,
            #[cfg(feature = "tunnel")]
            confirmation,
            ..
        } = &mut *state
        else {
            return Err(Error::Denied);
        };
        if !ticket.matches(presented) {
            return Err(Error::Denied);
        }
        #[cfg(feature = "tunnel")]
        if let Some(confirmation) = confirmation
            && let Err(needed) = confirmation.check(code)
        {
            if needed == (Error::CodeNeeded { left: 0 }) {
                self.terminate(&mut state, EndReason::WrongCodes);
            }
            return Err(needed);
        }
        let bytes = match (self.random)() {
            Ok(bytes) if !bool::from(ticket.0.ct_eq(&bytes)) => bytes,
            _ => {
                self.terminate(&mut state, EndReason::CredentialFailure);
                return Err(Error::CredentialUnavailable);
            }
        };
        let now = (self.clock)();
        self.expire(&mut state, now);
        if !matches!(*state, State::Pending { .. }) {
            return Err(Error::Denied);
        }
        let (Some(absolute), Some(idle)) = (
            now.checked_add(self.limits.absolute),
            now.checked_add(self.limits.idle),
        ) else {
            self.terminate(&mut state, EndReason::InvalidDeadline);
            return Err(Error::InvalidDuration);
        };
        *state = State::Active {
            token: Credential(bytes),
            absolute,
            idle,
            #[cfg(feature = "tunnel")]
            device: key.map(device_key::Device::new),
        };
        Ok(Credential(bytes))
    }

    /// Whole seconds until the end of an active session, without the limit for
    /// inactivity.
    #[cfg(unix)]
    fn remaining(&self) -> Result<u64, Error> {
        let now = (self.clock)();
        match &*self.lock()? {
            State::Active { absolute, .. } => Ok(absolute.saturating_duration_since(now).as_secs()),
            _ => Err(Error::Denied),
        }
    }

    fn check_active(&self, state: &mut State, presented: &str, now: Instant) -> Result<(), Error> {
        self.expire(state, now);
        match state {
            State::Active { token, .. } if token.matches(presented) => Ok(()),
            _ => Err(Error::Denied),
        }
    }

    fn authenticate(&self, presented: &str) -> Result<MutexGuard<'_, State>, Error> {
        let mut state = self.lock()?;
        self.check_active(&mut state, presented, (self.clock)())?;
        Ok(state)
    }

    /// Take the only worker with the lifecycle locked. So a request either has
    /// it before the session continues in another page, or is refused after.
    fn reserve(&self, presented: &str, worker: &AtomicBool) -> Result<(), Error> {
        let _state = self.authenticate(presented)?;
        worker
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
            .map(|_| ())
            .map_err(|_| Error::Unavailable)
    }

    /// Check the session again, including failed operations, before delivering
    /// their outcomes. Only a successful operation renews the idle deadline.
    fn complete<T, E: From<Error>>(
        &self,
        state: &mut State,
        presented: &str,
        outcome: Result<T, E>,
    ) -> Result<T, E> {
        let now = (self.clock)();
        self.check_active(state, presented, now)?;
        let response = outcome?;
        let State::Active { idle, .. } = state else {
            return Err(Error::Denied.into());
        };
        let Some(deadline) = now.checked_add(self.limits.idle) else {
            self.terminate(state, EndReason::InvalidDeadline);
            return Err(Error::InvalidDuration.into());
        };
        *idle = deadline;
        Ok(response)
    }

    fn poll(&self) -> Result<Option<EndReason>, Error> {
        let mut state = self.lock()?;
        self.expire(&mut state, (self.clock)());
        match *state {
            State::Terminal(reason) => Ok(Some(reason)),
            _ => Ok(None),
        }
    }

    fn revoke(&self) -> Result<EndReason, Error> {
        let mut state = self.lock()?;
        self.expire(&mut state, (self.clock)());
        if let State::Terminal(reason) = *state {
            return Ok(reason);
        }
        self.terminate(&mut state, EndReason::Revoked);
        Ok(EndReason::Revoked)
    }
}

/// The synthetic manager owns the immutable demo data and its lifecycle. The
/// legacy summary API uses the lifecycle lock, while computed reads reserve a
/// single nonblocking worker without holding the lifecycle lock during work.
pub struct SessionManager {
    policy: Policy,
    lifecycle: Lifecycle,
    demo: demo_fixture::DemoSnapshot,
    demo_busy: AtomicBool,
}

impl SessionManager {
    pub fn create(policy: Policy, limits: TimeLimits) -> Result<(Self, Credential), Error> {
        Self::create_with(policy, limits, Instant::now, random_bytes)
    }

    // Private seams allow deterministic clock and entropy-failure tests.
    fn create_with(
        policy: Policy,
        limits: TimeLimits,
        clock: impl Fn() -> Instant + Send + Sync + 'static,
        random: impl Fn() -> Result<[u8; CREDENTIAL_BYTES], Error> + Send + Sync + 'static,
    ) -> Result<(Self, Credential), Error> {
        let demo = demo_fixture::DemoSnapshot::new(policy.comparison);
        let (lifecycle, ticket) = Lifecycle::create_with(limits, clock, random)?;
        Ok((
            Self {
                policy,
                lifecycle,
                demo,
                demo_busy: AtomicBool::new(false),
            },
            ticket,
        ))
    }

    pub fn redeem(&self, presented: &str) -> Result<Credential, Error> {
        self.lifecycle.redeem(presented)
    }

    /// Take `worker` for a request with this token, or refuse it.
    pub fn reserve(&self, presented: &str, worker: &AtomicBool) -> Result<(), Error> {
        self.lifecycle.reserve(presented, worker)
    }

    /// Validate the presented credential, operation and resource before returning
    /// synthetic data. Only a successful protected operation renews inactivity.
    pub fn dispatch(
        &self,
        presented: &str,
        operation: &str,
        resource: Option<&str>,
    ) -> Result<Response, Error> {
        let mut state = self.lifecycle.authenticate(presented)?;
        let response = self.policy.authorize(operation, resource)?;
        self.lifecycle.complete(&mut state, presented, Ok(response))
    }

    /// Observe termination without renewing the idle deadline.
    pub fn poll(&self) -> Result<Option<EndReason>, Error> {
        self.lifecycle.poll()
    }

    pub fn revoke(&self) -> Result<EndReason, Error> {
        self.lifecycle.revoke()
    }

    /// Whether the ticket was redeemed and the session is still active.
    pub fn redeemed(&self) -> Result<bool, Error> {
        self.lifecycle.redeemed()
    }
}

#[cfg(unix)]
mod allowance;
#[cfg(feature = "tunnel")]
mod confirmation;
#[cfg(feature = "tunnel")]
pub use confirmation::Code;
#[cfg(feature = "tunnel")]
pub(crate) mod device_key;
#[cfg(feature = "tunnel")]
pub use device_key::{DeviceKey, Proof, Shared};
mod demo_fixture;
mod demo_rpc;
mod diff_wire;
pub(crate) use demo_rpc::RpcRequest;
pub use demo_rpc::{DemoWork, RpcRequest as DemoRpcRequest};

#[cfg(unix)]
pub(crate) mod review;

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;

#[cfg(unix)]
mod repository_session;
#[cfg(unix)]
pub use repository_session::{
    Edge, EndpointNames, Reach, RefreshOutcome, RepositoryRequest, RepositoryResponse,
    RepositorySessionError, RepositorySessionManager, ReviewError,
};
