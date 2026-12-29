//! Repository RPC adapter between the transport and the session dispatcher.
use super::*;
use crate::repository::{LayoutError, ReaderError};

/// What a client may learn about a failed refresh, or `None` when the request
/// must be denied. Every error is listed, so that a new one needs a decision.
pub(super) fn refresh_failure(error: &RepositorySessionError) -> Option<RefreshOutcome> {
    use RefreshOutcome::*;
    let error = match error {
        RepositorySessionError::Snapshot(SnapshotError::Read(error)) => error,
        RepositorySessionError::Snapshot(
            SnapshotError::StaleGeneration
            | SnapshotError::MissingEntry
            | SnapshotError::ContentNotCaptured
            | SnapshotError::CommittedOnly
            | SnapshotError::GenerationOverflow,
        )
        | RepositorySessionError::Session(_)
        | RepositorySessionError::Busy
        | RepositorySessionError::DiffLimit
        | RepositorySessionError::DiffCancelled => return None,
    };
    Some(match error {
        ReaderError::Cancelled => return None,
        ReaderError::Layout(error) => match error {
            // The checks around each read report every change this way.
            LayoutError::Unavailable => Changed,
            LayoutError::LimitExceeded => Limit,
            LayoutError::UnsupportedPlatform
            | LayoutError::UnsupportedLayout
            | LayoutError::MissingGitGrant(_)
            | LayoutError::MissingCommonGrant(_)
            | LayoutError::GrantMismatch
            | LayoutError::OnlineOnly => Unsupported,
            LayoutError::InvalidPath | LayoutError::InvalidPointer => Unreadable,
        },
        // Changed while it was read, or not safe to read. No Git data is damaged.
        ReaderError::PersonalIgnore => Changed,
        ReaderError::LimitExceeded
        | ReaderError::ObjectTooLarge
        | ReaderError::DeadlineExceeded => Limit,
        ReaderError::UnsupportedMetadata
        | ReaderError::NoMergeBase
        | ReaderError::MultipleMergeBases
        | ReaderError::UnsupportedHistory
        | ReaderError::UnsupportedIndex
        | ReaderError::UnmergedIndex
        | ReaderError::UnsupportedComparison
        | ReaderError::UnsupportedWorktree
        | ReaderError::UnsupportedIgnore
        | ReaderError::NestedRepository => Unsupported,
        ReaderError::InvalidConfig
        | ReaderError::InvalidPackedRefs
        | ReaderError::MissingOrPackedObject
        | ReaderError::InvalidObject
        | ReaderError::InvalidPack
        | ReaderError::PackUnavailable
        | ReaderError::MissingObject
        | ReaderError::InvalidRevision
        | ReaderError::MissingRevision
        | ReaderError::AmbiguousRevision
        | ReaderError::MissingCommitId
        | ReaderError::AmbiguousCommitId
        | ReaderError::MissingAncestor
        | ReaderError::NonCommitRevision
        | ReaderError::InvalidIndex => Unreadable,
    })
}

impl RpcRequest {
    pub(crate) fn repository_request(&self) -> Option<RepositoryRequest<'_>> {
        if !self.valid() {
            return None;
        }
        let (resource, request) = match self {
            Self::Session { .. } => return Some(RepositoryRequest::Session),
            Self::Manifest {
                id,
                resource,
                generation,
                after,
                ..
            } => (
                resource,
                RepositoryRequest::Manifest {
                    comparison_id: resource,
                    generation: *generation,
                    after: *after,
                    request_id: *id,
                },
            ),
            Self::Detail {
                id,
                resource,
                generation,
                file_id,
                open,
                after,
                ..
            } => (
                resource,
                RepositoryRequest::Detail {
                    comparison_id: resource,
                    generation: *generation,
                    request_id: *id,
                    file_id,
                    open: *open,
                    after: *after,
                },
            ),
            Self::Refresh {
                resource,
                generation,
                ..
            } => (
                resource,
                RepositoryRequest::Refresh {
                    comparison_id: resource,
                    generation: *generation,
                },
            ),
            Self::Context {
                id,
                resource,
                generation,
                file_id,
                open,
                start,
                count,
                edge,
                ..
            } => (
                resource,
                RepositoryRequest::Context {
                    comparison_id: resource,
                    generation: *generation,
                    request_id: *id,
                    file_id,
                    open: *open,
                    start: *start,
                    count: *count,
                    edge: *edge,
                },
            ),
        };
        (resource.len() == 2 * COMPARISON_ID_BYTES
            && resource
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        .then_some(request)
    }
}

impl RepositorySessionManager {
    #[cfg(test)]
    pub(crate) fn fixture_with_clock(
        owner: SnapshotOwner,
        scopes: &[Scope],
        limits: TimeLimits,
        clock: impl Fn() -> Instant + Send + Sync + 'static,
    ) -> Result<(Self, Credential), Error> {
        let text = "Repository comparison".to_owned();
        let id = random_bytes()?;
        Self::create_with(owner, text, scopes, limits, id, clock, random_bytes)
    }

    /// Check the immutable policy before reserving worker capacity. Dispatch
    /// repeats the checks under the normal lifecycle and owner-lock rules.
    pub(crate) fn authorize_rpc(&self, token: &str, call: &RpcRequest) -> Result<(), Error> {
        let request = call.repository_request().ok_or(Error::Denied)?;
        {
            let _active = self.lifecycle.authenticate(token)?;
            self.authorize(request)?;
        }
        if let RepositoryRequest::Manifest { generation, .. }
        | RepositoryRequest::Detail { generation, .. }
        | RepositoryRequest::Refresh { generation, .. }
        | RepositoryRequest::Context { generation, .. } = request
        {
            // Validate generation before admission, without waiting on active work.
            // Never hold the lifecycle lock while acquiring the owner.
            let owner = self.owner.try_lock().map_err(|_| Error::Unavailable)?;
            drop(self.lifecycle.authenticate(token)?);
            owner.snapshot(generation).map_err(|_| Error::Denied)?;
        }
        Ok(())
    }

    pub(crate) fn dispatch_rpc(&self, token: &str, call: &RpcRequest) -> Result<Vec<u8>, Error> {
        let request = call.repository_request().ok_or(Error::Denied)?;
        self.dispatch_mapped(
            token,
            request,
            |owner, request| match (request, self.execute(owner, request)) {
                (RepositoryRequest::Refresh { generation, .. }, Err(error)) => {
                    match refresh_failure(&error) {
                        Some(outcome) => Ok(RepositoryResponse::NotRefreshed {
                            generation,
                            outcome,
                        }),
                        None => Err(error),
                    }
                }
                (_, result) => result,
            },
            |result| match (call, result) {
                (
                    RpcRequest::Session { id, .. },
                    RepositoryResponse::Session {
                        comparison_id,
                        scopes,
                        generation,
                    },
                ) => {
                    // The page of a reviewer warns before the end.
                    let review = match self.is_review() {
                        true => Some(self.lifecycle.remaining()?),
                        false => None,
                    };
                    wire::session_reply(
                        *id,
                        &comparison_id,
                        generation,
                        &scopes,
                        review,
                        &wire::Budget::new(&self.lifecycle.cancelled),
                    )
                    .map_err(RepositorySessionError::from)
                }
                (RpcRequest::Manifest { .. }, RepositoryResponse::Manifest { bytes, .. })
                | (RpcRequest::Detail { .. }, RepositoryResponse::Detail { bytes, .. })
                | (RpcRequest::Context { .. }, RepositoryResponse::Context { bytes, .. }) => {
                    Ok(bytes)
                }
                (RpcRequest::Refresh { id, .. }, response) => {
                    let (generation, outcome) = match response {
                        RepositoryResponse::Refreshed { generation } => {
                            (generation, RefreshOutcome::Refreshed)
                        }
                        RepositoryResponse::NotRefreshed {
                            generation,
                            outcome,
                        } => (generation, outcome),
                        _ => return Err(Error::Denied.into()),
                    };
                    let budget = wire::Budget::new(&self.lifecycle.cancelled);
                    wire::refresh_reply(*id, &self.comparison_id, generation, outcome, &budget)
                        .map_err(RepositorySessionError::from)
                }
                _ => Err(Error::Denied.into()),
            },
        )
        .map_err(|_| Error::Denied)
    }

    pub(crate) fn confirm_rpc_delivery(&self, token: &str) -> Result<(), Error> {
        drop(self.lifecycle.authenticate(token)?);
        Ok(())
    }
}
