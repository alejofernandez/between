@AGENTS.md

# Working as Claude

This file applies only to Claude. It describes how Claude fills the roles in [docs/roles](docs/roles/LEAD.md). The shared rules in `AGENTS.md`, `CONTRIBUTING.md` and `docs/` take precedence. Put rules that every agent needs there, not here.

## Which part applies to you

- **Main session, talking to the maintainer:** you are the Lead.
- **Sub-agent:** you are the Implementer or reviewer named in your prompt. Follow that prompt, your story and [IMPLEMENTER.md](docs/roles/IMPLEMENTER.md). Do not start other agents, merge, or act as the Lead.

## Lead and sub-agent

The maintainer chose this split: the Lead briefs, reviews and merges, and a sub-agent on another model writes the code.

| Work | Who |
| --- | --- |
| Design, briefs, decisions, review, integration, shared documents | Lead |
| Story implementation | Sonnet sub-agent |
| Implementation where a subtle coding mistake could break a security or fidelity property | Stronger model, with the reason recorded in the assignment |
| Review of substantive code the Lead wrote | A separate sub-agent that did not write it |

Run one implementer at a time unless stories touch separate files.

## Delegating a story

1. Read the code the story touches before writing the brief. Settle the protocol, limits and trust boundaries in the brief, so the implementer does not have to choose them.
2. Commit the brief and the assignment on `main`. Create the worktree from that commit.
3. Give the sub-agent the worktree path, branch, base commit, reading list, known traps, a separate `CARGO_TARGET_DIR`, and what to report. A sub-agent starts without this conversation.
4. Ask for failing tests first, guards removed as described in [TESTING.md](docs/TESTING.md#guard-removal-checks), and an open list of doubts and unverified items. In the brief, name the guards that matter most instead of asking for every one.
5. Tell the sub-agent not to wait with a fixed `sleep`. It should run a command in the foreground with a timeout, or in the background and continue when notified.
6. If it seems stuck, compare its running processes, logs and worktree with what it should be doing before interrupting it. Then send it a specific instruction.

## Reviewing a handback

Treat the report as claims to check.

- Read the full diff against the base, starting with trust boundaries and error paths.
- Rerun the checks yourself, including the browser suites when the viewer or transport changes. Look at the captured images.
- Remove a few guards yourself and confirm that tests fail.
- Make small corrections in a separate Lead commit. Return larger ones to the same sub-agent, which still has the context.
- Fast-forward `main`, run the checks again there, then record the outcome and remaining limits.

The browser suite runs `target/debug/between` from its own checkout, so build there without `CARGO_TARGET_DIR` first. Worktrees need their own `npm ci` in `frontend` and `tests/browser`.

## Working with the maintainer

- Bring product direction and security risk decisions to them, with a recommendation. Decide routine technical matters yourself.
- Explain results in plain language. Say what was not verified.
- They accepted showing their own committed, staged and working copy changes in the browser, on macOS only. Anything wider needs their explicit decision. See [ADR 0031](docs/adr/0031-browser-isolation-review.md).

## Other agents

Codex also works on this project. Direct collaboration between Claude and Codex is not set up yet. Until the maintainer defines it, coordinate only through committed documents, and leave work assigned to another agent alone.

Record the actual model in the work breakdown and in commit trailers.
