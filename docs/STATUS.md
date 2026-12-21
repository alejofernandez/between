# Project status

## Current state

- Git repository initialized locally on `main` with the initial documentation baseline.
- Product vision, security requirements, architecture, and M0 functional requirements are documented.
- Comparison semantics, capability policy, CLI defaults, session lifecycle, and agent workflow have been agreed. Remaining technical choices are marked as investigations or proposals.
- The Rust CLI, in-memory session core, local HTTP transport and synthetic browser viewer are integrated and locally tested. Git repository access and full M0 security acceptance remain pending.

## Active milestone

M0 — Secure local foundation. See [M0 requirements](M0_REQUIREMENTS.md) and [WORK_BREAKDOWN.md](WORK_BREAKDOWN.md).

## In progress

[SPIKE-001](stories/SPIKE-001.md) is complete as an investigation with limitations. Its fixture landed at `eb4f4c7`, and the saved evidence contains 141 observations across Chromium, Firefox, and WebKit. The Lead reviewed the recorded results and source. An independent browser rerun was blocked by automated approval review and was not repeated. [ADR 0003](adr/0003-browser-isolation-spike.md) records the findings and M0 recommendation.

[US-001](stories/US-001.md) landed at `2e99964` after independent Lead review. The dependency-free Rust package builds, all five CLI integration tests pass, and the local verification script passes all four stages from the worktree and integrated `main`.

[US-002](stories/US-002.md) landed at `caaa7f5` and `2c4c7ba` after Lead review. Fourteen core tests and five CLI tests pass. The Lead requested supplemental cross-invocation isolation coverage, which passed without a production code change, and independently verified the final worktree and integrated `main`.

[US-003](stories/US-003.md) landed at `4d3c51f` and `3222555`. Independent worktree and final `main` verification passed all 30 tests and four Rust check stages. An intermittent oversized-header test failure was reproduced and corrected in the test without changing production code. Actual system browser launch and other OS builds remain unverified.

[US-004](stories/US-004.md) landed at `04f6e8b` after independent Lead review. All 31 Rust tests, nine host protocol unit tests, and five application browser checks per engine passed on the worktree and integrated `main`. The tested engines were Chromium, Firefox, and WebKit. The actual browser navigation and transferable-port limitations remain open.

## Next steps

1. Drill [US-005](stories/US-005.md) against the integrated M0 evidence and remaining security acceptance gaps.
2. Verify the M0 release criteria and record unresolved limitations before starting M1.

## Open technical decisions

The dedicated `MessageChannel` candidate and route-specific CSP are implemented and covered by application smoke tests. Full browser boundary verification remains open. The M0 timeout ranges and Rust HTTP transport are documented in [ADR 0004](adr/0004-local-http-transport.md) and the CLI requirements. Git library and production frontend framework selection remain later investigations.

The Lead updates this checkpoint when a significant planning decision changes, a story lands, or a session closes. The repository and committed handbacks are the source of truth if status and Git state disagree.
