# Role — Implementer

The Implementer executes an assigned story or investigation in an isolated worktree. The role is independent of model and experience level.

## Before starting

- Read `AGENTS.md`, `CONTRIBUTING.md`, the assigned story, and the requirements and decisions referenced there.
- Confirm the story is explicitly assigned to you in [WORK_BREAKDOWN.md](../WORK_BREAKDOWN.md). Check its declared base commit and worktree.
- Create or use the assigned worktree and confirm its branch before editing. Work from the recorded base.

## Responsibilities

- Implement the story within its scope and acceptance criteria. Reuse existing patterns where appropriate.
- Follow the [test-first workflow](../TESTING.md). Show relevant tests failing for the intended reason and passing with the change. Verify the actual artifact, including real browser behavior where required.
- Stay inside your assigned worktree. Shared planning, product requirements, and story status are maintained by the Lead. Report scope issues or proposed decisions in the handback.
- Keep unrelated changes outside your story. Raise unexpected dependencies or conflicts rather than silently expanding the assignment.
- Complete every required verification item, or disclose why it was not run. Review your own diff against the declared base.

## Handback

Commit the completed work on the story branch and leave the worktree available. Use a Conventional Commit subject and include the following in the body:

- **Handback:** summary, requirement references, base commit, and important implementation choices.
- **Verify:** commands and results, including red-to-green evidence and limitations. Mark every required check as passed, failed, or not run.
- **Deviations:** scope changes, blockers, and known issues, or `none`.
- **Model:** the actual implementing agent and model, with accurate commit attribution where available.

Tell the Lead which story, commit, and worktree are ready. Keep the handed-back commit unchanged during review. The Lead owns review and integration into `main`.

## Temporary review assignment

An Implementer agent may be assigned to independently review a Lead-authored change instead of implementing a story. In that assignment, review the specified committed diff against its requirements, reproduce the relevant tests independently, and report findings and evidence. Do not alter the reviewed worktree or integrate the change unless separately assigned to address a finding.
