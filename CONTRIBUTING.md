# Contributing to Between

These guidelines describe how people and coding agents develop, validate, and integrate changes to Between. Read [AGENTS.md](AGENTS.md) for security and implementation rules.

## Development workflow

Between follows a local worktree workflow for maintainer-led development. A pull request is not required for internal agent work. External contributions may need a separate review workflow in the future.

Use [the work breakdown](docs/WORK_BREAKDOWN.md) as the assignment index and [individual story briefs](docs/stories/README.md) as the implementation contract. Read the [Lead](docs/roles/LEAD.md) and [Implementer](docs/roles/IMPLEMENTER.md) role definitions for their responsibilities. An independent review is a temporary task assignment when the Lead authors code.

1. Define a focused story or technical investigation with its objective, acceptance criteria, scope boundaries, and verification plan. Reference relevant requirements and decisions.
2. The implementer creates an isolated Git worktree and story branch from the assigned base commit (normally `main`). Record the base commit and confirm the intended worktree before editing.
3. Use the test-first workflow in [docs/TESTING.md](docs/TESTING.md) to implement the change. Update relevant documentation when behavior changes.
4. Run the required local checks, review the complete story diff, and commit the finished change on the story branch. Include implementation details and verification evidence in the commit message. Leave the worktree available for review.
5. The lead developer (another agent for delegated work) reviews the committed changes and independently verifies them in the worktree. Return necessary changes to the implementer or make explicitly reviewed follow-up fixes. When the Lead authors code, another agent independently reviews it before integration.
6. Only the lead integrates an accepted handback into `main`. Preserve linear history and commit authorship. Fast-forward when the branch is based on the current `main`; otherwise integrate only its reviewed story commits, for example by cherry-picking with origin references. Repeat the relevant local checks on the integrated revision before pushing.

Keep `main` usable. Keep story branches focused and preserve unrelated changes from other contributors. Technical investigations must record their findings, limitations, and decision before their experimental code is promoted to the application.

For delegated work, the implementer owns their worktree and the assigned story. The maintainer or lead owns integration and changes to shared planning and requirements documents. Implementers must stay in their assigned worktree and must not integrate their own handback. Other contributors report proposed scope changes through the handback. Review the story's changes against its recorded base revision to avoid mixing unrelated changes that landed on `main` later. Keep the handed-back commit available and unchanged while the lead reviews it. Remove worktrees and local branches only after their work is safely integrated or otherwise resolved.

## Branch names

Use a descriptive lowercase name with a type prefix and hyphen-separated words.

```text
feat/m0-session-authentication
fix/m0-ticket-replay
spike/m0-browser-isolation
docs/contribution-guidelines
```

Include the milestone or story identifier when useful. Use one branch per story, fix, or investigation.

## Commit messages

Use Conventional Commits with an optional scope.

```text
<type>(<scope>): <summary>
```

| Type | Purpose |
| --- | --- |
| `feat` | New functionality |
| `fix` | Correct a defect |
| `docs` | Documentation changes |
| `test` | Add or improve tests |
| `refactor` | Change code structure while preserving behavior |
| `build` | Build tooling or dependencies |
| `ci` | Continuous integration and validation |
| `chore` | Other maintenance |

Write a short, lowercase imperative summary in plain English, without a trailing period. Use the commit body to explain the purpose and motivation, with relevant story and security requirement identifiers. For agent-assisted changes, record genuine authorship in the commit and handback where attribution is available.

Examples:

```text
docs: define contribution guidelines
feat(auth): implement single-use tickets
test(auth): verify concurrent ticket redemption
fix(session): reject expired credentials
```

Normally, hand back one coherent commit per completed story. The commit body includes the handback, including the implementation details and verification evidence needed by the lead. Intermediate commits may help implementation, but the reviewed story should have a clear final handback.

Example handback commit:

```text
feat(auth): implement atomic ticket redemption

Handback:
- consume each ticket at most once, including concurrent redemption
- associate the new session with the existing immutable resource policy
- requirements: M0-02, SR-02, SR-03
- base: <base-commit>

Verify:
- PASS: cargo test ticket_redemption
- PASS: concurrent redemption test failed before the fix and passed after it
- NOT RUN: browser tests (HTTP and browser integration not yet available)

Deviations: none
```

Use the actual results and relevant limitations. Include accurate agent and model attribution if an agent authored the commit. The commit message travels with the worktree handback, so reviewers do not need a separate pull request or shared-document edit to find the evidence.

## Engineering standards

- Follow standard Rust conventions and prefer clear names, small modules, explicit errors, and straightforward control flow.
- Use `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` once the Rust project is established. Run additional project-specific checks as they are introduced.
- Provide a shared local verification entry point once the build is established. Report failed stages and actionable remedies, and make any excluded suites explicit. Reuse the same check implementations in CI where appropriate.
- Add automated checks for formatting, tests, and accidental secret disclosure as tooling becomes available. Keep local hooks fast and use them to reinforce the worktree and integration conventions.
- Prefer small, maintained dependencies. Review security-sensitive dependencies and record the reason for adding them.
- Use synthetic data for tests and experiments. Cover relevant security requirements with normal, denied, malformed, boundary, and resource-exhaustion cases.
- Keep frontend-specific conventions open until the frontend investigation establishes the stack.

## Review and validation

The implementation author provides the handback in the commit body for the exact committed worktree under review, including the base commit, change summary, acceptance criteria, test evidence, and known limitations. Mark every required check individually as passed, failed, or not run, and explain any skipped check or deviation. Include evidence that new behavioral or regression tests fail for the intended reason before the fix.

The independent reviewer verifies behavior against the actual artifact and records findings and test results. Security-sensitive changes must preserve the [security requirements](docs/SECURITY_REQUIREMENTS.md) and include relevant adversarial tests. Review visual changes using the baseline procedure in [docs/TESTING.md](docs/TESTING.md).

Implementation and validation results should identify remaining work clearly. Integrate changes after the agreed acceptance criteria pass and review findings are resolved.

## Local checks and CI

Local checks are for development, handback review, and integrated verification on `main`. They are the acceptance gate for integrating a story locally.

CI verifies the committed revision independently and is the release or deployment gate. When a release pipeline exists, it may publish or distribute artifacts only after all required CI checks pass for that exact revision. An earlier successful run or partial local test suite is insufficient. Report CI failures and fix them before releasing.

Run visual checks locally when they depend on the local rendering environment. Move them into CI only when that environment is reproducible. Between's initial development does not require a GitHub pull request or a remote CI run for each worktree handback.

## Documentation and decisions

Keep documentation concise and consistent with implemented behavior. Record architectural decisions in [docs/adr/](docs/adr/README.md) using numbered filenames, decision status, context, rationale, and relevant evidence. Update the threat model and security requirements when a change affects trust boundaries or capabilities.

## Versioning

Use Semantic Versioning, starting with `0.x` during initial development. Release automation and distribution conventions will be defined when the project approaches its first public release.
