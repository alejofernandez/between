//! Repository RPC adapter between the transport and the session dispatcher.
use super::*;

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
        | RepositoryRequest::Detail { generation, .. } = request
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
            |owner, request| self.execute(owner, request),
            |result| match (call, result) {
                (
                    RpcRequest::Session { id, .. },
                    RepositoryResponse::Session {
                        comparison_id,
                        scopes,
                        generation,
                    },
                ) => wire::session_reply(
                    *id,
                    &comparison_id,
                    generation,
                    &scopes,
                    &wire::Budget::new(&self.lifecycle.cancelled),
                )
                .map_err(RepositorySessionError::from),
                (RpcRequest::Manifest { .. }, RepositoryResponse::Manifest { bytes, .. })
                | (RpcRequest::Detail { .. }, RepositoryResponse::Detail { bytes, .. }) => {
                    Ok(bytes)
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
