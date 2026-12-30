// Keep this import first. The build checks its position.
import "./webrtc";
import { render } from "preact";
import { displayText, limits, type Comparison, type Session, type ContextReply, type RefreshFailure, type Edge, type Place } from "./contract";
import { Cards } from "./cards";
import { missingLines, showsLines } from "./context";
import { createViewerChannel, type Action, type ChannelState, type Ended } from "./channel";
import type { CardActions } from "./file-card";
import { FileList, ListButton, type ListState } from "./file-list";
import { InfoIcon, RefreshIcon } from "./icons";
import { keepInView, returnFocus, type Line } from "./line-choice";
import { createPlace } from "./panel";
import { count, unchangedLines, ViewSwitch } from "./text-diff";
import { samePath, wantedFiles } from "./wanted";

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
  "review:send": "Send your comments once, with the bar below this comparison",
};

// A quiet message is one that a small screen does not show: the action of the
// person ended as expected. A screen reader still gets it.
type View = { status: "connecting" | "loading" | "ready" | "closed"; message: string; problem?: boolean; quiet?: boolean } & Partial<ChannelState>;
function waitMessage(seconds: number) { return `Many unchanged lines were shown. Wait ${count(seconds)} ${seconds === 1 ? "second" : "seconds"} to show more`; }
function contextMessage({ context }: ContextReply) {
  if (context.kind === "wait") return waitMessage(context.seconds);
  if (context.kind === "unavailable") return "The unchanged lines cannot be shown";
  const [first, last] = [context.rows[0], context.rows[context.rows.length - 1]].map(row => count(row.new!));
  return `Showing ${unchangedLines(context.rows.length)}, ${first === last ? first : `${first} to ${last}`}`;
}
// What a span has shown, and why something of it is still hidden.
function spanMessage({ context }: ContextReply, shown: number, { failed, later }: ReturnType<typeof missingLines>) {
  return [
    ...shown > 0 ? [`Showing ${unchangedLines(shown)}`] : [],
    ...failed ? [`${shown > 0 ? "Some" : "The"} unchanged lines cannot be shown`] : [],
    ...context.kind === "wait" ? [shown > 0 ? `Wait ${count(context.seconds)} ${context.seconds === 1 ? "second" : "seconds"} to show more` : waitMessage(context.seconds)] : [],
    ...context.kind !== "wait" && later ? ["More of the file is not loaded yet"] : [],
  ].join(". ");
}
// What the status says after an action.
function readyState({ comparison, details }: ChannelState, { action, outcome, context, shown }: Ended): Pick<View, "status" | "message" | "problem" | "quiet"> {
  const { listed } = comparison!;
  const status = "ready";
  const file = action.op === "span" ? details.get(action.fileId) : undefined;
  if (action.op === "span" && context && file?.detail.kind === "text") {
    const missing = missingLines(file.detail, file.context, action.first, action.last);
    return { status, message: spanMessage(context, shown ?? 0, missing), quiet: context.context.kind !== "wait" && !missing.failed && !missing.later };
  }
  if (context) return { status, message: contextMessage(context), quiet: context.context.kind === "lines" };
  if (outcome && outcome !== "refreshed") return { status, message: refreshFailures[outcome], problem: true };
  if (outcome) return { status, message: listed ? "Comparison refreshed" : "Comparison refreshed. Changed files not listed", quiet: true };
  return { status, message: listed ? "Comparison ready" : "Changed files not listed", quiet: true };
}
const loadingMessages: Record<Action["op"], string> = {
  read: "Reading comparison…",
  refresh: "Refreshing comparison…",
  load: "Reading file detail…",
  more: "Reading more rows…",
  lines: "Reading unchanged lines…",
  span: "Reading unchanged lines…",
};
function loadingMessage({ op }: Action, { progress }: ChannelState) {
  return op === "read" && progress && progress.total > 0 ? `Reading changed files… ${count(progress.received)} of ${count(progress.total)}` : loadingMessages[op];
}
type Actions = { choose: (fileId: string) => void; look: () => void; touch: () => void; pick: (line: Line, extend: boolean) => void } & CardActions;
// In a review: the lines with a comment by file, and where a range can begin.
type Review = { places?: ReadonlyMap<string, readonly Place[]>; start?: Line };
// The view of text diffs. It lasts as long as the page, for every file.
type Layout = { split: boolean; chooseView: (split: boolean) => void };
// What belongs to one list of files: the current file and the collapsed ones.
type Reading = { current?: string; collapsed: ReadonlySet<string> };

// On a compact screen the list is closed, or open over the code. On a larger one
// it is beside the code, unless it is hidden. Neither changes the other.
type Panel = { compact: boolean; listOpen: boolean };

function Workspace({ view, reading: { current, collapsed }, choose, list, compact, listOpen, wait, ...shared }: { view: View & { comparison: Comparison }; reading: Reading; list: ListState; split: boolean; wait?: number } & Panel & Actions & Review) {
  const { files } = view.comparison;
  // An empty list has no button to show it again, so it is not hidden. On a
  // compact screen it would only cover the notice that there are no changes.
  const hidden = compact ? !listOpen || files.length === 0 : list.hidden && files.length > 0;
  return <div class={hidden ? "workspace list-hidden" : "workspace"} aria-busy={view.status !== "ready"}>
    <FileList {...list} hidden={hidden} files={files} active={files.find(file => file.id === current)} choose={choose} />
    {files.length > 0 ? <Cards files={files} details={view.details!} collapsed={collapsed} busy={isFull(view)} busyFile={view.running && "fileId" in view.running ? view.running.fileId : undefined}
      allowed={view.session?.scopes.includes("context:read") ?? false} covered={compact && !hidden} wait={wait} {...shared} /> :
      <div class="notice empty-detail"><h2>No changes to display</h2></div>}
  </div>;
}

// Whether nothing more can be asked for: an action already waits for the present
// request, or a list is read, which replaces every file. Else a click could be
// lost. A file that loads by itself is not an action.
function isFull({ status, running, kept }: View) {
  return status === "connecting" || status === "closed" || kept !== undefined || running?.op === "read" || running?.op === "refresh";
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
    <summary class="icon-button" aria-label="Details" title="Details"><InfoIcon /></summary>
    <dl class="details-panel">
      <dt>Comparison</dt><dd id="comparison">{session?.comparison ?? "–"}</dd>
      <dt>Scopes</dt><dd>{session ? <ul id="scopes">{session.scopes.map(scope => <li key={scope}><code>{scope}</code><span>{scopeWords[scope]}</span></li>)}</ul> : <span id="scopes">–</span>}</dd>
      <dt>Generation</dt><dd id="generation">{comparison?.generation ?? "–"}</dd>
    </dl>
  </details>;
}

function Viewer({ view, reading, read, refresh, list, toggleList, compact, listOpen, narrow, split, chooseView, wait, ...actions }: { view: View; reading: Reading; read: () => void; refresh: () => void; list: ListState; toggleList: () => void; narrow: boolean; wait?: number } & Panel & Actions & Layout & Review) {
  const title = view.comparison ? displayText(view.comparison.text) : "Comparison";
  return <main class="viewer-shell">
    <header class="viewer-toolbar">
      {view.comparison?.listed && view.comparison.files.length > 0 && <ListButton key="list" hidden={compact ? !listOpen : list.hidden} toggle={toggleList} />}
      <h1 id="diff" title={title}>{title}</h1>
      <p id="status" class={`viewer-status${view.problem ? " problem" : ""}${view.quiet ? " quiet" : ""}`} role="status">{view.message}</p>
      {view.comparison?.listed && view.comparison.files.length > 0 && <ViewSwitch key="view" split={split} choose={chooseView} />}
      <Details view={view} />
      {view.session?.scopes.includes("diff:refresh") ?
        <button key="refresh" id="refresh" class="read-button icon-button" type="button" aria-label="Refresh" title="Refresh" aria-disabled={isFull(view)} onClick={refresh}><RefreshIcon /></button> :
        <button key="read" id="read" class="read-button icon-button" type="button" aria-label="Read again" title="Read again" disabled={isFull(view)} onClick={read}><RefreshIcon /></button>}
    </header>
    {view.comparison && !view.comparison.listed ? <Unlisted total={view.comparison.total} /> : view.comparison ? <Workspace key={`${view.comparison.id}:${view.comparison.generation}`} view={{ ...view, comparison: view.comparison }} reading={reading} list={list} compact={compact} listOpen={listOpen} split={split && !narrow} wait={wait} {...actions} /> :
      <div class="notice empty-detail"><h2>{view.status === "closed" ? "Comparison unavailable" : "Waiting for comparison"}</h2></div>}
  </main>;
}

const root = document.getElementById("app")!;
let view: View = { status: "connecting", message: "Connecting to Between…" };
// Side by side needs room for two columns. A later resize does not change it.
let split = window.innerWidth >= 1100;
// US-069: up to 640 pixels of width there is room for one column, whatever was
// chosen. A screen that is narrow or low is compact. The same words are in the
// style sheet. `narrow` comes first, so that it hears first of a change of both.
const narrow = window.matchMedia("(max-width: 640px)");
const compact = window.matchMedia("(max-width: 640px), (max-height: 480px)");
const place = createPlace();
let reading: Reading = { collapsed: new Set() };
// The file that was chosen in the list, or that a refresh found again. It is the
// current one until the reader scrolls. `held` is while its header also comes back
// to the top whenever the files around it load.
let chosen: string | undefined;
let held = false;
// The reader has not moved since the list appeared.
let starting = true;
const files = () => view.comparison?.files ?? [];
const positionOf = (fileId: string) => files().findIndex(file => file.id === fileId);

function readerMoved() {
  if (!place.moved()) return;
  chosen = undefined;
  held = false;
  starting = false;
}

// Finds the current file and the files to load, for what the panel now shows.
function look() {
  if (files().length === 0) return;
  readerMoved();
  const near = place.near();
  const current = chosen ?? files()[near.first].id;
  if (current !== reading.current) {
    reading = { ...reading, current };
    update();
  }
  const missing = (fileId: string) => !view.details!.has(fileId) && !reading.collapsed.has(fileId);
  channel.want(wantedFiles(files(), near, missing, chosen, starting));
  // Only rows side by side wrap, and move when the width changes. Firefox reports
  // the new size of the panel before the change of width is heard of. What is
  // visible then has already moved, so it is not noted.
  if (narrow.matches === heardNarrow) place.note(split);
  if (starting && files().slice(0, 3).every(file => !missing(file.id))) starting = false;
}

// The header of a chosen file can be below the top, where the panel cannot scroll
// far enough. It must not go there later under the hands of the reader.
function touch() {
  if (held && !place.isAtTop(positionOf(chosen!))) held = false;
}
// It can still get there with its own detail. After that it can be read, and
// other files that load must not move it.
function settle() {
  if (held && view.details!.has(chosen!)) touch();
}

// Every change of the panel is made here, so that the code stays in its place.
// With `fileId`, a person did something in that file.
function change(render: () => void, fileId?: string) {
  if (files().length === 0) return render();
  readerMoved();
  if (held) { place.keepAtTop(positionOf(chosen!), render); settle(); }
  else if (fileId !== undefined) place.keepCard(positionOf(fileId), render);
  else place.keep(render);
  look();
}
// A change of view or width.
function relayout(render: () => void, whole: boolean) {
  readerMoved();
  if (held) return change(render);
  place.keep(render, whole);
  look();
}
function chooseView(chosen: boolean) { relayout(() => { split = chosen; update(); }, true); }

function choose(fileId: string) {
  readerMoved();
  // The list closes first, and the file is then placed. The chosen row is gone,
  // so the focus goes to the button of the list.
  const covered = compact.matches && listOpen;
  if (covered) listOpen = false;
  chosen = fileId;
  held = true;
  starting = false;
  reading = { current: fileId, collapsed: new Set([...reading.collapsed].filter(id => id !== fileId)) };
  update();
  if (covered) focusListButton();
  place.show(positionOf(fileId));
  settle();
  look();
}
function fold(fileId: string) {
  touch();
  change(() => {
    const collapsed = new Set(reading.collapsed);
    if (!collapsed.delete(fileId)) collapsed.add(fileId);
    reading = { ...reading, collapsed };
    update();
  }, fileId);
}
// The list of files: its closed folders, its filter, whether it is hidden on a
// larger screen and whether it is open on a compact one.
let closedFolders: ReadonlySet<string> = new Set();
let fileFilter = "";
let listHidden = false;
let listOpen = false;
function toggleFolder(key: string) {
  const next = new Set(closedFolders);
  if (!next.delete(key)) next.add(key);
  closedFolders = next;
  update();
}
function setFilter(filter: string) { fileFilter = filter; update(); }
const focusListButton = () => document.querySelector<HTMLElement>(".list-button")?.focus({ preventScroll: true });
function toggleList() {
  // Over the code the list moves nothing. Beside it, the code changes its width.
  if (compact.matches) { listOpen = !listOpen; update(); }
  else relayout(() => { listHidden = !listHidden; update(); }, false);
}
// A filter with text takes this key for itself.
document.addEventListener("keydown", event => {
  if (event.key !== "Escape" || event.defaultPrevented || !compact.matches || !listOpen) return;
  event.preventDefault();
  listOpen = false;
  update();
  focusListButton();
});
// A change of size across a border of the layout. The narrow one also changes the
// view, so its rows have other heights.
let heardNarrow = narrow.matches;
function resized() {
  heardNarrow = narrow.matches;
  readerMoved();
  if (held) return change(update);
  place.resized(update);
  look();
}
narrow.addEventListener("change", resized);
compact.addEventListener("change", resized);
// The seconds of the last wait, while it lasts. It holds for every file.
let wait: number | undefined;
window.addEventListener("focus", returnFocus);
window.addEventListener("resize", keepInView);
// The lines with a comment, which the host tells after each change, and the line
// that was pressed last. A press with Shift chooses the lines between.
let places: ReadonlyMap<string, readonly Place[]> = new Map();
let start: Line | undefined;
function pick(line: Line, extend: boolean) {
  const say = (message: string) => change(() => { view = { ...view, message, problem: false, quiet: false }; update(); });
  const { fileId, side } = line;
  if (!extend || start?.fileId !== fileId || start.side !== side) {
    start = line;
    if (extend) return say("This line begins a range. Press its last line with Shift");
    change(update);
    return channel.choose({ fileId, side, first: line.line, last: line.line });
  }
  const [first, last] = [start.line, line.line].sort((a, b) => a - b);
  const shown = view.details?.get(fileId);
  if (last - first >= limits.commentLines) return say(`A comment can have up to ${limits.commentLines} lines`);
  if (shown?.detail.kind !== "text" || !showsLines(shown.detail, shown.context, side, first, last)) return say("Some lines of this range are hidden. Show them first");
  channel.choose({ fileId, side, first, last });
}
// What the status said when it began.
let waitText: string | undefined;
const channel = createViewerChannel({
  changed(state, ended) {
    // The action that was asked for last. A file that loads by itself changes
    // neither the status nor its message.
    const action = state.kept ?? state.running;
    const said: Pick<View, "status" | "message" | "problem" | "quiet"> = action ? { status: "loading", message: loadingMessage(action, state) } :
      ended && state.comparison ? readyState(state, ended) : view;
    if (ended?.context?.context.kind === "wait") waitText = said.message;
    const next = { ...state, status: said.status, message: said.message, problem: said.problem, quiet: said.quiet };
    if (state.comparison !== view.comparison) showComparison(next);
    else change(() => { view = next; update(); }, ended && fileOfLoad(ended.action));
  },
  waiting(seconds) {
    const ended = seconds === undefined && view.status === "ready" && view.message === waitText;
    wait = seconds;
    change(() => { if (ended) view = { ...view, message: "More unchanged lines can be shown again", quiet: true }; update(); });
  },
  commented(all) {
    const next = new Map<string, Place[]>();
    for (const place of all) next.set(place.fileId, [...next.get(place.fileId) ?? [], place]);
    places = next;
    start = undefined;
    change(update);
  },
  closed(message) { wait = undefined; view = { status: "closed", message }; update(); },
});
// Content that takes the place of a notice begins where that was.
const fileOfLoad = (action: Action) => action.op === "load" ? action.fileId : undefined;

// A new list is shown at the file that was the current one, if it still has that
// file, or at its beginning if the panel was there.
function showComparison(next: View) {
  readerMoved();
  const same = chosen === undefined && place.atStart() ? undefined : samePath(next.comparison!.files, files().find(file => file.id === reading.current));
  view = next;
  // Without files there is no button to close the list with.
  if (files().length === 0) listOpen = false;
  chosen = same?.id;
  held = same !== undefined;
  starting = !held;
  reading = { current: chosen ?? files()[0]?.id, collapsed: new Set() };
  update();
  place.reset();
  if (same) place.show(positionOf(same.id));
  look();
}

// They are always the same functions, so that no card renders again for them.
const act = (action: Action) => { touch(); channel.act(action); };
const actions = {
  choose, look, touch, fold, pick,
  load: (fileId: string) => act({ op: "load", fileId }),
  more: (fileId: string) => act({ op: "more", fileId }),
  show: (fileId: string, gap: number, edge: Edge, most: number) => act({ op: "lines", fileId, gap, edge, most }),
  span: (fileId: string, first: number, last: number) => act({ op: "span", fileId, first, last }),
};
const refresh = () => channel.act({ op: "refresh" });
const read = () => channel.act({ op: "read" });
function update() { render(<Viewer view={view} reading={reading} list={{ closed: closedFolders, filter: fileFilter, hidden: listHidden, toggleFolder, setFilter }} toggleList={toggleList} compact={compact.matches} listOpen={listOpen} narrow={narrow.matches} read={read} refresh={refresh} wait={wait} split={split} chooseView={chooseView} places={view.session?.scopes.includes("review:send") ? places : undefined} start={start} {...actions} />, root); }
update();
