# 0007 — Gitoxide byte-oriented repository reader

Status: implemented and locally verified for bounded SHA-1 loose objects and metadata. General repository access remains under development.

## Decision

Use the selected Gitoxide implementation through its byte-oriented component crates. The repository reader consumes the authorized layout from [ADR 0006](0006-repository-layout-authorization.md), anchors the object-store directory and supplies only bounded bytes to Gitoxide. No original repository path is passed to the high-level repository or object database APIs. This preserves the directory authorization across file opens and avoids the alternate-store behavior observed in [SPIKE-002](0005-git-library-investigation.md).

Use `gix-config` 0.60.0, `gix-ref` 0.67.1, `gix-object` 0.64.1, `gix-hash` 0.26.2 and `gix-zlib` 0.1.0, with only the required SHA-1 features. These versions were tested under Rust 1.85 in the earlier investigation. The macOS normal/build dependency graph contains 94 distinct packages including Between. No Gitoxide command, filter, protocol, transport or credential features are enabled. The top-level `gix` crate is unnecessary for this reader.

## Supported subset and limits

- Parse common and optional worktree configuration without resolving includes. Support ordinary Git format version 0 and the limited SHA-1 version 1 extensions. Reject structural ambiguity, includes, redirections, unsupported extensions, alternate-store markers and replacement refs. Validate bounded packed-ref records without resolving revisions.
- Read loose objects only by an internally supplied typed SHA-1 object ID. Derive the path inside the retained object directory. Decode the zlib stream in bounded chunks, verify complete input, exact canonical header and object hash, and parse the Git object from bytes. Check cancellation between decode chunks and surrounding steps. Object debug output omits payloads.
- Limit configuration to 64 KiB, packed refs to 1 MiB (8 MiB since [ADR 0028](0028-positional-pack-reads.md)), compressed and decoded object payloads to 4 MiB and the loose header to 64 bytes. These are initial per-read limits. They do not measure total memory or repository traversal cost.
- Reject symlinks, hardlinked regular files (except object files since [ADR 0029](0029-shared-object-files.md)) and cross-device descendant entries in the authorized read primitive. Missing optional files are distinct from incompatible or unreadable entries. Same-device mount containment remains unverified.

## Remaining work

[ADR 0008](0008-packed-object-reader.md) extends this boundary to bounded packed and delta object reads. Bounded revision traversal, ref resolution, entry validation, index and working-copy snapshots, aggregate comparison limits and session-level resource enforcement remain pending. Hardlinked loose objects, such as those created by some local clones, are currently unsupported. Cancellation does not interrupt kernel reads or a single bounded parser/hash operation. The reader is exercised by synthetic tests only and has no CLI or browser caller.

Independent worktree and integrated `main` verification passed 59 Rust tests, including 12 new reader tests, plus formatting, Clippy and build on macOS arm64 with Rust 1.85. See [US-007](../stories/US-007.md) for the exact evidence and limitations. The existing M0 browser acceptance remains open before real repository content is displayed.
