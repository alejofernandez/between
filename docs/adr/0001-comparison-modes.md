# 0001 — Comparison modes

Status: agreed. Both modes are implemented and locally verified for internal committed endpoints in M1. Direct comparisons involving `INDEX` and `WORK` are implemented and locally verified for the initial supported subsets. The internal snapshot owner and repository session dispatcher support manual recapture of mutable endpoints. Explicit merge-base for local endpoints and CLI/viewer integration are pending.

## Context

The primary workflow is inspecting changes introduced on a development branch. Direct comparison of two revisions is also useful for investigating releases or comparing independent states.

## Decision

Infer merge-base comparison for two Git revisions. Infer direct comparison when either endpoint is `INDEX` or `WORK`. An explicit mode overrides inference where supported. The default revision arguments are `main` and `HEAD`.

M1 supports committed revisions, staged index state (`INDEX`), and the working copy (`WORK`) as comparison targets. `WORK` includes non-ignored untracked files by default. The `INDEX` to `WORK` comparison shows unstaged changes, including those untracked files. Conflict detection between branches is deferred.

Use a stable snapshot for mutable comparison endpoints. Allow manual recapture through the viewer within the same session and resource policy. Keep committed revision endpoints pinned. Changing the comparison mode or resource scope requires a new session.

## Security and verification

Resolve the selected endpoints before establishing the session. Keep the comparison mode and resolved endpoints within its immutable resource constraints. Test both modes on diverging revisions and reject attempts to change the comparison through the viewer.

The initial committed resolver returns distinct errors for no common ancestor and multiple best common ancestors. See [ADR 0009](0009-committed-revision-resolution.md). The internal snapshot owner retains pinned committed bytes and publishes mutable updates by generation. See [ADR 0013](0013-comparison-snapshot-lifecycle.md) and [ADR 0014](0014-repository-session-authorization.md). The explicit CLI syntax, product behavior for multiple merge bases and wire integration remain open. See [CLI requirements](../CLI_REQUIREMENTS.md).
