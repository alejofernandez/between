# 0022 — Scale target and limit principles

Status: agreed direction. US-022 to US-025 are implemented ([ADR 0023](0023-paged-changed-file-list.md), [ADR 0024](0024-changed-content-capture.md), [ADR 0025](0025-closed-content.md), [ADR 0026](0026-bounded-merge-base-walk.md)). The target is a design goal, not a verified property.

## Context

Every limit so far was an initial value chosen for synthetic data. They protect the backend and browser from untrusted input (SR-31, T-11) and prevent incomplete comparisons from looking complete (T-14). They were not derived from real project sizes.

When this was decided, three costs depended on repository size rather than change size:

- a comparison captures every tracked file on both sides, including unchanged files, within 4096 object lookups and 64 MiB of content;
- one tracked file above 4 MiB fails the whole comparison;
- merge-base resolution reads the complete commit history within the same lookup limit.

When this was decided, the viewer contract also rejected more than 64 changed files, because the whole file list travelled in one response.

## Decision

The maintainer chose everyday projects as the target: about 20,000 tracked files and up to 2,000 changed files in one comparison. Large monorepos are outside the initial target.

Apply these principles when choosing or changing a limit:

1. Bound every step tightly. Let the total grow through paging and on-demand reads.
2. Make cost follow the size of the change where possible.
3. When one item is too large, make only that item unavailable, say so explicitly, and keep the session usable. Never present a partial list or diff as complete.
4. Set values from measurements on representative synthetic repositories.

## Content that is not opened by default

The maintainer asked for large binary files and known lockfiles to stay closed by default and load on demand. The following constraints apply to that design:

- A closed file always stays in the changed file list with its change kind and the reason it is closed. Lockfile changes can carry supply-chain attacks, so they must never be hidden.
- Between decides from its own built-in rules. Repository content, including `.gitattributes`, must not be able to close a file, because a hostile change could use it to avoid attention.
- Loading on demand stays within explicit limits and the pinned comparison. Committed content is identified by object ID. Working-copy content must match what the snapshot recorded, or the read fails.
- Binary content is described, not rendered.

## Sequence

| Story | Outcome |
| --- | --- |
| [US-022](../stories/US-022.md) | List up to 2,000 changed files through bounded pages |
| [US-023](../stories/US-023.md) | Capture only changed content |
| [US-024](../stories/US-024.md) | Keep large, binary and lockfile content closed until requested |
| [US-025](../stories/US-025.md) | Resolve merge bases without reading the full history |

US-024 depends on US-023, because on-demand reads need a capture that can omit content.
