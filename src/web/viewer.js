(() => {
  "use strict";

  const status = document.getElementById("status");
  const read = document.getElementById("read");
  const comparison = document.getElementById("comparison");
  const scopes = document.getElementById("scopes");
  const diff = document.getElementById("diff");
  const hostOrigin = new URL(location.href).origin;
  const marker = location.hash.slice(1);
  let state = "awaiting";
  let port;
  let pending;
  let nextId = 0;
  let timer = setTimeout(() => close("Viewer initialization timed out."), 5000);

  function exact(value, keys) {
    return value !== null && typeof value === "object" &&
      !Array.isArray(value) && Object.keys(value).length === keys.length &&
      keys.every(key => Object.hasOwn(value, key));
  }

  function validComparison(value) {
    return value === "demo-a" || value === "demo-b";
  }

  function close(message) {
    if (state === "revoked") return;
    state = "revoked";
    clearTimeout(timer);
    port?.close();
    port = undefined;
    pending = undefined;
    read.disabled = true;
    status.textContent = message;
  }

  function request(op, resource) {
    if (state !== "connected" || pending) return;
    pending = { v: 1, id: ++nextId, op, resource };
    timer = setTimeout(() => close("Backend unavailable. Start a new Between invocation."), 6000);
    port.postMessage(pending);
  }

  function readComparison() {
    read.disabled = true;
    status.textContent = "Reading comparison…";
    request("session:read", null);
  }

  function onReply(event) {
    for (const unexpected of event.ports) unexpected.close();
    const data = event.data;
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
    if (operation.op === "session:read" &&
        exact(result, ["comparison", "scopes"]) && validComparison(result.comparison) &&
        Array.isArray(result.scopes) && result.scopes.length <= 2 &&
        result.scopes.every(scope => scope === "session:read" || scope === "diff:read")) {
      comparison.textContent = result.comparison;
      scopes.textContent = result.scopes.join(", ");
      request("diff:read", result.comparison);
    } else if (operation.op === "diff:read" && exact(result, ["id", "text"]) &&
        result.id === operation.resource && typeof result.text === "string" &&
        result.text.length <= 16384) {
      diff.textContent = result.text;
      status.textContent = "Comparison ready";
      read.disabled = false;
    } else {
      close("Viewer response invalid.");
    }
  }

  window.addEventListener("message", event => {
    for (const unexpected of event.ports) unexpected.close();
    if (event.source !== parent || event.origin !== hostOrigin) return;
    const data = event.data;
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
  read.addEventListener("click", readComparison);
})();
