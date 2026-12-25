# 0024 — Capture only changed content

Status: implemented in the internal repository reader and locally verified with synthetic repositories.

[ADR 0025](0025-closed-content.md) also leaves out lockfiles and files above 512 KiB, and loads omitted content on request.

## Decision

List both sides of a comparison by path, kind and object ID first. Read content only for entries that differ. An entry is unchanged only when all three are equal on both sides. File sizes, times and cached index metadata are never evidence that a file is unchanged.

- **Two commits:** walk both trees together and skip a subtree when the same path has the same tree ID on both sides.
- **`INDEX`:** use the IDs in the checksummed index.
- **`WORK`:** read and hash every eligible file, and keep its bytes only if it differs. Files above 4 MiB are hashed in chunks.

The snapshot holds only differing entries. Each distinct object is read and stored once. This supersedes the complete capture in ADRs [0010](0010-committed-tree-capture.md), [0011](0011-staged-index-capture.md) and [0012](0012-working-copy-capture.md), and the retained committed entries in [ADR 0013](0013-comparison-snapshot-lifecycle.md). Their validation and containment rules remain.

## Content that is not captured

A differing entry can exist without content. This state is distinct from an empty file, a gitlink and a missing entry. It occurs when:

- the object, or a delta base needed to rebuild it, is above 4 MiB, or its stored loose form is;
- the 64 MiB of retained content is used up. Content is kept in path order up to the first object that does not fit, so the result does not depend on read order;
- more than 2,000 files changed. No content is read, because the comparison cannot be listed.

Only that file's detail is unavailable. Exhausting a shared budget or the deadline still fails the whole operation.

## Refresh

The owner keeps the complete identity listing of a pinned commit, so a refresh notices files that did not differ before. It reuses verified bytes of the published generation. A file that starts to differ may need a committed object that has since been removed. That refresh fails and the previous generation remains.

## Limits

| Resource | Limit |
| --- | ---: |
| Object lookups per operation | 16,384 |
| Entries counted across both sides, including directories | 131,072 |
| Files on one side, and entries in one index | 32,768 |
| Changed files whose total can be reported | 65,536 |

Other limits are unchanged. [ADR 0028](0028-positional-pack-reads.md) later removed the pack size and object count limits.

## Evidence

[US-023](../stories/US-023.md) records the tests. A test-only complete capture serves as an oracle over random synthetic repositories. With 20,000 files and 2,000 changes, the Implementer measured about one second or less for each comparison type and at most 78 MB of peak memory, in a release build on one Mac.
