//! The session routes of a page that came through the tunnel (ADR 0039). A local
//! session has only the redemption, without a key.
use super::{Backend, REDEEM, RedeemReply, Reply, Server, error, json_reply};
use super::{REVIEW, RPC, single_header};
use crate::session::{Code, Credential, DeviceKey, Error, Proof, Shared};
use hyper::header::AUTHORIZATION;
use hyper::{HeaderMap, StatusCode};
use serde::{Deserialize, Deserializer, Serialize};

const CHALLENGE: &str = "/api/session/challenge";
const CONTINUE: &str = "/api/session/continue";

/// The routes that only a shared session has.
pub(super) fn is_route(path: &str) -> bool {
    [CHALLENGE, CONTINUE].contains(&path)
}

/// The same routes for the policy of the host page.
pub(super) fn connect_sources(origin: &str) -> String {
    format!(" {origin}{CHALLENGE} {origin}{CONTINUE}")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RedeemRequest {
    ticket: String,
    /// The field is left out when the page has no key. It is never `null`.
    #[serde(default, deserialize_with = "present")]
    key: Option<String>,
    /// Only in a session that asks for a code. It is never `null` either.
    #[serde(default, deserialize_with = "present")]
    code: Option<String>,
}

/// The answer to the right ticket without the right code. It is not an error, and
/// it says nothing about the comparison.
#[derive(Serialize)]
struct CodeNeededReply {
    #[serde(rename = "attemptsLeft")]
    attempts_left: u8,
}

fn present<'a, D: Deserializer<'a>>(field: D) -> Result<Option<String>, D::Error> {
    String::deserialize(field).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChallengeRequest {
    key: String,
}

#[derive(Serialize)]
struct ChallengeReply {
    challenge: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContinueRequest {
    key: String,
    signature: String,
}

impl Backend {
    pub(super) fn shared(&self) -> Shared<'_> {
        match self {
            Self::Demo(manager) => manager.shared(),
            #[cfg(unix)]
            Self::Repository(manager) => manager.shared(),
        }
    }
}

impl Server {
    /// Whether the headers prove that this request may take time: with the unused
    /// ticket, the registered key or the current token, each for its own routes.
    /// This only filters, so that a request without proof cannot make Between
    /// wait. What the body presents is checked again when it is there.
    pub(super) fn proves(&self, path: &str, headers: &HeaderMap) -> bool {
        let Some(value) = single_header(headers, AUTHORIZATION) else {
            return false;
        };
        let proof = match path {
            RPC => value.strip_prefix("Bearer ").map(Proof::Token),
            // The scope too, so that a session for reading never waits here.
            REVIEW if self.sessions.is_review() => value.strip_prefix("Bearer ").map(Proof::Token),
            REDEEM => value.strip_prefix("Ticket ").map(Proof::Ticket),
            CHALLENGE | CONTINUE => value.strip_prefix("Key ").map(Proof::Key),
            _ => None,
        };
        proof.is_some_and(|proof| self.sessions.shared().proves(proof))
    }

    /// Answer a request that passed the checks that all routes share.
    pub(super) fn shared_session(&self, path: &str, body: &[u8]) -> Reply {
        let shared = self.sessions.shared();
        match path {
            REDEEM => {
                let Ok(RedeemRequest { ticket, key, code }) = serde_json::from_slice(body) else {
                    return error(StatusCode::BAD_REQUEST);
                };
                // Before the ticket is looked at, so a malformed key never uses it.
                let key = match key.as_deref().map(DeviceKey::parse) {
                    None => None,
                    Some(Some(key)) => Some(key),
                    Some(None) => return error(StatusCode::BAD_REQUEST),
                };
                // Without `--confirm` this is an unknown field. A malformed code uses
                // no attempt.
                let code = match code.as_deref().map(Code::parse) {
                    None => None,
                    Some(Some(code)) if self.confirm => Some(code),
                    Some(_) => return error(StatusCode::BAD_REQUEST),
                };
                match shared.redeem(&ticket, key, code.as_ref()) {
                    Err(Error::CodeNeeded { left }) => json_reply(&CodeNeededReply {
                        attempts_left: left,
                    }),
                    result => token(result),
                }
            }
            CHALLENGE => {
                let Ok(ChallengeRequest { key }) = serde_json::from_slice(body) else {
                    return error(StatusCode::BAD_REQUEST);
                };
                reply(shared.challenge(&key, &self.busy), |challenge| {
                    ChallengeReply {
                        challenge: challenge.to_hex(),
                    }
                })
            }
            CONTINUE => {
                let Ok(ContinueRequest { key, signature }) = serde_json::from_slice(body) else {
                    return error(StatusCode::BAD_REQUEST);
                };
                token(shared.proceed(&key, &signature, &self.origin, &self.busy))
            }
            _ => error(StatusCode::NOT_FOUND),
        }
    }
}

fn token(result: Result<Credential, Error>) -> Reply {
    reply(result, |token| RedeemReply {
        token: token.to_hex(),
    })
}

/// Only a request that is otherwise valid learns that the session is busy.
fn reply<T: Serialize>(
    result: Result<Credential, Error>,
    body: impl FnOnce(Credential) -> T,
) -> Reply {
    match result {
        Ok(credential) => json_reply(&body(credential)),
        Err(Error::Busy) => error(StatusCode::SERVICE_UNAVAILABLE),
        Err(_) => error(StatusCode::FORBIDDEN),
    }
}
