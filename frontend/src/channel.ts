// The dedicated viewer channel is independent of Preact and UI state.
import { exact, validReply, validComments, createListAssembly, createDetailAssembly, joinPage, type Request, type Session, type Comparison, type ListPage, type Progress, type DetailReply, type ShownDetail, type RefreshOutcome, type RefreshReply, type ContextReply, type Edge, type Place } from "./contract";
import { addLines, failLines, findGaps, nextLines, type Lines } from "./context";

/** What a person asks for. It goes before the files that load by themselves. */
export type Action = { op: "read" } | { op: "refresh" } | { op: "load"; fileId: string } | { op: "more"; fileId: string } |
  { op: "lines"; fileId: string; gap: number; edge: Edge; most: number } |
  /** All hidden lines from `first` to `last` on the new side, with as many
   * requests as they need. */
  { op: "span"; fileId: string; first: number; last: number };
type LineAction = Extract<Action, { op: "lines" | "span" }>;
const fileOf = (action?: Action) => action && "fileId" in action ? action.fileId : undefined;

export type ChannelState = {
  session?: Session;
  /** The last complete list. It stays while another one is read. */
  comparison?: Comparison;
  /** What was loaded of each file of the comparison. */
  details: ReadonlyMap<string, ShownDetail>;
  /** The action whose reply is missing, and the one that is sent after the
   * present request. */
  running?: Action;
  kept?: Action;
  /** Of the list that is being read. */
  progress?: Progress;
};

/** The action that has ended, and what its last reply said. `shown` is the number
 * of lines that a span has shown. */
export type Ended = { action: Action; outcome?: RefreshOutcome; context?: ContextReply; shown?: number };

export type ViewerEvents = {
  /** Without `ended`, a file has loaded by itself or an action is under way. */
  changed(state: ChannelState, ended?: Ended): void;
  /** No unchanged lines can be shown for so many seconds, in any file, or again. */
  waiting(seconds?: number): void;
  /** The lines that have a comment now, in a review. */
  commented(places: Place[]): void;
  closed(message: string): void;
};

// The value of `open` and the pages of the last first page of a file. A file
// without pages has no later page and no hidden lines.
type Position = { open: boolean; pages?: ReturnType<typeof createDetailAssembly> };

export function createViewerChannel(events: ViewerEvents) {
  const hostOrigin = new URL(location.href).origin;
  const marker = location.hash.slice(1);
  let state: "awaiting" | "handshake" | "connected" | "revoked" = "awaiting";
  let port: MessagePort | undefined;
  let pending: Request | undefined;
  let session: Session | undefined;
  let comparison: Comparison | undefined;
  let list: ReturnType<typeof createListAssembly> | undefined;
  // By file ID. Both belong to the comparison, and a new list drops them.
  let details = new Map<string, ShownDetail>();
  const positions = new Map<string, Position>();
  // The files to load by themselves, the most urgent one first.
  let wanted: readonly string[] = [];
  let running: Action | undefined;
  let kept: Action | undefined;
  // The lines that the running span has shown so far.
  let spanned = 0;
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
    details = new Map();
    positions.clear();
    wanted = [];
    running = undefined;
    kept = undefined;
    events.closed(message);
  }

  function request(op: Request["op"], fileId?: string, open = false, after = 0, lines?: { start: number; count: number; edge: Edge }) {
    if (state !== "connected" || pending || !port) return;
    if (nextId >= Number.MAX_SAFE_INTEGER) { close("Viewer request denied."); return; }
    const base = { v: 11 as const, id: ++nextId };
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

  // While a list is read, the host has dropped every position or will do so. No
  // file is requested until the new list is complete.
  const relisting = () => running?.op === "read" || running?.op === "refresh";

  function changed(ended?: Ended) {
    if (state !== "connected") return;
    events.changed({ session, comparison, details, running, kept, progress: list?.progress() }, ended);
  }

  // Whether a request can follow from what was received for this file.
  function possible(action: Action) {
    if (action.op === "read") return true;
    if (action.op === "refresh") return session?.scopes.includes("diff:refresh") === true;
    const detail = details.get(action.fileId)?.detail;
    if (action.op === "load") return detail?.kind === "closed" && detail.openable;
    if (action.op === "more") return positions.get(action.fileId)?.pages?.next() !== undefined;
    return wait === undefined && session?.scopes.includes("context:read") === true && rangeOf(action) !== undefined;
  }

  // The hidden lines to request for this action now.
  function rangeOf(action: LineAction): Lines | undefined {
    const shown = details.get(action.fileId);
    if (shown?.detail.kind !== "text") return undefined;
    const gaps = findGaps(shown.detail, shown.context);
    if (action.op === "span") return nextLines(gaps, action.first, action.last);
    const { gap: id, edge, most } = action;
    const gap = gaps.find(gap => gap?.id === id);
    if (!gap || gap.hidden === 0 || gap.failed) return undefined;
    const count = Math.min(most, gap.hidden);
    return { gap: id, start: edge === "start" ? gap.start : gap.start + gap.hidden - count, count, edge };
  }

  // A first page starts a new position, here and in the host.
  function readFile(fileId: string, open: boolean) {
    positions.set(fileId, { open, pages: createDetailAssembly() });
    request("diff:detail", fileId, open);
  }

  function start(action: Action) {
    running = action;
    spanned = 0;
    if (action.op === "read") request("session:read");
    else if (action.op === "refresh") request("diff:refresh");
    else if (action.op === "load") readFile(action.fileId, true);
    else if (action.op === "more") {
      const { open, pages } = positions.get(action.fileId)!;
      request("diff:detail", action.fileId, open, pages!.next());
    } else readLines(action);
  }

  function readLines(action: LineAction) {
    const { start, count, edge } = rangeOf(action)!;
    request("context:read", action.fileId, positions.get(action.fileId)!.open, 0, { start, count, edge });
  }

  /** Does what a person asks for, after the present request if there is one. Only
   * one action can wait, and none during another one for the same file. The
   * viewer disables the buttons that would be refused here. */
  function act(action: Action) {
    if (kept || relisting() || !possible(action)) return;
    if (running && fileOf(running) === fileOf(action)) return;
    if (pending) kept = action;
    else start(action);
    changed();
  }

  const reviews = () => session?.scopes.includes("review:send") === true;

  /** Names the lines that a person chose for a comment. The host decides what to
   * do, and there is no reply. */
  function choose({ fileId, side, first, last }: Place) {
    if (state === "connected" && reviews()) port!.postMessage({ v: 1, kind: "choose", fileId, side, first, last });
  }

  /** Replaces the files that load by themselves. They change no button. */
  function want(files: readonly string[]) {
    if (state !== "connected") return;
    wanted = files;
    loadNext();
  }

  function loadNext() {
    if (state !== "connected" || pending || kept || !comparison || relisting()) return;
    const file = comparison.files.find(file => file.id === wanted.find(fileId => !positions.has(fileId)));
    if (file) readFile(file.id, false);
  }

  // After each reply that ends a request: first what a person asked for, then
  // the files that the viewer wants for the place it now shows.
  function proceed(ended?: Ended) {
    running = undefined;
    const action = kept;
    kept = undefined;
    // A wait can have begun meanwhile.
    if (action && possible(action)) start(action);
    changed(ended);
    loadNext();
  }

  function onReply(event: MessageEvent) {
    for (const unexpected of event.ports) unexpected.close();
    const data: unknown = event.data;
    if (state === "handshake" && event.ports.length === 0 &&
        exact(data, ["v", "kind"]) && data.v === 1 && data.kind === "connected") {
      clearTimeout(timer);
      state = "connected";
      start({ op: "read" });
      changed();
      return;
    }
    // It can come at any time, also between a request and its reply.
    if (state === "connected" && event.ports.length === 0 && reviews() && validComments(data)) {
      events.commented(data.places);
      return;
    }
    const asked = pending && "fileId" in pending ? pending.fileId : undefined;
    const file = comparison?.files.find(file => file.id === asked);
    const position = asked === undefined ? undefined : positions.get(asked);
    if (state !== "connected" || !pending || event.ports.length !== 0 ||
        !validReply(data, pending, file, pending.op === "context:read" ? position?.pages?.gap(pending.start, pending.count) : undefined)) {
      close("Viewer response invalid.");
      return;
    }
    clearTimeout(timer);
    const operation = pending;
    const action = running;
    pending = undefined;
    if (operation.op === "session:read") {
      const result = data.result as Session;
      if (!result.scopes.includes("session:read") || !result.scopes.includes("diff:read")) { close("Viewer response invalid."); return; }
      session = result;
      list = createListAssembly();
      request("diff:manifest");
    } else if (operation.op === "diff:manifest" && list && action) {
      if (!list.add(data.result as ListPage)) { close("Viewer response invalid."); return; }
      const complete = list.comparison();
      if (!complete) {
        changed();
        request("diff:manifest");
        return;
      }
      list = undefined;
      comparison = complete;
      details = new Map();
      positions.clear();
      wanted = [];
      proceed({ action, outcome: action.op === "refresh" ? "refreshed" : undefined });
    } else if (operation.op === "diff:refresh" && session && action) {
      const result = data.result as RefreshReply;
      if (result.outcome !== "refreshed") { proceed({ action, outcome: result.outcome }); return; }
      session = { ...session, generation: result.generation };
      list = createListAssembly();
      request("diff:manifest");
    } else if (operation.op === "diff:detail" && position) {
      const { fileId, generation, detail: result } = data.result as DetailReply;
      const shown = operation.after > 0 ? details.get(fileId) : undefined;
      if (result.kind === "text") {
        if (!position.pages?.add(result)) { close("Viewer response invalid."); return; }
        show({ fileId, generation, detail: joinPage(shown?.detail.kind === "text" ? shown.detail : undefined, result), context: shown?.context });
      } else {
        // Any page can be unavailable. The rows before it are then not shown.
        position.pages = undefined;
        show({ fileId, generation, detail: result });
      }
      proceed(action && { action });
    } else if (operation.op === "context:read" && (action?.op === "lines" || action?.op === "span") && details.has(operation.fileId)) {
      const reply = data.result as ContextReply;
      const { context } = reply;
      const shown = details.get(operation.fileId)!;
      // Nothing of the file has changed since the request.
      const { gap } = rangeOf(action)!;
      if (context.kind === "lines") {
        show({ ...shown, context: addLines(shown.context, gap, operation.edge, context.rows) });
        spanned += context.rows.length;
      } else if (context.kind === "unavailable") show({ ...shown, context: failLines(shown.context, gap, context.reason) });
      else {
        // The backend started to count before it sent the reply, so this timer
        // ends later. A small margin allows for rounding in timers.
        wait = window.setTimeout(() => { wait = undefined; events.waiting(); }, context.seconds * 1000 + 100);
        events.waiting(context.seconds);
      }
      if (action.op === "lines") proceed({ action, context: reply });
      // A new list would drop the lines of the span. After a wait nothing is
      // possible, and the person asks again.
      else if (kept?.op === "refresh" || kept?.op === "read" || !possible(action)) proceed({ action, context: reply, shown: spanned });
      else {
        readLines(action);
        changed();
      }
    } else close("Viewer response invalid.");
  }

  // The details of the other files stay the same objects.
  function show(detail: ShownDetail) { details = new Map(details).set(detail.fileId, detail); }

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
  return { act, want, choose };
}
