# Story briefs

Keep one brief per story or technical investigation. Story IDs are stable and independent of requirement IDs. Use `US-001`, `US-002`, and so on for implementation stories, and `SPIKE-001`, `SPIKE-002`, and so on for investigations. Add `CH-*` or `UF-*` work items when maintenance or usability work warrants a separate brief.

[WORK_BREAKDOWN.md](../WORK_BREAKDOWN.md) is the authoritative index for assignments, dependencies, and current status. Briefs describe the work itself. The Lead maintains both, records the assignment's base commit and branch or worktree, and keeps completed briefs for reference. Implementers return evidence in their commit message.

## Brief template

```markdown
# <ID> — <title>

Milestone: <milestone>
Type: <implementation | investigation | maintenance | usability>

## Goal
<Outcome and context.>

## Requirements and references
<Relevant requirement, threat, ADR, and documentation references.>

## Dependencies
<Predecessor stories or decisions required before assignment.>

## Acceptance criteria
- <Observable, testable outcome.>

## Scope and implementation context
<Expected files or component boundaries, existing patterns, and explicit exclusions.>

## Verification
- <Test or experiment, what it must prove, and the command when known.>

## Outcome
<Lead records reviewed commit, integration commit, results, limitations, and follow-up.>
```

Drill a brief just before it is needed, using the current code and completed investigations. Planned briefs may contain only an outline. A story may advance to `drilled` once its acceptance criteria, scope, dependencies, and verification plan are sufficiently clear for independent implementation.

Assignments record role, agent/model, base commit, branch, and worktree in the active index. If a story is parked, blocked, or assigned to another agent, it is not eligible for self-start. For an investigation, acceptance means reproducible evidence and a reasoned decision or unresolved limitation. A negative result can still complete an investigation.
