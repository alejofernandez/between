//! One invocation's in-memory authority. Transport code must use the dispatcher.
use std::fmt;
use std::sync::{Mutex, MutexGuard};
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

    fn synthetic_text(self) -> &'static str {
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
}

#[derive(Debug, Eq, PartialEq, Clone, Copy)]
pub enum Error {
    InvalidDuration,
    CredentialUnavailable,
    Denied,
    Unavailable,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidDuration => "invalid session duration",
            Self::CredentialUnavailable => "credential generation unavailable",
            Self::Denied => "request denied",
            Self::Unavailable => "session unavailable",
        })
    }
}

impl std::error::Error for Error {}

/// Expose only when delivering a ticket or a redemption response.
pub struct Credential([u8; CREDENTIAL_BYTES]);

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted credential>")
    }
}

impl Credential {
    pub fn to_hex(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut text = String::with_capacity(CREDENTIAL_BYTES * 2);
        for byte in self.0 {
            text.push(char::from(HEX[usize::from(byte >> 4)]));
            text.push(char::from(HEX[usize::from(byte & 15)]));
        }
        text
    }

    fn matches(&self, text: &str) -> bool {
        fn nibble(byte: u8) -> Option<u8> {
            match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                _ => None,
            }
        }

        if text.len() != CREDENTIAL_BYTES * 2 {
            return false;
        }
        let mut decoded = [0; CREDENTIAL_BYTES];
        for (pair, output) in text.as_bytes().chunks_exact(2).zip(&mut decoded) {
            let (Some(high), Some(low)) = (nibble(pair[0]), nibble(pair[1])) else {
                return false;
            };
            *output = (high << 4) | low;
        }
        bool::from(self.0.ct_eq(&decoded))
    }
}

enum State {
    Pending {
        ticket: Credential,
        deadline: Instant,
    },
    Active {
        token: Credential,
        absolute: Instant,
        idle: Instant,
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

type RandomSource = dyn Fn() -> Result<[u8; CREDENTIAL_BYTES], Error> + Send + Sync;

/// State transitions and protected reads happen while holding the same lock.
/// A poisoned lock denies subsequent requests.
pub struct SessionManager {
    policy: Policy,
    limits: TimeLimits,
    state: Mutex<State>,
    clock: Box<dyn Fn() -> Instant + Send + Sync>,
    random: Box<RandomSource>,
}

impl SessionManager {
    pub fn create(policy: Policy, limits: TimeLimits) -> Result<(Self, Credential), Error> {
        Self::create_with(policy, limits, Instant::now, || {
            let mut bytes = [0; CREDENTIAL_BYTES];
            getrandom::fill(&mut bytes).map_err(|_| Error::CredentialUnavailable)?;
            Ok(bytes)
        })
    }

    // Private seams allow deterministic clock and entropy-failure tests.
    fn create_with(
        policy: Policy,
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
                policy,
                limits,
                state: Mutex::new(State::Pending {
                    ticket: Credential(bytes),
                    deadline,
                }),
                clock: Box::new(clock),
                random: Box::new(random),
            },
            Credential(bytes),
        ))
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, Error> {
        self.state.lock().map_err(|_| Error::Unavailable)
    }

    pub fn redeem(&self, presented: &str) -> Result<Credential, Error> {
        let mut state = self.lock()?;
        state.expire((self.clock)());
        let State::Pending { ticket, .. } = &*state else {
            return Err(Error::Denied);
        };
        if !ticket.matches(presented) {
            return Err(Error::Denied);
        }
        let bytes = match (self.random)() {
            Ok(bytes) if !bool::from(ticket.0.ct_eq(&bytes)) => bytes,
            _ => {
                *state = State::Terminal(EndReason::CredentialFailure);
                return Err(Error::CredentialUnavailable);
            }
        };
        let now = (self.clock)();
        state.expire(now);
        if !matches!(*state, State::Pending { .. }) {
            return Err(Error::Denied);
        }
        let (Some(absolute), Some(idle)) = (
            now.checked_add(self.limits.absolute),
            now.checked_add(self.limits.idle),
        ) else {
            *state = State::Terminal(EndReason::InvalidDeadline);
            return Err(Error::InvalidDuration);
        };
        *state = State::Active {
            token: Credential(bytes),
            absolute,
            idle,
        };
        Ok(Credential(bytes))
    }

    /// Validate the presented credential, operation and resource before returning
    /// synthetic data. Only a successful protected operation renews inactivity.
    pub fn dispatch(
        &self,
        presented: &str,
        operation: &str,
        resource: Option<&str>,
    ) -> Result<Response, Error> {
        let mut state = self.lock()?;
        state.expire((self.clock)());
        let State::Active { token, .. } = &*state else {
            return Err(Error::Denied);
        };
        if !token.matches(presented) {
            return Err(Error::Denied);
        }
        let response = self.policy.authorize(operation, resource)?;
        let now = (self.clock)();
        state.expire(now);
        let State::Active { idle, .. } = &mut *state else {
            return Err(Error::Denied);
        };
        let Some(deadline) = now.checked_add(self.limits.idle) else {
            *state = State::Terminal(EndReason::InvalidDeadline);
            return Err(Error::InvalidDuration);
        };
        *idle = deadline;
        Ok(response)
    }

    /// Observe termination without renewing the idle deadline.
    pub fn poll(&self) -> Result<Option<EndReason>, Error> {
        let mut state = self.lock()?;
        state.expire((self.clock)());
        match *state {
            State::Terminal(reason) => Ok(Some(reason)),
            _ => Ok(None),
        }
    }

    pub fn revoke(&self) -> Result<EndReason, Error> {
        let mut state = self.lock()?;
        state.expire((self.clock)());
        if let State::Terminal(reason) = *state {
            return Ok(reason);
        }
        *state = State::Terminal(EndReason::Revoked);
        Ok(EndReason::Revoked)
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
