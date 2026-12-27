# 0009 — Committed revision resolution

Status: implemented and locally verified using synthetic SHA-1 repositories.

[ADR 0026](0026-bounded-merge-base-walk.md) supersedes the complete traversal for merge bases. [ADR 0024](0024-changed-content-capture.md) raises the lookup limit to 16,384.

[ADR 0028](0028-positional-pack-reads.md) raises the inflated and reconstructed work budget from 512 MiB to 3 GiB.

[Short commit IDs and parent steps](#short-commit-ids-and-parent-steps) were added on 2026-12-27 for [US-046](../stories/US-046.md). They replace the statement below that both are unsupported.

## Decision

Resolve `HEAD`, full SHA-1 object IDs, and exact branch, tag or remote-tracking ref names. Short names must match at most one supported namespace. Fully qualified names must be within `refs/heads/`, `refs/tags/` or `refs/remotes/`. A full 40-digit hexadecimal input denotes an object ID. Short hexadecimal names can match an exact ref, but object ID prefix search and revision expressions are unsupported.

Read `HEAD` from the authorized worktree-specific Git directory and shared refs from the common directory. Validate names using Gitoxide byte-oriented ref validation. Limit ref names to 1024 bytes and 64 components. Validate the entire loose ref value and fall back to the captured packed refs only when the loose file is absent. Reject duplicate packed refs and replacement metadata. Bound symbolic ref and annotated tag chains to eight steps. Validate each tag's declared target kind against the verified target object. Resolve to a typed commit and tree ID. Packed-ref peeled hints do not determine the result.

Support direct and merge-base modes with merge-base as the default. Keep requested base, effective base and target IDs separately. For merge-base, use Gitoxide parsed commit data and traverse the complete parent graph of both commits. Remove the parents of common ancestors from the set of common ancestors to find the best bases. This small iterative algorithm uses the existing authorized reader, propagates missing-parent errors, and avoids opening repository paths through a graph library. Require a unique best base. Return distinct errors for no common ancestor, multiple best bases, shallow or grafted history and malformed or missing ancestry. Direct mode only requires the endpoint commits.

## Limits

Each resolution has a shared budget of 512 MiB captured file bytes, 512 MiB inflated or reconstructed object work, 4096 object lookups and 32768 parent edges. Repeated config, ref, index and pack captures count. Since [US-021](../stories/US-021.md), an operation normally captures each pack and its index once. Per-lookup limits from ADR 0008 also apply. Retain parsed commit IDs, tree IDs and parent IDs within the operation to avoid reading the same commit again. No raw commit bodies are cached. Check cancellation between bounded reads, decoder calls and graph steps.

The resolver reads all ancestors for merge-base, which limits larger histories. Performance optimization and cancellation within individual library calls require further work. Ref values are cached per name, but reading several refs is not an atomic repository-wide snapshot. Returned IDs remain pinned if refs change later. US-010 extends the same operation budget to both committed tree captures and validates their tree bodies. See [ADR 0010](0010-committed-tree-capture.md).

## Short commit IDs and parent steps

Added on 2026-12-27.

An endpoint is a name and then any number of steps. `@` is `HEAD`. The first `~` or `^` starts the steps, because no Git name contains them. `~N` goes back N first parents, and `^N` takes the Nth parent. All other revision syntax is refused.

**Order.** 40 digits are an object ID. Then an exact ref wins. Only if there is none, 4 to 39 hexadecimal digits are a short ID. Git also finds refs in places that Between does not support: directly in the Git directory, as `refs/NAME`, and as `refs/remotes/NAME/HEAD`. If one of them has the name of a short ID, it is refused.

**Search.** A single match is taken as the answer, so anything that could hide another one is an error:

- The one loose directory with the first two digits is listed, and the pack directory is always listed again. Every pack index is verified.
- An unreadable pack, or an index with a name that the reader does not know, is an error.
- Both directories must have the same identity and times after the search as before it. Git may move objects between them meanwhile.
- With several matches, those that lead to a commit count. A damaged match is an error. A blob or tree above the object limit is not a commit. A commit or tag above it is an error, because it cannot be read.

**Steps.** Only the commits on the way are read. Shallow or grafted history refuses them, except `~0` and `^0`.

| Resource | Limit |
| --- | ---: |
| Different objects examined for one short ID | 64 |
| Entries in the loose directory | 4,096 |
| Name with its steps | 1,024 bytes |

The other budgets, the deadline and cancellation are shared with the rest of the comparison. A history of more than about 16,000 steps reaches the lookup limit.

A test compares generated names with `git rev-parse --verify NAME^{commit}`. Another one lists the known differences. Between refuses in all of them, except that `git rev-parse` alone also counts blobs and trees as matches.

## Verification

[US-009](../stories/US-009.md) added 13 synthetic tests and extended repeated delta-work accounting. Independent worktree and integrated `main` verification passed 87 Rust tests and all four local Rust check stages on macOS. No dependencies were added. The tests cover the supported ref and object formats, ordinary and linked layouts, graph correctness, malformed and inaccessible inputs, reduced budgets and cancellation. The CLI and viewer still use synthetic data. Real repository performance and other operating systems remain unverified.
