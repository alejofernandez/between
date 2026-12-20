# Between

Between is a local, security-first tool for understanding code changes. The first product is a standalone CLI that provides a single-use URL to a browser-based diff viewer. The longer-term goal is to expose the same authorized capabilities to other interfaces, including headless tools and MCP Apps.

The project is planned in Rust and will use the MIT license. It is still in the design stage. The security properties in these documents are requirements and proposals, not verified guarantees.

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
