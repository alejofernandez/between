# 0021 — Comparison capture deadline

Status: implemented and verified on macOS arm64 with disposable synthetic repositories.

## Decision

Use one 30-second monotonic deadline for each comparison operation. The clock starts after reader preparation, when resolution, capture or refresh begins. Both endpoints share the deadline. Committed direct and merge-base comparisons, staged capture, both directions of committed/INDEX comparisons and WORK use the same read budget.

The reader checks cancellation first, then expiry. Checks cover metadata, refs, history, trees, staged index parsing, loose and packed objects, and the final handoff to the snapshot owner. An expired operation returns `ReaderError::DeadlineExceeded`. A failed refresh retains both sides and the previous generation. It does not renew session idle time.

## Limits and evidence

The deadline is cooperative. A filesystem or library call may finish after expiry. The next check stops the operation before publication. Reader preparation and standalone object lookups retain their separate policies. The 30-second limit applies to capture, independently of the session lifetime and the diff engine's five-second operation limits.

[US-020](../stories/US-020.md) uses a controlled clock to test expiry during parsing and before publication, including retry after a failed staged refresh. The tests verify deadline handling. Measuring elapsed time and peak memory on larger fixtures remains open.
