import { exact, validRequest, validReply, createListAssembly, createDetailAssembly, limits } from "./contract";

(() => {
  "use strict";

  const status = document.getElementById("status");
  const container = document.getElementById("viewer");
  // Between listens on 127.0.0.1. A page from anywhere else came through the
  // tunnel of `--public`, and tells its visitor that it is shared.
  if (location.hostname !== "127.0.0.1") document.getElementById("shared").hidden = false;
  const timeoutMs = 5000;
  // The backend can capture the comparison for 30 seconds.
  const refreshTimeoutMs = 35000;
  let state = "loading";
  let token;
  let iframe;
  let marker;
  let port;
  let timer;
  let pending;
  let session;
  let list;
  // The open value and the pages of each diff that was read, by its file ID.
  // Only files of the complete list are added.
  const positions = new Map();

  function credential(value) {
    return typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
  }

  function revoke(message) {
    if (state === "revoked") return;
    state = "revoked";
    clearTimeout(timer);
    pending?.abort();
    pending = undefined;
    port?.close();
    port = undefined;
    marker = undefined;
    token = undefined;
    session = undefined;
    list = undefined;
    positions.clear();
    iframe?.remove();
    iframe = undefined;
    status.textContent = message;
  }

  async function post(path, body, authorization, limit = timeoutMs) {
    const controller = new AbortController();
    pending = controller;
    const deadline = setTimeout(() => controller.abort(), limit);
    try {
      const headers = { "Content-Type": "application/json" };
      if (authorization) headers.Authorization = "Bearer " + authorization;
      const response = await fetch(path, {
        method: "POST",
        headers,
        body: JSON.stringify(body),
        credentials: "omit",
        cache: "no-store",
        redirect: "error",
        signal: controller.signal,
      });
      if (response.status === 403) return null;
      if (!response.ok) throw new Error("backend unavailable");
      return await readJson(response);
    } finally {
      clearTimeout(deadline);
      if (pending === controller) pending = undefined;
    }
  }

  // Read the response within a byte budget before JSON parsing.
  async function readJson(response) {
    const reader = response.body.getReader();
    const decoder = new TextDecoder("utf-8", { fatal: true });
    let total = 0;
    let text = "";
    try {
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        total += value.byteLength;
        if (total > limits.responseBytes) throw new Error("response limit exceeded");
        text += decoder.decode(value, { stream: true });
      }
      return JSON.parse(text + decoder.decode());
    } catch (error) {
      void reader.cancel().catch(() => {});
      throw error;
    } finally {
      reader.releaseLock();
    }
  }

  // The scope that each other operation needs.
  const scopes = { "diff:manifest": "diff:read", "diff:detail": "diff:read", "context:read": "context:read", "diff:refresh": "diff:refresh" };

  // Rules that span replies. Each reply was already validated alone.
  function follows(request, result) {
    if (request.op === "diff:refresh") {
      // A failure keeps everything, so that reading can continue.
      if (result.outcome !== "refreshed") return true;
      session = { ...session, generation: result.generation };
      list = undefined;
      positions.clear();
      return true;
    }
    if (request.op === "diff:manifest") return list.add(result);
    // A session read has no position, and unchanged lines keep it.
    if (request.op !== "diff:detail") return true;
    if (result.detail.kind === "text") return positions.get(request.fileId).pages.add(result.detail);
    // No other kind has a next page or hidden lines.
    positions.delete(request.fileId);
    return true;
  }

  async function onRequest(event, channel) {
    for (const unexpected of event.ports) unexpected.close();
    if (state !== "connected" || port !== channel) return;
    if (event.ports.length !== 0 || pending || !validRequest(event.data)) {
      revoke("Viewer request denied. Start a new Between invocation.");
      return;
    }
    const request = event.data;
    if (request.op !== "session:read" &&
        (!session || session.comparison !== request.resource || session.generation !== request.generation || !session.scopes.includes(scopes[request.op]))) {
      revoke("Viewer request denied. Start a new Between invocation.");
      return;
    }
    // A session read or a first page discards the list. A later page must be
    // the exact next one, and a detail needs the complete list.
    if (request.op === "session:read") list = undefined;
    if (request.op === "diff:manifest") {
      if (request.after === 0) list = createListAssembly();
      else if (list?.next() !== request.after) {
        revoke("Viewer request denied. Start a new Between invocation.");
        return;
      }
    }
    const file = request.op === "diff:detail" && list?.comparison()?.files.find(file => file.id === request.fileId);
    if (request.op === "diff:detail" && (!file || (request.open && file.closed === null))) {
      revoke("Viewer request denied. Start a new Between invocation.");
      return;
    }
    // Each file has its own position. A later page must be the exact next one of
    // its file, and unchanged lines must all be in one gap of it. A session read
    // or a list request discards all positions, and a refresh when it succeeds.
    const { op, fileId, open, after } = request;
    const kept = positions.get(fileId);
    const pages = kept && kept.open === open ? kept.pages : undefined;
    const gap = op === "context:read" ? pages?.gap(request.start, request.count) : undefined;
    if ((op === "context:read" && !gap) || (op === "diff:detail" && after !== 0 && pages?.next() !== after)) {
      revoke("Viewer request denied. Start a new Between invocation.");
      return;
    }
    if (op === "session:read" || op === "diff:manifest") positions.clear();
    else if (op === "diff:detail" && after === 0) positions.set(fileId, { open, pages: createDetailAssembly() });
    try {
      const reply = await post("/api/rpc", request, token, request.op === "diff:refresh" ? refreshTimeoutMs : timeoutMs);
      if (state !== "connected" || port !== channel) return;
      if (reply === null) {
        revoke("Request denied or session expired. Start a new Between invocation.");
      } else if (validReply(reply, request, file || undefined, gap) && follows(request, reply.result)) {
        if (request.op === "session:read") session = reply.result;
        channel.postMessage(reply);
      } else {
        revoke("Invalid backend response. Start a new Between invocation.");
      }
    } catch {
      revoke("Backend unavailable. Start a new Between invocation.");
    }
  }

  window.addEventListener("message", event => {
    if (!iframe || event.source !== iframe.contentWindow) {
      for (const unexpected of event.ports) unexpected.close();
      return;
    }
    if (state !== "awaiting" || event.origin !== "null" ||
        !exact(event.data, ["v", "kind", "nonce"]) || event.data.v !== 1 ||
        event.data.kind !== "ready" || event.data.nonce !== marker ||
        event.ports.length !== 1) {
      for (const unexpected of event.ports) unexpected.close();
      revoke("Viewer initialization denied. Start a new Between invocation.");
      return;
    }
    clearTimeout(timer);
    marker = undefined;
    state = "connected";
    const channel = event.ports[0];
    port = channel;
    channel.onmessage = event => onRequest(event, channel);
    channel.onmessageerror = () => revoke("Viewer message invalid. Start a new Between invocation.");
    channel.postMessage({ v: 1, kind: "connected" });
    status.textContent = "Session connected";
  });

  window.addEventListener("messageerror", event => {
    for (const unexpected of event.ports) unexpected.close();
    if (iframe && event.source === iframe.contentWindow) {
      revoke("Viewer message invalid. Start a new Between invocation.");
    }
  });
  window.addEventListener("pagehide", () => revoke("Session closed. Start a new Between invocation."));

  function takeTicket() {
    const fragment = location.hash;
    history.replaceState(null, "", "/");
    return /^#ticket=([0-9a-f]{64})$/.exec(fragment)?.[1];
  }

  async function start() {
    let ticket;
    try {
      ticket = takeTicket();
      if (!ticket) {
        revoke("Missing or invalid launch ticket. Start a new Between invocation.");
        return;
      }
      const redemption = post("/api/session/redeem", { ticket });
      ticket = undefined;
      const reply = await redemption;
      if (state === "revoked") return;
      if (!exact(reply, ["token"]) || !credential(reply.token)) {
        revoke("Launch ticket denied or expired. Start a new Between invocation.");
        return;
      }
      token = reply.token;
      marker = crypto.randomUUID();
      iframe = document.createElement("iframe");
      iframe.setAttribute("sandbox", "allow-scripts");
      iframe.title = "Comparison viewer";
      iframe.src = "/viewer#" + marker;
      iframe.addEventListener("load", () => {
        if (state !== "loading") {
          revoke("Viewer changed. Start a new Between invocation.");
          return;
        }
        state = "awaiting";
        iframe.contentWindow.postMessage({ v: 1, kind: "probe", nonce: marker }, "*");
      });
      timer = setTimeout(() => revoke("Viewer initialization timed out. Start a new Between invocation."), timeoutMs);
      status.textContent = "Initializing viewer…";
      container.append(iframe);
    } catch {
      revoke("Session initialization failed. Start a new Between invocation.");
    } finally {
      ticket = undefined;
    }
  }

  start();
})();
