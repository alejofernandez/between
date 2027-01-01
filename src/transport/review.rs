//! A review session: the route that takes the feedback, and the command that
//! prints it (SR-44 to SR-46, ADR 0042).
use super::repository::{Captured, INTERRUPTED, MORE_IGNORED, capture_then};
use super::{Backend, Ended, Permit, Reply, Server, error, json_reply, launch};
use crate::session::{
    Credential, Error, RepositorySessionManager, ReviewError, TimeLimits, review::MAX_BODY,
};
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

/// The session of a review, for `finish` after the end of everything else.
pub(super) type Kept = OnceLock<Arc<RepositorySessionManager>>;

impl Captured {
    /// The session for a reviewer, which stays in `kept`. `unconfirmed` if its link
    /// is public and needs no code.
    pub(super) fn review_session(
        self,
        limits: TimeLimits,
        kept: &Kept,
        unconfirmed: bool,
    ) -> Result<(Backend, Credential), Error> {
        let (manager, ticket) = RepositorySessionManager::create_review(
            self.owner,
            self.text,
            self.names,
            limits,
            unconfirmed,
        )?;
        let manager = kept.get_or_init(|| Arc::new(manager));
        Ok((Backend::Repository(Arc::clone(manager)), ticket))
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
    let session = Kept::new();
    let kept = &session;
    let served = capture_then(capture, interrupt, |captured, interrupt| async move {
        if captured.more_ignored {
            writeln!(notices, "{MORE_IGNORED}").map_err(|_| "launch output failed")?;
        }
        let create = || captured.review_session(limits, kept, false);
        launch(create, interrupt, open, notices, opener).await
    })
    .await;
    finish(&session, served, stdout)
}

/// Write the report, if there is one. Only the session decides that, not the
/// reason why the listener or the tunnel stopped.
pub(super) fn finish(
    session: &Kept,
    served: Result<&'static str, String>,
    stdout: &mut impl Write,
) -> Result<Ended, String> {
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
