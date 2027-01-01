# Security requirements

## How to read this document

These requirements are the target for the standalone release. They are not security guarantees until implemented and tested. **Must** means required for release. **Should** means expected unless an investigation records a justified alternative.

## Session establishment

- **SR-01** Between must bind exactly one dynamically selected loopback port in standalone mode. It must not bind a wildcard or non-loopback interface. **Exception:** with `--public`, only in a build with the `tunnel` feature, Between binds no port and receives requests through a tunnel that it opens to Cloudflare.
- **SR-02** Starting the CLI must create an opaque, cryptographically random, single-use ticket for that process instance.
- **SR-03** Ticket redemption must be atomic. If a valid, unused ticket is redeemed concurrently, at most one attempt may succeed.
- **SR-04** The ticket lifetime must be configurable through the CLI and default to 60 seconds, or 10 minutes with `--public`. M0 accepts 1 second to 10 minutes.
- **SR-05** Deliver the ticket only through the single-use launch URL and its redemption request. The CLI may deliberately print that URL once as its launch result, or open it in a browser with `--open`. With `--open`, the URL must not be an argument of a program, because other accounts of the computer can see arguments. Between must not otherwise log or persist the ticket, place it in a query string, or send it to the sandboxed UI. The trusted host must remove the fragment immediately after reading it.
- **SR-06** Successful redemption must replace the ticket with a separate cryptographically random opaque session token. Store credentials only in backend memory and trusted-host JavaScript memory. Transmit the session token only in the redemption response, the response that continues a session (SR-41), and authorization headers on host-to-backend requests. **Exception:** with `--public`, the browser may store the private device key of SR-41.
- **SR-07** The session token must not use cookies, local storage, session storage, URLs, or repository-controlled content.
- **SR-41** With `--public`, a page may continue its session after a reload by a signature of a device key ([ADR 0039](adr/0039-device-key.md)). The private key must not be exportable and must stay in the browser storage of the trusted host. The public key must be registered at the redemption of the ticket and must not change. Each signature must cover a fixed label, the origin expected by the backend, and a random challenge that is valid once and for a short time. The host must delete the key when the session is denied. The key must not be accepted for any other operation, and a local session must not accept one.
- **SR-42** Continuing must not extend a deadline, add a scope or resource, or reset an allowance, and must not count as activity. An ended session must not continue. The earlier token must stop working at once. The terminal must say that a session continued, without credentials.
- **SR-43** With `--public --confirm`, the ticket must be redeemed only together with a random code of 6 digits, each equally likely ([ADR 0041](adr/0041-confirm-with-a-code.md)). The ticket check, the comparison of the code in constant time and the count of the attempt must be one atomic step. The fifth wrong code must end the session. Without the right ticket, no answer may tell that a code exists, and no attempt may be used. The code must appear only once on standard error, in the field of the trusted host and in the redemption request. It must not be part of the link, a log, a title or an error, and the viewer must not receive it. A session without the option must not accept a code.
- **SR-08** Session maximum lifetime and idle timeout must be configurable through the CLI and enforced by the backend. Defaults are 2 hours and 15 minutes, respectively. M0 accepts 1 second to 24 hours for either setting. Only successful authenticated and authorized viewer operations reset the idle timer. Background heartbeats, rejected requests and unauthenticated traffic must not extend it.
- **SR-09** Process termination must revoke all tickets and sessions and close the listener. An unredeemed ticket or session expiration must terminate the process. Controlled shutdown must report the specific cause without exposing credentials. Refreshing the host page requires a new session, except as in SR-41.
- **SR-36** The HTTP server must validate the expected loopback host and port. Cross-origin requests, including DNS rebinding attempts, must not establish a session or access protected data. **Exception:** with `--public`, the only expected host is the name of the tunnel and the only origin is `https://` with that name. No loopback host is accepted.

## Authorization

- **SR-10** Every protected backend operation must authenticate the session and pass through one authorization point before reading a resource.
- **SR-11** A session's operation scopes and resource constraints must be immutable. Additional access requires a newly authorized session.
- **SR-12** Resource constraints must identify the authorized repository or worktree and comparison, including the resolved comparison endpoints and mode when working with Git data. They must not be supplied again as trusted client parameters. Resource access must enforce those constraints even when invoked internally.
- **SR-13** Selecting a comparison authorizes the standard supported read capabilities only within its resource constraints. Optional capabilities must be disabled by default and granted explicitly before session creation.
- **SR-14** Invalid, unknown, out-of-state, or unauthorized operations must fail closed without returning protected data.

- **SR-44** Sending feedback must need the scope `review:send`, granted only by an explicit option of the command. It must be checked before the body of the request is read. It must work once for a session, in one atomic step, and must not give access to anything else ([ADR 0042](adr/0042-review-feedback.md)).
- **SR-45** The backend must limit the size of the request, the number and size of comments, the length of a range and of a quotation, and the number of refused requests, whatever the page does. A larger body limit must hold only for this route.
- **SR-46** Paths, versions and code in a report must come from the captured comparison. No text of a repository or a reviewer may look like a part of the report that Between wrote, or reach the terminal as a control sequence. The report of a public link must say that it comes from an untrusted source, and suggest `--confirm` if the link needed no code.
- **SR-47** Only the trusted host may show, keep and send comments. The viewer must not receive their text, and no message of the viewer may add, change or send one.
- **SR-48** With `--public`, comments that were not sent may be kept in the session storage of the trusted host, without code, paths or credentials ([ADR 0043](adr/0043-remote-review.md)). What is read back must be checked like untrusted input. The entry must be deleted after sending, a denial, and an end that the page sees.
- **SR-49** In a shared session, the token and the scope for feedback must be checked in the headers before the body is awaited. The page may say that nothing was sent only after an exact answer of Between, and must never send feedback again by itself.

## Browser isolation

- **SR-15** The trusted host must embed the viewer in an iframe with an opaque origin. The sandbox must allow only the capabilities required to run the bundled UI; `allow-same-origin` must not be used with `allow-scripts`.
- **SR-16** The viewer must never receive the ticket, session token, device key or a challenge and must not call protected backend endpoints directly.
- **SR-17** Host and viewer messages must use a versioned schema, strict validation, an operation allowlist, and explicit protocol states.
- **SR-18** A dedicated `MessageChannel` is the leading proposal for host-viewer communication. Its bootstrap, navigation behavior, revocation, and browser support must be tested before adoption.
- **SR-19** Failure of the selected channel's bootstrap or message validation must leave the viewer without authorized capabilities.

## Content Security Policy

- **SR-20** The viewer must use a deny-by-default CSP. At minimum, network connections, child frames, objects, forms, base URL changes, and unapproved executable content must be blocked.
- **SR-21** The viewer must not require CDNs, remote fonts, analytics, telemetry, dynamic module downloads, or direct requests to loopback APIs.
- **SR-22** Unapproved inline scripts, `unsafe-inline`, `unsafe-eval`, wildcard sources, and broad `data:` or `blob:` sources must be blocked. Build-approved inline script or style hashes may be evaluated for the self-contained bundle.
- **SR-23** Repository-controlled values must be inserted as text, not executable HTML, CSS, URLs, or script. Syntax highlighting must preserve this rule.
- **SR-24** Security headers and CSP must be route-specific and covered by automated tests.
- **SR-37** The browser isolation investigation must document and test navigation-based disclosure and other outgoing request mechanisms. If an exfiltration path cannot be prevented, record the limitation and its impact before release.

## Repository and filesystem access

- **SR-25** Reading a repository must not execute hooks, filters, external diff or merge tools, credential helpers, pagers, editors, shell commands, or binaries selected by Git configuration.
- **SR-26** Between must not access the external network implicitly. Features that fetch remotes, submodules, large-file content, includes, or dependencies are outside the initial scope. This also holds for includes in the user's own Git configuration ([ADR 0040](adr/0040-ignore-file-that-git-uses.md)). **Exception:** `--public` is an explicit choice to use the network. It connects to Cloudflare and serves the comparison through it, and asks Cloudflare's name servers if the name of the tunnel exists; its library can also start `scutil` and ask `1.1.1.1` for names. It is an optional build before an independent review, and no guarantee covers what Cloudflare does with the content.
- **SR-27** Worktree access must be explicitly authorized. Linked working directories, worktree-specific metadata, and shared Git metadata and objects must be separately validated and authorized as needed. Repository pointers may identify additional required grants, but their destinations must not be accessed until the caller grants them. Authorization of shared metadata must not grant access to sibling working directories.
- **SR-28** Display repository-content symlinks as target text without dereferencing them, including links whose destinations are within the worktree. Display submodule commit references without recursive inspection, initialization, or fetching.
- **SR-29** Validate filesystem paths and resource pointers before access. Containment must survive concurrent path replacement and symlink races. A display path or one-time canonicalization alone is insufficient.
- **SR-30** The repository reader must operate read-only. The initial release must not modify the working tree, index, refs, configuration, objects, or submodules.
- **SR-38** Reject external alternate object stores and configuration includes. A repository must not choose a file outside it, such as the personal ignore file. Ignore environment settings that redirect repository access outside the authorized scope. Report missing objects explicitly without automatic fetching.
- **SR-39** Working-copy comparisons must exclude ignored untracked files before reading their content for the comparison. Apply resource boundaries and limits to eligible untracked files. Determine ignore status using authorized inputs only, including bounded reads of repository-local ignore rule files needed for classification. Ignored rule files must not be included as captured file content. If ignore status cannot be established safely, report the limitation and do not read the file's contents. The initial local-input scope and limitations are recorded in [ADR 0012](adr/0012-working-copy-capture.md). The user's personal ignore file is found as Git finds it, within the limits of [ADR 0040](adr/0040-ignore-file-that-git-uses.md). If it cannot be known, stop, or say before the link that Git may ignore more. Never put a part of the user's Git configuration in a message.
- **SR-40** Index and working-copy comparisons must use a stable snapshot. Every refresh must authenticate and authorize the request, use the existing resolved revisions and resource constraints, and apply the same validation and resource limits as initial capture. Report capture failures explicitly. Diff and context reads must refer to the same snapshot.
  The internal owner checks an expected current generation for refresh and generation-scoped reads, retains pinned committed bytes, and preserves the previous snapshot on failure. The repository session dispatcher authenticates and authorizes these operations and rechecks session validity on completion. Transport and context integration remain required. See [ADR 0013](adr/0013-comparison-snapshot-lifecycle.md) and [ADR 0014](adr/0014-repository-session-authorization.md).

## Resilience and verification

- **SR-31** Limits must exist for input size, diff size, file count, path length, nesting, memory use, and processing time. Exact values require measurement. With `--public`, a request that proves nothing in its headers must be answered without waiting for its body, and must not take a place that another request needs. What such a request can get, the static files, must have a limit over time that does not affect requests with a proof.
- **SR-32** Long operations must be cancellable, and limit failures must not expose data outside the authorized scope.
  [US-020](stories/US-020.md) verifies a shared 30-second cooperative deadline across committed, staged and working-copy captures and refreshes after reader preparation. Individual bounded calls may finish after expiry. See [ADR 0021](adr/0021-comparison-capture-deadline.md).
  The internal diff engine applies counted work, trace and output limits and a cooperative deadline to individual manifest and file-detail computations. Transport response limits and rendering limits still require verification. See [ADR 0015](adr/0015-bounded-diff-engine.md).
- **SR-33** Security tests must cover the adversarial cases in `THREAT_MODEL.md` and map to requirement identifiers. Requirements must identify the threats they address and record verification evidence.
- **SR-34** Dependency and toolchain versions must be reviewable and reproducible. Security-sensitive dependency additions require explicit review.
- **SR-35** Documentation must distinguish verified properties, current proposals, known limitations, and exclusions.

## Synthetic viewer implementation evidence

[ADR 0017](adr/0017-synthetic-diff-viewer.md) and [US-016](stories/US-016.md) describe the bounded synthetic comparison contract, response size caps, text rendering and exact static stylesheet CSP allowance. [US-017](stories/US-017.md) and [ADR 0018](adr/0018-computed-synthetic-diff-contract.md) add actual computed manifest/detail reads, scope and generation checks, bounded serialization and operation lifecycle checks. The ordinary application browser and unit tests provide evidence for SR-10–SR-24 and SR-31–SR-34 in the tested synthetic configuration. [US-018](stories/US-018.md) and [ADR 0019](adr/0019-repository-session-diff-dispatch.md) add internal evidence for repository-backed authorization, generation-scoped selection, encoded response limits and lifecycle revalidation (SR-08, SR-10–SR-14, SR-31–SR-32, SR-40). The [US-019 fixture tests](stories/US-019.md) cover HTTP admission, response ownership and final session validation for SR-08–SR-14 and SR-31–SR-32. Full SR-37 assurance, real-data delivery, containment and rendering limits still require acceptance review. Browser JSON parsing and structured cloning can allocate before validation.

## Deferred requirements

Separate requirements and threat models are required before enabling:

- MCP App or other third-party host integration;
- an Internet-accessible or tunneled viewer, other than the optional `--public` build ([US-060](stories/US-060.md)), which still needs an independent review;
- repository mutation or code execution;
- persistent or recoverable browser sessions, other than the device key of SR-41;
- OS-level sandboxing; or
- AI or external-service processing of repository data.
