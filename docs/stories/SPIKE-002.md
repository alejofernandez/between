# SPIKE-002 — Investigate Git library candidates

Milestone: M1 preparation

Type: technical investigation

## Goal

Compare `git2`, `gix` and Git CLI against Between's read-only repository access, safety and comparison requirements. Use synthetic repositories independently of the remaining M0 browser acceptance work.

## Requirements and references

[Repository adapter architecture](../ARCHITECTURE.md), [security requirements](../SECURITY_REQUIREMENTS.md) SR-25–SR-32 and SR-38–SR-40, and [roadmap](../ROADMAP.md).

## Scope and evidence

Compare revision and merge-base resolution, raw object and index access, linked worktrees, symlinks, gitlinks, ignored and untracked paths, configuration and alternate handling, missing and corrupt objects, resource controls, dependency footprint and toolchain compatibility. Record the observed results, source-review evidence and gaps. Do not select or integrate an application dependency before the investigation records its evidence. Use no real repository data or repository-supplied execution.

## Outcome

Completed directly by the Lead from base `8aec516`, using a disposable research project and two independent synthetic fixture runs. The [reproduction record](../../experiments/git-library/README.md) includes the probe inputs and dependency lock. [ADR 0005](../adr/0005-git-library-investigation.md) records the measurement and recommends `gix` for the first M1 adapter, with containment and non-execution verification still required. No production code or dependency changed.
