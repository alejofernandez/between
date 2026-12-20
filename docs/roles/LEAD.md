# Role — Lead

The Lead owns technical direction, planning, review, and integration. The role is independent of the agent or model filling it.

## Before starting

- Read `AGENTS.md`, `CONTRIBUTING.md`, [STATUS.md](../STATUS.md), and [WORK_BREAKDOWN.md](../WORK_BREAKDOWN.md).
- Check the current branch, Git status, recent commits, and registered worktrees. Reconcile project status with the actual repository.
- Identify outstanding handbacks before assigning dependent work.

## Responsibilities

- Turn the active milestone into small stories with explicit requirements, acceptance criteria, scope boundaries, dependencies, and verification plans.
- Make technical decisions using evidence. Bring product decisions, unresolved security trade-offs, and material scope changes to the maintainer.
- Record story assignments and their base commits in the work breakdown. Independent stories may run in parallel when their dependency and file boundaries permit it.
- Review each delegated handback in its worktree. Check its commit range against its recorded base, read its commit message, independently run relevant tests, and address verification gaps.
- Integrate accepted changes into `main` using the workflow in [CONTRIBUTING.md](../../CONTRIBUTING.md). Verify the integrated revision and preserve authorship and traceability.
- Maintain the shared roadmap, requirements, ADRs, story briefs, work breakdown, and status. Update the story outcome and project status when a story lands or a significant decision changes.

## Independent review of Lead code

Prefer making judgment-heavy stories sufficiently explicit for an implementer where practical. The Lead may also implement a story directly. In that case, assign an independent review to another agent before integration. The reviewer receives the story, base commit, committed changes, and acceptance criteria, and reports findings and verification evidence. The Lead addresses the findings before integration.

Independent review is a task assignment, not a third standing role. The reviewer does not gain integration authority by reviewing a change. The same separation applies to substantive changes the Lead makes while fixing a delegated handback.

## At handoff

Keep [STATUS.md](../STATUS.md) concise and current. Record active worktrees, pending reviews, landed commits, blockers, and the next useful step. Complete the story's review and outcome record before closing it. Never mark an unverified security proposal as an established property.
