# Project status

## Current state

- Git repository initialized locally on `main` with the initial documentation baseline.
- Product vision, security requirements, architecture, and M0 functional requirements are documented.
- Comparison semantics, capability policy, CLI defaults, session lifecycle, and agent workflow have been agreed. Remaining technical choices are marked as investigations or proposals.
- The isolated browser investigation fixture, Rust CLI scaffold, and transport-independent in-memory session and authorization core are integrated. The executable supports help and version. No authenticated HTTP transport, browser viewer, repository access, or verified production security properties exist yet.

## Active milestone

M0 — Secure local foundation. See [M0 requirements](M0_REQUIREMENTS.md) and [WORK_BREAKDOWN.md](WORK_BREAKDOWN.md).

## In progress

[SPIKE-001](stories/SPIKE-001.md) is complete as an investigation with limitations. Its fixture landed at `eb4f4c7`, and the saved evidence contains 141 observations across Chromium, Firefox, and WebKit. The Lead reviewed the recorded results and source. An independent browser rerun was blocked by automated approval review and was not repeated. [ADR 0003](adr/0003-browser-isolation-spike.md) records the findings and M0 recommendation.

[US-001](stories/US-001.md) landed at `2e99964` after independent Lead review. The dependency-free Rust package builds, all five CLI integration tests pass, and the local verification script passes all four stages from the worktree and integrated `main`.

[US-002](stories/US-002.md) landed at `caaa7f5` and `2c4c7ba` after Lead review. Fourteen core tests and five CLI tests pass. The Lead requested supplemental cross-invocation isolation coverage, which passed without a production code change, and independently verified the final worktree and integrated `main`. No active work is assigned.

## Next steps

1. Assign [US-003](stories/US-003.md) for the standalone CLI and authenticated loopback transport. Its brief is drilled against the integrated session core.
2. Retain the browser investigation limitations in the M0 implementation and verification plan.

## Open technical decisions

Playwright was used for the browser investigation. The production secure channel configuration and route-specific CSP require application verification. Timeout validation ranges and the initial Rust transport choices remain open. Git library and production frontend framework selection remain later investigations.

The Lead updates this checkpoint when a significant planning decision changes, a story lands, or a session closes. The repository and committed handbacks are the source of truth if status and Git state disagree.
