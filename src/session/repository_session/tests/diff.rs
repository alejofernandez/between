//! Computed repository responses through the authorized snapshot dispatcher.
use super::*;
use serde_json::{Value, json};

// SR-10–SR-14, SR-31, SR-40: normal computed detail uses the captured generation.
#[test]
fn computed_manifest_and_detail_from_authorized_capture() {
    let (repo, _) = staged_and_work();
    let (manager, token, _) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let (id, _, generation) = summary(&manager, &token);
    let RepositoryResponse::Manifest { bytes, .. } = manager
        .dispatch(
            &token,
            RepositoryRequest::Manifest {
                comparison_id: &id,
                generation,
                request_id: 17,
                after: 0,
            },
        )
        .expect("authorized captured manifest")
    else {
        panic!("expected manifest")
    };
    let manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(manifest["id"], 17);
    assert_eq!(manifest["result"]["id"], id);
    assert_eq!(manifest["result"]["generation"], generation);
    assert_eq!(manifest["result"]["files"][0]["id"], "f1");
    assert!(manifest["result"]["files"][0].get("detail").is_none());
    let RepositoryResponse::Detail {
        bytes,
        unavailable: false,
        ..
    } = manager
        .dispatch(
            &token,
            RepositoryRequest::Detail {
                comparison_id: &id,
                generation,
                request_id: 18,
                file_id: "f1",
                open: false,
                after: 0,
            },
        )
        .expect("authorized selected detail")
    else {
        panic!("expected detail")
    };
    let detail: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(detail["id"], 18);
    assert_eq!(detail["result"]["id"], id);
    assert_eq!(detail["result"]["generation"], generation);
    assert_eq!(detail["result"]["fileId"], "f1");
    let rows = detail["result"]["detail"]["hunks"][0]["rows"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| row["kind"] == "deletion"
        && row["text"] == "fixture-staged"
        && row["ending"] == "none"));
    assert!(rows.iter().any(|row| row["kind"] == "addition"
        && row["text"] == "fixture-work"
        && row["ending"] == "none"));
}

pub(super) fn manifest(id: &str, generation: u64) -> RepositoryRequest<'_> {
    RepositoryRequest::Manifest {
        comparison_id: id,
        generation,
        request_id: 17,
        after: 0,
    }
}

pub(super) fn detail<'a>(
    id: &'a str,
    generation: u64,
    selection: &'a str,
) -> RepositoryRequest<'a> {
    detail_page(id, generation, selection, false, 0)
}

pub(super) fn open<'a>(id: &'a str, generation: u64, selection: &'a str) -> RepositoryRequest<'a> {
    detail_page(id, generation, selection, true, 0)
}

pub(super) fn detail_page<'a>(
    id: &'a str,
    generation: u64,
    selection: &'a str,
    open: bool,
    after: u64,
) -> RepositoryRequest<'a> {
    RepositoryRequest::Detail {
        comparison_id: id,
        generation,
        request_id: 18,
        file_id: selection,
        open,
        after,
    }
}

pub(super) fn json_response(response: RepositoryResponse) -> Value {
    let (generation, bytes) = match response {
        RepositoryResponse::Manifest { generation, bytes }
        | RepositoryResponse::Detail {
            generation, bytes, ..
        } => (generation, bytes),
        _ => panic!("expected a computed response"),
    };
    assert!(bytes.len() <= 256 * 1024);
    let json: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["v"], 5);
    assert_eq!(json["result"]["generation"], generation);
    json
}

pub(super) fn files(
    manager: &RepositorySessionManager,
    token: &str,
    id: &str,
    generation: u64,
) -> Value {
    let result = json_response(manager.dispatch(token, manifest(id, generation)).unwrap());
    assert_eq!(result["id"], 17);
    assert_eq!(result["result"]["id"], id);
    result["result"]["files"].clone()
}

pub(super) fn file<'a>(files: &'a Value, path: &[u8]) -> &'a Value {
    let hex = encode_hex(path);
    files
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["newPath"] == hex || f["oldPath"] == hex)
        .expect("changed file")
}

pub(super) fn selection<'a>(files: &'a Value, path: &[u8]) -> &'a str {
    file(files, path)["id"].as_str().unwrap()
}

pub(super) fn selected_detail(
    manager: &RepositorySessionManager,
    token: &str,
    id: &str,
    generation: u64,
    selection: &str,
) -> Value {
    let result = json_response(
        manager
            .dispatch(token, detail(id, generation, selection))
            .unwrap(),
    );
    assert_eq!(result["id"], 18);
    assert_eq!(result["result"]["id"], id);
    assert_eq!(result["result"]["fileId"], selection);
    result["result"]["detail"].clone()
}

pub(super) fn reconstructed(detail: &Value, side: &str) -> Vec<u8> {
    let mut result = Vec::new();
    for hunk in detail["hunks"].as_array().unwrap() {
        for row in hunk["rows"].as_array().unwrap() {
            if row[side].is_null() {
                continue;
            }
            result.extend_from_slice(row["text"].as_str().unwrap().as_bytes());
            match row["ending"].as_str().unwrap() {
                "lf" => result.push(b'\n'),
                "crlf" => result.extend_from_slice(b"\r\n"),
                "none" => (),
                _ => panic!("bad terminator"),
            }
        }
    }
    result
}

// SR-23, SR-28, SR-29, SR-40: real synthetic Git tree/index capture, exact
// content fidelity, separate metadata and selected detail, and redacted Debug.
#[test]
fn computed_variants_preserve_captured_bytes_modes_and_rename_identity() {
    let repo = Repo::new();
    let empty = repo.write_object(Kind::Blob, b"");
    let unchanged = repo.write_object(Kind::Blob, b"unchanged-secret-fixture");
    let rename = repo.write_object(Kind::Blob, b"rename-fixture");
    let old_text = b"context\nold-fixture\r\n";
    let new_text = b"context\nnew-fixture";
    let old = repo.write_object(Kind::Blob, old_text);
    let new = repo.write_object(Kind::Blob, new_text);
    let binary = repo.write_object(Kind::Blob, b"binary\0\xff");
    let link = repo.write_object(Kind::Blob, b"../target\xff");
    let gitlink = ObjectId::from_hex(b"3333333333333333333333333333333333333333").unwrap();
    let base = make_commit(
        &repo,
        &[
            (0o100644, b"delete-empty-a", empty),
            (0o100644, b"delete-empty-b", empty),
            (0o100644, b"mode", unchanged),
            (0o100644, b"old-rename", rename),
            (0o100644, b"same", unchanged),
            (0o100644, b"text", old),
            (0o100644, b"type", old),
        ],
        &[],
    );
    write_ref(&repo, "HEAD", base.to_string().as_bytes());
    fs::write(
        repo.git.join("index"),
        index(
            2,
            &[
                (0o100644, binary, b"binary", 0, None),
                (0o100644, empty, b"empty-a", 0, None),
                (0o100644, empty, b"empty-b", 0, None),
                (0o120000, link, b"link", 0, None),
                (0o100755, unchanged, b"mode", 0, None),
                (0o100644, rename, b"new-rename", 0, None),
                (0o100644, new, b"raw\xff", 0, None),
                (0o100644, unchanged, b"same", 0, None),
                (0o160000, gitlink, b"submodule", 0, None),
                (0o100644, new, b"text", 0, None),
                (0o120000, link, b"type", 0, None),
            ],
            b"",
        ),
    )
    .unwrap();
    let (manager, token, _) = redeemed(owner(&repo, b"HEAD", b"INDEX"), SCOPES, limits(), 1);
    let (id, _, generation) = summary(&manager, &token);
    let response = manager.dispatch(&token, manifest(&id, generation)).unwrap();
    let debug = format!("{response:?}");
    for sentinel in [
        &id,
        &token,
        &encode_hex(b"raw\xff"),
        &"old-rename".into(),
        &"unchanged-secret-fixture".into(),
    ] {
        assert!(!debug.contains(sentinel));
    }
    let decoded = json_response(response);
    let files = &decoded["result"]["files"];
    assert_eq!(files.as_array().unwrap().len(), 12);
    assert!(
        files
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f.get("detail").is_none())
    );
    assert!(!decoded.to_string().contains(&encode_hex(b"same")));
    assert_eq!(file(files, b"new-rename")["change"], "renamed");
    assert_eq!(
        file(files, b"new-rename")["oldPath"],
        encode_hex(b"old-rename")
    );
    assert_eq!(file(files, b"raw\xff")["newPath"], encode_hex(b"raw\xff"));
    assert_eq!(file(files, b"mode")["oldMode"], "100644");
    assert_eq!(file(files, b"mode")["newMode"], "100755");
    assert_eq!(file(files, b"mode")["change"], "mode-changed");
    assert_eq!(file(files, b"type")["change"], "type-changed");
    for (path, expected) in [
        (b"new-rename".as_slice(), "metadata"),
        (b"mode", "metadata"),
        (b"type", "metadata"),
        (b"binary", "binary"),
        (b"link", "symlink"),
        (b"submodule", "gitlink"),
        (b"empty-a", "text"),
        (b"delete-empty-a", "text"),
    ] {
        let d = selected_detail(&manager, &token, &id, generation, selection(files, path));
        assert_eq!(d["kind"], expected);
        if path == b"link" {
            assert_eq!(d["new"], encode_hex(b"../target\xff"));
        }
        if path == b"submodule" {
            assert_eq!(d["new"], gitlink.to_string());
        }
        if path == b"empty-a" || path == b"delete-empty-a" {
            assert_eq!(d["hunks"], json!([]));
        }
    }
    let response = manager
        .dispatch(&token, detail(&id, generation, selection(files, b"text")))
        .unwrap();
    let debug = format!("{response:?}");
    for sentinel in [
        id.as_str(),
        token.as_str(),
        "old-fixture",
        "new-fixture",
        selection(files, b"text"),
    ] {
        assert!(!debug.contains(sentinel));
    }
    let decoded = json_response(response);
    let d = &decoded["result"]["detail"];
    assert_eq!(d["hunks"][0]["oldStart"], 1);
    assert_eq!(d["hunks"][0]["newStart"], 1);
    assert_eq!(d["hunks"][0]["oldCount"], 2);
    assert_eq!(d["hunks"][0]["newCount"], 2);
    assert_eq!(reconstructed(d, "old"), old_text);
    assert_eq!(reconstructed(d, "new"), new_text);
}

// SR-10–SR-14, SR-40: syntactic checks and immutable grants precede owner access.
#[test]
fn authorization_and_invalid_selection_precede_protected_work() {
    let (repo, _) = staged_and_work();
    let (a, a_token, clock) = redeemed(
        owner(&repo, b"INDEX", b"WORK"),
        &[Scope::DiffRead],
        limits(),
        1,
    );
    let (b, b_token, _) = redeemed(
        owner(&repo, b"INDEX", b"WORK"),
        &[Scope::DiffRefresh],
        limits(),
        3,
    );
    let id = a.comparison_id.clone();
    let other = b.comparison_id.clone();
    clock.advance(4);
    {
        let _locked_a = a.owner.lock().unwrap();
        let _locked_b = b.owner.lock().unwrap();
        for request in [manifest(&id, 1), detail(&id, 1, "f1")] {
            assert_eq!(a.dispatch(&b_token, request), Err(DENIED));
            assert_eq!(
                a.dispatch(&a_token, request),
                Err(RepositorySessionError::Busy)
            );
        }
        for request in [
            manifest(&other, 1),
            detail(&other, 1, "f1"),
            manifest(&id, 0),
            manifest(&id, 2_147_483_648),
            RepositoryRequest::Manifest {
                comparison_id: &id,
                generation: 1,
                request_id: 0,
                after: 0,
            },
            RepositoryRequest::Manifest {
                comparison_id: &id,
                generation: 1,
                request_id: 1,
                after: 2000,
            },
            RepositoryRequest::Detail {
                comparison_id: &id,
                generation: 1,
                request_id: 9_007_199_254_740_992,
                file_id: "f1",
                open: false,
                after: 0,
            },
            detail_page(&id, 1, "f1", false, 262_144),
        ] {
            assert_eq!(a.dispatch(&a_token, request), Err(DENIED));
        }
        for malformed in [
            "f0",
            "f01",
            "f2001",
            "f999999999999999999999",
            "f1\n",
            "f-1",
            "file",
            "",
            "f١",
        ] {
            assert_eq!(a.dispatch(&a_token, detail(&id, 1, malformed)), Err(DENIED));
        }
        assert_eq!(b.dispatch(&b_token, manifest(&other, 1)), Err(DENIED));
        assert_eq!(b.dispatch(&b_token, detail(&other, 1, "f1")), Err(DENIED));
    }
    assert_eq!(
        a.dispatch(&a_token, manifest(&id, 2)),
        Err(RepositorySessionError::Snapshot(
            SnapshotError::StaleGeneration
        ))
    );
    assert_eq!(
        a.dispatch(&a_token, detail(&id, 2, "f1")),
        Err(RepositorySessionError::Snapshot(
            SnapshotError::StaleGeneration
        ))
    );
    assert_eq!(a.dispatch(&a_token, detail(&id, 1, "f2000")), Err(DENIED));
    clock.advance(1);
    assert_eq!(a.poll(), Ok(Some(EndReason::IdleTimeout)));
    assert_eq!(a.dispatch(&a_token, detail(&id, 1, "f1")), Err(DENIED));
    // Poisoned owner must also deny new reads, while unrelated scope denial is
    // preserved by the pre-lock checks.
    let (manager, token, _) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 5);
    let id = manager.comparison_id.clone();
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            let _owner = manager.owner.lock().unwrap();
            panic!("synthetic poison");
        }))
        .is_err()
    );
    assert_eq!(
        manager.dispatch(&token, manifest(&id, 1)),
        Err(RepositorySessionError::Session(Error::Unavailable))
    );
    assert_eq!(
        manager.dispatch(&token, detail(&id, 1, "f1")),
        Err(RepositorySessionError::Session(Error::Unavailable))
    );
}

// SR-12, SR-40: stored bytes and selection stay stable across failed refresh.
#[test]
fn computed_diff_refresh_is_atomic_and_generation_scoped() {
    let (repo, _) = staged_and_work();
    let (manager, token, _) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let id = manager.comparison_id.clone();
    let before = manager.dispatch(&token, manifest(&id, 1)).unwrap();
    let old = manager.dispatch(&token, detail(&id, 1, "f1")).unwrap();
    fs::write(root(&repo).join("file"), b"new-work\n").unwrap();
    let missing = ObjectId::from_hex(b"4444444444444444444444444444444444444444").unwrap();
    write_stage(&repo, missing);
    assert_eq!(manager.dispatch(&token, manifest(&id, 1)).unwrap(), before);
    assert_eq!(manager.dispatch(&token, detail(&id, 1, "f1")).unwrap(), old);
    assert_eq!(
        manager.dispatch(&token, refresh(&id, 1)),
        Err(RepositorySessionError::Snapshot(SnapshotError::Read(
            ReaderError::MissingObject
        )))
    );
    assert_eq!(manager.dispatch(&token, manifest(&id, 1)).unwrap(), before);
    assert_eq!(manager.dispatch(&token, detail(&id, 1, "f1")).unwrap(), old);
    write_stage(&repo, repo.write_object(Kind::Blob, b"new-index\r\n"));
    assert_eq!(
        manager.dispatch(&token, refresh(&id, 1)),
        Ok(RepositoryResponse::Refreshed { generation: 2 })
    );
    for request in [manifest(&id, 1), detail(&id, 1, "f1")] {
        assert_eq!(
            manager.dispatch(&token, request),
            Err(RepositorySessionError::Snapshot(
                SnapshotError::StaleGeneration
            ))
        );
    }
    let new = selected_detail(&manager, &token, &id, 2, "f1");
    assert_eq!(reconstructed(&new, "old"), b"new-index\r\n");
    assert_eq!(reconstructed(&new, "new"), b"new-work\n");
    assert_ne!(manager.dispatch(&token, manifest(&id, 2)).unwrap(), before);
}

#[test]
fn merge_base_computed_diff_pins_original_committed_content() {
    let repo = Repo::new();
    let old = repo.write_object(Kind::Blob, b"ancestor\n");
    let left = repo.write_object(Kind::Blob, b"left\n");
    let right = repo.write_object(Kind::Blob, b"right\n");
    let base = make_commit(&repo, &[(0o100644, b"file", old)], &[]);
    let base_tip = make_commit(&repo, &[(0o100644, b"file", left)], &[base]);
    let target_tip = make_commit(&repo, &[(0o100644, b"file", right)], &[base]);
    write_ref(&repo, "refs/heads/main", base_tip.to_string().as_bytes());
    write_ref(&repo, "refs/heads/topic", target_tip.to_string().as_bytes());
    let (manager, token, _) = redeemed(owner(&repo, b"main", b"topic"), SCOPES, limits(), 1);
    let (id, scopes, _) = summary(&manager, &token);
    assert!(!scopes.contains(&Scope::DiffRefresh));
    write_ref(&repo, "refs/heads/main", target_tip.to_string().as_bytes());
    write_ref(&repo, "refs/heads/topic", base_tip.to_string().as_bytes());
    assert_eq!(files(&manager, &token, &id, 1).as_array().unwrap().len(), 1);
    let d = selected_detail(&manager, &token, &id, 1, "f1");
    assert_eq!(reconstructed(&d, "old"), b"ancestor\n");
    assert_eq!(reconstructed(&d, "new"), b"right\n");
    assert_eq!(manager.dispatch(&token, refresh(&id, 1)), Err(DENIED));
}

pub(super) fn page(id: &str, generation: u64, after: u64) -> RepositoryRequest<'_> {
    RepositoryRequest::Manifest {
        comparison_id: id,
        generation,
        request_id: 17,
        after,
    }
}

fn work_files(count: usize) -> Repo {
    let repo = Repo::new();
    for n in 0..count {
        fs::write(root(&repo).join(format!("file-{n:04}")), b"fixture\n").unwrap();
    }
    repo
}

// SR-31, SR-08: the list is paged past 64 entries. Above 2,000 the comparison
// is reported as unlisted, which is a successful read that denies selection.
#[test]
fn large_lists_are_paged_and_unlisted_lists_deny_selection() {
    let repo = work_files(65);
    let (manager, token, clock) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let id = manager.comparison_id.clone();
    let first = json_response(manager.dispatch(&token, page(&id, 1, 0)).unwrap());
    assert_eq!(first["result"]["total"], 65);
    assert_eq!(first["result"]["files"].as_array().unwrap().len(), 65);
    let second = json_response(manager.dispatch(&token, page(&id, 1, 64)).unwrap());
    assert_eq!(second["result"]["files"][0]["id"], "f65");
    assert_eq!(
        selected_detail(&manager, &token, &id, 1, "f65")["kind"],
        "text"
    );
    for request in [page(&id, 1, 65), page(&id, 1, 2000), detail(&id, 1, "f66")] {
        assert_eq!(manager.dispatch(&token, request), Err(DENIED));
    }
    for n in 65..2001 {
        fs::write(root(&repo).join(format!("file-{n:04}")), b"fixture\n").unwrap();
    }
    assert_eq!(
        manager.dispatch(&token, refresh(&id, 1)),
        Ok(RepositoryResponse::Refreshed { generation: 2 })
    );
    clock.advance(4);
    let unlisted = json_response(manager.dispatch(&token, page(&id, 2, 0)).unwrap());
    assert_eq!(unlisted["result"]["listed"], false);
    assert_eq!(unlisted["result"]["total"], 2001);
    assert_eq!(unlisted["result"]["files"], json!([]));
    clock.advance(4); // the unlisted result was successful activity
    assert_eq!(manager.poll(), Ok(None));
    for request in [
        page(&id, 2, 1),
        detail(&id, 2, "f1"),
        detail(&id, 2, "f2000"),
    ] {
        assert_eq!(manager.dispatch(&token, request), Err(DENIED));
    }
    clock.advance(1);
    assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));
}

// SR-08, SR-09, SR-12, SR-32: every later page repeats the earlier checks.
#[test]
fn later_pages_recheck_generation_session_and_cancellation() {
    let repo = work_files(65);
    let (manager, token, _) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let id = manager.comparison_id.clone();
    assert!(manager.dispatch(&token, page(&id, 1, 0)).is_ok());
    assert_eq!(
        manager.dispatch(&token, refresh(&id, 1)),
        Ok(RepositoryResponse::Refreshed { generation: 2 })
    );
    assert_eq!(
        manager.dispatch(&token, page(&id, 1, 64)),
        Err(RepositorySessionError::Snapshot(
            SnapshotError::StaleGeneration
        ))
    );
    let cancelled = manager.dispatch_with(&token, page(&id, 2, 64), |owner, request| {
        assert_eq!(manager.revoke(), Ok(EndReason::Revoked));
        let result = manager.execute(owner, request);
        assert_eq!(result, Err(RepositorySessionError::DiffCancelled));
        result
    });
    assert_eq!(cancelled, Err(DENIED));
    assert_eq!(manager.dispatch(&token, page(&id, 2, 64)), Err(DENIED));
}

#[test]
fn detail_limits_are_correlated_unavailable_and_other_files_remain_usable() {
    let repo = Repo::new();
    // Each line is below its limit. JSON escaping pushes the encoded rows over
    // the 256 KiB of one response, so they need a second page.
    let mut escaped = Vec::new();
    for _ in 0..64 {
        escaped.extend_from_slice(&vec![1; 700]);
        escaped.push(b'\n');
    }
    fs::write(root(&repo).join("a-escaped"), escaped).unwrap();
    fs::write(root(&repo).join("b-field"), vec![b'x'; 4096]).unwrap();
    fs::write(
        root(&repo).join("c-over-field"),
        [b"y\n".as_slice(), &[b'y'; 4097]].concat(),
    )
    .unwrap();
    fs::write(root(&repo).join("d-good"), b"fixture\n").unwrap();
    fs::write(root(&repo).join("e-rows"), b"x\n".repeat(2049)).unwrap();
    let (manager, token, clock) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let id = manager.comparison_id.clone();
    let files = files(&manager, &token, &id, 1);
    let good = selection(&files, b"d-good");
    let field = selected_detail(&manager, &token, &id, 1, selection(&files, b"b-field"));
    assert_eq!(reconstructed(&field, "new").len(), 4096);
    for (path, total, first) in [(b"a-escaped".as_slice(), 64, 61), (b"e-rows", 2049, 2048)] {
        let file = selection(&files, path);
        let mut rows = Vec::new();
        for after in [0, first] {
            let request = detail_page(&id, 1, file, false, after);
            let page = json_response(manager.dispatch(&token, request).unwrap());
            let page = &page["result"]["detail"];
            assert_eq!(
                (&page["total"], &page["after"]),
                (&json!(total), &json!(after))
            );
            rows.extend(reconstructed(page, "new"));
        }
        assert_eq!(
            rows,
            fs::read(root(&repo).join(std::str::from_utf8(path).unwrap())).unwrap()
        );
        let request = detail_page(&id, 1, file, false, total);
        assert_eq!(manager.dispatch(&token, request), Err(DENIED));
    }
    clock.advance(4);
    assert_eq!(
        selected_detail(&manager, &token, &id, 1, good)["kind"],
        "text"
    ); // successful renewal
    clock.advance(4);
    // Any page can answer that the detail is unavailable.
    for after in [0, 1] {
        let f = selection(&files, b"c-over-field");
        let request = detail_page(&id, 1, f, false, after);
        let response = manager.dispatch(&token, request).unwrap();
        assert!(matches!(
            response,
            RepositoryResponse::Detail {
                unavailable: true,
                ..
            }
        ));
        let response = json_response(response);
        assert_eq!(response["id"], 18);
        assert_eq!(response["result"]["fileId"], f);
        assert_eq!(response["result"]["id"], id);
        assert_eq!(
            response["result"]["detail"],
            json!({"kind":"unavailable","reason":"limit"})
        );
    }
    clock.advance(1);
    assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));
}

// Deep paths are created as synthetic tree objects so the exercise is independent
// of OS working-directory path length. All raw paths are below the reader cap.
fn nested_commit(repo: &Repo, component_count: usize, leaves: usize, blob: ObjectId) -> ObjectId {
    let mut tree_body = Vec::new();
    for i in 0..leaves {
        tree_body.extend(format!("100644 leaf-{i:02}\0").as_bytes());
        tree_body.extend(blob.as_slice());
    }
    let mut tree = repo.write_object(Kind::Tree, &tree_body);
    for _ in 0..component_count {
        let mut body = Vec::new();
        body.extend(b"40000 ");
        body.extend(&[b'a'; 250]);
        body.push(0);
        body.extend(tree.as_slice());
        tree = repo.write_object(Kind::Tree, &body);
    }
    commit(repo, tree, &[], "synthetic-deep", 1)
}

#[test]
fn deep_paths_are_listed_within_the_path_limit() {
    // Raw paths above 2048 bytes and a total above one response both list.
    for (components, leaf_count) in [(9, 1), (6, 64), (16, 16)] {
        let repo = Repo::new();
        let old = repo.write_object(Kind::Blob, b"old\n");
        let new = repo.write_object(Kind::Blob, b"new\n");
        let old_commit = nested_commit(&repo, components, leaf_count, old);
        let new_commit = nested_commit(&repo, components, leaf_count, new);
        let owner = SnapshotOwner::new(
            repo.open().unwrap(),
            old_commit.to_string().as_bytes(),
            new_commit.to_string().as_bytes(),
            Some(ComparisonMode::Direct),
            &AtomicBool::new(false),
        )
        .unwrap();
        let (manager, token, _) = redeemed(owner, SCOPES, limits(), 1);
        let id = manager.comparison_id.clone();
        let mut after = 0;
        while after < leaf_count {
            let response = json_response(
                manager
                    .dispatch(&token, page(&id, 1, after as u64))
                    .unwrap(),
            );
            after += response["result"]["files"].as_array().unwrap().len();
        }
        assert_eq!(after, leaf_count);
        assert_eq!(
            selected_detail(&manager, &token, &id, 1, &format!("f{leaf_count}"))["kind"],
            "text"
        );
    }
}

// SR-08/SR-09, SR-32: completed success, unavailable, and error may only
// return while the session is active, and cancellation reaches actual work.
#[test]
fn terminal_lifecycle_suppresses_all_computed_outcomes_and_cancels_work() {
    for revoked in [true, false] {
        for scenario in 0..3 {
            let repo = Repo::new();
            fs::write(root(&repo).join("a-good"), b"fixture\n").unwrap();
            fs::write(root(&repo).join("b-large"), vec![b'x'; 4097]).unwrap();
            let (manager, token, clock) =
                redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
            let id = manager.comparison_id.clone();
            let result = manager.dispatch_with(
                &token,
                detail(&id, 1, ["f1", "f2", "f64"][scenario]),
                |owner, request| {
                    let result = manager.execute(owner, request);
                    match scenario {
                        0 => assert!(matches!(
                            result,
                            Ok(RepositoryResponse::Detail {
                                unavailable: false,
                                ..
                            })
                        )),
                        1 => assert!(matches!(
                            result,
                            Ok(RepositoryResponse::Detail {
                                unavailable: true,
                                ..
                            })
                        )),
                        _ => assert_eq!(result, Err(DENIED)),
                    }
                    assert_eq!(
                        manager.dispatch(&token, manifest(&id, 1)),
                        Err(RepositorySessionError::Busy)
                    );
                    if revoked {
                        assert_eq!(manager.revoke(), Ok(EndReason::Revoked));
                    } else {
                        clock.advance(5);
                        assert_eq!(manager.poll(), Ok(Some(EndReason::IdleTimeout)));
                    }
                    assert!(manager.lifecycle.cancelled.load(Ordering::Acquire));
                    result
                },
            );
            assert_eq!(result, Err(DENIED));
        }
    }
    let (repo, _) = staged_and_work();
    let (manager, token, _) = redeemed(owner(&repo, b"INDEX", b"WORK"), SCOPES, limits(), 1);
    let id = manager.comparison_id.clone();
    let result = manager.dispatch_with(&token, manifest(&id, 1), |owner, request| {
        assert_eq!(manager.revoke(), Ok(EndReason::Revoked));
        let result = manager.execute(owner, request);
        assert_eq!(result, Err(RepositorySessionError::DiffCancelled));
        result
    });
    assert_eq!(result, Err(DENIED));
}
