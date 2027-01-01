# Threat model

## Status

This is the initial threat model for the planned standalone CLI. It describes the intended protection, not verified security. It must be updated when implementation choices or interfaces change.

## System in scope

A user starts Between from a repository or worktree and authorizes a comparison. Between starts one HTTP listener on a dynamic loopback port and returns a single-use launch URL, or opens the browser when requested. A trusted host page authenticates to the Rust backend. It embeds the diff UI in a sandboxed, opaque-origin iframe. The UI requests allowed operations through a controlled message channel.

MCP hosts and OS-level sandboxing are outside this model. Remote access is outside it too, except for [sharing through a public tunnel](#sharing-a-real-comparison-through-a-tunnel) with `--public`, an optional build before an independent review.

## Assets

- source code, file names, history, and repository metadata;
- data outside the authorized repository or worktree;
- the single-use ticket, the code of `--confirm`, the active session token, and the private device key of a visitor;
- the integrity of authorization decisions;
- the developer's browser, files, credentials, and network access; and
- service availability on the developer's machine.

## Adversaries and untrusted inputs

We assume any repository content can be malicious. This includes source files, paths, refs, commit metadata, configuration, diff text, binary files, submodules, symlinks, and crafted Git objects.

We also consider:

- a malicious website probing loopback services;
- an unrelated browser tab or extension attempting to reuse a URL or session;
- a local process that can connect to the loopback port but cannot inspect protected process or browser memory;
- malformed or forged messages sent to the host page;
- a compromised viewer that can misuse operations granted to its session;
- resource-exhaustion input, such as huge files, deep trees, or pathological diffs; and
- a contributor accidentally adding an implicit network request or repository execution path.

## Trust boundaries

1. **CLI to backend.** The CLI defines the initial resource scope and starts the process.
2. **Browser to loopback server.** Local network location is not authentication.
3. **Trusted host to sandboxed UI.** The host holds the session token; the UI must not receive it.
4. **Authorization layer to repository reader.** Valid operations must still stay inside immutable resource constraints.
5. **Repository data to parser and renderer.** All parsed and displayed values remain untrusted data.

The internal snapshot owner binds one authorized reader to one resolved comparison. It retains pinned committed data, rejects stale generation requests and publishes mutable captures only after complete recapture. The repository session dispatcher checks the session, scope and resource before owner access, and rechecks session validity after repository work. Expiration and revocation can set a cancellation flag while repository operations are active. US-018 also computes manifest and selected details within the owner lock, validates the generation and selection, bounds complete encoded responses and verifies session state after computation. A detail budget failure can be reported while active without renewal. The [HTTP adapter](adr/0020-repository-http-fixtures.md) rechecks session validity before handing a reply to HTTP. An abandoned worker retains its permit until completion. Bytes already in flight may outlive revocation. The command line now uses the same path for committed and staged changes on macOS ([ADR 0032](adr/0032-open-repository.md)). See [ADR 0019](adr/0019-repository-session-diff-dispatch.md). See [ADR 0013](adr/0013-comparison-snapshot-lifecycle.md) and [ADR 0014](adr/0014-repository-session-authorization.md).

The internal diff model uses only borrowed captured entries, with independent work, time and output limits for file manifests and details. It preserves raw line and path data and has explicit binary, link and type-change representations. Rendering must still treat all values as untrusted text. See [ADR 0015](adr/0015-bounded-diff-engine.md).

The synthetic Preact viewer adds a bundled dependency and one static stylesheet route to the browser data boundary. The host and viewer validate the bounded synthetic comparison and the host caps HTTP response reading before decoding. The renderer uses text expressions for escaped path, line and metadata values. The Preact dependency is confined to the viewer bundle and the stylesheet uses exact local CSP path allowances. The browser may allocate while decoding and cloning messages before application checks. US-017 replaces the initial fixed response with actual computed manifest and selected detail reads. Each read is authorized against the session scope, comparison and generation, and detail selection is bound to the deterministic manifest. A single work permit bounds concurrent computation, a capped writer bounds the complete serialized response and the transport rechecks session validity before returning it. Data already returned or in flight may outlive revocation detection. The synthetic fixture gives no evidence about the performance of real repository data. See [ADR 0017](adr/0017-synthetic-diff-viewer.md) and [ADR 0018](adr/0018-computed-synthetic-diff-contract.md).

For filesystem access, caller-granted directory authority is distinct from Git's repository-controlled pointers. The M1 layout API retains directory descriptors for authorized roots and reads pointers through bounded, no-follow access. It does not open ungranted pointer destinations. The initial Gitoxide reader receives bounded metadata and loose/packed object bytes through that boundary, rejecting alternate and replacement metadata. The packed reader verifies the selected pack and delta chain and applies reconstruction limits. Committed revision resolution validates ref names, limits symbolic ref and tag chains, and accounts for aggregate metadata and object reads. A short commit ID is accepted only after a bounded search of all loose and packed objects, and anything that could hide a second match is an error. Committed tree and staged index captures validate raw entries and logical paths, read blobs using verified object IDs, and apply shared content limits. The index is captured from the worktree-specific Git directory and verified before decoding. Index extensions do not grant access or supply captured file data. Working-copy capture uses descriptor-relative identities and stamps, bounded repository-local ignore inputs, nested-repository marker checks and an operation deadline. Symlink targets and submodule references remain data. The read primitive rejects cross-device descendants and hardlinked regular files, except Git object files, whose content must match the requested ID ([ADR 0029](adr/0029-shared-object-files.md)). Same-device mounts, arbitrary concurrent relocation, malformed nested layouts and special-file substitution races remain unverified. See [ADR 0006](adr/0006-repository-layout-authorization.md), [ADR 0007](adr/0007-gitoxide-byte-oriented-reader.md), [ADR 0008](adr/0008-packed-object-reader.md), [ADR 0009](adr/0009-committed-revision-resolution.md), [ADR 0010](adr/0010-committed-tree-capture.md), [ADR 0011](adr/0011-staged-index-capture.md) and [ADR 0012](adr/0012-working-copy-capture.md). [ADR 0027](adr/0027-filesystem-containment-evidence.md) records the containment evidence and its limits, including name aliases and online-only files.

## Required protections

The design intends to protect against:

- another tab redeeming a ticket after it has already been used;
- replay or concurrent redemption of the same ticket;
- unauthenticated access by websites or local clients that discover the port;
- the sandboxed UI reading credentials, host DOM, storage, or direct API responses;
- UI content initiating external or loopback network requests;
- requests outside the authorized operations, repository, worktree, or comparison;
- path traversal and filesystem escape through symlinks or submodules;
- execution caused by Git configuration, hooks, filters, helpers, attributes, or repository files;
- active content created from repository-controlled text; and
- accidental persistence or logging of bearer credentials.

## Important limitations

Between does not initially claim protection against:

- a compromised operating system, browser, Rust process, or user account;
- a privileged local process that can inspect memory or control the browser;
- a malicious browser extension with sufficient permissions;
- denial of service that exhausts the whole machine despite application limits;
- vulnerabilities in the browser, Rust toolchain, Git library, or dependencies;
- information the user explicitly exports, copies, or exposes through another tool; or
- attacks introduced by a future tunnel or third-party MCP host.

An opaque-origin iframe is a browser boundary, but is not known to provide a separate OS process. Loopback binding limits network reachability, but is not authentication. CSP and sandboxing reduce browser capabilities, but do not replace backend authorization.

Tickets and session tokens are bearer credentials. A stolen unused ticket can be redeemed by its holder. A stolen active token can be used until revocation or expiration, including to read hidden unchanged lines of changed files within the rate limit. Local process inspection and privileged browser extensions are outside the initial protection model. The [browser isolation spike](adr/0003-browser-isolation-spike.md) recorded local requests despite restrictive CSP, and transferable message-port authority before navigation was detected. [ADR 0031](adr/0031-browser-isolation-review.md) records later tests of the demo. A script in the viewer can still cause name lookups and connections, and a name can carry data. These limitations must be reviewed before real data is shown; the browser boundary alone does not establish a general non-exfiltration guarantee.

Returning a launch URL intentionally exposes its ticket to the invoking caller. Terminal capture, agent transcripts, clipboard sharing, and browser history may retain the URL outside Between's control. Single use and expiration limit the exposure. Sharing the URL with a remote browser does not grant remote access to the local listener.

Since [US-041](stories/US-041.md), a compromised viewer can also request the unchanged lines of changed text files in the comparison. It cannot name other files. The [rate limit](adr/0036-context-read.md) slows reading in bulk: 2,000 lines at once and 5 more each second, longer waits after repeated refusals, and the end of the session after five requests during a wait. It is no protection against a leak through the browser, and a script that stays below the limit is not noticed.

Since [US-051](stories/US-051.md), the host keeps the position in the diff of each file that was read, instead of only the last one. A compromised viewer can therefore continue several files in turn. It could already read each file of the list one after the other, so this gives it no other content. The backend still authorizes each request, and the rate limit holds for the whole session. The host keeps at most one position for each of up to 2,000 files. A compromised viewer can make it keep more memory in the browser tab by reading many long diffs.

## Threats and expected controls

| ID | Threat | Expected control |
| --- | --- | --- |
| T-01 | Port discovery and unauthenticated requests | Loopback binding plus authentication on protected endpoints |
| T-02 | Ticket theft, replay, or race | High-entropy opaque ticket, short configurable lifetime, atomic single use |
| T-03 | Session reuse by another browser context | Opaque token kept only in trusted-host memory; no cookie or persistent storage. A shared session can continue in the same browser [with a device key](#continuing-a-shared-session) |
| T-04 | Credential access from the viewer | Opaque-origin iframe, no credential transfer, strict CSP |
| T-05 | Forged or confused UI messages | Controlled bootstrap, schema and state validation, method allowlist; test the MessageChannel proposal |
| T-06 | Unauthorized operation | Central authorization for every request using immutable scopes and resource constraints |
| T-07 | Filesystem escape | Authorized resource boundaries, race-resistant path access, and safe representation of symlinks and submodules |
| T-08 | Repository-triggered execution | No hooks, filters, helpers, shell commands, or implicit external Git behavior |
| T-09 | Script or markup injection | Text-safe rendering, no repository HTML execution, restrictive CSP |
| T-10 | Network exfiltration | Restrictive CSP, sandboxing, host controls, no implicit backend network access, and investigation of navigation-based disclosure |
| T-11 | Resource exhaustion | Explicit limits, cancellation, bounded parsing, and adversarial tests |
| T-12 | DNS rebinding or host-header confusion | Validate request destination and host assumptions; test across supported browsers |
| T-13 | Dependency or build compromise | Reviewable dependencies and reproducible builds |
| T-14 | Misleading comparison data | Diff fidelity tests, text-safe rendering, and explicit errors for unavailable input |

## Feedback from a review

`--review` lets the page send comments once ([US-073](stories/US-073.md), [ADR 0042](adr/0042-review-feedback.md)). It exists only for comparisons of a repository. With `--public`, see [below](#through-a-tunnel). The adversary can now try to write, not only to read: the report often goes to a coding agent.

| ID | New threat | Control | What remains |
| --- | --- | --- | --- |
| TR-01 | A compromised viewer writes, changes or sends a comment | The host keeps the comments and builds the request, on a route that no message of the viewer reaches. Sending needs a second press in the host | It can name other lines than the person pressed, and open the panel when nobody pressed. The host shows path, numbers and code |
| TR-02 | Someone with only a reading session sends feedback | The scope `review:send`, checked before the body is read | None known |
| TR-03 | Very large or many requests | Limits for the body, comments, ranges and quotations, one success, and the end of the session after 5 refusals | Up to 64 KiB for each of these requests |
| TR-04 | Text in a comment, path or line imitates the report or controls the terminal | Quotations, fences and visible escapes | An agent may still follow instructions that are clearly quoted |
| TR-05 | An agent takes feedback as permission to publish, delete or commit | The report of a public link says that it comes from an untrusted source. That of a local review does not: whoever controls this computer needs no report | Between cannot control the agent. Its own permissions are the protection |
| TR-06 | A comment is applied to code that changed since | The version of the file and the quoted lines are in the report | The reader has to compare them |

### Through a tunnel

This part is for [US-074](stories/US-074.md) and [ADR 0043](adr/0043-remote-review.md). It was written before the code. The controls are built. The automated tests run without a tunnel. All threats of [sharing](#sharing-a-real-comparison-through-a-tunnel) apply too.

| ID | New threat | Control | What remains |
| --- | --- | --- | --- |
| TR-07 | Someone else opens the link first and sends text to the agent | Single use, at most 10 minutes, `--confirm`, and a line in the terminal when the link is opened. The report says that it is not trusted, and suggests `--confirm` | The agent cannot tell who wrote. The person whose link does not open has to say so |
| TR-08 | Cloudflare, or someone who acts through it, reads, changes or invents feedback | **None in Between.** Limits and the form of the report hold | As TP-04. The report can be from somebody else, also with `--confirm` |
| TR-09 | The link and the code are sent in the same chat, for example by the agent | The terminal asks to send the code another way | Whoever reads that chat has both |
| TR-10 | Comments that were not sent stay in the browser | Session storage of the tab, without code, paths or credentials, and deleted after sending, a denial or the end that the page sees | A page that is closed deletes nothing. The browser deletes the entry with the tab, but may write it to disk or restore it |
| TR-11 | An answer that is not from Between makes the person send again, or believe that nothing was sent | Only the exact answer of Between counts. One success for the session, so no second report | The person may have to ask at the computer |
| TR-12 | An agent opens a tunnel with real code without asking | The documentation tells an agent to ask the person before each tunnel | Between cannot tell who started it. The permissions of the agent are the protection |

## Continuing a shared session

With `--public`, a page can continue its session after a reload by signing a challenge ([US-070](stories/US-070.md), [ADR 0039](adr/0039-device-key.md)). Local sessions cannot.

| ID | New threat | Control | What remains |
| --- | --- | --- | --- |
| TD-01 | Someone copies the private key from the browser profile | It cannot be exported by scripts, and is of use only while the session lasts | A copy of the profile may work until the session ends |
| TD-02 | Someone uses the same browser and opens the address again | The limits of the session, and a line in the terminal | The comparison is visible again within these limits |
| TD-03 | A signature is used again, or was made for another address | A challenge works once and for 30 seconds, and the signed text contains the origin | None known |
| TD-04 | A stranger blocks the visitor by asking for challenges, sending wrong signatures, or sending requests that never end | A challenge is given, and can be used up, only with the public key of the session. Without a valid ticket, key or token in the headers, a request is refused before its body is read, and holds no place. The current token has 8 places of its own, and the ticket and the key have 8 others. Every other request gets the same answer | The load of the requests, as in TP-02. Someone with a copy of the unused link or the public key can hold the 8 places of the ticket and the key, and so delay the first load or a reload. Cloudflare sees the public key, so it can use up challenges |
| TD-05 | Reloads are used to go around a limit | Deadlines, scopes and the allowance belong to the session, not to the token | None known |
| TD-06 | The viewer uses the key, or gets a new session after it broke a rule | The opaque origin has no access to the storage of the host, and the host deletes the key when it denies the viewer | A fault in the browser's isolation |
| TD-07 | A stolen token is used | Continuing ends the old token, and the holder of a token cannot continue without the key | Until then it works, as before |

Cloudflare can change the page (TP-04), so it could also replace the key or sign with it. This gives it no access that it does not have already.

## Trial of a public tunnel

This section is for the trial of [US-056](stories/US-056.md). It was written before the code. The trial was in a branch that is not merged and served only the synthetic demo. It gave no permission to share a real repository.

With `--public`, the same process opens connections to Cloudflare, and Cloudflare forwards requests from the Internet to it. The loopback binding (T-01) then no longer limits who can send a request. The controls that remain are the ticket, the session token, the checks of each request and the limits.

| ID | New threat | Control in the trial | What remains |
| --- | --- | --- | --- |
| TP-01 | A stranger finds the address and sends requests | Without a session, only the static page and the redemption answer. The ticket has 256 random bits | The stranger learns that Between runs there. The address is not a secret |
| TP-02 | A stranger sends many or slow requests | Limits on the size and time of requests. Since [US-071](stories/US-071.md), only a request with a valid ticket, key or token can make Between wait, and replies to other requests are not copied. The files of the page have one limit for everybody, 60 at once and 5 more each second | Whoever knows the address can use up the limit of the files, and so keep the page from loading, at the first load and at a reload. This was accepted: the limit bounds what a stranger can make this computer send, not how many requests arrive. A visitor whose page is loaded goes on reading. The device key stays valid, so a reload works again when the flood stops, if the session has not ended by then. The other limit is the number of requests itself. Each one costs some work, and downloads of the static page that a stranger does not finish are not counted by Between. The tunnel library uses about 8 KiB for each. So a stranger who sends enough can still slow the page down or keep it from working. No control identifies who sends a request |
| TP-03 | The link reaches the wrong person, who opens it first | Single use, short lifetime, and the end of access when the command stops. Since [US-061](stories/US-061.md), `--confirm` also asks for a code (TP-14) | That person sees the comparison. The second person is refused, but nobody is told who was first |
| TP-04 | Cloudflare, or someone with access to it, reads or changes the traffic | None. The encrypted connection ends there | It can read the ticket, the token and all content, and can change the scripts of the page, and so all protections in the browser |
| TP-05 | Input from the edge attacks the tunnel library | One pinned version, only the features needed, and synthetic data | The library runs in the process that would read a repository. A fault in it has the authority of that process |
| TP-06 | A request gets another `Host`, `Origin` or path than the browser sent | The session accepts exactly one public authority and origin, and no loopback authority. Headers added by the edge give no authority | The values pass through Cloudflare (TP-04) |
| TP-07 | The tunnel stays open after the session, or the command continues without it | The tunnel and the session end together. If the tunnel cannot start, the command stops with an error | The edge can keep the address for a time after the process ends |
| TP-08 | The edge stores the page or an answer | `Cache-Control: no-store` on every answer | Only what the edge promises to do with it |

A page on the public address is also in a secure context and has a public origin. The protections in the browser were tested on a loopback address. [ADR 0037](adr/0037-public-tunnel-trial.md) has the few checks that the trial repeated on the public address. The isolation checks were not repeated there.

## Sharing a real comparison through a tunnel

This section is for [US-060](stories/US-060.md). It was written before the code. The mode is built, as `--public` in a build with the Cargo feature `tunnel`. It is optional and has had no independent review ([US-064](stories/US-064.md)). The automated tests run without a tunnel. [US-060](stories/US-060.md#outcome) lists what was checked by hand on a public address, and what was not. The threats TP-01 to TP-08 of the trial apply here too. With real code, some of them have other consequences.

The tunnel library `libcfd` can start the system program `scutil`, found through `PATH`, if `/etc/resolv.conf` names no server. It also asks the public name server `1.1.1.1` if the others give no answer (maintainer accepted, 2026-12-28). When it registers the tunnel, `libcfd` also sends Cloudflare the address of this computer on its local network, the operating system and the processor type.

**Who decides.** Between does not judge which code may be shared. It says what the risks are, and the person who shares decides for each comparison (maintainer, 2026-12-28). That person may need the permission of others, such as an employer. Between cannot check that.

**Who can see what**

| Who | What they can see or do | What limits it |
| --- | --- | --- |
| The visitor | The complete comparison: names of files, the title with the folder and the names of the two sides, all changes, and hidden lines of changed files if the session permits them. They can copy or photograph it | No other file, no refresh, read-only. The end of the session stops new reads, not what they already have |
| Someone else who opens the link first | The same as the visitor | The link works once and expires. With `--confirm`, it opens nothing without a code that was sent another way |
| Cloudflare, and whoever can act through it, such as an attacker inside it or an authority | Everything the visitor receives, the ticket and the session token. They can use the session, and change the page that the visitor sees | **Nothing in Between.** Only the end of the session, and not sharing |
| A stranger on the Internet | That the address runs Between, and its static page. They can try to overload it | The ticket and the token. A large attack can still block the viewer |
| Places where the link was sent, such as a chat or a mail service | The link, and with it the comparison if they open it first | Single use and expiry |
| The network of either person | That a tunnel to Cloudflare or its address is used, not the content. The network of the person who shares also sees the random name of the tunnel, in the name queries below | Encryption up to Cloudflare. The queries are not encrypted |

**When the link is shown.** A link that is opened before its name exists fails for over a minute. So Between asks the two name servers of Cloudflare for `trycloudflare.com`, over UDP and port 53, never a resolver. It reads only the header of an answer. The queries are not encrypted and not authenticated: whoever can see them learns the random name of the tunnel, and whoever can forge an answer can make Between show the link too early, or late. An answer decides nothing else.

**New threats with real code**

| ID | Threat | Expected control | What remains |
| --- | --- | --- | --- |
| TP-09 | The comparison holds a secret, such as a password in a change or in a new file | The person can look at the comparison without `--public` first. The terminal names what is shared | Between does not look for secrets. What was shared cannot be taken back, so a shared secret must be replaced |
| TP-10 | A fault in the tunnel library or in the server gives a stranger control of the process | Memory-safe code, limits, few features, and a review before a wide use | The process can read what the user can read, not only the repository. There is no sandbox of the operating system |
| TP-11 | A repository prepared by an attacker is shared, and attacks the browser of the visitor | The same protections as for the local viewer, checked again on the public address | The visitor takes the risk of [ADR 0031](adr/0031-browser-isolation-review.md) too, without having chosen it |
| TP-12 | The person forgets that a comparison is shared | The lifetimes of the session, and a terminal that says when the link was used | Up to 2 hours of access by default |
| TP-13 | The visitor believes that the page is private or comes from a trusted place | The page says that it is shared through Cloudflare | Cloudflare could remove that sentence. A name under `trycloudflare.com` proves nothing about who shares |
| TP-14 | With `--confirm`, someone who has the link guesses the code, or uses up the attempts | Five attempts for the session, counted in one step with the check. Without the ticket nobody can try, or learn that there is a code ([ADR 0041](adr/0041-confirm-with-a-code.md)) | A guess is right 5 times in 1,000,000 sessions. The link alone is enough to end the session, and a new link is needed. Whoever can read both the link and the code gets in, and Cloudflare sees both (TP-04) |

**What is not claimed.** The tunnel is not end-to-end encrypted. Encrypting the content for the visitor inside the page would not change that, because the page itself comes through Cloudflare, which could change it. A person who does not accept this should not use `--public`.

## Adversarial test themes

- expired, replayed, guessed, and concurrently redeemed tickets;
- idle and maximum-session expiry, heartbeat or rejected-request attempts to extend inactivity, and credential-free shutdown diagnostics;
- launch output and `--open` behavior, including unintended credential exposure in diagnostics;
- requests with missing, malformed, expired, or revoked session tokens;
- requests that change the authorized comparison mode or endpoints, including after a Git reference moves;
- modifications to the index or working tree during a comparison, including concurrent path replacement and inconsistent diff or context results;
- requests for unchanged lines that reach over a hunk, into another gap, past the end of the file, or into a file that is not listed, and requests above the rate limit or during a wait;
- refresh requests that attempt to change the comparison, widen its scope, or exceed resource limits;
- ignored and non-ignored untracked files, including untracked symlinks, nested repositories, and ignore configuration outside the authorized scope;
- messages from unrelated windows, replaced or navigated iframes, and invalid protocol states;
- HTML, SVG, ANSI escapes, bidirectional text, control characters, and misleading file names;
- `..` paths, absolute paths, symlink chains, path replacement races, sibling worktrees, submodules outside scope, and worktree indirection;
- external alternate object stores, configuration includes, environment overrides, and missing objects;
- malicious Git configuration, hooks, clean/smudge filters, text-conversion drivers, credential helpers, and external diff tools;
- corrupt objects, long delta chains, deep directory trees, large binaries, and very large diffs;
- attempts to fetch external, loopback, `data:`, or `blob:` resources, navigate the viewer, or leak data through URL-bearing elements; and
- browser behavior in Chromium, Firefox, and WebKit. Test Safari directly before making a specific Safari compatibility claim.
