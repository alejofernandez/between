# 0038 — Use the current Gitoxide

Status: accepted on 2026-12-28 for [US-059](../stories/US-059.md).

Replaces the versions in [ADR 0007](0007-gitoxide-byte-oriented-reader.md), [ADR 0008](0008-packed-object-reader.md) and [ADR 0012](0012-working-copy-capture.md). The way the crates are used, and the limits, stay.

## Context

The older versions were chosen for Rust 1.85. Between now needs Rust 1.101 ([US-058](../stories/US-058.md)).

## Decision

Pin `gix-hash` 0.29.0, `gix-config` 0.63.0, `gix-ref` 0.70.0, `gix-object` 0.67.0, `gix-zlib` 0.4.1, `gix-pack` 0.78.0 and `gix-ignore` 0.25.0, with default features disabled and the same features as before.

Gitoxide now reads some input differently. Where the adapter can keep the refusals, it does:

- A configuration file with a vertical tab, a form feed or a carriage return that does not end a line is refused. Gitoxide reads these as spaces now. It refused many such files before, but not all of them: one with such a byte in a comment or inside a value was accepted and is now refused.
- A boolean that has a digit must be a decimal number. Gitoxide also reads hexadecimal, octal and binary numbers and the suffixes `k`, `m` and `g` now.

The other differences are accepted:

- A key without `=` that is followed by anything on its line, such as a comment, makes the file invalid. Git does the same.
- A value loses the spaces at its start also after a line continuation or an empty pair of quotes, as in Git. An older version kept them, so a value that was invalid can be valid now.
- In ignore rules, `[[:space:]]` also matches tab, newline and carriage return, and `[[:blank:]]` matches only space and tab. Git 2.54.0 does the same. Only names that contain those characters are affected. The matcher is inside Gitoxide, so the adapter cannot keep the old result without rewriting patterns.

## Security

- The SHA-1 implementation with collision detection changes from `sha1-checked` (RustCrypto) to `sha1dc`, a crate of one author, first published in September 2026. `gix-hash` 0.29 has no other choice. It uses `unsafe` processor instructions. A detected collision is still an error. On 4,500 random inputs it gave the same digests as `sha1-checked`, and it detected the collisions in that crate's SHAttered and SHA-mbles test files.
- Hexadecimal parsing moves to `faster-hex` 2.2.0. It accepted and decoded the same 3 million random inputs as 0.10.1.
- Between applies delta instructions itself, so changes of Gitoxide's delta code do not apply.
- No feature for commands, filters, credentials, network or signatures is enabled. The crates still have functions that open files by path or read the environment. Between does not call them.

## Dependencies

The macOS normal/build graph has 84 packages including Between, before 97. New names are `sha1dc`, `gix-macros`, `gix-parallel`, and second versions of `lock_api`, `parking_lot` and `parking_lot_core`, all MIT or Apache-2.0. `heapless`, with its nine advisories, is gone. On 2026-12-28 the OSV database listed no advisory for the new `Cargo.lock`.

## Verification

[US-059](../stories/US-059.md) records the results.
