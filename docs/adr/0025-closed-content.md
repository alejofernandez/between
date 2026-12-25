# 0025 — Content that stays closed until requested

Status: implemented for `--demo` and in the internal repository dispatcher. Real-data browser acceptance is open.

## Decision

List every changed file, but do not load the content of files that a reviewer rarely reads. This implements the constraints in [ADR 0022](0022-scale-target-and-limits.md). The first matching reason applies, and only when the detail needs content:

| Reason | Rule |
| --- | --- |
| `lockfile` | A regular file whose old or new base name exactly matches a built-in list |
| `large` | Either side is above 512 KiB |
| `deferred` | Either side was left out because the 64 MiB of retained content was used up |

Only the file name, its size and Between's own rules decide. Attributes and other repository settings have no effect. A repository can still name any file `Cargo.lock`, so the list always shows a closed file with its change kind and reason.

The file list carries the reason. Selecting a closed file shows recorded sizes and object IDs, and `Load diff` requests the content. Files above 4 MiB cannot be opened. Binary files are described by size and object ID. This is RPC version 4, which replaces version 3 in [ADR 0023](0023-paged-changed-file-list.md). The [API document](../API.md) records the wire fields.

## Loading on request

- A request names a listed file, never a path or an object ID. The backend denies it before any read unless the file is closed and can be opened.
- Committed and `INDEX` content is read by its recorded object ID.
- A `WORK` file is opened again from the retained worktree directory, one component at a time, with the containment checks of the capture. Its bytes must hash to the recorded object ID.
- Each side is limited to 4 MiB, and reading to three seconds. The content is dropped with the response.
- A failure is reported as `limit`, `changed` or `unreadable`. It affects only that file and does not renew the idle timer.

The conversion deadline is now 4.5 seconds, so that a limit can be reported before the host's five-second timeout.

## Consequences

- Lockfiles and large files no longer use up the content budget of ordinary files.
- Capture looks up the size of every differing object. A missing or damaged object now fails the comparison even past the retained content limit.
- The size of an unread committed object is what its header declares. It is verified only when the file is opened.
- A large object whose stored form exceeds 4 MiB can be offered as openable and then return `limit`.
- An unrelated change in a parent directory during a read can return `changed`. The reviewer can try again.
- Loading time was not measured for the largest supported packs. A very slow open can still reach the host timeout, which ends the session.
- A diff with more than 2,048 rows was unavailable, also after opening. [ADR 0030](0030-paged-text-diffs.md) shows it in pages, with RPC version 5.

## Evidence

[US-024](../stories/US-024.md) records the tests.
