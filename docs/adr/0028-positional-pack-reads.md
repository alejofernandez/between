# 0028 — Read packs by position

Status: implemented and verified on macOS with synthetic repositories.

Supersedes the capture, retention and limit rules in [ADR 0008](0008-packed-object-reader.md), and the work budget in [ADR 0009](0009-committed-revision-resolution.md) and [ADR 0010](0010-committed-tree-capture.md).

## Context

The reader loaded each selected pack completely into memory. A pack above 64 MiB therefore failed the whole comparison, however small the change was. Measurement found two related causes in everyday repositories: `packed-refs` was parsed again for every object, and each member of a delta chain was rebuilt from the base again.

## Decision

- **Positional reads.** Open a pack once per operation through the authorized directory, then read only its header, its trailer and the entries that are needed. There is no pack size limit.
- **Integrity from content.** The index checksum, the pack's header and trailer, the CRC32 of each entry used and the object hash of every rebuilt member must match. Damage in unused entries is not noticed.
- **Compact index.** Keep the raw verified index and four bytes per object for the order of offsets.
- **Linear chains.** Rebuild from the base upwards, applying each delta once in Between's own bounds-checked safe Rust. Gitoxide offers no public function for this step.
- **Metadata once per operation.** `config`, `config.worktree` and `packed-refs` are read again only when their identity, size or times change. Checks for alternates and replacement refs still run on every lookup.

## Limits

| Resource | Limit |
| --- | --- |
| One index / all indices | 64 MiB (about 2.4 million objects) / 96 MiB |
| Pack and index pairs | 64 |
| Delta chain | 64 steps |
| `packed-refs` | 8 MiB |
| File bytes read per comparison | 512 MiB |
| Inflated and rebuilt bytes per comparison | 3 GiB |

The last value replaces 512 MiB. It bounds processing time, not memory, together with the 30 second deadline.

## Evidence

Release build on the Lead's machine. The first six repositories come from the Implementer's measurements, the last two from the Lead's.

| Repository | Before | After |
| --- | --- | --- |
| 407 MiB pack, 559,451 objects, 1,915 files changed | Failed | 0.91 s, 38 MB peak |
| Unrelated 80 MiB binary, 591 changed | Failed | 0.35 s, 9 MB |
| 5,000 tags, 1,328 changed | Failed after 2 s | 0.63 s, 16 MB |
| One tag, 1,328 changed | 0.73 s, 37 MB | 0.64 s, 15 MB |
| 400 KiB file at delta depth 49 | Failed | 0.04 s, 3 MB |
| 60 MiB pack, 1,729 changed | 0.94 s, 86 MB | 0.87 s, 20 MB |
| 300 files of 60 KB, changed in 40 commits | Failed | 1.2 s, 41 MB |
| 100 files of 450 KB, changed in 50 commits | Failed | 2.8 s, 74 MB |

[US-027](../stories/US-027.md) records the comparisons with Git and the mutation tests.

## Known limits

- A repack that removes files while they are being listed can end in an explicit error. No wrong content was returned.
- Delta instructions above 4 MiB for one entry still fail the whole operation.
- An oversized entry's header is not verified. Its object is only shown as unavailable.
- An in-place metadata edit of the same size within the filesystem's timestamp resolution is not noticed.
- Not tested: Linux, a real pack above 4 GiB (a sparse file and forced 64-bit offsets were), and a process limited to 256 open files.
- Multi-pack indices, thin packs, index version 1 and SHA-256 remain unsupported or ignored as before.
