# 0011 — Staged index capture

Status: implemented and locally verified using synthetic SHA-1 repositories.

[ADR 0024](0024-changed-content-capture.md) supersedes the capture of unchanged content.

## Decision

Read `index` from the authorized worktree-specific Git metadata directory. A missing file represents empty staged state. Invalid or inaccessible files fail explicitly. Use the existing no-follow regular-file read and verify the captured nonzero SHA-1 checksum before decoding. A linked worktree uses its own index and the previously authorized shared object store.

Support full index versions 2 and 3 initially, following the [Git index format](https://git-scm.com/docs/gitformat-index). Use a small bounded byte decoder for the fixed header, entries and extension framing, and reuse Gitoxide's hash implementation and verified object reader. `gix-index` can decode index bytes, but also parses extensions and includes dependencies for other index operations. The initial reader only requires the entry data and extension lengths. No new dependency was added.

Validate literal modes, flags, name lengths, padding, object IDs, raw paths and ordering. Reject duplicate paths and file/directory conflicts. Assume-valid and full-leaf skip-worktree flags do not affect staged content. Reject unmerged stages explicitly. Reject v4, split and sparse-directory indices, unknown flags and mandatory extensions. Intent-to-add entries are accepted since [US-035](../stories/US-035.md), and are not part of the staged state. Skip well-framed optional uppercase extensions as opaque bytes. Stat fields and extension contents are unused.

Reuse the committed snapshot leaf representation. Read verified file and symbolic link target bytes by object ID. Store gitlinks as reference IDs. Index paths remain raw logical bytes. They do not determine filesystem reads. Capture the index alone or compare it directly with a pinned committed revision in either direction. Other local endpoint combinations and explicit merge-base for local endpoints remain open. Capture diagnostics omit repository-controlled paths, IDs and bytes.

## Limits and consistency

Limit the index to 8 MiB, 32768 declared entries and 1024 extension records. Reuse the comparison budgets and component limits in [ADR 0010](0010-committed-tree-capture.md) across the index and committed tree. Check cancellation between capture, hashing chunks, parsing, object reads and completion. Validate the full index structure before reading its entries' objects. Return complete owned data or an error.

The captured index checksum detects inconsistent bytes. US-012 strengthens the shared metadata reader with post-read stamp, length and name-binding checks. A detected index replacement during capture now fails explicitly and requires a retry. Atomicity during arbitrary in-place writes and atomic capture across the index and refs remain unverified. Returned staged entry bytes remain stable after capture. The internal snapshot owner in US-013 supports manual recapture. See [ADR 0012](0012-working-copy-capture.md) and [ADR 0013](0013-comparison-snapshot-lifecycle.md).

## Verification and limitations

[US-011](../stories/US-011.md) adds 11 synthetic tests, including linked worktree isolation, absent and empty index, v2/v3 flags and optional extensions, raw paths and modes, packed blobs, malformed and inaccessible files, unsupported features and exact shared budget and path boundaries. Independent worktree and integrated `main` verification passed 108 Rust tests and all four local Rust check stages on macOS. No real repository comparison or browser verification ran. Large-repository performance and other platforms remain unverified. The CLI and viewer still use synthetic data.
