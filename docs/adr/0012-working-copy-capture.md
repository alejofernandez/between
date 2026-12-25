# 0012 — Working-copy capture

Status: implemented and locally verified using synthetic repositories on macOS.

[ADR 0024](0024-changed-content-capture.md) supersedes the capture of unchanged content and the 4 MiB working-file limit. Larger files are hashed but not kept.

## Decision

Capture `WORK` alone or compare it directly with a committed revision or `INDEX` in either direction. Resolve and pin a committed endpoint once. Read and validate one worktree-specific index to identify tracked paths and gitlinks. Reuse that captured index if it is the other comparison endpoint. Only read its staged object bodies when required for that endpoint. Reject unsupported modes and index states, including sparse checkout and skip-worktree entries.

Use the retained authorized worktree directory descriptor. Validate single-component raw names and each directory and file's identity and type. Use no-follow directory-relative opens, readlink operations and same-device checks. Reject hardlinked regular files and verify stamps (including size, mode, modification and change time) and name binding across reads. Recheck directories and nested repository markers during traversal. The root Git metadata is excluded. Fail explicitly for eligible nested repositories detected by a `.git` marker or conventional bare-repository markers. A tracked gitlink directory retains the staged commit reference, without opening it. A missing gitlink is absent. A non-directory replacement is represented according to its actual eligible type.

Capture raw bytes of tracked files and non-ignored untracked files. Missing tracked paths are absent from the capture. Compute blob IDs from the captured bytes and preserve symbolic link targets without dereferencing. Honor authorized `core.filemode=false` for tracked regular modes. Reject `core.symlinks=false` and unsupported working-copy states. The capture does not apply filters or other repository processing.

## Ignore classification

Use `gix-ignore` 0.22.1 with default features disabled for its byte parser and glob matcher. The locked normal/build graph adds only that package (98 packages including Between). Pass captured bytes and logical paths to the matcher. Never call its path-based loaders.

Evaluate authorized common `info/exclude`, root `.gitignore` and nested `.gitignore` rules, with deeper rules taking precedence and the last match winning. Prune ignored untracked directories. Visit ignored parents only where tracked descendants require it, without loading nested rules to re-include ignored children. Rule files are classification inputs. An ignored rule file may be read to classify paths, but its content is excluded from the snapshot. Symlink rule files are never followed. Reuse captured rule bytes if the rule file is itself included.

Honor `core.ignorecase` from authorized configuration, with overrides from explicitly enabled worktree configuration. Reject explicit `core.excludesFile`, dormant worktree configuration, and unsupported or ambiguous ignore inputs. Ignore classification covers repository-local sources only. User/system configuration is outside current authorization. [ADR 0033](0033-personal-ignore-file.md) later added one personal ignore file. Raw disk and index paths match exactly. Case-only `.gitignore` aliases are rejected conservatively. Full Git status fidelity on case-insensitive filesystems remains unverified. See [Git ignore format](https://git-scm.com/docs/gitignore) for the rule semantics.

## Limits

Reuse the shared file, object, entry, path and retained content budgets from [ADR 0010](0010-committed-tree-capture.md), counting index planning, ignored enumeration and classification inputs. Limit working-file bytes to 4 MiB, symlink targets to 4096 bytes, each ignore source to 64 KiB, cumulative ignore-source bytes to 1 MiB, and total parsed patterns to 4096. Limit each pattern to 1024 bytes and four raw wildcard-star groups. Estimate matcher work as `(text length + 1)^groups * (pattern length + text length + 1)` and reject estimates exceeding 2 Mi operations per match or 256 Mi aggregate. These conservative limits can reject legitimate complex patterns. They are estimates of work, not measured instruction counts. Check cancellation and a 30-second monotonic deadline throughout the operation, including the other endpoint. Individual bounded kernel and library calls may not interrupt immediately.

## Verification and limitations

[US-012](../stories/US-012.md) adds 12 tests, covering ordinary and linked worktrees, tracked and ignored ancestry, local rule precedence, unsupported configuration, raw modes and bytes, symlinks, gitlinks, type changes, shared budgets, cancellation, deadline and deterministic replacement before file access or directory descent. Independent worktree and integrated `main` verification passed 120 Rust tests and all four local Rust check stages on macOS. Native non-UTF-8 filename creation failed on the test filesystem, and the Rustix FIFO creation API was unavailable on macOS. Those native fixtures remain pending. No browser tests ran and no real repository comparison was exercised.

The capture is an owned collection of verified observations. It is not atomic across the repository or filesystem. Same-device mounts, arbitrary concurrent relocation or replacement and restoration between checks, and special-file substitution between precheck and open remain unverified. Malformed nested layouts cannot be universally identified by marker checks. The stronger shared metadata read checks now explicitly fail on detected replacement, requiring a retry. Large-repository performance, allocator-wide memory use and other platforms remain unverified. US-013 and US-014 provide internal manual recapture and session authorization. See [ADR 0013](0013-comparison-snapshot-lifecycle.md) and [ADR 0014](0014-repository-session-authorization.md). Wire integration and the browser residual-risk review remain pending.
