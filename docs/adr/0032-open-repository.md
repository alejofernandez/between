# 0032 — Open a repository from the command line

Status: implemented for committed and staged changes on macOS.

## Context

The maintainer accepted the remaining browser risk in [ADR 0031](0031-browser-isolation-review.md) for their own committed and staged changes on macOS. The repository session and its transport existed, but only for tests.

## Decision

- **Command.** `between [BASE [TARGET]]`, with `main`, `HEAD` and the current folder as defaults. [CLI requirements](../CLI_REQUIREMENTS.md) describe the options.
- **Scope of the acceptance is enforced.** `WORK` and every platform except macOS are refused before any repository access.
- **Order.** Authorize the folder, capture the comparison, then bind the listener and create the ticket. A failed or interrupted capture leaves nothing to redeem.
- **Linked worktrees need explicit grants.** Their pointer is untrusted. Between prints the location as one escaped shell word, with the option to add, and stops. It does not ask interactively.
- **Exact folder.** `--repo` is the top folder of a worktree. Between does not search parent folders.
- **Read scopes only.** The session gets `session:read` and `diff:read`. Without refresh in the viewer, `diff:refresh` is not granted.
- **RPC version stays 5.** The browser now accepts the random comparison IDs that the server already used. `text` names the folder and endpoints.

## Evidence

The Lead ran the real binary on three local repositories of the maintainer and one local clone with staged changes, 25 comparisons in total. Only counts were printed.

| Check | Result |
| --- | --- |
| File lists equal to `git diff` | 25 of 25 |
| Text files with the same added and deleted line counts | 1,348 of 1,348 |
| Files without a text diff (binary or similar) | 334 |
| Unavailable | 10, all generated scripts with a line above 4,096 bytes |
| Start / slowest file | up to 0.23 s / 0.10 s, debug build |
| Repository files changed, by mode, size and time | none |

[US-031](../stories/US-031.md) records the tests.

## Known limits

- Linked worktrees need two attempts to learn both locations.
- A missing revision is not named, and the hint always suggests another base.
- Branches that diverged by many thousands of commits can exceed the read limit.
- After new changes are staged, run the command again.
- `--open` was not tested with the default browser. Linux and Windows were not compiled or tested.
