# 0029 — Accept object files with more than one link

Status: implemented and verified on macOS with synthetic repositories.

Changes the hard link rule in [ADR 0007](0007-gitoxide-byte-oriented-reader.md) and [ADR 0008](0008-packed-object-reader.md) for object files only.

## Context

`git clone` from a path on the same disk hard-links the object files of both repositories. Between refused every file with a second link, so it could open neither the clone nor its source.

## Decision

- Loose objects, `pack-<id>.pack` and `pack-<id>.idx` may have more than one link. The name that a file has elsewhere does not matter for them, because every object that is returned must hash to the requested ID.
- Every other file keeps the single link rule, including configuration, refs, the index, pointer files, ignore files and working files. Nothing verifies their content in this way.
- For those three kinds, the comparison of states before and after a read leaves out the link count and the status change time. Creating or deleting another clone changes both. Device, inode, mode, size and modification time must stay the same.
- The relaxed rule must be requested by name at each call site.

## Consequences

- An outside file linked in place of an object file is an error, unless it holds exactly the requested object.
- One exception existed before for ordinary files: an object above 4 MiB is described by its header, without a hash check. If such a file is linked from outside, its type and size can be reported. Its content is never returned.
- `git clone --shared` uses alternates, which remain unsupported.

## Evidence

[US-028](../stories/US-028.md) records the tests.
