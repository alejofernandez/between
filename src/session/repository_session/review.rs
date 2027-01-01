//! Taking the feedback of a review session, once (SR-44 to SR-46, ADR 0042).
use super::*;
use crate::session::review::{
    self, MAX_REFUSALS, Position, Review,
    report::{self, Note, Side, Version},
};
pub use crate::session::review::{EndpointNames, ReviewError};

/// Changed only while the lifecycle is locked, so that a count or a report is
/// one step with the state of the session.
#[derive(Default)]
pub(super) struct Taken {
    refusals: u8,
    report: Option<String>,
}

/// Why no report was made. Only a wrong request is counted.
enum Failure {
    Wrong,
    /// The session ended in the meantime.
    Ended,
    Busy,
}

impl From<Error> for ReviewError {
    fn from(_: Error) -> Self {
        Self::Denied
    }
}

impl RepositorySessionManager {
    /// A session whose reviewer can send feedback. It never has `diff:refresh`,
    /// so all comments belong to one captured state. `unconfirmed` if anybody who
    /// has the link can open it, which the report then says.
    pub fn create_review(
        owner: SnapshotOwner,
        text: String,
        names: EndpointNames,
        limits: TimeLimits,
        unconfirmed: bool,
    ) -> Result<(Self, Credential), Error> {
        let scopes = [
            Scope::SessionRead,
            Scope::DiffRead,
            Scope::ContextRead,
            Scope::ReviewSend,
        ];
        let (mut manager, ticket) = Self::create(owner, text, &scopes, limits)?;
        manager.names = names;
        manager.unconfirmed = unconfirmed;
        Ok((manager, ticket))
    }

    /// Whether this session was created for a review. This is no authorization.
    pub(crate) fn is_review(&self) -> bool {
        self.scopes.contains(&Scope::ReviewSend)
    }

    /// Needs nothing of the body, so a request without the scope never waits.
    pub(crate) fn authorize_review(&self, token: &str) -> Result<(), Error> {
        let _active = self.lifecycle.authenticate(token)?;
        self.is_review().then_some(()).ok_or(Error::Denied)
    }

    /// Count a wrong request with the right token and scope. The last one that
    /// is allowed ends the session.
    pub(crate) fn refuse_review(&self, token: &str) -> ReviewError {
        let counted = || -> Result<(), Error> {
            let mut state = self.lifecycle.authenticate(token)?;
            if !self.is_review() {
                return Err(Error::Denied);
            }
            let mut taken = self.taken.lock().map_err(|_| Error::Unavailable)?;
            taken.refusals += 1;
            if taken.refusals >= MAX_REFUSALS {
                self.lifecycle
                    .terminate(&mut state, EndReason::RefusedFeedback);
            }
            Ok(())
        };
        match counted() {
            Ok(()) => ReviewError::Refused,
            Err(_) => ReviewError::Denied,
        }
    }

    /// Check everything again, make the report from the captured comparison,
    /// and end the session with it. Of several requests, one succeeds.
    pub(crate) fn send_review(&self, token: &str, body: &[u8]) -> Result<(), ReviewError> {
        self.authorize_review(token)?;
        let report = review::parse(body)
            .ok_or(Failure::Wrong)
            .and_then(|review| self.report(&review));
        let report = match report {
            Ok(report) => report,
            Err(Failure::Wrong) => return Err(self.refuse_review(token)),
            Err(Failure::Ended) => return Err(ReviewError::Denied),
            Err(Failure::Busy) => return Err(ReviewError::Busy),
        };
        // The one step that decides. After it the token is of no use.
        let mut state = self.lifecycle.authenticate(token)?;
        let mut taken = self.taken.lock().map_err(|_| ReviewError::Denied)?;
        taken.report = Some(report);
        self.lifecycle
            .terminate(&mut state, EndReason::FeedbackSent);
        Ok(())
    }

    /// The report, once, after the session took the feedback.
    pub(crate) fn take_report(&self) -> Option<String> {
        self.taken.lock().ok()?.report.take()
    }

    fn report(&self, review: &Review) -> Result<String, Failure> {
        if review.resource != self.comparison_id {
            return Err(Failure::Wrong);
        }
        // As for every operation, the lifecycle is not locked here.
        let owner = self.owner.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => Failure::Busy,
            TryLockError::Poisoned(_) => Failure::Ended,
        })?;
        let snapshot = owner
            .snapshot(review.generation)
            .map_err(|_| Failure::Wrong)?;
        let cancelled = &self.lifecycle.cancelled;
        let manifest = DiffManifest::new(snapshot, cancelled).map_err(|error| match error {
            crate::diff::DiffError::Cancelled => Failure::Ended,
            _ => Failure::Busy,
        })?;
        let budget = wire::Budget::new(cancelled);
        let mut notes = Vec::with_capacity(review.comments.len());
        // Sorted by file, so each file is loaded at most once.
        let loaded: Vec<_> = review
            .comments
            .chunk_by(|a, b| a.file == b.file)
            .map(|comments| {
                let change = wire::change(&manifest, comments[0].file).ok_or(Failure::Wrong)?;
                // Only a file that the page could show.
                let content = match change.closed() {
                    None => None,
                    Some(_) if !change.openable() => return Err(Failure::Wrong),
                    Some(_) if budget.is_used_up() => Some(Err(LoadError::Limit)),
                    Some(_) => Some(owner.load(change, cancelled)),
                };
                Ok((comments, change, content))
            })
            .collect::<Result<_, _>>()?;
        for (comments, change, content) in &loaded {
            let content = match content {
                None => None,
                Some(Ok([base, target])) => {
                    Some(change.with_content(base.as_ref(), target.as_ref()))
                }
                Some(Err(LoadError::Cancelled)) => return Err(Failure::Ended),
                Some(Err(_)) => {
                    for comment in *comments {
                        notes.push(note(comment, change, None)?);
                    }
                    continue;
                }
            };
            let content = content.as_ref().unwrap_or(change);
            let mut sides = [None, None];
            for comment in *comments {
                let new = comment.side == Side::New;
                let side = &mut sides[usize::from(new)];
                if side.is_none() {
                    *side = Some(content.text_lines(new).ok_or(Failure::Wrong)?);
                }
                notes.push(note(comment, change, side.as_deref())?);
            }
        }
        if cancelled.load(Ordering::Relaxed) {
            return Err(Failure::Ended);
        }
        let [old, new] = self.versions(snapshot.comparison());
        let general = review.general.as_deref();
        Ok(report::report(
            &old,
            &new,
            &notes,
            general,
            self.unconfirmed,
        ))
    }

    /// The real endpoints. A merge base is not one of the names.
    fn versions(&self, comparison: SnapshotComparison) -> [Version; 2] {
        let EndpointNames { base, target } = &self.names;
        let version = |endpoint, name: &[u8]| match endpoint {
            SnapshotEndpoint::Index => Version::Staged,
            SnapshotEndpoint::Work => Version::Work,
            SnapshotEndpoint::Committed(endpoint) => Version::Commit {
                name: name.to_vec(),
                commit: endpoint.commit.to_string(),
            },
        };
        let mut old = version(comparison.effective_base, base);
        if let Version::Commit { commit, .. } = &old
            && comparison.effective_base != comparison.requested_base
        {
            old = Version::Diverged {
                names: [base.clone(), target.clone()],
                commit: commit.clone(),
            };
        }
        [old, version(comparison.target, target)]
    }
}

/// One comment with its facts. `lines` are all lines of the side, or none if
/// they could not be read again. Then only the form of the range was checked.
fn note<'a>(
    comment: &'a Position,
    change: &crate::diff::FileChange<'a>,
    lines: Option<&[&'a [u8]]>,
) -> Result<Note<'a>, Failure> {
    let entry = match comment.side {
        Side::Old => change.base(),
        Side::New => change.target(),
    }
    .ok_or(Failure::Wrong)?;
    let lines = match lines {
        None => None,
        Some(lines) => {
            let chosen = lines.get(comment.first - 1..comment.last);
            Some(chosen.ok_or(Failure::Wrong)?.to_vec())
        }
    };
    Ok(Note {
        path: entry.path(),
        side: comment.side,
        first: comment.first,
        last: comment.last,
        blob: entry.id().to_string(),
        lines,
        text: &comment.text,
    })
}
