# ADR 0039: Continue a session after the browser reloads

Status: accepted on 2026-12-28, for [US-070](../stories/US-070.md). Written before the code

## Context

The session token exists only in the memory of the host page, so a reload of the page ends the use of the session. That was a rule. On a phone a reload is often not a choice: the browser can discard a tab in the background and load it again later. A shared link cannot be opened a second time.

The maintainer accepted on 2026-12-28 to relax the rule, for local and for shared sessions.

## Decision

**A second credential.** The session token stays in memory. A **resume key** of 32 random bytes can do one thing: be exchanged for a new token of the same session. It is not accepted for any other operation, and the token is not accepted for the exchange.

**Stored only while the page is hidden.** The host writes the key to `sessionStorage` when the page becomes hidden or leaves, and removes it when the page is visible. While a person reads, storage is empty. A crash of a visible page therefore still loses the session.

**One exchange.** `POST /api/session/resume` takes the key and answers with a new token and a new key. It has the same checks of host, origin, type and size as the exchange of a ticket.

**The old pair ends when the new token is first used.** Until then the old key works, so that a lost answer or a second quick reload does not lose the session. Each exchange replaces a new pair that was not used. If the page stored the new key before it used the new token, that key works too. At most two pairs exist at a time.

**Nothing is extended.** An exchange changes no deadline, scope, resource or allowance. The idle limit moves only with the next successful operation, as before. An ended session cannot be resumed.

**A running request delays the exchange.** Between works on one request at a time. A page that reloads during a request would find its first read refused, and the host treats that as final. For a valid key, the exchange therefore answers `503` while a request runs, and changes nothing. The host tries again for a limited time. An invalid key always gets `403`, so the answer tells a stranger nothing.

**A ticket wins.** A page that opens with a ticket removes a stored key and does not use it.

**A denied viewer stays denied.** When the host ends the page because the viewer broke a rule, it drops the key as well. A reload is not a way back.

**The page starts at the top.** Going back to the same place is not part of this decision.

## Costs accepted

- The browser may write session storage to disk, so a key can exist outside of memory until the session ends. Removing it from storage may not remove it from the disk.
- A closed tab that is opened again can show the comparison within the idle limit. The same is true for a visitor of a shared link.
- Whoever can read the storage of the tab or the browser profile while the page is hidden can take over the session. The original page then stops at its next request. This shows the takeover, but does not prevent it.

## Alternatives

| Option | Why not |
| --- | --- |
| The token itself in `sessionStorage` | The stored value reads code directly, and a copy works unnoticed until the session ends |
| A cookie | The browser sends it by itself, and cookies of `127.0.0.1` are shared by all ports |
| `localStorage` | Shared by all tabs, and it stays after the tab is closed |
| A key that stays stored while the page is visible | It would survive a crash, but would be exposed for the complete session |
