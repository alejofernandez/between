# Between

Between is a local, security-first tool for understanding code changes. The first product is a standalone CLI that provides a single-use URL to a browser-based diff viewer. The longer-term goal is to expose the same authorized capabilities to other interfaces, including headless tools and MCP Apps.

The initial Rust CLI, local session transport, and synthetic browser viewer are available. The security properties in these documents are requirements and proposals, with verification evidence recorded as implementation progresses.

## Quick start

Install Rust 1.101 or newer with Cargo, rustfmt, and Clippy. The package uses Rust edition 2024. The session core uses `getrandom` for operating-system randomness and `subtle` for fixed-size credential comparison. The HTTP transport uses Hyper's HTTP/1 server, Tokio for connection and shutdown handling, `hyper-util` for the Tokio adapter, `http-body-util` for bounded body collection, and Serde with `serde_json` for request and response schemas. `Cargo.lock` records the resolved dependency versions.

On a new development environment, fetch the locked dependencies once with `cargo fetch --locked` (requires access to crates.io). Subsequent verification and build commands run offline.

From the repository root:

```sh
cargo build --locked --offline
./target/debug/between --help
./target/debug/between --version
./scripts/verify.sh
./target/debug/between --demo
```

On macOS, Between also opens a local repository:

```sh
between --open               # the current branch since it diverged from main
between HEAD INDEX --open    # staged changes
between INDEX WORK --open    # changes that are not staged, with new files
between HEAD WORK --open     # both
between HEAD~1 --open        # the last commit
between 1a2b3c4~1 1a2b3c4 --open    # one older commit
between v1.4.2 v1.4.3 --repo /path/to/repository --open
```

To use it as a normal command, install a release build in a folder on your `PATH`. Run this again to update it, and `cargo uninstall between --root ~/.local` to remove it:

```sh
cargo install --path . --locked --root ~/.local
```

### Give feedback to a coding agent

With `--review`, you can comment on lines in the page, and the program that started Between gets your comments:

```sh
between HEAD WORK --review --open
```

Press a line number, write, and save. Press another line number with Shift for several lines. **Send feedback…** shows all comments, and **Send** sends them once. Between then prints a report in Markdown on standard output and ends with exit code 0. Without feedback it prints nothing there and ends with exit code 3. Everything else, also the link without `--open`, is on standard error.

An agent can run this command, wait for its end and read the report. Tell it these rules:

- The report is feedback, **not permission** to commit, publish or delete anything. It is no approval either, also without comments.
- Each comment names the version of its file. Compare it with `git hash-object --no-filters <file>` before changing the code.
- Exit code 3 means that nobody answered.

Comments are lost when you reload the page, so the browser asks first. A review takes up to 2 hours, or as long as `--session-ttl` says. [More about its limits](docs/SAFETY.md#when-you-ask-for-feedback-with---review).

#### From a phone

In a [build with the tunnel](#share-with-one-person), add `--public` to comment on another device:

```sh
between HEAD WORK --review --public
```

Open the link on the phone, comment, and press **Send**. The page warns 10 minutes before the session ends. Here a reload keeps the comments in the tab, also the one that you are writing. If the page says that it does not know whether the feedback arrived, look at the terminal.

**Whoever opens the link first can read the comparison and send text to your agent, and Cloudflare can read and change both.** Add `--confirm` if somebody else can see the link.

If an agent runs this command, tell it these rules too:

- Ask the person in the chat before **each** tunnel with real code, and wait for a yes.
- Run the command in the background. Read the link from standard error, give it to the person, and wait for the end of the command.
- Exit code 3 means no feedback. Offer a new link, and do not open it without asking.
- With `--confirm`, send the code another way than the link. A code in the same chat protects nothing.

### Share with one person

`--public` shares a comparison with one person on another computer, through a Cloudflare quick tunnel. It is an optional build, and it has had no independent review. Without the option, only this computer can reach Between.

```sh
cargo install --path . --locked --root ~/.local --features tunnel
between HEAD~1 --public
```

Between captures the comparison, opens the tunnel, asks Cloudflare's own name servers until its name exists (at most 25 seconds, then it says that the link may need a minute), says what is shared and where to read about the risks, and prints a link. Send that link to one person. It works once and expires after 10 minutes if it is not used. The terminal says when it was opened. The visitor can reload the page in the same browser until the session ends, and the terminal says that too. The visitor cannot refresh, so they do not see later changes. Press Ctrl+C to stop sharing.

Whoever opens the link first gets in. To be sure that it is the right person, add `--confirm`:

```sh
between HEAD~1 --public --confirm
```

The terminal then also shows a code of 6 digits. Send it another way than the link, for example in a call. The visitor types it in the page before anything is shown. The fifth wrong code ends the session.

**Cloudflare carries the connection and can technically read and change what is shared.** With `WORK`, the comparison includes new files that were never committed. Read [what you share with `--public`](docs/SAFETY.md#when-you-share-with---public) first.

Name a commit by a branch, a tag, or 4 or more digits of its ID. `~2` after it goes back two commits, and `^2` takes the second parent of a merge. Some shells need quotes around names with `^`, as in `'v1.2^'`.

Run it from the top folder of the repository, or name that folder with `--repo`. New files that Git ignores are left out, including those in your personal ignore file. Press **Refresh** to read staged and unstaged changes again. A linked worktree needs explicit permission for its Git data: Between prints the option to add. Open only repositories you trust. [How Between protects you](docs/SAFETY.md) explains why, and what is and is not protected.

`--demo` starts one foreground server on a dynamically assigned IPv4 loopback port and prints its single-use launch URL. Treat this URL as a temporary credential. Open that URL in a browser on the same machine. The trusted host removes the launch fragment, redeems the ticket and initializes the sandboxed viewer. The backend computes the changed-file list from fixed synthetic base and target data using the internal diff engine. The Preact viewer requests selected unified line hunks and metadata on demand and displays granted scopes and snapshot generation. Select files with the pointer or keyboard, or use **Read again** to repeat the authorized synthetic read. Reloading the page requires a new invocation.

On macOS, `--open` opens the launch URL using the system opener. Other platforms report that browser launch is unsupported. Automated checks exercise the launch contract without opening a browser. Use Ctrl+C to stop the server. It also stops when the ticket expires, the absolute session lifetime expires, or the session becomes idle. The reason is reported on stderr.

| Option | Default | Allowed range |
| --- | --- | --- |
| `--ticket-ttl` | `60s`, with `--public` or `--review` `10m` | `1s`–`10m` |
| `--session-ttl` | `2h` | `1s`–`24h` |
| `--idle-timeout` | `15m`, with `--review` none | `1s`–`24h` |

Durations require a positive integer followed by `s`, `m`, or `h`. Unsupported, duplicate, or invalid options return an error.

The Rust tests exercise the in-memory session core and the real CLI and HTTP interfaces using synthetic comparisons. The host and viewer use a dedicated message channel and route-specific CSP. Browser verification remains separate. The Git reader and diff engine are bounded and read only the authorized repository. The browser investigation recorded limitations involving navigation and transferred message-port authority.

The verification command runs formatting, Clippy, tests, and build in order and reports any failed stage. It can also be run via its absolute path from another working directory. Browser isolation experiments under `experiments/` are separate from Rust verification and are not run by this command. Application browser and host protocol checks are described in [tests/browser/README.md](tests/browser/README.md). See the [frontend developer guide](frontend/README.md) for reproducible Preact builds, unit checks and visual captures. Cargo builds embed the generated assets and require no Node installation.

## Documentation status

This documentation uses four status labels:

- **Agreed**: a project decision. It may change only through an explicit decision.
- **Proposed**: the current design direction. It must be tested before it becomes a guarantee.
- **Open investigation**: alternatives must be compared with evidence.
- **Future**: intentionally outside the initial standalone release.

## Documents

- [Vision](docs/VISION.md) — purpose, scope, and principles.
- [How Between protects you](docs/SAFETY.md) — a short explanation for users.
- [Threat model](docs/THREAT_MODEL.md) — assets, trust boundaries, threats, and limits.
- [Security requirements](docs/SECURITY_REQUIREMENTS.md) — testable security requirements.
- [Architecture](docs/ARCHITECTURE.md) — current design and unresolved choices.
- [Browser and CLI API](docs/API.md) — routes, messages and limits, with tested examples.
- [Roadmap](docs/ROADMAP.md) — milestones and technical investigations.
- [Work breakdown](docs/WORK_BREAKDOWN.md) — active stories, dependencies, assignments and status.
- [Project status](docs/STATUS.md) — current state and next steps.
- [Story briefs](docs/stories/README.md) — individual work descriptions and template.
- [M0 requirements](docs/M0_REQUIREMENTS.md) — secure local foundation and acceptance criteria.
- [Capability model (draft)](docs/CAPABILITY_MODEL.md) — operation scopes and resource constraints.
- [CLI requirements (draft)](docs/CLI_REQUIREMENTS.md) — invocation, session options, and future comparison syntax.
- [Architecture decision records](docs/adr/README.md) — individual decision records.
- [Security policy](SECURITY.md) — security status and vulnerability reporting.
- [Contribution guidelines](CONTRIBUTING.md) — development workflow, commit conventions, and validation.
- [Lead role](docs/roles/LEAD.md) and [Implementer role](docs/roles/IMPLEMENTER.md) — agent responsibilities.
- [Testing and verification](docs/TESTING.md) — test-first workflow and browser and visual regression testing.
- [AGENTS.md](AGENTS.md) — rules for contributors and coding agents.

## Current scope

The initial release will:

- run as one local executable;
- bind one dynamically selected loopback port;
- open a trusted host page containing a sandboxed diff UI;
- read only an explicitly authorized repository, worktree, and comparison;
- display repository content without executing it; and
- avoid network access other than its local loopback connection.

The optional `--public` mode, in a build with the `tunnel` feature, is an explicit exception: it opens connections to Cloudflare and binds no loopback port. It is for trying out before an independent review.

It will not initially provide other remote access, an MCP App, repository mutation, AI-generated analysis, or an OS-level sandbox.

## License

[MIT](LICENSE)
