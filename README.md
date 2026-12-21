# Between

Between is a local, security-first tool for understanding code changes. The first product is a standalone CLI that provides a single-use URL to a browser-based diff viewer. The longer-term goal is to expose the same authorized capabilities to other interfaces, including headless tools and MCP Apps.

The initial Rust CLI and local synthetic session transport are available, with MIT license metadata. The viewer is not implemented yet. The security properties in these documents are requirements and proposals, with verification evidence recorded as implementation progresses.

## Quick start

Install Rust 1.85 or newer with Cargo, rustfmt, and Clippy. The package uses Rust edition 2024. The session core uses `getrandom` for operating-system randomness and `subtle` for fixed-size credential comparison. The HTTP transport uses Hyper's HTTP/1 server, Tokio for connection and shutdown handling, `hyper-util` for the Tokio adapter, `http-body-util` for bounded body collection, and Serde with `serde_json` for request and response schemas. `Cargo.lock` records the Rust 1.85-compatible dependency resolution.

On a new development environment, fetch the locked dependencies once with `cargo fetch --locked` (requires access to crates.io). Subsequent verification and build commands run offline.

From the repository root:

```sh
cargo build --locked --offline
./target/debug/between --help
./target/debug/between --version
./scripts/verify.sh
./target/debug/between --demo
```

`--demo` starts one foreground server on a dynamically assigned IPv4 loopback port and prints its single-use launch URL. Treat this URL as a temporary credential. The static page explains that the viewer is pending. It has no automatic ticket redemption or Git data.

On macOS, `--demo --open` explicitly opens the launch URL using the system opener. Other platforms report that browser launch is unsupported. Automated checks exercise the launch contract without opening a browser. Use Ctrl+C to stop the server. It also stops when the ticket expires, the absolute session lifetime expires, or the session becomes idle. The reason is reported on stderr.

| Option | Default | Allowed range |
| --- | --- | --- |
| `--ticket-ttl` | `60s` | `1s`–`10m` |
| `--session-ttl` | `2h` | `1s`–`24h` |
| `--idle-timeout` | `15m` | `1s`–`24h` |

Durations require a positive integer followed by `s`, `m`, or `h`. An invocation without `--demo` reports that Git comparisons are unavailable, except for `--help` and `--version`. Unsupported, duplicate, or invalid options return an error.

The Rust tests exercise the in-memory session core and the real CLI and HTTP interfaces using synthetic comparisons. Browser isolation, credential removal from the browser URL, repository access, and the viewer remain future implementation work.

The verification command runs formatting, Clippy, tests, and build in order and reports any failed stage. It can also be run via its absolute path from another working directory. Browser isolation experiments under `experiments/` are separate from Rust verification and are not run by this command.

## Documentation status

This documentation uses four status labels:

- **Agreed**: a project decision. It may change only through an explicit decision.
- **Proposed**: the current design direction. It must be tested before it becomes a guarantee.
- **Open investigation**: alternatives must be compared with evidence.
- **Future**: intentionally outside the initial standalone release.

## Documents

- [Vision](docs/VISION.md) — purpose, scope, and principles.
- [Threat model](docs/THREAT_MODEL.md) — assets, trust boundaries, threats, and limits.
- [Security requirements](docs/SECURITY_REQUIREMENTS.md) — testable security requirements.
- [Architecture](docs/ARCHITECTURE.md) — current design and unresolved choices.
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

It will not initially provide remote access, an MCP App, repository mutation, AI-generated analysis, or an OS-level sandbox.
