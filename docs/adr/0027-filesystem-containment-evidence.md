# 0027 — Filesystem containment checks and evidence

Status: implemented and verified on macOS (APFS) with synthetic repositories. Not run on Linux. This is evidence about the tested cases, not a proof of containment.

Extends [ADR 0006](0006-repository-layout-authorization.md) and [ADR 0012](0012-working-copy-capture.md).

## Decision

- **Aliases.** A filesystem may find a reserved entry through more spellings than ASCII case. For a component that is not pure ASCII, compare its device and inode with those of `.git`, and at the top of a metadata directory also `worktrees` and `modules`. A match is an invalid path. This avoids Unicode tables that would have to match each filesystem.
- **Root selection.** After opening the worktree, the caller's path must still name the opened directory.
- **Online-only files.** On Apple platforms, refuse an entry marked as dataless before opening it, because opening makes the system download it (SR-26). The error asks the user to download the content first. Ignored entries are not opened, so they do not matter. An on-request load reports the file as changed.
- **Replacement tests.** A hook that exists only in test builds runs between each filesystem check and the use that relies on it. Tests replay whole operations once per such point and replacement.
- **Sandbox check.** `./scripts/containment.sh` runs every comparison type under a macOS profile that denies by default. It first proves that the profile is active.

## Evidence

[US-026](../stories/US-026.md) records the details. The replacement matrix makes 4,885 runs over 977 points, with links to outside files and directories, hard links, FIFOs and other directories. Each run gave the original result or an error, except that a directory moved into the repository may be read as its content. Under the sandbox, all comparison types gave the same results as without it, for ordinary and linked worktrees.

The Lead ran the tests on an HFS+ image as well. That filesystem ignores some invisible characters, so 15 spellings opened reserved entries, including `.git`. The reader rejected each of them.

## Limits

- If another directory takes the selected path before it is opened, that directory is authorized, because the path then names it. Session UX should show the resolved path.
- No real online-only file was tested. Resolving a root path runs before the flag check, so an online-only parent directory could be downloaded. An entry could also become online-only between the check and the open.
- Mounts on another device are refused. The committed tests do not cover this. The Implementer confirmed it once with a disk image, and removing either check exposed the mount.
- Mounts on the same device are not detected. This matters for Linux bind mounts.
- The sandbox profile allows system libraries, the test program, and listing the directories above the repository.
- A process running as the same user can change the repository itself. Containment limits what Between reads, not what such a process can do.
