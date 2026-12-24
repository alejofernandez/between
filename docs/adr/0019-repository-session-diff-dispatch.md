# 0019 — Repository session diff dispatch

Status: implemented internally and verified using synthetic Git repositories. The standalone application still uses fixed synthetic captured data. [ADR 0020](0020-repository-http-fixtures.md) covers the test-only HTTP adapter. Real repository transport and release acceptance remain open.

Superseded in part by [ADR 0023](0023-paged-changed-file-list.md): RPC version 3 pages the changed file list and replaces the 64 file limit.

## Decision

Add `Manifest` and `Detail` to the typed `RepositorySessionManager` dispatcher under the existing `diff:read` scope. Both requests supply the session's comparison ID, current snapshot generation and a positive safe-integer RPC correlation ID. A detail request also supplies a file ID (`f1` through `f64`), a one-based position in that generation's deterministic manifest. The comparison and file IDs are resource selectors. Authentication requires the active session token.

The dispatcher borrows the current authorized `SnapshotOwner` snapshot and runs `DiffManifest::new`. It never uses client-supplied paths, revisions or object IDs to compute these reads. The existing session summary, comparison metadata, captured-entry read and explicit refresh operations remain available. No repository discovery or recapture takes place during manifest/detail reads. A successful refresh publishes a new generation of the original mutable comparison. Stale generations fail. Committed endpoints remain pinned.

## Shared conversion

The synthetic demo and repository dispatcher use the same `diff_wire` selection validation, manifest and detail projection, raw-byte representation and capped RPC v2 writer. The internal repository response owns the complete encoded envelope with its actual comparison ID, generation and selected file ID. Debug output reveals only generation, encoded byte count and unavailable status where applicable.

Retain the US-017 limits of 64 manifest files, 128 hunks and 2,048 rows per selected detail, 32,768 as the largest line number, 4,096 UTF-8 bytes per field and 256 KiB complete response. Reserve enough space for the longest supported correlation ID when checking manifest encodability, so selection availability is independent of request ID width. Detail preflights the complete manifest within these bounds, discards the temporary manifest bytes and encodes only the requested detail. An oversized manifest fails as a whole; a known selected file whose detail exceeds a budget returns a correlated unavailable state without partial rows. This preflight adds bounded per-selection computation. Real-scale usability and performance remain to be measured.

## Lifecycle

Reuse the existing nonblocking owner lock to serialize reads and refreshes. Authenticate, authorize the immutable scope and comparison ID, and validate request syntax before owner access. Recheck active lifecycle and generation after acquiring the owner. Pass the terminal cancellation flag to manifest, detail and serialization. Complete encoding and recheck session validity before releasing the owner lock. Only successful operations renew idle; unavailable details can be returned while active but do not renew it. Polling and revocation remain independent of owner work. Expiration or revocation before completion suppresses success and failure outcomes.

The returned envelope represents an authorized completed operation. A future transport must schedule blocking repository work away from its HTTP event loop, bound response queue ownership, recheck session validity at delivery and preserve generation correlation. It may be unable to recall data already in flight. The host and viewer will also need explicit validation of real comparison IDs and scopes before wire adoption.

## Evidence and limits

[US-018](../stories/US-018.md) records synthetic fixture tests for direct and merge-base capture fidelity, raw bytes and metadata, immutable authorization, refresh and stale generations, exact response bounds, unavailable-detail behavior, cancellation and terminal suppression. The encoded byte cap applies to JSON structure and escaping. The oldest and largest safe RPC IDs share the same manifest acceptance boundary.

The synthetic application wire contract and generated frontend assets are unchanged. The shared conversion passed the ordinary synthetic application checks on Chromium, Firefox and WebKit. All four repeatable visual states matched the US-017 captures. No dependencies were added. These tests are evidence for the internal dispatcher and synthetic demo; full repository containment, production-scale limits, real-data delivery, platform verification and the other [M0/M1 acceptance conditions](../../tests/M1_ACCEPTANCE.md) remain open.
