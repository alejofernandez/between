# M2 — Safe diff rendering

Status: internal diff engine connected to the synthetic viewer. US-015 implements the bounded internal file manifest and line hunk subset in [ADR 0015](adr/0015-bounded-diff-engine.md). US-016 implements the synthetic Preact viewer in [ADR 0017](adr/0017-synthetic-diff-viewer.md). US-017 connects it to actual computed manifest and selected detail reads under a bounded generation-scoped wire contract in [ADR 0018](adr/0018-computed-synthetic-diff-contract.md). US-018 adds the authorized repository-session manifest/detail dispatcher using the shared bounded encoding ([ADR 0019](adr/0019-repository-session-diff-dispatch.md)). US-019 verifies the repository dispatcher through local HTTP in Unix tests ([ADR 0020](adr/0020-repository-http-fixtures.md)). The [M1 acceptance review](../tests/M1_ACCEPTANCE.md) permits synthetic M2 development. Real repository data exposure still requires the outstanding security acceptance decisions.

## Objective

Produce bounded, faithful change data from an authorized comparison snapshot and render that data as inert text within the standalone viewer's existing isolation model.

| ID | Behavior | Acceptance criterion |
| --- | --- | --- |
| M2-01 | Identify changed entries. | Compare captured paths, modes and object identities. Include additions, deletions, modifications, type and mode changes, and clearly defined rename detection. Keep raw paths and pinned generations. |
| M2-02 | Compute bounded line diffs. | Produce original and updated line ranges, hunks and context from the same captured bytes. Preserve line endings, missing final newline and binary/type distinctions. Report size, work, time or cancellation failure explicitly. |
| M2-03 | Select the production frontend. | Compare minimal self-contained frontend candidates using reproducible bundle size, dependency, maintainability and CSP compatibility evidence. Record the decision before adopting a framework. |
| M2-04 | Render untrusted comparison data safely. | Use text-safe rendering for paths, lines, link targets, metadata and unsupported-file states. Control characters, malformed encodings and misleading text must not create active content. |
| M2-05 | Preserve the authorization and browser boundaries. | Enforce allowed operations, resource ID and generation through the backend. Verify the resulting production-like bundle against the reviewed CSP and browser isolation boundary using synthetic fixtures. |
| M2-06 | Limit rendering and diff resource use. | Bound request, response, diff computation and rendering work, and handle large files, adversarial input and cancellation explicitly. Keep incomplete responses from appearing as complete diffs. |

## Scope decisions

The first diff engine will use exact rename inference within the captured change set. Similarity-based renames, copy detection, binary patch generation and higher-level change interpretation remain investigations or future work. M3 expands navigation, context and syntax highlighting. [SPIKE-003](stories/SPIKE-003.md) compared three candidates. The maintainer selected Preact with TypeScript and esbuild for its interaction and state management model. No real-data browser exposure until the M1 acceptance conditions are reviewed and the M0 residual risks are resolved or explicitly accepted by the maintainer.
