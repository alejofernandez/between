//! Continue a shared session with the device key of its page (ADR 0039). Only a
//! build with `--public` has this.
use super::*;
use ring::{agreement, rand::SystemRandom, signature};

/// An uncompressed point: `04`, x and y.
const KEY_BYTES: usize = 65;
/// r and s, each with 32 bytes, as WebCrypto writes them.
const SIGNATURE_BYTES: usize = 64;
const CHALLENGE_LIFETIME: Duration = Duration::from_secs(30);
/// The purpose of the signature. Another purpose or format needs another label.
const LABEL: &str = "between continue-session v1";

/// The public key that a page registers when it redeems the ticket. A valid
/// point of P-256. It is no secret, but it is not shown either.
#[derive(Clone, Copy)]
pub struct DeviceKey([u8; KEY_BYTES]);

impl fmt::Debug for DeviceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted device key>")
    }
}

impl DeviceKey {
    /// Accepts one spelling: 130 lowercase hexadecimal digits of an uncompressed
    /// point that is on the curve.
    pub fn parse(text: &str) -> Option<Self> {
        let bytes = decode_hex::<KEY_BYTES>(text)?;
        // `ring` checks a point only when it is used. A key agreement whose
        // result is dropped is its cheapest public use without a signature.
        let probe =
            agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &SystemRandom::new())
                .ok()?;
        let point = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, &bytes);
        agreement::agree_ephemeral(probe, &point, |_| ()).ok()?;
        Some(Self(bytes))
    }

    fn matches(&self, text: &str) -> bool {
        decode_hex::<KEY_BYTES>(text).is_some_and(|other| bool::from(self.0.ct_eq(&other)))
    }

    fn signed(&self, message: &str, signature: &str) -> bool {
        decode_hex::<SIGNATURE_BYTES>(signature).is_some_and(|signature| {
            signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, &self.0)
                .verify(message.as_bytes(), &signature)
                .is_ok()
        })
    }
}

/// The key of an active session, and the latest challenge for it.
pub(super) struct Device {
    key: DeviceKey,
    challenge: Option<(Credential, Instant)>,
}

impl Device {
    pub(super) fn new(key: DeviceKey) -> Self {
        Self {
            key,
            challenge: None,
        }
    }
}

/// What the page signs, as UTF-8: three lines, without a line feed at the end.
/// Neither an origin nor hexadecimal digits can contain a line feed.
fn signed_text(origin: &str, challenge: &Credential) -> String {
    format!("{LABEL}\n{origin}\n{}", challenge.to_hex())
}

impl Lifecycle {
    /// A challenge for the key of the active session. It replaces the one before.
    /// Like the exchange below, it changes no deadline and is no activity.
    fn challenge(&self, key: &str, busy: impl FnOnce() -> bool) -> Result<Credential, Error> {
        let mut state = self.lock()?;
        self.expire(&mut state, (self.clock)());
        let State::Active {
            device: Some(device),
            ..
        } = &mut *state
        else {
            return Err(Error::Denied);
        };
        if !device.key.matches(key) {
            return Err(Error::Denied);
        }
        if busy() {
            return Err(Error::Busy);
        }
        let Ok(bytes) = (self.random)() else {
            self.terminate(&mut state, EndReason::CredentialFailure);
            return Err(Error::CredentialUnavailable);
        };
        let Some(deadline) = (self.clock)().checked_add(CHALLENGE_LIFETIME) else {
            self.terminate(&mut state, EndReason::InvalidDeadline);
            return Err(Error::InvalidDuration);
        };
        device.challenge = Some((Credential(bytes), deadline));
        Ok(Credential(bytes))
    }

    /// Exchange a signature of the registered `key` for a new token, which replaces
    /// the old one at once.
    /// Running work checks its own token again before its result is delivered.
    /// `origin` is the one of the server. `busy` is asked only for a correct
    /// signature, and nothing changes when it says yes. Another key does not use
    /// up the challenge, so a stranger who only knows the address cannot.
    fn proceed(
        &self,
        key: &str,
        signature: &str,
        origin: &str,
        busy: impl FnOnce() -> bool,
    ) -> Result<Credential, Error> {
        let mut state = self.lock()?;
        let now = (self.clock)();
        self.expire(&mut state, now);
        let State::Active {
            device: Some(device),
            token,
            ..
        } = &mut *state
        else {
            return Err(Error::Denied);
        };
        if !device.key.matches(key) {
            return Err(Error::Denied);
        }
        // Taken here, so every way out but the busy one uses it up.
        let Some((challenge, deadline)) = device.challenge.take() else {
            return Err(Error::Denied);
        };
        if now >= deadline
            || !device
                .key
                .signed(&signed_text(origin, &challenge), signature)
        {
            return Err(Error::Denied);
        }
        if busy() {
            device.challenge = Some((challenge, deadline));
            return Err(Error::Busy);
        }
        let bytes = match (self.random)() {
            Ok(bytes) if !bool::from(token.0.ct_eq(&bytes)) => bytes,
            _ => {
                self.terminate(&mut state, EndReason::CredentialFailure);
                return Err(Error::CredentialUnavailable);
            }
        };
        *token = Credential(bytes);
        self.continued.fetch_add(1, Ordering::Relaxed);
        Ok(Credential(bytes))
    }
}

/// What a request presents in its headers, before its body is read.
#[derive(Clone, Copy)]
pub enum Proof<'a> {
    Ticket(&'a str),
    Key(&'a str),
    Token(&'a str),
}

impl fmt::Debug for Proof<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted proof>")
    }
}

/// What a shared session can do besides reading. A local session has no way here.
pub struct Shared<'a> {
    lifecycle: &'a Lifecycle,
    /// The demo reserves its own work first, also with the lifecycle locked.
    demo: Option<&'a AtomicBool>,
}

impl Shared<'_> {
    /// Ask for a code with the ticket. The terminal shows it.
    pub fn require_code(&self) -> Result<Code, Error> {
        self.lifecycle.require_code()
    }

    /// Whether the session waits for a code.
    pub fn requires_code(&self) -> bool {
        self.lifecycle.requires_code()
    }

    /// Redeem the ticket, with `code` if the session asks for one, and register
    /// `key` for the session.
    pub fn redeem(
        &self,
        presented: &str,
        key: Option<DeviceKey>,
        code: Option<&Code>,
    ) -> Result<Credential, Error> {
        self.lifecycle.redeem_with(presented, key, code)
    }

    /// A challenge for the registered key. `worker` tells if a request runs.
    pub fn challenge(&self, key: &str, worker: &AtomicBool) -> Result<Credential, Error> {
        self.lifecycle.challenge(key, || self.busy(worker))
    }

    /// A new token for a signature of the latest challenge by the registered key.
    pub fn proceed(
        &self,
        key: &str,
        signature: &str,
        origin: &str,
        worker: &AtomicBool,
    ) -> Result<Credential, Error> {
        self.lifecycle
            .proceed(key, signature, origin, || self.busy(worker))
    }

    /// Whether the session would now accept `proof`. This changes nothing: it uses
    /// up nothing, renews nothing and does not end a session whose time is over.
    /// It is no authorization, because the state can change before the body is there.
    pub fn proves(&self, proof: Proof<'_>) -> bool {
        let Ok(state) = self.lifecycle.lock() else {
            return false;
        };
        let now = (self.lifecycle.clock)();
        match (&*state, proof) {
            (
                State::Pending {
                    ticket, deadline, ..
                },
                Proof::Ticket(text),
            ) => now < *deadline && ticket.matches(text),
            (
                State::Active {
                    token,
                    absolute,
                    idle,
                    device,
                },
                Proof::Key(_) | Proof::Token(_),
            ) if now < *absolute && now < *idle => match proof {
                Proof::Token(text) => token.matches(text),
                Proof::Key(text) => device
                    .as_ref()
                    .is_some_and(|device| device.key.matches(text)),
                Proof::Ticket(_) => false,
            },
            _ => false,
        }
    }

    /// How often the session continued, for the terminal. No reply tells this.
    pub fn continued(&self) -> u64 {
        self.lifecycle.continued.load(Ordering::Relaxed)
    }

    fn busy(&self, worker: &AtomicBool) -> bool {
        worker.load(Ordering::Acquire) || self.demo.is_some_and(|demo| demo.load(Ordering::Acquire))
    }
}

impl SessionManager {
    pub fn shared(&self) -> Shared<'_> {
        Shared {
            lifecycle: &self.lifecycle,
            demo: Some(&self.demo_busy),
        }
    }
}

#[cfg(unix)]
impl RepositorySessionManager {
    pub fn shared(&self) -> Shared<'_> {
        Shared {
            lifecycle: self.lifecycle(),
            demo: None,
        }
    }
}

#[cfg(test)]
pub(crate) mod fixture;
#[cfg(test)]
mod tests;
