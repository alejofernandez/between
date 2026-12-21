# 0005 — Git library investigation

Status: investigation complete with limitations. Recommend `gix` as the first M1 repository adapter candidate. Production dependency selection remains conditional on the containment tests below.

## Context

Between needs read-only commit, tree, index and working-copy access without executing repository code or contacting remotes. Linked worktree metadata requires explicit authorization. A comparison must remain consistent after refs, the index or working files change. See [SR-25–SR-32 and SR-38–SR-40](../SECURITY_REQUIREMENTS.md).

## Measured evidence

The Lead ran the [reproducible research fixture](../../experiments/git-library/README.md) twice against separate synthetic repositories on macOS arm64 with Rust 1.85.0 and Git 2.54.0. The final library versions were `git2` 0.20.4 (vendored libgit2 1.9.8) and `gix` 0.87.1. The root application dependencies were untouched.

| Criterion | `git2` | `gix` | Git CLI |
| --- | --- | --- | --- |
| Direct and merge-base comparison | 6 / 5 paths | 6 / 5 paths | 6 / 5 paths (`diff-tree`) |
| Index, raw binary, symlink and gitlink data | Passed | Passed | Passed |
| Ordinary ignored/untracked classification | Passed | Passed | Passed |
| Linked metadata locations | Exposed separately | Exposed separately; common path contained `..` | Exposed separately |
| Missing and malformed loose object | Error | Error | Nonzero exit |
| Harmless external config include | Followed despite isolated global search paths | Ignored with `Options::isolated()` | Followed |
| Harmless external alternate object store | Followed | Followed | Followed |
| 256 KiB object size | Header reports size | Header reports size; 64 KiB allocation limit denied blob read | `cat-file -s` reports size |
| Cancellation | Diff callback stopped after one item, after diff creation | Tree callback stopped after one item | Can supervise process lifetime (review only) |
| Library probe modifies fixture file bytes | None observed | None observed | Read commands used; no separate before/after measurement |
| Resolved packages incl. probe, macOS target | 46 | 118 (`revision`, `status`, `sha1`); 105 without `status` | No Cargo packages; system Git required |
| Optimized probe executable size | 1.44 MB | 6.37 MB | External executable |

This is a small fixture, so size is a probe measurement and no throughput or memory-performance ranking is claimed. The Git CLI's ordinary worktree diff reported the unpopulated gitlink as deleted; committed tree and index data are better sources for displaying its reference without submodule inspection. Full hunk fidelity, rename handling, SHA-256 repositories, pack/delta stress, invalid index trees, path-race containment and large repository performance remain unverified. No repository-supplied executable, filter command, remote or real repository was tested.

## Comparison and rationale

**`gix`.** The isolated open options explicitly disable ambient configuration, configuration includes and environment overrides. The tested allocation limit and tree traversal callback give useful control over resource consumption. Rust-native interfaces allow narrower composition of object, ref, index and ignore readers. High-level status/blob-diff features bring filter and command dependencies, so they require further review before accepting arbitrary repositories. The isolated open mode still follows alternates, and opening linked metadata does not establish containment. [Open options](https://docs.rs/gix/0.87.1/gix/open/struct.Options.html), [features](https://docs.rs/crate/gix/0.87.1/features), [repository APIs](https://docs.rs/gix/0.87.1/gix/struct.Repository.html).

**`git2`.** Provides mature libgit2 operations, explicit repository opening, raw index/object access and callback-based diff traversal. Global configuration search paths are process-wide rather than per repository. The test still followed local includes and alternates. Native C code adds a memory-safety and build boundary to review. Its tested footprint is smaller than the full Gitoxide candidate. Disable SSH/HTTPS features and vendor libgit2 for reproducibility if reconsidered. [git2 API](https://docs.rs/git2/0.20.4/git2/struct.Repository.html), [crate features and build notes](https://docs.rs/crate/git2/0.20.4).

**Git CLI.** The installed Git provides a compatibility reference and useful plumbing output, including byte-safe NUL-delimited paths. It requires a separate executable and control of the environment, configuration, subprocess lifetime and parsing. Disabling external diff and text conversion addresses specific paths, while ordinary repo configuration, object alternates and Git's other processing paths need separate controls. Repository execution and network access remain prohibited. Use the CLI to generate synthetic expected results during development. [Git diff documentation](https://git-scm.com/docs/git-diff), [Git environment and configuration](https://git-scm.com/docs/git).

Both libraries are maintained and MIT/Apache-2.0 licensed. The published `git2` 0.22.0 requires Rust 1.87; 0.21.0 failed to compile on 1.85. Gitoxide 0.88.0 requires Rust 1.88 and 0.91.0 requires 1.95. Re-evaluate the toolchain and patched dependency versions before adding the production adapter. The fixture lock is evidence, not a production dependency lock or vulnerability audit.

## M1 implementation requirements

Start with the smallest Gitoxide feature set needed for a low-level adapter. Before opening an untrusted repository, explicitly validate the selected worktree, Git directory and shared object store. Reject configuration includes, external alternates, unsupported metadata redirections and object replacement behavior. Keep authority separate from repository pointers. A one-time canonicalized path does not prevent concurrent replacement; the adapter must establish safe access throughout the read.

Read commits and raw objects, retain resolved endpoint IDs, and represent symlinks and gitlinks from their modes and stored data. Evaluate ignore status from authorized inputs before reading untracked file contents. Avoid processing pipelines that invoke filters, helpers or external Git operations. Capture bounded immutable snapshots for mutable comparisons and publish a refresh only after completing it. Test aggregate memory, cancellation and time budgets in addition to object allocation limits.

The recommendation is based on the observed configuration and resource controls. If the required containment and non-execution properties cannot be achieved with Gitoxide, revisit the adapter design and other candidates. The browser boundary review remains separate; synthetic Git tests do not authorize real data in the viewer.
