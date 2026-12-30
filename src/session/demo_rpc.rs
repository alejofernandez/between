//! Versioned synthetic reads. Authority remains in the session manager.
use super::{Error, SessionManager, demo_fixture::GENERATION, diff_wire as wire};
use crate::diff::DiffManifest;
use serde::Deserialize;
use std::sync::{Arc, atomic::Ordering};

#[derive(Deserialize)]
#[serde(tag = "op", deny_unknown_fields)]
pub enum RpcRequest {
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
        after: u64,
    },
    #[serde(rename = "diff:detail")]
    Detail {
        v: u32,
        id: u64,
        resource: String,
        generation: u64,
        #[serde(rename = "fileId")]
        file_id: String,
        /// Load the content of a closed file.
        open: bool,
        /// Number of rows the caller already received.
        after: u64,
    },
    #[serde(rename = "diff:refresh")]
    Refresh {
        v: u32,
        id: u64,
        resource: String,
        /// The generation that is shown now.
        generation: u64,
    },
    /// Unchanged lines that the detail of a file leaves out.
    #[serde(rename = "context:read")]
    Context {
        v: u32,
        id: u64,
        resource: String,
        generation: u64,
        #[serde(rename = "fileId")]
        file_id: String,
        open: bool,
        /// The first line, on the new side.
        start: u32,
        count: u32,
        /// The end of the range that touches rows already shown.
        edge: wire::Edge,
    },
}

impl RpcRequest {
    fn envelope(&self) -> (u32, u64) {
        match self {
            Self::Session { v, id, .. }
            | Self::Manifest { v, id, .. }
            | Self::Detail { v, id, .. }
            | Self::Refresh { v, id, .. }
            | Self::Context { v, id, .. } => (*v, *id),
        }
    }
    pub fn valid(&self) -> bool {
        let (version, id) = self.envelope();
        version == wire::VERSION
            && wire::valid_request_id(id)
            && match self {
                Self::Session { resource, .. } => resource.is_null(),
                Self::Manifest {
                    generation, after, ..
                } => wire::valid_generation(*generation) && wire::valid_position(*after),
                Self::Detail {
                    generation,
                    file_id,
                    after,
                    ..
                } => {
                    wire::valid_generation(*generation)
                        && wire::selection(file_id).is_some()
                        && wire::valid_row(*after)
                }
                Self::Refresh { generation, .. } => wire::valid_refresh(*generation),
                Self::Context {
                    generation,
                    file_id,
                    start,
                    count,
                    ..
                } => {
                    wire::valid_generation(*generation)
                        && wire::selection(file_id).is_some()
                        && wire::valid_range(*start, *count)
                }
            }
    }
}

/// One reserved, authorized RPC. The nonblocking permit is released on drop,
/// including cancellation of the HTTP task before the worker executes.
pub struct DemoWork {
    manager: Arc<SessionManager>,
    presented: String,
    call: RpcRequest,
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
        call: RpcRequest,
    ) -> Result<DemoWork, Error> {
        // Preflight under the lifecycle lock, before taking the work permit.
        let state = self.lifecycle.authenticate(&presented)?;
        if !call.valid() {
            return Err(Error::Denied);
        }
        match &call {
            RpcRequest::Session { .. } => {
                self.policy.authorize("session:read", None)?;
            }
            RpcRequest::Manifest {
                resource,
                generation,
                ..
            }
            | RpcRequest::Detail {
                resource,
                generation,
                ..
            } => {
                self.policy.authorize("diff:read", Some(resource))?;
                if *generation != GENERATION {
                    return Err(Error::Denied);
                }
            }
            // Synthetic data never changes, and its policy cannot grant this.
            RpcRequest::Refresh { resource, .. } => {
                self.policy.authorize("diff:refresh", Some(resource))?;
                return Err(Error::Denied);
            }
            // Its policy cannot grant this either.
            RpcRequest::Context { resource, .. } => {
                self.policy.authorize("context:read", Some(resource))?;
                return Err(Error::Denied);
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
        let cancelled = &self.manager.lifecycle.cancelled;
        let mut budget = wire::Budget::new(cancelled);
        let comparison = self.manager.policy.comparison;
        let (_, id) = self.call.envelope();
        if matches!(self.call, RpcRequest::Session { .. }) {
            return wire::session_reply(
                id,
                comparison.as_str(),
                GENERATION,
                &self.manager.policy.scopes(),
                None,
                &budget,
            )
            .map(|bytes| (bytes, true))
            .map_err(|_| Error::Unavailable);
        }
        let snapshot = &self.manager.demo;
        let manifest =
            DiffManifest::from_entries(GENERATION, &snapshot.base, &snapshot.target, cancelled)
                .map_err(|_| Error::Unavailable)?;
        match &self.call {
            RpcRequest::Manifest { after, .. } => wire::manifest_reply(
                id,
                comparison.as_str(),
                comparison.synthetic_text(),
                &manifest,
                *after,
                &mut budget,
            )
            .map(|bytes| (bytes, true))
            .map_err(|error| match error {
                wire::ConversionError::Selection => Error::Denied,
                _ => Error::Unavailable,
            }),
            RpcRequest::Detail {
                file_id,
                open,
                after,
                ..
            } => wire::detail_reply(
                id,
                comparison.as_str(),
                &manifest,
                file_id,
                *open,
                *after,
                // Every demo entry already holds its content.
                |change| Ok([change.base().cloned(), change.target().cloned()]),
                &mut budget,
            )
            .map(|reply| (reply.bytes, !reply.unavailable))
            .map_err(|error| match error {
                wire::ConversionError::Selection => Error::Denied,
                _ => Error::Unavailable,
            }),
            RpcRequest::Session { .. }
            | RpcRequest::Refresh { .. }
            | RpcRequest::Context { .. } => Err(Error::Denied),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{ComparisonId, EndReason, Policy, Scope, TimeLimits};
    use serde_json::{Value, json};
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
    fn manifest() -> RpcRequest {
        RpcRequest::Manifest {
            v: 11,
            id: 1,
            resource: "demo-a".into(),
            generation: 1,
            after: 0,
        }
    }
    fn detail(id: &str) -> RpcRequest {
        RpcRequest::Detail {
            v: 11,
            id: 2,
            resource: "demo-a".into(),
            generation: 1,
            file_id: id.into(),
            open: false,
            after: 0,
        }
    }
    fn read(manager: &Arc<SessionManager>, token: &str, call: RpcRequest) -> Value {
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
                RpcRequest::Session {
                    v: 11,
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
                RpcRequest::Manifest {
                    v: 11,
                    id: 1,
                    resource: "demo-b".into(),
                    generation: 1,
                    after: 0
                }
            ),
            Err(Error::Denied)
        ));
        assert!(matches!(
            manager.prepare_demo_rpc(
                token.clone(),
                RpcRequest::Manifest {
                    v: 11,
                    id: 1,
                    resource: "demo-a".into(),
                    generation: 2,
                    after: 0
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
            .prepare_demo_rpc(token.clone(), detail("f2000"))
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
        assert_eq!(files.len(), 14);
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
            (b"generated/large.txt", "text"),
        ] {
            let response = read(&manager, &token, detail(&file_id(&result, path)));
            assert_eq!(response["detail"]["kind"], expected);
            if path == b"generated/large.txt" {
                let row = &response["detail"]["hunks"][0]["rows"][0];
                assert_eq!(row["cut"], json!({"before": 0, "after": 3585}));
            }
            if path == b"assets/icon.bin" {
                let side = |id: &str| json!({"size":2,"oid":id.repeat(20)});
                assert_eq!(response["detail"]["old"], side("05"));
                assert_eq!(response["detail"]["new"], side("0c"));
            }
            if path == b"src/empty.ts" {
                assert_eq!(response["detail"]["hunks"], json!([]));
            }
            if path == b"current" {
                assert_eq!(response["detail"]["new"], "6e6577fe");
            }
        }
    }

    // ADR 0022: the demo shows both openable reasons and a file above the limit.
    #[test]
    fn closed_files_open_only_on_request() {
        let (manager, token, _) = setup(&[Scope::DiffRead]);
        let list = read(&manager, &token, manifest());
        let call = |id: &str, open| {
            let mut call = detail(id);
            if let RpcRequest::Detail { open: value, .. } = &mut call {
                *value = open;
            }
            call
        };
        let denied = |id: &str| {
            let work = manager.prepare_demo_rpc(token.clone(), call(id, true));
            matches!(work.and_then(DemoWork::run), Err(Error::Denied))
        };
        let mut closed = Vec::new();
        for file in list["files"].as_array().unwrap() {
            let id = file["id"].as_str().unwrap();
            let shown = read(&manager, &token, call(id, false))["detail"].clone();
            if file["closed"].is_null() {
                assert_ne!(shown["kind"], "closed");
                assert!(denied(id));
                continue;
            }
            assert_eq!(shown["kind"], "closed");
            assert_eq!(shown["reason"], file["closed"]);
            closed.push(file["closed"].as_str().unwrap().to_owned());
            if shown["openable"] == true {
                let opened = read(&manager, &token, call(id, true));
                assert_eq!(opened["detail"]["kind"], "text");
            } else {
                assert!(shown["new"]["size"].as_u64().unwrap() > 4 * 1024 * 1024);
                assert!(denied(id));
            }
        }
        closed.sort_unstable();
        assert_eq!(closed, ["large", "large", "lockfile"]);
    }

    // M2-05, SR-31: positions outside the list are denied by the dispatcher.
    #[test]
    fn denies_positions_outside_the_list() {
        let (manager, token, _) = setup(&[Scope::DiffRead]);
        let at = |after| RpcRequest::Manifest {
            v: 11,
            id: 1,
            resource: "demo-a".into(),
            generation: 1,
            after,
        };
        assert_eq!(read(&manager, &token, at(13))["files"][0]["id"], "f14");
        for after in [14, 1999, 2000, u64::MAX] {
            let result = manager
                .prepare_demo_rpc(token.clone(), at(after))
                .and_then(DemoWork::run);
            assert!(matches!(result, Err(Error::Denied)), "after {after}");
        }
    }

    // US-029, SR-31: the demo has a file with a second page. Positions that no
    // page has are denied, and every page of a closed file needs `open`.
    #[test]
    fn pages_of_a_long_detail() {
        let (manager, token, _) = setup(&[Scope::DiffRead]);
        let list = read(&manager, &token, manifest());
        let at = |path: &[u8], open, after| RpcRequest::Detail {
            v: 11,
            id: 2,
            resource: "demo-a".into(),
            generation: 1,
            file_id: file_id(&list, path),
            open,
            after,
        };
        let records = b"data/records.csv".as_slice();
        let first = read(&manager, &token, at(records, true, 0))["detail"].clone();
        assert_eq!(
            (&first["total"], &first["after"]),
            (&json!(2060), &json!(0))
        );
        assert_eq!(first["hunks"].as_array().unwrap().len(), 1);
        assert_eq!(first["hunks"][0]["rows"].as_array().unwrap().len(), 2048);
        assert_eq!(first["hunks"][0]["continues"], false);
        let second = read(&manager, &token, at(records, true, 2048))["detail"].clone();
        assert_eq!(
            (&second["total"], &second["after"]),
            (&json!(2060), &json!(2048))
        );
        assert_eq!(second["hunks"].as_array().unwrap().len(), 2);
        assert_eq!(second["hunks"][0]["continues"], true);
        assert_eq!(second["hunks"][0]["rows"][0]["kind"], "addition");
        assert_eq!(second["hunks"][1]["continues"], false);
        for (path, open, after) in [
            (records, true, 2060),
            (records, true, 262_143),
            (records, true, 262_144),
            (records, true, u64::MAX),
            (records, false, 2048),
            (b"src/greeting.ts", false, 100),
            (b"src/empty.ts", false, 1),
            (b"assets/icon.bin", false, 1),
            (b"scripts/check.sh", false, 1),
        ] {
            let result = manager
                .prepare_demo_rpc(token.clone(), at(path, open, after))
                .and_then(DemoWork::run);
            assert!(matches!(result, Err(Error::Denied)), "after {after}");
        }
    }

    #[test]
    fn unavailable_detail_does_not_extend_idle_and_terminal_worker_result_is_suppressed() {
        let (mut manager, token, clock) = setup(&[Scope::DiffRead]);
        // The demo has no unavailable detail, so add a file with too many lines.
        let id = gix_hash::ObjectId::from_bytes_or_panic(&[24; 20]);
        let lines = vec![b'\n'; crate::diff::MAX_LINES + 1];
        let kind = crate::repository::CapturedEntryKind::Regular;
        let file = crate::repository::CapturedEntry::synthetic(b"z", id, kind, Some(&lines));
        Arc::get_mut(&mut manager).unwrap().demo.target.push(file);
        let result = read(&manager, &token, manifest());
        *clock.lock().unwrap() += Duration::from_secs(4);
        let failure = read(&manager, &token, detail(&file_id(&result, b"z")));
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

    // docs/API.md is the contract. Its examples must be what the backend answers.
    #[test]
    fn api_document_examples_match_the_backend() {
        let document = include_str!("../../docs/API.md");
        let (manager, token, _) = setup(&[Scope::SessionRead, Scope::DiffRead]);
        let (mut request, mut checked) = (None, 0);
        for part in document.split("\n```json ").skip(1) {
            let (label, rest) = part.split_once('\n').unwrap();
            let (json, _) = rest.split_once("\n```").unwrap();
            match label {
                "request" => {
                    assert!(request.is_none(), "request without a reply: {json}");
                    request = Some(serde_json::from_str::<RpcRequest>(json).expect(json));
                }
                "reply" => {
                    let call = request.take().expect("reply without a request");
                    let bytes = manager
                        .prepare_demo_rpc(token.clone(), call)
                        .and_then(DemoWork::run)
                        .expect(json);
                    let actual: Value = serde_json::from_slice(&bytes).unwrap();
                    assert_eq!(actual, serde_json::from_str::<Value>(json).expect(json));
                    checked += 1;
                }
                // The demo has none. Compared in diff_wire/detail_tests.rs.
                "limits" | "unavailable" => {}
                // Answered in repository_session/tests/refresh.rs. The demo denies it.
                "refresh_request" => {
                    let mut call: RpcRequest = serde_json::from_str(json).expect(json);
                    assert!(call.valid());
                    if let RpcRequest::Refresh { resource, .. } = &mut call {
                        *resource = "demo-a".into();
                    }
                    let result = manager.prepare_demo_rpc(token.clone(), call);
                    assert!(matches!(result, Err(Error::Denied)), "{json}");
                }
                // Answered in repository_session/tests/context.rs.
                "context_request" => {
                    let mut call: RpcRequest = serde_json::from_str(json).expect(json);
                    assert!(call.valid());
                    if let RpcRequest::Context { resource, .. } = &mut call {
                        *resource = "demo-a".into();
                    }
                    let result = manager.prepare_demo_rpc(token.clone(), call);
                    assert!(matches!(result, Err(Error::Denied)), "{json}");
                }
                "refresh_reply" | "context_reply" => {}
                // Not an RPC. Parsed in review/tests.rs.
                "review" => {}
                other => panic!("unknown example: {other}"),
            }
        }
        assert!(request.is_none());
        assert_eq!(checked, 12);
    }
}
