# 0009 — Committed revision resolution

Status: implemented and locally verified using synthetic SHA-1 repositories.

[ADR 0026](0026-bounded-merge-base-walk.md) supersedes the complete traversal for merge bases. [ADR 0024](0024-changed-content-capture.md) raises the lookup limit to 16,384.

[ADR 0028](0028-positional-pack-reads.md) raises the inflated and reconstructed work budget from 512 MiB to 3 GiB.

## Decision

Resolve `HEAD`, full SHA-1 object IDs, and exact branch, tag or remote-tracking ref names. Short names must match at most one supported namespace. Fully qualified names must be within `refs/heads/`, `refs/tags/` or `refs/remotes/`. A full 40-digit hexadecimal input denotes an object ID. Short hexadecimal names can match an exact ref, but object ID prefix search and revision expressions are unsupported.

Read `HEAD` from the authorized worktree-specific Git directory and shared refs from the common directory. Validate names using Gitoxide byte-oriented ref validation. Limit ref names to 1024 bytes and 64 components. Validate the entire loose ref value and fall back to the captured packed refs only when the loose file is absent. Reject duplicate packed refs and replacement metadata. Bound symbolic ref and annotated tag chains to eight steps. Validate each tag's declared target kind against the verified target object. Resolve to a typed commit and tree ID. Packed-ref peeled hints do not determine the result.

Support direct and merge-base modes with merge-base as the default. Keep requested base, effective base and target IDs separately. For merge-base, use Gitoxide parsed commit data and traverse the complete parent graph of both commits. Remove the parents of common ancestors from the set of common ancestors to find the best bases. This small iterative algorithm uses the existing authorized reader, propagates missing-parent errors, and avoids opening repository paths through a graph library. Require a unique best base. Return distinct errors for no common ancestor, multiple best bases, shallow or grafted history and malformed or missing ancestry. Direct mode only requires the endpoint commits.

## Limits

Each resolution has a shared budget of 512 MiB captured file bytes, 512 MiB inflated or reconstructed object work, 4096 object lookups and 32768 parent edges. Repeated config, ref, index and pack captures count. Since [US-021](../stories/US-021.md), an operation normally captures each pack and its index once. Per-lookup limits from ADR 0008 also apply. Retain parsed commit IDs, tree IDs and parent IDs within the operation to avoid reading the same commit again. No raw commit bodies are cached. Check cancellation between bounded reads, decoder calls and graph steps.

The resolver reads all ancestors for merge-base, which limits larger histories. Performance optimization and cancellation within individual library calls require further work. Ref values are cached per name, but reading several refs is not an atomic repository-wide snapshot. Returned IDs remain pinned if refs change later. US-010 extends the same operation budget to both committed tree captures and validates their tree bodies. See [ADR 0010](0010-committed-tree-capture.md).

## Verification

[US-009](../stories/US-009.md) added 13 synthetic tests and extended repeated delta-work accounting. Independent worktree and integrated `main` verification passed 87 Rust tests and all four local Rust check stages on macOS. No dependencies were added. The tests cover the supported ref and object formats, ordinary and linked layouts, graph correctness, malformed and inaccessible inputs, reduced budgets and cancellation. The CLI and viewer still use synthetic data. Real repository performance and other operating systems remain unverified.
