import { exact, validRequest, validReply, validChoose, createListAssembly, createDetailAssembly, limits } from "./contract";
import { claimKey, deleteKey, deleteKeys, loadKey, obtainKey, signChallenge } from "./device-key";
import { createReview, leaveEarlier } from "./review";

(() => {
  "use strict";

  const status = document.getElementById("status");
  const container = document.getElementById("viewer");
  const confirmation = document.getElementById("confirm");
  const codeInput = document.getElementById("code");
  const codeButton = document.getElementById("code-button");
  const codeNote = document.getElementById("code-note");
  // Between listens on 127.0.0.1. A page from anywhere else came through the
  // tunnel of `--public`, and tells its visitor that it is shared.
  const shared = location.hostname !== "127.0.0.1";
  if (shared) document.getElementById("shared").hidden = false;
  const timeoutMs = 5000;
  // The backend can capture the comparison for 30 seconds.
  const refreshTimeoutMs = 35000;
  // How often a reloaded page asks again, with a pause of a second in between,
  // while a request of the page before it still runs, or while Between has no place
  // for it. The longest request takes 30 seconds.
  const busyAttempts = 35;
  // Another page of this browser can replace a challenge, and a redemption can
  // still be on its way. So one denial is not the end.
  const deniedAttempts = 4;
  let state = "loading";
  let token;
  // Only in a shared page, and only if the browser can store it.
  let key;
  let iframe;
  let marker;
  let port;
  let timer;
  let pending;
  let session;
  let list;
  // Only in a session that can send feedback.
  let review;
  // The request of the viewer that runs, and the one that sends the feedback. The
  // backend works on one at a time, so each waits for the other.
  let working;
  let sending;
  let held = false;
  // Gives the typed code to the page while it waits for one.
  let giveCode;
  // "code" from the question for the code until it was accepted. The browser keeps
  // it with the address over a reload, which loses the ticket. It is no secret.
  let mark = null;
  // The open value and the pages of each diff that was read, by its file ID.
  // Only files of the complete list are added.
  const positions = new Map();

  function credential(value) {
    return typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
  }

  // For an end that a reload can repair, and for a page without a way back.
  const keep = () => {};
  const noKey = () => {};
  const deleteOwn = () => key ? deleteKey(key) : deleteKeys();

  // By default the device key is deleted, so that a reload is no way back for a
  // viewer that broke a rule. This starts first, because the page can be closing.
  // Comments that were stored for a reload stay only when the key does.
  function revoke(message, forget = deleteKeys) {
    if (state === "revoked") return;
    state = "revoked";
    if (shared) void forget();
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
    codeInput.value = "";
    confirmation.hidden = true;
    giveCode?.();
    status.textContent = message;
    if (review) review.ended(forget !== keep);
    else if (shared) leaveEarlier(forget !== keep);
  }

  // For an end that a reload can repair, if this page has a key.
  function interrupt(message) {
    revoke(message + (key ? " Reload this page to try again." : " Start a new Between invocation."), key ? keep : noKey);
  }

  const pause = (milliseconds, signal) => new Promise((resolve, reject) => {
    const timer = setTimeout(resolve, milliseconds);
    signal?.addEventListener("abort", () => { clearTimeout(timer); reject(signal.reason); }, { once: true });
  });

  // Whether an error is from Between itself. The same status from anything on the
  // way says nothing about what happened to the request.
  async function isFromBetween(response) {
    try {
      const reply = await readJson(response);
      return exact(reply, ["error"]) && reply.error === "request rejected";
    } catch {
      return false;
    }
  }

  // A 503 of Between says that it has no place for a request or waits for an earlier
  // one. It did nothing with this one, so with `patient` it is sent again within the
  // same limit. With `strict`, also a denial must be from Between.
  async function post(path, body, authorization, { limit = timeoutMs, patient = false, strict = false } = {}) {
    const controller = new AbortController();
    pending = controller;
    const deadline = setTimeout(() => controller.abort(), limit);
    try {
      const headers = { "Content-Type": "application/json" };
      if (authorization) headers.Authorization = authorization;
      for (let wait = 250; ; wait = Math.min(2 * wait, 1000)) {
        const response = await fetch(path, {
          method: "POST",
          headers,
          body: JSON.stringify(body),
          credentials: "omit",
          cache: "no-store",
          redirect: "error",
          signal: controller.signal,
        });
        if (response.status === 403 && !strict) return null;
        if (response.ok) return await readJson(response);
        const own = (strict || (shared && response.status === 503)) && await isFromBetween(response);
        if (response.status === 403 && own) return null;
        const refused = own && response.status === 503;
        if (!refused || !patient) throw Object.assign(new Error("backend unavailable"), { status: response.status, refused, own });
        await pause(wait, controller.signal);
      }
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

  // Only the panels of this page call this. No message of the viewer does.
  async function sendFeedback(body) {
    try {
      await working;
    } catch {
      // Whoever asked for it ends the page.
    }
    if (state !== "connected") return "denied";
    try {
      const reply = await post("/api/review", body, "Bearer " + token, { strict: true });
      if (reply === null) return "denied";
      return exact(reply, ["received"]) && reply.received === true ? "received" : "unknown";
    } catch (error) {
      // Every other status, also a time limit of Between (408), leaves it open.
      if (!error?.own) return "unknown";
      return error.status === 503 ? "busy" : [400, 413].includes(error.status) ? "refused" : "unknown";
    }
  }

  function startReview() {
    const channel = port;
    review = createReview({
      session,
      // The key is there only in a shared page, and only if it was stored.
      continues: key !== undefined,
      post: body => sending = sendFeedback(body).finally(() => { sending = undefined; }),
      mark: places => { if (port === channel) channel.postMessage({ v: 1, kind: "comments", places }); },
      focusViewer: () => iframe?.focus(),
      // Another tab of this browser can have continued the session with a newer key.
      end: message => revoke(message, deleteOwn),
    });
  }

  // What the page of a review keeps from a reply that goes to the viewer.
  function learn(request, result) {
    if (request.op === "session:read" && !review && result.scopes.includes("review:send")) startReview();
    if (!review) return;
    if (request.op === "diff:manifest") review.list(result.files, list.comparison() !== undefined);
    if (request.op === "diff:detail" && result.detail.kind === "text") for (const { rows } of result.detail.hunks) review.learn(request.fileId, rows);
    if (request.op === "context:read" && result.context.kind === "lines") review.learn(request.fileId, result.context.rows);
  }

  async function onRequest(event, channel) {
    for (const unexpected of event.ports) unexpected.close();
    if (state !== "connected" || port !== channel) return;
    // Lines that a person chose for a comment. Every other message is a request.
    if (review && event.ports.length === 0 && validChoose(event.data)) {
      if (!review.choose(event.data)) revoke("Viewer request denied. Start a new Between invocation.");
      return;
    }
    if (sending && !held) {
      held = true;
      await sending;
      held = false;
      if (state !== "connected" || port !== channel) return;
    }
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
      // The viewer waits a second longer than this limit, which covers every attempt.
      working = post("/api/rpc", request, "Bearer " + token, { limit: request.op === "diff:refresh" ? refreshTimeoutMs : timeoutMs, patient: shared });
      const reply = await working;
      if (state !== "connected" || port !== channel) return;
      if (reply === null) {
        // Also when another page of this browser continued the session.
        revoke("Request denied or session expired. Start a new Between invocation.", deleteOwn);
      } else if (validReply(reply, request, file || undefined, gap) && follows(request, reply.result)) {
        if (request.op === "session:read") session = reply.result;
        learn(request, reply.result);
        channel.postMessage(reply);
      } else {
        revoke("Invalid backend response. Start a new Between invocation.");
      }
    } catch {
      interrupt("Backend unavailable.");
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
  window.addEventListener("pagehide", () => revoke("Session closed. Start a new Between invocation.", keep));
  // A page that the back button brings back as it was has already ended.
  if (shared) window.addEventListener("pageshow", event => { if (event.persisted) location.reload(); });

  // The link was opened again in the tab of this page, which loads nothing by
  // itself. A page that has ended starts again, and one that works needs no ticket.
  if (shared) window.addEventListener("hashchange", () => {
    if (state === "revoked") location.reload();
    else setMark(mark);
  });

  // Also removes whatever is behind the "#" of the address.
  function setMark(value) {
    mark = value;
    history.replaceState(mark, "", "/");
  }

  function takeTicket() {
    const ticket = /^#ticket=([0-9a-f]{64})$/.exec(location.hash)?.[1];
    setMark(shared && !ticket && history.state === "code" ? "code" : null);
    return ticket;
  }

  const attempts = left => left === 1 ? "1 attempt left." : left + " attempts left.";

  // Wait until the visitor typed six digits. Without a value the page has ended.
  function askCode(left, wrong) {
    const note = (text, invalid) => {
      codeNote.textContent = text;
      codeInput.setAttribute("aria-invalid", String(invalid));
      codeInput.focus();
    };
    codeInput.value = "";
    codeInput.readOnly = codeButton.disabled = false;
    confirmation.hidden = false;
    status.textContent = "Waiting for the code";
    note((wrong ? "This code is wrong. " : "") + attempts(left), wrong);
    return new Promise(resolve => {
      giveCode = code => { giveCode = undefined; resolve(code); };
      const submit = () => {
        // A second click or key comes too late, because the first one took the code.
        if (!giveCode) return;
        const code = codeInput.value.replace(/\s/g, "");
        if (!/^[0-9]{6}$/.test(code)) {
          note("Type the 6 digits of the code. " + attempts(left), true);
          return;
        }
        codeInput.value = "";
        codeInput.readOnly = codeButton.disabled = true;
        status.textContent = "Checking the code…";
        giveCode(code);
      };
      codeButton.onclick = submit;
      codeInput.onkeydown = event => { if (event.key === "Enter" && !event.repeat) submit(); };
    });
  }

  // Redeem the ticket, and ask for the code as long as Between says that one is
  // needed. The ticket stays only in this call. A code is sent once, unless Between
  // did not process it. Returns the last reply, or nothing after the page was ended.
  async function redeemWithCode(ticket) {
    let reply = await redeem(ticket);
    for (let typed = false; shared && state !== "revoked" && exact(reply, ["attemptsLeft"]); typed = true) {
      const left = reply.attemptsLeft;
      if (left === 0 && typed) {
        setMark(null);
        revoke("Too many wrong codes. This session has ended. Ask for a new link.", deleteOwn);
        return;
      }
      if (!Number.isInteger(left) || left < 1 || left > 5) return reply;
      setMark("code");
      const code = await askCode(left, typed);
      if (code === undefined) return;
      reply = await redeem(ticket, code);
    }
    return reply;
  }

  // The ticket was not looked at if Between had no place, so ask again. Each attempt
  // has its own time limit, because no viewer waits yet.
  async function redeem(ticket, code) {
    const body = { ticket, ...(key && { key: key.publicKey }), ...(code && { code }) };
    for (let attempt = 1; ; attempt++) {
      try {
        // A local session takes the ticket only from the body.
        return await post("/api/session/redeem", body, shared ? "Ticket " + ticket : undefined);
      } catch (error) {
        if (!error?.refused || attempt === busyAttempts || state === "revoked") throw error;
      }
      status.textContent = "Between is busy. Trying again…";
      await pause(1000);
      if (state === "revoked") return null;
    }
  }

  // After a reload before the code. Between does not say more without the ticket.
  const openAgain = "Open the link again to type the code. If that does not work, ask for a new link.";

  // Prove with the device key that this browser opened the link. Returns when there
  // is a new token, or after the page was ended.
  async function proceed() {
    let busy = 0;
    let denied = 0;
    status.textContent = "Continuing the session…";
    while (true) {
      // Not the same in two pages, which would else replace each other's challenge again.
      let wait = 200 + 800 * Math.random();
      try {
        const granted = await post("/api/session/challenge", { key: key.publicKey }, "Key " + key.publicKey);
        if (state === "revoked") return;
        if (granted === null) {
          if (++denied === deniedAttempts) {
            revoke(mark ? openAgain : "This session has ended. Ask for a new link.", deleteOwn);
            return;
          }
        } else {
          if (!exact(granted, ["challenge"]) || !credential(granted.challenge)) {
            revoke("Invalid backend response. Ask for a new link.");
            return;
          }
          const signature = await signChallenge(key, granted.challenge);
          const reply = await post("/api/session/continue", { key: key.publicKey, signature }, "Key " + key.publicKey);
          if (state === "revoked") return;
          if (reply !== null) {
            if (!exact(reply, ["token"]) || !credential(reply.token)) {
              revoke("Invalid backend response. Ask for a new link.");
              return;
            }
            token = reply.token;
            await claimKey(key);
            return;
          }
          // The challenge shows that the session is there, so the key stays.
          if (++denied === deniedAttempts) {
            interrupt("The session could not be continued.");
            return;
          }
        }
      } catch (error) {
        if (error?.status !== 503 || ++busy === busyAttempts) {
          interrupt("The session could not be continued.");
          return;
        }
        status.textContent = "Waiting for an earlier request to end…";
        wait = 1000;
      }
      await pause(wait);
      if (state === "revoked") return;
    }
  }

  async function start() {
    let ticket;
    let stored = false;
    try {
      ticket = takeTicket();
      if (ticket) {
        if (shared) {
          ({ key, stored } = await obtainKey());
          if (state === "revoked") return;
        }
        const redemption = redeemWithCode(ticket);
        ticket = undefined;
        const reply = await redemption;
        if (state === "revoked") return;
        const asked = mark === "code";
        if (asked) {
          setMark(null);
          confirmation.hidden = true;
        }
        if (reply === null && (stored || (asked && key))) {
          // The link was opened before in this browser, so the key can continue. While
          // this page waited for the code, another tab can have done that.
          await proceed();
          if (state === "revoked") return;
        } else if (!exact(reply, ["token"]) || !credential(reply.token)) {
          revoke("Launch ticket denied or expired. Start a new Between invocation.", reply === null && !key ? noKey : deleteOwn);
          return;
        } else {
          token = reply.token;
          // The key waited as long as the code, and another tab can have deleted it.
          if (asked && key) await claimKey(key);
          if (state === "revoked") return;
        }
      } else {
        if (shared) key = await loadKey();
        if (state === "revoked") return;
        if (!key) {
          revoke(mark ? openAgain : "Missing or invalid launch ticket. Start a new Between invocation.", noKey);
          return;
        }
        await proceed();
        if (state === "revoked") return;
        if (mark) setMark(null);
      }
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
      timer = setTimeout(() => interrupt("Viewer initialization timed out."), timeoutMs);
      status.textContent = "Initializing viewer…";
      container.append(iframe);
    } catch {
      // The backend can have accepted the ticket and the key before that.
      if (mark && !key) revoke("Session initialization failed. " + openAgain, noKey);
      else interrupt("Session initialization failed.");
    } finally {
      ticket = undefined;
    }
  }

  start();
})();
