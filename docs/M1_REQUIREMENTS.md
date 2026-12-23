# M1 — Safe repository access

Status: the internal implementation baseline is accepted for synthetic downstream M2 work. See the [M1 acceptance review](../tests/M1_ACCEPTANCE.md) for requirement-level evidence and unresolved conditions before real-data exposure. Standalone release security acceptance remains open. Concrete platform restrictions, limits and implementation choices are established in the story briefs and ADRs. Open product choices remain identified in [CLI_REQUIREMENTS.md](CLI_REQUIREMENTS.md).

## Objective

Read an explicitly authorized Git comparison in a local repository or linked worktree without modifying it, inheriting executable repository behavior, or contacting remotes. Keep repository access independent of the browser and session transport. The maintainer selected `gix` following [SPIKE-002](adr/0005-git-library-investigation.md).

## Functional requirements

| ID | Behavior | Acceptance criterion |
| --- | --- | --- |
| M1-01 | Authorize repository and worktree locations before reading data. | The selected working directory and required Git metadata are validated and bound to the authority established by the caller. A gitfile, common directory or adjacent worktree cannot grant access. |
| M1-02 | Read Git metadata and objects within the authorized scope. | Reject external alternates, config includes and unauthorized metadata redirections. Missing or unsupported objects produce an error, without a fetch. No hooks, filters, tools or helpers execute. |
| M1-03 | Resolve comparison endpoints and modes at launch. | Defaults are `main HEAD` in the current folder. Infer merge-base for two commits and direct for index/working-copy comparisons. Support direct mode and applicable explicit overrides. Resolved commits and mode remain fixed; ambiguous or unsupported cases are explicit errors. |
| M1-04 | Read committed tree and index entries. | Return stable comparison metadata and raw bounded object bytes. Preserve raw paths, symlink target text and gitlink IDs. Avoid recursive submodule inspection. |
| M1-05 | Capture the working copy. | Include tracked paths and non-ignored untracked paths. Determine ignore status before reading eligible untracked content. Read symlink target text without following it. Bound path depth, count, byte size and duration. |
| M1-06 | Create and refresh stable comparison snapshots. | Diff and context reads use the same captured bytes and resolved endpoints. Manual refresh replaces the complete snapshot without widening authorization. A failed refresh preserves the previous snapshot and reports its cause. |
| M1-07 | Enforce limits and cancellation. | Malformed data, missing objects, oversized inputs, concurrent replacement and cancelled work fail safely. Operations are read-only and do not expose out-of-scope data. |
| M1-08 | Integrate the authorized comparison with the session core. | Resource constraints are established before issuing a ticket and enforced on every operation. Use the existing read capability model and preserve lifecycle behavior. |

## Security acceptance

Map verification to [SR-25–SR-32, SR-38–SR-40](SECURITY_REQUIREMENTS.md) and T-06–T-08, T-11, T-14. Test with synthetic repositories. In particular, do not treat path strings, canonicalization alone, repository-supplied pointers, or Gitoxide isolated mode as sufficient authorization. Use reviewed filesystem access primitives and verify containment across concurrent replacement. The selected Git library must only receive access that preserves these constraints. Its path-based APIs still need a separate containment design and review.

The initial M1 stories must exercise the repository adapter without the browser. M0's pending browser navigation and transferable-port review remains required before displaying real repository data. The Git spike recorded configuration and alternate handling, but did not prove safe access under malicious filesystem changes or repository-triggered execution.

## Open decisions

Repository discovery from subdirectories, exact linked metadata grant CLI syntax, multiple merge-base behavior, index conflicts, explicit merge-base for local targets, supported object formats, and complete limits remain open. Resolve each when its story requires it. Conflict detection between branches and optional capabilities remain deferred.
