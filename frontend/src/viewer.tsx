// Keep this import first. The build checks its position.
import "./webrtc";
import { render } from "preact";
import { useLayoutEffect, useMemo, useRef } from "preact/hooks";
import { byteLength, displayBytes, displayText, limits, type Progress, type FileChange, type Comparison, type Session, type Content, type ShownDetail, type ContextReply, type RefreshFailure, type RefreshOutcome } from "./contract";
import { createViewerChannel } from "./channel";
import { facts, metadataNote } from "./facts";
import { changeLabels, FileList, ListButton, type ListState } from "./file-list";
import { PathText } from "./path-text";
import { count, keepLine, TextDiff, unchangedLines, ViewSwitch, type Showing } from "./text-diff";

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

// What each scope allows, in a few words.
const scopeWords: Record<Session["scopes"][number], string> = {
  "session:read": "Read the state of this session",
  "diff:read": "Read the changed files and their differences",
  "context:read": "Show unchanged lines",
  "diff:refresh": "Capture the comparison again",
};

type View = { status: "connecting" | "loading" | "ready" | "closed"; message: string; problem?: boolean; session?: Session; comparison?: Comparison; selected?: string; detail?: ShownDetail };
type Detail = ShownDetail["detail"];

function waitMessage(seconds: number) { return `Many unchanged lines were shown. Wait ${count(seconds)} ${seconds === 1 ? "second" : "seconds"} to show more`; }
function contextMessage({ context }: ContextReply) {
  if (context.kind === "wait") return waitMessage(context.seconds);
  if (context.kind === "unavailable") return "The unchanged lines cannot be shown";
  const [first, last] = [context.rows[0], context.rows[context.rows.length - 1]].map(row => count(row.new!));
  return `Showing ${unchangedLines(context.rows.length)}, ${first === last ? first : `${first} to ${last}`}`;
}
function readyMessage({ listed }: Comparison, outcome?: RefreshOutcome, context?: ContextReply) {
  if (context) return contextMessage(context);
  if (outcome && outcome !== "refreshed") return refreshFailures[outcome];
  if (outcome) return listed ? "Comparison refreshed" : "Comparison refreshed. Changed files not listed";
  return listed ? "Comparison ready" : "Changed files not listed";
}
function loadingMessage(comparison?: Comparison, progress?: Progress, detail?: ShownDetail, refreshing?: boolean, context?: boolean) {
  if (refreshing) return "Refreshing comparison…";
  if (progress) return `Reading changed files… ${count(progress.received)} of ${count(progress.total)}`;
  if (context) return "Reading unchanged lines…";
  if (detail) return "Reading more rows…";
  return comparison ? "Reading file detail…" : "Reading comparison…";
}
function pathLabel(hex: string | null) { return hex === null ? "—" : displayBytes(hex); }
function filePath(file: FileChange) { return pathLabel(file.newPath ?? file.oldPath); }

function Facts({ file }: { file: FileChange }) {
  const found = facts(file);
  return found.length === 0 ? null : <div class="facts">{found.map(({ label, path }) => <p key={label}>{label}{path !== undefined && <> <span class="fact-path"><PathText path={path} /></span></>}</p>)}</div>;
}

// A copy of the whole heading is the shown path, with its written-out
// characters. The folder and the name are separate boxes, so a browser would add
// a line break, or leave out a folder that has no room. Every other copy is left
// to the browser.
function copyPath(event: ClipboardEvent, path: string) {
  const heading = event.currentTarget as HTMLElement;
  const selection = getSelection();
  if (!event.clipboardData || selection?.rangeCount !== 1) return;
  const range = selection.getRangeAt(0);
  // The text of a range is that of the page, also where nothing is drawn.
  if (!heading.contains(range.startContainer) || !heading.contains(range.endContainer) || range.toString() !== path) return;
  event.clipboardData.setData("text/plain", path);
  event.preventDefault();
}

// The folder is shortened before the last part of a path.
function PathHeading({ path }: { path: string }) {
  const at = path.lastIndexOf("/") + 1;
  return <h2 id="selected-path" title={path} aria-label={path} onCopy={event => copyPath(event, path)}>{at > 0 && <span class="path-folder"><PathText path={path.slice(0, at)} /></span>}<span class="path-name"><PathText path={path.slice(at)} /></span></h2>;
}

// A side of a symbolic link, as a path, or the object name of a submodule.
function Reference({ kind, value }: { kind: "symlink" | "gitlink"; value: string | null }) {
  return <dd>{value === null ? "—" : kind === "symlink" ? <PathText path={displayBytes(value)} /> : value}</dd>;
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

type Actions = { choose: (fileId: string) => void; load: () => void; more: () => void } & Pick<Showing, "show" | "wait">;
// The view of text diffs. It lasts as long as the page, for every file.
type Layout = { split: boolean; chooseView: (split: boolean) => void };

function FileDetail({ file, shown, loading, load, more, split, chooseView, ...showing }: { file: FileChange; shown?: ShownDetail; loading: boolean } & Omit<Actions, "choose"> & Pick<Showing, "allowed"> & Layout) {
  const detail = shown?.detail;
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
    <div class="detail-bar">
      <span class={`change-label ${file.change}`}>{changeLabels[file.change]}</span>
      <PathHeading path={filePath(file)} />
      {detail?.kind === "text" && detail.hunks.length > 0 && <ViewSwitch split={split} choose={chooseView} />}
    </div>
    <Facts file={file} />
    <div class="detail-content" id="file-content" ref={content} tabIndex={-1}>
      {!detail ? <div class="notice"><h3>Loading file detail…</h3></div> : detail.kind === "text" ? <TextDiff detail={detail} context={shown?.context} {...showing} loading={loading} more={moreHere} split={split} whole={file.change === "added" || file.change === "deleted"} /> :
        detail.kind === "symlink" || detail.kind === "gitlink" ? <div class="notice">
          <h3>{detail.kind === "symlink" ? "Symbolic link targets" : "Submodule references"}</h3>
          <dl class="reference-values"><dt>Old</dt><Reference kind={detail.kind} value={detail.old} /><dt>New</dt><Reference kind={detail.kind} value={detail.new} /></dl>
        </div> : detail.kind === "closed" ? <ClosedFile detail={detail} loading={loading} load={loadHere} /> :
        detail.kind === "binary" ? <div class="notice"><h3>Binary file</h3><p>No text diff is available for binary content.</p><Contents old={detail.old} next={detail.new} /></div> :
        <div class="notice"><h3>{detail.kind === "unavailable" ? "Diff unavailable" : "Metadata change"}</h3>
          <p>{detail.kind === "unavailable" ? unavailableReasons[detail.reason] : metadataNote(file.change)}</p></div>}
    </div>
  </article>;
}

function Workspace({ view, choose, list, ...actions }: { view: View & { comparison: Comparison }; list: ListState } & Actions & Layout) {
  const { comparison, detail, selected } = view;
  const loading = view.status !== "ready";
  const active = comparison.files.find(file => file.id === selected);
  // An empty list has no button to show it again, so it is not hidden.
  const hidden = list.hidden && comparison.files.length > 0;
  return <div class={hidden ? "workspace list-hidden" : "workspace"} aria-busy={loading}>
    <FileList {...list} hidden={hidden} files={comparison.files} active={active} loading={loading} choose={choose} />
    {active ? <FileDetail key={active.id} file={active} shown={detail?.fileId === active.id ? detail : undefined} loading={loading} allowed={view.session?.scopes.includes("context:read") ?? false} {...actions} /> : <div class="notice empty-detail"><h2>No changes to display</h2></div>}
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

// The same information at any time, which opens over the content.
function Details({ view: { session, comparison } }: { view: View }) {
  return <details class="session-details">
    <summary>Details</summary>
    <dl class="details-panel">
      <dt>Comparison</dt><dd id="comparison">{session?.comparison ?? "–"}</dd>
      <dt>Scopes</dt><dd>{session ? <ul id="scopes">{session.scopes.map(scope => <li key={scope}><code>{scope}</code><span>{scopeWords[scope]}</span></li>)}</ul> : <span id="scopes">–</span>}</dd>
      <dt>Generation</dt><dd id="generation">{comparison?.generation ?? "–"}</dd>
    </dl>
  </details>;
}

function Viewer({ view, read, refresh, list, toggleList, ...actions }: { view: View; read: () => void; refresh: () => void; list: ListState; toggleList: () => void } & Actions & Layout) {
  const title = view.comparison ? displayText(view.comparison.text) : "Comparison";
  return <main class="viewer-shell">
    <header class="viewer-toolbar">
      {view.comparison?.listed && view.comparison.files.length > 0 && <ListButton key="list" hidden={list.hidden} toggle={toggleList} />}
      <h1 id="diff" title={title}>{title}</h1>
      <p id="status" class={`viewer-status${view.problem ? " problem" : ""}`} role="status">{view.message}</p>
      <Details view={view} />
      {view.session?.scopes.includes("diff:refresh") ?
        <button key="refresh" id="refresh" class="read-button" type="button" aria-disabled={view.status !== "ready"} onClick={refresh}>Refresh</button> :
        <button key="read" id="read" class="read-button" type="button" disabled={view.status !== "ready"} onClick={read}>Read again</button>}
    </header>
    {view.comparison && !view.comparison.listed ? <Unlisted total={view.comparison.total} /> : view.comparison ? <Workspace key={`${view.comparison.id}:${view.comparison.generation}`} view={{ ...view, comparison: view.comparison }} list={list} {...actions} /> :
      <div class="notice empty-detail"><h2>{view.status === "closed" ? "Comparison unavailable" : "Waiting for comparison"}</h2></div>}
  </main>;
}

const root = document.getElementById("app")!;
let view: View = { status: "connecting", message: "Connecting to Between…" };
// Side by side needs room for two columns. A later resize does not change it.
let split = window.innerWidth >= 1100;
function chooseView(chosen: boolean) { split = chosen; update(); }
// The list of files: its closed folders, its filter and whether it is hidden.
let closedFolders: ReadonlySet<string> = new Set();
let fileFilter = "";
let listHidden = false;
function toggleFolder(key: string) {
  const next = new Set(closedFolders);
  if (!next.delete(key)) next.add(key);
  closedFolders = next;
  update();
}
function setFilter(filter: string) { fileFilter = filter; update(); }
// The code changes its width, so the first visible line keeps its place.
function toggleList() {
  const scroller = document.querySelector(".file-detail");
  const change = () => { listHidden = !listHidden; update(); };
  if (scroller) keepLine(scroller, change);
  else change();
}
// The seconds of the last wait, while it lasts. It holds for every file.
let wait: number | undefined;
const channel = createViewerChannel({
  loading(session, comparison, selected, progress, detail, refreshing, context) { show({ status: "loading", message: loadingMessage(comparison, progress, detail, refreshing, context), session, comparison, selected, detail }); },
  ready(session, comparison, selected, detail, outcome, context) { show({ status: "ready", message: readyMessage(comparison, outcome, context), problem: outcome !== undefined && outcome !== "refreshed", session, comparison, selected, detail }); },
  waiting(seconds) {
    const ended = seconds === undefined && wait !== undefined && view.status === "ready" && view.message === waitMessage(wait);
    wait = seconds;
    show(ended ? { ...view, message: "More unchanged lines can be shown again" } : view);
  },
  closed(message) { wait = undefined; show({ status: "closed", message }); },
});
// The lines of a diff that stays do not move when others are added to it.
function show(next: View) {
  const same = view.detail && view.detail.fileId === next.detail?.fileId && view.detail.generation === next.detail.generation;
  view = next;
  const scroller = same && document.querySelector(".file-detail");
  if (scroller) keepLine(scroller, update);
  else update();
}
function update() { render(<Viewer view={view} list={{ closed: closedFolders, filter: fileFilter, hidden: listHidden, toggleFolder, setFilter }} toggleList={toggleList} read={channel.readComparison} refresh={channel.refresh} choose={channel.selectFile} load={channel.loadSelected} more={channel.loadMore} show={channel.showLines} wait={wait} split={split} chooseView={chooseView} />, root); }
update();
