# Architecture

## Status summary

| Area | Status | Current direction |
| --- | --- | --- |
| Language and license | Agreed | Rust, MIT |
| Distribution | Agreed | One local standalone executable |
| Listener | Agreed | One dynamic loopback port |
| Local HTTP transport | Implemented in M0 | Hyper HTTP/1, Tokio, bounded requests and strict typed JSON. See [ADR 0004](adr/0004-local-http-transport.md) |
| Credentials | Agreed | Opaque single-use ticket and opaque session token |
| Browser launch | Agreed | Single-use URL on standard output by default, automatic browser launch via `--open` |
| Session lifecycle | Agreed | Configurable ticket and session timeouts, memory-only credentials, terminate on session expiration |
| Authorization | Agreed | Immutable operation scopes and resource constraints |
| Comparison modes | Agreed | Merge-base for two Git revisions, direct for index or working-copy endpoints, explicit override |
| Comparison targets | Agreed | Committed revisions, index, and working tree |
| Mutable comparisons | Agreed, internal owner and dispatcher implemented | Stable snapshot with manual refresh and generation-scoped reads. Wire integration remains pending. See [ADR 0013](adr/0013-comparison-snapshot-lifecycle.md) and [ADR 0014](adr/0014-repository-session-authorization.md) |
| UI boundary | Agreed | Sandboxed opaque-origin iframe with strict CSP |
| Viewer integration | Agreed direction | Shared viewer and host-mediated communication protocol |
| Host-viewer channel | Implemented M0 candidate | Dedicated viewer-created `MessageChannel`; application smoke tests passed. Transferable authority and navigation limitations remain open |
| Git implementation | Selected, initial reader implemented | Gitoxide byte-oriented metadata, loose and packed SHA-1 object access, committed revision resolution, and committed, index and working-copy captures. See [ADR 0005](adr/0005-git-library-investigation.md), [ADR 0007](adr/0007-gitoxide-byte-oriented-reader.md), [ADR 0008](adr/0008-packed-object-reader.md), [ADR 0009](adr/0009-committed-revision-resolution.md), [ADR 0010](adr/0010-committed-tree-capture.md), [ADR 0011](adr/0011-staged-index-capture.md) and [ADR 0012](adr/0012-working-copy-capture.md) |
| Frontend | Selected, computed synthetic viewer implemented | Preact, TypeScript and esbuild. See [ADR 0016](adr/0016-frontend-framework-investigation.md), [ADR 0017](adr/0017-synthetic-diff-viewer.md) and [ADR 0018](adr/0018-computed-synthetic-diff-contract.md) |
| OS sandbox | Future | Deferred until after the initial release |
| Public tunnel | Optional build, not reviewed independently | `--public` with the Cargo feature `tunnel`: a Cloudflare quick tunnel with `libcfd` instead of the listener, with the same request checks and no refresh. A page can continue its session after a reload. With `--confirm`, the visitor must type a code before the ticket is used ([ADR 0041](adr/0041-confirm-with-a-code.md)). See the [threat model](THREAT_MODEL.md#sharing-a-real-comparison-through-a-tunnel) and [ADR 0037](adr/0037-public-tunnel-trial.md) |
| MCP access | Future | Separate threat model required |

The M0 session, transport and synthetic browser flow have automated tests. Full browser boundary and release security acceptance remain pending. See [STATUS.md](STATUS.md) for current evidence and limitations.

## Standalone design

```text
User
  |
  | starts CLI with an authorized comparison
  v
Between process (Rust)
  |-- session manager
  |-- authorization dispatcher
  |-- read-only repository adapter
  |-- static assets and authenticated RPC
  `-- one dynamic 127.0.0.1 listener
          |
          v
Trusted host page
  |-- redeems the ticket
  |-- keeps the session token in memory
  |-- authenticates backend requests
  `-- creates and controls the viewer iframe
          |
          | proposed MessageChannel with validated messages
          v
Sandboxed viewer
  |-- opaque origin
  |-- strict CSP; no direct network access
  `-- renders untrusted repository data as text
```

With `--public`, the listener is replaced by connections that Between opens to Cloudflare, and the browser of another person loads the pages from there. Cloudflare can then read and change the traffic.

The port is a transport boundary, not a security boundary. The sandbox, CSP, session authentication, message validation, and backend authorization must work together.

## Session flow

1. The CLI establishes the authorized resource scope. Any external Git metadata needed for a real comparison must be validated and authorized before use. M0 uses synthetic resources.
2. The backend creates an opaque, short-lived, single-use ticket.
3. The CLI delivers a URL whose fragment contains the ticket. By default it prints the URL as the launch result. With `--open`, it opens the URL in the default browser instead. The system program for this gets the URL on its standard input, because other accounts of the computer can see the arguments of a program.
4. The trusted host removes the fragment and redeems the ticket with a POST request.
5. The backend atomically consumes the ticket and returns a separate opaque session token.
6. The host keeps the token only in JavaScript memory and then starts the viewer.
7. The backend enforces session lifetime, idle timeout, scopes, and resource constraints on every operation.
8. When an unredeemed ticket or the active session expires, the backend revokes its authority, terminates the CLI process, and closes the listener. Controlled shutdown reports its specific cause without exposing credentials.

The agreed defaults are 60 seconds for the ticket, 2 hours for the absolute session lifetime, and 15 minutes for inactivity. `--public` and `--review` give the ticket 10 minutes, and a review has no limit for inactivity by default. All three are configurable. Refreshing the host page requires a new CLI invocation, except with `--public`.

A page that came through the tunnel stores a device key, a private key that scripts can use but not read. Its public key belongs to the session from the redemption on. After a reload the host signs a random challenge and the public origin with it, and the backend gives it a new token in exchange for the old one. The lifecycle of the session decides this under the same lock as every other use of a token, so its deadlines, scopes and allowance stay as they are. A request takes the only worker under that lock too. So a request of the earlier page either runs before the session continues, and the new page waits for it, or it is refused. `ring` checks the signatures. It is only in a build with the `tunnel` feature. See [ADR 0039](adr/0039-device-key.md) and [API.md](API.md#continuing-a-shared-session).

With `--review`, the session has the scope `review:send`. The host keeps the comments, in a shared page also over a reload, and sends them once to a route of its own, `/api/review`. The viewer only names the lines that a person chose. The backend checks the request against the captured comparison, ends the session in the same step that accepts it, and prints the report. `src/session/review/report.rs` builds the report without any input or output. In the page, `frontend/src/comments.ts` is the only place that chooses where comments are kept. See [ADR 0042](adr/0042-review-feedback.md), [ADR 0043](adr/0043-remote-review.md) and [API.md](API.md#feedback-of-a-review).

## Capability model

Each session contains two immutable parts:

- **operation scopes**: which actions the client may request; and
- **resource constraints**: which repository, worktree, revisions, and comparison those actions may read.

The backend derives this context from the CLI invocation. Once Git support is available, the default standalone invocation compares the merge base of `main` and `HEAD` against `HEAD` in the current working directory. Comparisons involving `INDEX` or `WORK` use direct mode by default. A supported explicit mode overrides inference. The comparison grants its standard read capabilities. Its resolved endpoints and mode remain fixed within the session. Client requests may narrow the operation, such as choosing a file already in the comparison, but cannot widen the authorized boundary. See [CAPABILITY_MODEL.md](CAPABILITY_MODEL.md) and [CLI_REQUIREMENTS.md](CLI_REQUIREMENTS.md) for the draft operation scopes and CLI syntax.

Optional capabilities can grant specific additional resources before session establishment. Prohibitions on repository-provided execution and dereferencing repository-content symlinks are security invariants. Permission to read a Git object store does not grant permission to inspect unrelated revisions or working directories.

## UI isolation

The trusted host and viewer are separate trust zones even though one server provides both documents. The iframe omits `allow-same-origin`, which gives its document an opaque origin. It must not have direct backend credentials or network access.

The implemented M0 communication candidate is:

1. the host creates the expected iframe and a noncredential bootstrap marker;
2. the viewer creates a `MessageChannel` and transfers a port to the exact host origin in response to the validated probe;
3. possession of the port acts as a communication capability;
4. every message is still schema-checked and authorized; and
5. the host closes the port on a detected lifecycle change or failed backend operation. Backend revocation takes effect independently of browser detection.

The host also checks that requests follow from the replies it has checked. Since [US-051](stories/US-051.md), it keeps a position for each file of the list that was read, so a later page or hidden lines can be requested for any of them. It holds line numbers and the functions of the outline, never rows. This is an additional check in the browser. The backend authorizes each request itself. [API.md](API.md#host-and-viewer-messages) has the rules.

The M0 application passed smoke tests on Chromium, Firefox and WebKit. [SPIKE-001](adr/0003-browser-isolation-spike.md) also recorded synthetic channel and opaque-origin isolation observations, as well as limitations involving iframe navigation and transferable port authority. US-005 must assess the remaining application boundary verification. A simpler or different channel may be chosen if evidence shows the candidate is unsafe or incompatible.

US-016 implements the Preact renderer, shared host and viewer validator, and exact-path static stylesheet CSP allowance. US-017 computes the demo manifest and selected detail using the bounded diff engine and RPC version 2. The authenticated session summary supplies comparison and generation. The host bounds HTTP response reading and validates each manifest/detail request and reply; the viewer independently validates and renders the selected detail. A single reserved blocking worker keeps computation outside the HTTP event loop. Real-data transport remains pending. See [ADR 0017](adr/0017-synthetic-diff-viewer.md) and [ADR 0018](adr/0018-computed-synthetic-diff-contract.md).

[API.md](API.md) documents the implemented contract. The viewer should use a host-independent, typed request and response contract. JSON-RPC is the proposed protocol, with future MCP Apps compatibility as an evaluation criterion. Only the standalone host communicates with the HTTP backend. The browser isolation spike will also evaluate navigation-based data disclosure, which CSP alone may be unable to prevent.

## Repository adapter

The repository adapter must present a read-only model of commits, trees, worktrees, and diffs. It must not inherit ambient Git behavior that can execute commands, read unexpected files, or use the network.

Index and working-tree comparisons are part of M1. Capture a stable comparison snapshot at launch and replace it only after an explicit refresh operation. Each snapshot must provide consistent diff and context results. The Git spike must evaluate how to capture bounded snapshots safely while other processes change the files. A failed refresh must not expose a partial snapshot as if it were complete. Conflict detection between branches is deferred.

`WORK` includes non-ignored untracked files. US-012 evaluates repository-local `.gitignore` and common `info/exclude` rules before opening untracked content. The launch code also allows the personal ignore file of the user, which it finds as Git does. See [ADR 0012](adr/0012-working-copy-capture.md), [ADR 0033](adr/0033-personal-ignore-file.md) and [ADR 0040](adr/0040-ignore-file-that-git-uses.md).

Linked worktrees require separate authorization for their working directory, worktree-specific Git metadata, and shared Git metadata or objects. Access to shared metadata does not grant access to sibling working directories. Validate repository-controlled pointers before opening their targets.

US-006 implements initial ordinary and linked layout authorization with owned Unix directory descriptors and bounded, no-follow metadata reads. The descriptor identifies the authorized directory independently of its display path. US-007 uses those descriptors for configuration, packed-ref metadata and loose-object reads. US-008 adds bounded pack/index reads and same-pack delta reconstruction, passing captured bytes to Gitoxide. See [ADR 0006](adr/0006-repository-layout-authorization.md), [ADR 0007](adr/0007-gitoxide-byte-oriented-reader.md) and [ADR 0008](adr/0008-packed-object-reader.md) for the controls and remaining limits.

US-009 resolves committed endpoints through the authorized reader. It validates ref names and tag targets, pins commit and tree IDs, and finds the unique best common ancestor for merge-base mode. The comparison shares aggregate read and traversal budgets. Ref reads are individual captures, and large-repository performance remains unverified. See [ADR 0009](adr/0009-committed-revision-resolution.md).

US-010 traverses the pinned effective base and target trees and captures ordered raw paths, mode, object IDs and verified file bytes. Both captures share the resolution budget and additional entry, path and blob limits. Symbolic links are target bytes and gitlinks are reference IDs. The committed snapshot is owned in memory. See [ADR 0010](adr/0010-committed-tree-capture.md).

US-011 captures the selected worktree's full index v2/v3 and its staged object bytes. It verifies the captured index checksum and entry structure, with explicit errors for unsupported features. The index capture shares the same leaf representation and comparison limits as committed trees, and supports direct comparison with a committed revision in either direction. See [ADR 0011](adr/0011-staged-index-capture.md).

[US-020](stories/US-020.md) applies one cooperative 30-second deadline across revision resolution, both capture sides and each refresh after reader preparation. See [ADR 0021](adr/0021-comparison-capture-deadline.md).

US-012 captures the working copy from the authorized directory descriptor. It uses a single validated index for tracked-path classification and optional staged capture, and verifies filesystem identities and stamps around reads. It uses conservative nested-repository checks, local ignore matching, aggregate limits and an operation deadline. Direct comparisons with `INDEX` or a committed revision are available internally. See [ADR 0012](adr/0012-working-copy-capture.md) for limitations.

US-013 introduces an internal snapshot owner that retains the authorized reader and original resolved endpoints. Manual recapture replaces only mutable sides after the complete candidate succeeds. An owner-local generation identifies the current captured bytes for consistent reads. See [ADR 0013](adr/0013-comparison-snapshot-lifecycle.md).

US-014 binds the prepared owner to an immutable session resource and shares the existing ticket/token lifecycle. The internal dispatcher checks authentication, scope, comparison ID and generation, and permits reads of selected changed entries and refresh of mutable endpoints. It serializes repository work independently of lifecycle polling and revocation. US-018 extends the same dispatcher with computed manifest and selected-detail reads scoped to the current generation. It encodes the complete bounded RPC v2 response under the owner lock and rechecks lifecycle before return. US-019 adds a test-only repository adapter to the local HTTP server. The server checks session validity again at delivery and holds its work permit through response ownership. See [ADR 0020](adr/0020-repository-http-fixtures.md). Real-data transport and viewer integration remain pending. See [ADR 0014](adr/0014-repository-session-authorization.md) and [ADR 0019](adr/0019-repository-session-diff-dispatch.md).

Display submodules as commit references and repository-content symlinks as link target text. Do not dereference these symlinks, including links inside the authorized worktree. Recursive submodule access remains a future capability.

Reject external alternate object stores and external configuration includes in the initial release. Ignore environment variables that redirect repository access outside the authorized resource model. Report missing objects without fetching them. The repository adapter must guard against path replacement between validation and access.

### Git implementation spike

Compare:

- **`git2`**: the initial candidate, mature bindings to libgit2;
- **`gix`**: a Rust-native implementation with a different feature and security profile; and
- **Git CLI**: high compatibility, but process execution and inherited configuration create a larger control problem.

The [Git library investigation](adr/0005-git-library-investigation.md) compared these candidates using synthetic fixtures and source review. The maintainer selected `gix` for M1. The initial Gitoxide component reader supports bounded loose and packed SHA-1 objects with same-pack delta reconstruction, committed revision resolution, committed tree and staged index capture, and working-copy capture, tested on synthetic data. The internal snapshot owner supports bounded mutable refresh and is integrated with repository session resource constraints. Real-data transport and viewer integration remain pending.

## Diff model

US-015 computes a borrowed manifest and selected file detail from an immutable snapshot generation. The manifest identifies raw-path and mode changes, including unique exact rename pairs. The text engine uses bounded Myers edit scripts with matching-edge trimming and explicit line, work, trace, hunk and output-byte limits. Binary data, symlinks, gitlinks and metadata/type changes have distinct detail types. Text lines remain raw data with original terminators. Future session and rendering operations must authorize comparison and generation and preserve text-safe presentation. See [ADR 0015](adr/0015-bounded-diff-engine.md).

US-041 adds `context:read`, a scope and operation of its own. It computes the diff of the captured file again and returns unchanged lines only if the complete range is hidden in one gap. A rate limit belongs to the session. See [ADR 0036](adr/0036-context-read.md).

## Frontend spike

The viewer needs rendering, navigation, and state management. The Lead compared Preact, vanilla TypeScript and Lit using the same synthetic prototype. See [ADR 0016](adr/0016-frontend-framework-investigation.md) for the measurements and recommendation.

Selection criteria, in order, are:

1. compatibility with the required sandbox and CSP;
2. safe text rendering and no runtime code generation;
3. dependency and maintenance risk;
4. performance on large diffs;
5. self-contained distribution; and
6. bundle size and development ergonomics.

The fixture uses a shared typed model independent of framework-specific state. Production adoption requires a host-independent data contract and the existing isolation boundary. MCP hosting remains future work.

The maintainer selected Preact with TypeScript and esbuild for its component and state model. The increased measured bundle size is acceptable given future interactions. AngularJS was excluded because support ended.

## Future interfaces

The core authorization model may later support a headless CLI, MCP tools, an MCP App, or a remotely opened browser. The authentication and transport will differ for each interface. The proposed MCP mode uses only stdio between the host and the Between process, with the host supplying the viewer environment.

An MCP host controls browser isolation and communication. A tunnel makes the service Internet-facing and may expose source code to a provider that terminates TLS. A bearer link authenticates its holder, not a named user. These modes must not inherit the standalone security claims without new analysis and tests. The tunnel of `--public` is such a mode, as an optional build before an independent review.
