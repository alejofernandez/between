//! Versioned synthetic reads. Authority remains in the session manager.
use super::{Error, Scope, SessionManager, demo_fixture::GENERATION, demo_wire as wire};
use crate::diff::DiffManifest;
use serde::Deserialize;
use serde_json::json;
use std::sync::{Arc, atomic::Ordering};

#[derive(Deserialize)]
#[serde(tag = "op", deny_unknown_fields)]
pub enum DemoRpcRequest {
    #[serde(rename = "session:read")]
    Session {
        v: u32,
        id: u64,
        resource: serde_json::Value,
    },
    #[serde(rename = "diff:manifest")]
    Manifest {
        v: u32,
        id: u64,
        resource: String,
        generation: u64,
    },
    #[serde(rename = "diff:detail")]
    Detail {
        v: u32,
        id: u64,
        resource: String,
        generation: u64,
        #[serde(rename = "fileId")]
        file_id: String,
    },
}

impl DemoRpcRequest {
    fn envelope(&self) -> (u32, u64) {
        match self {
            Self::Session { v, id, .. }
            | Self::Manifest { v, id, .. }
            | Self::Detail { v, id, .. } => (*v, *id),
        }
    }
    pub fn valid(&self) -> bool {
        let (version, id) = self.envelope();
        version == wire::VERSION
            && id != 0
            && id <= 9_007_199_254_740_991
            && match self {
                Self::Session { resource, .. } => resource.is_null(),
                Self::Manifest { generation, .. } => (1..=2_147_483_647).contains(generation),
                Self::Detail {
                    generation,
                    file_id,
                    ..
                } => (1..=2_147_483_647).contains(generation) && selection(file_id).is_some(),
            }
    }
}

fn selection(id: &str) -> Option<usize> {
    let digits = id.strip_prefix('f')?;
    if digits.is_empty()
        || digits.len() > 2
        || digits.starts_with('0')
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    digits
        .parse::<usize>()
        .ok()?
        .checked_sub(1)
        .filter(|n| *n < 64)
}

/// One reserved, authorized RPC. The nonblocking permit is released on drop,
/// including cancellation of the HTTP task before the worker executes.
pub struct DemoWork {
    manager: Arc<SessionManager>,
    presented: String,
    call: DemoRpcRequest,
}

impl Drop for DemoWork {
    fn drop(&mut self) {
        self.manager.demo_busy.store(false, Ordering::Release);
    }
}

impl SessionManager {
    pub fn prepare_demo_rpc(
        self: &Arc<Self>,
        presented: String,
        call: DemoRpcRequest,
    ) -> Result<DemoWork, Error> {
        // Preflight under the lifecycle lock, before taking the work permit.
        let state = self.lifecycle.authenticate(&presented)?;
        if !call.valid() {
            return Err(Error::Denied);
        }
        match &call {
            DemoRpcRequest::Session { .. } => {
                self.policy.authorize("session:read", None)?;
            }
            DemoRpcRequest::Manifest {
                resource,
                generation,
                ..
            }
            | DemoRpcRequest::Detail {
                resource,
                generation,
                ..
            } => {
                self.policy.authorize("diff:read", Some(resource))?;
                if *generation != GENERATION {
                    return Err(Error::Denied);
                }
            }
        }
        self.demo_busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
            .map_err(|_| Error::Unavailable)?;
        drop(state);
        Ok(DemoWork {
            manager: Arc::clone(self),
            presented,
            call,
        })
    }

    /// Check again at the transport delivery boundary without renewing idle.
    pub fn confirm_demo_delivery(&self, presented: &str) -> Result<(), Error> {
        drop(self.lifecycle.authenticate(presented)?);
        Ok(())
    }
}

impl DemoWork {
    pub fn run(self) -> Result<Vec<u8>, Error> {
        self.run_with(|work| work.compute())
    }

    // Private deterministic seam exercises cancellation and lifecycle transitions
    // immediately before delivery, including a failed/unavailable detail.
    fn run_with(
        self,
        compute: impl FnOnce(&Self) -> Result<(Vec<u8>, bool), Error>,
    ) -> Result<Vec<u8>, Error> {
        self.manager.confirm_demo_delivery(&self.presented)?;
        let outcome = compute(&self);
        let mut state = self.manager.lifecycle.authenticate(&self.presented)?;
        let (bytes, successful) = outcome?;
        if successful {
            self.manager
                .lifecycle
                .complete(&mut state, &self.presented, Ok(bytes))
        } else {
            // Authentication above establishes that the failure may be delivered.
            // It is intentionally not a successful activity event.
            Ok(bytes)
        }
    }

    fn compute(&self) -> Result<(Vec<u8>, bool), Error> {
        use wire::ConversionError;
        let cancelled = &self.manager.lifecycle.cancelled;
        let mut budget = wire::Budget::new(cancelled);
        let comparison = self.manager.policy.comparison;
        let (_, id) = self.call.envelope();
        if matches!(self.call, DemoRpcRequest::Session { .. }) {
            let scopes: Vec<_> = self
                .manager
                .policy
                .scopes()
                .iter()
                .map(|scope| match scope {
                    Scope::SessionRead => "session:read",
                    Scope::DiffRead => "diff:read",
                    Scope::DiffRefresh => "diff:refresh",
                })
                .collect();
            return wire::encode(
                id,
                json!({"comparison":comparison.as_str(), "generation":GENERATION, "scopes":scopes}),
                &budget,
            )
            .map(|bytes| (bytes, true))
            .map_err(|_| Error::Unavailable);
        }
        let snapshot = &self.manager.demo;
        let manifest =
            DiffManifest::from_entries(GENERATION, &snapshot.base, &snapshot.target, cancelled)
                .map_err(|_| Error::Unavailable)?;
        let generation = manifest.generation();
        match &self.call {
            DemoRpcRequest::Manifest { .. } => {
                let files =
                    wire::manifest(&manifest, &mut budget).map_err(|_| Error::Unavailable)?;
                // The bounded writer applies the complete response budget.
                #[derive(serde::Serialize)]
                struct Result<'a> {
                    id: &'a str,
                    text: &'a str,
                    generation: u64,
                    files: Vec<wire::File>,
                }
                wire::encode(
                    id,
                    Result {
                        id: comparison.as_str(),
                        text: comparison.synthetic_text(),
                        generation,
                        files,
                    },
                    &budget,
                )
                .map(|bytes| (bytes, true))
                .map_err(|_| Error::Unavailable)
            }
            DemoRpcRequest::Detail { file_id, .. } => {
                let index = selection(file_id).ok_or(Error::Denied)?;
                if index >= manifest.changes().len() {
                    return Err(Error::Denied);
                }
                // An unavailable detail may only be returned for a known selection
                // and a counted limit/deadline. Invalid snapshots and cancellation fail closed.
                #[derive(serde::Serialize)]
                #[serde(rename_all = "camelCase")]
                struct Result<'a> {
                    id: &'a str,
                    generation: u64,
                    file_id: &'a str,
                    detail: wire::Detail<'a>,
                }
                let value = manifest
                    .detail(index, cancelled)
                    .map_err(ConversionError::from)
                    .and_then(|detail| wire::detail(detail, &mut budget))
                    .and_then(|detail| {
                        wire::encode(
                            id,
                            Result {
                                id: comparison.as_str(),
                                generation,
                                file_id,
                                detail,
                            },
                            &budget,
                        )
                    });
                match value {
                    Ok(bytes) => Ok((bytes, true)),
                    Err(ConversionError::Limit) => wire::encode(
                        id,
                        Result {
                            id: comparison.as_str(),
                            generation,
                            file_id,
                            detail: wire::Detail::Unavailable,
                        },
                        &wire::Budget::new(cancelled),
                    )
                    .map(|bytes| (bytes, false))
                    .map_err(|_| Error::Unavailable),
                    Err(_) => Err(Error::Unavailable),
                }
            }
            DemoRpcRequest::Session { .. } => Err(Error::Denied),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{ComparisonId, EndReason, Policy, TimeLimits};
    use serde_json::Value;
    use std::{
        sync::{Mutex, atomic::AtomicU8},
        time::{Duration, Instant},
    };

    fn setup(scopes: &[Scope]) -> (Arc<SessionManager>, String, Arc<Mutex<Instant>>) {
        let clock = Arc::new(Mutex::new(Instant::now()));
        let captured = Arc::clone(&clock);
        let sequence = AtomicU8::new(1);
        let (manager, ticket) = SessionManager::create_with(
            Policy::new(ComparisonId::DemoA, scopes),
            TimeLimits {
                ticket: Duration::from_secs(10),
                idle: Duration::from_secs(5),
                absolute: Duration::from_secs(60),
            },
            move || *captured.lock().unwrap(),
            move || Ok([sequence.fetch_add(1, Ordering::SeqCst); 32]),
        )
        .unwrap();
        let token = manager.redeem(&ticket.to_hex()).unwrap().to_hex();
        (Arc::new(manager), token, clock)
    }
    fn manifest() -> DemoRpcRequest {
        DemoRpcRequest::Manifest {
            v: 2,
            id: 1,
            resource: "demo-a".into(),
            generation: 1,
        }
    }
    fn detail(id: &str) -> DemoRpcRequest {
        DemoRpcRequest::Detail {
            v: 2,
            id: 2,
            resource: "demo-a".into(),
            generation: 1,
            file_id: id.into(),
        }
    }
    fn read(manager: &Arc<SessionManager>, token: &str, call: DemoRpcRequest) -> Value {
        let bytes = manager
            .prepare_demo_rpc(token.to_owned(), call)
            .unwrap()
            .run()
            .unwrap();
        serde_json::from_slice::<Value>(&bytes).unwrap()["result"].clone()
    }
    fn file_id(manifest: &Value, path: &[u8]) -> String {
        let hex = super::super::encode_hex(path);
        manifest["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["newPath"] == hex || f["oldPath"] == hex)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    // SR-10–SR-14, SR-31, SR-32, SR-40. Independent denial and one reserved worker.
    #[test]
    fn rejects_scope_resource_generation_file_and_token_and_releases_abandoned_permit() {
        let (manager, token, _) = setup(&[Scope::DiffRead]);
        assert!(matches!(
            manager.prepare_demo_rpc(
                token.clone(),
                DemoRpcRequest::Session {
                    v: 2,
                    id: 1,
                    resource: Value::Null
                }
            ),
            Err(Error::Denied)
        ));
        assert!(matches!(
            manager.prepare_demo_rpc("wrong".into(), manifest()),
            Err(Error::Denied)
        ));
        assert!(matches!(
            manager.prepare_demo_rpc(
                token.clone(),
                DemoRpcRequest::Manifest {
                    v: 2,
                    id: 1,
                    resource: "demo-b".into(),
                    generation: 1
                }
            ),
            Err(Error::Denied)
        ));
        assert!(matches!(
            manager.prepare_demo_rpc(
                token.clone(),
                DemoRpcRequest::Manifest {
                    v: 2,
                    id: 1,
                    resource: "demo-a".into(),
                    generation: 2
                }
            ),
            Err(Error::Denied)
        ));
        let permit = manager.prepare_demo_rpc(token.clone(), manifest()).unwrap();
        assert!(matches!(
            manager.prepare_demo_rpc(token.clone(), manifest()),
            Err(Error::Unavailable)
        ));
        drop(permit); // cancelled before worker start
        let result = manager
            .prepare_demo_rpc(token.clone(), detail("f64"))
            .unwrap()
            .run();
        assert!(matches!(result, Err(Error::Denied)));
        assert!(manager.prepare_demo_rpc(token, manifest()).is_ok());
        let (summary_only, token, _) = setup(&[Scope::SessionRead]);
        assert!(matches!(
            summary_only.prepare_demo_rpc(token, manifest()),
            Err(Error::Denied)
        ));
    }

    // M2-01, M2-02, SR-23. The manifest contains only metadata. Each detail is
    // computed from actual captured entries, including exact rename and raw bytes.
    #[test]
    fn actual_manifest_and_detail_fidelity() {
        let (manager, token, _) = setup(&[Scope::DiffRead]);
        let result = read(&manager, &token, manifest());
        let files = result["files"].as_array().unwrap();
        assert_eq!(files.len(), 11);
        assert!(files.iter().all(|f| f.get("detail").is_none()));
        let named = |path: &[u8]| {
            files
                .iter()
                .find(|f| f["newPath"] == super::super::encode_hex(path))
                .unwrap()
        };
        assert_eq!(named(b"docs/overview.md")["change"], "renamed");
        assert_eq!(named(b"scripts/check.sh")["change"], "mode-changed");
        assert_eq!(named(b"config")["change"], "type-changed");
        assert_eq!(
            named(b"src/<b>literal</b>&\"quotes\"-\xff.ts")["change"],
            "added"
        );
        let text = read(
            &manager,
            &token,
            detail(&file_id(&result, b"src/greeting.ts")),
        );
        let hunks = text["detail"]["hunks"].as_array().unwrap();
        assert_eq!(hunks.len(), 2);
        let rows: Vec<_> = hunks
            .iter()
            .flat_map(|h| h["rows"].as_array().unwrap())
            .collect();
        assert!(rows.iter().any(|r| r["text"] == "  return prefix + name;"
            && r["kind"] == "deletion"
            && r["ending"] == "crlf"));
        assert!(
            rows.iter()
                .any(|r| r["text"] == "console.log(greet(\"Between\"));"
                    && r["kind"] == "addition"
                    && r["ending"] == "none")
        );
        for (path, expected) in [
            (b"assets/icon.bin".as_slice(), "binary"),
            (b"current", "symlink"),
            (b"vendor/example", "gitlink"),
            (b"config", "metadata"),
            (b"scripts/check.sh", "metadata"),
            (b"src/empty.ts", "text"),
            (b"generated/large.txt", "unavailable"),
        ] {
            let response = read(&manager, &token, detail(&file_id(&result, path)));
            assert_eq!(response["detail"]["kind"], expected);
            if path == b"src/empty.ts" {
                assert_eq!(response["detail"]["hunks"], json!([]));
            }
            if path == b"current" {
                assert_eq!(response["detail"]["new"], "6e6577fe");
            }
        }
    }

    #[test]
    fn unavailable_detail_does_not_extend_idle_and_terminal_worker_result_is_suppressed() {
        let (manager, token, clock) = setup(&[Scope::DiffRead]);
        let result = read(&manager, &token, manifest());
        *clock.lock().unwrap() += Duration::from_secs(4);
        let failure = read(
            &manager,
            &token,
            detail(&file_id(&result, b"generated/large.txt")),
        );
        assert_eq!(failure["detail"]["kind"], "unavailable");
        *clock.lock().unwrap() += Duration::from_secs(1);
        assert_eq!(manager.poll().unwrap(), Some(EndReason::IdleTimeout));
        for unavailable in [false, true] {
            let (manager, token, clock) = setup(&[Scope::DiffRead]);
            let work = manager.prepare_demo_rpc(token.clone(), manifest()).unwrap();
            let result = work.run_with(|work| {
                let (bytes, _) = work.compute()?;
                *clock.lock().unwrap() += Duration::from_secs(5);
                assert_eq!(manager.poll().unwrap(), Some(EndReason::IdleTimeout));
                assert!(manager.lifecycle.cancelled.load(Ordering::Relaxed));
                Ok((bytes, !unavailable))
            });
            assert!(matches!(result, Err(Error::Denied)));
        }
        let (manager, token, _) = setup(&[Scope::DiffRead]);
        assert!(
            manager
                .prepare_demo_rpc(token.clone(), manifest())
                .unwrap()
                .run()
                .is_ok()
        );
        manager.revoke().unwrap();
        assert_eq!(manager.confirm_demo_delivery(&token), Err(Error::Denied));
    }
}
