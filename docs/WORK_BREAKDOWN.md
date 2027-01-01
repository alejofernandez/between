# Work breakdown

This is the active implementation plan. [ROADMAP.md](ROADMAP.md) defines milestone objectives. Individual briefs in [stories/](stories/README.md) define acceptance criteria, scope, and verification. The Lead maintains this index and the briefs.

## Workflow

| Status | Meaning |
| --- | --- |
| `planned` | Identified but needs further specification. |
| `drilled` | Ready for assignment once dependencies are satisfied. |
| `assigned` | Explicitly assigned to a role and agent, with an agreed base commit and worktree. |
| `in-review` | A committed handback awaits Lead or independent review. |
| `landed` | Accepted, integrated, verified, and recorded. |
| `blocked` | Cannot proceed until the recorded dependency or issue is resolved. |
| `parked` | Deliberately deferred. Requires an explicit decision to reactivate. |

Only `assigned` work may be started by an implementer. The Lead records assignments, reviews, and outcomes. When the Lead authors code, assign another agent to independently review it before integration. Keep statuses here rather than duplicating them in story briefs.

Dependencies specify the required integration or investigation outcome. Prefer short stories based on the integrated revision. Run independent work in parallel only when the relevant boundaries and dependencies permit it. Revalidate a parked brief against the current code before reassigning it.

## M0 — Secure local foundation

Goal: establish the local authentication, authorization, and browser isolation model with synthetic data. See [M0 requirements](M0_REQUIREMENTS.md). The following is the initial breakdown. Later briefs will be drilled as the browser isolation investigation resolves the technical choices.

| ID | Story | Dependencies | Status | Assignee |
| --- | --- | --- | --- | --- |
| [SPIKE-001](stories/SPIKE-001.md) | Investigate browser isolation and message channel | Documentation baseline | `landed` | Implementer (Codex), Lead recovery and evidence review |
| [US-001](stories/US-001.md) | Establish Rust project and local verification | SPIKE-001 | `landed` | Implementer (Codex), Lead review |
| [US-002](stories/US-002.md) | Implement session lifecycle and authorization core | US-001 | `landed` | Implementer (Codex), Lead review |
| [US-003](stories/US-003.md) | Implement standalone CLI and authenticated loopback transport | US-002 | `landed` | Implementer (Codex), Lead review |
| [US-004](stories/US-004.md) | Implement trusted host and sandboxed synthetic viewer | SPIKE-001, US-003 | `landed` | Implementer (Codex), Lead review |
| [US-005](stories/US-005.md) | Verify M0 security acceptance and shutdown paths | US-004 | `landed` | Implementer (Codex), Lead review |

### Assignment record

- **SPIKE-001:** Implementer, Codex sub-agent (GPT-6.2-sol). Branch `spike/m0-browser-isolation`, dedicated worktree `between-spike-001/Code diff tool`, base `f79ec1e`. Experimental fixture recovered and integrated at `eb4f4c7`. The Lead reviewed the saved 141 observations and source text. An independent browser rerun was blocked and not repeated. Outcome and limitations are in [ADR 0003](adr/0003-browser-isolation-spike.md).
- **US-001:** Implementer, Codex sub-agent (GPT-6.2-sol). Branch `build/m0-us-001-scaffold`, dedicated worktree `between-us-001/Code diff tool`, base `e055202`. Reviewed and fast-forwarded `2e99964`. Clean handback with no rework. The Lead independently ran all four verification stages in the worktree, from another working directory, and on integrated `main`; five CLI tests passed in each run.
- **US-002:** Implementer, Codex sub-agent (GPT-6.2-sol). Branch `feat/m0-us-002-session-core`, dedicated worktree `between-us-002/Code diff tool`, base `94ac3ff`. Reviewed and fast-forwarded implementation `caaa7f5` and supplemental test `2c4c7ba`. Light review rework: add cross-invocation credential isolation coverage, with no production code change. Lead independently passed all four Rust verification stages on the final worktree and integrated `main`, with 14 core and five CLI tests.
- **US-003:** Implementer, Codex sub-agent (GPT-6.2-sol). Branch `feat/m0-us-003-transport`, dedicated worktree `between-us-003/Code diff tool`, base `9e57d22`. Reviewed and fast-forwarded `4d3c51f` and test correction `3222555`. First integrated run exposed an intermittent reset during oversized-header rejection. The Implementer reproduced it, strengthened boundary assertions and accounted for early TCP closure in the oversized-request test. Final Lead verification passed all four Rust stages in the worktree and on integrated `main` (30 tests).
- **US-004:** Implementer, Codex sub-agent (GPT-6, `/root/us_004`). Branch `feat/m0-us-004-viewer`, dedicated worktree `between-us-004/Code diff tool`, base `290c984`. Reviewed and fast-forwarded `04f6e8b`. Lead independently passed the Rust verification stages (31 tests), nine host protocol unit tests and 15 application browser check groups on the final worktree and integrated `main`. The preliminary review identified a temporary fragment reference in the RegExp result, which the Implementer removed before handback.
- **US-005:** Implementer, Codex sub-agent (GPT-6, `/root/us_005`). Branch `test/m0-us-005-acceptance`, dedicated worktree `between-us-005/Code diff tool`, base `3598a20`. Reviewed and fast-forwarded `bab09a7`. The Lead independently passed all four Rust stages (34 tests), nine host tests, and 27 browser check groups on the final worktree and integrated `main`. No production code changed. Remaining M0 acceptance items are recorded in [the verification record](../tests/M0_ACCEPTANCE.md) and [STATUS.md](STATUS.md).

When assigning work, record the story ID, role, actual agent/model, branch, worktree, base commit, and any dependent review. When work is handed back, record its commit and switch the story to `in-review`. On integration, record the reviewed and landed commits and update the story outcome and [STATUS.md](STATUS.md).

## M1 — Safe repository access

See [M1 requirements](M1_REQUIREMENTS.md). Work starts with synthetic repository access independently of the remaining M0 browser acceptance.

| ID | Story | Dependencies | Status | Assignee |
| --- | --- | --- | --- | --- |
| [SPIKE-002](stories/SPIKE-002.md) | Investigate Git library candidates | Synthetic fixture, independent of browser acceptance | `landed` | Lead (Codex) |
| [US-006](stories/US-006.md) | Establish repository and worktree authorization boundary | SPIKE-002 | `landed` | Implementer (Codex), Lead review |
| [US-007](stories/US-007.md) | Integrate Gitoxide metadata and loose-object readers | US-006 | `landed` | Implementer (Codex), Lead review |
| [US-008](stories/US-008.md) | Read packed and delta objects with Gitoxide | US-007 | `landed` | Implementer (Codex), Lead review |
| [US-009](stories/US-009.md) | Resolve committed revisions and comparison endpoints | US-008 | `landed` | Implementer (Codex), Lead review |
| [US-010](stories/US-010.md) | Capture bounded committed Git trees | US-009 | `landed` | Implementer (Codex), Lead review |
| [US-011](stories/US-011.md) | Capture the staged Git index | US-010 | `landed` | Implementer (Codex), Lead review |
| [US-012](stories/US-012.md) | Capture the bounded working copy | US-011 | `landed` | Implementer (Codex), Lead review |
| [US-013](stories/US-013.md) | Own stable comparison snapshots and refresh mutable endpoints | US-012 | `landed` | Implementer (Codex), Lead review |
| [US-014](stories/US-014.md) | Integrate authorized comparison snapshots with the session core | US-013 | `landed` | Implementer (Codex), Lead review |

SPIKE-002 was completed by the Lead directly as an investigation. Its [reproduction record](../experiments/git-library/README.md) contains the fixture, exact probes and locked versions. The maintainer selected `gix`. Remaining repository adapter boundaries will be addressed by successive stories. Full M0 browser acceptance remains open.

- **US-006:** Implementer, Codex sub-agent (GPT-6, `/root/us_006`). Branch `feat/m1-us-006-repository-boundary`, dedicated worktree `between-us-006/Code diff tool`, base `d5d7a40`. Reviewed and fast-forwarded `69436cd`. Preliminary Lead review requested no-follow opens of explicit metadata grants and narrowed reserved metadata namespace checks to their actual locations. The Implementer reproduced both findings and added regression tests before handback. All 47 Rust tests and four verification stages passed independently in the worktree and on integrated `main`.
- **US-007:** Implementer, Codex sub-agent (GPT-6, `/root/us_007`). Branch `feat/m1-us-007-gitoxide-reader`, dedicated worktree `between-us-007/Code diff tool`, base `d189aab`. Reviewed and fast-forwarded `35aa657` and test-only correction `edaca9b`. Preliminary review requested redacted object debug output and cancellation checks. Independent verification exposed an intermittent existing stdout shutdown assertion. The Implementer strengthened output capture and synchronized test child creation. The original failure did not reproduce. Final Lead verification passed all 59 tests and four Rust stages on the final worktree and integrated `main`.
- **US-008:** Implementer, Codex sub-agent (GPT-6, `/root/us_008`). Branch `feat/m1-us-008-pack-reader`, dedicated worktree `between-us-008/Code diff tool`, base `a0376e4`. Reviewed and fast-forwarded `bb4201d`. Preliminary Lead review requested canonical pack-entry header guards, a generalized object return type and empty base/result delta coverage. The Implementer incorporated these in the handback. All 74 Rust tests and four verification stages passed independently in the worktree and integrated `main`.
- **US-009:** Implementer, Codex sub-agent (GPT-6, `/root/us_009`). Branch `feat/m1-us-009-revision-resolver`, dedicated worktree `between-us-009/Code diff tool`, base `0b0f402`. Reviewed and fast-forwarded `ad5780b`. Preliminary Lead review requested explicit exact hexadecimal ref handling and malformed packed-ref coverage. The Implementer incorporated both. The Lead independently passed all 87 Rust tests and four verification stages in the worktree and on integrated `main`. The locked normal/build dependency graph remained at 97 packages.
- **US-010:** Implementer, Codex sub-agent (GPT-6, `/root/us_010`). Branch `feat/m1-us-010-tree-capture`, dedicated worktree `between-us-010/Code diff tool`, base `32c8252`. Reviewed and fast-forwarded `d6f4743`. Preliminary Lead review checked canonical mode parsing, nonadjacent duplicate names, shared limits and cancellation around sorting. The Implementer covered these in the handback. The Lead independently passed all 97 Rust tests and four verification stages in the worktree and on integrated `main`. The locked normal/build dependency graph remained at 97 packages.
- **US-011:** Implementer, Codex sub-agent (GPT-6, `/root/us_011`). Branch `feat/m1-us-011-index-capture`, dedicated worktree `between-us-011/Code diff tool`, base `248d66a`. Reviewed and fast-forwarded `99f107f`. Preliminary Lead review requested exact saturated path length, zero padding, extension count and cumulative read-budget coverage. The Implementer incorporated these in the handback. The Lead independently passed all 108 Rust tests and four verification stages in the worktree and on integrated `main`. The locked normal/build dependency graph remained at 97 packages.
- **US-012:** Implementer, Codex sub-agent (GPT-6, `/root/us_012`). Branch `feat/m1-us-012-work-capture`, dedicated worktree `between-us-012/Code diff tool`, base `be89d83`. Reviewed and fast-forwarded `ab5df81`. Preliminary Lead review requested single-component validation, rule-stamp consistency, deadline checks, and explicit activation of worktree configuration. The Implementer incorporated these in the handback. The Lead independently passed all 120 Rust tests and four verification stages in the worktree and on integrated `main`. The locked normal/build dependency graph contains 98 packages, with only `gix-ignore` added. Native non-UTF-8 filename and FIFO fixture limitations are recorded in the story outcome.
- **US-013:** Implementer, Codex sub-agent (GPT-6, `/root/us_013`). Branch `feat/m1-us-013-snapshot-refresh`, dedicated worktree `between-us-013/Code diff tool`, base `fd2449c`. Reviewed and fast-forwarded `14e6c89`. Preliminary Lead review requested generation guard tests with invalid metadata and preservation of both sides after a second-side capture failure. The Implementer covered these in the handback. The Lead independently passed all 132 Rust tests and four verification stages in the worktree and on integrated `main`. The locked normal/build dependency graph remained at 98 packages.
- **US-014:** Implementer, Codex sub-agent (GPT-6, `/root/us_014`). Branch `feat/m1-us-014-repository-session`, dedicated worktree `between-us-014/Code diff tool`, base `bfb66c4`. Reviewed and fast-forwarded `5c7ca1c`. Preliminary Lead review requested changed-mode and selected-side read cases, independent scope guards before owner access, committed-only grant removal, and suppression of success and failure after terminal transitions. The Implementer covered these in the handback. The Lead independently passed all 149 Rust tests and four verification stages in the worktree and on integrated `main`. The locked normal/build dependency graph remained at 98 packages.

The Lead reviewed M1 acceptance at `0058d60`, reran all 149 Rust tests and all four local verification stages, and recorded the [requirement-level evidence and remaining conditions](../tests/M1_ACCEPTANCE.md). The supported internal backend is accepted for synthetic M2 work. Real-data CLI, HTTP and viewer exposure and standalone release security acceptance remain open. No repository implementation story is currently assigned.

## M2 — Safe diff rendering

See [M2 requirements](M2_REQUIREMENTS.md). Initial work uses synthetic data while the M0/M1 real-data acceptance conditions remain open.

| ID | Story | Dependencies | Status | Assignee |
| --- | --- | --- | --- | --- |
| [US-015](stories/US-015.md) | Compute bounded file changes and line hunks | US-014, M1 internal acceptance | `landed` | Implementer (Codex), Lead review |
| [SPIKE-003](stories/SPIKE-003.md) | Compare minimal frontend candidates | US-015, M1 internal acceptance | `landed` | Lead (Codex) |
| [US-016](stories/US-016.md) | Render synthetic diff viewer | US-015, SPIKE-003, M1 internal acceptance | `landed` | Implementer (Codex), Lead review |
| [US-017](stories/US-017.md) | Connect diff engine to synthetic viewer | US-015, US-016, M1 internal acceptance | `landed` | Implementer (Codex), Lead review |
| [US-018](stories/US-018.md) | Authorize computed diffs through repository session | US-014, US-015, US-017, M1 internal acceptance | `landed` | Implementer (Codex), Lead review |
| [US-019](stories/US-019.md) | Connect repository sessions to local HTTP | US-018, M1 internal acceptance | `landed` | Implementer (Codex), Lead review |
| [US-020](stories/US-020.md) | Bound committed and staged capture time | US-012, US-013, US-019 | `landed` | Implementer (Codex), Lead review |
| [US-021](stories/US-021.md) | Capture each pack once per comparison | US-008, US-020 | `landed` | Lead (Claude), independent agent review |
| [US-022](stories/US-022.md) | Page the changed file list | US-017, US-018, US-019 | `landed` | Implementer (Claude Sonnet), Lead review |
| [US-023](stories/US-023.md) | Capture only changed content | US-021, US-022 | `landed` | Implementer (Claude Opus), Lead review |
| [US-024](stories/US-024.md) | Keep large, binary and lockfile content closed until requested | US-022, US-023 | `landed` | Implementer (Claude Opus), Lead review |
| [US-025](stories/US-025.md) | Resolve merge bases without reading the full history | US-021 | `landed` | Implementer (Claude Sonnet), Lead review |
| [US-026](stories/US-026.md) | Verify and tighten filesystem containment | US-023, US-024, US-025 | `landed` | Implementer (Claude Opus), Lead review |
| [US-027](stories/US-027.md) | Read only the needed parts of large packs | US-021, US-023, US-026 | `landed` | Implementer (Claude Opus), Lead review |
| [US-028](stories/US-028.md) | Accept object files shared between local clones | US-026, US-027 | `landed` | Implementer (Claude Sonnet), Lead review |
| [US-029](stories/US-029.md) | Show long diffs in pages | US-022, US-024 | `landed` | Implementer (Claude Opus), Lead review |
| [US-030](stories/US-030.md) | Close browser network paths from the viewer | US-029 | `landed` | Implementer (Claude Opus), Lead review |
| [US-031](stories/US-031.md) | Open a real repository in the viewer | US-030 | `landed` | Implementer (Claude Opus), Lead review |
| [US-032](stories/US-032.md) | Show deleted lines before added lines | US-029 | `landed` | Implementer (Claude Sonnet), Lead review |
| [US-033](stories/US-033.md) | Refresh a comparison in the viewer | US-031 | `landed` | Implementer (Claude Opus), Lead review |
| [US-034](stories/US-034.md) | Show working copy changes | US-031 | `landed` | Implementer (Claude Opus), Lead review |
| [US-035](stories/US-035.md) | Accept files marked with `git add -N` | US-034 | `landed` | Implementer (Claude Sonnet), Lead review |
| [US-036](stories/US-036.md) | Show a part of very long lines | US-029, US-035 | `landed` | Implementer (Claude Opus), Lead review |
| [US-037](stories/US-037.md) | Highlight what changed inside a line | US-036 | `landed` | Implementer (Claude Sonnet), Lead review |
| [US-038](stories/US-038.md) | Show edits side by side | US-037 | `landed` | Implementer (Claude Sonnet), Lead review |
| [US-039](stories/US-039.md) | List the functions that changed | US-038 | `landed` | Implementer (Claude Opus), Lead review |
| [US-040](stories/US-040.md) | Keep added and removed code on its own side | US-039 | `landed` | Lead, independent review (Claude Sonnet) |
| [US-041](stories/US-041.md) | Show unchanged lines on request | US-040 | `landed` | Claude Opus 5.6 sub-agent, Lead review |
| [US-042](stories/US-042.md) | Show and copy code as it is, and keep the view at hand | US-041 | `landed` | Claude Sonnet sub-agent, Lead review |
| [US-043](stories/US-043.md) | Give the space of the headers to the code | US-042 | `landed` | Claude Sonnet sub-agent, Lead review |
| [US-044](stories/US-044.md) | Show the changed files as a slim tree | US-043 | `landed` | Claude Sonnet sub-agent, Lead review |
| [US-045](stories/US-045.md) | Show international names as written | US-044 | `landed` | Claude Sonnet sub-agent, Lead review |
| [US-046](stories/US-046.md) | Compare by short commit ID and HEAD~1 | US-045 | `landed` | Claude Opus sub-agent, Lead review |
| [US-047](stories/US-047.md) | Keep an edited line next to its new version | US-045 | `landed` | Claude Sonnet sub-agent, Lead review |
| [US-048](stories/US-048.md) | Name the function in the row of hidden lines | US-047 | `landed` | Claude Sonnet sub-agent, Lead review |
| [US-049](stories/US-049.md) | Name short and rewritten functions | US-047, US-048 | `landed` | Claude Sonnet sub-agent, Lead review |
| [US-050](stories/US-050.md) | Show a file as one card | US-048, US-049 | `landed` | Claude Sonnet sub-agent, Lead review |
| [US-051](stories/US-051.md) | Let the host follow several files | US-041 | `landed` | Claude Opus sub-agent, Lead review |
| [US-052](stories/US-052.md) | Show all files in one panel | US-050, US-051 | `landed` | Claude Opus sub-agent, Lead review |
| [US-053](stories/US-053.md) | Make the rows of hidden lines small, without labels | US-048, US-052 | `landed` | Claude Opus sub-agent, Lead review |
| [US-054](stories/US-054.md) | Match a line with the lines it was split into | US-037, US-047 | `landed` | Claude Opus sub-agent, Lead review |
| [US-055](stories/US-055.md) | Name the inner function that changed | US-053, US-054 | `landed` | Claude Sonnet sub-agent, Lead review |
| [US-056](stories/US-056.md) | Try sharing a comparison through a tunnel | Approval of the maintainer | `landed` (investigation, code not merged) | Claude Sonnet agent, Claude (Lead) |
| [US-057](stories/US-057.md) | Share a comparison on the local network | US-056, a decision to reactivate it | `parked` | Not assigned |
| [US-058](stories/US-058.md) | Use a current version of Rust | Approval of the maintainer | `landed` | Claude Sonnet agent, Lead review |
| [US-059](stories/US-059.md) | Use the current Gitoxide | US-058 | `landed` | Claude Sonnet agent, Lead review |
| [US-060](stories/US-060.md) | Share a real comparison through a tunnel | US-056, decisions of the maintainer | `landed` | Claude Sonnet agent, Lead review |
| [US-061](stories/US-061.md) | Confirm who opened the link | US-060, US-071 | `landed` | Claude Opus agent, Lead review |
| [US-062](stories/US-062.md) | Show what the page can see | None | `planned` | Not assigned |
| [US-063](stories/US-063.md) | Reduce the remaining browser risk | None | `planned` | Not assigned |
| [US-064](stories/US-064.md) | Have the protections reviewed by someone independent | A reviewer | `planned` | Not assigned |
| [US-065](stories/US-065.md) | Show a submodule that moved | Approval of a rule change | `planned` | Not assigned |
| [US-066](stories/US-066.md) | Close the differences from Git | None | `planned` | Not assigned |
| [US-067](stories/US-067.md) | Support more repositories, or say why not | None | `planned` | Not assigned |
| [US-068](stories/US-068.md) | Install and update Between | Decisions of the maintainer | `planned` | Not assigned |
| [US-069](stories/US-069.md) | Give the code the room on a phone | US-060 | `landed` | Claude Sonnet agent, Lead review |
| [US-070](stories/US-070.md) | Keep a shared session when the browser reloads | US-060 | `landed` | Claude Opus agent, Lead review |
| [US-071](stories/US-071.md) | Fix what the Lead's security review found | US-060, US-070 | `landed` | Claude Opus agent, Lead review |
| [US-072](stories/US-072.md) | The jump when scrolling up fast, and two rare movements in WebKit | None | `landed` | Lead, Claude Sonnet review |
| [US-073](stories/US-073.md) | Send feedback from a review | Decisions of the maintainer | `landed` | Claude Opus agent, Lead review |
| [US-074](stories/US-074.md) | Review from another device | US-073, decisions of the maintainer | `landed` | Claude Opus agent, Lead review |
| [US-075](stories/US-075.md) | Instructions for an agent that asks for a review | US-073, US-074 | `landed` | Lead |
| [US-076](stories/US-076.md) | Say in the report, not in the page, who could have written the feedback | US-073, US-074 | `landed` | Lead, Claude Sonnet review |

- **US-015:** Implementer, Codex sub-agent (GPT-6, `/root/us_015`). Branch `feat/m2-us-015-diff-engine`, dedicated worktree `between-us-015/Code diff tool`, base `3cefbb1`. Reviewed and fast-forwarded `2b0690e`. Preliminary Lead review requested direct large additions/deletions, trimmed matching edges, whole-script validation and combined symlink output budgeting. The Implementer covered these in the handback. The Lead independently passed all 162 Rust tests and four verification stages in the worktree and on integrated `main`. The locked normal/build dependency graph remained at 98 packages.

- **SPIKE-003:** Lead (Codex), direct investigation on `main` from `97262e0` at the maintainer’s request. The isolated fixture compared vanilla TypeScript, Preact and Lit. Type checking, repeat builds, all nine candidate/engine browser check groups, all 162 existing Rust tests and four Rust verification stages passed. The [ADR](adr/0016-frontend-framework-investigation.md) records the maintainer’s decision to use Preact with TypeScript and esbuild.

- **US-016:** Implementer, Codex sub-agent (GPT-6, `/root/us_016`). Branch `feat/m2-us-016-synthetic-viewer`, dedicated worktree `between-us-016/Code diff tool`, base `34571f0`. Reviewed and fast-forwarded `4d071b0`. The Lead independently passed the byte-exact frontend build check, seven frontend units, eleven host units, all 162 Rust tests and four Rust verification stages, and 27 ordinary application browser groups in the worktree and integrated `main`. Four visually inspected Chromium captures matched their immediate repeats and the integrated captures byte-for-byte. See [ADR 0017](adr/0017-synthetic-diff-viewer.md). Real-data acceptance and reproducible versioned visual baselines remain open.

- **US-017:** Implementer, Codex sub-agent (GPT-6, `/root/us_017`). Branch `feat/m2-us-017-diff-wire`, dedicated worktree `between-us-017/Code diff tool`, base `93bc994`. Reviewed and fast-forwarded `eb5d883`. Independent worktree and integrated `main` checks passed 167 Rust tests and four Rust verification stages, ten frontend and eleven host unit checks, exact asset rebuild and 27 ordinary application browser groups. Four visually inspected local captures matched between worktree and main, with the expected three changes versus US-016. No Cargo.lock change; macOS normal/build graph remained 98 packages. See [ADR 0018](adr/0018-computed-synthetic-diff-contract.md). Real-data acceptance, repository-session wire integration and versioned visual baselines remain open.

- **US-018:** Implementer, Codex sub-agent (GPT-6, `/root/us_018`). Branch `feat/m2-us-018-repository-diff-session`, dedicated worktree `between-us-018/Code diff tool`, base `17b7c17`. Reviewed and fast-forwarded `a8c8095`. The Lead independently passed the 177 Rust tests, four verification stages, ten frontend and eleven host unit checks, exact asset rebuild and 27 ordinary browser check groups on the worktree and integrated `main`. Four repeatable screenshots matched US-017 and both reviewed revisions without changes. Cargo.lock and npm locks are unchanged, with 98 macOS normal/build packages. See [ADR 0019](adr/0019-repository-session-diff-dispatch.md). Repository-backed transport and real-data acceptance remain open.

- **US-019:** Implementer, Codex sub-agent (GPT-6, `/root/us_019`). Branch `feat/m2-us-019-repository-http`, dedicated worktree `between-us-019/Code diff tool`, base `96eaa0e`. Reviewed and fast-forwarded `7e999b1`. Lead verification passed all 187 Rust tests and four local stages in the worktree and on integrated `main`. The 98-package graph is unchanged. See [ADR 0020](adr/0020-repository-http-fixtures.md) for the test-only adapter and delivery limits.

- **US-020:** Implementer, Codex sub-agent (GPT-6, `/root/us_020`). Branch `feat/m2-us-020-capture-deadline`, dedicated worktree `between-us-020/Code diff tool`, base `fdd7803`. Reviewed and fast-forwarded `5a4f816`. The Lead passed 10 focused deadline tests and independently verified all 193 Rust tests and four local stages in the worktree and on integrated `main`. The 98-package graph is unchanged. See [ADR 0021](adr/0021-comparison-capture-deadline.md).

- **US-021:** Lead (Claude Opus 5.6), assigned directly by the maintainer. Branch `fix/m2-us-021-pack-reuse`, dedicated worktree `between-us-021/Code diff tool`, base `614d1e7`. Independently reviewed by a Claude Sonnet sub-agent at `8c89cfe`, with no blocking findings. The Lead addressed the allocation and test coverage findings in `6da5e73` and fast-forwarded. All 201 Rust tests and four local stages passed in the worktree and on integrated `main`. See [ADR 0008](adr/0008-packed-object-reader.md).

- **US-022:** Implementer, Claude Sonnet sub-agent. Branch `feat/m2-us-022-paged-file-list`, dedicated worktree `between-us-022/Code diff tool`, base `86732b0`. Reviewed and fast-forwarded `3bb67d9` with a Lead type correction, `924c837`. All 212 Rust tests, frontend and host unit tests, and the three-engine browser suite passed in the worktree and on integrated `main`. See [ADR 0023](adr/0023-paged-changed-file-list.md).

- **US-023:** Implementer, Claude Opus sub-agent. A stronger model was chosen because a mistake could hide a real change. Branch `feat/m2-us-023-changed-content`, dedicated worktree `between-us-023/Code diff tool`, base `7694953`. Reviewed and fast-forwarded `bd36f1d` with a Lead correction, `ae6499b`. All 218 Rust tests, frontend and host unit tests, and the three-engine browser suite passed. See [ADR 0024](adr/0024-changed-content-capture.md).

- **US-024:** Implementer, Claude Opus sub-agent. A stronger model was chosen because the story adds a new way to read working files. Branch `feat/m2-us-024-closed-content`, dedicated worktree `between-us-024/Code diff tool`, base `5ab8c49`. Reviewed and fast-forwarded `27af1df`. All 258 Rust tests, frontend and host unit tests, and the three-engine browser suite passed in the worktree and on integrated `main`. See [ADR 0025](adr/0025-closed-content.md).

- **US-025:** Implementer, Claude Sonnet sub-agent. The brief fixes the algorithm, and the previous one serves as an oracle. Branch `feat/m2-us-025-merge-base`, dedicated worktree `between-us-025/Code diff tool`, base `e36c76f`. Reviewed and fast-forwarded `d92f2dd`. All 265 Rust tests passed in the worktree and on integrated `main`. See [ADR 0026](adr/0026-bounded-merge-base-walk.md).

- **US-026:** Implementer, Claude Opus sub-agent. A stronger model was chosen because the story changes the filesystem boundary. Branch `fix/m2-us-026-containment`, dedicated worktree `between-us-026/Code diff tool`, base `ae4dd29`. Reviewed `6307114` and cherry-picked it as `b71a17d`. All 284 Rust tests and the macOS sandbox check passed in the worktree and on integrated `main`. See [ADR 0027](adr/0027-filesystem-containment-evidence.md).

- **US-027:** Implementer, Claude Opus sub-agent. A stronger model was chosen because the story replaces how object bytes are verified and rebuilt. Branch `feat/m2-us-027-large-packs`, dedicated worktree `between-us-027/Code diff tool`, base `b38a6d2`. Reviewed and fast-forwarded `fc07260`, followed by a Lead correction, `ee3d0b8`. All 302 Rust tests and the macOS sandbox check passed on integrated `main`. See [ADR 0028](adr/0028-positional-pack-reads.md).

- **US-028:** Implementer, Claude Sonnet sub-agent. The brief fixes which files may be shared and how they are verified. Branch `feat/m2-us-028-shared-objects`, dedicated worktree `between-us-028/Code diff tool`, base `ea2055b`. Reviewed and fast-forwarded `93bb3b0`. All 312 Rust tests and the macOS sandbox check passed in the worktree and on integrated `main`. See [ADR 0029](adr/0029-shared-object-files.md).

- **US-029:** Implementer, Claude Opus sub-agent. A stronger model was chosen because the story changes the diff algorithm and the message checks. Branch `feat/m2-us-029-long-diffs`, dedicated worktree `between-us-029/Code diff tool`, base `ea2055b`. It ran in parallel with US-028. Reviewed `6915768` and cherry-picked it as `35e4549`. All 327 Rust tests, frontend and host unit tests, and the three-engine browser suite passed on integrated `main`. See [ADR 0030](adr/0030-paged-text-diffs.md).

- **US-030:** Implementer, Claude Opus sub-agent. A stronger model was chosen because the story changes the browser security boundary. Branch `feat/m2-us-030-viewer-network`, dedicated worktree `between-us-030/Code diff tool`, base `4c20e61`. Reviewed and fast-forwarded `43146d7`, with a Lead test correction in `b0c1209`. All suites passed on integrated `main`. See [ADR 0031](adr/0031-browser-isolation-review.md).

- **US-031:** Implementer, Claude Opus sub-agent. A stronger model was chosen because the story connects repository data to the browser. Branch `feat/m2-us-031-open-repository`, dedicated worktree `between-us-031/Code diff tool`, base `f797f04`. Reviewed and fast-forwarded `fa82eaa`. All suites passed on integrated `main`. See [ADR 0032](adr/0032-open-repository.md).

- **US-032:** Implementer, Claude Sonnet sub-agent. Branch `fix/m2-us-032-line-order`, dedicated worktree `between-us-032/Code diff tool`, base `b7a7c4e`. Reviewed and fast-forwarded `fd8a81a`. All suites passed on integrated `main`.

- **US-033:** Implementer, Claude Opus sub-agent. A stronger model was chosen because the story adds a session capability and changes the message checks. Branch `feat/m2-us-033-refresh`, dedicated worktree `between-us-033/Code diff tool`, base `4dbb936`. The maintainer asked for it to run in parallel with US-034, with separate files. Reviewed `6e75637` and integrated it as `ca0f6d7`. All suites passed on integrated `main`.

- **US-034:** Implementer, Claude Opus sub-agent. A stronger model was chosen because the story reads a file outside the repository and decides which untracked files are shown. Branch `feat/m2-us-034-working-copy`, dedicated worktree `between-us-034/Code diff tool`, base `8ac51f2`, later rebased onto US-033. Reviewed `9d5c2a7` and integrated it as `b1d36fe`. The application suite failed once on integrated `main` without a known cause, then passed twice. All other suites passed.

- **US-035:** Implementer, Claude Sonnet sub-agent. The brief fixes how each case is shown. Branch `fix/m2-us-035-intent-to-add`, dedicated worktree `between-us-035/Code diff tool`, base `6de6e0b`. Reviewed and fast-forwarded `7690dec`. All suites passed on integrated `main`.

- **US-036:** Implementer, Claude Opus sub-agent. A stronger model was chosen because the story leaves out content on purpose and changes the message checks. Branch `feat/m2-us-036-shortened-lines`, dedicated worktree `between-us-036/Code diff tool`, base `9371605`. Reviewed `a6ba553` and integrated it as `9b71fa4`, after a Lead correction of the design. All suites passed on integrated `main`.

- **US-037:** Implementer, Claude Sonnet sub-agent. The brief fixes the rules, and only the viewer changes. Branch `feat/m2-us-037-inline-changes`, dedicated worktree `between-us-037/Code diff tool`, base `c07525a`. Returned once, because similarity counted tokens instead of their length. Reviewed and fast-forwarded `c8b1fd5`. All suites passed on integrated `main`.

- **US-038:** Implementer, Claude Sonnet sub-agent. The brief fixes the layout, and only the viewer changes. Branch `feat/m2-us-038-side-by-side`, dedicated worktree `between-us-038/Code diff tool`, base `efde96a`. Reviewed and fast-forwarded `731e91a`. All suites passed on integrated `main`.

- **US-039:** Implementer, Claude Opus sub-agent, because a subtle mistake in the scanner would give a function the wrong label. Branch `feat/m2-us-039-function-outline`, dedicated worktree `between-us-039/Code diff tool`, base `c2c5867`. Reviewed and fast-forwarded `d7100f2` with the Lead correction `7d2cec4`. All suites passed on integrated `main`.

- **US-040:** Lead (Claude Opus 5.6), a small correction after the maintainer used the view. Branch `fix/m2-us-040-own-side`, base `258e45a`. An independent Claude Sonnet sub-agent reviewed `3262407` and found no code defects. The Lead corrected the outdated text and one check it named in `f859885` and fast-forwarded. All suites passed on integrated `main`.

- **US-041:** Claude Opus 5.6 sub-agent, because a subtle mistake could give more authority than intended. Branch `feat/m2-us-041-context-read`, base `9c45158`, rebased on `0df632d` when the maintainer asked for longer waits. The Lead read the complete diff, removed three other guards, compared real files with Git, wrapped one comment in `e1a2cd5` and fast-forwarded. All suites passed on integrated `main`.

- **US-042:** Claude Sonnet sub-agent. Branch `fix/m2-us-042-code-as-is`, base `e8a794f`. The Lead read the complete diff, looked at the captures, removed two guards the implementer had not tried, compared copied text of real files with Git, and fast-forwarded without changes. All suites passed on integrated `main`.

- **US-043:** Claude Sonnet sub-agent. Branch `feat/m2-us-043-slim-headers`, base `1d966e0`. The Lead read the complete diff of the viewer, looked at the captures, tried it on real files, and fast-forwarded without changes. All suites passed on integrated `main`.

- **US-044:** Claude Sonnet sub-agent. Branch `feat/m2-us-044-file-tree`, base `5a9d97c`. The Lead read the complete diff of the viewer, looked at the captures, compared the tree with Git on real files, and asked for one missing test and a lower head in narrow windows. Then fast-forwarded. All suites passed on integrated `main`.

- **US-045:** Claude Sonnet sub-agent. Branch `feat/m2-us-045-international-names`, base `e21a7c3`. The Lead read the complete diff of the viewer, looked at the captures, compared generated names with a decoder of its own, and asked for three changes: unfinished Korean syllables, spaces, and copying the path. Then fast-forwarded. All suites passed on integrated `main`.

- **US-046:** Claude Opus sub-agent, because a subtle mistake would show a different commit than the one asked for. Branch `feat/m2-us-046-commit-names`, dedicated worktree `between-us-046/Code diff tool`, base `bcfefd3`, rebased on `902cced`. The Lead read the complete diff of the source, compared generated names with Git on three local repositories, removed one more guard, and fast-forwarded without changes. All suites passed on integrated `main`.

- **US-047:** Claude Sonnet sub-agent. Only the viewer changes, so it runs in parallel with US-046. Branch `feat/m2-us-047-edits-together`, dedicated worktree `between-us-047/Code diff tool`, base `902cced`, rebased on `839f654`. The Lead read the complete diff of the viewer, looked at the captures, compared the order on real history, and asked for one missing test. Then fast-forwarded. All suites passed on integrated `main`.

- **US-048:** Claude Sonnet sub-agent. Branch `feat/m2-us-048-named-separator`, dedicated worktree `between-us-048/Code diff tool`, base `92bda5c`. The Lead read the complete diff of the viewer, looked at the captures, checked the names and targets on real files, and fast-forwarded without changes. All suites passed on integrated `main`.

- **US-049:** Claude Sonnet sub-agent. The brief fixes both conditions, which the Lead measured before. Branch `feat/m2-us-049-short-functions`, dedicated worktree `between-us-049/Code diff tool`, base `86e9364`. The Lead read the complete diff of the sources, looked at the captures, repeated the measurement on real history, and fast-forwarded without changes. All suites passed on integrated `main`.

- **US-050:** Claude Sonnet sub-agent. Only the viewer changes, so it runs in parallel with US-051. Branch `feat/m2-us-050-file-card`, dedicated worktree `between-us-050/Code diff tool`, base `8075153`, rebased on `6f3e931`. The Lead read the complete diff of the viewer, looked at the captures, compared functions and copied text on real files, and fast-forwarded without changes. All suites passed on integrated `main`.

- **US-051:** Claude Opus sub-agent, because a subtle mistake would permit a request that does not follow from a checked reply. Only the host changes. Branch `feat/m2-us-051-host-files`, dedicated worktree `between-us-051/Code diff tool`, base `8075153`. The Lead read the complete diff and fast-forwarded without changes. All suites passed on integrated `main`.

- **US-052:** Claude Opus sub-agent, because the order of requests, the scroll position and the state of many files depend on each other. Branch `feat/m2-us-052-one-panel`, dedicated worktree `between-us-052/Code diff tool`, base `8201413`. The Lead read the viewer code, looked at captures, compared all text of real files with the earlier viewer, and measured movement while scrolling. That found a jump in WebKit, which the implementer fixed. One failure of the application suite is not explained, see the story.

- **US-053:** Claude Opus sub-agent, because one action can now make several requests. Branch `feat/m2-us-053-small-gaps`, dedicated worktree `between-us-053/Code diff tool`, base `c20cb35`. The Lead compared shown lines with Git in real files, looked at captures, and found a movement of one pixel in WebKit, which the implementer fixed. The Lead also updated Playwright, and another agent reviewed that. One rare failure of the application suite is not explained, see the story.

- **US-054:** Claude Opus sub-agent, because the work must stay bounded for hostile content. The Lead tried the rule on two repositories first. Branch `feat/m2-us-054-split-lines`, dedicated worktree `between-us-054/Code diff tool`. It ran beside US-053, and the Lead put it on top. The Lead compared the groups in the history of two repositories with the prototype.

- **US-055:** Claude Sonnet sub-agent. The Lead made a prototype of the scanner and the outline, which the implementer checked and completed. Branch `feat/m2-us-055-inner-functions`, dedicated worktree `between-us-055/Code diff tool`, base `c9c24d7`. The Lead read the change, compared its names again with the TypeScript parser, and ran all checks on `main`.
- **US-056:** Claude Sonnet agent, reviewed by the Lead, who alone opened the tunnels. Branch `spike/us-056-tunnel` at `3a2e50c`, local and not merged. Outcome in [ADR 0037](adr/0037-public-tunnel-trial.md).
- **US-058 and US-059:** Claude Sonnet agent, Lead review. Branch `chore/us-058-rust`, two commits, `b24cdff` and `46531e3`.
- **US-060:** Claude Sonnet agent, reviewed by the Lead, who alone opened the tunnels. Branch `feat/us-060-public`, `4d9e8e2` to `580e595`. The review with real tunnels found that a fixed wait for the name was wrong.
- **US-069:** Claude Sonnet agent, reviewed by the Lead. Branch `feat/us-069-phone`, `ea5f3f3` to `f06049e`. The maintainer tried it on a phone and reported that it works.
- **US-070:** Claude Opus agent, reviewed by the Lead. Branch `feat/us-070-device-key`, `4ad39e8` to `f47853d`. The maintainer tried it on a phone through a real tunnel and reported that it works.
- **US-071:** Claude Opus agent, reviewed by the Lead, who alone opened the tunnel and the system browser. Branch `fix/us-071-security-review`, `c757486` to `672f222`. The maintainer decided that a stranger is whoever sends no proof, and that one limit holds for everybody.
- **US-061:** Claude Opus agent, reviewed by the Lead. Branch `feat/us-061-confirm`, `6395ac3` to `ef96fd5`. The maintainer decided that it is a switch, and that the visitor types the code. The maintainer tried it and it worked. The fifth wrong code through a real tunnel is not checked.
- **US-072:** written by the Lead, reviewed by a Claude Sonnet agent. Branch `us-072-steady-scrolling`. The maintainer reported the jump. One failure of a random check, seen before its last correction, is not explained.
- **US-073:** Claude Opus agent, reviewed by the Lead. Branch `feat/us-073-review`, `fc43692` to `530fcc1`. The Lead checked the scope and each limit against the running program, and corrected two tests with a race. Not tried by the maintainer yet.
- **US-074:** Claude Opus agent, reviewed by the Lead. Branch `feat/us-074-remote-review`, `bdeda18` to `b09295a`. The maintainer decided to merge it before the check through a real tunnel, which was not possible then and passed on 2027-01-01. The maintainer tried it on a phone and it worked well.
- **US-075:** written by the Lead, documentation only. Checked against the running program. No agent has followed the instructions in real work yet.
- **US-076:** written by the Lead, reviewed by a Claude Sonnet agent. Branch `feat/us-076-untrusted-report`, `543ad8f` to `3b503fe`. The maintainer decided what the page and the report say, and that a local review needs no warning.

## Later milestones

Remaining M1 acceptance conditions, further M2 work, M3 through M4 and future investigations remain in the roadmap. Drill stories progressively when their milestone is active. Keep completed story briefs as reference files. As the work breakdown grows, condense completed milestones to a summary and links rather than loading all historical briefs for routine implementation.
