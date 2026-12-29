//! The code that a visitor types before the ticket is redeemed (`--confirm`, ADR
//! 0041). Only a build with `--public` has this.
use super::*;

const DIGITS: usize = 6;
const CODES: u32 = 1_000_000;
/// The largest multiple of `CODES` that fits. A random number from here on would
/// make some codes more likely than others.
const FAIR: u32 = u32::MAX - u32::MAX % CODES;
const ATTEMPTS: u8 = 5;

/// Six decimal digits, as ASCII. Expose only on the terminal.
pub struct Code([u8; DIGITS]);

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted code>")
    }
}

impl Code {
    /// Accepts one spelling: exactly six ASCII digits.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = <[u8; DIGITS]>::try_from(text.as_bytes()).ok()?;
        digits
            .iter()
            .all(u8::is_ascii_digit)
            .then_some(Self(digits))
    }

    /// The first of the eight numbers in `bytes` that is fair, as a code. All of
    /// them are unfair less than once in 10^29 times.
    fn from_random(bytes: [u8; CREDENTIAL_BYTES]) -> Option<Self> {
        let numbers = bytes.as_chunks::<4>().0.iter();
        let fair = numbers
            .map(|bytes| u32::from_le_bytes(*bytes))
            .find(|number| *number < FAIR)?;
        Self::parse(&format!("{:06}", fair % CODES))
    }

    pub fn digits(&self) -> String {
        self.0.iter().copied().map(char::from).collect()
    }
}

/// What a session that waits for its ticket also asks for.
pub(super) struct Confirmation {
    code: Code,
    /// How many wrong codes are left, for the session and not for a page.
    left: u8,
}

impl Confirmation {
    /// Whether `presented` is the code. A wrong code uses up an attempt, and none
    /// uses nothing. The caller holds the lifecycle lock and has checked the ticket.
    pub(super) fn check(&mut self, presented: Option<&Code>) -> Result<(), Error> {
        if let Some(presented) = presented {
            if bool::from(self.code.0.ct_eq(&presented.0)) {
                return Ok(());
            }
            self.left = self.left.saturating_sub(1);
        }
        Err(Error::CodeNeeded { left: self.left })
    }
}

impl Lifecycle {
    /// Ask for a new code with the ticket from now on. This is for launch code,
    /// before anybody can reach the session.
    pub(super) fn require_code(&self) -> Result<Code, Error> {
        let mut state = self.lock()?;
        self.expire(&mut state, (self.clock)());
        let State::Pending { confirmation, .. } = &mut *state else {
            return Err(Error::Denied);
        };
        let Some(code) = (self.random)().ok().and_then(Code::from_random) else {
            self.terminate(&mut state, EndReason::CredentialFailure);
            return Err(Error::CredentialUnavailable);
        };
        let shown = Code(code.0);
        *confirmation = Some(Confirmation {
            code,
            left: ATTEMPTS,
        });
        Ok(shown)
    }

    /// Whether the session still waits for a code.
    pub(super) fn requires_code(&self) -> bool {
        self.lock().is_ok_and(|state| {
            matches!(
                *state,
                State::Pending {
                    confirmation: Some(_),
                    ..
                }
            )
        })
    }
}

#[cfg(test)]
mod tests;
