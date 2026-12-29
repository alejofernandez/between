//! A review session: the route that takes the feedback, and the command that
//! prints it (SR-44 to SR-46, ADR 0042).
use super::repository::{Captured, INTERRUPTED, MORE_IGNORED, capture_then};
use super::{Backend, Ended, Permit, Reply, Server, error, json_reply, launch};
use crate::session::{Error, RepositorySessionManager, ReviewError, TimeLimits, review::MAX_BODY};
use http_body_util::{BodyExt, Limited};
use hyper::body::{Body, Bytes};
use hyper::{Request, StatusCode};
use serde::Serialize;
use std::future::Future;
use std::io::Write;
use std::sync::{Arc, OnceLock, atomic::AtomicBool};

#[derive(Serialize)]
struct Received {
    received: bool,
}

impl Server {
    /// Answer a request that passed `check`. The token and the scope come first,
    /// so nobody else can make Between wait for a body or read a large one.
    pub(super) async fn review<B>(&self, request: Request<B>, bearer: Option<String>) -> Reply
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let (Backend::Repository(manager), Some(token)) = (&self.sessions, bearer) else {
            return error(StatusCode::FORBIDDEN);
        };
        if manager.authorize_review(&token).is_err() {
            return error(StatusCode::FORBIDDEN);
        }
        // Each refusal is counted, so its status tells whether the token still works.
        let refuse = |status| match manager.refuse_review(&token) {
            ReviewError::Refused => error(status),
            _ => error(StatusCode::FORBIDDEN),
        };
        if request.body().size_hint().lower() > MAX_BODY as u64 {
            return refuse(StatusCode::PAYLOAD_TOO_LARGE);
        }
        let body = match Limited::new(request.into_body(), MAX_BODY).collect().await {
            Ok(body) => body.to_bytes(),
            Err(error) if error.is::<http_body_util::LengthLimitError>() => {
                return refuse(StatusCode::PAYLOAD_TOO_LARGE);
            }
            Err(_) => return refuse(StatusCode::BAD_REQUEST),
        };
        match manager.reserve(&token, &self.busy) {
            Ok(()) => {}
            Err(Error::Unavailable) => return error(StatusCode::SERVICE_UNAVAILABLE),
            Err(_) => return error(StatusCode::FORBIDDEN),
        }
        let permit = Permit(Arc::clone(&self.busy));
        let manager = Arc::clone(manager);
        let work = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            manager.send_review(&token, &body)
        });
        match work.await {
            Ok(Ok(())) => json_reply(&Received { received: true }),
            Ok(Err(ReviewError::Refused)) => error(StatusCode::BAD_REQUEST),
            Ok(Err(ReviewError::Busy)) => error(StatusCode::SERVICE_UNAVAILABLE),
            _ => error(StatusCode::FORBIDDEN),
        }
    }
}

/// Capture, serve one review, and write its report to `stdout`. Everything else,
/// also the launch URL, goes to `notices`.
pub(super) async fn run<F, Fut>(
    capture: impl FnOnce(&AtomicBool) -> Result<Captured, String> + Send + 'static,
    interrupt: impl Future<Output = Result<(), &'static str>>,
    limits: TimeLimits,
    open: bool,
    (stdout, notices): (&mut impl Write, &mut impl Write),
    opener: F,
) -> Result<Ended, String>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<(), &'static str>>,
{
    tokio::pin!(interrupt);
    let session = OnceLock::new();
    let kept = &session;
    let served = capture_then(capture, interrupt, |captured, interrupt| async move {
        let Captured {
            owner,
            text,
            names,
            more_ignored,
        } = captured;
        if more_ignored {
            writeln!(notices, "{MORE_IGNORED}").map_err(|_| "launch output failed")?;
        }
        let create = || {
            let (manager, ticket) =
                RepositorySessionManager::create_review(owner, text, names, limits)?;
            let manager = kept.get_or_init(|| Arc::new(manager));
            Ok((Backend::Repository(Arc::clone(manager)), ticket))
        };
        launch(create, interrupt, open, notices, opener).await
    })
    .await;
    // Only the session decides whether there is feedback, not the reason why
    // the listener stopped.
    if let Some(report) = session.get().and_then(|session| session.take_report()) {
        return stdout
            .write_all(report.as_bytes())
            .and_then(|()| stdout.flush())
            .map(|()| Ended::Feedback)
            .map_err(|_| "the feedback was received, but could not be written".into());
    }
    match served {
        Ok(reason) => Ok(Ended::NoFeedback(reason)),
        Err(message) if message == INTERRUPTED => Ok(Ended::NoFeedback(INTERRUPTED)),
        Err(message) => Err(message),
    }
}
