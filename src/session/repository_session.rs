//! Repository-backed operations on one already authorized comparison.
use super::{
    allowance::{Allowance, Refusal},
    diff_wire as wire, *,
};
use crate::diff::DiffManifest;
use crate::repository::{
    CapturedContent, CapturedEntryKind, LoadError, SnapshotComparison, SnapshotEndpoint,
    SnapshotError, SnapshotOwner, SnapshotSide, valid_snapshot_path,
};
use gix_hash::ObjectId;
use std::sync::TryLockError;

const COMPARISON_ID_BYTES: usize = 16;

/// Internal operation types. A repository resource identifier and generation
/// must be supplied for each comparison operation.
#[derive(Clone, Copy)]
pub enum RepositoryRequest<'a> {
    Session,
    Comparison {
        comparison_id: &'a str,
        generation: u64,
    },
    Entry {
        comparison_id: &'a str,
        generation: u64,
        side: SnapshotSide,
        path: &'a [u8],
    },
    /// Compute one page of change metadata from the selected generation. The request ID
    /// is used only for the encoded response correlation.
    Manifest {
        comparison_id: &'a str,
        generation: u64,
        request_id: u64,
        /// Number of files the caller already received.
        after: u64,
    },
    /// Compute one selected file from the manifest of that generation.
    Detail {
        comparison_id: &'a str,
        generation: u64,
        request_id: u64,
        file_id: &'a str,
        /// Load the content of a closed file. Denied for any other file.
        open: bool,
        /// Number of rows the caller already received.
        after: u64,
    },
    Refresh {
        comparison_id: &'a str,
        generation: u64,
    },
    /// Read unchanged lines that the detail of one selected file leaves out.
    Context {
        comparison_id: &'a str,
        generation: u64,
        request_id: u64,
        file_id: &'a str,
        open: bool,
        /// The first line, on the new side.
        start: u32,
        count: u32,
        /// The end of the range that touches rows already shown.
        edge: Edge,
    },
}

#[derive(PartialEq, Eq)]
pub enum RepositoryResponse {
    Session {
        comparison_id: String,
        scopes: Vec<Scope>,
        generation: u64,
    },
    Comparison {
        generation: u64,
        comparison: SnapshotComparison,
        base_entries: usize,
        target_entries: usize,
    },
    Entry {
        generation: u64,
        side: SnapshotSide,
        kind: CapturedEntryKind,
        id: ObjectId,
        /// Raw bytes, or none for a gitlink. Content that was not captured is an error.
        content: Option<Vec<u8>>,
    },
    /// Fully encoded, bounded RPC envelope.
    Manifest {
        generation: u64,
        bytes: Vec<u8>,
    },
    /// Fully encoded detail envelope. Unavailable details are not activity.
    Detail {
        generation: u64,
        unavailable: bool,
        bytes: Vec<u8>,
    },
    /// Fully encoded envelope. Only lines that were read are activity.
    Context {
        generation: u64,
        read: bool,
        bytes: Vec<u8>,
    },
    Refreshed {
        generation: u64,
    },
    /// An ordinary failure that a client may see. The earlier comparison and
    /// its generation stay. Like an unavailable detail, it is not activity.
    NotRefreshed {
        generation: u64,
        outcome: RefreshOutcome,
    },
}

impl fmt::Debug for RepositoryResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Session {
                scopes, generation, ..
            } => f
                .debug_struct("Session")
                .field("scopes", scopes)
                .field("generation", generation)
                .finish_non_exhaustive(),
            Self::Comparison {
                generation,
                comparison,
                base_entries,
                target_entries,
            } => f
                .debug_struct("Comparison")
                .field("generation", generation)
                .field("comparison", comparison)
                .field("base_entries", base_entries)
                .field("target_entries", target_entries)
                .finish(),
            Self::Entry {
                generation,
                side,
                kind,
                content,
                ..
            } => f
                .debug_struct("Entry")
                .field("generation", generation)
                .field("side", side)
                .field("kind", kind)
                .field("content_len", &content.as_ref().map(Vec::len))
                .finish_non_exhaustive(),
            Self::Manifest { generation, bytes } => f
                .debug_struct("Manifest")
                .field("generation", generation)
                .field("byte_count", &bytes.len())
                .finish_non_exhaustive(),
            Self::Detail {
                generation,
                unavailable,
                bytes,
            } => f
                .debug_struct("Detail")
                .field("generation", generation)
                .field("unavailable", unavailable)
                .field("byte_count", &bytes.len())
                .finish_non_exhaustive(),
            Self::Context {
                generation,
                read,
                bytes,
            } => f
                .debug_struct("Context")
                .field("generation", generation)
                .field("read", read)
                .field("byte_count", &bytes.len())
                .finish_non_exhaustive(),
            Self::Refreshed { generation } => f
                .debug_struct("Refreshed")
                .field("generation", generation)
                .finish(),
            Self::NotRefreshed {
                generation,
                outcome,
            } => f
                .debug_struct("NotRefreshed")
                .field("generation", generation)
                .field("outcome", outcome)
                .finish(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum RepositorySessionError {
    Session(Error),
    Busy,
    Snapshot(SnapshotError),
    DiffLimit,
    DiffCancelled,
}

impl From<Error> for RepositorySessionError {
    fn from(error: Error) -> Self {
        Self::Session(error)
    }
}

impl From<SnapshotError> for RepositorySessionError {
    fn from(error: SnapshotError) -> Self {
        Self::Snapshot(error)
    }
}

impl From<wire::ConversionError> for RepositorySessionError {
    fn from(error: wire::ConversionError) -> Self {
        match error {
            wire::ConversionError::Limit => Self::DiffLimit,
            wire::ConversionError::Cancelled => Self::DiffCancelled,
            wire::ConversionError::Selection => Error::Denied.into(),
            wire::ConversionError::Changed
            | wire::ConversionError::Unreadable
            | wire::ConversionError::Invalid => Error::Unavailable.into(),
        }
    }
}

impl From<LoadError> for wire::ConversionError {
    fn from(error: LoadError) -> Self {
        match error {
            LoadError::Limit => Self::Limit,
            LoadError::Changed => Self::Changed,
            LoadError::Unreadable => Self::Unreadable,
            LoadError::Cancelled => Self::Cancelled,
        }
    }
}

impl fmt::Display for RepositorySessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Session(error) => error.fmt(f),
            Self::Busy => f.write_str("comparison operation already active"),
            Self::Snapshot(error) => error.fmt(f),
            Self::DiffLimit => f.write_str("computed diff exceeds response limits"),
            Self::DiffCancelled => f.write_str("computed diff cancelled"),
        }
    }
}

impl std::error::Error for RepositorySessionError {}

/// The owner and immutable grants are established by trusted launch code before
/// the ticket is created. The lifecycle lock is independent of repository work.
pub struct RepositorySessionManager {
    lifecycle: Lifecycle,
    comparison_id: String,
    /// Describes the comparison to the user. Untrusted text within 512 bytes.
    text: String,
    scopes: Vec<Scope>,
    /// For the report of a review.
    names: EndpointNames,
    /// Whether anybody who has the link of a review can open it without a code.
    unconfirmed: bool,
    taken: Mutex<review::Taken>,
    owner: Mutex<SnapshotOwner>,
    /// For unchanged lines. Nothing resets it during the session.
    allowance: Mutex<Allowance>,
}

impl RepositorySessionManager {
    pub fn create(
        owner: SnapshotOwner,
        text: String,
        scopes: &[Scope],
        limits: TimeLimits,
    ) -> Result<(Self, Credential), Error> {
        Self::create_with(
            owner,
            text,
            scopes,
            limits,
            random_bytes()?,
            Instant::now,
            random_bytes,
        )
    }

    /// A session for someone else, who is not at this computer. It never has
    /// `diff:refresh`, so the comparison is not captured again and later changes
    /// are not shared.
    pub fn create_shared(
        owner: SnapshotOwner,
        text: String,
        limits: TimeLimits,
    ) -> Result<(Self, Credential), Error> {
        let scopes = [Scope::SessionRead, Scope::DiffRead, Scope::ContextRead];
        Self::create(owner, text, &scopes, limits)
    }

    fn create_with(
        owner: SnapshotOwner,
        text: String,
        scopes: &[Scope],
        limits: TimeLimits,
        comparison_id: [u8; COMPARISON_ID_BYTES],
        clock: impl Fn() -> Instant + Send + Sync + 'static,
        random: impl Fn() -> Result<[u8; CREDENTIAL_BYTES], Error> + Send + Sync + 'static,
    ) -> Result<(Self, Credential), Error> {
        let comparison = owner.current().comparison();
        let mutable = [comparison.effective_base, comparison.target]
            .iter()
            .any(|endpoint| matches!(endpoint, SnapshotEndpoint::Index | SnapshotEndpoint::Work));
        // Comments belong to one captured state, so a review has no refresh.
        let refreshable = mutable && !scopes.contains(&Scope::ReviewSend);
        let scopes = [
            Scope::SessionRead,
            Scope::DiffRead,
            Scope::ContextRead,
            Scope::DiffRefresh,
            Scope::ReviewSend,
        ]
        .into_iter()
        .filter(|scope| scopes.contains(scope) && (*scope != Scope::DiffRefresh || refreshable))
        .collect();
        let (lifecycle, ticket) = Lifecycle::create_with(limits, clock, random)?;
        Ok((
            Self {
                lifecycle,
                comparison_id: encode_hex(&comparison_id),
                text,
                scopes,
                names: EndpointNames::default(),
                unconfirmed: false,
                taken: Mutex::default(),
                owner: Mutex::new(owner),
                allowance: Mutex::default(),
            },
            ticket,
        ))
    }

    pub fn redeem(&self, presented: &str) -> Result<Credential, Error> {
        self.lifecycle.redeem(presented)
    }

    #[cfg(feature = "tunnel")]
    pub(super) fn lifecycle(&self) -> &Lifecycle {
        &self.lifecycle
    }

    /// Take `worker` for a request with this token, or refuse it.
    pub fn reserve(&self, presented: &str, worker: &AtomicBool) -> Result<(), Error> {
        self.lifecycle.reserve(presented, worker)
    }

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

    /// Authorization covers completion under the owner lock. A future
    /// transport must also recheck the active session immediately before
    /// returning the response and account for already in-flight data.
    pub fn dispatch(
        &self,
        presented: &str,
        request: RepositoryRequest<'_>,
    ) -> Result<RepositoryResponse, RepositorySessionError> {
        self.dispatch_with(presented, request, |owner, request| {
            self.execute(owner, request)
        })
    }

    fn authorize(&self, request: RepositoryRequest<'_>) -> Result<(), Error> {
        let (scope, resource) = match request {
            RepositoryRequest::Session => (Scope::SessionRead, None),
            RepositoryRequest::Comparison { comparison_id, .. }
            | RepositoryRequest::Entry { comparison_id, .. }
            | RepositoryRequest::Manifest { comparison_id, .. }
            | RepositoryRequest::Detail { comparison_id, .. } => {
                (Scope::DiffRead, Some(comparison_id))
            }
            RepositoryRequest::Refresh { comparison_id, .. } => {
                (Scope::DiffRefresh, Some(comparison_id))
            }
            RepositoryRequest::Context { comparison_id, .. } => {
                (Scope::ContextRead, Some(comparison_id))
            }
        };
        if !self.scopes.contains(&scope) || resource.is_some_and(|id| id != self.comparison_id) {
            return Err(Error::Denied);
        }
        let valid = match request {
            RepositoryRequest::Entry { path, .. } => valid_snapshot_path(path),
            RepositoryRequest::Manifest {
                generation,
                request_id,
                after,
                ..
            } => {
                wire::valid_generation(generation)
                    && wire::valid_request_id(request_id)
                    && wire::valid_position(after)
            }
            RepositoryRequest::Detail {
                generation,
                request_id,
                file_id,
                after,
                ..
            } => {
                wire::valid_generation(generation)
                    && wire::valid_request_id(request_id)
                    && wire::selection(file_id).is_some()
                    && wire::valid_row(after)
            }
            RepositoryRequest::Refresh { generation, .. } => wire::valid_refresh(generation),
            RepositoryRequest::Context {
                generation,
                request_id,
                file_id,
                start,
                count,
                ..
            } => {
                wire::valid_generation(generation)
                    && wire::valid_request_id(request_id)
                    && wire::selection(file_id).is_some()
                    && wire::valid_range(start, count)
            }
            RepositoryRequest::Session | RepositoryRequest::Comparison { .. } => true,
        };
        if !valid {
            return Err(Error::Denied);
        }
        Ok(())
    }

    /// The private execution seam also permits deterministic lifecycle race tests.
    fn dispatch_with(
        &self,
        presented: &str,
        request: RepositoryRequest<'_>,
        execute: impl FnOnce(
            &mut SnapshotOwner,
            RepositoryRequest<'_>,
        ) -> Result<RepositoryResponse, RepositorySessionError>,
    ) -> Result<RepositoryResponse, RepositorySessionError> {
        self.dispatch_mapped(presented, request, execute, Ok)
    }

    /// Keep the owner lock through conversion and final session revalidation.
    /// A failed projection is a failed read and cannot renew idle time.
    fn dispatch_mapped<T>(
        &self,
        presented: &str,
        request: RepositoryRequest<'_>,
        execute: impl FnOnce(
            &mut SnapshotOwner,
            RepositoryRequest<'_>,
        ) -> Result<RepositoryResponse, RepositorySessionError>,
        project: impl FnOnce(RepositoryResponse) -> Result<T, RepositorySessionError>,
    ) -> Result<T, RepositorySessionError> {
        {
            let _state = self.lifecycle.authenticate(presented)?;
            self.authorize(request)?;
        }
        // Never hold the lifecycle lock while acquiring or using the owner.
        let mut owner = match self.owner.try_lock() {
            Ok(owner) => owner,
            Err(error) => {
                let error = match error {
                    TryLockError::WouldBlock => RepositorySessionError::Busy,
                    TryLockError::Poisoned(_) => Error::Unavailable.into(),
                };
                let mut state = self.lifecycle.lock()?;
                return self.lifecycle.complete(&mut state, presented, Err(error));
            }
        };
        drop(self.lifecycle.authenticate(presented)?);
        let outcome = execute(&mut owner, request);
        let unavailable = matches!(
            &outcome,
            Ok(RepositoryResponse::Detail {
                unavailable: true,
                ..
            } | RepositoryResponse::Context { read: false, .. }
                | RepositoryResponse::NotRefreshed { .. })
        );
        let outcome = outcome.and_then(project);
        // A terminal transition can cancel work and does not wait for this lock.
        let mut state = self.lifecycle.lock()?;
        if unavailable {
            // A correlated unavailable result can be delivered while active,
            // but exhausting a file budget is not successful session activity.
            self.lifecycle
                .check_active(&mut state, presented, (self.lifecycle.clock)())?;
            outcome
        } else {
            self.lifecycle.complete(&mut state, presented, outcome)
        }
    }

    /// Take unchanged lines from the allowance of the session.
    fn charge(&self, lines: u32) -> Result<Result<(), Refusal>, Error> {
        let now = (self.lifecycle.clock)();
        let mut allowance = self.allowance.lock().map_err(|_| Error::Unavailable)?;
        Ok(allowance.take(lines, now))
    }

    fn execute(
        &self,
        owner: &mut SnapshotOwner,
        request: RepositoryRequest<'_>,
    ) -> Result<RepositoryResponse, RepositorySessionError> {
        match request {
            RepositoryRequest::Session => Ok(RepositoryResponse::Session {
                comparison_id: self.comparison_id.clone(),
                scopes: self.scopes.clone(),
                generation: owner.current().generation(),
            }),
            RepositoryRequest::Comparison { generation, .. } => {
                let snapshot = owner.snapshot(generation)?;
                Ok(RepositoryResponse::Comparison {
                    generation,
                    comparison: snapshot.comparison(),
                    base_entries: snapshot.base().len(),
                    target_entries: snapshot.target().len(),
                })
            }
            RepositoryRequest::Entry {
                generation,
                side,
                path,
                ..
            } => {
                let snapshot = owner.snapshot(generation)?;
                let entry = snapshot.entry(side, path).map_err(|_| Error::Denied)?;
                let opposite = match side {
                    SnapshotSide::Base => SnapshotSide::Target,
                    SnapshotSide::Target => SnapshotSide::Base,
                };
                match snapshot.entry(opposite, path) {
                    Ok(other) if other.id() == entry.id() && other.kind() == entry.kind() => {
                        return Err(Error::Denied.into());
                    }
                    Ok(_) | Err(SnapshotError::MissingEntry) => (),
                    Err(error) => return Err(error.into()),
                }
                let content = match entry.content() {
                    CapturedContent::Bytes(bytes) => Some(bytes.to_vec()),
                    CapturedContent::Gitlink => None,
                    CapturedContent::NotCaptured => {
                        return Err(SnapshotError::ContentNotCaptured.into());
                    }
                };
                Ok(RepositoryResponse::Entry {
                    generation,
                    side,
                    kind: entry.kind(),
                    id: entry.id(),
                    content,
                })
            }
            RepositoryRequest::Manifest {
                generation,
                request_id,
                after,
                ..
            } => {
                let snapshot = owner.snapshot(generation)?;
                let cancelled = &self.lifecycle.cancelled;
                let mut budget = wire::Budget::new(cancelled);
                let manifest =
                    DiffManifest::new(snapshot, cancelled).map_err(wire::ConversionError::from)?;
                let bytes = wire::manifest_reply(
                    request_id,
                    &self.comparison_id,
                    &self.text,
                    &manifest,
                    after,
                    &mut budget,
                )?;
                Ok(RepositoryResponse::Manifest { generation, bytes })
            }
            RepositoryRequest::Detail {
                generation,
                request_id,
                file_id,
                open,
                after,
                ..
            } => {
                let snapshot = owner.snapshot(generation)?;
                let cancelled = &self.lifecycle.cancelled;
                let mut budget = wire::Budget::new(cancelled);
                let manifest =
                    DiffManifest::new(snapshot, cancelled).map_err(wire::ConversionError::from)?;
                let reply = wire::detail_reply(
                    request_id,
                    &self.comparison_id,
                    &manifest,
                    file_id,
                    open,
                    after,
                    |change| Ok(owner.load(change, cancelled)?),
                    &mut budget,
                )?;
                Ok(RepositoryResponse::Detail {
                    generation,
                    unavailable: reply.unavailable,
                    bytes: reply.bytes,
                })
            }
            RepositoryRequest::Refresh { generation, .. } => {
                let generation = owner.refresh(generation, &self.lifecycle.cancelled)?;
                Ok(RepositoryResponse::Refreshed { generation })
            }
            RepositoryRequest::Context {
                generation,
                request_id,
                file_id,
                open,
                start,
                count,
                edge,
                ..
            } => {
                let snapshot = owner.snapshot(generation)?;
                let cancelled = &self.lifecycle.cancelled;
                let budget = wire::Budget::new(cancelled);
                let range = wire::ContextRange {
                    file_id,
                    open,
                    start,
                    count,
                    edge,
                };
                // Authorized, and nothing was computed yet: charge it here, once.
                match self.charge(count)? {
                    Ok(()) => (),
                    Err(Refusal::End) => {
                        // Like `complete`, this takes the lifecycle lock while
                        // the owner is held, and never the other way around.
                        self.lifecycle.revoke()?;
                        return Err(Error::Denied.into());
                    }
                    Err(Refusal::Wait(seconds)) => {
                        let id = &self.comparison_id;
                        let bytes = wire::context_wait_reply(
                            request_id, id, generation, range, seconds, &budget,
                        )?;
                        return Ok(RepositoryResponse::Context {
                            generation,
                            read: false,
                            bytes,
                        });
                    }
                }
                let manifest =
                    DiffManifest::new(snapshot, cancelled).map_err(wire::ConversionError::from)?;
                let reply = wire::context_reply(
                    request_id,
                    &self.comparison_id,
                    &manifest,
                    range,
                    |change| Ok(owner.load(change, cancelled)?),
                    &budget,
                )?;
                Ok(RepositoryResponse::Context {
                    generation,
                    read: !reply.unavailable,
                    bytes: reply.bytes,
                })
            }
        }
    }
}

mod review;
mod rpc;
pub use super::diff_wire::{Edge, RefreshOutcome};
pub use review::{EndpointNames, ReviewError};
#[cfg(test)]
mod tests;
