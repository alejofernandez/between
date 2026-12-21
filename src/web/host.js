(() => {
  "use strict";

  const status = document.getElementById("status");
  const container = document.getElementById("viewer");
  const timeoutMs = 5000;
  let state = "loading";
  let token;
  let iframe;
  let marker;
  let port;
  let timer;
  let pending;

  function exact(value, keys) {
    return value !== null && typeof value === "object" &&
      !Array.isArray(value) && Object.keys(value).length === keys.length &&
      keys.every(key => Object.hasOwn(value, key));
  }

  function credential(value) {
    return typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
  }

  function comparison(value) {
    return value === "demo-a" || value === "demo-b";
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
    iframe?.remove();
    iframe = undefined;
    status.textContent = message;
  }

  async function post(path, body, authorization) {
    const controller = new AbortController();
    pending = controller;
    const deadline = setTimeout(() => controller.abort(), timeoutMs);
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
      return await response.json();
    } finally {
      clearTimeout(deadline);
      if (pending === controller) pending = undefined;
    }
  }

  function validRequest(data) {
    if (!exact(data, ["v", "id", "op", "resource"]) ||
        data.v !== 1 || !Number.isSafeInteger(data.id) || data.id < 1) {
      return false;
    }
    return (data.op === "session:read" && data.resource === null) ||
      (data.op === "diff:read" && comparison(data.resource));
  }

  function validResult(data, request) {
    if (!exact(data, ["v", "id", "result"]) ||
        data.v !== 1 || data.id !== request.id) return false;
    const result = data.result;
    if (request.op === "session:read") {
      return exact(result, ["comparison", "scopes"]) &&
        comparison(result.comparison) && Array.isArray(result.scopes) &&
        result.scopes.length <= 2 && new Set(result.scopes).size === result.scopes.length &&
        result.scopes.every(scope => scope === "session:read" || scope === "diff:read");
    }
    return exact(result, ["id", "text"]) && result.id === request.resource &&
      typeof result.text === "string" && result.text.length <= 16384;
  }

  async function onRequest(event, channel) {
    for (const unexpected of event.ports) unexpected.close();
    if (state !== "connected" || port !== channel) return;
    if (event.ports.length !== 0 || pending || !validRequest(event.data)) {
      revoke("Viewer request denied. Start a new Between invocation.");
      return;
    }
    const request = event.data;
    try {
      const reply = await post("/api/rpc", {
        v: 1, id: request.id, op: request.op, resource: request.resource,
      }, token);
      if (state !== "connected" || port !== channel) return;
      if (reply === null) {
        revoke("Request denied or session expired. Start a new Between invocation.");
      } else if (validResult(reply, request)) {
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
      iframe.title = "Synthetic comparison viewer";
      iframe.width = "640";
      iframe.height = "320";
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
