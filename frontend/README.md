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

The `check` script independently rebuilds assets in memory and compares exact bytes with the embedded files. Commit generated assets alongside their sources. The browser suite requires the pinned Playwright browsers to be installed separately. To generate initial local visual evidence, run `npm --prefix tests/browser test -- --visual`. It uses headless Chromium at 1280 × 720, device scale 1, light color scheme, and reduced motion. It saves text diff, binary detail, symlink detail and unavailable-backend captures in `test-results/us-016/` after two identical immediate captures. These local images are review evidence; a versioned visual baseline and cross-machine repeatability require a separate stable environment and Lead approval.

## Interim synthetic comparison contract

The existing `diff:read` reply includes the comparison ID, summary text, generation and `files` array. The demo ID selects a fixed fixture after the existing dispatcher authorizes the operation and resource. It never uses repository data. Demo A contains ten synthetic entries. Demo B is an empty comparison. Generation is 1 for both. The viewer selects a file from the already validated response and makes no additional request for local selection.

Every file has a stable selection ID, change kind, nullable old/new raw paths, nullable old/new Git modes and one detail variant. Raw paths and symlink targets are lowercase hexadecimal strings representing bytes. The presentation displays printable ASCII literally, escapes literal backslashes and represents other bytes as `\xNN`. This preserves invalid UTF-8 bytes and prevents invisible path controls from masquerading as visible characters. Valid UTF-8 line text is separate from the LF, CRLF or absent final terminator. UI text escapes backslashes, controls, bidi formatting marks, line/paragraph separators and tabs. JSX text expressions render all repository-like values. Gitlink IDs are 40 hex digits. Binary, metadata and unavailable variants carry explicit states without line hunks. Text hunks carry old/new ranges and ordered context, addition and deletion rows with nullable one-based line numbers.

The host caps the received HTTP response at 256 KiB before JSON decoding and rejects invalid UTF-8. Both host and viewer validate exact field names, recognized values, comparison identity, side and change consistency, unique IDs and paths, and line ranges/terminators. The validator limits the response to 64 files, 128 aggregate hunks, 2,048 aggregate rows, 32,768 as the largest line number, 4,096 UTF-8 bytes per field, 256 KiB aggregate text and 256 KiB serialized response including reserved RPC envelope overhead. The fixed backend fixture is compile-time bounded and the serialized JSON response has a 256 KiB cap. Invalid or oversized replies revoke the viewer and suppress partial data. MessageChannel delivery and JSON decoding can allocate before application-level validation; the browser is responsible for those underlying operations. This is a conservative synthetic-only contract. A real repository integration requires a separate authorized generation-scoped manifest and file-detail contract, cancellation, per-operation bounds, and the open M0/M1 acceptance conditions.

The only new HTTP route is the embedded `/style.css`, allowed by exact path in each page's CSP. The viewer still has an opaque origin, no session credentials and no direct backend request API. The host retains its existing bootstrap, method/resource allowlist, single outstanding request and cancellation rules. The M0 browser navigation and transferable-port limitations remain open.
