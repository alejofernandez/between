# 0023 — Paged changed file list

Status: implemented for `--demo` and in the internal repository dispatcher. Real-data browser acceptance is open. [ADR 0025](0025-closed-content.md) moves the protocol to version 4 and keeps the paging rules.

## Decision

Replace RPC version 2 with version 3. A `diff:manifest` request states how many files the caller already received, and each response carries as many consecutive files as fit in 256 KiB. This supersedes the 64 file limit and the complete-manifest preflight in [ADR 0018](0018-computed-synthetic-diff-contract.md) and [ADR 0019](0019-repository-session-diff-dispatch.md). Their other decisions remain. The [frontend guide](../../frontend/README.md) records the wire fields.

| Limit | Value |
| --- | ---: |
| Changed files in a listed comparison | 2,000 |
| Hexadecimal bytes in all paths of a listed comparison | 2 MiB |
| Hexadecimal bytes in one path (4,096 raw bytes) | 8,192 |
| Complete response, per page and per detail | 256 KiB |

A comparison above the first two limits returns a normal result with its true total and no files. The viewer explains this and the session stays usable. It is never presented as an empty or partial comparison.

## Trust boundaries

- The backend repeats authentication, scope, comparison, generation, cancellation and delivery checks for every page, and decides whether a comparison can be listed.
- The host and viewer share one implementation of the page rules but keep separate state. Each rejects gaps, overlaps, changed totals, duplicate paths and early detail requests by closing the session.
- The list is shown only when complete.
- No route, scope, dependency, storage or CSP allowance was added.

## Evidence and limits

[US-022](../stories/US-022.md) records the tests. Pages and details are exercised over HTTP with synthetic repositories. The browser tests use generated responses for the 2,000 file list, so no single test joins a large repository to the browser.

Every page and detail recomputes the change list. Backend time at 2,000 files was not measured. [ADR 0024](0024-changed-content-capture.md) describes the capture that makes these sizes reachable.
