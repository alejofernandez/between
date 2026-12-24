# 0018 — Computed synthetic diff contract

Status: implemented for `--demo`. [ADR 0019](0019-repository-session-diff-dispatch.md) reuses the bounded conversion in the internal repository-backed dispatcher. Real-data browser acceptance is open.

Superseded in part by [ADR 0023](0023-paged-changed-file-list.md): RPC version 3 pages the changed file list and replaces the 64 file limit.

## Decision

Prepare fixed, sorted synthetic base and target entries before issuing a ticket. The standalone demo borrows those entries through the same bounded `DiffManifest` algorithm used by the Unix repository snapshot API. It computes the manifest and selected detail on demand. The old hand-authored response fixture is used only by frontend unit tests. Demo A has eleven changed entries; Demo B is empty. Generation is fixed at 1 for both demos.

The pure captured-entry model and diff algorithm are independent of Unix repository access. The existing pinned `gix-hash` dependency is available on all targets for the pure model. The Unix reader and repository session contracts are preserved. Other operating-system builds remain unverified.

## RPC version 2

All calls use the existing `/api/rpc`, positive safe-integer request IDs and exact object fields. The iframe bootstrap retains version 1. The host and viewer independently validate the RPC v2 schema and correlate response IDs, comparison, generation and selected file. See the [frontend guide](../../frontend/README.md) for wire fields.

| Method | Required scope | Resource constraints |
| --- | --- | --- |
| `session:read` | `session:read` | Active session |
| `diff:manifest` | `diff:read` | Exact comparison and current generation |
| `diff:detail` | `diff:read` | Exact comparison, current generation and valid manifest selection |

File IDs are deterministic one-based manifest positions, such as `f1`, scoped to the comparison generation. A selection does not grant authority. The manifest contains only change metadata. The viewer requests the first detail, then reads only the selected file. It clears the previous detail while loading, preserves valid selection on a same-generation reread and resets selection on generation change. A known file with an over-budget detail presents an unavailable state, and other selections stay accessible.

## Authorization and limits

The dispatcher authenticates and checks the scope and resource before reserving one nonblocking work permit. It checks the fixed generation before computation and the selection against the computed manifest. The HTTP transport runs a blocking worker outside its current-thread runtime. The worker checks session validity before and after the operation and the transport checks again before returning the completed response. Expiry and revocation set the existing cooperative cancellation flag. The permit is released when the work completes or is dropped. A successfully completed read renews idle; rejected, busy and over-budget operations do not. Successful responses already in flight may outlive termination detection.

Keep the original diff engine's independent five-second computation deadlines and limits. Wire conversion checks cancellation and has its own five-second deadline. Count hexadecimal expansion, fields, rows, hunks and aggregate text. Enforce at most 64 manifest records, 128 hunks and 2,048 rows per selected detail, 32,768 as the largest line number and 4,096 UTF-8 bytes per field. The capped writer checks every write, including JSON structural and escape bytes, against the 256 KiB complete response limit. The host caps the received body before JSON decoding; both host and viewer validate the complete envelope. A limit makes a whole manifest unavailable or returns a correlated unavailable state for a known selected detail. No partial data is presented.

Preserve hexadecimal raw path/target bytes, text line ending data, binary and metadata variants, and zero-hunk empty additions/deletions. Rendering continues to use escaped text expressions. No new scopes, static routes, network access or CSP allowances are required.

## Evidence and limits

[US-017](../stories/US-017.md) records independent tests of the computed synthetic results, generation and selection denial, work permit, cancellation, lifecycle, response bounds, frontend validation and ordinary browser behavior. The frontend build emits 9,228 host bytes, 25,327 viewer bytes and 5,875 CSS bytes. The local Cargo dependency graph remains 98 packages and `Cargo.lock` is unchanged.

The browser may still allocate while parsing and cloning messages before validation. Lifetime checks cannot recall already delivered data. The fixed synthetic inputs do not establish repository containment or production-scale performance. The [M0/M1 acceptance conditions](../../tests/M1_ACCEPTANCE.md), real repository manager wire integration, cross-platform verification and a reproducible versioned visual baseline remain open.
