# Roadmap

This roadmap orders learning and risk reduction. It is not a release schedule. A milestone is complete only when its required behavior and security tests pass.

## M0 — Secure local foundation

Build the smallest application that proves the local trust boundaries without reading a real repository.

- one Rust executable and one dynamic loopback port;
- opaque single-use ticket and memory-only opaque session token;
- configurable ticket, session, and idle lifetimes;
- immutable session scopes and resource constraints;
- trusted host plus opaque-origin sandboxed viewer;
- deny-by-default, route-specific CSP;
- authenticated backend RPC and a deny-by-default dispatcher;
- no implicit network access; and
- adversarial browser, authentication, and message tests.

See the [M0 requirements](M0_REQUIREMENTS.md) for the agreed functional behavior and acceptance criteria.

See [the work breakdown](WORK_BREAKDOWN.md) for active stories and implementation dependencies.

### Spike: browser isolation and message channel

Test the `MessageChannel` proposal, bootstrap race and replay cases, iframe navigation and replacement, CSP enforcement, revocation, and supported browsers. Record what the browser guarantees and what remains an application responsibility.

## M1 — Safe repository access

Add read-only access to an explicitly authorized repository, worktree, and comparison.

- complete the `git2` / `gix` / constrained Git CLI spike;
- select and record the repository adapter decision;
- verify merge-base and direct comparisons against diverging revisions;
- support committed revisions, staged index state, and working-tree comparisons including non-ignored untracked files;
- implement bounded comparison snapshots and authorized manual recapture for mutable endpoints;
- block hooks, filters, helpers, external tools, and network behavior;
- authorize linked worktree metadata explicitly;
- represent symlink targets and submodule commit references without dereferencing or recursing;
- validate path containment; and
- test malformed repositories and resource limits.

## First real comparisons

The maintainer agreed to target committed revisions and `INDEX` first on macOS. This includes the default merge-base comparison and direct staged comparisons. `WORK` follows once the reader can classify untracked files using authorized ignore inputs. The agreed default still includes eligible untracked files. The mechanism for authorizing external rules remains open.

Continue synthetic development under the existing scopes and resource constraints. The browser protections landed. The remaining risk in [ADR 0031](adr/0031-browser-isolation-review.md) is accepted for the maintainer's own committed and staged changes on macOS. Real data stays gated on the [M0](../tests/M0_ACCEPTANCE.md) and [M1](../tests/M1_ACCEPTANCE.md) acceptance conditions, including explicit review of browser risks.

## M2 — Safe diff rendering

Render real changes while preserving the M0 and M1 boundaries.

The [M1 acceptance review](../tests/M1_ACCEPTANCE.md) accepts the internal backend for synthetic M2 development. Start diff computation and the frontend investigation with synthetic data. Review the unresolved repository and browser acceptance conditions before wiring real repository data into the rendering path.

- use the selected Preact frontend ([ADR 0016](adr/0016-frontend-framework-investigation.md));
- render all repository-controlled values as untrusted text;
- add bounded parsing, cancellation, and large-diff behavior;
- cover injection, misleading text, binary files, and pathological diffs; and
- verify the production bundle against CSP.

## M3 — Useful standalone viewer

Make the local viewer practical for daily inspection.

- file and hunk navigation;
- unified and split views where useful;
- expandable context;
- manual comparison refresh for `INDEX` and `WORK`;
- safe syntax highlighting;
- clear display of authorized scope and session state; and
- usable errors for limits, unsupported data, and out-of-scope targets.

## M4 — Daily use and validation

Use Between in real agent-assisted development and complex change reviews. Measure whether it improves understanding without creating a merge gate. Revisit limits, defaults, accessibility, performance, and the capability definitions from evidence.

## Later investigations

These are separate projects, not extensions to enable casually:

- headless, structured access for automation;
- MCP tools and MCP App hosting;
- authenticated tunnel access for remote or mobile use;
- OS-level sandboxing;
- merge conflict detection between branches;
- higher-level change-comprehension features.

MCP and tunnel work must start with separate threat-model extensions. Tunnel research must include TLS termination, provider access to source code, user identity, bearer-link leakage, rate limiting, Internet-facing request handling, and safe defaults. OS sandboxing remains desirable defense in depth, but is not promised for the first release.

## Decision records expected from spikes

Each spike must produce:

- a reproducible prototype or test fixture;
- measured results against stated criteria;
- adversarial and failure cases;
- known limitations and unsupported cases; and
- a short decision record explaining the selected option or why the decision remains open.
