# 0035 — Recognize functions with a small scanner

Status: agreed design, not implemented. [US-039](../stories/US-039.md) implements it.

## Context

The maintainer wants an outline of the functions that a file change added, removed or changed. Names need the complete text of both versions, which only the backend has. On 2026-12-26 the maintainer set the rule: do not infer when it is not clear, because a wrong label hurts the understanding of the code.

## Decision

- **A scanner of our own, in the backend.** It reads one complete version of a file, finds comments, strings and brackets, and then the declarations of functions. It supports Rust, and TypeScript and JavaScript with JSX.
- **Refuse on doubt.** If the scanner meets anything it cannot read with certainty, or a bracket does not match, the file has no outline.
- **Only three labels.** `Added`, `Removed` and `Changed`, each only when its conditions in US-039 hold. Everything else is counted as other changes. There is no `Moved` and no `Renamed`. The outline never says that behavior stayed the same.
- **The diff does not depend on it.** The rows are computed first and stay the same with or without an outline.

## Alternatives

- **Parsing libraries.** Tree-sitter runs generated C code on untrusted files in the process that has all authority. Complete Rust parsers for both languages would add many dependencies.
- **In the viewer.** It receives only the changed lines and their context, and would need the complete files.
- **The function names that Git puts in hunk headers.** They come from one matching line above the change, so they can name the wrong function.

## Evidence

A prototype was compared with the parsers of the TypeScript and Rust compilers. A match needs the same name, first line and last line.

| Code | Functions found | Wrong | Missed | Files refused |
| --- | ---: | ---: | ---: | ---: |
| TSX of the maintainer's project | 198 | 0 | 0 | 0 of 78 |
| Rust of Between | 1,095 | 0 | 0 | 0 of 53 |
| TypeScript packages | 1,849 | 0 | 3 | 1 of 744 |
| JavaScript packages, sample | 23,911 | 0 | 95 | 5 of 6,630 |
| Rust packages, sample | 12,033 | 0 | 0 | 0 of 1,153 |

In the last row, the comparison script did not recognize three functions. Reading them showed that the scanner was right. An earlier prototype joined two Rust functions when a `where` clause ended with a comma. The brackets still matched, so matching brackets alone do not prove that a range is correct.

On 1,457 changed files in the recent history of two local repositories, no file was refused. The three labels covered 58 to 66% of the changed lines, 24 to 37% were outside functions, and 4 to 10% were in functions where the change was not clear.

## Known limits

- A function that was moved to another file is `Removed` in one and `Added` in the other, as in the diff.
- Functions inside other functions, tests declared as calls, and functions passed to another function when they are declared belong to what surrounds them.
- Macros can create functions that the scanner does not see.
