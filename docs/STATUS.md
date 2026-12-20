# Project status

## Current state

- Git repository initialized locally on `main` with the initial documentation baseline.
- Product vision, security requirements, architecture, and M0 functional requirements are documented.
- Comparison semantics, capability policy, CLI defaults, session lifecycle, and agent workflow have been agreed. Remaining technical choices are marked as investigations or proposals.
- No application code, automated tests, or verified security properties exist yet.

## Active milestone

M0 — Secure local foundation. See [M0 requirements](M0_REQUIREMENTS.md) and [WORK_BREAKDOWN.md](WORK_BREAKDOWN.md).

## In progress

No story is assigned. No implementation handback is pending review.

## Next steps

1. Assign [SPIKE-001](stories/SPIKE-001.md) to investigate browser isolation and secure messaging in a worktree.
2. Review its evidence and record the architecture decision before drilling the implementation stories that depend on it.

## Open technical decisions

Browser automation tooling, secure message-channel bootstrap, route-specific CSP, timeout validation ranges, and the initial Rust transport choices are pending investigation. Git library and production frontend framework selection remain later investigations.

The Lead updates this checkpoint when a significant planning decision changes, a story lands, or a session closes. The repository and committed handbacks are the source of truth if status and Git state disagree.
