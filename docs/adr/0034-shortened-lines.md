# 0034 — Show a part of very long lines

Status: chosen by the maintainer on 2026-12-26. Implemented in [US-036](../stories/US-036.md).

Supersedes the line length limit in [ADR 0030](0030-paged-text-diffs.md).

## Context

One line above 4,096 bytes made the whole diff of a file unavailable, including its normal lines. In three local repositories, 3 of 756 tracked files have such lines. One is an HTML file with 31 of them among about 10,400 lines.

## Decision

- Lines up to 4,096 bytes are complete, as before. A longer line is shown as one part of at most 512 bytes.
- The part starts at the beginning of the line. For a changed line it lies around the first difference from the line it replaces, because two beginnings could look the same.
- A shortened line always says so, with the number of bytes that are not shown. The label is separate from the text of the line, so that repository content cannot imitate it, and is at the start, where it is visible without scrolling.
- The backend shortens. The rest of the line never reaches the browser.
- There is no way to load the complete line.

## Alternatives

- Send complete lines: nobody reads tens of thousands of characters, and one line can exceed a whole reply.
- Keep such files closed: simpler, but still hides their normal lines.
- Always show the start: simpler, but hides what changed.

## Limits

- Only the first difference of a line is shown. The label does not say whether the rest also changed.
- Lines are paired by position in a block of deleted and added lines. In a block with different numbers of lines, the pairs can be unrelated.
