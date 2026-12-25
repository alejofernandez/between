# 0032 — Open a repository from the command line

Status: implemented on macOS for committed and staged changes, and since [US-034](../stories/US-034.md) for the working copy.

## Context

The maintainer accepted the remaining browser risk in [ADR 0031](0031-browser-isolation-review.md) for their own committed and staged changes on macOS. The repository session and its transport existed, but only for tests.

## Decision

- **Command.** `between [BASE [TARGET]]`, with `main`, `HEAD` and the current folder as defaults. [CLI requirements](../CLI_REQUIREMENTS.md) describe the options.
- **Scope of the acceptance is enforced.** Every platform except macOS is refused before any repository access. `WORK` was refused too, until the maintainer accepted it in [ADR 0031](0031-browser-isolation-review.md).
- **Order.** Authorize the folder, capture the comparison, then bind the listener and create the ticket. A failed or interrupted capture leaves nothing to redeem.
- **Linked worktrees need explicit grants.** Their pointer is untrusted. Between prints the location as one escaped shell word, with the option to add, and stops. It does not ask interactively.
- **Exact folder.** `--repo` is the top folder of a worktree. Between does not search parent folders.
- **Scopes.** The session gets `session:read` and `diff:read`. Since [US-033](../stories/US-033.md), a comparison that can change also gets `diff:refresh`.
- **RPC version stayed 5.** Refresh later made it 6. The browser now accepts the random comparison IDs that the server already used. `text` names the folder and endpoints.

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
- `--open` was tested once with the default browser, Chrome on macOS, on 2026-12-26. The ticket was redeemed and the page made the same number of requests as in an automated browser. Other default browsers were not tested. Linux and Windows were not compiled or tested.
