# Capability model

Status: draft for review. The authorization principles and default grant policy are agreed. The scope names and operation details below require review.

## Agreed principles

Every authenticated operation must satisfy three checks.

1. The session is valid.
2. Its operation scope permits the operation.
3. Its resource constraints permit access to the requested resource.

The CLI establishes the policy before creating a ticket. The backend stores it in memory and enforces it for the life of the session. New authority requires a new session. Repository configuration, viewer messages, and future integration requests cannot grant permissions.

Selecting a comparison grants the standard read capabilities supported by the viewer for that milestone. Additional access requires explicit authorization before session establishment.

## Proposed operation scopes

| Scope | Allowed operation | Milestone |
| --- | --- | --- |
| `session:read` | Read a safe summary of the current session's permissions and state. | M0 |
| `diff:read` | Read the authorized comparison, including its changed files and hunks. | M0 synthetic, M1–M2 real |
| `diff:refresh` | Re-capture an authorized mutable comparison within its existing resource constraints. | M1 backend, M3 viewer |
| `context:read` | Read hidden unchanged lines of a changed text file of the authorized comparison, within a rate limit. | M2 |
| `review:send` | Send comments on lines of the authorized comparison once, within size limits. Only with `--review`, for a comparison of a repository, also with `--public`, and never together with `diff:refresh`. | [US-073](stories/US-073.md), [US-074](stories/US-074.md) |

The agreed default grant policy covers these standard viewer operations as each becomes available. Their requests must remain within the selected comparison and current session.

The following capabilities need further requirements before implementation.

| Capability | Required resource constraints | Target |
| --- | --- | --- |
| Linked worktree access (`worktree:read`) | Selected worktree, validated administrative directory, and shared Git metadata or objects | M1 |
| History access (`history:read`) | Authorized history boundary | Future investigation |
| Submodule inspection (`submodule:read`) | Specific submodule and its authorized comparison | Future |
| Alternate object store access (`alternates:read`) | Specific authorized object store | Future |
| Missing object fetch (`objects:fetch`) | Specific remote and permitted object access | Future |

An optional grant must be narrow, validated, and established before the ticket is issued. A future fetch capability also requires an explicit exception to the current read-only and local-only requirements.

Linked worktree access permits the repository adapter to read the approved metadata needed by comparison operations. It does not need to expose a separate browser operation for browsing metadata.

## Example session policy

```json
{
  "scopes": ["session:read", "diff:read"],
  "resources": {
    "comparison_id": "demo-a"
  }
}
```

The synthetic demo backend authorizes only the selected synthetic comparison. US-017 supplies a computed manifest and selected detail using RPC v2 `diff:manifest` and `diff:detail`, both under the existing `diff:read` scope. Reads require the exact comparison and current generation, and detail identifies a valid generation-local file selection. The authenticated `session:read` supplies the generation. See [ADR 0018](adr/0018-computed-synthetic-diff-contract.md). In M1, it will also identify the authorized repository, worktree if needed, comparison mode, resolved comparison endpoints, and permitted Git metadata and object stores. The backend resolves these values before session establishment. Changing the mode or endpoints requires a new session. The session token remains opaque. These values belong to the backend policy and are not trusted when received from a client.

For `INDEX` and `WORK` endpoints, the authorization policy fixes the endpoint type and repository or worktree scope. `WORK` includes tracked and non-ignored untracked files within that scope. Ignored untracked files are excluded. The initial comparison is captured as a stable snapshot. A manual viewer refresh requests a new snapshot within the same policy. Eligible files that have changed or appeared within the authorized `WORK` scope may be included after normal validation. A refresh cannot widen permissions or re-resolve pinned Git revisions. Selecting a working tree as a comparison target does not authorize sibling worktrees or other metadata locations.

US-013 implements the internal snapshot owner and generation checks. US-014 binds one such owner to a repository session and implements the typed internal `session:read`, `diff:read` and `diff:refresh` operations. The dispatcher checks the token, scope and exact comparison ID before accessing the owner. Comparison reads use the requested generation, and entry reads require the selected changed logical path and side. Committed-only sessions omit refresh permission. US-018 adds computed manifest and selected-detail operations under `diff:read`. The file selection is a deterministic manifest position within the requested current generation. Generation values identify captured bytes within an owner and are insufficient for authorization. The [US-019 HTTP fixture](adr/0020-repository-http-fixtures.md) exposes only session summary, manifest and selected detail with the existing read scopes. Real repository transport and context presentation remain future work. See [ADR 0019](adr/0019-repository-session-diff-dispatch.md). See [ADR 0013](adr/0013-comparison-snapshot-lifecycle.md) and [ADR 0014](adr/0014-repository-session-authorization.md).

`context:read` is separate from `diff:read`, and neither includes the other. Every command that opens a repository grants it, and the demo does not. A request names a file of the list and a range of new line numbers. The backend computes the diff of that captured file again, and requires the complete range to be hidden between two hunks, before the first or after the last. It denies every other request, including one for a file that did not change. See [ADR 0036](adr/0036-context-read.md).

`review:send` is optional, and the only scope that accepts text from a person. It includes no reading scope, and no reading scope includes it. It is granted only by `--review`, before the ticket is issued, and never together with `diff:refresh`. `--public` alone never grants it. The token does not contain it: the backend keeps the scopes of each session. See [ADR 0042](adr/0042-review-feedback.md).

## M0 authorization examples

| Request | Result |
| --- | --- |
| Read comparison `demo-a` with `diff:read` | Allow |
| Read comparison `demo-b` with `diff:read` | Deny because the resource is outside scope |
| Read `demo-a` without `diff:read` | Deny because the operation scope is missing |
| Read another session's permissions | Deny |
| Read arbitrary filesystem data or request a new permission | Deny |
| Access `demo-a` with an expired token | Deny |

Tests must cover both scope and resource checks independently. Session inspection must never include credential material or information from another session.

## Security invariants

Capability grants cannot disable backend authorization, credential isolation, repository-content symlink protections, or the prohibition on repository-provided execution. The initial standalone release remains read-only and has no implicit network access. Wildcard permissions and a general unsafe mode are outside the proposed interface.
