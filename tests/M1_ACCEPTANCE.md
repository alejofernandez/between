# M1 acceptance evidence

Status: Lead acceptance review of the internal repository and session backend. The implemented subset is ready for synthetic M2 diff and rendering work. Standalone release security acceptance and exposure of real repository data remain open.

## M2 follow-up

[US-020](../docs/stories/US-020.md) closes the committed and staged capture deadline gap identified in the original review below. The [shared deadline](../docs/adr/0021-comparison-capture-deadline.md) covers both endpoints and refresh after reader preparation. The Lead independently verified 193 Rust tests on the worktree and integrated `main`. Individual bounded calls may finish after expiry. Peak memory, throughput and real-data delivery remain open.

[US-021](../docs/stories/US-021.md) removes the repeated pack captures identified below. One comparison now shares verified packs, and [US-027](../docs/stories/US-027.md) reads only the needed parts of them, whatever their size. [ADR 0028](../docs/adr/0028-positional-pack-reads.md) records time and peak memory.

## Verification

Reviewed revision `0058d60` (US-014 implementation `5c7ca1c`) on macOS arm64 with Rust 1.85.0.

| Check | Result |
| --- | --- |
| `./scripts/verify.sh` | Passed formatting, Clippy, 129 library, 4 binary, 6 CLI and 10 transport tests (149 total), and build |
| Locked normal/build dependency graph | 98 packages including Between; bounded Gitoxide component crates, no high-level `gix` repository API |
| Story review records | SPIKE-002 and US-006 through US-014 landed; each implementation was independently verified in its worktree and on integrated `main` |
| Source review | Repository filesystem opens use the authorized Unix directory primitives; no repository reader call sites for command execution or external network access; the existing transport constructs the synthetic session manager |

The 98 repository tests and 17 repository-session tests use synthetic repositories and credentials. Existing M0 lifecycle, CLI and transport regressions passed in the same run. The separate browser results in [M0 acceptance](M0_ACCEPTANCE.md) and [ADR 0003](../docs/adr/0003-browser-isolation-spike.md) remain the recorded evidence. The previously blocked browser checks were neither repeated nor substituted. Real repository trials, dependency vulnerability review and cross-platform runs remain outside this acceptance run.

## Functional requirements

The following table maps [M1 requirements](../docs/M1_REQUIREMENTS.md) to the supported behavior and remaining acceptance conditions. Test names refer to the current source under `src/repository` or `src/session`.

| Requirement | Internal evidence | Remaining acceptance condition |
| --- | --- | --- |
| M1-01 — Repository authority | US-006; `linked_worktree_requires_separate_matching_grants`, `missing_grant_does_not_require_pointer_target_to_exist`, `linked_metadata_grants_cannot_follow_symlinked_paths`, `sibling_worktree_metadata_is_not_accessible`, `directory_replacement_does_not_redirect_anchored_reads`. | Real launch and linked metadata grant UX; containment under same-device mounts and more concurrent races. |
| M1-02 — Metadata and objects | US-007/008/009; `config_includes_redirections_and_unsupported_formats_are_rejected`, `alternate_and_replacement_metadata_is_rejected`, `new_alternate_metadata_after_open_does_not_enable_object_access`, `missing_mismatched_malformed_and_trailing_objects_fail_closed`, `reads_offset_and_forward_reference_delta_chain`, `rejects_pack_index_checksums_and_index_structure`. | SHA-1 supported subset; independent negative execution/network evidence and broader object compatibility remain open. |
| M1-03 — Endpoints and modes | US-009/010/011/012/013; `resolves_diverging_commits_with_both_modes`, `resolves_ancestor_equal_and_non_first_parent_merge`, `unrelated_and_criss_cross_are_distinct_errors`, `linked_head_is_only_read_from_the_authorized_worktree`, `committed_modes_and_raw_generation_lookup_are_stable`, `local_endpoint_modes_keep_existing_rejections`. | Launch defaults (`main HEAD`, current folder) and final CLI syntax; explicit merge-base for local endpoints and multiple-best-base product handling. |
| M1-04 — Trees and index | US-010/011; `raw_paths_modes_and_content_are_captured`, `rejects_malformed_tree_records`, `tree_and_blob_kinds_and_presence_are_checked`, `captures_modes_paths_and_optional_extensions`, `linked_worktree_uses_only_its_index`, `rejects_malformed_headers_checksum_counts_flags_and_extensions`. | Full v2/v3 SHA-1 index supported. v4, split/sparse directory entries, unmerged stages and intent-to-add explicitly unsupported. Real diff and rendering fidelity remain M2 work. |
| M1-05 — Working copy | US-012; `ignore_precedence_and_tracked_descendants`, `working_modes_symlinks_gitlinks_and_raw_names`, `linked_worktree_uses_local_index_and_common_excludes`, `rejects_unsafe_or_changed_eligible_entries`, `ignore_sources_are_bounded_and_symlink_rules_are_not_followed`, `worktree_config_requires_explicit_activation`. | Repository-local ignore classification only. Global ignore policy, native non-UTF-8/FIFO coverage, full case-insensitive-filesystem fidelity and remaining containment gaps. |
| M1-06 — Stable snapshots | US-013/014; `index_refresh_keeps_committed_bytes_in_both_directions`, `work_refresh_keeps_pinned_content_and_applies_eligibility`, `index_and_work_refresh_together_in_both_directions`, `failed_second_side_preserves_both_sides_and_retry_advances_once`, `refresh_retains_original_committed_comparison`. | Actual diff/context and refresh requests must preserve generations through the dispatcher and transport. Captures contain owned observations; repository-wide atomicity remains unverified. |
| M1-07 — Limits and cancellation | US-007–014; `compressed_and_decoded_size_limits_and_cancellation`, `repeated_reconstruction_work_is_bounded_before_decoding`, `resolution_uses_one_budget_and_one_compact_commit_cache`, `tree_limits_and_read_budget_are_shared_across_both_sides`, `comparison_shares_reduced_read_and_leaf_limits`, `cancellation_deadline_and_shared_capture_bounds`, `refresh_counts_immutable_leaves_paths_and_blob_bytes`, `active_refresh_observes_terminal_cancellation_without_publication`. | Full operation time limit for committed/index-only capture, actual memory/throughput measurements, platform race tests and production diff/response/queue limits. |
| M1-08 — Session integration | US-014; `authenticates_prepared_repository_session`, `scope_resource_and_path_checks_precede_owner_access`, `independent_managers_reject_cross_session_tokens_and_resources`, `entry_reads_changed_paths_modes_and_raw_bytes`, `denied_failed_stale_and_busy_operations_do_not_renew_idle_deadline`, `in_flight_success_and_repository_failure_are_denied_after_terminal_transition`. | Repository manager is an internal typed API. Real-data CLI, HTTP and viewer routes, context capability and transport delivery behavior remain unverified. |

## Security traceability

| Requirements and threats | Supported evidence and gap |
| --- | --- |
| SR-10–SR-14, SR-40; T-06, T-14 | Manager consumes one prepared owner before ticket issuance, with immutable grants and random resource ID. Exact token, scope, ID, generation and changed-side checks; no general object or path browsing. Snapshot refresh remains within the original reader and pinned revisions. Tests cover independent grants, stale requests, retry, busy and poisoned locks. Actual transport and context authorization remain open. |
| SR-02–SR-09; T-02, T-03 | Existing single-use credential lifecycle shared by repository session. Deterministic expiry and in-flight cancellation/revocation tests verify no results or error details after a terminal transition detected before completion. Authorized responses completed before termination may already reside in the caller; future transport must control delivery, queue ownership and shutdown. M0 loopback and credential-handling coverage remains the earlier synthetic evidence. |
| SR-25, SR-26, SR-38; T-08 | Source review shows the byte-oriented Gitoxide reader avoids high-level repository open, command, filter and remote APIs. Config includes, alternates and replacement refs are rejected; missing objects fail. No implicit network or repository-selected command path was found in the repository reader. Independent negative side-effect observation and dependency audit remain open. |
| SR-27–SR-29; T-07 | Retained authorized directory descriptors; explicit linked metadata grants, no-follow reads, single-link regular files, same-device checks and observed identity/size/time validation. Symlinks and gitlinks remain data. Deterministic path replacement and sibling worktree tests pass. Same-device mounts, arbitrary concurrent relocation/ABA, special-file substitution during open and malformed nested layouts are unverified. These are relevant to the filesystem escape requirement before real data use. |
| SR-30; T-07, T-08 | Repository production code uses read-only descriptor operations and bounded memory captures. No repository write path was found. A systematic before/after repository integrity check and stronger containment evidence remain useful. |
| SR-39; T-07, T-11, T-14 | Repository-local ignore rules are evaluated before untracked content reads, including ignored ancestors with tracked descendants. Ignored oversized file test passes. Recognized ignore files are bounded classification inputs. Explicit external excludes fail. Ambient global excludes are outside the current authorized input set, so a file ignored only by global rules may be captured. Full Git ignore parity is unverified. |
| SR-31, SR-32; T-11 | Size, entry, path, object lookup, delta work, retained bytes, cancellation and WORK deadline tests pass. No general wall-clock deadline is configured for committed/index-only comparisons, and individual bounded calls may delay cancellation. Process peak memory, larger repositories and diff/response budgets remain open. |
| SR-15–SR-24, SR-36, SR-37; T-04, T-05, T-09, T-10, T-12 | [M0 acceptance](M0_ACCEPTANCE.md) covers synthetic transport, host protocol and observed browser isolation. Navigation and transferable-port exposure during the detection interval remain unresolved, as do real-data renderer safety and actual browser opener. M1 did not change the browser data boundary or rerun broader browser checks. |
| SR-33–SR-35; T-13 | Story-level tests and independent reviews, locked 98-package graph, explicit bounds and ADRs. CI release gates, independent dependency audit, other OS builds and allocator/resource measurements are future verification. |

## Initial resource limits

See ADRs [0008](../docs/adr/0008-packed-object-reader.md), [0009](../docs/adr/0009-committed-revision-resolution.md), [0010](../docs/adr/0010-committed-tree-capture.md), [0011](../docs/adr/0011-staged-index-capture.md), [0012](../docs/adr/0012-working-copy-capture.md) and [0013](../docs/adr/0013-comparison-snapshot-lifecycle.md).

| Resource | Current initial limit |
| --- | --- |
| Captured file bytes / inflated or reconstructed work | 512 MiB / 3 GiB per comparison |
| Object lookups / parent edges | 16384 / 32768 per comparison |
| Content of an individual object or working file | 4 MiB. Above 512 KiB it is loaded only on request ([ADR 0025](../docs/adr/0025-closed-content.md)) |
| Pack / pack index | No size limit, read by position / 64 MiB (96 MiB for all indices) |
| Listed files per side / entries across both sides / constructed path bytes | 32768 / 131072 / 16 MiB |
| Depth / component / full path | 64 / 255 bytes / 4096 bytes |
| Retained blob bytes | 64 MiB (up to 128 MiB counted during refresh, plus overhead) |
| Index file / ignore file | 8 MiB / 64 KiB (1 MiB cumulative ignore-source bytes) |
| WORK operation deadline | 30 seconds; checked cooperatively |

These are enforced counters and input limits in the supported path. US-023 measured time and peak memory on one synthetic repository of the target size. Worst-case duration and memory remain unmeasured. The merge-base walk usually reads only commits added since the merge base ([ADR 0026](../docs/adr/0026-bounded-merge-base-walk.md)). Only the needed entries of a pack are read. Only changed content is read ([ADR 0024](../docs/adr/0024-changed-content-capture.md)). Comparisons in larger repositories may still fail explicitly, mainly through long histories without a single merge base.

## Remaining work before real-data exposure

Committed and staged comparisons on macOS are now available within the scope accepted in [ADR 0031](../docs/adr/0031-browser-isolation-review.md). The rows below still apply to any wider use.

| Area | Risk and proposed resolution |
| --- | --- |
| Browser isolation (release gate) | The spike observed navigation/resource requests to the local listener and transferable port authority before detection. A compromised viewer with a live capability may receive authorized data. Review the residual risk with the maintainer, evaluate mitigation using permitted evidence and record any accepted limitation explicitly under SR-37. Strict CSP and backend authorization alone cannot prove general non-exfiltration. Keep real data outside the browser until resolved. [ADR 0031](../docs/adr/0031-browser-isolation-review.md) records the protections, the tests of the demo and the remaining risk, accepted by the maintainer for their own committed and staged changes on macOS. |
| Filesystem containment | Reviewed for macOS in US-026. [ADR 0027](../docs/adr/0027-filesystem-containment-evidence.md) records the replacement matrix, the sandbox check and the remaining limits. Linux, including mounts on the same device, remains open. |
| Ignore policy | Agree how to handle global excludes without automatic external file reads. The current repository-local behavior can include globally ignored files. A proposal is to authorize specific external rule sources explicitly and fail capture when applicable ignore status cannot be established. This needs a product decision before enabling real-data WORK with untracked files. |
| Availability and resource bounds | The internal capture deadline is implemented in US-020. Measure memory and response/queue behavior, and test cancellation across the future CLI and transport. Evaluate large packs and full-history traversal on authorized fixtures before daily-use performance claims. |
| Supported formats and fidelity | Record the initial supported Git subset, explicit errors and remaining decisions (v4, split/sparse, conflicts, SHA-256, abbreviated hashes, multiple best bases, local merge-base). Compare representative synthetic results against expected Git behavior and measure actual diff fidelity in M2. |
| Authorization and delivery | Bind real CLI input to the prepared owner before issuance. The transport must enforce the typed dispatcher and bounded queue/response behavior, poll lifetime independently, schedule blocking capture off the event loop, and suppress late delivery when possible. Confirm that wire schema, generation and context access cannot widen scopes or select another resource. |
| Rendering and dependency validation | Keep repository-driven names, diffs, symlink text and binary/context data inert. Test malicious text, encoding and large-diff fixtures in the actual M2 bundle. Review dependency advisories and supported-platform behavior before release. |

## Lead decision

Accept the completed internal M1 backend for further synthetic development, within the tested subset and recorded limitations. M1 release-level security acceptance remains open. M2 can begin with bounded diff computation and the small-frontend investigation on synthetic data. Wire/CLI changes that expose real data require separate acceptance of the unresolved repository and browser boundaries. The maintainer's residual-risk decision remains outstanding.
