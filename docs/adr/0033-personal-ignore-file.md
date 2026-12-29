# 0033 — Read the personal Git ignore file

Status: accepted by the maintainer on 2026-12-25. Implemented in [US-034](../stories/US-034.md). [ADR 0040](0040-ignore-file-that-git-uses.md) replaced the fixed location on 2026-12-29.

## Context

Git also ignores files listed in a personal file outside the repository. [ADR 0012](0012-working-copy-capture.md) reads only rules inside the repository, so `WORK` could show files that Git hides.

## Decision

- For a comparison with `WORK`, trusted launch code allows one more file: `.config/git/ignore` in the user's home folder. No other comparison reads it.
- **Replaced by ADR 0040:** The location is fixed. The repository cannot change it, and Between does not read the user's Git configuration. `core.excludesFile` in the repository configuration is still refused.
- It is used only to classify paths, never shown. Its rules have the lowest precedence, below `info/exclude` and every `.gitignore`, as in Git. It can therefore only hide more untracked files.
- A missing file means no rules. A file that cannot be read or understood safely stops the comparison, because the ignore status would be unknown (SR-39).

## Limits

- **Solved by ADR 0040, except for includes and the system configuration:** If the user's Git configuration sets `core.excludesFile`, or `XDG_CONFIG_HOME` is set, Git reads another file. Between does not notice, so its list of untracked files can differ from Git's.

## Alternatives

- An option that names the file: stricter, but easy to forget.
- Repository rules only: shows files that the user chose to ignore everywhere.
