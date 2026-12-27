# ADR 0036: Reading unchanged lines

Status: accepted on 2026-12-26, for [US-041](../stories/US-041.md)

## Context

The viewer receives the changed lines of a file and three unchanged lines around them. To understand a change, a person often needs more of the file. In three local repositories, 83% to 94% of the lines of changed files are hidden today.

More content in the viewer means that more could leak if the browser protections failed, as described in [ADR 0031](0031-browser-isolation-review.md). The maintainer accepted this on 2026-12-26 for the uses already accepted there, and expects later features that browse more content. They asked for a new scope, a separate operation, a tight permission model and rate limits, so that each feature has its own authority.

## Decision

**A separate scope and operation.** `context:read` is a scope and an RPC operation. `diff:read` does not include it, and `context:read` gives nothing else. A session without the scope has a complete viewer without the buttons. Every command that opens a repository grants it, following the agreed default policy. The synthetic demo does not.

**Only hidden unchanged lines of a changed text file.** A request names the comparison, the generation, a file of the list, and a range of lines on the new side. The backend computes the diff of that captured file again and requires the complete range to lie between two hunks, before the first, or after the last. It never accepts a path, and it cannot answer for a file that did not change, an added or deleted file, or a line that the diff already shows. Any such request is denied. A closed file needs `open`, by the same rules as its detail.

**The captured content.** Lines come from the snapshot of the generation, never from the current disk, so they always fit the diff.

**A rate limit.** One allowance per session, counted in lines: 2,000 at the start and at most, and 5 more each second. That is far more than a person reads, and limits a complete session of two hours to about 38,000 lines. A request asks for 1 to 500 lines, and costs that number but at least 20. It is charged after authorization and before any work, also when the work fails. A request above the allowance gets an ordinary answer with the seconds to wait, and the session continues.

**Longer waits when the limit is reached repeatedly.** Reaching the limit often can mean that a script is collecting content, as the maintainer pointed out.

- The first refusal asks for the time that the allowance needs, but at least 5 seconds. Every later refusal doubles that minimum, up to 5 minutes. The minimum halves for each 5 minutes without a refusal.
- During a wait, every `context:read` is refused, even if the allowance would suffice.
- The viewer does not send requests during a wait. A request that arrives anyway is early. It counts as another refusal, and the fifth early request in one session ends the session. A few are tolerated, because the clocks of the browser and the backend can differ, for example after sleep.

Reading the diff itself is not affected by a wait.

## What this does not do

The rate limit and the longer waits bound work, the speed of reading in bulk, and the lines of one session. A script that stays below the refill rate never reaches the limit. It does not prevent a compromised viewer from slowly reading all changed files that it can request, and it is no protection against a leak through the browser. The boundary is the scope and the comparison.

`open` is chosen by the viewer, so it guards against accidental cost and not against a compromised viewer.

## Change of the host's position (US-051, 2026-12-27)

The host accepted a request only for the detail read last. It now accepts one for any file with checked pages since the last list, inside one gap of those pages and with the same `open`. The scope, the check in the backend and the rate limit for the whole session are unchanged. See [US-051](../stories/US-051.md).

## Alternatives

- **An option of `diff:detail`.** Less code, but `diff:read` would then silently mean more, and a session could not have one without the other.
- **All lines at once, hidden in the page.** No new operation, but every file would be exposed without a request.
- **A general operation to read files.** It serves later browsing, but gives authority that nothing needs yet. It should get its own scope.
