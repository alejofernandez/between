# 0035 — Recognize functions with a small scanner

Status: implemented in [US-039](../stories/US-039.md). Verified with synthetic data, and with the maintainer's own repositories on macOS.

## Context

The maintainer wants an outline of the functions that a file change added, removed or changed. Names need the complete text of both versions, which only the backend has. On 2026-12-26 the maintainer set the rule: do not infer when it is not clear, because a wrong label hurts the understanding of the code.

## Decision

- **A scanner of our own, in the backend.** It reads one complete version of a file, finds comments, strings and brackets, and then the declarations of functions. It supports Rust, and TypeScript and JavaScript with JSX.
- **Refuse on doubt.** If the scanner meets anything it cannot read with certainty, or a bracket does not match, the file has no outline.
- **Only three labels.** `Added`, `Removed` and `Changed`, each only when its conditions in US-039 hold. Everything else is counted as other changes. There is no `Moved` and no `Renamed`. The outline never says that behavior stayed the same.
- **The diff does not depend on it.** The rows are computed first and stay the same with or without an outline.

2026-12-27, [US-049](../stories/US-049.md): `Changed`, shown as `Modified`, also holds for a function that keeps no line, if no unchanged line is in either declaration and none stands between them in the complete diff. It then cannot have moved past code that stayed. Before, a function of one line, or one that was rewritten completely, had no label. The other conditions are the same.

2026-12-28, [US-055](../stories/US-055.md): in a TypeScript or JavaScript function of more than 40 lines, the scanner also reads the functions directly in its body and the methods of an object that it returns, and again inside these, up to 32 containers. It reads each body with the same code as the file, once. Doubt about one of them skips that one only. If the longer list cannot be sent, or its functions would not be inside each other in the same way in both versions, the list without them is sent.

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

The Lead compared the implementation with the same compiler parsers again, on 11,738 files with 52,435 functions. It missed 151 and refused 3 files. The script reported six differences in Rust. All are functions with a parameter that takes a structure apart, which the script does not read. The Lead read three of them, and the scanner was right.

## Known limits

- A function that was moved to another file is `Removed` in one and `Added` in the other, as in the diff.
- Functions inside Rust functions and inside short TypeScript and JavaScript functions, tests declared as calls, functions in callbacks, conditions, loops and arguments, and methods of objects that are not returned directly belong to what surrounds them.
- A property of a returned object whose arrow function has no braces is not named.
- Macros can create functions that the scanner does not see.
