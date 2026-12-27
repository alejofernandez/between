# 0030 — Show long text diffs in pages

Status: implemented for `--demo` and in the internal repository dispatcher. Verified with synthetic data on macOS. Real-data browser acceptance is open.

Supersedes the line, row, hunk, trace and work limits in [ADR 0015](0015-bounded-diff-engine.md), and the row limit in [ADR 0025](0025-closed-content.md).

## Context

A diff above 2,048 rows could not be shown. Two engine limits stopped many files earlier: 32,768 lines on both sides together, and about 2,000 changed lines.

## Decision

- **Restart the search.** One Myers search stops after 2,000 edits, keeps the furthest point it reached and starts again there. The complete script is still checked before use. The brief suggested 1,000. The Implementer chose 2,000, because diffs that could already be shown then keep exactly the same rows.
- **Pages.** RPC version 5 returns a text diff in pages of at most 2,048 rows, 128 hunks and 256 KiB. A page can end inside a hunk. [API.md](../API.md) describes the fields.
- **No state between pages.** The backend computes the diff again for each page, and reads and verifies a closed file again. This avoids a cache of repository content, at the cost of repeated work.
- **Two independent checks.** The host and the viewer each verify that pages follow each other. The host keeps only positions, never rows.
- **On request.** The viewer loads one page for each click on `Show more`.

| Limit | Value |
| --- | ---: |
| Lines on each side | 131,072 |
| Rows in one diff | 262,144 |
| Content on each side | 4 MiB |
| Bytes in one line | 4,096 |

## Evidence

Backend times are the Implementer's, for one page in a release build. Browser times are the Lead's, with generated replies.

| Case | Result |
| --- | --- |
| 20,000 line lockfile, 5,000 changes | 13 pages, 35 ms, 18 MB peak |
| Rewritten file of 10,000 lines | 10 pages, 42 ms, 16 MB |
| Added file of 100,000 lines | 49 pages, 14 ms, 20 MB |
| 131,072 different lines on each side | 128 pages, 0.56 s, 51 MB |
| Showing the next page with 100,352 rows loaded | 1.0 s in Chromium, 1.1 s in WebKit |

[US-029](../stories/US-029.md) records the tests.

## Known limits

- One line above 4,096 bytes made the whole diff unavailable, until [ADR 0034](0034-shortened-lines.md).
- Above 2,000 changed lines, the diff is complete and correct, but not always the shortest.
- On a heavily loaded machine, the largest inputs took up to 4.5 seconds, which is the limit for one page. The file is then reported as unavailable.
- Every loaded row stays in the page, so each click takes longer in a very long diff.

## Change of the host's position (US-051, 2026-12-27)

The host kept the position of one detail, the last one read. It now keeps one for each file that was read, with the same rules for the next page, so that the viewer can keep several files open. [US-051](../stories/US-051.md) has the decision. A position still holds no rows. The backend still keeps nothing between pages.
