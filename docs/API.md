# Browser and CLI API

This is the contract between the `between` process and the page it serves. It covers RPC version 11. A comparison of a repository and the synthetic `--demo` use the same protocol. A repository can be opened only on macOS, and only with its own committed, staged and working copy changes ([ADR 0031](adr/0031-browser-isolation-review.md)).

With [`--public`](#public-mode), the same routes are reached through a Cloudflare tunnel instead of `127.0.0.1`.

The API is internal. The only supported client is the viewer embedded in the same binary, so a version is replaced, not kept alongside older ones.

**This page is tested.** Each `request` below is sent to the demo backend, and the answer must equal the `reply` that follows it. The demo has no `unavailable` detail, so that example is compared with another synthetic file. The demo cannot refresh or show unchanged lines, so the `refresh_request` and `context_request` examples are sent to the backend of a synthetic repository, and the demo must deny them. The browser validator must accept every example. The limits block must equal the constants in the browser code, and those that the backend shares. See [Changing the API](#changing-the-api).

## Overview

```text
between process  <--- HTTP on 127.0.0.1 --->  host page  <--- MessagePort --->  viewer
owns the data                                 holds the token                   sandboxed iframe
and all authority                             checks every message              shows the diff
```

The viewer has no network access and never sees the token. It sends a request object to the host page. The host checks it, adds the token, sends the same object over HTTP, checks the reply, and passes the reply on. The checks in the browser are an additional layer: the backend authorizes every request itself.

## HTTP

The server listens on a random port of `127.0.0.1`, over HTTP/1.1, and closes each connection after one response.

| Method and path | Purpose |
| --- | --- |
| `GET /` | Host page |
| `GET /viewer` | Viewer page, loaded in the sandboxed iframe |
| `GET /host.js`, `/viewer.js`, `/style.css` | Embedded assets |
| `POST /api/session/redeem` | Exchange the launch ticket for a session token |
| `POST /api/rpc` | Every operation of the viewer |
| `POST /api/review` | [Send feedback](#feedback-of-a-review) once, only in a session with `--review` |

Every request must have the exact `Host` of the server and no query string. All `POST` routes also need:

- `Origin` equal to the server's own origin;
- `Content-Type: application/json`, without parameters;
- a JSON object of at most 16 KiB, or 64 KiB for `/api/review`, with exactly the documented fields. Unknown or missing fields are rejected.

`/api/rpc` and `/api/review` also need `Authorization: Bearer <token>`.

### Public mode

`--public` exists only in a build with the `tunnel` feature. It is optional until an independent review. Between then listens on no port. Requests arrive through a tunnel from Cloudflare over HTTP/2, and pass through the same checks as above, with these differences:

- The only authority is the name of the tunnel, `<label>.trycloudflare.com`, and the only origin is `https://` with that name. Loopback names are refused. Headers that the edge adds give no authority.
- The session never has `diff:refresh`, for any endpoints. It has `review:send` only with `--review`. Without it, `/api/review` always answers `403`.
- A page can [continue its session](#continuing-a-shared-session) after a reload. Two more routes, `POST /api/session/challenge` and `POST /api/session/continue`, exist only here. A local session answers `404` to them, and its policy does not list them.
- Every `POST` proves itself in its headers before its body is read, see below.
- The answer to a request for a static file never waits for a body. If a body is announced with `Content-Length`, or a part of it is already there, the answer is `400`. Otherwise the file is sent, and a body that comes later is not read. A loopback connection knows whether there is a body, and always refuses it.
- A request gets `503` before the session exists, after it stopped, or if there is no place for it.
- At most 64 headers and 16 KiB of them, else `431`. A request has 5 seconds, else `408`.
- Cloudflare ends the encrypted connection, so it can read and change everything, also the ticket and the token.

| Route | The only accepted `Authorization` | Valid |
| --- | --- | --- |
| `/api/session/redeem` | `Ticket <64 hex digits>` | The unused ticket |
| `/api/session/challenge`, `/api/session/continue` | `Key <130 hex digits>` | The public key that was registered with the ticket |
| `/api/rpc` | `Bearer <64 hex digits>` | The current token |
| `/api/review` | `Bearer <64 hex digits>` | The current token of a session with `review:send` |

There is one space, the digits are lowercase, and the header occurs once. Anything else gets `403` at once, without reading the body. This check changes nothing and renews nothing. The body has the same fields as without it, and is checked again when it is there, because the session can change in the meantime. A new device key is only in the body of the redemption. A local session needs no header for the redemption and ignores it.

At most 8 requests with the token can be open at once, to `/api/rpc` and `/api/review` together, and 8 others with the ticket or the key. A successful reply keeps its place until it was sent. A request without a proof, a refusal and a static file need no place. So a stranger cannot take one, but can still send a very large number of requests.

The static files (`/`, `/viewer`, `/host.js`, `/viewer.js`, `/style.css`) need no proof. One limit holds for all requests for them together: at most 60 files at once, and 5 more each second. A page has 5 files, so 12 visits can start at once and then one each second. Above it the answer is `429`, with `Retry-After` in seconds. Only a file that is sent counts. Between does not look at addresses. No other request uses this limit or is refused by it, and a local session has none.

The host page shows "Shared through Cloudflare" when its address is not `127.0.0.1`.

The order at the start is: capture the comparison, create the tunnel and connect (30 seconds for both), wait until both name servers of `trycloudflare.com` have the name and then 1 second more (at most 25 seconds; after that the link is shown with a line that it may need a minute), create the session and the ticket, write what is shared and the address of [the safety page](SAFETY.md) to standard error, then print or open `https://<name>/#ticket=<64 hex digits>`. With `--review`, standard error also says that whoever opens the link can send text to this command, and the link goes there too. With [`--confirm`](#a-code-before-the-token), standard error also has the code, before the link. Standard error later says once that the link was opened, and each time that the visitor continued the session after a reload. Between two of these lines are at least 10 seconds. What happens in the meantime becomes one line with a number. No reply tells any of this.

### Browser protections

Every response that Between builds has `Cache-Control: no-store`, `Referrer-Policy: no-referrer`, `X-Content-Type-Options: nosniff` and `X-DNS-Prefetch-Control: off`.

Both pages have a content security policy that denies everything except the exact addresses they use. It also makes the browser reject strings used as markup or script (`require-trusted-types-for 'script'`, `trusted-types 'none'`). The viewer's policy adds `sandbox allow-scripts`, so the viewer has an opaque origin even when it is opened directly.

A policy does not cover WebRTC, so the viewer script removes its constructors before anything else runs. These protections do not stop every request for a host name or connection. `npm --prefix tests/browser run isolation` lists what stays open.

### Errors

Errors carry no detail, so that they reveal nothing about the session or the repository. The body is always `{"error":"request rejected"}`, except for `431`, which the HTTP library answers itself.

| Status | Meaning |
| --- | --- |
| `400` | Malformed request, unknown operation, or a value outside its limits |
| `403` | Wrong host or origin, missing or invalid credentials, expired session, denied operation, another request still running, or a failure while computing the reply |
| `404`, `405` | Unknown path, or wrong method |
| `413`, `431` | Body or headers too large |
| `429` | With `--public` only: too many requests for the static files. `Retry-After` has the seconds to wait |
| `500` | Internal error while building a response |
| `503` | For `/api/review`: another request still runs. With `--public` only: no place for the request, no session yet, a session that stopped, or a valid request to [continue](#continuing-a-shared-session) while another request still runs |

The host treats any error as final. It ends the session in the page and asks for a new `between` invocation. [Feedback](#feedback-of-a-review) is different: after an error other than a `403` of Between, the text stays, and only the person can send it again. For other requests there are two exceptions, both only in a shared session. While the host continues a session, it asks again a few times, as described there. And after a `503` with exactly the body above, which means that nothing was done with the request, it sends the request again: a redemption after 1 second, at most 35 times in all, and an RPC after 250 ms, 500 ms and then each second, all within the 5 seconds that one RPC may take. A `503` with another body can come from Cloudflare and is final. A file that cannot be shown is not an error. It is a normal reply with an [`unavailable`](#unavailable) detail.

### Feedback of a review

Only a session of `--review` has the scope `review:send` ([ADR 0042](adr/0042-review-feedback.md)). The policy of the host page names `/api/review` only then. The scope is no operation of `/api/rpc`, and no message of the viewer reaches this route.

```json review
{
  "v": 11,
  "resource": "0123456789abcdef0123456789abcdef",
  "generation": 1,
  "comments": [
    {"fileId": "f1", "side": "new", "first": 41, "last": 43, "text": "Which code reads this?"}
  ],
  "general": null
}
```

All fields are required. `side` is `old` or `new`, and `first` and `last` are line numbers of that side of the captured file. `general` is a text or `null`. A request without comments and without a general text is valid. No text can be empty or have only white space. The request has no path, no code and no version: Between takes them from the captured comparison.

The answer to the first good request is `200` with `{"received":true}`. The session ends in the same step. Of two requests at the same time, only one can succeed.

The checks run in this order:

1. Host, method, origin, content type and form of the token, as for `/api/rpc`.
2. The token and the scope. Without both, the answer is `403`, and the body is not read.
3. The size: `413` above 64 KiB.
4. A free worker: `503` while a request to `/api/rpc` still runs. Nothing was done, and the host lets the person try again.
5. The fields, their limits and the lines: `400` for the whole request if anything is wrong. Nothing is shortened or left out.
6. Once more the token and the scope, together with the end of the session.

Refusals in steps 3 and 5 count. The fifth one ends the session, and its answer can be lost with the connection. The limits are listed [below](#limits): `reviewBytes`, `comments`, `commentBytes` and `commentLines`.

The host says that nothing was sent only after a `400`, `413` or `503` with exactly the body that Between sends, and that it was denied only after a `403` with it. Every other answer, and no answer, means that it is not known whether the feedback arrived. That includes `408`: the time of the request can end while Between still accepts the feedback. The host never sends it again by itself.

In a shared session, the host keeps comments that were not sent in the session storage of the tab ([ADR 0043](adr/0043-remote-review.md)). The entry has the comparison ID, the places, the texts, and whether a request to send them began. Reading it back has the same limits as this route. An entry of another comparison, or with anything wrong in it, is deleted.

Between prints the report after the answer was delivered or the connection is gone, at most 5 seconds later. With `--public`, access has ended by then, and the tunnel closes after that. See the [command](CLI_REQUIREMENTS.md#feedback-with---review).

## Session

1. `between` captures the comparison first. Later changes in the repository do not change it, unless the user asks for a [refresh](#diffrefresh). Only then does it listen, create the ticket, and print or open `http://127.0.0.1:<port>/#ticket=<64 hex digits>`. The ticket is in the fragment, so the browser does not send it with the page request. The host removes it from the address bar.
2. The host sends `{"ticket": "<64 hex digits>"}` to `/api/session/redeem` and receives `{"token": "<64 hex digits>"}`. A ticket works once.
3. The host keeps the token in memory only. A reload loses it, and only a [shared session](#continuing-a-shared-session) can continue.

| Default lifetime | Value |
| --- | --- |
| Unused ticket | 60 seconds, with `--public` or `--review` 10 minutes |
| Session without successful activity | 15 minutes, with `--review` no limit of its own |
| Session in total | 2 hours |

`--ticket-ttl`, `--idle-timeout` and `--session-ttl` change these. The process exits when any of them ends.

If the comparison cannot be captured, `between` prints one line on standard error and exits with a failure code, without a URL. An interruption during the capture does the same.

An `unavailable` detail, unchanged lines that were not sent, a failed refresh or a rejected request does not count as activity. A running request does not extend a lifetime either: when one ends during a refresh, the refresh stops and gets no reply.

### A code before the token

Only with `--public --confirm` ([ADR 0041](adr/0041-confirm-with-a-code.md)). The redemption then has one more optional field, `code`, with exactly 6 ASCII digits: `{"ticket": "<64 hex digits>", "key": "<130 hex digits>", "code": "<6 digits>"}`.

| Request | Answer | Attempts |
| --- | --- | --- |
| The right ticket and the right code | `200` with `{"token": "<64 hex digits>"}`. The ticket is used and the time of the session starts | |
| The right ticket without a code | `200` with `{"attemptsLeft": <1 to 5>}` | Uses none |
| The right ticket and a wrong code | `200` with `{"attemptsLeft": <0 to 4>}`. With 0 the session has ended | Uses one |
| The right ticket and a malformed code or key | `400` | Uses none |
| Anything without the right, unused ticket | `403`, as in every shared session | Uses none |

The attempts belong to the session, not to a page or a browser. The ticket, the code and the attempt are checked in one step. The key is registered only with the right code. Until then the ticket can be presented again, within its lifetime. A session without `--confirm`, and every local session, answers `400` to a request with the field `code`.

The host asks for the code when the reply has exactly the field `attemptsLeft`. It keeps the ticket in memory while it waits. It sends a typed code again only after the exact `503` of Between. While it waits, the state of the browser's history entry is the word `code`, so that the page can say after a reload that the link must be opened again.

### Continuing a shared session

Only with `--public` ([ADR 0039](adr/0039-device-key.md)). A reload loses the token, so the page proves with a signature that it is in the browser that opened the link.

1. Before it redeems the ticket, the host looks for a stored key. If there is no usable one, it creates an ECDSA key pair on P-256 whose private key cannot be exported, and stores it in IndexedDB. It sends the public key with the ticket: `{"ticket": "<64 hex digits>", "key": "<130 hex digits>"}`. The key is the uncompressed point, 65 bytes that start with `04`, in lowercase. The field can be left out, and then the session cannot continue. A malformed key, or a point that is not on the curve, gets `400`, and the ticket is not used. The key cannot be changed later.
2. A page without a ticket sends `{"key": "<130 hex digits>"}` to `/api/session/challenge` and receives `{"challenge": "<64 hex digits>"}`. A challenge works once, for 30 seconds, and only the latest one is valid.
3. The page sends `{"key": "<130 hex digits>", "signature": "<128 hex digits>"}` to `/api/session/continue` and receives `{"token": "<64 hex digits>"}`. The signature is ECDSA with SHA-256, as r and s with 32 bytes each. The earlier token stops working at once. The result of work that still runs with it is refused.

The signed text is UTF-8, with a line feed between the lines and none at the end:

```text
between continue-session v1
https://<label>.trycloudflare.com
<challenge, 64 hex digits>
```

The backend builds this text from its own origin, never from the request.

| Answer | When |
| --- | --- |
| `503` | The request is valid, but a request of the session still runs. Nothing changes, and the challenge can still be used |
| `403` | Everything else: another or a malformed key, a wrong or malformed signature, no challenge or an old one, no key in the session, or an ended session. A wrong signature with the right key uses up the challenge. A wrong key does not |

Both routes have the same checks as the redemption, and need the public key in the [`Authorization` header](#public-mode) too. Continuing changes no lifetime, scope or allowance, and does not count as activity.

The host asks again after `503`, once each second and at most 35 times. It asks up to 4 times after `403`, with random pauses below a second, because another page of the same browser can replace the challenge. When the challenge is denied to the end, it deletes the key and says that the session has ended. It also deletes the key when the viewer breaks a rule, when a reply is invalid or a request is denied. It keeps the key when the page is closed, when the connection fails, and when the viewer does not start in time. A denied signature alone does not delete the key.

When the used link is opened again, the host sends its ticket with the stored key. The used ticket proves nothing, so the answer is `403`. If the ticket is denied and the key was stored before, the host continues with step 2. If it had just created the key, it deletes it and says that the ticket is denied. In a tab where the page still works, the browser only changes the address. The host removes the ticket from it and goes on. A page that has ended loads again.

Only one page can use the session. When a second tab continues it, the next request of the first tab is denied. The first tab then leaves the key to the second one.

## RPC

A request has the protocol version `v`, an `id` chosen by the caller (a positive integer up to 2^53 - 1), the operation `op`, and the `resource` it applies to. A reply is `{v, id, result}` with the same `v` and `id`.

| Operation | Scope | `resource` | Other fields |
| --- | --- | --- | --- |
| [`session:read`](#sessionread) | `session:read` | `null` | None |
| [`diff:manifest`](#diffmanifest) | `diff:read` | Comparison ID | `generation`, `after` |
| [`diff:detail`](#diffdetail) | `diff:read` | Comparison ID | `generation`, `fileId`, `open`, `after` |
| [`context:read`](#contextread) | `context:read` | Comparison ID | `generation`, `fileId`, `open`, `start`, `count`, `edge` |
| [`diff:refresh`](#diffrefresh) | `diff:refresh` | Comparison ID | `generation` |

Each scope allows only its own operations. Every comparison of a repository has the scope `context:read`, and the demo does not. Only a comparison with staged or working copy changes has the scope `diff:refresh`. Two commits cannot change, and neither can the demo, so their sessions do not get `diff:refresh`. A session of `--review` never gets it, because the comments belong to what was captured. It has [`review:send`](#feedback-of-a-review) instead.

The backend works on one request at a time, and the viewer waits for each reply before sending the next request. The usual order is `session:read`, then `diff:manifest` until the list is complete, then `diff:detail` for each file shortly before the reader gets to it, with more pages of a long diff or unchanged lines when the user asks for them.

Shared values:

- **Comparison ID:** 32 random lowercase hexadecimal digits for a repository, `demo-a` or `demo-b` for synthetic data. A session can read only its own comparison.
- **`generation`:** identifies one captured state of the comparison, from 1 to 2,147,483,647. It starts at 1, and each successful [refresh](#diffrefresh) adds 1. A request for another generation is denied.
- **Raw bytes:** paths and symlink targets are not always valid text, so they are sent as lowercase hexadecimal bytes. `7372632f61` is `src/a`.

### session:read

Returns what this session may read.

```json request
{"v": 11, "id": 1, "op": "session:read", "resource": null}
```

```json reply
{
  "v": 11,
  "id": 1,
  "result": {"comparison": "demo-a", "generation": 1, "scopes": ["session:read", "diff:read"]}
}
```

In a session with `review:send`, and only there, `result` also has `"review": {"remaining": <seconds>}`: the whole seconds until the session ends, from 0 to 86,400. The page warns 10 minutes before that time.

### diff:manifest

Returns the changed files, one page at a time. `after` is the number of files already received, so the first request uses 0. A page holds as many files as fit in one reply.

```json request
{"v": 11, "id": 2, "op": "diff:manifest", "resource": "demo-a", "generation": 1, "after": 0}
```

```json reply
{
  "v": 11,
  "id": 2,
  "result": {
    "id": "demo-a",
    "text": "Synthetic comparison A: added greeting",
    "generation": 1,
    "listed": true,
    "total": 14,
    "after": 0,
    "files": [
      {"id": "f1", "change": "modified", "oldPath": "6173736574732f69636f6e2e62696e", "newPath": "6173736574732f69636f6e2e62696e", "oldMode": "100644", "newMode": "100644", "closed": null},
      {"id": "f2", "change": "type-changed", "oldPath": "636f6e666967", "newPath": "636f6e666967", "oldMode": "100644", "newMode": "120000", "closed": null},
      {"id": "f3", "change": "modified", "oldPath": "63757272656e74", "newPath": "63757272656e74", "oldMode": "120000", "newMode": "120000", "closed": null},
      {"id": "f4", "change": "modified", "oldPath": "646174612f617263686976652e637376", "newPath": "646174612f617263686976652e637376", "oldMode": "100644", "newMode": "100644", "closed": "large"},
      {"id": "f5", "change": "modified", "oldPath": "646174612f7265636f7264732e637376", "newPath": "646174612f7265636f7264732e637376", "oldMode": "100644", "newMode": "100644", "closed": "large"},
      {"id": "f6", "change": "renamed", "oldPath": "646f63732f696e74726f2e6d64", "newPath": "646f63732f6f766572766965772e6d64", "oldMode": "100644", "newMode": "100644", "closed": null},
      {"id": "f7", "change": "added", "oldPath": null, "newPath": "67656e6572617465642f6c617267652e747874", "oldMode": null, "newMode": "100644", "closed": null},
      {"id": "f8", "change": "modified", "oldPath": "7061636b6167652d6c6f636b2e6a736f6e", "newPath": "7061636b6167652d6c6f636b2e6a736f6e", "oldMode": "100644", "newMode": "100644", "closed": "lockfile"},
      {"id": "f9", "change": "mode-changed", "oldPath": "736372697074732f636865636b2e7368", "newPath": "736372697074732f636865636b2e7368", "oldMode": "100644", "newMode": "100755", "closed": null},
      {"id": "f10", "change": "added", "oldPath": null, "newPath": "7372632f3c623e6c69746572616c3c2f623e262271756f746573222dff2e7473", "oldMode": null, "newMode": "100644", "closed": null},
      {"id": "f11", "change": "added", "oldPath": null, "newPath": "7372632f656d7074792e7473", "oldMode": null, "newMode": "100644", "closed": null},
      {"id": "f12", "change": "modified", "oldPath": "7372632f6772656574696e672e7473", "newPath": "7372632f6772656574696e672e7473", "oldMode": "100644", "newMode": "100644", "closed": null},
      {"id": "f13", "change": "deleted", "oldPath": "7372632f6c65676163792e7473", "newPath": null, "oldMode": "100644", "newMode": null, "closed": null},
      {"id": "f14", "change": "modified", "oldPath": "76656e646f722f6578616d706c65", "newPath": "76656e646f722f6578616d706c65", "oldMode": "160000", "newMode": "160000", "closed": null}
    ]
  }
}
```

The list is complete when `after` plus the number of `files` equals `total`. Until then, request the next page with `after` set to the number of files received so far. A page is never empty unless `total` is 0. An `after` beyond the list is denied.

`text` describes the comparison in at most 512 bytes of UTF-8. For a repository it is `FOLDER: BASE → TARGET`, with ` (since they diverged)` at the end if the base is replaced by an older common ancestor, and `staged changes` in place of `INDEX` and `working copy` in place of `WORK`. A name with steps is followed by the first 7 digits of its commit, as in `HEAD~1 (1a2b3c4) → HEAD`, and a complete commit ID is shown as its first 12. A long name is cut and ends with `…`, and invalid UTF-8 becomes `�`. The names are untrusted and can contain control characters, so the viewer escapes them like line text.

When `listed` is `false`, there are too many changed files or path bytes to list. `total` is still correct, `files` is empty, and every `diff:detail` request is denied.

| File field | Meaning |
| --- | --- |
| `id` | `f1`, `f2` and so on: the position in the whole list. Valid only for this comparison and generation |
| `change` | `added`, `deleted`, `modified`, `renamed`, `mode-changed` or `type-changed` |
| `oldPath`, `newPath` | Raw bytes. `null` when the file does not exist on that side |
| `oldMode`, `newMode` | `100644` file, `100755` executable, `120000` symlink, `160000` submodule, or `null` |
| `closed` | Why the content is not loaded by default, or `null` |

| `closed` | Rule. The first match applies |
| --- | --- |
| `lockfile` | The name is on the built-in list of lockfiles |
| `large` | One side is above 512 KiB |
| `deferred` | The comparison already holds its maximum of 64 MiB of content |

### diff:detail

Returns one file of the list. `open` is `false` for an ordinary read. Set it to `true` only to load a closed file whose detail says `openable`. Any other use of `true` is denied.

`after` is the number of rows already received, so the first request uses 0. Only a [`text`](#text) detail can have more than one page. An `after` other than 0 is denied for every other kind.

`detail.kind` determines the other fields. In all of them, `old` or `new` is `null` when the file does not exist on that side.

#### text

```json request
{
  "v": 11,
  "id": 15,
  "op": "diff:detail",
  "resource": "demo-a",
  "generation": 1,
  "fileId": "f13",
  "open": false,
  "after": 0
}
```

```json reply
{
  "v": 11,
  "id": 15,
  "result": {
    "id": "demo-a",
    "generation": 1,
    "fileId": "f13",
    "detail": {
      "kind": "text",
      "total": 1,
      "after": 0,
      "outline": null,
      "rest": 0,
      "hunks": [
        {
          "oldStart": 1,
          "oldCount": 1,
          "newStart": 0,
          "newCount": 0,
          "continues": false,
          "rows": [
            {"kind": "deletion", "old": 1, "new": null, "text": "export const legacy = true;", "ending": "lf", "cut": null}
          ]
        }
      ]
    }
  }
}
```

| Hunk or row field | Meaning |
| --- | --- |
| `oldStart`, `newStart` | First line of the hunk, counted from 1. With a count of 0, the line before the hunk |
| `oldCount`, `newCount` | Lines the hunk covers on each side |
| `continues` | Whether the hunk started on an earlier page. Only the first hunk of a later page can continue |
| `kind` | `context`, `addition` or `deletion` |
| `old`, `new` | Line number on each side. `null` on the side where the row does not exist |
| `text` | The line as UTF-8, without its ending. It is untrusted and must never be used as HTML |
| `ending` | `lf`, `crlf`, or `none` for a last line without a line ending |
| `cut` | `null` for a complete line, or the bytes of a [shortened line](#shortened-lines) that are not shown `before` and `after` its `text` |

In each changed block (rows in a hunk with no `context` row between them), every `deletion` comes before every `addition`, also when the block continues on the next page.

A page holds the next consecutive rows of the diff: as many as fit in one reply, with at most 2,048 rows and 128 hunks.

| `text` field | Meaning |
| --- | --- |
| `total` | Rows in the whole diff, on all pages |
| `after` | The position from the request |
| `outline` | The [functions that changed](#changed-functions), or `null` |
| `rest` | Unchanged lines after the last hunk of the complete diff, the same on every page. The line numbers say how many lines are hidden elsewhere |
| `hunks` | The hunks of this page |

The diff is complete when `after` plus the number of rows on the page equals `total`. Until then, request the next page with `after` set to the number of rows received so far. An `after` at or above `total` is denied, except 0 for an empty diff. A page has at least one row unless `total` is 0, which is the case for an added or deleted empty file.

A page can end inside a hunk. Each hunk then describes only its own rows on this page, and `continues` is `true` for the first hunk of the next page. Join it to the last hunk of the previous page: add up the counts, and keep the start of the first piece that has lines on that side.

This is the last page of a file with 2,060 rows. The file is closed, so `open` is `true` on every page:

```json request
{
  "v": 11,
  "id": 18,
  "op": "diff:detail",
  "resource": "demo-a",
  "generation": 1,
  "fileId": "f5",
  "open": true,
  "after": 2048
}
```

```json reply
{
  "v": 11,
  "id": 18,
  "result": {
    "id": "demo-a",
    "generation": 1,
    "fileId": "f5",
    "detail": {
      "kind": "text",
      "total": 2060,
      "after": 2048,
      "outline": null,
      "rest": 2,
      "hunks": [
        {
          "oldStart": 5002,
          "oldCount": 3,
          "newStart": 7047,
          "newCount": 4,
          "continues": true,
          "rows": [
            {"kind": "addition", "old": null, "new": 7047, "text": "007046,synthetic record for the demo,0", "ending": "lf", "cut": null},
            {"kind": "context", "old": 5002, "new": 7048, "text": "007047,synthetic record for the demo,0", "ending": "lf", "cut": null},
            {"kind": "context", "old": 5003, "new": 7049, "text": "007048,synthetic record for the demo,0", "ending": "lf", "cut": null},
            {"kind": "context", "old": 5004, "new": 7050, "text": "007049,synthetic record for the demo,0", "ending": "lf", "cut": null}
          ]
        },
        {
          "oldStart": 13947,
          "oldCount": 7,
          "newStart": 15993,
          "newCount": 7,
          "continues": false,
          "rows": [
            {"kind": "context", "old": 13947, "new": 15993, "text": "015992,synthetic record for the demo,0", "ending": "lf", "cut": null},
            {"kind": "context", "old": 13948, "new": 15994, "text": "015993,synthetic record for the demo,0", "ending": "lf", "cut": null},
            {"kind": "context", "old": 13949, "new": 15995, "text": "015994,synthetic record for the demo,0", "ending": "lf", "cut": null},
            {"kind": "deletion", "old": 13950, "new": null, "text": "015995,synthetic record for the demo,10", "ending": "lf", "cut": null},
            {"kind": "addition", "old": null, "new": 15996, "text": "015995,synthetic record for the demo,11", "ending": "lf", "cut": null},
            {"kind": "context", "old": 13951, "new": 15997, "text": "015996,synthetic record for the demo,0", "ending": "lf", "cut": null},
            {"kind": "context", "old": 13952, "new": 15998, "text": "015997,synthetic record for the demo,0", "ending": "lf", "cut": null},
            {"kind": "context", "old": 13953, "new": 15999, "text": "015998,synthetic record for the demo,0", "ending": "lf", "cut": null}
          ]
        }
      ]
    }
  }
}
```

The backend keeps nothing between pages. It computes the diff again for each one, and reads and verifies a closed file again. Any page can therefore be [`unavailable`](#unavailable), for example because the working file changed. The pages received before it are then no longer valid.

The diff is always complete and correct, but not always the shortest. Above 2,000 changed lines, the search for the shortest diff continues in steps, so some unchanged lines can appear as deleted and added again.

##### Changed functions

`outline` lists the functions that the diff adds, removes or changes. The backend finds them in Rust, TypeScript and JavaScript files with a small scanner, and only says what is clear. The rows of the diff are the same with and without it.

```json request
{
  "v": 11,
  "id": 21,
  "op": "diff:detail",
  "resource": "demo-a",
  "generation": 1,
  "fileId": "f12",
  "open": false,
  "after": 0
}
```

```json reply
{
  "v": 11,
  "id": 21,
  "result": {
    "id": "demo-a",
    "generation": 1,
    "fileId": "f12",
    "detail": {
      "kind": "text",
      "total": 13,
      "after": 0,
      "outline": {
        "functions": [
          {"change": "changed", "name": "greet", "container": "", "old": {"start": 1, "end": 4}, "new": {"start": 1, "end": 5}, "deletions": 1, "additions": 2}
        ],
        "other": {"deletions": 1, "additions": 1}
      },
      "rest": 0,
      "hunks": [
        {
          "oldStart": 1,
          "oldCount": 6,
          "newStart": 1,
          "newCount": 7,
          "continues": false,
          "rows": [
            {"kind": "context", "old": 1, "new": 1, "text": "export function greet(name: string) {", "ending": "lf", "cut": null},
            {"kind": "context", "old": 2, "new": 2, "text": "  const prefix = \"Hello\";", "ending": "lf", "cut": null},
            {"kind": "deletion", "old": 3, "new": null, "text": "  return prefix + name;", "ending": "crlf", "cut": null},
            {"kind": "addition", "old": null, "new": 3, "text": "  const message = `<em>literal markup</em> & \"quotes\"`;", "ending": "crlf", "cut": null},
            {"kind": "addition", "old": null, "new": 4, "text": "  return `${prefix}, ${name}!`;", "ending": "lf", "cut": null},
            {"kind": "context", "old": 4, "new": 5, "text": "}", "ending": "lf", "cut": null},
            {"kind": "context", "old": 5, "new": 6, "text": "", "ending": "lf", "cut": null},
            {"kind": "context", "old": 6, "new": 7, "text": "// Demonstration", "ending": "lf", "cut": null}
          ]
        },
        {
          "oldStart": 10,
          "oldCount": 4,
          "newStart": 11,
          "newCount": 4,
          "continues": false,
          "rows": [
            {"kind": "context", "old": 10, "new": 11, "text": "// Unchanged four", "ending": "lf", "cut": null},
            {"kind": "context", "old": 11, "new": 12, "text": "// Unchanged five", "ending": "lf", "cut": null},
            {"kind": "context", "old": 12, "new": 13, "text": "// Display example", "ending": "lf", "cut": null},
            {"kind": "deletion", "old": 13, "new": null, "text": "console.log(greet(\"world\"));", "ending": "none", "cut": null},
            {"kind": "addition", "old": null, "new": 14, "text": "console.log(greet(\"Between\"));", "ending": "none", "cut": null}
          ]
        }
      ]
    }
  }
}
```

| `outline` field | Meaning |
| --- | --- |
| `functions` | At least one function, in the order of the diff |
| `other` | The changed lines that belong to none of the functions, as `deletions` and `additions` |

| Function field | Meaning |
| --- | --- |
| `change` | `added`, `removed` or `changed` |
| `name` | The name in the source. It is untrusted, like the text of a line |
| `container` | The class, or the headers of the modules, implementations and traits around it. For an [inner function](#inner-functions), the container of the function around it, then that name. Empty if there is none. Also untrusted |
| `old`, `new` | The first and last line on each side, with the comments, attributes and decorators directly above. `null` where the function does not exist: `old` if it was added, `new` if it was removed |
| `deletions`, `additions` | Changed lines that belong to the function itself, not to a listed function inside it |

A function is identified by its container and name. It is `added` or `removed` if it exists on one side only and keeps no line, and `changed` if it exists on both sides, its text differs, and either it keeps at least one, or it keeps none on either side and no kept line of the diff stands between the two. The second case is a function that was rewritten where it stood. Only unchanged lines with a letter or digit count as kept, and not the comments above. In every other case it is not listed, for example if it was renamed or moved but kept lines, if its name appears twice on one side, if it shares a line with another function, or if the scanner cannot tell where it ends. Its changed lines are then in `other`.

##### Inner functions

In TypeScript and JavaScript, a function of more than 40 lines, with its comments and in the version that has more lines, has its inner functions named:

- `function` declarations, and `const`, `let` or `var` with one name whose value is an arrow function or a function expression, as statements directly in the body;
- methods, accessors and function properties of an object that a `return` statement directly in the body returns.

The same holds inside an inner function of more than 40 lines, up to 32 containers. An inner function of one line is not named, and neither are functions in callbacks, conditions, loops and arguments. An inner function that is not clear has no label, and its lines belong to the function around it. A function that is added or removed as a whole is not divided. A changed function is listed only if it has changed lines of its own.

For example, `{"name": "move", "container": "createPlace", "old": {"start": 76, "end": 109}, …}` is a function property of the object that `createPlace` returns.

Each changed line belongs to the innermost listed function around it, and counts once, so all counts together equal the changed lines of the whole diff, on all pages. Two ranges on one side are either apart, or one is strictly inside the other, without a shared first or last line. A range is only inside a `changed` function, and a function in both versions is inside the same function in both, or in none.

`outline` is `null` on every page after the first, for an added or deleted file, for other languages, and if the file cannot be read with certainty or in time. It is never shortened: above 200 functions, 256 bytes in one name or container, or 65,536 encoded bytes, it is also `null`. If only the list with inner functions is above one of these limits, the list without them takes its place.

##### Shortened lines

A line above 4,096 bytes, without its ending, is never sent completely. Its `text` is a part of at most 512 bytes, cut only between characters, and `cut` has the number of bytes missing on each side. There is no request for the rest.

In each changed block, the first `deletion` is paired with the first `addition`, the second with the second, and so on, also when they are on different pages. If a line in a pair is shortened, its part starts 32 bytes before the first byte that differs from the other line, or less near the beginning, moved back to the start of a character. If one line is the beginning of the other, they differ where the shorter one ends. Two shortened lines in a pair have the same `before`. Every other shortened line starts at its beginning, including a pair that differs only in `ending`.

Only the first difference is shown. The rest of the line can contain more.

```json request
{
  "v": 11,
  "id": 9,
  "op": "diff:detail",
  "resource": "demo-a",
  "generation": 1,
  "fileId": "f7",
  "open": false,
  "after": 0
}
```

```json reply
{
  "v": 11,
  "id": 9,
  "result": {
    "id": "demo-a",
    "generation": 1,
    "fileId": "f7",
    "detail": {
      "kind": "text",
      "total": 1,
      "after": 0,
      "outline": null,
      "rest": 0,
      "hunks": [
        {
          "oldStart": 0,
          "oldCount": 0,
          "newStart": 1,
          "newCount": 1,
          "continues": false,
          "rows": [
            {"kind": "addition", "old": null, "new": 1, "text": "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx", "ending": "none", "cut": {"before": 0, "after": 3585}}
          ]
        }
      ]
    }
  }
}
```

#### closed

The content was not loaded. `size` is in bytes, and `oid` is the Git object ID. `openable` is `false` when a side is above 4 MiB.

```json request
{
  "v": 11,
  "id": 10,
  "op": "diff:detail",
  "resource": "demo-a",
  "generation": 1,
  "fileId": "f8",
  "open": false,
  "after": 0
}
```

```json reply
{
  "v": 11,
  "id": 10,
  "result": {
    "id": "demo-a",
    "generation": 1,
    "fileId": "f8",
    "detail": {
      "kind": "closed",
      "reason": "lockfile",
      "old": {"size": 127, "oid": "1212121212121212121212121212121212121212"},
      "new": {"size": 127, "oid": "1515151515151515151515151515151515151515"},
      "openable": true
    }
  }
}
```

Loading it on request:

```json request
{
  "v": 11,
  "id": 17,
  "op": "diff:detail",
  "resource": "demo-a",
  "generation": 1,
  "fileId": "f8",
  "open": true,
  "after": 0
}
```

```json reply
{
  "v": 11,
  "id": 17,
  "result": {
    "id": "demo-a",
    "generation": 1,
    "fileId": "f8",
    "detail": {
      "kind": "text",
      "total": 8,
      "after": 0,
      "outline": null,
      "rest": 0,
      "hunks": [
        {
          "oldStart": 3,
          "oldCount": 7,
          "newStart": 3,
          "newCount": 7,
          "continues": false,
          "rows": [
            {"kind": "context", "old": 3, "new": 3, "text": "  \"lockfileVersion\": 3,", "ending": "lf", "cut": null},
            {"kind": "context", "old": 4, "new": 4, "text": "  \"packages\": {", "ending": "lf", "cut": null},
            {"kind": "context", "old": 5, "new": 5, "text": "    \"node_modules/example\": {", "ending": "lf", "cut": null},
            {"kind": "deletion", "old": 6, "new": null, "text": "      \"version\": \"1.0.0\"", "ending": "lf", "cut": null},
            {"kind": "addition", "old": null, "new": 6, "text": "      \"version\": \"1.0.1\"", "ending": "lf", "cut": null},
            {"kind": "context", "old": 7, "new": 7, "text": "    }", "ending": "lf", "cut": null},
            {"kind": "context", "old": 8, "new": 8, "text": "  }", "ending": "lf", "cut": null},
            {"kind": "context", "old": 9, "new": 9, "text": "}", "ending": "lf", "cut": null}
          ]
        }
      ]
    }
  }
}
```

#### binary

```json request
{
  "v": 11,
  "id": 3,
  "op": "diff:detail",
  "resource": "demo-a",
  "generation": 1,
  "fileId": "f1",
  "open": false,
  "after": 0
}
```

```json reply
{
  "v": 11,
  "id": 3,
  "result": {
    "id": "demo-a",
    "generation": 1,
    "fileId": "f1",
    "detail": {
      "kind": "binary",
      "old": {"size": 2, "oid": "0505050505050505050505050505050505050505"},
      "new": {"size": 2, "oid": "0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c"}
    }
  }
}
```

#### symlink

The raw bytes of each target. The link is never followed.

```json request
{
  "v": 11,
  "id": 5,
  "op": "diff:detail",
  "resource": "demo-a",
  "generation": 1,
  "fileId": "f3",
  "open": false,
  "after": 0
}
```

```json reply
{
  "v": 11,
  "id": 5,
  "result": {
    "id": "demo-a",
    "generation": 1,
    "fileId": "f3",
    "detail": {"kind": "symlink", "old": "6f6c64ff", "new": "6e6577fe"}
  }
}
```

#### gitlink

The recorded commit of a submodule.

```json request
{
  "v": 11,
  "id": 16,
  "op": "diff:detail",
  "resource": "demo-a",
  "generation": 1,
  "fileId": "f14",
  "open": false,
  "after": 0
}
```

```json reply
{
  "v": 11,
  "id": 16,
  "result": {
    "id": "demo-a",
    "generation": 1,
    "fileId": "f14",
    "detail": {
      "kind": "gitlink",
      "old": "0808080808080808080808080808080808080808",
      "new": "0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f"
    }
  }
}
```

#### metadata

The content is the same and only the name or mode changed, or the file changed type. The file list already has everything there is to show.

```json request
{
  "v": 11,
  "id": 8,
  "op": "diff:detail",
  "resource": "demo-a",
  "generation": 1,
  "fileId": "f6",
  "open": false,
  "after": 0
}
```

```json reply
{
  "v": 11,
  "id": 8,
  "result": {"id": "demo-a", "generation": 1, "fileId": "f6", "detail": {"kind": "metadata"}}
}
```

#### unavailable

The detail cannot be shown. The rest of the comparison stays usable. No file of the demo has this `detail`.

```json unavailable
{"kind": "unavailable", "reason": "limit"}
```

| `reason` | Meaning |
| --- | --- |
| `limit` | The detail exceeds a limit below, or took too long |
| `changed` | Only with `open`: the working file no longer matches the comparison, or cannot be opened safely |
| `unreadable` | Only with `open`: the Git object is missing or damaged |

### context:read

Returns unchanged lines that the detail of a text file leaves out, for example between two hunks. The request names a range of lines on the new side: `start` is the first one, and `count` is 1 to 500. `fileId` and `open` are those of the detail.

```json context_request
{
  "v": 11,
  "id": 21,
  "op": "context:read",
  "resource": "65656565656565656565656565656565",
  "generation": 1,
  "fileId": "f1",
  "open": false,
  "start": 101,
  "count": 2,
  "edge": "start"
}
```

```json context_reply
{
  "v": 11,
  "id": 21,
  "result": {
    "id": "65656565656565656565656565656565",
    "generation": 1,
    "fileId": "f1",
    "start": 101,
    "context": {
      "kind": "lines",
      "rows": [
        {"kind": "context", "old": 101, "new": 101, "text": "line 101", "ending": "lf", "cut": null},
        {"kind": "context", "old": 102, "new": 102, "text": "line 102", "ending": "lf", "cut": null}
      ]
    }
  }
}
```

The complete range must be hidden, and inside one gap: before the first hunk, between two hunks, or after the last one. Any other range is denied. It is never answered with a part of it. The same holds for a file without unchanged text, such as an added, deleted or binary one, and for a closed file without `open`. The lines come from the captured comparison, never from the current files.

The rows have the shape of the rows in a [text](#text) detail, and are the complete range. If they do not fit in one reply, they are fewer whole rows, at least one, from one end of the range. `edge` says which: `start` or `end`, the end that touches rows already shown. `start` in the reply repeats the request.

`context` can also be:

| `kind` | Meaning |
| --- | --- |
| `wait` | Too many lines were read. `seconds`, from 1 to 300, says when the next request can be sent |
| `unavailable` | The lines cannot be shown, for the same [reasons](#unavailable) as a detail |

```json context_request
{
  "v": 11,
  "id": 22,
  "op": "context:read",
  "resource": "65656565656565656565656565656565",
  "generation": 1,
  "fileId": "f1",
  "open": false,
  "start": 101,
  "count": 500,
  "edge": "end"
}
```

```json context_reply
{
  "v": 11,
  "id": 22,
  "result": {
    "id": "65656565656565656565656565656565",
    "generation": 1,
    "fileId": "f1",
    "start": 101,
    "context": {"kind": "wait", "seconds": 5}
  }
}
```

A session can read 2,000 lines at once, and earns 5 more each second, up to 2,000. A request costs its `count`, but at least 20. It is charged once it is authorized, before any work, also if the range is then denied or unavailable. A refused request costs nothing.

- The first refusal asks to wait until the allowance suffices, but at least 5 seconds. Each later refusal doubles this minimum, up to 300 seconds. The minimum halves for each 300 seconds without a refusal.
- During a wait, every `context:read` is refused, in every file and generation. A refresh changes nothing about it. The other operations are not affected.
- A request during a wait is early. It is refused again and never shortens the wait. The fifth early request in one session gets status 403 and ends the session.

The limit bounds work and reading in bulk. It does not protect lines that a viewer may read: see the [threat model](THREAT_MODEL.md).

### diff:refresh

Reads the staged changes, the working copy, or both again, for the same comparison. Everything chosen at the start stays: the folder, and the commit on the other side even if its branch has moved. The request says only which `generation` is shown now, and has no other parameter. Nothing refreshes a comparison unless this request is sent.

```json refresh_request
{"v": 11, "id": 19, "op": "diff:refresh", "resource": "65656565656565656565656565656565", "generation": 1}
```

```json refresh_reply
{"v": 11, "id": 19, "result": {"id": "65656565656565656565656565656565", "generation": 2, "outcome": "refreshed"}}
```

After `refreshed`, the generation is exactly the next one. The earlier list, its file IDs and its details are no longer valid, so start again with `diff:manifest`.

A refresh that fails for an ordinary reason is a normal reply with the same generation. The earlier comparison stays complete, and reading it can continue, also in the middle of a long diff:

```json refresh_request
{"v": 11, "id": 20, "op": "diff:refresh", "resource": "65656565656565656565656565656565", "generation": 2}
```

```json refresh_reply
{"v": 11, "id": 20, "result": {"id": "65656565656565656565656565656565", "generation": 2, "outcome": "unsupported"}}
```

| `outcome` | Meaning |
| --- | --- |
| `refreshed` | The comparison was replaced |
| `changed` | A file changed while it was read, or cannot be opened safely. This includes the personal ignore file |
| `limit` | A size, count or time limit |
| `unsupported` | A state that Between does not support, such as unresolved conflicts |
| `unreadable` | Missing or damaged data, such as a Git object or the index |

The reply never says more than this. A missing scope, another comparison or generation, a generation that has no next one, and a session that ended are errors, as for every other request.

A refresh can take 30 seconds. See [Limits](#limits).

## Limits

These are the values the browser checks, in the names used by `frontend/src/contract.ts`.

```json limits
{
  "files": 2000,
  "total": 65536,
  "pathBytes": 2097152,
  "hunks": 128,
  "rows": 2048,
  "detailRows": 262144,
  "functions": 200,
  "functionName": 256,
  "outlineBytes": 65536,
  "textBytes": 262144,
  "responseBytes": 262144,
  "contextLines": 500,
  "contextWait": 300,
  "reviewBytes": 65536,
  "comments": 100,
  "commentBytes": 4000,
  "commentLines": 200,
  "sessionSeconds": 86400,
  "line": 131072,
  "field": 4096,
  "cutText": 512,
  "largeBytes": 524288,
  "openBytes": 4194304,
  "path": 8192,
  "generation": 2147483647
}
```

- `files`, `pathBytes`: changed files, and hexadecimal path bytes, in a listed comparison. `total` bounds the count of an unlisted one.
- `hunks`, `rows`, `textBytes`: one page of a detail. `detailRows` is the most rows in all pages together, and `after` is always below it.
- `functions`, `functionName`, `outlineBytes`: the [functions that changed](#changed-functions) in one detail, the bytes of one name or container, and the encoded bytes of all together.
- `contextLines`, `contextWait`: unchanged lines in one request, and the most seconds to wait.
- `reviewBytes`, `comments`, `commentBytes`, `commentLines`: the body of a [review](#feedback-of-a-review), its comments on lines, the UTF-8 bytes of one text, and the lines of one comment. `sessionSeconds` is the longest session.
- `line`: the highest line number, and so the most lines on one side.
- `field`, `path`: bytes in one complete line or hexadecimal field, and in one hexadecimal path.
- `cutText`: bytes shown of a [shortened line](#shortened-lines). The complete line is above `field` and at most `openBytes`.
- `responseBytes`: one complete reply.
- `largeBytes`, `openBytes`: when a file is closed, and when it cannot be opened.

The backend stops computing a detail after 4.5 seconds. The host gives up after 5 seconds, and the viewer after 6. The backend also closes a connection after 5 seconds.

A refresh has longer limits, because it captures the comparison again. The backend stops the capture after 30 seconds and reports `limit`. Once it has accepted the request, it closes the connection after 35 seconds. The host gives up after 35 seconds, and the viewer after 36. Closing the page ends the wait at once.

## Host and viewer messages

The viewer runs in an iframe with `sandbox="allow-scripts"`, so its origin is opaque. The two pages set up a private channel once. These messages have their own version, 1.

| Step | Sender | Message |
| --- | --- | --- |
| 1 | Host | Loads `/viewer#<nonce>` with a new random UUID |
| 2 | Host | `{"v": 1, "kind": "probe", "nonce": "<nonce>"}` by `postMessage` |
| 3 | Viewer | Creates a `MessageChannel`, and answers `{"v": 1, "kind": "ready", "nonce": "<nonce>"}` with one port |
| 4 | Host | `{"v": 1, "kind": "connected"}` through that port |

From then on, the viewer sends RPC requests through the port and receives RPC replies. With `review:send`, there are two more messages, which need no reply and can come while a request runs:

| Sender | Message | Meaning |
| --- | --- | --- |
| Viewer | `{"v": 1, "kind": "choose", "fileId": "f1", "side": "new", "first": 41, "last": 43}` | The person chose these lines. At most 200 |
| Host | `{"v": 1, "kind": "comments", "places": [{"fileId": "f1", "side": "new", "first": 41, "last": 43}]}` | All places that have a comment now. At most 100 |

The host opens a panel for a choice, and ignores a valid choice while one is open. Every line of a choice must have been sent to the viewer before. The viewer never receives the text of a comment, and has no message to write, change or send one.

No other messages exist. Any unexpected message, extra port, invalid value or timeout ends the session in the page.

In addition to checking each message, both sides check the sequence:

- pages must follow each other, with the same `total`, `text` and `generation`, and without repeated paths;
- a detail can be requested only when the list is complete, and only for a listed file;
- the host keeps a position for each file: the `open` value and the pages received since its last first page. A first page starts a new position for its file. A later page can be requested only with the same `open` value, and only at the exact next position of that file. Positions of other files stay. The viewer keeps the same for each file that it loaded, with the rows, and checks a reply against the file of its request;
- a reply of any kind other than `text` removes the position of its file. `session:read`, a `diff:manifest` request and a successful refresh remove all positions;
- the pages of a detail must follow each other, with the same `total`. Line numbers must continue, `continues` must be correct, nothing can follow a line without a line ending on the same side, and every complete hunk must have a change;
- the functions of a detail must be in the order of its rows, and their ranges must be apart or inside each other as [inner functions](#inner-functions) describes. Each changed row counts for the innermost function around it. The rows received so far must fit the counts of each function and of `other`, and equal them when the detail is complete;
- a `closed` reply must match the reason in the list;
- unchanged lines need their scope, and can be requested only for a file with a position, with the same `open` value, and only for a complete range inside one gap of the pages received so far for that file. The lines after the last hunk need the last page. The reply must have exactly the requested lines with the right numbers on both sides, or fewer from the `edge`. The position stays. During a wait, the viewer sends no such request;
- a refresh needs its scope and the current generation. Only a `refreshed` reply with exactly the next generation replaces it, and discards the list and all positions. After any other outcome, the generation must be the same, and the list and all positions stay as they were.

## Changing the API

The Rust types are in `src/session/demo_rpc.rs` (requests) and `src/session/diff_wire.rs` (replies). The browser types and checks are in `frontend/src/contract.ts`. Update both and this page in the same change. Increase `v` when the shape or meaning of a message changes.

`cargo test api_document` and `npm --prefix frontend test` check this page. A failing example means that the page and the code disagree, so decide which one is right before editing either. The tests do not check the prose, or the table of HTTP errors.
