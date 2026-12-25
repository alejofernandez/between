# 0008 — Bounded packed-object reader

Status: implemented and locally verified for synthetic SHA-1 packs. General Git repository access remains under development.

[ADR 0024](0024-changed-content-capture.md) supersedes the order of the size check. An object above 4 MiB is now recognized from its headers and reported as too large, without failing the comparison.

[ADR 0028](0028-positional-pack-reads.md) supersedes whole-pack captures, their retention, the pack, index and work limits, and the way delta chains are rebuilt. The validation rules below otherwise still apply.

## Decision

Extend the repository reader from [ADR 0007](0007-gitoxide-byte-oriented-reader.md) with one object API. Read loose objects first. Fall back to packed lookup only when the loose object is absent. A malformed or inaccessible loose object remains an error.

Use the retained object directory to open its `pack` subdirectory and enumerate matching canonical index and pack filenames. Read bounded index contents and the selected pack into memory through the authorized directory descriptor. Use Gitoxide `gix-pack` 0.74.2 with the SHA-1 feature and default features disabled. Its byte-oriented parsers consume the captured bytes and have no reason to reopen repository paths. The locked macOS normal/build graph contains 97 packages including Between. No Gitoxide command, filter or network features are enabled.

## Validation and limits

- Support pack versions 2 and 3, version 2 indices, canonical entry headers and self-contained packs. Verify index checksums, sorted IDs, offsets, fan-out and pack association. Verify the selected pack checksum, header and count. Unselected pack payloads are not read.
- Before reconstructing a requested object's delta chain, validate indexed entry ranges, CRC32, complete compressed streams, base references, declared sizes, and copy/insert instruction bounds. Detect cycles, including reference-delta cycles. Use Gitoxide to reconstruct each member from the captured pack and verify its indexed object hash. Decode the returned object from bytes. Unrequested entries are not inflated.
- The initial lookup budgets are 4096 directory entries, 64 pack/index pairs, 8 MiB per index and 32 MiB total index bytes, 64 MiB per selected pack, and 100000 entries per index. A chain may contain up to 64 delta steps. Each inflated instruction payload or reconstructed object is limited to 4 MiB, cumulative instructions to 16 MiB, decoder work allocation to 24 MiB, and total inflated/reconstructed work to 128 MiB. The work bound accounts for repeated reconstruction when verifying every member. Lookups within one comparison share verified packs, as described below.
- Retain the previous no-follow, hardlink (relaxed for object files by [ADR 0029](0029-shared-object-files.md)) and cross-device descendant checks. Check cancellation around bounded reads, hashing, chain preflight and reconstruction. Kernel reads and individual bounded library calls do not provide immediate interruption.

## Captures shared within an operation

[US-021](../stories/US-021.md) replaces the original per-lookup capture. The operation's read budget owns the verified pack bytes and parsed indices, so they are dropped with it. Separate comparisons, refreshes and standalone lookups never share captures. CRC, delta and object hash checks still run for every returned object.

Retain at most 128 MiB of pack bytes. Release retained packs before a read that would exceed the limit, and charge any reread to the file budget. Parsed indices are kept in addition, bounded by the 32 MiB total index limit. Rescan the pack directory at most once per lookup when an object is unknown or its pack has gone. A failed scan retains no listing.

A corrupt pack or index added after the scan is therefore not noticed until a lookup triggers a rescan. Some concurrent repacks still return an error.

## Verification and limitations

[US-008](../stories/US-008.md) adds 15 synthetic pack/delta tests. It exercises ordinary and linked layouts, both delta types, forward references, empty base/result objects, checksum and instruction corruption, identity mismatch, depth and work limits, cancellation and pack-directory replacement. Independent Rust checks pass on the worktree and integrated `main` on macOS arm64 with Rust 1.85.

This implementation has per-lookup limits. US-009 adds aggregate limits for committed revision resolution in [ADR 0009](0009-committed-revision-resolution.md), extended to committed snapshots in [ADR 0010](0010-committed-tree-capture.md). Mutable snapshot budgets and large-repository performance remain open. The reader does not support cross-pack/thin-pack bases, version 1 indices, noncanonical entry headers, SHA-256, or packs beyond the current limits. Multi-pack index and auxiliary files are ignored. Direct mount tests and other platforms remain unverified. No real repository contents are exposed to the CLI or viewer.

Committed revision resolution is implemented in US-009, bounded committed tree capture in US-010, staged index capture in US-011, working-copy capture in US-012 and internal snapshot refresh in US-013. Session integration follows.
