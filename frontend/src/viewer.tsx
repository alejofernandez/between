// Keep this import first. The build checks its position.
import "./webrtc";
import { render } from "preact";
import { useLayoutEffect, useMemo, useRef } from "preact/hooks";
import { byteLength, displayBytes, displayText, limits, type Progress, type FileChange, type Comparison, type Session, type Row, type Cut, type JoinedHunk, type JoinedText, type Content, type ShownDetail, type RefreshFailure, type RefreshOutcome } from "./contract";
import { createViewerChannel } from "./channel";

const labels = { added: "Added", deleted: "Deleted", modified: "Modified", renamed: "Renamed", "mode-changed": "Mode changed", "type-changed": "Type changed" } as const;
const rowMarks = { context: " ", addition: "+", deletion: "−" } as const;
const modeLabels = { "100644": "Regular file", "100755": "Executable file", "120000": "Symbolic link", "160000": "Submodule" } as const;

const closedLabels = { lockfile: "Lockfile", large: "Large file", deferred: "Not loaded" } as const;
const closedReasons = {
  lockfile: "Lockfiles are not loaded automatically.",
  large: `Files above ${limits.largeBytes / 1024} KiB are not loaded automatically.`,
  deferred: "This comparison reached its limit for loaded content before this file.",
} as const;
const unavailableReasons = {
  limit: "This file’s diff exceeds the limits for reading or displaying one file.",
  changed: "The working file no longer matches this comparison, or it cannot be read safely.",
  unreadable: "A Git object of this file is missing, damaged or does not match its ID.",
} as const;

const refreshFailures: Record<RefreshFailure, string> = {
  changed: "Files changed while they were read, or cannot be read safely, so the earlier comparison is still shown.",
  limit: "The comparison now exceeds a size, count or time limit, so the earlier comparison is still shown.",
  unsupported: "The repository is in a state that Between does not support, such as unresolved conflicts, so the earlier comparison is still shown.",
  unreadable: "Git data is missing or damaged, so the earlier comparison is still shown.",
};

type View = { status: "connecting" | "loading" | "ready" | "closed"; message: string; problem?: boolean; session?: Session; comparison?: Comparison; selected?: string; detail?: ShownDetail };
type Detail = ShownDetail["detail"];

function count(value: number) { return value.toLocaleString("en-US"); }
function readyMessage({ listed }: Comparison, outcome?: RefreshOutcome) {
  if (outcome && outcome !== "refreshed") return refreshFailures[outcome];
  if (outcome) return listed ? "Comparison refreshed" : "Comparison refreshed. Changed files not listed";
  return listed ? "Comparison ready" : "Changed files not listed";
}
function loadingMessage(comparison?: Comparison, progress?: Progress, detail?: ShownDetail, refreshing?: boolean) {
  if (refreshing) return "Refreshing comparison…";
  if (progress) return `Reading changed files… ${count(progress.received)} of ${count(progress.total)}`;
  if (detail) return "Reading more rows…";
  return comparison ? "Reading file detail…" : "Reading comparison…";
}
function pathLabel(hex: string | null) { return hex === null ? "—" : displayBytes(hex); }
function filePath(file: FileChange) { return pathLabel(file.newPath ?? file.oldPath); }
function modeLabel(mode: FileChange["oldMode"]) { return mode === null ? "—" : `${modeLabels[mode]} (${mode})`; }

function CutLabel({ cut, text }: { cut: Cut; text: string }) {
  const missing = cut.before + cut.after;
  return <span class="line-cut">Shortened: {count(missing)} of {count(missing + byteLength(text))} bytes not shown</span>;
}

// The rows of one page. A loaded page never changes, so it is rendered once.
function Rows({ rows }: { rows: Row[] }) {
  return useMemo(() => <>{rows.map(row => <div key={`${row.old ?? "-"}:${row.new ?? "-"}`} role="row" class={`diff-row ${row.kind}`}>
    <span role="cell" class="line-number old-number">{row.old ?? ""}</span>
    <span role="cell" class="line-number new-number">{row.new ?? ""}</span>
    <span role="cell" class="line-mark" aria-label={row.kind}>{rowMarks[row.kind]}</span>
    <code role="cell" class="line-text">{row.cut && <CutLabel cut={row.cut} text={row.text} />}{row.cut && row.cut.before > 0 && <span class="line-gap">…</span>}{displayText(row.text)}{row.cut && row.cut.after > 0 && <span class="line-gap">…</span>}{row.ending !== "lf" && <span class="line-ending">{row.ending === "crlf" ? " CRLF" : " No newline"}</span>}</code>
  </div>)}</>, [rows]);
}

function TextHunk({ hunk }: { hunk: JoinedHunk }) {
  return <section class="hunk" aria-label="Diff hunk">
    <h3 class="hunk-header">@@ -{hunk.oldStart},{hunk.oldCount} +{hunk.newStart},{hunk.newCount} @@</h3>
    <div class="hunk-rows" role="table" aria-label="Unified diff lines">
      {hunk.pieces.map((rows, index) => <Rows key={index} rows={rows} />)}
    </div>
  </section>;
}

// Hunks are only added at the end, so their position identifies them. The start
// of a hunk can change when its next rows arrive.
function TextDiff({ detail, loading, more }: { detail: JoinedText; loading: boolean; more: () => void }) {
  if (detail.hunks.length === 0) return <div class="notice"><h3>Empty file</h3><p>No text lines to display.</p></div>;
  return <>
    {detail.hunks.map((hunk, index) => <TextHunk key={index} hunk={hunk} />)}
    {detail.received < detail.total && <div class="more-rows">
      <p id="rows-shown">Showing {count(detail.received)} of {count(detail.total)} rows</p>
      <button id="more" class="read-button" type="button" aria-describedby="rows-shown" aria-disabled={loading} onClick={more}>Show more</button>
    </div>}
  </>;
}

function Contents({ old, next }: { old: Content | null; next: Content | null }) {
  const value = (content: Content | null) => content === null ? <dd>—</dd> :
    <dd>{count(content.size)} bytes<br />{content.oid}</dd>;
  return <dl class="reference-values"><dt>Old</dt>{value(old)}<dt>New</dt>{value(next)}</dl>;
}

function ClosedFile({ detail, loading, load }: { detail: Extract<Detail, { kind: "closed" }>; loading: boolean; load: () => void }) {
  return <div class="notice" id="closed-file">
    <h3>Diff not loaded</h3>
    <p>{closedReasons[detail.reason]}</p>
    <Contents old={detail.old} next={detail.new} />
    <p>Each size is the one recorded for this comparison.</p>
    {detail.openable ? <button id="load" class="read-button" type="button" aria-disabled={loading} onClick={load}>Load diff</button> :
      <p>This file is above the {limits.openBytes / (1024 * 1024)} MiB limit, so its diff cannot be loaded.</p>}
  </div>;
}

type Actions = { choose: (fileId: string) => void; load: () => void; more: () => void };

function FileDetail({ file, detail, loading, load, more }: { file: FileChange; detail?: Detail; loading: boolean } & Pick<Actions, "load" | "more">) {
  const content = useRef<HTMLDivElement>(null);
  // The button disappears while the diff is read, so keep the focus in its place.
  const loadHere = () => { if (loading) return; content.current?.focus(); load(); };
  // "Show more" keeps the focus until the last page arrives and removes it.
  const asked = useRef(false);
  const moreHere = () => { if (loading) return; asked.current = true; more(); };
  useLayoutEffect(() => {
    if (asked.current && document.activeElement === document.body) content.current?.focus({ preventScroll: true });
    asked.current = false;
  }, [detail]);
  return <article class="file-detail" aria-label="Selected file detail">
    <div class="detail-heading">
      <span class={`change-label ${file.change}`}>{labels[file.change]}</span>
      <h2 id="selected-path">{filePath(file)}</h2>
      <dl class="metadata">
        <div><dt>Old path</dt><dd>{pathLabel(file.oldPath)}</dd></div>
        <div><dt>New path</dt><dd>{pathLabel(file.newPath)}</dd></div>
        <div><dt>Old mode</dt><dd>{modeLabel(file.oldMode)}</dd></div>
        <div><dt>New mode</dt><dd>{modeLabel(file.newMode)}</dd></div>
      </dl>
    </div>
    <div class="detail-content" id="file-content" ref={content} tabIndex={-1}>
      {!detail ? <div class="notice"><h3>Loading file detail…</h3></div> : detail.kind === "text" ? <TextDiff detail={detail} loading={loading} more={moreHere} /> :
        detail.kind === "symlink" || detail.kind === "gitlink" ? <div class="notice">
          <h3>{detail.kind === "symlink" ? "Symbolic link targets" : "Submodule references"}</h3>
          <dl class="reference-values"><dt>Old</dt><dd>{detail.old === null ? "—" : detail.kind === "symlink" ? displayBytes(detail.old) : detail.old}</dd><dt>New</dt><dd>{detail.new === null ? "—" : detail.kind === "symlink" ? displayBytes(detail.new) : detail.new}</dd></dl>
        </div> : detail.kind === "closed" ? <ClosedFile detail={detail} loading={loading} load={loadHere} /> :
        detail.kind === "binary" ? <div class="notice"><h3>Binary file</h3><p>No text diff is available for binary content.</p><Contents old={detail.old} next={detail.new} /></div> :
        <div class="notice"><h3>{detail.kind === "unavailable" ? "Diff unavailable" : "Metadata change"}</h3>
          <p>{detail.kind === "unavailable" ? unavailableReasons[detail.reason] : "Inspect the old and new paths and modes above."}</p></div>}
    </div>
  </article>;
}

function Workspace({ view, choose, load, more }: { view: View & { comparison: Comparison } } & Actions) {
  const { comparison, detail, selected } = view;
  const loading = view.status !== "ready";
  const active = comparison.files.find(file => file.id === selected);
  return <div class="workspace" aria-busy={loading}>
    <nav class="file-panel" aria-label="Changed files">
      <h2>Changed files <span>{comparison.files.length}</span></h2>
      <ul class="file-list">{comparison.files.map(file => <li key={file.id}>
        <button type="button" class="file-button" data-file-id={file.id} aria-pressed={file === active} aria-disabled={loading} onClick={() => choose(file.id)}>
          <span class={`file-indicator ${file.change}`} aria-hidden="true">{labels[file.change][0]}</span>
          <span class="file-caption"><span class="file-path">{filePath(file)}</span><span class="file-kind">{labels[file.change]}{file.closed && ` · ${closedLabels[file.closed]}`}</span></span>
        </button>
      </li>)}</ul>
      {comparison.files.length === 0 && <p class="empty-list">No changed files.</p>}
    </nav>
    {active ? <FileDetail key={active.id} file={active} detail={detail?.fileId === active.id ? detail.detail : undefined} loading={loading} load={load} more={more} /> : <div class="notice empty-detail"><h2>No changes to display</h2></div>}
  </div>;
}

// An unlisted comparison has changes, so it must not look like an empty one.
function Unlisted({ total }: { total: number }) {
  return <div class="notice empty-detail" id="unlisted">
    <h2>Too many changes to list</h2>
    <p>This comparison has {count(total)} changed files. Between can list up to {count(limits.files)} changed files, with up to {limits.pathBytes / (1024 * 1024)} MiB of encoded path data.</p>
    <p>No files are shown. The session is still connected.</p>
  </div>;
}

function Viewer({ view, read, refresh, ...actions }: { view: View; read: () => void; refresh: () => void } & Actions) {
  return <main class="viewer-shell">
    <header class="viewer-toolbar">
      <div><h1 id="diff">{view.comparison ? displayText(view.comparison.text) : "Comparison"}</h1>
        <div class="session-meta"><span>Comparison <strong id="comparison">{view.session?.comparison ?? "—"}</strong></span><span>Scopes <strong id="scopes">{view.session?.scopes.join(", ") ?? "—"}</strong></span>{view.comparison && <span>Generation <strong>{view.comparison.generation}</strong></span>}</div>
      </div>
      {view.session?.scopes.includes("diff:refresh") ?
        <button key="refresh" id="refresh" class="read-button" type="button" aria-disabled={view.status !== "ready"} onClick={refresh}>Refresh</button> :
        <button key="read" id="read" class="read-button" type="button" disabled={view.status !== "ready"} onClick={read}>Read again</button>}
    </header>
    <p id="status" class={`viewer-status${view.problem ? " problem" : ""}`} role="status">{view.message}</p>
    {view.comparison && !view.comparison.listed ? <Unlisted total={view.comparison.total} /> : view.comparison ? <Workspace key={`${view.comparison.id}:${view.comparison.generation}`} view={{ ...view, comparison: view.comparison }} {...actions} /> :
      <div class="notice empty-detail"><h2>{view.status === "closed" ? "Comparison unavailable" : "Waiting for comparison"}</h2></div>}
  </main>;
}

const root = document.getElementById("app")!;
let view: View = { status: "connecting", message: "Connecting to Between…" };
const channel = createViewerChannel({
  loading(session, comparison, selected, progress, detail, refreshing) { view = { status: "loading", message: loadingMessage(comparison, progress, detail, refreshing), session, comparison, selected, detail }; update(); },
  ready(session, comparison, selected, detail, outcome) { view = { status: "ready", message: readyMessage(comparison, outcome), problem: outcome !== undefined && outcome !== "refreshed", session, comparison, selected, detail }; update(); },
  closed(message) { view = { status: "closed", message }; update(); },
});
function update() { render(<Viewer view={view} read={channel.readComparison} refresh={channel.refresh} choose={channel.selectFile} load={channel.loadSelected} more={channel.loadMore} />, root); }
update();
