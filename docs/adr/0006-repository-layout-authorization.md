# 0006 — Repository layout authorization

Status: implemented and locally verified on macOS for synthetic repository layouts. General repository content access remains under development.

## Decision

Authorize the working directory, its Git metadata and any shared metadata before accessing Git objects. Repository-provided pointers supply location information. A caller must grant linked metadata separately. A normal `.git` directory is opened beneath the selected worktree. Linked layouts require the matching Git directory, common directory, and backlink to the selected `.git` file. Validate the linked directory identity relative to its common directory.

Retain owned directory descriptors as the authority for later filesystem reads. Open descendant path components relative to these descriptors with no-follow flags. This avoids reopening a previously validated path by name. Allow the caller-selected worktree root to resolve a platform alias at selection time. Open linked metadata grants using lexically normalized absolute paths without following symlinks.

Use the maintained Rustix 1.1.6 Unix filesystem API with its `fs` and standard-library features. It exposes the directory-relative file operations and metadata checks needed by this design without adding application-level unsafe code. Non-Unix repository opening returns an unsupported-platform error until an equivalent approach is implemented. [Rustix openat](https://docs.rs/rustix/1.1.6/rustix/fs/fn.openat.html).

## Evidence and limits

[US-006](../stories/US-006.md) adds synthetic tests for ordinary and linked layouts, explicit grants, symlink rejection, bounded pointer reads, raw path bytes, and path replacement after a descriptor is acquired. The selected Git metadata namespaces reserve sibling worktree and submodule metadata access. Valid nested reference names remain usable.

The layout API is transport-independent and has no production repository reader yet. It validates metadata locations rather than the Git repository format. The generic descriptor read primitive still needs session resource constraints, hardlink and mount handling, nested worktree restrictions, aggregate budgets, and safe object/config/index processing before it can read arbitrary repository content. A working directory selected by the caller is bound at authorization time. The ordinary and linked layouts are the initial supported subset, with bare repositories and separate Git directories deferred.

Gitoxide remains the selected library. The next story must establish how Gitoxide can consume authorized data without reopening untrusted original paths. A one-time preflight followed by a path-based `gix::open` would discard the descriptor-based boundary. Browser acceptance and real repository data exposure remain separate outstanding work.
