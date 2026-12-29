# ADR 0041: Confirm the visitor with a code

Status: accepted on 2026-12-29, for [US-061](../stories/US-061.md)

## Context

Whoever opens the link of a shared comparison first gets in. If the link reaches the wrong person, that person sees the comparison. The maintainer decided that a switch on the command line can ask for more: the terminal shows a code, and the visitor gets it another way than the link and types it in the page.

## Decision

**Only with `--public --confirm`.** `--confirm` without `--public` is an error. Without it, only one line on the terminal is new. The normal build does not contain the code that checks it.

**A random code of 6 digits.** It comes from the random source of the credentials. A random number that would make some codes more likely is skipped. If the source fails, the session does not start. The code is on standard error once, before the link, and nowhere else. Nobody can choose it.

**The ticket stays unused until the code is right.** The page redeems the ticket as before. If the session asks for a code, the answer to the right ticket is a success with one field, `attemptsLeft`. It holds nothing of the comparison. The page then sends the same request with the code. Only the right ticket with the right code gives a token, uses up the ticket and starts the time of the session.

**Five attempts for the session.** The ticket, the code and the attempt are one step under the lifecycle lock, and the code is compared in constant time. So parallel requests get no more attempts. A missing code uses none. A malformed one is a bad request and uses none. The fifth wrong code ends the session, with its own reason on the terminal. Its answer is `attemptsLeft` with 0, so that the page can say why it ended.

**A stranger learns nothing.** A request without the right ticket gets the same `403` as in every shared session, and uses no attempt. The static page is the same with and without a code. A session without `--confirm` refuses the field `code` as an unknown one.

**The code is never sent twice by itself.** The page repeats a request only after the exact `503` of Between, which means that nothing was done with it. If the answer to a typed code is lost, the page stops and says to reload. If the code was right, the device key ([ADR 0039](0039-device-key.md)) then continues the session.

**The field is in the trusted host page.** It is not in a form, and the policy of the page did not change. The field is emptied when the code is sent and when the page is left. The ticket is only in memory while the page waits.

**A reload before the code loses the ticket.** Between cannot tell a page without the ticket that the session waits, because a stranger would learn it too. So the page leaves the word `code` in the history entry of the browser while it waits. It is no secret and is removed with the right code. After a reload it only makes the page say that the link must be opened again.

**Tabs of the same browser share the device key.** If one tab types the code, another one that waited can continue with the key, as with the used link today. After the right code the page stores its key again, because another tab can have deleted it in the meantime.

## Costs accepted

- Somebody who can read both the link and the code gets in.
- Somebody with the link and without the code can use up the attempts and so end the session. They see nothing, and a new link is needed.
- A guess is right with a chance of 5 in 1,000,000 for each session.
- Cloudflare sees the ticket and the code, and can change the page ([ADR 0037](0037-public-tunnel-trial.md)).

## Alternatives

[US-061](../stories/US-061.md#options) compares a code that the visitor reads out, a password, a code by email, a passkey and an account.
