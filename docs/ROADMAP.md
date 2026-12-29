# Roadmap

This roadmap orders learning and risk reduction. It is not a release schedule. A milestone is complete only when its required behavior and security tests pass.

## M0 — Secure local foundation

Build the smallest application that proves the local trust boundaries without reading a real repository.

- one Rust executable and one dynamic loopback port;
- opaque single-use ticket and memory-only opaque session token;
- configurable ticket, session, and idle lifetimes;
- immutable session scopes and resource constraints;
- trusted host plus opaque-origin sandboxed viewer;
- deny-by-default, route-specific CSP;
- authenticated backend RPC and a deny-by-default dispatcher;
- no implicit network access; and
- adversarial browser, authentication, and message tests.

See the [M0 requirements](M0_REQUIREMENTS.md) for the agreed functional behavior and acceptance criteria.

See [the work breakdown](WORK_BREAKDOWN.md) for active stories and implementation dependencies.

### Spike: browser isolation and message channel

Test the `MessageChannel` proposal, bootstrap race and replay cases, iframe navigation and replacement, CSP enforcement, revocation, and supported browsers. Record what the browser guarantees and what remains an application responsibility.

## M1 — Safe repository access

Add read-only access to an explicitly authorized repository, worktree, and comparison.

- complete the `git2` / `gix` / constrained Git CLI spike;
- select and record the repository adapter decision;
- verify merge-base and direct comparisons against diverging revisions;
- support committed revisions, staged index state, and working-tree comparisons including non-ignored untracked files;
- implement bounded comparison snapshots and authorized manual recapture for mutable endpoints;
- block hooks, filters, helpers, external tools, and network behavior;
- authorize linked worktree metadata explicitly;
- represent symlink targets and submodule commit references without dereferencing or recursing;
- validate path containment; and
- test malformed repositories and resource limits.

## First real comparisons

The maintainer agreed to target committed revisions and `INDEX` first on macOS. This includes the default merge-base comparison and direct staged comparisons. `WORK` followed, including untracked files that are not ignored. [ADR 0033](adr/0033-personal-ignore-file.md) describes the one ignore file outside the repository.

Committed, staged and working copy comparisons are available on macOS, with refresh ([ADR 0032](adr/0032-open-repository.md)). The browser protections landed. The remaining risk in [ADR 0031](adr/0031-browser-isolation-review.md) is accepted for the maintainer's own committed, staged and working copy changes on macOS. Any wider use of real data stays gated on the [M0](../tests/M0_ACCEPTANCE.md) and [M1](../tests/M1_ACCEPTANCE.md) acceptance conditions.

## M2 — Safe diff rendering

Render real changes while preserving the M0 and M1 boundaries.

The [M1 acceptance review](../tests/M1_ACCEPTANCE.md) accepts the internal backend for synthetic M2 development. Start diff computation and the frontend investigation with synthetic data. Review the unresolved repository and browser acceptance conditions before wiring real repository data into the rendering path.

- use the selected Preact frontend ([ADR 0016](adr/0016-frontend-framework-investigation.md));
- render all repository-controlled values as untrusted text;
- add bounded parsing, cancellation, and large-diff behavior;
- cover injection, misleading text, binary files, and pathological diffs; and
- verify the production bundle against CSP.

## M3 — Useful standalone viewer

Make the local viewer practical for daily inspection.

- file and hunk navigation;
- unified and split views where useful;
- expandable context (landed early in [US-041](stories/US-041.md) with [ADR 0036](adr/0036-context-read.md));
- manual comparison refresh for `INDEX` and `WORK`;
- safe syntax highlighting;
- clear display of authorized scope and session state; and
- usable errors for limits, unsupported data, and out-of-scope targets.

### Clarity of the diff

The maintainer wants the diff itself to be as clear as possible, after the important gaps are closed (2026-12-26). Candidates, in the proposed order:

1. highlight what changed inside a line (landed in [US-037](stories/US-037.md));
2. recognize a file that was renamed and edited, not only identical content;
3. mark moved lines; and
4. dim changes that are only whitespace.

An investigation on 2026-12-26 questions this order. It covered 428 commits of two local repositories, without lockfiles and generated files:

- 67 to 78% of the changed lines are in new files or are only added, 20 to 29% replace others, and 1 to 3% were moved. Only 5 files were renamed and edited, so item 2 would rarely help.
- In 64 to 76% of the replaced blocks, every deleted line has a similar added line, so before and after can be aligned.
- With the file list open in a window of 1280 pixels, each side of a side by side view has room for about 55 characters. 31 to 41% of the replaced code lines are longer.

The maintainer agreed to a side by side view for edits first, landed in [US-038](stories/US-038.md). An outline of the functions that were added, removed or changed landed in [US-039](stories/US-039.md) with [ADR 0035](adr/0035-recognize-functions.md). The maintainer's rule is not to infer when it is not clear, so moved functions are not labeled. Whether a change is a refactoring that keeps the behavior cannot be recognized, and Between must not claim it.

These are hints on top of the exact line diff. They never hide a change by default, because a guess about what is unimportant can be wrong.

## M4 — Daily use and validation

Use Between in real agent-assisted development and complex change reviews. Measure whether it improves understanding without creating a merge gate. Revisit limits, defaults, accessibility, performance, and the capability definitions from evidence.

## Before sharing with others

The maintainer wants to share Between with more people at some point (2026-12-26). Today it is accepted only for the maintainer's own repositories on macOS. Before that changes:

- ([US-063](stories/US-063.md)) reduce the remaining browser risk in [ADR 0031](adr/0031-browser-isolation-review.md) if possible, then decide on it again. Test two options after the first clarity work: a separate browser window with outside connections blocked, and a small macOS app without internet access;
- ([US-062](stories/US-062.md)) show in the viewer which folder is open, that access is read-only, and when the session ends;
- ([US-064](stories/US-064.md)) have the protections reviewed by someone independent;
- ([US-065](stories/US-065.md)) show a submodule that moved to another commit. The proposal is to read only that commit, inside folders that are already authorized. It relaxes a rule in AGENTS.md, so the maintainer has to approve it first;
- ([US-066](stories/US-066.md)) close the differences from Git listed in [US-034](stories/US-034.md#outcome), such as converted line endings;
- ([US-067](stories/US-067.md)) support more repository formats, or say clearly why one is refused; and
- ([US-068](stories/US-068.md)) decide on other platforms, and on how to install and update.

## Later investigations

These are separate projects, not extensions to enable casually:

- headless, structured access for automation;
- MCP tools and MCP App hosting;
- authenticated tunnel access for remote or mobile use, tried in [US-056](stories/US-056.md) and built as an option in [US-060](stories/US-060.md), with a code for the visitor in [US-061](stories/US-061.md);
- access from the local network, planned in [US-057](stories/US-057.md);
- feedback from a reviewer to a coding agent, planned in [US-073](stories/US-073.md) and, from another device, in [US-074](stories/US-074.md);
- OS-level sandboxing;
- merge conflict detection between branches;
- higher-level change-comprehension features.

MCP and tunnel work must start with separate threat-model extensions. Tunnel research must include TLS termination, provider access to source code, user identity, bearer-link leakage, rate limiting, Internet-facing request handling, and safe defaults. OS sandboxing remains desirable defense in depth, but is not promised for the first release.

## Decision records expected from spikes

Each spike must produce:

- a reproducible prototype or test fixture;
- measured results against stated criteria;
- adversarial and failure cases;
- known limitations and unsupported cases; and
- a short decision record explaining the selected option or why the decision remains open.
