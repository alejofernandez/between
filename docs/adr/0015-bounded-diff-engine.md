# 0015 — Bounded diff engine

Status: implemented and locally verified with synthetic snapshots. [ADR 0018](0018-computed-synthetic-diff-contract.md) connects the engine to the synthetic demo session, transport and viewer. Repository-backed wire integration remains pending.

[ADR 0030](0030-paged-text-diffs.md) replaces the line, row, hunk, trace and work limits below, and restarts long searches instead of failing.

## Decision

Build a borrowed change manifest from one immutable comparison snapshot. Retain its generation and raw base/target entry references. Merge ordered raw paths and identify additions, deletions, modifications, and type or mode changes. Match same-path entries first. Infer exact renames only for unique unmatched additions and deletions sharing an object ID and compatible entry family (regular, symlink or gitlink). Keep ambiguous candidates separate. Preserve executable mode changes on regular-file renames. Sort by target path, or base path for deletions.

Compute detail for one manifest selection. Return typed metadata-only, binary, symlink, gitlink, type-change or text results. Text requires valid UTF-8 without NUL. Split text at LF and retain all original terminator bytes, including CRLF and missing final newline. Control characters and other repository-controlled bytes remain data. The renderer must insert them as inert text.

Use a bounded Myers shortest edit script on interned exact line tokens. Trim matching prefix and suffix, and directly emit pure addition or deletion regions. Use triangular frontier storage for other regions, with deterministic tie choices and checked traceback indices. Validate the entire reconstructed edit script against original and updated tokens and counts. Build hunks with three unchanged context lines, merging touching or overlapping ranges. Rows carry one-based old and new line numbers where applicable, with unified-diff range convention for absent sides.

This approach avoids new dependencies and repository access. It returns an exact edit script within the configured limits; similarity rename detection, copy detection and Git-specific hunk placement are future investigations.

[US-032](../stories/US-032.md) puts the deletions of each changed block before its additions, as Git does. This runs on the complete script before its validation.

## Limits

Manifest and detail computations have independent five-second cooperative deadlines and cancellation checks. They use borrowed snapshot data and do not cache results across calls. Bound work before allocation and during processing. The caller receives a complete manifest or file detail, or an explicit error. An unavailable file detail leaves the complete manifest usable.

| Resource | Initial limit |
| --- | ---: |
| Manifest input entries and records | 65536 |
| Manifest raw path bytes | 16 MiB |
| Individual input file bytes | 4 MiB |
| Combined input lines per detail | 32768 |
| Counted algorithm work | 8 million steps |
| Myers trace cells | 2 million (16 MiB of eight-byte cells on the tested platform) |
| Output rows / hunks | 16384 / 2048 |
| Referenced output body bytes, including symlink targets | 4 MiB |

The bounds cover counted work, cells and referenced data. Interning, entry structures and bounded library calls have additional overhead, and individual calls may delay cancellation. Process peak memory, worst-case duration and real-repository performance remain unmeasured. Larger or difficult diffs can exceed the initial limits and return explicit errors.

## Verification

[US-015](../stories/US-015.md) added 13 synthetic tests. They exercise deterministic exact rename inference and ambiguous pairs, raw paths and hostile text, binary/link/type/mode details, empty files, line endings and context ranges, large pure changes without trace allocation, 3969 exhaustive small-sequence pairs with independent minimum-edit comparison and hunk reconstruction, exact reduced budgets, cancellation, deadline and generation binding. Independent worktree and integrated `main` verification passed 162 Rust tests and all four local Rust check stages on macOS. No dependencies were added. Browser and visual suites did not run. The CLI and viewer still use synthetic data.
