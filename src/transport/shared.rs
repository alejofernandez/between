//! The session routes of a page that came through the tunnel (ADR 0039). A local
//! session has only the redemption, without a key.
use super::{Backend, REDEEM, RedeemReply, Reply, Server, error, json_reply};
use crate::session::{Credential, DeviceKey, Error, Shared};
use hyper::StatusCode;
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
    /// Answer a request that passed the checks that all routes share.
    pub(super) fn shared_session(&self, path: &str, body: &[u8]) -> Reply {
        let shared = self.sessions.shared();
        match path {
            REDEEM => {
                let Ok(RedeemRequest { ticket, key }) = serde_json::from_slice(body) else {
                    return error(StatusCode::BAD_REQUEST);
                };
                // Before the ticket is looked at, so a malformed key never uses it.
                let key = match key.as_deref().map(DeviceKey::parse) {
                    None => None,
                    Some(Some(key)) => Some(key),
                    Some(None) => return error(StatusCode::BAD_REQUEST),
                };
                token(shared.redeem(&ticket, key))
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
