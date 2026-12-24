# 0026 — Find the merge base without the full history

Status: implemented in the internal repository reader and locally verified with synthetic repositories.

## Decision

Walk back from both commits at once and mark each commit as reachable from the base, from the target, or below a common ancestor. Stop when every queued commit is common and one candidate remains. This replaces the complete traversal in [ADR 0009](0009-committed-revision-resolution.md). Its other decisions remain.

Stopping early is correct in any order. Once only common commits are queued, reachability that is not yet recorded passes through one of them, so it concerns only commits below a common ancestor. With several candidates, the walk continues to the end of the history, because only that shows whether one is an ancestor of another.

Expand the newest committer date first. Repository content controls dates, so they affect only how much history is read. An unreadable date counts as the oldest.

## Consequences

- With ordinary dates, the commits read are about those added since the merge base.
- Missing or malformed commits older than the merge base are not read and no longer fail the comparison.
- Unrelated histories and multiple merge bases still need the whole history. Above the limits of 16,384 object lookups or 32,768 parent edges, they fail with the limit error instead of their own.
- Misleading dates can cost the same.
- Commit objects are the only source. Commit-graph files are not used, because they would be a second source to validate.

## Evidence

[US-025](../stories/US-025.md) records the tests.
