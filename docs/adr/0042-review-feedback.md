# ADR 0042: Feedback from a review

Status: accepted on 2026-12-30, for [US-073](../stories/US-073.md) and [US-074](../stories/US-074.md). Written before the code

## Context

Until now a page can only read. With `--review` a person writes comments in the page, and the command prints them, usually for a coding agent that changes code on the computer. This is the first way from the page to something that acts. The maintainer decided that it is feedback and never an approval, that one link is for one round, and that a scope and a size limit must exist before it goes through a tunnel.

## Decision

**A scope of its own, `review:send`.** Only `--review` grants it, before the ticket is issued. The session token stays a random value without content. The backend keeps the scopes of the session that the token belongs to, so the page cannot add one. Reading scopes do not include it, and it reads nothing. A review session never has `diff:refresh`, so the comments belong to one captured state.

**A route of its own, `POST /api/review`.** It is not an RPC operation, so nothing that the viewer asks for can reach it: the host builds this request itself. It has the checks of the RPC route: host, origin, token, place, and time. The scope is checked before the body is read. A session without it answers `403`, without waiting for the body. The body limit of 16 KiB for all other routes stays.

**Limits**, all checked by the backend, whatever the page does:

| What | Limit |
| --- | --- |
| Request body | 64 KiB |
| Comments on lines | 100 |
| One comment, also the general one | 4,000 bytes of UTF-8 |
| Lines in one range | 200 |
| Quoted code for one comment | 20 lines and 4,000 bytes, then a note says how many lines are left out |
| Successful requests | 1 for the session |
| Refused requests with the right token and scope | 5, then the session ends |

The page shows how much room is left, and never cuts a comment.

**The page sends positions, the server adds facts.** A comment has a file ID, a side, a first and a last line, and text. The server checks each against the captured comparison, and takes path, version and quoted lines from there. One wrong comment refuses the whole request.

**One successful request, checked in one step** with the state of the session. It ends the use of the token for everything else. The report is printed after the session took the feedback, so two requests can never print two reports. If the answer is lost, the page says that it does not know if the feedback arrived. It does not send again by itself.

**A report that text cannot forge.** Code is in a fence longer than any run of the same sign in it. A comment is a quotation, so each of its lines starts with `> `. Paths are in a code span, or escaped if they contain control characters or line breaks. Control characters except tab and line feed, and characters that change the direction of text, are written as visible escapes. So a line that starts with `#` is always from Between.

**The trusted host writes and shows comments.** The viewer says which lines were chosen. It is told which lines have a comment, for a mark, but not the text. A choice is ignored while the host shows its own panel. Sending needs a press on a second button of the host.

## Costs accepted

- Whoever has the session can write to the reader of the report. What the report says at its start ([US-076](../stories/US-076.md)) cannot stop an agent that follows a comment too far. The permissions of the agent are the protection.
- A compromised viewer can name other lines than the person pressed. The host shows path, numbers and code before the person writes.
- The host has a second panel of its own, and must read the code of the chosen lines from the replies that pass through it.

## Alternatives

- **An RPC operation.** The host would have to keep the viewer from using it, and the size limit of all operations would grow or depend on a field of the body.
- **Comments inside the diff, as on GitHub.** The viewer would then see the text, and could change or send it.
- **Markdown made in the page.** The server could then not know that path, version and code are true.
