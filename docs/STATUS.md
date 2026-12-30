# Project status

## Current state

- Git repository initialized locally on `main` with the initial documentation baseline.
- Product vision, security requirements, architecture, and M0 functional requirements are documented.
- Comparison semantics, capability policy, CLI defaults, session lifecycle, and agent workflow have been agreed. Remaining technical choices are marked as investigations or proposals.
- The Rust CLI, in-memory session core, local HTTP transport and synthetic browser viewer are integrated and locally tested. All M0 stories have landed. The synthetic foundation is demonstrated, with full milestone security acceptance still open.
- The maintainer selected `gix` for the M1 adapter. The ordinary and linked repository authorization API and initial bounded Gitoxide reader are implemented and tested on synthetic data. The reader validates metadata, reads loose and packed SHA-1 objects, resolves committed endpoints, and captures committed, staged and working-copy entries through authorized directory descriptors. See [ADR 0007](adr/0007-gitoxide-byte-oriented-reader.md), [ADR 0008](adr/0008-packed-object-reader.md), [ADR 0009](adr/0009-committed-revision-resolution.md), [ADR 0010](adr/0010-committed-tree-capture.md), [ADR 0011](adr/0011-staged-index-capture.md) and [ADR 0012](adr/0012-working-copy-capture.md).
- The internal repository session manager owns the authorized snapshot, checks operation and resource permissions and generation consistency, and shares the M0 session lifecycle. See [ADR 0013](adr/0013-comparison-snapshot-lifecycle.md) and [ADR 0014](adr/0014-repository-session-authorization.md). The CLI and viewer still use synthetic data.

## Active milestone

M2 — Safe diff rendering, initially using synthetic data. M1 internal backend implementation is complete. The [M1 acceptance review](../tests/M1_ACCEPTANCE.md) accepts its tested subset for synthetic M2 development. Standalone release security acceptance remains open. [M0 security acceptance](../tests/M0_ACCEPTANCE.md) needs review before real data is displayed in the browser. See [M2 requirements](M2_REQUIREMENTS.md) and [WORK_BREAKDOWN.md](WORK_BREAKDOWN.md).

## In progress

[SPIKE-001](stories/SPIKE-001.md) is complete as an investigation with limitations. Its fixture landed at `eb4f4c7`, and the saved evidence contains 141 observations across Chromium, Firefox, and WebKit. The Lead reviewed the recorded results and source. An independent browser rerun was blocked by automated approval review and was not repeated. [ADR 0003](adr/0003-browser-isolation-spike.md) records the findings and M0 recommendation.

[US-001](stories/US-001.md) landed at `2e99964` after independent Lead review. The dependency-free Rust package builds, all five CLI integration tests pass, and the local verification script passes all four stages from the worktree and integrated `main`.

[US-002](stories/US-002.md) landed at `caaa7f5` and `2c4c7ba` after Lead review. Fourteen core tests and five CLI tests pass. The Lead requested supplemental cross-invocation isolation coverage, which passed without a production code change, and independently verified the final worktree and integrated `main`.

[US-003](stories/US-003.md) landed at `4d3c51f` and `3222555`. Independent worktree and final `main` verification passed all 30 tests and four Rust check stages. An intermittent oversized-header test failure was reproduced and corrected in the test without changing production code. Actual system browser launch and other OS builds remain unverified.

[US-004](stories/US-004.md) landed at `04f6e8b` after independent Lead review. All 31 Rust tests, nine host protocol unit tests, and five application browser checks per engine passed on the worktree and integrated `main`. The tested engines were Chromium, Firefox, and WebKit. The actual browser navigation and transferable-port limitations remain open.

[US-005](stories/US-005.md) landed at `bab09a7`. Independent worktree and integrated `main` verification passed 34 Rust tests, nine host protocol unit tests, and nine application checks per browser engine (27 total). The [M0 acceptance record](../tests/M0_ACCEPTANCE.md) maps the evidence and gaps to each requirement. No production code changed.

[US-006](stories/US-006.md) landed at `69436cd`. The Lead independently reviewed the code and passed all 47 Rust tests (including 13 synthetic repository tests) and four Rust verification stages in the worktree and on integrated `main`. Other platforms remain unverified. The application still uses only synthetic data.

[US-007](stories/US-007.md) landed at `35aa657` and `edaca9b`. Independent review passed all 59 Rust tests (12 new reader tests) and four Rust verification stages in the worktree and on integrated `main`. An intermittent existing transport test failure prompted a test-only child-process capture correction. Its original root cause remains unconfirmed. The CLI and viewer still use synthetic data.

[US-008](stories/US-008.md) landed at `bb4201d`. Independent worktree and integrated `main` verification passed 74 Rust tests (15 new packed-object tests) and four Rust check stages. The pack reader supports bounded checksummed v2/v3 Git packs, v2 indices and same-pack OFS/REF deltas. Real repository data remains outside the CLI and viewer.

[US-009](stories/US-009.md) landed at `ad5780b`. Independent worktree and integrated `main` verification passed 87 Rust tests (13 new comparison tests) and four Rust check stages. The internal resolver supports committed ref and tag resolution, direct and default merge-base comparison, and aggregate read limits. Large history performance and session integration remain open.

[US-010](stories/US-010.md) landed at `d6f4743`. Independent worktree and integrated `main` verification passed 97 Rust tests (10 new capture tests) and four Rust check stages. The internal committed snapshot preserves raw paths, mode, object IDs and verified blob bytes, including symlink targets and gitlink IDs. Current aggregate limits restrict larger comparisons. Real repository performance and session integration remain open.

[US-011](stories/US-011.md) landed at `99f107f`. Independent worktree and integrated `main` verification passed 108 Rust tests (11 new index tests) and four Rust check stages. The internal reader captures full SHA-1 index v2/v3 and supports direct comparisons between a committed revision and `INDEX` in either direction. Unsupported index formats and unmerged entries produce explicit errors. Working-copy capture, refresh and session integration remain open.

[US-012](stories/US-012.md) landed at `ab5df81`. Independent worktree and integrated `main` verification passed 120 Rust tests (12 new WORK tests) and four Rust check stages. The internal reader captures tracked entries and untracked entries permitted by repository-local ignore rules, supports direct comparisons with `WORK`, and checks a shared operation deadline. Global ignore handling, full platform containment and performance remain open. No real data is exposed to the viewer.

[US-013](stories/US-013.md) landed at `14e6c89`. Independent worktree and integrated `main` verification passed 132 Rust tests (12 new snapshot tests) and four Rust check stages. An internal snapshot owner retains the original reader and pinned endpoints, provides generation-scoped reads, and replaces mutable sides only after complete successful recapture. Session integration remains open.

[US-014](stories/US-014.md) landed at `5c7ca1c`. Independent worktree and integrated `main` verification passed 149 Rust tests (17 new repository-session tests) and four Rust check stages. The shared lifecycle authenticates repository summary, changed-entry reads and refresh for an immutable comparison. Expiry and revocation suppress in-flight results. Wire integration and browser assurance remain open.

M1 Lead acceptance review of `0058d60` independently passed 149 Rust tests and all four local Rust check stages. The [review record](../tests/M1_ACCEPTANCE.md) maps each M1 requirement to evidence and remaining conditions. It identifies browser isolation, filesystem containment, global ignore handling, committed/index-only capture deadlines and real-data transport integration as unresolved before real repository exposure.

[US-015](stories/US-015.md) landed at `2b0690e`. Independent worktree and integrated `main` verification passed 162 Rust tests (13 new diff tests) and four Rust check stages. The internal diff engine uses a borrowed generation-bound manifest, unique exact rename inference and bounded line hunks. It preserves raw line endings, modes and non-text metadata. See [ADR 0015](adr/0015-bounded-diff-engine.md). Rendering and wire integration remain open.

[SPIKE-003](stories/SPIKE-003.md) is complete. The Lead directly compared vanilla TypeScript, Preact and Lit with an isolated synthetic fixture. Type checking, repeat builds, all nine ordinary browser check groups and all 162 existing Rust tests passed. [ADR 0016](adr/0016-frontend-framework-investigation.md) records the maintainer’s selection of Preact with TypeScript and esbuild.

[US-016](stories/US-016.md) landed at `4d071b0`. The synthetic Preact viewer displays ten changed-file entries, unified text hunks and non-text metadata. Independent worktree and integrated `main` checks passed the exact asset rebuild, seven frontend and eleven host unit tests, 162 Rust tests and four Rust verification stages, and 27 ordinary application browser check groups. Four inspected local visual states matched across immediate repeats and both worktrees. See [ADR 0017](adr/0017-synthetic-diff-viewer.md).

[US-017](stories/US-017.md) landed at `eb5d883`. The synthetic demo runs the actual bounded diff computation and serves an authorized manifest and selected detail through RPC v2. Independent worktree and integrated `main` verification passed 167 Rust tests, four Rust stages, ten frontend and eleven host unit tests, exact asset rebuild and 27 ordinary browser check groups. Four inspected local visual states matched across the worktree and integrated build. The Cargo lockfile and 98-package macOS graph remain unchanged. See [ADR 0018](adr/0018-computed-synthetic-diff-contract.md).

[US-018](stories/US-018.md) landed at `a8c8095`. The internal repository-session dispatcher computes generation-bound manifests and selected details with shared bounded RPC v2 conversion and lifecycle checks. Independent worktree and integrated `main` validation passed 177 Rust tests, four Rust stages, ten frontend and eleven host unit checks, exact asset rebuild and 27 ordinary browser check groups. Four repeatable visual states matched US-017 exactly. The Cargo lockfile and 98-package macOS graph remained unchanged. See [ADR 0019](adr/0019-repository-session-diff-dispatch.md).

[US-019](stories/US-019.md) landed at `7e999b1`. The local HTTP server now exercises the repository dispatcher in Unix tests with disposable committed and staged fixtures. Independent worktree and integrated `main` verification passed 187 Rust tests and all four local stages. See [ADR 0020](adr/0020-repository-http-fixtures.md).

[US-020](stories/US-020.md) landed at `5a4f816`. One 30-second cooperative deadline now covers committed, staged and working-copy captures and refreshes. Independent verification passed 193 Rust tests and all four local stages in the worktree and on integrated `main`. See [ADR 0021](adr/0021-comparison-capture-deadline.md).

[US-021](stories/US-021.md) landed at `6da5e73`. A comparison now captures each pack once, so ordinary cloned repositories no longer exhaust the file budget. Independent review and integrated `main` verification passed, with 201 Rust tests and all four local stages. US-027 later removed its pack size limit. See [ADR 0008](adr/0008-packed-object-reader.md).

[US-022](stories/US-022.md) landed at `924c837`. The viewer lists up to 2,000 changed files through bounded pages and explains larger comparisons without ending the session. Rust, frontend and three-engine browser checks passed on integrated `main`. See [ADR 0023](adr/0023-paged-changed-file-list.md).

[US-023](stories/US-023.md) landed at `ae6499b`. A comparison reads content only for files that differ, so its cost follows the size of the change. One file above 4 MiB no longer fails the comparison. Checks passed on integrated `main`. See [ADR 0024](adr/0024-changed-content-capture.md).

[US-024](stories/US-024.md) landed at `27af1df`. Lockfiles and files above 512 KiB are listed but stay closed until requested. Binary files are described by size and object ID. Checks passed on integrated `main`. See [ADR 0025](adr/0025-closed-content.md).

[US-025](stories/US-025.md) landed at `d92f2dd`. The merge base is found by reading about as many commits as were added since it. Checks passed on integrated `main`. See [ADR 0026](adr/0026-bounded-merge-base-walk.md).

[US-026](stories/US-026.md) landed at `b71a17d`. It closes three gaps in the filesystem boundary and adds repeatable containment evidence on macOS. Checks passed on integrated `main`. See [ADR 0027](adr/0027-filesystem-containment-evidence.md).

[US-027](stories/US-027.md) landed at `fc07260` and `ee3d0b8`. Packs of any size are read by position, and repositories with many tags or long delta chains no longer fail. Checks passed on integrated `main`. See [ADR 0028](adr/0028-positional-pack-reads.md).

[API.md](API.md) documents the contract between the browser and the CLI. Its examples are tested on both sides.

[US-028](stories/US-028.md) landed at `93bb3b0`. Repositories that share object files with a local clone can be opened. See [ADR 0029](adr/0029-shared-object-files.md).

[US-029](stories/US-029.md) landed at `35e4549`. Long text diffs are shown completely, one page at a time, with RPC version 5. See [ADR 0030](adr/0030-paged-text-diffs.md).

## Next steps

1. Improve the [clarity of the diff](ROADMAP.md#clarity-of-the-diff). The maintainer started this on 2026-12-26. Edited lines show what changed inside them since [US-037](stories/US-037.md), and edits are side by side since [US-038](stories/US-038.md), with added code always on the right and removed code on the left since [US-040](stories/US-040.md). An outline lists the functions that were added, removed or changed since [US-039](stories/US-039.md). Unchanged lines around the changes can be shown since [US-041](stories/US-041.md), with their own scope `context:read` and a rate limit ([ADR 0036](adr/0036-context-read.md)). Tabs and backslashes are shown and copied as they are, and a bar with the path and the choice of view stays in sight, since [US-042](stories/US-042.md). The headers show only what changed since [US-043](stories/US-043.md). The changed files are a slim tree with a filter since [US-044](stories/US-044.md). Names in every script are shown as written since [US-045](stories/US-045.md). Short commit IDs and steps such as `HEAD~1` are accepted since [US-046](stories/US-046.md). An edited line stays next to its new version, below code that was added above it, since [US-047](stories/US-047.md). The row of hidden lines names the function below it since [US-048](stories/US-048.md). Functions of one line and rewritten ones are named since [US-049](stories/US-049.md). All files are in one scrolling panel, and load shortly before the reader gets to them, since [US-052](stories/US-052.md). Each is a card with a header that stays in view ([US-050](stories/US-050.md)). The rows of hidden lines are small, can show a whole function, and code has no labels, since [US-053](stories/US-053.md). A line is beside the lines it was split into since [US-054](stories/US-054.md). The maintainer's rule is not to infer when it is not clear. Inner functions of long TypeScript and JavaScript functions are named since [US-055](stories/US-055.md). The next step is an explanation of the rare movement that US-053 records.
2. The filesystem review for the [first real comparisons](ROADMAP.md#first-real-comparisons) is recorded in [ADR 0027](adr/0027-filesystem-containment-evidence.md). The browser protections and isolation tests of [US-030](stories/US-030.md) landed. The remaining risk in [ADR 0031](adr/0031-browser-isolation-review.md) is accepted for the maintainer's own committed, staged and working copy changes on macOS. [US-031](stories/US-031.md) landed and opens them in the viewer. See [ADR 0032](adr/0032-open-repository.md). [US-033](stories/US-033.md) added refresh and [US-034](stories/US-034.md) the working copy. Other platforms remain open.
3. Review production-scale limits and real-data delivery against [M1 acceptance](../tests/M1_ACCEPTANCE.md). Browser isolation remains open for review. The system opener was tested once with Chrome ([ADR 0032](adr/0032-open-repository.md)).
4. [Before sharing with others](ROADMAP.md#before-sharing-with-others) lists what a wider use needs: the browser risk, submodules that moved to another commit, and the other differences from Git. None of the maintainer's three repositories checked has these cases. After the first clarity work, test the two ways to block outside connections.
5. If the application suite fails again in the refresh scenario, use the reported line to find the cause.
6. An optional build shares a real comparison with one person through a Cloudflare tunnel, with `--public` ([US-060](stories/US-060.md#outcome)). The maintainer opened one on a phone and it worked. Since [US-070](stories/US-070.md), the visitor can reload the page and continue. That also worked on a phone. A security review by the Lead found five problems, fixed in [US-071](stories/US-071.md#outcome). With `--confirm`, the visitor must also type a code ([US-061](stories/US-061.md#outcome)). The maintainer tried it and it worked. It still needs checks from another computer and network, and the independent review of [US-064](stories/US-064.md). The Rust version is current since [US-058](stories/US-058.md).
7. With `--review`, a person can comment on lines in a local page and send the comments once, and the command prints them as a report ([US-073](stories/US-073.md#outcome)). Sending has a scope and size limits of its own ([ADR 0042](adr/0042-review-feedback.md)). The same through a tunnel is being built ([US-074](stories/US-074.md)).
8. When a session ends for abuse, its last refusal can be lost, because the server closes the connections at once. The session still ends. On a busy computer this makes `context_over_http_needs_its_scope_and_ends_the_session_when_abused` fail now and then, also before [US-055](stories/US-055.md).

## Open technical decisions

The dedicated `MessageChannel` candidate and route-specific CSP are implemented. The application tests confirm opaque DOM access denial, credential-free observed DOM/URLs/storage, and revocation when an ordinary iframe reload is detected. The spike recorded navigation-based request and transferable-port limitations, and the wider browser effects remain unverified on the application. The M0 timeout ranges and Rust HTTP transport are documented in [ADR 0004](adr/0004-local-http-transport.md) and the CLI requirements. The Gitoxide reader supports a bounded metadata, loose-object and packed-object subset. General repository access remains open. The frontend investigation is complete and Preact is selected.

The Lead updates this checkpoint when a significant planning decision changes, a story lands, or a session closes. The repository and committed handbacks are the source of truth if status and Git state disagree.
