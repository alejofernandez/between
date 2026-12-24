# 0020 — Repository sessions over local HTTP

Status: verified in Unix test builds on macOS arm64 with disposable synthetic Git repositories. The standalone CLI still launches the fixed demo.

## Decision

Use the existing loopback server and RPC v2. Trusted test setup prepares a repository session before issuing the ticket. The server receives that session at construction. The request cannot choose the backend or supply a repository path.

The fixture grants `session:read` and `diff:read`. The available calls are session summary, manifest and selected detail. The repository adapter checks the comparison ID format (32 lowercase hex characters) and the dispatcher checks its exact value. Session summary supplies the current generation. Manifest and detail require that generation. The detail selector is a position in the computed manifest.

## Admission and delivery

The repository manager checks the token, immutable grants, resource and expected generation before admission. It repeats authorization during dispatch. The owner lock covers computation, bounded encoding and final session validation. Successful reads renew idle once. A denied or unavailable result does not renew it.

The server reserves one RPC operation without waiting. The permit follows the blocking worker and the resulting HTTP body until its last owner releases it. A dropped connection can leave a worker running, so the permit stays reserved until the worker finishes. The event loop continues polling expiry and can revoke the session independently.

The transport rechecks the token before handing the response to HTTP, without renewing idle. Expiry or revocation observed at that point suppresses the response. Bytes already handed to HTTP can still be in flight.

## Evidence and limits

[US-019](../stories/US-019.md) covers committed and staged fixtures, identity and scope checks, snapshot pinning, bounds, worker failure, abandoned work and late delivery. The tests exercise the actual server with the repository adapter compiled into Unix tests only. The production entry point selects the demo.

The [first real comparisons](../ROADMAP.md#first-real-comparisons) target committed revisions and `INDEX`. Real-data activation requires the outstanding [M0](../../tests/M0_ACCEPTANCE.md) and [M1](../../tests/M1_ACCEPTANCE.md) reviews. The viewer currently recognizes demo IDs. Browser isolation review is deferred.
