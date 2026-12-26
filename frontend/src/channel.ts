// The dedicated viewer channel is independent of Preact and UI state.
import { exact, validReply, createListAssembly, createDetailAssembly, joinPage, type Request, type Session, type Comparison, type ListPage, type Progress, type DetailReply, type ShownDetail, type FileChange, type RefreshOutcome, type RefreshReply, type ContextReply, type Edge } from "./contract";
import { addLines, failLines, findGaps } from "./context";

export type ViewerEvents = {
  /** While `refreshing`, everything else describes the earlier comparison. With
   * `context`, unchanged lines are read. */
  loading(session?: Session, comparison?: Comparison, selected?: string, progress?: Progress, detail?: ShownDetail, refreshing?: boolean, context?: boolean): void;
  /** `outcome` is reported once, when the refresh that was asked for has ended.
   * `context` is the reply that caused this event, if it was one. */
  ready(session: Session, comparison: Comparison, selected?: string, detail?: ShownDetail, outcome?: RefreshOutcome, context?: ContextReply): void;
  /** No unchanged lines can be shown for so many seconds, in any file, or again. */
  waiting(seconds?: number): void;
  closed(message: string): void;
};

// IDs are positions in one list, so a file is found again by its path.
function samePath(files: FileChange[], earlier?: FileChange) {
  for (const path of [earlier?.newPath, earlier?.oldPath]) {
    const file = path && (files.find(file => file.newPath === path) ?? files.find(file => file.oldPath === path));
    if (file) return file;
  }
}

export function createViewerChannel(events: ViewerEvents) {
  const hostOrigin = new URL(location.href).origin;
  const marker = location.hash.slice(1);
  let state: "awaiting" | "handshake" | "connected" | "revoked" = "awaiting";
  let port: MessagePort | undefined;
  let pending: Request | undefined;
  let session: Session | undefined;
  let comparison: Comparison | undefined;
  let list: ReturnType<typeof createListAssembly> | undefined;
  let selected: string | undefined;
  let detail: ShownDetail | undefined;
  let pages: ReturnType<typeof createDetailAssembly> | undefined;
  let opened = false;
  // The gap whose lines are being read.
  let asked = 0;
  // The new list is being read. The earlier comparison is shown until then.
  let refreshing = false;
  let outcome: RefreshOutcome | undefined;
  // While a wait lasts, no unchanged lines are requested: the backend counts
  // early requests. Nothing but its end or the end of the session clears it.
  let wait: number | undefined;
  let nextId = 0;
  let timer = window.setTimeout(() => close("Viewer initialization timed out."), 5000);

  function close(message: string) {
    if (state === "revoked") return;
    state = "revoked";
    clearTimeout(timer);
    clearTimeout(wait);
    port?.close();
    port = undefined;
    pending = undefined;
    session = undefined;
    comparison = undefined;
    list = undefined;
    selected = undefined;
    detail = undefined;
    pages = undefined;
    refreshing = false;
    outcome = undefined;
    events.closed(message);
  }

  function request(op: Request["op"], fileId?: string, open = false, after = 0, lines?: { start: number; count: number; edge: Edge }) {
    if (state !== "connected" || pending || !port) return;
    if (nextId >= Number.MAX_SAFE_INTEGER) { close("Viewer request denied."); return; }
    const base = { v: 9 as const, id: ++nextId };
    if (op === "session:read") pending = { ...base, op, resource: null };
    else if (!session) { close("Viewer request denied."); return; }
    else if (op === "diff:refresh") pending = { ...base, op, resource: session.comparison, generation: session.generation };
    else if (op === "diff:manifest") pending = { ...base, op, resource: session.comparison, generation: session.generation, after: list?.next() ?? 0 };
    else if (op === "context:read" && fileId && lines) pending = { ...base, op, resource: session.comparison, generation: session.generation, fileId, open, ...lines };
    else if (op === "diff:detail" && fileId) pending = { ...base, op, resource: session.comparison, generation: session.generation, fileId, open, after };
    else { close("Viewer request denied."); return; }
    timer = window.setTimeout(() => close("Backend unavailable. Start a new Between invocation."), op === "diff:refresh" ? 36000 : 6000);
    port.postMessage(pending);
  }

  function readComparison() {
    if (state !== "connected" || pending) return;
    detail = undefined;
    pages = undefined;
    events.loading();
    request("session:read");
  }

  /** Capture the same comparison again, if this session may do so. */
  function refresh() {
    if (state !== "connected" || pending || !session?.scopes.includes("diff:refresh") || !comparison) return;
    events.loading(session, comparison, selected, undefined, detail, true);
    request("diff:refresh");
  }

  function ready(context?: ContextReply) {
    if (!session || !comparison) return;
    const ended = outcome;
    outcome = undefined;
    events.ready(session, comparison, selected, detail, ended, context);
  }

  function selectFile(fileId: string) {
    readDetail(fileId, false);
  }

  /** Load the content of the selected file, if it is closed and small enough. */
  function loadSelected() {
    if (selected && detail?.fileId === selected && detail.detail.kind === "closed" && detail.detail.openable) readDetail(selected, true);
  }

  function readDetail(fileId: string, open: boolean) {
    if (state !== "connected" || pending || !session || !comparison || !comparison.files.some(file => file.id === fileId)) return;
    selected = fileId;
    opened = open;
    detail = undefined;
    pages = createDetailAssembly();
    events.loading(session, comparison, selected);
    request("diff:detail", fileId, open);
  }

  /** Load the next page of the selected diff, if there is one. */
  function loadMore() {
    const after = pages?.next();
    if (state !== "connected" || pending || !session || !comparison || !selected || after === undefined) return;
    events.loading(session, comparison, selected, undefined, detail);
    request("diff:detail", selected, opened, after);
  }

  /** Show hidden lines at one edge of a gap of the selected diff. */
  function showLines(id: number, edge: Edge, most: number) {
    if (state !== "connected" || pending || wait !== undefined || !session?.scopes.includes("context:read") || !comparison || !selected || detail?.detail.kind !== "text") return;
    const gap = findGaps(detail.detail, detail.context).find(gap => gap?.id === id);
    if (!gap || gap.hidden === 0 || gap.failed) return;
    const count = Math.min(most, gap.hidden);
    const start = edge === "start" ? gap.start : gap.start + gap.hidden - count;
    asked = id;
    events.loading(session, comparison, selected, undefined, detail, false, true);
    request("context:read", selected, opened, 0, { start, count, edge });
  }

  function onReply(event: MessageEvent) {
    for (const unexpected of event.ports) unexpected.close();
    const data: unknown = event.data;
    if (state === "handshake" && event.ports.length === 0 &&
        exact(data, ["v", "kind"]) && data.v === 1 && data.kind === "connected") {
      clearTimeout(timer);
      state = "connected";
      readComparison();
      return;
    }
    const file = pending?.op === "diff:detail" ? comparison?.files.find(file => file.id === selected) : undefined;
    if (state !== "connected" || !pending || event.ports.length !== 0 ||
        !validReply(data, pending, file, pending.op === "context:read" ? pages?.gap(pending.start, pending.count) : undefined)) {
      close("Viewer response invalid.");
      return;
    }
    clearTimeout(timer);
    const operation = pending;
    pending = undefined;
    if (operation.op === "session:read") {
      const result = data.result as Session;
      if (!result.scopes.includes("session:read") || !result.scopes.includes("diff:read")) { close("Viewer response invalid."); return; }
      if (session?.comparison !== result.comparison || session.generation !== result.generation) selected = undefined;
      session = result;
      comparison = undefined;
      list = createListAssembly();
      request("diff:manifest");
    } else if (operation.op === "diff:manifest" && session && list) {
      if (!list.add(data.result as ListPage)) { close("Viewer response invalid."); return; }
      const complete = list.comparison();
      if (!complete) {
        if (refreshing) events.loading(session, comparison, selected, list.progress(), detail, true);
        else events.loading(session, undefined, undefined, list.progress());
        request("diff:manifest");
        return;
      }
      const same = refreshing ? samePath(complete.files, comparison?.files.find(file => file.id === selected)) :
        complete.files.find(file => file.id === selected);
      refreshing = false;
      comparison = complete;
      const next = same ?? complete.files.find(file => file.closed === null) ?? complete.files[0];
      if (next) selectFile(next.id);
      else { selected = undefined; detail = undefined; pages = undefined; ready(); }
    } else if (operation.op === "diff:refresh" && session && comparison) {
      const result = data.result as RefreshReply;
      outcome = result.outcome;
      if (result.outcome !== "refreshed") { ready(); return; }
      session = { ...session, generation: result.generation };
      refreshing = true;
      list = createListAssembly();
      request("diff:manifest");
    } else if (operation.op === "diff:detail" && session && comparison && selected === operation.fileId) {
      const { fileId, generation, detail: result } = data.result as DetailReply;
      if (result.kind === "text") {
        if (!pages?.add(result)) { close("Viewer response invalid."); return; }
        const earlier = operation.after > 0 && detail?.detail.kind === "text" ? detail.detail : undefined;
        detail = { fileId, generation, detail: joinPage(earlier, result), context: earlier && detail?.context };
      } else {
        // Any page can be unavailable. The rows before it are then not shown.
        pages = undefined;
        detail = { fileId, generation, detail: result };
      }
      ready();
    } else if (operation.op === "context:read" && detail && selected === operation.fileId) {
      const reply = data.result as ContextReply;
      const { context } = reply;
      if (context.kind === "lines") detail = { ...detail, context: addLines(detail.context, asked, operation.edge, context.rows) };
      else if (context.kind === "unavailable") detail = { ...detail, context: failLines(detail.context, asked, context.reason) };
      else {
        // The backend started to count before it sent the reply, so this timer
        // ends later. A small margin allows for rounding in timers.
        wait = window.setTimeout(() => { wait = undefined; events.waiting(); }, context.seconds * 1000 + 100);
        events.waiting(context.seconds);
      }
      ready(reply);
    } else close("Viewer response invalid.");
  }

  window.addEventListener("message", event => {
    for (const unexpected of event.ports) unexpected.close();
    if (event.source !== parent || event.origin !== hostOrigin) return;
    const data: unknown = event.data;
    if (state !== "awaiting" || event.ports.length !== 0 ||
        !exact(data, ["v", "kind", "nonce"]) || data.v !== 1 ||
        data.kind !== "probe" || data.nonce !== marker ||
        !/^[0-9a-f-]{36}$/.test(marker)) {
      close("Viewer initialization denied.");
      return;
    }
    state = "handshake";
    const channel = new MessageChannel();
    port = channel.port1;
    port.onmessage = onReply;
    port.onmessageerror = () => close("Viewer response invalid.");
    parent.postMessage({ v: 1, kind: "ready", nonce: marker }, hostOrigin, [channel.port2]);
  });

  window.addEventListener("messageerror", event => {
    for (const unexpected of event.ports) unexpected.close();
    if (event.source === parent) close("Viewer initialization denied.");
  });
  window.addEventListener("pagehide", () => close("Viewer closed."));
  return { readComparison, refresh, selectFile, loadSelected, loadMore, showLines };
}
