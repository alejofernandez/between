# ADR 0039: Continue a shared session with a device key

Status: accepted on 2026-12-29, for [US-070](../stories/US-070.md). Written before the code

## Context

The session token exists only in the memory of the host page, so a reload ends the use of the session. For a visitor of a shared comparison that is costly: the link works once, and a phone can reload a tab by itself. The maintainer first accepted a readable key in session storage, withdrew it before it was built, and accepted this design on 2026-12-29.

## Decision

**Only with `--public`.** A local session refuses a device key, and the normal build does not contain the code that checks signatures.

**A key pair of the browser.** Before it redeems the ticket, the host page creates an ECDSA key pair on the curve P-256. The private key cannot be exported and is stored in IndexedDB. The public key goes to the backend with the ticket and belongs to the session. It cannot be changed later. A page that cannot create or store a key redeems the ticket without one, and a reload then ends the session as before.

**A challenge.** After a reload the page sends the public key and receives 32 random bytes. A challenge works once, for 30 seconds, and only the latest one is valid. It is given only for the public key of the active session. The public key is not a secret and proves nothing. It only keeps a stranger from replacing the challenge.

**A signature.** The page signs a fixed label, its origin and the challenge, and sends the signature with its public key. Another key is refused and does not use up the challenge, so a stranger who knows only the address cannot spoil it. A wrong signature with the right key uses it up. The backend builds the same text from its own origin, never from the request, and answers a correct signature with a new token. The old token stops working at once. If the answer is lost, the page asks for another challenge.

**Nothing is extended.** Continuing changes no deadline, scope, resource or allowance, and does not count as activity. An ended session cannot continue.

**A running request.** While a request of the session runs, the backend answers `503` to a request that is otherwise valid, and changes nothing. The page tries again for a limited time. Every invalid request gets `403`.

**A denied viewer stays denied.** When the host ends the page because the viewer broke a rule, it deletes the key. The same happens when the challenge is denied to the end. A denied signature alone does not delete the key, because another page of the same browser can have replaced the challenge.

**The used link opened again.** A visitor can tap the link in a chat once more. So a page with a ticket first looks for a stored key, and redeems the ticket with it instead of creating another. If the ticket is denied and the key was stored before, the page continues with a challenge as if it had no ticket. If the key was just created, the page deletes it and says that the link is denied. An unusable stored key is replaced, so there is never more than one. One time limit of two seconds covers finding and creating the key.

**A proof before the body.** Added on 2026-12-29 for [US-071](../stories/US-071.md). A stranger could hold every place for requests with bodies that never arrive. So each `POST` of a shared session proves itself in its `Authorization` header before its body is read: `Ticket` with the unused ticket, `Key` with the registered public key, or `Bearer` with the current token. The public key is still no secret and gives no access. The header only decides whether Between waits for the body. It changes nothing, and every check above follows when the body is there. The key of a page that redeems is new, so it stays in the body, and the ticket proves that request.

**The terminal says it.** Each time a session continues, standard error has a line without any credential.

`ring` checks the signatures. It was already in the `tunnel` build through `rustls`, and becomes a direct dependency of that build.

## Costs accepted

- Since US-071, whoever knows the address can use up the limit of the static files, and so delay a reload. The key stays valid meanwhile.
- The private key is on the disk of the visitor. Whoever copies the browser profile may be able to use it until the session ends.
- Whoever uses the same browser can open the comparison again until then, also from a closed tab.
- A key can stay in the browser after the session. It is of no use then.

## Alternatives

[US-070](../stories/US-070.md#alternatives) compares a key in session storage, a cookie, a signature on every request, the IP address, a fingerprint and a code to type.
