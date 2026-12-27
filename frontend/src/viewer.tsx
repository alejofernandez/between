// Keep this import first. The build checks its position.
import "./webrtc";
import { render } from "preact";
import { useState } from "preact/hooks";
import { displayText, limits, type Progress, type Comparison, type Session, type ShownDetail, type ContextReply, type RefreshFailure, type RefreshOutcome } from "./contract";
import { createViewerChannel } from "./channel";
import { FileDetail, type CardActions } from "./file-card";
import { FileList, ListButton, type ListState } from "./file-list";
import { count, keepLine, unchangedLines, ViewSwitch } from "./text-diff";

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
type Actions = { choose: (fileId: string) => void } & CardActions;
// The view of text diffs. It lasts as long as the page, for every file.
type Layout = { split: boolean; chooseView: (split: boolean) => void };

function Workspace({ view, choose, list, ...actions }: { view: View & { comparison: Comparison }; list: ListState; split: boolean } & Actions) {
  const { comparison, detail, selected } = view;
  const loading = view.status !== "ready";
  const active = comparison.files.find(file => file.id === selected);
  // The collapsed files. It lasts as long as this list of files does.
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(new Set());
  const expand = (fileId: string) => setCollapsed(files => new Set([...files].filter(id => id !== fileId)));
  const chooseAndExpand = (fileId: string) => {
    if (!loading) expand(fileId);
    choose(fileId);
  };
  // An empty list has no button to show it again, so it is not hidden.
  const hidden = list.hidden && comparison.files.length > 0;
  return <div class={hidden ? "workspace list-hidden" : "workspace"} aria-busy={loading}>
    <FileList {...list} hidden={hidden} files={comparison.files} active={active} loading={loading} choose={chooseAndExpand} />
    {active ? <div class="file-detail">
      <FileDetail key={active.id} file={active} shown={detail?.fileId === active.id ? detail : undefined} collapsed={collapsed.has(active.id)}
        fold={() => collapsed.has(active.id) ? expand(active.id) : setCollapsed(new Set([...collapsed, active.id]))}
        loading={loading} allowed={view.session?.scopes.includes("context:read") ?? false} {...actions} />
    </div> : <div class="notice empty-detail"><h2>No changes to display</h2></div>}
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

function Viewer({ view, read, refresh, list, toggleList, split, chooseView, ...actions }: { view: View; read: () => void; refresh: () => void; list: ListState; toggleList: () => void } & Actions & Layout) {
  const title = view.comparison ? displayText(view.comparison.text) : "Comparison";
  return <main class="viewer-shell">
    <header class="viewer-toolbar">
      {view.comparison?.listed && view.comparison.files.length > 0 && <ListButton key="list" hidden={list.hidden} toggle={toggleList} />}
      <h1 id="diff" title={title}>{title}</h1>
      <p id="status" class={`viewer-status${view.problem ? " problem" : ""}`} role="status">{view.message}</p>
      {view.comparison?.listed && view.comparison.files.length > 0 && <ViewSwitch key="view" split={split} choose={chooseView} />}
      <Details view={view} />
      {view.session?.scopes.includes("diff:refresh") ?
        <button key="refresh" id="refresh" class="read-button" type="button" aria-disabled={view.status !== "ready"} onClick={refresh}>Refresh</button> :
        <button key="read" id="read" class="read-button" type="button" disabled={view.status !== "ready"} onClick={read}>Read again</button>}
    </header>
    {view.comparison && !view.comparison.listed ? <Unlisted total={view.comparison.total} /> : view.comparison ? <Workspace key={`${view.comparison.id}:${view.comparison.generation}`} view={{ ...view, comparison: view.comparison }} list={list} split={split} {...actions} /> :
      <div class="notice empty-detail"><h2>{view.status === "closed" ? "Comparison unavailable" : "Waiting for comparison"}</h2></div>}
  </main>;
}

const root = document.getElementById("app")!;
let view: View = { status: "connecting", message: "Connecting to Between…" };
// Side by side needs room for two columns. A later resize does not change it.
let split = window.innerWidth >= 1100;
// A change of view or width keeps the first visible line in place. `whole` is
// for another view, whose rows have other heights.
function keeping(change: () => void, whole = false) {
  const panel = document.querySelector(".file-detail");
  if (panel) keepLine(panel, change, whole);
  else change();
}
function chooseView(chosen: boolean) { keeping(() => { split = chosen; update(); }, true); }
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
// The code changes its width.
function toggleList() { keeping(() => { listHidden = !listHidden; update(); }); }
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
  if (same) keeping(update);
  else update();
}
function update() { render(<Viewer view={view} list={{ closed: closedFolders, filter: fileFilter, hidden: listHidden, toggleFolder, setFilter }} toggleList={toggleList} read={channel.readComparison} refresh={channel.refresh} choose={channel.selectFile} load={channel.loadSelected} more={channel.loadMore} show={channel.showLines} wait={wait} split={split} chooseView={chooseView} />, root); }
update();
