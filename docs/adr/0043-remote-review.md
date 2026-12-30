# ADR 0043: Feedback through the tunnel

Status: accepted on 2026-12-30, for [US-074](../stories/US-074.md). Written before the code

## Context

[ADR 0042](0042-review-feedback.md) made the scope `review:send`, its route, its limits and its report, for a page on the same computer. The maintainer wants the same on a phone, through `--public`. The scope and the limits were a condition for this, and were tested first.

A shared page differs in three ways. It is reloaded without a question when a phone needs memory. Its requests can fail between two computers, and something on the way can answer them. And whoever opened the link can now write, not only read.

## Decision

**`--review --public` gives one session the scopes of both**: reading, unchanged lines and `review:send`, and still no `diff:refresh`. `--public` alone never gives `review:send`. All limits of ADR 0042 stay, without a larger one for a phone.

**The route proves itself before its body**, as every route of a shared session (US-071): the header must have the current token, and the session must have the scope. It uses the places of the visitor. An earlier token fails, also after the session continued elsewhere.

**The answer is delivered before the tunnel ends.** The session takes the feedback, the reply is given time to leave, at most 5 seconds, and then the tunnel closes and the report is printed. A lost reply changes nothing about the report.

**Only an answer of Between says that nothing was sent.** The page accepts a status as a refusal only with the exact body that Between sends. Everything else, such as an error page of Cloudflare or a time limit, means "not known". The page never sends by itself again.

**Comments are kept in the session storage of the tab.** The entry has the version of its format, the comparison ID, the comments, the general text, the comment being written, and whether sending began. It has no code, path, ticket or token. The comparison ID is random for each session and gives no access.

- After a reload the host checks the entry like any untrusted input, with the limits of ADR 0042. A wrong entry, or one of another comparison, is deleted.
- `pagehide`, and an end that a reload can repair, keep the entry. Feedback that was received, a denial, and the end of the session delete it. Before that, the page shows the text for copying.
- If sending had begun and the session is then denied, the page says that it does not know whether the feedback arrived.
- Without a device key, or if the storage refuses to write, the comments stay in memory and the page warns before a reload. One module decides this, and changes to memory if a later write fails.

**The terminal says what is different.** Before the link: whoever opens it can also send text to this command. With `--review`, the link and all notices go to standard error, also with `--public`, and standard output has only the report.

## Costs accepted

- Whoever gets the link first can write to an agent, and so can Cloudflare (TR-07, TR-08).
- A browser may write session storage to disk, and restore it with a tab.
- Whoever loses the answer has to ask the person at the computer.

## Alternatives

- **Sign the feedback with the device key.** Cloudflare can change the page that signs, so it would not stop the one adversary that the token does not stop already.
- **Keep unsent comments in the backend.** Text would then reach the computer before the person pressed Send, and need a second route with its own limits.
- **Require `--confirm`.** It helps only if the code goes another way than the link. The person decides, and the documentation says when it helps.
