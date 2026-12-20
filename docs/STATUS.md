# Project status

## Current state

- Git repository initialized locally on `main` with the initial documentation baseline.
- Product vision, security requirements, architecture, and M0 functional requirements are documented.
- Comparison semantics, capability policy, CLI defaults, session lifecycle, and agent workflow have been agreed. Remaining technical choices are marked as investigations or proposals.
- The isolated browser investigation fixture is integrated. No production application code or verified production security properties exist yet.

## Active milestone

M0 — Secure local foundation. See [M0 requirements](M0_REQUIREMENTS.md) and [WORK_BREAKDOWN.md](WORK_BREAKDOWN.md).

## In progress

[SPIKE-001](stories/SPIKE-001.md) is complete as an investigation with limitations. Its fixture landed at `eb4f4c7`, and the saved evidence contains 141 observations across Chromium, Firefox, and WebKit. The Lead reviewed the recorded results and source. An independent browser rerun was blocked by automated approval review and was not repeated. [ADR 0003](adr/0003-browser-isolation-spike.md) records the findings and M0 recommendation. No story is currently assigned.

## Next steps

1. Review the browser investigation limitations and recommended M0 direction in ADR 0003.
2. Drill and assign [US-001](stories/US-001.md), the Rust project and local verification scaffold.
3. Retain the browser investigation limitations in the M0 implementation and verification plan.

## Open technical decisions

Playwright was used for the browser investigation. The production secure channel configuration and route-specific CSP require application verification. Timeout validation ranges and the initial Rust transport choices remain open. Git library and production frontend framework selection remain later investigations.

The Lead updates this checkpoint when a significant planning decision changes, a story lands, or a session closes. The repository and committed handbacks are the source of truth if status and Git state disagree.
