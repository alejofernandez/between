# 0017 — Synthetic diff viewer

Status: viewer implemented for `--demo`. [ADR 0018](0018-computed-synthetic-diff-contract.md) replaces the initial fixed comparison response with computed manifest and selected-detail reads. The original implementation evidence below describes US-016. Real-data browser acceptance remains open.

## Decision

Use the selected Preact viewer with a small, shared TypeScript comparison validator and an independent viewer channel. Bundle the host and viewer as separate classic scripts, alongside one static stylesheet. Rust embeds the generated assets. The host contains zero frontend runtime packages. The viewer contains Preact and its MIT license notice. TypeScript, esbuild and the separate browser harness are development tools. An exact rebuild check detects stale embedded assets without requiring Node for Cargo builds.

The existing authenticated synthetic `diff:read` operation returns a fixed generation and a bounded list of changed entries after the dispatcher checks the session, scope and comparison. Local file selection uses only the validated response. It needs no additional operation. The fixture models the internal diff engine's text hunks, modes, paths, binary content, symbolic link targets, gitlink references and unavailable states. The [developer guide](../../frontend/README.md) records the interim contract and build commands.

## Controls and limits

- Keep the existing opaque iframe and host-mediated channel. Add `/style.css` to each page's CSP by exact local path. Keep the existing script paths, deny-by-default policy and backend request rules. No repository-derived URL, stylesheet, markup or executable attribute is generated.
- The backend response and host HTTP read are capped at 256 KiB. Both host and viewer validate the shape, request comparison, IDs, paths, tags, line ranges and side consistency. The synthetic validator permits at most 64 files, 128 hunks, 2,048 rows, 32,768 as the largest line number and 4,096 UTF-8 bytes per field. Aggregate text and the serialized response are bounded. Failure closes the relevant viewer channel or removes the viewer and suppresses partial comparison data.
- Paths and symbolic link targets are hexadecimal byte strings. Render printable ASCII directly, double literal backslashes and escape other bytes as `\xNN`. Render text lines with escaped controls, bidi formatting marks, tabs and literal backslashes. Preserve LF, CRLF and missing final newline as separate data. Preact text expressions display repository-like values.
- Keep selection within the same comparison and generation on a valid reread. A new generation remounts the workspace. A terminal failure clears the comparison. The read-again button requests the existing synthetic read; it does not refresh repository data.

## Evidence and limits

See [US-016](../stories/US-016.md) for the reviewed check results. The actual compiled demo passed ordinary browser rendering, selection, text representation and lifecycle checks in Chromium, Firefox and WebKit. Local visual captures of unified, binary, symbolic link and backend-unavailable states matched immediate repeat captures and were inspected. Versioned visual baselines require a reproducible environment and review.

Generated assets measure 7,981 bytes for the host, 25,737 for the viewer and 5,875 for CSS. The implementer measured gzip sizes of 3,239, 10,404 and 1,664 bytes. The integrated build produced identical raw assets and measured 3,258, 10,478 and 1,669 gzip bytes using the local Node version. The build contains no imports at runtime. The static demo uses only synthetic content and has no Cargo dependency additions.

The browser can allocate while decoding JSON and cloning messages before validation. Large real diffs, full text representation fidelity, accessibility and long-session performance require additional evidence. The real-data API must provide authorized generation-scoped manifest and file-detail reads, with backend cancellation and limits. M0 navigation and transferable-port risks and the other [M1 acceptance conditions](../../tests/M1_ACCEPTANCE.md) remain open before real repository data can be displayed.

## Change of the rule for line text (US-042)

The rule above, to render text lines with escaped tabs and literal backslashes, is replaced. A backslash in line text is shown once, and a tab is a real tab, with an arrow that the style sheet draws. Controls, bidi formatting marks and line and paragraph separators are still written as `\u{…}` and never reach the page. Because a doubled backslash no longer tells them apart from the same characters typed in the code, each written-out character now has an element of its own, with a dashed outline and a title that names it. Copying such a line gives the written-out form. A copied tab or backslash is the one of the file.

Paths, link targets, names of functions and the title keep the earlier rules. The elements are created by the viewer from fixed names. Repository text is still only rendered through text expressions.

Open limits: the outline and color do not change what a screen reader says for a written-out character compared with the same characters typed. Copying was checked by reading the selection in Chromium, Firefox and WebKit, not through the system clipboard.

## Change of the rule for names (US-045, 2026-12-26)

The rule above, to show paths and symbolic link targets as printable ASCII with every other byte as `\xNN`, is replaced. It made international names unreadable. Valid UTF-8 is now shown as written, without normalization. Bytes that are not valid UTF-8 are still written as `\xNN`, and a literal backslash is still doubled. Characters that cannot be seen or look like an ordinary space are written as `\u{…}`, as are combining marks that have no character to join or follow four others. The title and the names of functions use the same set of characters. Line text is unchanged. A file is still identified by its bytes.

The old rule also made look-alike letters visible. In its place, the viewer says when a rename changes only the composition of a name, and when one word of a path mixes Latin letters with Cyrillic or Greek ones. Each part of a path is isolated against reordering. The [developer guide](../../frontend/README.md#names) has the details.

Open limits: words completely in another script, digits, full-width letters and other look-alikes are not detected. Two files or folders whose names differ only in composition look the same and get no sentence, unless the comparison pairs them as a rename. The character classes depend on the Unicode tables of the browser. Hidden characters in line text beyond the earlier set are not written out.
