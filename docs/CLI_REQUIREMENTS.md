# CLI requirements

Status: draft for review. The lifecycle defaults, browser launch behavior, default comparison and comparison modes, committed/index/worktree targets, repository location, and standard read capability policy are agreed. Other command syntax and optional flags are proposals.

## M0 command

Use a temporary demo option to exercise the complete security flow with synthetic data.

```sh
between --demo
between --demo --open
between --demo --ticket-ttl 60s --session-ttl 2h --idle-timeout 15m
```

The demo selects a predefined comparison and grants its `session:read` and `diff:read` scopes. A separate synthetic comparison is available to the tests for denied-resource requests. The command should run without accessing a Git repository.

## Session options

| Proposed option | Agreed default | Purpose |
| --- | --- | --- |
| `--ticket-ttl <duration>` | `60s`, with `--public` or `--review` `10m` | Time allowed to redeem the ticket. |
| `--session-ttl <duration>` | `2h` | Maximum session duration after redemption. |
| `--idle-timeout <duration>` | `15m`, with `--review` as long as the session | Maximum time without qualifying session activity. |

M0 accepts positive integers with explicit units (`s`, `m`, `h`). The ticket lifetime ranges from 1 second to 10 minutes. The session lifetime and idle timeout each range from 1 second to 24 hours. Reject zero, negative, malformed, overflowing and out-of-range values before starting the server.

Agreed: the idle timer begins on ticket redemption and is reset by successful authenticated and authorized viewer operations. Background health checks, rejected requests and unauthenticated traffic do not reset it. This measures session activity, and the absolute lifetime applies even if an active viewer keeps making requests.

The CLI stays in the foreground while the session is active. Session expiration or termination closes the listener and revokes authorization. If no session is created before ticket expiry, terminate the process. Reloading the browser page requires a new CLI invocation, except [with `--public`](#sharing-with---public).

For controlled termination, report the reason on standard error without exposing credentials. The diagnostic must distinguish unredeemed ticket expiry, idle timeout, maximum session duration, user interruption, and initialization or server failures. For example, `Between stopped: idle timeout (15m).` The exact diagnostic format and exit codes remain technical choices. An abrupt operating-system kill may prevent the CLI from reporting its cause.

## Agreed browser launch behavior

By default, Between writes the single-use launch URL to standard output and keeps the local server running. A human or an authorized local agent can deliver the URL to the intended user. `--open` opens the user's default browser instead. On macOS, Between gives the URL to `/usr/bin/osascript` on standard input, never as an argument.

The launch URL contains the ticket in its fragment. Treat it as a credential. Deliver it once through the selected launch mechanism, and never include it in diagnostic logs or error messages. M0 writes one URL line on standard output, flushed immediately, with credential-free diagnostics on standard error. When `--open` is used, do not print the credential-bearing URL. The initial implementation supports the macOS opener. Other platforms report an unsupported-platform error. Automated tests use an injected opener; launching the actual default browser still needs manual verification.

The default 60-second ticket lifetime also applies to the launch URL. The caller can configure it before launch. The URL is intended for a browser on the same machine as Between, except with `--public`. Other remote access requires a separately designed and authorized transport.

## Sharing with `--public`

Implemented as an optional build, with the Cargo feature `tunnel`, before an independent review ([US-060](stories/US-060.md)). A build without it refuses the option and says how to get it.

```sh
between HEAD~1 --public
between --demo --public --open
between HEAD~1 --public --confirm
```

`--public` works with the demo and with every repository comparison. It shares through a Cloudflare quick tunnel and opens no loopback listener. The default ticket lifetime is 10 minutes, within the same limits as above. The session never has `diff:refresh`.

The comparison is captured first. A failed capture opens no tunnel. The link is shown when the name of the tunnel exists. Between asks the two name servers of Cloudflare for `trycloudflare.com` over UDP, never a resolver, because a resolver would remember "not found" for the visitor too. It waits at most 25 seconds after the connection. If the name was not seen, for example because UDP is blocked, the link is shown with one more line: it may need a minute before it works. A tunnel that cannot start is an error, never a local session instead. Before the link, standard error says what is shared, that the working copy is included if a side is `WORK`, that Cloudflare can read and change it, the address of [the safety page](SAFETY.md), and how to stop. There is no question to answer in the terminal. Untrusted names in that text are escaped. With `--open`, standard error then says that the link is used up. It says once when the link was opened.

The visitor can reload the page and continue in the same session, within the same limits. Standard error then says `The visitor continued the session after a reload.` Between two such lines are at least 10 seconds. What happens in the meantime becomes one line with the number of times, so that many reloads cannot fill the terminal. A continuation in the last seconds before Ctrl+C may not be reported.

### A code for the visitor

With `--confirm`, the visitor must also type a code ([US-061](stories/US-061.md), [ADR 0041](adr/0041-confirm-with-a-code.md)). The option needs `--public` and works with `--open`. It takes no value.

Standard error shows a random code of 6 digits before the link, and says to send it another way than the link. Standard output still has only the link. The link stays unused until the right code was typed, and the ticket lifetime is also the time for that. The fifth wrong code ends the session, and the reason on standard error is `too many wrong codes`.

Without `--confirm`, one line before the link says that whoever opens it first gets in, and names the option.

## Feedback with `--review`

Implemented for comparisons of a repository ([US-073](stories/US-073.md), [ADR 0042](adr/0042-review-feedback.md)), and with `--public` in a build with the feature `tunnel` ([US-074](stories/US-074.md), [ADR 0043](adr/0043-remote-review.md)).

```sh
between HEAD WORK --review --open > feedback.md
between HEAD WORK --review --public --confirm > feedback.md
```

The reviewer writes comments on lines in the page and sends them once. Between then prints one report in Markdown and ends. `--review` is refused with `--demo`. The session has no `diff:refresh`.

| Output | Content |
| --- | --- |
| Standard output | Only the report, after the feedback arrived. Otherwise nothing |
| Standard error | The launch URL if `--open` is not used, notes, and why Between ended. With `--public` also everything that it says about sharing, and the code. Never the text of a comment |

| Exit code | Meaning |
| --- | --- |
| `0` | Feedback arrived, and the report was written |
| `1` | An error, for example the comparison cannot be captured, standard output cannot be written, or the tunnel failed before feedback arrived |
| `3` | No feedback: the link was not used, a time limit ended, the user interrupted, or five requests were refused |

A caller that reads standard error gets the launch URL there. It is a credential, as described above.

With `--public`, one more line before the link says that whoever opens it can also send text to this command, once. Feedback that was accepted is printed with exit code `0`, also if the tunnel fails or the user interrupts after that.

The time limit for inactivity is off, because writing a comment sends nothing. An explicit `--idle-timeout` still counts, and then the page cannot warn of it.

The report starts with `# Review feedback` and the sentence that this is the feedback from the diff. With `--public`, it says to treat it as text from an untrusted source. Without `--confirm`, it also says that anybody who had the link could have written it, and suggests `--confirm`. Then come the two compared versions, one section for each comment and the general comment. A section has the path, the side, the lines, the version and the code from the captured comparison, and the comment as a quotation. The version is the Git ID of the bytes that were compared, the same as `git hash-object --no-filters <file>` for a file of the working copy.

At most 20 lines and 4,000 bytes of code are quoted for one comment, and the report says how much is missing. Outside of quoted code, only Between writes lines that start with `#`. Control characters, characters that change the direction of text, invisible ones and invalid bytes are written as escapes such as `\u{1b}`. If a file cannot be read again for the quotation, the comment is printed without its lines, and the report says so.

## Standalone comparison commands (M1 and later)

The [first real comparisons](ROADMAP.md#first-real-comparisons) target committed revisions and `INDEX`. `WORK` followed. The current executable supports the synthetic demo and, on macOS, committed revisions, `INDEX` and `WORK`. See [ADR 0032](adr/0032-open-repository.md).

Running `between` starts the viewer for the default comparison in the current working directory and prints its launch URL. It is equivalent to `between main HEAD --repo .`. Use `between --open` to open the browser automatically.

| Parameter | Agreed default |
| --- | --- |
| Base revision | `main` |
| Target revision | `HEAD` |
| Repository location (`--repo`) | Current working directory (`.`) |
| Comparison mode | Inferred from the endpoints (merge-base for `main` and `HEAD`) |

Examples:

```sh
between
between main HEAD
between HEAD~1
between 1a2b3c4~1 1a2b3c4
between v1.4.2 v1.4.3 --repo /path/to/repository
between --repo /path/to/repository
```

The two positional arguments identify the comparison endpoints. `--repo <path>` selects a different repository or worktree. Each invocation grants the standard read capabilities for the selected comparison and requires explicit authorization for additional access.

### Agreed comparison modes

| Mode | Comparison |
| --- | --- |
| Merge-base | Common ancestor of the base and target against the target. |
| Direct | Base revision against the target revision. |

When no mode is supplied, use merge-base for two Git revisions and direct comparison when either endpoint is `INDEX` or `WORK`. The inferred mode can be overridden explicitly where the selected endpoints support it.

Proposed explicit syntax for both modes:

```sh
between main HEAD --mode merge-base
between main HEAD --mode direct
```

Resolve the revisions and effective comparison endpoints before session establishment. The authorized repository, endpoints, and mode remain fixed throughout that session. Show a clear error when the requested comparison cannot be resolved, including when a merge-base comparison has no common ancestor.

### Agreed comparison targets

| Target | Meaning |
| --- | --- |
| Git revision (including `HEAD`) | Committed tree at the resolved revision. |
| `INDEX` | Staged state in the selected repository or worktree. |
| `WORK` | Tracked files and non-ignored untracked files in the selected working tree, including staged and unstaged changes. |

Agreed examples using mode inference:

| Command | Inferred mode | Result |
| --- | --- | --- |
| `between` | Merge-base | Changes to the current branch since its divergence from `main`. |
| `between main HEAD` | Merge-base | Same comparison as the default. |
| `between HEAD INDEX` | Direct | Staged changes. |
| `between INDEX WORK` | Direct | Unstaged changes, including non-ignored untracked files. |
| `between HEAD WORK` | Direct | Staged and unstaged changes, including non-ignored untracked files. |

`INDEX` may be a direct comparison base. `WORK` refers to the current working-copy contents, distinct from Git's linked worktrees. Proposal: when explicitly selecting merge-base mode with a commit as base and `INDEX` or `WORK` as target, use the current `HEAD` commit to find the common ancestor. Compare that ancestor against the selected local state. The final override semantics require review. Reject unsupported mode and endpoint combinations with a clear error.

`WORK` includes untracked files that Git does not ignore by default. Display them as additions where appropriate. Git-ignored untracked files are excluded. Tracked files remain included even if a later ignore rule matches their paths. Apply existing resource boundaries and limits to every eligible file.

Ignore rules come from the repository and from the user's personal ignore file. That is the file of `core.excludesFile` in the user's own Git configuration, or else `git/ignore` in `$XDG_CONFIG_HOME` or `~/.config`. To find it, Between reads `git/config` in the same folder and then `~/.gitconfig`. No other file outside the repository is read, and no other comparison reads these.

The value must be an absolute path, start with `~/`, or be empty, which means no file. If the value is something else, or if a configuration cannot be read, the command fails with an error that names the setting and not its value. If the configuration has includes, or if `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_COUNT` or `GIT_CONFIG_PARAMETERS` is set, standard error says before the link that Git may ignore files that the comparison shows. The system configuration of Git is not read. See [ADR 0012](adr/0012-working-copy-capture.md), [ADR 0033](adr/0033-personal-ignore-file.md) and [ADR 0040](adr/0040-ignore-file-that-git-uses.md).

Index and working-tree comparisons read mutable data. The initial release captures a stable comparison snapshot at launch. The viewer offers an explicit refresh action that creates a new snapshot of the same authorized `INDEX` or `WORK` endpoints. There is no automatic refresh. Resolved Git commits, comparison mode, repository, and worktree remain fixed. A browser page reload is different from the viewer's comparison refresh action.

Each displayed snapshot must provide consistent diff and context data. The Git spike must investigate how to capture bounded snapshots safely when files change during collection. Handling an already unmerged index remains open. Conflict detection between branches is future work. Comparisons must never perform a merge or modify the index or working tree.

The internal staged index reader supports full SHA-1 index v2/v3 and direct comparisons with a committed revision. It reports unmerged entries and unsupported index features as errors until their handling is defined. See [ADR 0011](adr/0011-staged-index-capture.md). Internal working-copy capture and bounded manual recapture are also implemented. See [ADR 0013](adr/0013-comparison-snapshot-lifecycle.md). The CLI and viewer support `INDEX`, `WORK` and refresh.

Implemented: a single positional argument replaces the base revision and retains `HEAD` as the target. An unavailable revision, including a missing `main` branch, produces an error before session creation. `--repo` must name the top folder of a worktree. Repository discovery from a subfolder and handling multiple merge bases still need a decision.

The committed-revision resolver supports `HEAD` or `@`, SHA-1 IDs of 4 to 40 digits, and branch, tag or remote-tracking ref names. Steps can follow each of them: `~N` for the Nth first-parent ancestor and `^N` for the Nth parent, for example `HEAD^2~3`. Ranges such as `A..B`, `^{…}`, `@{…}`, `:path`, and steps after `INDEX` or `WORK` are refused. It returns explicit errors for ambiguous names and short IDs, a history that ends too early, no merge base or multiple best merge bases. See [ADR 0009](adr/0009-committed-revision-resolution.md). The CLI uses it.

For linked worktrees, prefer explicit authorization before session creation. The CLI should resolve and show the required metadata locations. Implemented: explicit paths through `--allow-git-dir <path>` and `--allow-common-git-dir <path>`. A confirmation in interactive use remains a proposal. The Git spike must establish whether the adapter can safely discover and validate these paths before accessing their contents.

Submodule inspection, external alternate object stores, and fetch permission are deferred. Their future CLI options must identify specific resources and cannot silently grant access to additional repositories or remotes. Unsupported options must fail with a clear error.

## Acceptance criteria

- `--help` describes the supported commands and options without starting a session.
- The default invocation emits one usable launch URL without opening a browser. `--open` opens the browser without printing the ticket to standard output.
- Invalid arguments fail before ticket creation, browser launch or repository data access.
- When Git comparison support is available, `between` and `between main HEAD --repo .` establish equivalent comparison scopes.
- With diverging revisions, merge-base and direct comparisons produce their respective endpoint diffs. The session fixes the resolved endpoints and comparison mode until termination.
- Omitting `--mode` with two Git revisions selects merge-base; using `INDEX` or `WORK` selects direct mode. A supported explicit override takes precedence.
- Index and working-tree comparisons display their selected local state without writing to Git metadata or working files.
- `WORK` shows non-ignored untracked files and excludes ignored untracked files, without reading their contents.
- Changes to the index or working copy after capture do not change the displayed snapshot until the user refreshes it. A refresh preserves the authorized comparison and cannot select different commits, repositories, worktrees, or permissions.
- An invocation creates one independent session with the requested lifetime settings and immutable capability policy.
- Apart from the explicitly delivered launch URL, CLI output, diagnostic logs, and errors reveal no ticket or session token.
- The CLI terminates when the session expires or the user interrupts the process.
- An unredeemed ticket expires and terminates the CLI. Each controlled termination reports its specific cause without exposing credentials or contaminating the launch URL on standard output.
- A non-interactive invocation fails if additional resource access requires authorization and no appropriate grant was supplied.

See [CAPABILITY_MODEL.md](CAPABILITY_MODEL.md) for operation scopes and resource constraints.
