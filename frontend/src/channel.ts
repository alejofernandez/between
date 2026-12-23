// The dedicated viewer channel is independent of Preact and the UI selection.
import { exact, validSession, validComparison, type Session, type Comparison, type ComparisonId } from "./contract";

type Operation = "session:read" | "diff:read";
type Request = { v: 1; id: number; op: Operation; resource: ComparisonId | null };
export type ViewerEvents = { loading(): void; ready(session: Session, comparison: Comparison): void; closed(message: string): void };

export function createViewerChannel(events: ViewerEvents) {
  const hostOrigin = new URL(location.href).origin;
  const marker = location.hash.slice(1);
  let state: "awaiting" | "handshake" | "connected" | "revoked" = "awaiting";
  let port: MessagePort | undefined;
  let pending: Request | undefined;
  let session: Session | undefined;
  let nextId = 0;
  let timer = window.setTimeout(() => close("Viewer initialization timed out."), 5000);

  function close(message: string) {
    if (state === "revoked") return;
    state = "revoked";
    clearTimeout(timer);
    port?.close();
    port = undefined;
    pending = undefined;
    session = undefined;
    events.closed(message);
  }

  function request(op: Operation, resource: ComparisonId | null) {
    if (state !== "connected" || pending || !port) return;
    if (nextId >= Number.MAX_SAFE_INTEGER) { close("Viewer request denied."); return; }
    pending = { v: 1, id: ++nextId, op, resource };
    timer = window.setTimeout(() => close("Backend unavailable. Start a new Between invocation."), 6000);
    port.postMessage(pending);
  }

  function readComparison() {
    if (state !== "connected" || pending) return;
    events.loading();
    request("session:read", null);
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
    if (state !== "connected" || !pending || event.ports.length !== 0 ||
        !exact(data, ["v", "id", "result"]) || data.v !== 1 || data.id !== pending.id) {
      close("Viewer response invalid.");
      return;
    }
    clearTimeout(timer);
    const operation = pending;
    pending = undefined;
    const result = data.result;
    if (operation.op === "session:read" && validSession(result) &&
        result.scopes.includes("diff:read") && result.scopes.includes("session:read")) {
      session = result;
      request("diff:read", result.comparison);
    } else if (operation.op === "diff:read" && session && validComparison(result, operation.resource)) {
      events.ready(session, result);
    } else {
      close("Viewer response invalid.");
    }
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
  return { readComparison };
}
