# 0010 — Committed tree capture

Status: implemented and locally verified using synthetic SHA-1 repositories.

[ADR 0024](0024-changed-content-capture.md) supersedes the capture of unchanged content, and the lookup and entry limits below.

[ADR 0028](0028-positional-pack-reads.md) raises the inflated and reconstructed work budget from 512 MiB to 3 GiB.

## Decision

Resolve the committed comparison once and capture the effective base and target trees by their pinned object IDs. Share the existing operation budget from [ADR 0009](0009-committed-revision-resolution.md) across the entire capture. Return the resolved comparison and two ordered collections of owned leaf entries, or an explicit error. The resolver also remains available independently.

Traverse verified tree objects depth-first using Gitoxide's byte-oriented tree iterator. Validate canonical raw modes, ordering, nonzero object IDs, complete entries and duplicate names. Reject empty, slash-containing, dot, dot-dot and ASCII case-insensitive `.git` components. Keep logical paths as raw slash-separated bytes. Traverse repeated subtrees per occurrence and detect cycles on the current ancestry. Empty trees contribute no leaf entry.

Capture verified regular and executable file bytes and symbolic link target bytes. Preserve binary data and raw names. Gitlink entries retain the referenced commit ID, including when that object is missing. Traversal uses object IDs through the authorized reader. Logical paths and link targets never become filesystem accesses, and gitlinks never initiate submodule reads. Capture diagnostics omit repository-controlled paths, IDs and bytes. The owned result is stable after refs and objects change.

## Limits

Retain the previous per-object limits and the shared resolution budgets (512 MiB successful file captures, 512 MiB inflated or reconstructed work, 4096 object lookups and 32768 parent edges). Apply additional limits across both trees.

| Resource | Limit |
| --- | ---: |
| Encountered entries, including directories | 32768 |
| Constructed logical path bytes | 16 MiB |
| Retained blob bytes | 64 MiB |
| Active tree body bytes | 16 MiB plus one bounded in-progress read |
| Path depth | 64 components |
| Component length | 255 bytes |
| Full logical path length | 4096 bytes |

Count repeated occurrences separately. Check cancellation between reads, parse and traversal steps and around sorting. A failed operation does not return a partial snapshot.

## Verification and limitations

[US-010](../stories/US-010.md) added 10 synthetic tests, including raw paths and file modes, symlinks, absent gitlinks, repeated subtrees, packed delta blobs, duplicate and malformed entries, missing objects, exact budget boundaries and pinned content. Independent worktree and integrated `main` verification passed 97 Rust tests and all four local Rust check stages on macOS. No dependencies were added.

The initial capture reads every visible blob, including unchanged and repeated content, and rereads packs per object lookup. Larger comparisons may hit the current limits. These limits bound counted work and bytes, and allocator-wide memory use and throughput have not been measured. Cyclic tree hashes cannot be meaningfully synthesized with current verified-object fixtures. Ref capture is not atomic across the repository. US-011 and US-012 extend the capture representation and budgets to the staged index and working copy. US-013 provides internal manual recapture while retaining committed bytes. See [ADR 0011](0011-staged-index-capture.md), [ADR 0012](0012-working-copy-capture.md) and [ADR 0013](0013-comparison-snapshot-lifecycle.md). Diff computation, real repository performance and session integration are pending. The CLI and viewer still use synthetic data.
