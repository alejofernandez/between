# 0013 — Comparison snapshot lifecycle

Status: implemented and locally verified with synthetic repository data. The internal repository session manager is integrated in US-014. Wire and viewer integration remain pending.

[ADR 0024](0024-changed-content-capture.md) supersedes the retained content. A snapshot holds only differing entries, and a refresh may need to read a committed object again.

## Decision

Create a `SnapshotOwner` from an authorized repository reader and the comparison selected by trusted launch code. Resolve and capture the initial comparison once using the existing capture APIs. Move the owned base and target entries into the owner. Retain the reader, mode and typed requested base, effective base and target for its lifetime.

The owner's snapshot generation begins at one. A consumer can borrow the current generation or request an exact generation and look up a captured entry by side and raw logical path. Reject stale generations and missing entries explicitly. Reads use the captured bytes and have no reason to access Git or the filesystem. Generation numbers are local to the comparison owner and do not authenticate a session or authorize a resource.

Refresh accepts only the expected current generation and cancellation state. Reject a committed-only comparison, stale request or generation overflow before repository reads. Retake only the existing mutable endpoints, using the retained reader and existing validation. Preserve the original committed IDs and their captured bytes even if refs move or objects disappear later. In an `INDEX` and `WORK` comparison use a single validated index for both staged data and tracked-path classification. Re-evaluate the authorized local ignore inputs on refresh.

Build the complete candidate beside the current snapshot. Publish the refreshed sides and advance the generation once after successful capture and the final cancellation check. A failure preserves both existing sides and endpoint metadata. Exclusive mutable ownership prevents borrowed readers from observing a partial update. No obsolete generations, owning snapshot clones or automatic refreshes are provided by this API.

## Limits

Reuse the capture limits in [ADR 0010](0010-committed-tree-capture.md), [ADR 0011](0011-staged-index-capture.md) and [ADR 0012](0012-working-copy-capture.md). [ADR 0021](0021-comparison-capture-deadline.md) extends the WORK deadline to all comparison captures and refreshes. Count retained immutable leaves, their paths and blob bytes against candidate caps. Work on committed tree objects is not repeated on refresh. The old and candidate captures can coexist, so counted retained blob data can be up to 128 MiB plus bounded entry and decoder overhead. Reuse committed bytes without copying them. Allocator-wide memory consumption has not been measured.

## Verification and limitations

[US-013](../stories/US-013.md) adds 12 tests, covering direct and merge-base capture, local endpoint directions, exact raw path and generation lookup, successful refresh, failed second-side capture and retry, committed object removal, root replacement, linked worktree isolation, stale and overflow rejection, cancellation, deadline and shared budget boundaries. Independent worktree and integrated `main` verification passed 132 Rust tests and all four local Rust check stages on macOS. No dependencies were added.

The owner serializes updates through Rust ownership. US-014 implements internal session authorization, owner serialization and generation checks for comparison reads and refreshes. See [ADR 0014](0014-repository-session-authorization.md). A snapshot is a bounded collection rather than an atomic repository-wide filesystem observation. Existing filesystem, local-ignore and platform limitations remain. The CLI and viewer still use synthetic data.
