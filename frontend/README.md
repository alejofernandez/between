# Synthetic viewer developer guide

The standalone demo uses Preact 11.3.0, TypeScript 5.9.3 and esbuild 0.27.2. The Preact dependency is bundled in the viewer only. The host and viewer share the runtime comparison validator without sharing authority or UI state. The embedded JavaScript includes the Preact MIT license. Rust embeds the generated `src/web/host.js`, `src/web/viewer.js` and `src/web/style.css`; Cargo builds require neither Node nor network access.

## Build and verification

Run from the repository root with Node and npm installed:

```sh
npm --prefix frontend ci --ignore-scripts --no-audit --no-fund
npm --prefix frontend run typecheck
npm --prefix frontend run build
npm --prefix frontend run check
npm --prefix frontend test
./scripts/verify.sh
npm --prefix tests/browser ci --ignore-scripts --no-audit --no-fund
npm --prefix tests/browser run unit
npm --prefix tests/browser test
```

The `check` script independently rebuilds assets in memory and compares exact bytes with the embedded files. Commit generated assets alongside their sources. The browser suite requires the pinned Playwright browsers to be installed separately. To generate initial local visual evidence, run `npm --prefix tests/browser test -- --visual`. It uses headless Chromium at 1280 × 720, device scale 1, light color scheme, and reduced motion. It saves text diff, binary detail, symlink detail and unavailable-backend captures in `test-results/us-017/`, and 2,000 file list and unlisted captures in `test-results/us-022/`, and closed and opened file captures in `test-results/us-024/`, after two identical immediate captures. These local images are review evidence; a versioned visual baseline and cross-machine repeatability require a separate stable environment and Lead approval.

## Computed synthetic comparison contract (RPC version 4)

The standalone `--demo` constructs fixed, sorted base/target captured entries before issuing a ticket. It uses no repository or filesystem reads. Demo A produces 14 changed files, including one empty-file addition, one oversized detail and three closed files: a lockfile, a large table and a table above 4 MiB. The large tables are generated at startup. Demo B is an empty comparison. Both have an immutable generation of 1. Fixed synthetic object IDs represent identity within these trusted inputs. The previous hand-authored response fixture is used only by frontend unit tests.

All requests have `v: 4`, a positive JavaScript-safe integer `id`, and `op` and `resource` fields. The exact additional fields are listed below. No extra or missing keys are accepted. The iframe bootstrap retains its existing version 1 lifecycle. Responses use `{v: 4, id, result}` and correlate to the request ID.

| Method | Resource | Additional fields | Result |
| --- | --- | --- | --- |
| `session:read` | `null` | None | `{comparison, generation, scopes}` |
| `diff:manifest` | Comparison ID | `generation`, `after` | `{id, text, generation, listed, total, after, files}` |
| `diff:detail` | Comparison ID | `generation`, `fileId`, `open` | `{id, generation, fileId, detail}` |

Both diff methods use the existing `diff:read` scope. File IDs (`f1` through `f2000`) are one-based positions in the whole deterministic list for that comparison generation, not in a page. They grant no authority on their own. The exact comparison and generation must match the authenticated session. The list contains only each changed file's selection ID, change kind, nullable old/new raw paths, nullable old/new Git modes and `closed`, its closed reason or `null`. Detail is independently computed by the same `DiffManifest` algorithms for the selected file, without encoding the list first.

### Closed files

A file whose detail needs content can be closed. The first reason that applies is used: `lockfile` (a regular file with one of the exact built-in names in `src/diff.rs`), `large` (a side above 512 KiB) or `deferred` (a side did not fit in the 64 MiB of content that a comparison retains). Nothing in a repository can change this rule.

- `open: false` on a closed file returns `{kind: "closed", reason, old, new, openable}` without a repository read. `old` and `new` are `{size, oid}`, or `null` for an absent side. `openable` is false when a side is above 4 MiB. The size of a Git object is the one that its header declares; it is verified only when the object is loaded.
- `open: true` is accepted only for a closed, openable file. It reads the missing sides again within three seconds, computes the ordinary detail and then discards the content. A Git object is read by its recorded ID. A working file is opened again under the checks of the capture, and its bytes must have the recorded ID.
- `unavailable` carries a `reason`: `limit` (a limit or deadline was exceeded), `changed` (the working file no longer matches the comparison or cannot be opened safely) or `unreadable` (a Git object is missing, malformed or does not match its ID). Only `open: true` can return the last two.

The host permits `open: true` only for a listed closed file. Host and viewer require a `closed` reply exactly for `open: false` on a closed file, with the listed reason and with sizes that agree with it, unless the detail is unavailable. The viewer first selects a file that is not closed, if there is one. `Read again` returns an opened file to its closed description.

### Paged file list

`after` is the number of files already received, from 0 to 1,999. `total` is the true number of changed files, up to 65,536 (32,768 on each side).

- `listed: true`: the comparison can be listed. `after` echoes the request and `files` holds the next consecutive entries, as many as fit in one response. A page has at least one entry unless `total` is 0. The page is final when `after + files.length === total`.
- `listed: false`: there are more than 2,000 changed files, or their hexadecimal old and new paths exceed 2 MiB in total. `files` is empty and `after` is 0. This is a normal result. It renews idle time, and every detail request for that comparison is denied.

An `after` equal to or above `total` is denied, except 0 for an empty comparison. A non-zero `after` for an unlisted comparison is denied. Page boundaries are computed with the longest request ID, so they do not depend on the current one. Every page repeats the authentication, scope, comparison, generation, permit, cancellation and delivery checks.

The host and viewer each assemble the pages with the same code in `contract.ts`, keeping separate state. They require contiguous `after` values, constant `id`, `text`, `generation`, `listed` and `total`, sequential IDs, no repeated old or new path and the 2,000 file and 2 MiB limits. Any mismatch closes the session. The host permits a list request only for `after: 0` or the exact next position, and a detail request only after the list is complete. A new `after: 0` request or `session:read` discards the assembled list.

The viewer requests pages one after another and shows `Reading changed files… N of M`. It shows the list only when complete, then fetches the first file that is not closed (or the first file, if all are) and subsequently only the selected detail. For an unlisted comparison it shows the total and the limits, and `Read again` stays available. During a pending detail read the UI displays a loading state and ignores other selections; the file buttons use `aria-disabled`, so the list keeps its focus and scroll position. A same-generation reread keeps a valid selection; a new generation resets it. Terminal failure clears data.

Raw paths and symlink targets use lowercase hexadecimal bytes. The presentation displays printable ASCII literally, escapes literal backslashes and represents other bytes as `\xNN`. Valid UTF-8 line text is separate from the LF, CRLF or absent final terminator. UI text escapes backslashes, controls, bidi formatting marks, line/paragraph separators and tabs. JSX text expressions render all repository-like values. Gitlink IDs are 40 hex digits. Binary, metadata, closed and unavailable variants carry explicit states without line hunks. A binary detail has `old` and `new` like a closed one. Text hunks carry old/new ranges and ordered context, addition and deletion rows with nullable one-based line numbers. Empty additions/deletions can have zero hunks.

The host caps the received HTTP response at 256 KiB before JSON decoding and rejects invalid UTF-8. Both host and viewer validate exact field names, recognized values, comparison identity, generation, selection ID, side/change consistency, unique IDs and paths, and line ranges/terminators, including the complete serialized RPC envelope. The backend permits 2,000 listed files, 2 MiB of hexadecimal paths in a list, 128 hunks and 2,048 rows in a detail, 32,768 as the largest line number, 8,192 hexadecimal bytes per path (4,096 raw bytes), 4,096 UTF-8 bytes per other field, 256 KiB aggregate text in a detail and 256 KiB for each complete page or detail response. A capped writer counts exact JSON output bytes, including escaping, and returns a complete response or an error. Conversion also checks cancellation and an overall cooperative deadline of 4.5 seconds, which leaves the host time to receive an unavailable result before its own five-second limit. The engine retains its independent work/time limits. A known file whose detail exceeds an engine or wire limit returns a correlated unavailable state, suppresses partial content and does not renew idle time. The list remains usable. Unknown selections, denied or stale requests, and malformed, mismatched or oversized replies fail closed. Browser message cloning and parsing can allocate before application-level validation.

The immutable demo authorization and lifecycle checks precede work reservation. A single nonblocking permit limits active diff and serialization work. A blocking worker executes off the HTTP runtime, checks cancellation and session validity after computation, and the transport checks validity again immediately before returning a response. Completion observed before expiry may still be delivered in flight. Failed or denied operations do not extend idle time. The synthetic session manager retains its existing internal API, and the repository-backed manager remains unchanged and is not exposed through the transport.

The opaque iframe, dedicated host channel, credential routing, exact CSP paths and static routes are unchanged. The host checks list and detail requests against its independently validated session and assembled list and the viewer correlates replies to its own pending request. This is a conservative synthetic-only contract. Real-data wiring and the open M0/M1 acceptance conditions, including browser navigation and transferable-port limitations, remain pending. Windows and Linux execution and builds were not verified in this story. Captured entry types and the pure diff computation now build independently of Unix repository access. The existing pinned `gix-hash` component is available on all targets for the pure model, with the remaining repository dependencies still Unix-specific.
