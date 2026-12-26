# Architecture decision records

This directory contains records of individual architecture decisions. The current design and decision status are summarized in [ARCHITECTURE.md](../ARCHITECTURE.md).

Each record should document the context, alternatives considered, decision, status, security implications, and relevant verification evidence.

Individual decision records will be added as the design and technical investigations progress.

- [0001 — Comparison modes](0001-comparison-modes.md)
- [0002 — Local session lifecycle](0002-local-session-lifecycle.md)
- [0003 — Browser isolation and message channel](0003-browser-isolation-spike.md)
- [0004 — Local HTTP transport](0004-local-http-transport.md)
- [0005 — Git library investigation](0005-git-library-investigation.md)
- [0006 — Repository layout authorization](0006-repository-layout-authorization.md)
- [0007 — Gitoxide byte-oriented repository reader](0007-gitoxide-byte-oriented-reader.md)
- [0008 — Bounded packed-object reader](0008-packed-object-reader.md)
- [0009 — Committed revision resolution](0009-committed-revision-resolution.md)
- [0010 — Committed tree capture](0010-committed-tree-capture.md)
- [0011 — Staged index capture](0011-staged-index-capture.md)
- [0012 — Working-copy capture](0012-working-copy-capture.md)
- [0013 — Comparison snapshot lifecycle](0013-comparison-snapshot-lifecycle.md)
- [0014 — Repository session authorization](0014-repository-session-authorization.md)
- [0015 — Bounded diff engine](0015-bounded-diff-engine.md)
- [0016 — Minimal frontend investigation](0016-frontend-framework-investigation.md)
- [0017 — Synthetic diff viewer](0017-synthetic-diff-viewer.md)
- [0018 — Computed synthetic diff contract](0018-computed-synthetic-diff-contract.md)
- [0019 — Repository session diff dispatch](0019-repository-session-diff-dispatch.md)
- [0020 — Repository sessions over local HTTP](0020-repository-http-fixtures.md)
- [0021 — Comparison capture deadline](0021-comparison-capture-deadline.md)
- [0022 — Scale target and limit principles](0022-scale-target-and-limits.md)
- [0023 — Paged changed file list](0023-paged-changed-file-list.md)
- [0024 — Capture only changed content](0024-changed-content-capture.md)
- [0025 — Content that stays closed until requested](0025-closed-content.md)
- [0026 — Find the merge base without the full history](0026-bounded-merge-base-walk.md)
- [0027 — Filesystem containment checks and evidence](0027-filesystem-containment-evidence.md)
- [0028 — Read packs by position](0028-positional-pack-reads.md)
- [0029 — Accept object files with more than one link](0029-shared-object-files.md)
- [0030 — Show long text diffs in pages](0030-paged-text-diffs.md)
- [0031 — Browser isolation before real data (remaining risk accepted for a limited scope)](0031-browser-isolation-review.md)
- [0032 — Open a repository from the command line](0032-open-repository.md)
- [0033 — Read the personal Git ignore file](0033-personal-ignore-file.md)
- [0034 — Show a part of very long lines](0034-shortened-lines.md)
- [0035 — Recognize functions with a small scanner](0035-recognize-functions.md)
