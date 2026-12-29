# 0040 — Use the personal ignore file that Git uses

Status: accepted by the maintainer on 2026-12-29 with [US-071](../stories/US-071.md). It replaces the fixed location of [ADR 0033](0033-personal-ignore-file.md). The rest of ADR 0033 stays.

## Context

Between always read `~/.config/git/ignore`. If the user's own Git configuration sets `core.excludesFile`, or `XDG_CONFIG_HOME` is set, Git reads another file. A comparison with `WORK` then showed files that Git hides, and `--public` shared them.

## Decision

- Only for a comparison with `WORK`, trusted launch code finds the file as Git does. It reads the user's configuration: first `$XDG_CONFIG_HOME/git/config`, or `~/.config/git/config` without that variable, and then `~/.gitconfig`. The last value of `core.excludesFile` counts, and that file replaces the default one.
- A leading `~/` means the home folder. An empty value means no file. Without a value, the file is `git/ignore` in the folder of `git/config`.
- Only that value and the presence of includes are taken from the configuration. Nothing else of it is kept, shown or logged, and no error contains a part of it, because a configuration can hold credentials.
- The configuration is read with the checks and the limit of 64 KiB of the ignore file, and parsed without includes.
- The repository chooses none of these paths. `core.excludesFile` in its configuration is still refused. `HOME` and `XDG_CONFIG_HOME` must be absolute, because Git would read a relative one from the current folder, which can be the repository.
- Between does not guess. The comparison stops with an error that names the setting, not its value, if a configuration cannot be read or parsed, or if the value is something else than an absolute path, a path that starts with `~/`, or empty.
- Includes are not followed and are no error, because many people have one for another reason. Then, and if `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_COUNT` or `GIT_CONFIG_PARAMETERS` is set, standard error says before the link that Git may ignore files that Between shows.
- The location is found once, at the start. A refresh reads the ignore file again, not the configuration.

## Limits

- The system configuration of Git is not read. If only that one sets `core.excludesFile`, Between uses another file than Git, and does not say so.
- An include can set `core.excludesFile`. Between then says that Git may ignore more, but not which files.
- Git accepts some configurations that Between refuses, such as one that is larger than 64 KiB or that Git cannot open.

## Alternatives

- Ask Git with `git config`: it follows everything, but Between runs no program of the repository's environment, and Git would also read the repository's configuration.
- Follow includes: more files outside the repository, with conditions that depend on the repository.
- Only warn: the files would still be shown and shared.
