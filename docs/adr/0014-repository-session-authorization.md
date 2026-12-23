# 0014 — Repository session authorization

Status: implemented and locally verified with synthetic repositories. [ADR 0019](0019-repository-session-diff-dispatch.md) extends the dispatcher with generation-bound manifest and selected-detail reads. Real repository CLI, transport and viewer integration remain pending.

## Decision

Bind one prepared `SnapshotOwner` to a `RepositorySessionManager` before issuing its ticket. Store the operation scopes and a separate random 16-byte comparison ID. The owner retains the original repository authority, resolved mode and endpoints. The identifier selects the one authorized comparison within its session and does not authenticate a caller. The shared lifecycle continues to use separate opaque ticket and token credentials with the existing expiry and idle rules.

Reuse the private lifecycle implementation for both synthetic and repository sessions. For the repository session use typed internal requests for the following operations.

| Scope | Authorized operation |
| --- | --- |
| `session:read` | Own comparison ID, scoped permissions and current generation |
| `diff:read` | Exact comparison and generation metadata, and one selected entry at a changed logical path and side |
| `diff:refresh` | Recapture already authorized mutable endpoints at the expected current generation |

The committed-only manager omits refresh permission. The synthetic manager retains its original grants. Entry reads require an exact captured path and side. Changed paths include additions, deletions, mode changes and object ID changes. Reject unchanged paths, absent sides, invalid paths and unknown comparisons. Return at most one bounded entry's owned data, with symbolic link targets and gitlink references represented as data. These typed operations are internal; the eventual diff and context wire operations must enforce the same authorization and response limits. Debug and error output omit repository paths, bytes, IDs and credentials.

## Lifecycle and concurrency

Authenticate the token and check immutable scope and comparison ID before acquiring the snapshot owner's lock. Use a single nonblocking owner lock to serialize work. Return a busy error for an authorized competing request. Authenticate again after acquiring the lock and perform the generation check before accessing captured data. Keep the lifecycle mutex separate so expiry polling and revocation can proceed during repository operations. Recheck session validity after every authorized computation, including failures, before returning its outcome. Only successful authorized operations renew inactivity.

Terminal transitions set a cancellation flag shared with snapshot refresh. A result that finishes after session expiry or revocation is inaccessible and does not renew or reactivate the session. A later transport must poll expiry independently and schedule blocking capture outside the HTTP event loop. Individual bounded operations may not interrupt immediately. Poisoned locks fail closed.

## Verification and limitations

[US-014](../stories/US-014.md) adds 17 synthetic repository-session tests, including independent token, scope and resource denial, generation checks, changed-entry reads, bounded responses, mutable refresh and pinned data, denial without owner access, idle/absolute expiry, busy and poisoned locks, cancellation and suppression of successful or failed operation results after terminal transitions. Independent worktree and integrated `main` verification passed 149 Rust tests and all four local Rust check stages on macOS, including the existing synthetic CLI and transport tests. No dependencies were added. Browser tests did not run for this story.

The repository session manager remains an internal backend API. Actual launch, wire operations, changed-file and hunk presentation, context capability and browser security acceptance remain pending. The existing repository scope, platform, race, ignore and performance limitations continue to apply.
