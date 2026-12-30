// SR-05, SR-06, SR-15–SR-19, SR-23; T-04, T-05.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { setFlagsFromString } from "node:v8";
import vm from "node:vm";

const source = await readFile(new URL("../../src/web/host.js", import.meta.url), "utf8");
const ticket = "a".repeat(64);
const token = "b".repeat(64);
const marker = "12345678-1234-1234-1234-123456789abc";
const tick = () => new Promise(resolve => setImmediate(resolve));
const fixture = JSON.parse(await readFile(new URL("../../frontend/test-fixture.json", import.meta.url), "utf8"));
const demoFiles = fixture.map(({detail, ...file}) => file);
function jsonResponse(result) {
  const bytes = new TextEncoder().encode(JSON.stringify(result));
  let delivered = false;
  return { ok: true, body: { getReader: () => ({
    async read() {
      if (delivered) return { done: true };
      delivered = true;
      return { done: false, value: bytes };
    },
    async cancel() {}, releaseLock() {},
  }) } };
}

async function setup({ fragment = "#ticket=" + ticket, hostname = "127.0.0.1", rpc, globals = {}, session, historyState = null, panels } = {}) {
  const handlers = {};
  const frameHandlers = {};
  const sent = [];
  const calls = [];
  const status = {};
  const location = { hash: fragment, hostname, origin: "https://" + hostname, reloads: 0, reload() { this.reloads++; } };
  const shared = { hidden: true };
  const element = more => ({ ...more, setAttribute(name, value) { this[name] = value; }, focus() { this.focused = true; } });
  const form = { confirm: element({ hidden: true }), code: element({ value: "" }), "code-button": element(), "code-note": element() };
  let frame;
  let removed = false;
  let pending;
  let timerId = 0;
  const delays = [];
  const timers = new Map();
  const frameWindow = { postMessage: (data, origin) => sent.push({ data, origin }) };
  const page = {
    addEventListener: (name, handler) => { handlers[name] = handler; },
    removeEventListener: (name, handler) => { if (handlers[name] === handler) delete handlers[name]; },
  };
  const container = { append(value) { frame = value; } };
  const ctx = {
    document: {
      addEventListener: (name, handler) => { handlers[name] = handler; },
      removeEventListener: page.removeEventListener,
      getElementById: name => name === "status" ? status : name === "shared" ? shared : panels && name !== "viewer" ? panels[name] ??= panelElement() : form[name] ?? container,
      createElement: name => name !== "iframe" ? panelElement() : ({
        contentWindow: frameWindow,
        setAttribute(name, value) { this[name] = value; },
        addEventListener(name, handler) { frameHandlers[name] = handler; },
        remove() { removed = true; },
      }),
    },
    window: page,
    location,
    history: { state: historyState, replaceState(state, _title, url) {
      assert.equal(url, "/");
      this.state = state;
      location.hash = "";
    } },
    crypto: { randomUUID: () => marker },
    AbortController, TextEncoder, TextDecoder,
    setTimeout(callback, delay) {
      delays.push(delay);
      timers.set(++timerId, callback);
      return timerId;
    },
    clearTimeout(id) { timers.delete(id); },
    fetch: async (path, options) => {
      assert.equal(location.hash, "");
      calls.push({ path, body: JSON.parse(options.body), headers: options.headers });
      if (session && path !== "/api/rpc") return session(path, calls.at(-1).body, options);
      if (path === "/api/session/redeem") return jsonResponse({ token });
      pending = options.signal;
      return rpc ? rpc(options) : jsonResponse({
        v: 11, id: 1, result: { comparison: "demo-a", generation: 1, scopes: ["session:read", "diff:read"] },
      });
    },
  };
  Object.defineProperties(ctx, Object.getOwnPropertyDescriptors(globals));
  vm.runInNewContext(source, ctx);
  await tick();
  return {
    calls, sent, status, location, delays, shared, form,
    get mark() { return ctx.history.state; },
    /** Type into the field and press the button, or a key. */
    async type(text, key) {
      form.code.value = text;
      if (key) form.code.onkeydown({ key, repeat: false });
      else form["code-button"].onclick();
      await settle();
    },
    get frame() { return frame; },
    get removed() { return removed; },
    get pending() { return pending; },
    load: () => frameHandlers.load(),
    message: (data, ports = [], source = frameWindow, origin = "null") =>
      handlers.message({ data, ports, source, origin }),
    unload: () => handlers.pagehide(),
    /** The page comes back into view. */
    look: () => handlers.visibilitychange?.(),
    get asksBeforeLeaving() { return handlers.beforeunload !== undefined; },
    changeHash: () => { location.hash = "#ticket=" + ticket; handlers.hashchange?.(); },
    show: persisted => handlers.pageshow?.({ persisted }),
    // Only the latest timer, which is the pause while a request has a limit.
    wake: () => {
      const [id, callback] = [...timers].at(-1);
      timers.delete(id);
      callback();
    },
    expire: () => {
      for (const [id, callback] of timers) {
        timers.delete(id);
        callback();
      }
    },
  };
}

// An element of the panels of a review. It keeps only what the page sets.
const panelElement = () => ({ hidden: true, textContent: "", value: "", setAttribute(name, value) { this[name] = value; }, getAttribute(name) { return this[name] ?? null; }, focus() {}, append() {}, replaceChildren(...items) { this.items = items; } });

function port() {
  const messages = [];
  return { messages, closed: false,
    postMessage(data) { messages.push(data); },
    close() { this.closed = true; },
    request(data) { return this.onmessage({ data, ports: [] }); },
  };
}

function connect(host) {
  host.load();
  const channel = port();
  host.message({ v: 1, kind: "ready", nonce: marker }, [channel]);
  assert.equal(channel.messages.length, 1);
  assert.equal(channel.messages[0].kind, "connected");
  return channel;
}

test("launch clears fragment, iframe receives only marker and RPC mediates credentials", async () => {
  const host = await setup();
  assert.equal(host.location.hash, "");
  assert.equal(host.frame.sandbox, "allow-scripts");
  assert.equal(host.frame.src, "/viewer#" + marker);
  assert.equal(host.calls.length, 1);
  assert.equal(host.calls[0].body.ticket === ticket, true);
  const channel = connect(host);
  assert.equal(host.sent[0].origin, "*");
  assert.equal(host.sent[0].data.nonce, marker);
  await channel.request({ v: 11, id: 1, op: "session:read", resource: null });
  assert.equal(host.calls[1].path, "/api/rpc");
  assert.equal(host.calls[1].headers.Authorization === "Bearer " + token, true);
  assert.equal(channel.messages[1].result.comparison, "demo-a");
  assert.equal(JSON.stringify(channel.messages).includes(token), false);
  host.unload();
  assert.equal(channel.closed, true);
});

// US-060: the visitor is told. Only the address of the page decides it.
test("a page that is not on 127.0.0.1 says that it is shared", async () => {
  for (const [hostname, hidden] of [
    ["127.0.0.1", true],
    ["synthetic-demo.trycloudflare.com", false],
    ["localhost", false],
    ["127.0.0.1.example.org", false],
  ]) {
    const host = await setup({ hostname });
    assert.equal(host.shared.hidden, hidden, hostname);
    const failed = await setup({ hostname, fragment: "#ticket=invalid" });
    assert.equal(failed.shared.hidden, hidden, hostname);
  }
  const html = await readFile(new URL("../../src/web/host.html", import.meta.url), "utf8");
  assert.match(html, /<p id="shared" hidden>Shared through Cloudflare<\/p>/);
});

test("malformed launch creates no viewer or backend request", async () => {
  const host = await setup({ fragment: "#ticket=invalid" });
  assert.equal(host.location.hash, "");
  assert.equal(host.calls.length, 0);
  assert.equal(host.frame, undefined);
});

test("wrong bootstrap marker revokes and closes the offered port", async () => {
  const host = await setup();
  host.load();
  const channel = port();
  host.message({ v: 1, kind: "ready", nonce: "wrong" }, [channel]);
  assert.equal(channel.closed, true);
  assert.equal(host.removed, true);
  assert.equal(host.calls.length, 1);
});

test("unrelated window cannot bootstrap; duplicate readiness revokes", async () => {
  const host = await setup();
  const unrelated = port();
  host.message({ v: 1, kind: "ready", nonce: marker }, [unrelated], {});
  assert.equal(unrelated.closed, true);
  const channel = connect(host);
  const duplicate = port();
  host.message({ v: 1, kind: "ready", nonce: marker }, [duplicate]);
  assert.equal(channel.closed, true);
  assert.equal(duplicate.closed, true);
  assert.equal(host.removed, true);
});

test("invalid operation, resource shape and request id stay out of backend", async () => {
  for (const data of [
    { v: 11, id: 1, op: "other", resource: null },
    { v: 11, id: 1, op: "diff:read", resource: {} },
    { v: 11, id: 1, op: "session:read", resource: null, extra: true },
    { v: 11, id: Number.MAX_SAFE_INTEGER + 1, op: "session:read", resource: null },
  ]) {
    const host = await setup();
    const channel = connect(host);
    await channel.request(data);
    assert.equal(host.calls.length, 1);
    assert.equal(channel.closed, true);
  }
});

test("backend denial revokes the viewer", async () => {
  const host = await setup({ rpc: () => ({ status: 403 }) });
  const channel = connect(host);
  await channel.request({ v: 11, id: 1, op: "session:read", resource: null });
  assert.equal(host.calls.length, 2);
  assert.equal(channel.closed, true);
  assert.equal(host.removed, true);
  assert.match(host.status.textContent, /denied/);
});

test("subsequent load cancels a pending operation and suppresses late response", async () => {
  let finish;
  const host = await setup({ rpc: () => new Promise(resolve => { finish = resolve; }) });
  const channel = connect(host);
  const request = channel.request({ v: 11, id: 1, op: "session:read", resource: null });
  host.load();
  assert.equal(host.pending.aborted, true);
  finish(jsonResponse({
    v: 11, id: 1, result: { comparison: "demo-a", generation: 1, scopes: ["session:read"] },
  }));
  await request;
  assert.equal(channel.messages.length, 1);
  assert.equal(channel.closed, true);
});

test("bootstrap timeout removes the unauthorized viewer", async () => {
  const host = await setup();
  host.load();
  host.expire();
  assert.equal(host.removed, true);
  assert.match(host.status.textContent, /timed out/);
  assert.equal(host.calls.length, 1);
});

test("concurrent request and message deserialization failure revoke the channel", async () => {
  let finish;
  const host = await setup({ rpc: () => new Promise(resolve => { finish = resolve; }) });
  const channel = connect(host);
  const request = channel.request({ v: 11, id: 1, op: "session:read", resource: null });
  await channel.request({ v: 11, id: 2, op: "session:read", resource: null });
  assert.equal(host.pending.aborted, true);
  assert.equal(host.calls.length, 2);
  assert.equal(channel.closed, true);
  finish(jsonResponse({
    v: 11, id: 1, result: { comparison: "demo-a", generation: 1, scopes: ["session:read"] },
  }));
  await request;
  assert.equal(channel.messages.length, 1);

  const otherHost = await setup();
  const otherChannel = connect(otherHost);
  otherChannel.onmessageerror();
  assert.equal(otherChannel.closed, true);
  assert.equal(otherHost.removed, true);
});


test("host forwards only a validated bounded manifest and selected detail", async () => {
  const result = { id: "demo-a", text: "Synthetic comparison A", generation: 1, listed: true, total: demoFiles.length, after: 0, files: demoFiles };
  const host = await setup({ rpc: options => {
    const call = JSON.parse(options.body);
    const data = call.op === "session:read" ? { comparison:"demo-a", generation:1, scopes:["session:read","diff:read"] } :
      call.op === "diff:manifest" ? result : { id:"demo-a",generation:1,fileId:call.fileId,detail:fixture[0].detail };
    return jsonResponse({v:11,id:call.id,result:data});
  }});
  const channel = connect(host);
  await channel.request({v:11,id:1,op:"session:read",resource:null});
  await channel.request({v:11,id:2,op:"diff:manifest",resource:"demo-a",generation:1,after:0});
  assert.equal(channel.messages[2].result.files.length, demoFiles.length);
  await channel.request({v:11,id:3,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f1",open:false,after:0});
  assert.equal(channel.messages[3].result.fileId, "f1");
  await channel.request({v:11,id:4,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f64",open:false,after:0});
  assert.equal(channel.closed,true);
  assert.equal(host.calls.length,4);
});

test("invalid and oversized responses fail closed without forwarding partial data", async () => {
  for (const result of [
    { id: "demo-b", text: "wrong", generation: 1, listed: true, total: 0, after: 0, files: [] },
    { id: "demo-a", text: "wrong generation", generation: 2, listed: true, total: 0, after: 0, files: [] },
    { id: "demo-a", text: "oversized".repeat(40000), generation: 1, listed: true, total: 0, after: 0, files: [] },
    { id: "demo-a", text: "duplicate", generation: 1, listed: true, total: 2, after: 0, files: [demoFiles[0], { ...demoFiles[0], id: "f2" }] },
  ]) {
    const host = await setup({ rpc: options => {
      const call = JSON.parse(options.body);
      return jsonResponse({v:11,id:call.id,result: call.op === "session:read" ? { comparison:"demo-a", generation:1, scopes:["session:read","diff:read"] } : result});
    }});
    const channel = connect(host);
    await channel.request({v:11,id:1,op:"session:read",resource:null});
    await channel.request({v:11,id:2,op:"diff:manifest",resource:"demo-a",generation:1,after:0});
    assert.equal(channel.messages.length, 2);
    assert.equal(channel.closed, true);
    assert.equal(host.removed, true);
  }
});

const added = number => ({ id: `f${number}`, change: "added", oldPath: null, oldMode: null, newPath: Buffer.from(`file-${String(number).padStart(5, "0")}`).toString("hex"), newMode: "100644", closed: null });
const page = (after, count, total, extra = {}) => ({ id: "demo-a", text: "Synthetic comparison A", generation: 1, listed: true, total, after,
  files: Array.from({ length: count }, (_, index) => added(after + index + 1)), ...extra });

// A host whose backend answers manifest requests with the given pages in order.
async function paged(...pages) {
  return respond(() => ({ kind: "text", total: 0, after: 0, outline: null, rest: 0, hunks: [] }), ...pages);
}
async function respond(detail, ...pages) {
  return connected({ detail, pages });
}
const both = ["session:read", "diff:read"];
async function connected({ detail, pages, scopes = both, refreshes = [], context, review, panels, globals, session }) {
  const host = await setup({ panels, globals, session, rpc: options => {
    const call = JSON.parse(options.body);
    const result = call.op === "session:read" ? { comparison: "demo-a", generation: 1, scopes, ...review && { review } } :
      call.op === "diff:manifest" ? pages.shift() : call.op === "diff:refresh" ? refreshes.shift() :
      call.op === "context:read" ? { id: "demo-a", generation: call.generation, fileId: call.fileId, start: call.start, context: context(call) } :
      { id: "demo-a", generation: call.generation, fileId: call.fileId, detail: detail(call) };
    return jsonResponse({ v: 11, id: call.id, result });
  } });
  const channel = connect(host);
  let id = 0;
  const send = (op, fields = {}) => channel.request({ v: 11, id: ++id, op, resource: op === "session:read" ? null : "demo-a", ...(op === "session:read" ? {} : { generation: 1 }), ...fields });
  await send("session:read");
  return { host, channel,
    session: () => send("session:read"),
    manifest: after => send("diff:manifest", { after }),
    detail: (fileId, open = false, after = 0, generation = 1) => send("diff:detail", { fileId, open, after, generation }),
    refresh: (fields = {}) => send("diff:refresh", fields), send };
}
function denied(run, calls, message) {
  assert.equal(run.channel.closed, true, message);
  assert.equal(run.host.removed, true, message);
  assert.equal(run.host.calls.length, calls, message);
}

test("host relays consecutive pages, then allows any listed detail", async () => {
  const run = await paged(page(0, 64, 100), page(64, 36, 100));
  await run.manifest(0); await run.manifest(64);
  await run.detail("f65"); await run.detail("f100");
  assert.equal(run.channel.closed, false);
  assert.equal(run.channel.messages.at(-1).result.fileId, "f100");
  await run.detail("f101");
  denied(run, 6);
});

test("host denies a detail before the list is complete", async () => {
  const run = await paged(page(0, 2, 4));
  await run.manifest(0); await run.detail("f1");
  denied(run, 3);
});

test("host allows only the first or the exact next position", async () => {
  for (const [name, after] of [["gap", 3], ["overlap", 1]]) {
    const run = await paged(page(0, 2, 4), page(after, 1, 4));
    await run.manifest(0); await run.manifest(after);
    denied(run, 3, name);
  }
  const first = await paged(page(2, 2, 4));
  await first.manifest(2);
  denied(first, 2, "later page first");
  const done = await paged(page(0, 2, 2));
  await done.manifest(0); await done.manifest(2);
  denied(done, 3, "page after the final one");
});

test("a new first page or session read discards the assembled list", async () => {
  const restarted = await paged(page(0, 4, 4), page(0, 2, 4));
  await restarted.manifest(0); await restarted.manifest(0);
  assert.equal(restarted.channel.closed, false, "the list may be read again from the start");
  await restarted.detail("f1");
  denied(restarted, 4);
  const reread = await paged(page(0, 4, 4));
  await reread.manifest(0); await reread.session(); await reread.detail("f1");
  denied(reread, 4);
  const resumed = await paged(page(0, 2, 4));
  await resumed.manifest(0); await resumed.session(); await resumed.manifest(2);
  denied(resumed, 4);
});

test("host rejects inconsistent pages from the backend", async () => {
  for (const [name, second] of [
    ["gap", page(3, 1, 4)],
    ["overlap", page(1, 2, 4)],
    ["repeated page", page(0, 2, 4)],
    ["changed total", page(2, 2, 5)],
    ["duplicate path", page(2, 2, 4, { files: [{ ...added(3), newPath: added(1).newPath }, added(4)] })],
    ["empty non-final page", page(2, 0, 4)],
  ]) {
    const run = await paged(page(0, 2, 4), second);
    await run.manifest(0); await run.manifest(2);
    denied(run, 4, name);
    assert.equal(run.channel.messages.length, 3, name);
    assert.match(run.host.status.textContent, /Invalid backend response/, name);
  }
});

test("host forwards an unlisted result and denies its details", async () => {
  const run = await paged(page(0, 0, 2001, { listed: false }));
  await run.manifest(0);
  assert.equal(run.channel.closed, false);
  assert.equal(run.channel.messages.at(-1).result.total, 2001);
  await run.detail("f1");
  denied(run, 3);
});

test("host opens only a listed closed file and checks each reply against the list", async () => {
  const listed = () => page(0, 2, 2, { files: [{ ...added(1), closed: "large" }, added(2)] });
  const closed = { kind: "closed", reason: "large", old: null, new: { size: 600000, oid: "ab".repeat(20) }, openable: true };
  const text = { kind: "text", total: 0, after: 0, outline: null, rest: 0, hunks: [] };
  const run = await respond(call => call.fileId === "f1" && !call.open ? closed : text, listed());
  await run.manifest(0); await run.detail("f1"); await run.detail("f1", true);
  assert.equal(run.channel.closed, false);
  assert.equal(run.channel.messages.at(-1).result.detail.kind, "text");
  assert.equal(run.host.calls.at(-1).body.open, true);
  await run.detail("f2", true);
  denied(run, 5, "open for a file that is not closed");
  for (const [name, detail, file, open] of [
    ["content without an open", text, "f1", false],
    ["closed after an open", closed, "f1", true],
    ["another reason", { ...closed, reason: "lockfile" }, "f1", false],
    ["closed for another file", closed, "f2", false],
  ]) {
    const bad = await respond(() => detail, listed());
    await bad.manifest(0); await bad.detail(file, open);
    denied(bad, 4, name);
    assert.match(bad.host.status.textContent, /Invalid backend response/, name);
  }
});

// US-029: pages of a diff that only adds lines, 4 rows for f1 and f3 and 2 for
// f2. f3 is closed.
const listed = () => page(0, 3, 3, { files: [added(1), added(2), { ...added(3), closed: "lockfile" }] });
const rows = (after, count, total, extra = {}) => ({ kind: "text", total, after, outline: null, rest: 0, hunks: [{ oldStart: 0, oldCount: 0, newStart: after + 1, newCount: count, continues: after > 0,
  rows: Array.from({ length: count }, (_, index) => ({ kind: "addition", old: null, new: after + index + 1, text: "line", ending: "lf", cut: null })), ...extra }] });
const pageOf = call => call.fileId === "f2" ? rows(0, 2, 2) : rows(call.after, 2, 4);
async function detailed(detail = pageOf, ...lists) {
  const run = await respond(detail, listed(), ...lists);
  await run.manifest(0);
  return run;
}

test("host relays the consecutive pages of one detail", async () => {
  const run = await detailed();
  await run.detail("f1"); await run.detail("f1", false, 2);
  await run.detail("f3", true); await run.detail("f3", true, 2);
  await run.detail("f1"); await run.detail("f1");
  assert.equal(run.channel.closed, false, "a detail may be read again from the start");
  assert.deepEqual(run.channel.messages.slice(3).map(message => message.result.detail.after), [0, 2, 0, 2, 0, 0]);
});

// SR-17: the viewer cannot make the host skip or join pages.
test("host allows only the first or the exact next page of the same detail", async () => {
  for (const [name, before, last] of [
    ["a later page first", [], ["f1", false, 2]],
    ["gap", [["f1", false, 0]], ["f1", false, 3]],
    ["overlap", [["f1", false, 0]], ["f1", false, 1]],
    ["another file", [["f1", false, 0]], ["f2", false, 2]],
    ["another open value", [["f3", true, 0]], ["f3", false, 2]],
    ["after the last page", [["f1", false, 0], ["f1", false, 2]], ["f1", false, 4]],
    ["repeated last page", [["f1", false, 0], ["f1", false, 2]], ["f1", false, 2]],
  ]) {
    const run = await detailed();
    for (const call of before) await run.detail(...call);
    assert.equal(run.channel.closed, false, name);
    await run.detail(...last);
    denied(run, 3 + before.length, name);
    assert.match(run.host.status.textContent, /Viewer request denied/, name);
  }
});

test("a list or session request discards the pages of a detail", async () => {
  const relisted = await detailed(pageOf, listed());
  await relisted.detail("f1"); await relisted.manifest(0); await relisted.detail("f1", false, 2);
  denied(relisted, 5);
  const reread = await detailed(pageOf, listed());
  await reread.detail("f1"); await reread.session(); await reread.manifest(0); await reread.detail("f1", false, 2);
  denied(reread, 6);
});

test("an unavailable page ends its detail, not the session", async () => {
  const run = await detailed(call => call.after === 0 ? rows(0, 2, 4) : { kind: "unavailable", reason: "changed" });
  await run.detail("f3", true); await run.detail("f3", true, 2);
  assert.equal(run.channel.closed, false);
  assert.equal(run.channel.messages.at(-1).result.detail.reason, "changed");
  await run.detail("f3", true, 2);
  denied(run, 5);
});

// US-036: the real host refuses sizes that do not describe one long line.
test("host checks the sizes of a shortened row", async () => {
  const shortened = cut => { const page = rows(0, 2, 2); Object.assign(page.hunks[0].rows[1], { text: "x".repeat(512), cut }); return page; };
  const good = await detailed(() => shortened({ before: 1000, after: 2585 }));
  await good.detail("f2");
  assert.equal(good.channel.closed, false);
  for (const cut of [{ before: 1000, after: 2584 }, { before: 1000 }, { before: 0, after: 4 * 1024 * 1024 }, { before: -1, after: 9000 }, undefined]) {
    const run = await detailed(() => shortened(cut));
    await run.detail("f2");
    denied(run, 4, `${JSON.stringify(cut)}`);
    assert.match(run.host.status.textContent, /Invalid backend response/);
  }
});

test("host rejects inconsistent detail pages from the backend", async () => {
  for (const [name, second] of [
    ["gap", rows(3, 1, 4)],
    ["overlap", rows(1, 2, 4)],
    ["repeated page", rows(0, 2, 4)],
    ["changed total", rows(2, 2, 5)],
    ["empty page", { kind: "text", total: 4, after: 2, outline: null, rest: 0, hunks: [] }],
    ["wrong continues", rows(2, 2, 4, { continues: false })],
    ["lines that do not follow", { ...rows(3, 1, 4), after: 2 }],
    ["another kind", { kind: "metadata" }],
  ]) {
    const run = await detailed(call => call.after === 0 ? rows(0, 2, 4) : second);
    await run.detail("f1"); await run.detail("f1", false, 2);
    denied(run, 5, name);
    assert.equal(run.channel.messages.length, 4, name);
    assert.match(run.host.status.textContent, /Invalid backend response/, name);
  }
  const ended = await detailed(call => { const page = rows(call.after, 2, 4); page.hunks[0].rows[1].ending = "none"; return page; });
  await ended.detail("f1"); await ended.detail("f1", false, 2);
  denied(ended, 5, "rows after the end of the file");
  const first = await detailed(() => rows(0, 2, 4, { continues: true }));
  await first.detail("f1");
  denied(first, 4, "a first page that continues");
});

// US-033, SR-10 to SR-14, SR-17, SR-40.
const refreshed = (outcome, generation, extra = {}) => ({ id: "demo-a", generation, outcome, ...extra });
async function refreshable(refreshes, lists = []) {
  const run = await connected({ detail: pageOf, pages: [listed(), ...lists], scopes: [...both, "diff:refresh"], refreshes });
  await run.manifest(0);
  return run;
}

test("host relays a refresh only with its scope, resource and generation", async () => {
  for (const [name, scopes, fields] of [
    ["no scope", both, {}],
    ["only the scope to refresh is missing", ["diff:read"], {}],
    ["another generation", [...both, "diff:refresh"], { generation: 2 }],
    ["another comparison", [...both, "diff:refresh"], { resource: "demo-b" }],
    ["additional field", [...both, "diff:refresh"], { after: 0 }],
  ]) {
    const run = await connected({ detail: pageOf, pages: [], scopes, refreshes: [refreshed("refreshed", 2)] });
    await run.refresh(fields);
    denied(run, 2, name);
    assert.match(run.host.status.textContent, /Viewer request denied/, name);
  }
  const only = await connected({ detail: pageOf, pages: [listed()], scopes: ["diff:refresh"], refreshes: [refreshed("refreshed", 2)] });
  await only.refresh();
  assert.equal(only.channel.closed, false);
  await only.manifest(0);
  denied(only, 3, "a refresh scope does not allow reading");
  const early = await setup();
  const channel = connect(early);
  await channel.request({ v: 11, id: 1, op: "diff:refresh", resource: "demo-a", generation: 1 });
  assert.equal(early.calls.length, 1);
  assert.equal(channel.closed, true, "before the session was read");
});

test("host allows 35 seconds for a refresh and 5 for every other request", async () => {
  const run = await refreshable([refreshed("changed", 1)]);
  assert.ok(run.host.delays.every(delay => delay === 5000));
  await run.refresh();
  assert.equal(run.host.delays.at(-1), 35000);
  await run.detail("f1");
  assert.equal(run.host.delays.at(-1), 5000);
});

test("closing the page or another request ends a pending refresh", async () => {
  for (const [name, end] of [
    ["page closed", (host, channel) => host.unload()],
    ["time limit", host => host.expire()],
    ["concurrent request", (host, channel) => channel.request({ v: 11, id: 3, op: "diff:refresh", resource: "demo-a", generation: 1 })],
  ]) {
    let finish;
    const host = await setup({ rpc: options => {
      const call = JSON.parse(options.body);
      if (call.op === "session:read") return jsonResponse({ v: 11, id: call.id, result: { comparison: "demo-a", generation: 1, scopes: [...both, "diff:refresh"] } });
      return new Promise((resolve, reject) => { finish = resolve; options.signal.addEventListener("abort", () => reject(new Error("aborted"))); });
    } });
    const channel = connect(host);
    await channel.request({ v: 11, id: 1, op: "session:read", resource: null });
    const request = channel.request({ v: 11, id: 2, op: "diff:refresh", resource: "demo-a", generation: 1 });
    await tick();
    await end(host, channel);
    assert.equal(host.pending.aborted, true, name);
    finish(jsonResponse({ v: 11, id: 2, result: refreshed("refreshed", 2) }));
    await request;
    assert.equal(channel.closed, true, name);
    assert.equal(channel.messages.length, 2, name);
    assert.equal(host.calls.length, 3, name);
  }
});

test("a successful refresh discards the list, the detail and the old generation", async () => {
  const next = () => ({ ...listed(), generation: 2 });
  const run = await refreshable([refreshed("refreshed", 2)], [next()]);
  await run.detail("f1"); await run.refresh();
  assert.equal(run.channel.closed, false);
  assert.equal(run.channel.messages.at(-1).result.generation, 2);
  await run.send("diff:manifest", { after: 0, generation: 2 });
  await run.detail("f1", false, 0, 2); await run.detail("f1", false, 2, 2);
  assert.equal(run.channel.closed, false);
  for (const [name, request] of [
    ["the old generation", run => run.manifest(0)],
    ["a detail without the new list", run => run.detail("f1", false, 0, 2)],
    ["the next page of the old detail", run => run.detail("f1", false, 2, 2)],
    ["the next page of the old list", run => run.send("diff:manifest", { after: 3, generation: 2 })],
    ["a refresh of the old generation", run => run.refresh()],
  ]) {
    const run = await refreshable([refreshed("refreshed", 2)]);
    await run.detail("f1"); await run.refresh(); await request(run);
    denied(run, 5, name);
    assert.match(run.host.status.textContent, /Viewer request denied/, name);
  }
});

test("a failed refresh keeps the generation, the list and the position in the detail", async () => {
  for (const outcome of ["changed", "limit", "unsupported", "unreadable"]) {
    const run = await refreshable([refreshed(outcome, 1), refreshed(outcome, 1), refreshed("refreshed", 2)]);
    await run.detail("f1"); await run.refresh();
    await run.detail("f1", false, 2);
    assert.equal(run.channel.closed, false, outcome);
    assert.equal(run.channel.messages.at(-1).result.detail.after, 2);
    await run.detail("f3", true); await run.refresh(); await run.detail("f3", true, 2); await run.detail("f2");
    assert.equal(run.channel.closed, false, outcome);
    await run.refresh();
    assert.equal(run.channel.messages.at(-1).result.outcome, "refreshed");
  }
});

test("host rejects every unexpected refresh reply", async () => {
  for (const [name, reply] of [
    ["repeated generation", refreshed("refreshed", 1)],
    ["skipped generation", refreshed("refreshed", 3)],
    ["failure with the next generation", refreshed("limit", 2)],
    ["unknown outcome", refreshed("partial", 1)],
    ["unknown outcome with the next generation", refreshed("partial", 2)],
    ["additional field", refreshed("changed", 1, { path: "x" })],
    ["another comparison", refreshed("refreshed", 2, { id: "demo-b" })],
    ["no reply", undefined],
  ]) {
    const run = await refreshable([reply]);
    await run.refresh();
    denied(run, 4, name);
    assert.equal(run.channel.messages.length, 3, name);
    assert.match(run.host.status.textContent, /Invalid backend response/, name);
  }
});

// US-041, SR-10 to SR-14, SR-17: unchanged lines. A modified file with a change
// at line 21 of 60 lines on two pages, and a closed one.
const modified = number => ({ ...added(number), change: "modified", oldPath: added(number).newPath, oldMode: "100644" });
const unchanged = (line, extra = {}) => ({ kind: "context", old: line, new: line, text: `line ${line}`, ending: "lf", cut: null, ...extra });
const edited = line => [{ ...unchanged(line), kind: "deletion", new: null }, { ...unchanged(line), kind: "addition", old: null, text: "new" }];
const gapped = call => ({ kind: "text", total: 4, after: call.after, outline: null, rest: 19, hunks: [
  { oldStart: 21 + 10 * call.after, oldCount: 1, newStart: 21 + 10 * call.after, newCount: 1, continues: false, rows: edited(21 + 10 * call.after) }] });
const linesOf = ({ start, count }) => ({ kind: "lines", rows: Array.from({ length: count }, (_, index) => unchanged(start + index)) });
async function withContext({ context = linesOf, scopes = [...both, "context:read"], refreshes, open = false, more = true } = {}) {
  const lists = [page(0, 2, 2, { files: [modified(1), { ...modified(2), closed: "large" }] })];
  const run = await connected({ detail: gapped, pages: lists, scopes, refreshes, context });
  await run.manifest(0);
  const file = open ? "f2" : "f1";
  await run.detail(file, open);
  if (more) await run.detail(file, open, 2);
  run.context = (start, count, fields = {}) => run.send("context:read", { fileId: file, open, start, count, edge: "start", ...fields });
  return run;
}

test("host relays unchanged lines of each gap and keeps the position in the detail", async () => {
  const run = await withContext({ more: false });
  await run.context(1, 20); await run.context(20, 1, { edge: "end" });
  await run.detail("f1", false, 2);
  await run.context(22, 19); await run.context(42, 19); await run.context(60, 1);
  assert.equal(run.channel.closed, false);
  assert.equal(run.channel.messages.at(-1).result.context.rows[0].text, "line 60");
  assert.deepEqual(run.host.calls.at(-1).body, { v: 11, id: 9, op: "context:read", resource: "demo-a", generation: 1, fileId: "f1", open: false, start: 60, count: 1, edge: "start" });
  assert.ok(run.host.delays.every(delay => delay === 5000));
});

test("host denies every request for lines that the detail does not hide", async () => {
  for (const [name, start, count, fields, options] of [
    ["no scope", 1, 2, {}, { scopes: [...both, "diff:refresh"] }],
    ["over a hunk", 20, 2],
    ["over two gaps", 1, 60],
    ["a changed line", 21, 1],
    ["after the last line", 60, 2],
    ["after the last loaded hunk", 42, 1, {}, { more: false }],
    ["another file", 1, 2, { fileId: "f2" }],
    ["a file that is not listed", 1, 2, { fileId: "f3" }],
    ["open for a file that is not closed", 1, 2, { open: true }],
    ["an opened file without open", 1, 2, { open: false }, { open: true }],
    ["another generation", 1, 2, { generation: 2 }],
    ["another comparison", 1, 2, { resource: "demo-b" }],
    ["no line", 1, 0],
    ["another field", 1, 2, { path: "x" }],
  ]) {
    const run = await withContext(options);
    const calls = run.host.calls.length;
    await run.context(start, count, fields);
    denied(run, calls, name);
    assert.match(run.host.status.textContent, /Viewer request denied/, name);
  }
  const opened = await withContext({ open: true });
  await opened.context(1, 20);
  assert.equal(opened.channel.closed, false);
});

test("host denies unchanged lines after a session read or a refresh", async () => {
  const reread = await withContext();
  await reread.session(); await reread.context(1, 2);
  denied(reread, 6);
  const changed = await withContext({ refreshes: [refreshed("refreshed", 2)], scopes: [...both, "context:read", "diff:refresh"] });
  await changed.refresh(); await changed.context(1, 2, { generation: 2 });
  denied(changed, 6);
  const kept = await withContext({ refreshes: [refreshed("changed", 1)], scopes: [...both, "context:read", "diff:refresh"] });
  await kept.refresh(); await kept.context(1, 2);
  assert.equal(kept.channel.closed, false);
  const only = await connected({ detail: gapped, pages: [], scopes: ["context:read"], context: linesOf });
  await only.manifest(0);
  denied(only, 2, "the scope gives nothing else");
});

test("host refuses lines that are not exactly those of the request", async () => {
  const rows = (...numbers) => ({ kind: "lines", rows: numbers.map(number => unchanged(number)) });
  for (const [name, context, edge = "start"] of [
    ["a hole", rows(2, 4)],
    ["the wrong edge", rows(3, 4)],
    ["the other wrong edge", rows(2, 3), "end"],
    ["more lines", rows(2, 3, 4, 5)],
    ["no lines", rows()],
    ["another old number", { kind: "lines", rows: [unchanged(2, { old: 3 })] }],
    ["the end of the file", { kind: "lines", rows: [unchanged(2, { ending: "none" })] }],
    ["too long a wait", { kind: "wait", seconds: 301 }],
    ["a detail", { kind: "metadata" }],
  ]) {
    const run = await withContext({ context: () => context });
    await run.context(2, 3, { edge });
    denied(run, 6, name);
    assert.match(run.host.status.textContent, /Invalid backend response/, name);
    assert.equal(run.channel.messages.length, 5, name);
  }
  for (const [context, edge] of [[rows(2), "start"], [rows(3, 4), "end"], [{ kind: "wait", seconds: 300 }, "end"], [{ kind: "unavailable", reason: "limit" }, "end"]]) {
    const run = await withContext({ context: () => context });
    await run.context(2, 3, { edge }); await run.context(2, 3, { edge });
    assert.equal(run.channel.closed, false);
  }
});

// US-051, SR-14, SR-17: a position for each file. Every hunk edits one line, so
// it has 2 rows. `per` is the number of hunks on a page, and `end` the last line.
// f3 and f5 are closed, f4 is never text, and the later pages of f5 are unavailable.
const texts = {
  f1: { lines: [11, 31, 51], per: 1, end: 60 },
  f2: { lines: [21, 41], per: 1, end: 70 },
  f3: { lines: [6, 26, 36, 56], per: 2, end: 56 },
  f5: { lines: [16, 46], per: 1, end: 50 },
};
const isClosed = fileId => fileId === "f3" || fileId === "f5";
const severalFiles = () => [1, 2, 3, 4, 5].map(number => ({ ...modified(number), closed: isClosed(`f${number}`) ? "large" : null }));
function severalDetail({ fileId, open, after }) {
  if (fileId === "f4") return { kind: "metadata" };
  if (isClosed(fileId) && !open) {
    const content = { size: 600000, oid: "ab".repeat(20) };
    return { kind: "closed", reason: "large", old: content, new: content, openable: true };
  }
  if (fileId === "f5" && after > 0) return { kind: "unavailable", reason: "changed" };
  const { lines, per, end } = texts[fileId];
  return { kind: "text", total: 2 * lines.length, after, outline: null, rest: end - lines.at(-1),
    hunks: lines.slice(after / 2, after / 2 + per).map(line => ({ oldStart: line, oldCount: 1, newStart: line, newCount: 1, continues: false, rows: edited(line) })) };
}
async function several(refreshes = [], detail = severalDetail) {
  const list = generation => page(0, 5, 5, { files: severalFiles(), generation });
  const run = await connected({ detail, pages: [list(1), list(refreshes.at(-1)?.generation ?? 1)], scopes: [...both, "context:read", "diff:refresh"], refreshes, context: linesOf });
  await run.manifest(0);
  run.lines = (fileId, start, count, open = false, generation = 1) => run.send("context:read", { fileId, open, start, count, edge: "start", generation });
  return run;
}

test("host relays the pages and unchanged lines of several files in turn", async () => {
  const run = await several();
  await run.detail("f1"); await run.detail("f2"); await run.detail("f3", true);
  await run.detail("f1", false, 2); await run.detail("f3", true, 4); await run.detail("f2", false, 2); await run.detail("f1", false, 4);
  await run.lines("f1", 1, 10); await run.lines("f2", 42, 29); await run.lines("f3", 37, 19, true); await run.lines("f1", 52, 9);
  assert.equal(run.channel.closed, false);
  assert.deepEqual(run.channel.messages.slice(3, 10).map(({ result }) => [result.fileId, result.detail.after]),
    [["f1", 0], ["f2", 0], ["f3", 0], ["f1", 2], ["f3", 4], ["f2", 2], ["f1", 4]]);
  assert.deepEqual(run.channel.messages.slice(10).map(({ result }) => [result.fileId, result.context.rows.length]),
    [["f1", 10], ["f2", 29], ["f3", 19], ["f1", 9]]);
});

test("a detail of another kind keeps the positions of the other files", async () => {
  for (const [name, calls] of [
    ["metadata", [["f4"]]],
    ["closed", [["f3"]]],
    ["an unavailable later page", [["f5", true], ["f5", true, 2]]],
  ]) {
    const run = await several();
    await run.detail("f1"); await run.detail("f2");
    for (const call of calls) await run.detail(...call);
    await run.lines("f1", 1, 10); await run.detail("f1", false, 2); await run.lines("f2", 1, 20); await run.detail("f2", false, 2);
    assert.equal(run.channel.closed, false, name);
  }
});

test("host denies what does not follow from the replies for the same file", async () => {
  for (const [name, before, last] of [
    ["the next page of another file", [["f1"], ["f1", false, 2], ["f2"]], run => run.detail("f2", false, 4)],
    ["the next page of the file read last", [["f1"], ["f2"], ["f2", false, 2], ["f3", true]], run => run.detail("f1", false, 4)],
    ["a repeated page", [["f1"], ["f1", false, 2], ["f2"]], run => run.detail("f1", false, 2)],
    ["a page after the last one", [["f2"], ["f2", false, 2], ["f1"]], run => run.detail("f2", false, 4)],
    ["a page with another open value", [["f3", true], ["f1"]], run => run.detail("f3", false, 4)],
    ["a page of a file that was not read", [["f1"]], run => run.detail("f2", false, 2)],
    ["the old page after a new first page", [["f1"], ["f1", false, 2], ["f2"], ["f1"]], run => run.detail("f1", false, 4)],
    ["the old page after a new first page that is closed", [["f3", true], ["f1"], ["f3"]], run => run.detail("f3", true, 4)],
    ["a page after an unavailable one", [["f5", true], ["f1"], ["f5", true, 2]], run => run.detail("f5", true, 2)],
    ["lines that only another file hides", [["f1"], ["f2"]], run => run.lines("f1", 1, 20)],
    ["lines that only the file read last hides", [["f2"], ["f1"], ["f1", false, 2]], run => run.lines("f2", 22, 2)],
    ["lines of a file that was not read", [["f1"]], run => run.lines("f2", 1, 2)],
    ["lines with another open value", [["f3", true], ["f1"]], run => run.lines("f3", 1, 2)],
    ["lines of a later page after a new first page", [["f1"], ["f1", false, 2], ["f2"], ["f1"]], run => run.lines("f1", 12, 2)],
    ["lines after a new first page that is closed", [["f3", true], ["f1"], ["f3"]], run => run.lines("f3", 1, 2, true)],
    ["lines after an unavailable page", [["f5", true], ["f1"], ["f5", true, 2]], run => run.lines("f5", 1, 2, true)],
  ]) {
    const run = await several();
    for (const call of before) await run.detail(...call);
    assert.equal(run.channel.closed, false, name);
    await last(run);
    denied(run, 3 + before.length, name);
    assert.match(run.host.status.textContent, /Viewer request denied/, name);
  }
});

test("a session read, a new list and a successful refresh remove every position", async () => {
  for (const [name, generation, reset] of [
    ["session read", 1, run => run.session()],
    ["session read and list", 1, async run => { await run.session(); await run.manifest(0); }],
    ["new list", 1, run => run.manifest(0)],
    ["refresh", 2, run => run.refresh()],
    ["refresh and list", 2, async run => { await run.refresh(); await run.send("diff:manifest", { after: 0, generation: 2 }); }],
  ]) {
    for (const fileId of ["f1", "f2", "f3"]) {
      const open = fileId === "f3";
      for (const last of [
        run => run.detail(fileId, open, open ? 4 : 2, generation),
        run => run.lines(fileId, 1, 2, open, generation),
      ]) {
        const run = await several([refreshed("refreshed", 2)].slice(0, generation - 1));
        await run.detail("f1"); await run.detail("f2"); await run.detail("f3", true);
        await reset(run);
        assert.equal(run.channel.closed, false, `${name} ${fileId}`);
        const calls = run.host.calls.length;
        await last(run);
        denied(run, calls, `${name} ${fileId}`);
        assert.match(run.host.status.textContent, /Viewer request denied/, name);
      }
    }
  }
});

test("a failed refresh keeps the position of every file", async () => {
  const run = await several([refreshed("changed", 1)]);
  await run.detail("f1"); await run.detail("f2"); await run.detail("f3", true);
  await run.refresh();
  await run.lines("f1", 1, 10); await run.detail("f1", false, 2);
  await run.lines("f3", 7, 19, true); await run.detail("f3", true, 4);
  await run.lines("f2", 1, 20); await run.detail("f2", false, 2);
  assert.equal(run.channel.closed, false);
});

test("host rejects a page from the backend that fits only another file", async () => {
  const run = await several([], call => severalDetail(call.fileId === "f2" && call.after > 0 ? { ...call, fileId: "f1" } : call));
  await run.detail("f1"); await run.detail("f2"); await run.detail("f2", false, 2);
  denied(run, 6);
  assert.match(run.host.status.textContent, /Invalid backend response/);
});

// The expected answer comes from this model alone. It knows, for each file, the
// `open` value and the number of rows received since its last first page.
function createModel() {
  let listed = 0;
  let generation = 1;
  let read = {};
  // The lines before, between and after the received hunks.
  const hidden = fileId => {
    const { lines, end } = texts[fileId];
    const known = lines.slice(0, read[fileId].rows / 2);
    const gaps = known.map((line, index) => [index === 0 ? 1 : known[index - 1] + 1, line - 1]);
    return known.length === lines.length && end > lines.at(-1) ? [...gaps, [lines.at(-1) + 1, end]] : gaps;
  };
  const next = fileId => read[fileId] && read[fileId].rows < 2 * texts[fileId].lines.length ? read[fileId].rows : undefined;
  return {
    hidden, next, files: () => Object.keys(read),
    generation: () => generation, listed: () => listed,
    permits(request) {
      const { op, fileId, open, after, start, count } = request;
      if (op === "session:read") return true;
      if (request.generation !== generation) return false;
      if (op === "diff:refresh") return true;
      if (op === "diff:manifest") return after === 0 || (after === listed && listed < 5);
      if (op === "context:read") return read[fileId]?.open === open && hidden(fileId).some(([first, last]) => first <= start && start + count - 1 <= last);
      if (listed < 5 || (open && !isClosed(fileId))) return false;
      return after === 0 || (read[fileId]?.open === open && next(fileId) === after);
    },
    replied({ op, fileId, open, after }, result) {
      if (op === "session:read") { listed = 0; read = {}; }
      if (op === "diff:manifest") { listed = after + result.files.length; read = {}; }
      if (op === "diff:refresh" && result.outcome === "refreshed") { generation++; listed = 0; read = {}; }
      if (op === "diff:detail") {
        delete read[fileId];
        if (result.detail.kind === "text") read[fileId] = { open, rows: after + 2 * result.detail.hunks.length };
      }
    },
  };
}

test("generated requests for several files are permitted exactly as in a simple model", async t => {
  let seed = 51;
  const random = below => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return Math.floor(seed / 2 ** 32 * below);
  };
  const pick = values => values[random(values.length)];
  const counts = {};
  for (let sequence = 0; sequence < 3000; sequence++) {
    const model = createModel();
    let result;
    const host = await setup({ rpc: options => {
      const call = JSON.parse(options.body);
      const base = { id: "demo-a", generation: call.generation };
      result = call.op === "session:read" ? { comparison: "demo-a", generation: model.generation(), scopes: [...both, "context:read", "diff:refresh"] } :
        call.op === "diff:manifest" ? page(call.after, 0, 5, { files: severalFiles().slice(call.after, call.after + 3), generation: call.generation }) :
        call.op === "diff:refresh" ? pick([refreshed("refreshed", call.generation + 1), refreshed("changed", call.generation)]) :
        call.op === "context:read" ? { ...base, fileId: call.fileId, start: call.start, context: linesOf(call) } :
        { ...base, fileId: call.fileId, detail: severalDetail(call) };
      return jsonResponse({ v: 11, id: call.id, result });
    } });
    const channel = connect(host);
    // Mostly requests that could follow, from the position of any file.
    const choose = () => {
      const choice = random(100);
      if (choice < 2) return { op: "session:read" };
      if (model.listed() < 5 ? choice < 95 : choice < 4) return { op: "diff:manifest", after: random(20) ? model.listed() % 5 : random(5) };
      if (choice < 8) return { op: "diff:refresh" };
      const fileId = pick(["f1", "f2", "f3", "f4", "f5"]);
      const other = pick([fileId, fileId, fileId, fileId, ...model.files()]);
      const open = isClosed(fileId) ? random(12) > 0 : random(60) === 0;
      if (choice < 60 || !model.files().includes(other)) return { op: "diff:detail", fileId, open, after: random(3) ? model.next(other) ?? 0 : random(20) ? 0 : 2 * random(5) };
      const [first, last] = pick(model.hidden(other));
      const start = first + random(last - first + 1);
      return { op: "context:read", fileId, open, start, count: 1 + random(last - start + 1) + (random(20) ? 0 : 1), edge: "start" };
    };
    const history = [];
    for (let id = 1; id <= 60 && !channel.closed; id++) {
      const chosen = id === 1 ? { op: "session:read" } : choose();
      const request = { v: 11, id, resource: chosen.op === "session:read" ? null : "demo-a",
        ...(chosen.op === "session:read" ? {} : { generation: model.generation() > 1 && random(200) === 0 ? model.generation() - 1 : model.generation() }), ...chosen };
      history.push(request);
      const permitted = model.permits(request);
      const calls = host.calls.length;
      await channel.request(request);
      const trace = () => `sequence ${sequence}: ${JSON.stringify(history)}`;
      if (host.calls.length !== calls + (permitted ? 1 : 0) || channel.closed === permitted) assert.fail(`expected ${permitted ? "permitted" : "denied"}, ${trace()}`);
      if (permitted) model.replied(request, result);
      const kind = `${request.op}${request.op === "diff:detail" && request.after > 0 ? " later" : ""}`;
      (counts[kind] ??= { permitted: 0, denied: 0 })[permitted ? "permitted" : "denied"]++;
    }
  }
  t.diagnostic(JSON.stringify(counts));
  for (const kind of ["diff:detail later", "context:read"]) {
    assert.ok(counts[kind].permitted > 1000 && counts[kind].denied > 300, `${kind} ${JSON.stringify(counts[kind])}`);
  }
});

// SR-31: 2,000 files, each with 200 changed functions and 201 gaps on two pages.
test("the positions of 2,000 files use a bounded amount of memory, until the session ends", async t => {
  setFlagsFromString("--expose-gc");
  const collect = vm.runInNewContext("gc");
  const used = () => { collect(); return process.memoryUsage().heapUsed / 1024 / 1024; };
  const files = Array.from({ length: 2000 }, (_, index) => modified(index + 1));
  const line = index => 10 * index + 5;
  const detail = ({ fileId, after }) => ({ kind: "text", total: 400, after, rest: 10,
    outline: after > 0 ? null : { other: { deletions: 0, additions: 0 }, functions: Array.from({ length: 200 }, (_, index) => {
      const span = { start: line(index) - 2, end: line(index) + 2 };
      return { change: "changed", name: `function_${index}_of_${fileId}`, container: "", old: span, new: span, deletions: 1, additions: 1 };
    }) },
    hunks: Array.from({ length: 100 }, (_, index) => {
      const at = line(after / 2 + index);
      return { oldStart: at, oldCount: 1, newStart: at, newCount: 1, continues: false, rows: edited(at) };
    }) });
  const run = await connected({ detail, pages: [0, 1000].map(after => page(after, 0, 2000, { files: files.slice(after, after + 1000) })),
    scopes: [...both, "context:read"], context: linesOf });
  await run.manifest(0); await run.manifest(1000);
  // Only what the host keeps is measured.
  const forget = () => { run.channel.messages.length = 0; run.host.calls.length = 0; };
  forget();
  const before = used();
  for (const { id } of files) {
    await run.detail(id); await run.detail(id, false, 200);
    forget();
  }
  assert.equal(run.channel.closed, false);
  const kept = used() - before;
  for (const fileId of ["f1", "f1000", "f2000"]) await run.send("context:read", { fileId, open: false, start: 1996, count: 10, edge: "start" });
  assert.equal(run.channel.closed, false);
  forget();
  run.host.unload();
  const left = used() - before;
  t.diagnostic(`kept ${kept.toFixed(1)} MiB, ${left.toFixed(1)} MiB after the end`);
  assert.ok(kept < 200, `${kept} MiB`);
  assert.ok(left < 5, `${left} MiB after the end of the session`);
});

// ---- US-070: the device key of a shared page. SR-06, SR-16, SR-41, SR-42; TD-06 ----

const publicHost = "synthetic-demo.trycloudflare.com";
const challenge = "c".repeat(64);
const settle = async () => { for (let turn = 0; turn < 20; turn++) await new Promise(resolve => setTimeout(resolve, 1)); };

/** As much of IndexedDB as the host uses. The records outlive a page, as in a browser. */
function createStorage({ failing } = {}) {
  const storage = { records: new Map(), next: 1, opened: 0, log: [] };
  const later = action => setImmediate(action);
  storage.indexedDB = {
    open(name) {
      storage.opened++;
      const request = {};
      if (failing === "hangs") return request;
      const answer = failing === "late" ? action => (storage.late ??= []).push(action) : later;
      answer(() => {
        if (failing === "open") return request.onerror();
        request.result = {
          close() {},
          transaction(_name, mode) {
            const transaction = { commit() {} };
            const work = [];
            const queue = action => { const inner = {}; work.push(() => { inner.result = action(); }); return inner; };
            transaction.objectStore = () => ({
              clear: () => { storage.log.push("clear"); return queue(() => storage.records.clear()); },
              delete: id => { storage.log.push("delete"); return queue(() => { storage.records.delete(id); }); },
              add: value => { storage.log.push("add"); if (failing === "add") throw new Error("not storable"); return queue(() => { storage.records.set(storage.next, value); return storage.next++; }); },
              openCursor: () => queue(() => { const [first] = storage.records; return first ? { primaryKey: first[0], value: first[1] } : null; }),
            });
            assert.ok(["readonly", "readwrite"].includes(mode));
            later(() => { for (const action of work) action(); transaction.oncomplete?.(); });
            return transaction;
          },
        };
        request.onsuccess();
      });
      return request;
    },
  };
  return storage;
}

const refused = status => ({ ok: false, status });
const answers = { challenge: () => jsonResponse({ challenge }), continue: () => jsonResponse({ token }), redeem: () => jsonResponse({ token }) };

/** A shared page. `replies` can replace the answer of a route by its last word. */
async function visit(storage, { ticket: withTicket = false, replies = {}, ...options } = {}) {
  const host = await setup({
    hostname: publicHost,
    fragment: withTicket ? "#ticket=" + ticket : "",
    session: (path, body) => ({ ...answers, ...replies })[path.split("/").at(-1)](body),
    globals: { crypto: { subtle: globalThis.crypto.subtle, randomUUID: () => marker }, CryptoKey, indexedDB: storage.indexedDB },
    ...options,
  });
  await settle();
  return host;
}

/** A page that has opened the link and connected its viewer. */
async function visited(options) {
  const storage = createStorage();
  const host = await visit(storage, { ticket: true, ...options });
  assert.equal(storage.records.size, 1);
  return { storage, host };
}

const paths = host => host.calls.map(call => call.path.split("/").at(-1));

test("a shared page stores a key that cannot be exported, and only then redeems with its public part", async () => {
  const storage = createStorage();
  storage.records.set(storage.next++, { old: true });
  let stored;
  const host = await visit(storage, { ticket: true, replies: { redeem: () => { stored = [...storage.records.values()]; return answers.redeem(); } } });
  assert.deepEqual(paths(host), ["redeem"]);
  assert.equal(stored.length, 1, "stored before the redemption, and the old one is gone");
  const [{ privateKey, publicKey }] = stored;
  assert.deepEqual(Object.keys(stored[0]).sort(), ["privateKey", "publicKey"]);
  assert.deepEqual([privateKey.type, privateKey.extractable, [...privateKey.usages]], ["private", false, ["sign"]]);
  await assert.rejects(globalThis.crypto.subtle.exportKey("pkcs8", privateKey));
  assert.match(publicKey, /^04[0-9a-f]{128}$/);
  assert.deepEqual(host.calls[0].body, { ticket, key: publicKey });
  assert.ok(host.frame);
});

test("without usable storage or keys a shared page redeems the ticket alone", async () => {
  for (const failing of ["open", "add"]) {
    const storage = createStorage({ failing });
    const host = await visit(storage, { ticket: true });
    assert.deepEqual(host.calls[0].body, { ticket }, failing);
    assert.equal(storage.records.size, 0);
    assert.ok(host.frame);
    host.unload();
  }
  const storage = createStorage();
  const host = await visit(storage, { ticket: true, globals: { crypto: { randomUUID: () => marker }, CryptoKey, indexedDB: storage.indexedDB } });
  assert.deepEqual(host.calls[0].body, { ticket });
  assert.equal(storage.records.size, 0);

  const hanging = await visit(createStorage({ failing: "hangs" }), { ticket: true });
  assert.equal(hanging.calls.length, 0);
  assert.deepEqual(hanging.delays, [2000], "the wait is bounded");
  hanging.expire();
  await settle();
  assert.deepEqual(hanging.calls[0].body, { ticket });

  // Storage that answers after the limit stores nothing that the backend does not know.
  const slow = createStorage({ failing: "late" });
  const late = await visit(slow, { ticket: true });
  late.expire();
  await settle();
  assert.deepEqual(late.calls[0].body, { ticket });
  while (slow.late.length > 0) { slow.late.shift()(); await settle(); }
  assert.equal(slow.records.size, 0);
  assert.equal(slow.log.includes("add"), false);

  const reloaded = await visit(createStorage());
  assert.equal(reloaded.status.textContent, "Missing or invalid launch ticket. Start a new Between invocation.");
  assert.equal(reloaded.calls.length, 0);
});

test("a reloaded shared page signs the challenge and continues", async () => {
  const { storage, host } = await visited();
  connect(host);
  host.unload();
  await settle();
  const [[id, { publicKey }]] = storage.records;
  const next = await visit(storage);
  assert.deepEqual(paths(next), ["challenge", "continue"]);
  assert.deepEqual(next.calls[0].body, { key: publicKey });
  const { signature, ...rest } = next.calls[1].body;
  assert.deepEqual(rest, { key: publicKey });
  const bytes = text => Uint8Array.from(Buffer.from(text, "hex"));
  const verifier = await globalThis.crypto.subtle.importKey("raw", bytes(publicKey), { name: "ECDSA", namedCurve: "P-256" }, false, ["verify"]);
  const text = `between continue-session v1\nhttps://${publicHost}\n${challenge}`;
  assert.equal(await globalThis.crypto.subtle.verify({ name: "ECDSA", hash: "SHA-256" }, verifier, bytes(signature), new TextEncoder().encode(text)), true);
  const channel = connect(next);
  await channel.request({ v: 11, id: 1, op: "session:read", resource: null });
  assert.equal(next.calls[2].headers.Authorization === "Bearer " + token, true);
  // The viewer gets the marker and the replies, as without a key.
  const received = JSON.stringify([next.sent, channel.messages, next.frame.src]);
  for (const secret of [token, challenge, publicKey, signature]) assert.equal(received.includes(secret), false);
  assert.deepEqual([...storage.records.values()].map(value => value.publicKey), [publicKey]);
  assert.equal(storage.records.has(id), false, "the key now belongs to this page");
});

test("a busy session is asked again for a limited time and keeps the key", async () => {
  const { storage, host } = await visited();
  host.unload();
  let busy = 2;
  const next = await visit(storage, { replies: { continue: () => busy-- > 0 ? refused(503) : answers.continue() } });
  assert.equal(next.status.textContent, "Waiting for an earlier request to end…");
  assert.equal(next.delays.at(-1), 1000);
  for (let turn = 0; turn < 2; turn++) { next.expire(); await settle(); }
  assert.deepEqual(paths(next), ["challenge", "continue", "challenge", "continue", "challenge", "continue"]);
  assert.ok(next.frame);
  next.unload();

  const never = await visit(storage, { replies: { challenge: () => refused(503) } });
  for (let turn = 0; turn < 40; turn++) { never.expire(); await settle(); }
  assert.equal(never.calls.length, 35);
  assert.equal(never.status.textContent, "The session could not be continued. Reload this page to try again.");
  assert.equal(storage.records.size, 1);
});

/** What Between answers when it has no place. It did nothing with the request. */
const full = () => ({ ...jsonResponse({ error: "request rejected" }), ok: false, status: 503 });
const summary = { v: 11, id: 1, op: "session:read", resource: null };

// US-071. The proof is in the headers, so that Between reads no body without one.
test("a shared page proves each request in its headers, and a local page only the RPC", async () => {
  const { storage, host } = await visited();
  const [{ publicKey }] = storage.records.values();
  await connect(host).request(summary);
  host.unload();
  const next = await visit(storage);
  const proofs = [...host.calls, ...next.calls].map(call => [call.path, call.headers.Authorization]);
  assert.equal(JSON.stringify(proofs) === JSON.stringify([
    ["/api/session/redeem", "Ticket " + ticket],
    ["/api/rpc", "Bearer " + token],
    ["/api/session/challenge", "Key " + publicKey],
    ["/api/session/continue", "Key " + publicKey],
  ]), true);
  const local = await setup();
  assert.deepEqual(Object.keys(local.calls[0].headers), ["Content-Type"]);
});

test("a shared page asks again for a redemption that was not processed, for a limited time", async () => {
  let turns = 3;
  const { host } = await visited({ replies: { redeem: () => turns-- > 0 ? full() : answers.redeem() } });
  for (let turn = 0; turn < 3; turn++) {
    assert.equal(host.frame, undefined);
    assert.equal(host.status.textContent, "Between is busy. Trying again…");
    assert.equal(host.delays.at(-1), 1000);
    host.expire();
    await settle();
  }
  assert.deepEqual(paths(host), Array(4).fill("redeem"));
  assert.ok(host.calls.every(call => JSON.stringify(call) === JSON.stringify(host.calls[0])));
  assert.ok(host.frame);

  const { storage, host: never } = await visited({ replies: { redeem: full } });
  for (let turn = 0; turn < 40; turn++) { never.expire(); await settle(); }
  assert.equal(never.calls.length, 35);
  assert.equal(never.status.textContent, "Session initialization failed. Reload this page to try again.");
  assert.equal(storage.records.size, 1);

  const { host: closed } = await visited({ replies: { redeem: full } });
  closed.unload();
  closed.expire();
  await settle();
  assert.equal(closed.calls.length, 1);
  assert.equal(closed.status.textContent, "Session closed. Start a new Between invocation.");
});

test("a shared page asks again for an RPC that was not processed, within one time limit", async () => {
  let turns = 3;
  const { host } = await visited({ rpc: () => turns-- > 0 ? full() : jsonResponse({ v: 11, id: 1, result: { comparison: "demo-a", generation: 1, scopes: ["session:read"] } }) });
  const channel = connect(host);
  const before = host.delays.length;
  const request = channel.request(summary);
  for (let turn = 0; turn < 3; turn++) { await settle(); host.wake(); }
  await request;
  assert.deepEqual(host.delays.slice(before), [5000, 250, 500, 1000], "one limit, and pauses");
  assert.equal(host.calls.length, 5);
  assert.equal(channel.messages.at(-1).result.comparison, "demo-a");
  assert.equal(host.removed, false);

  // The limit ends it in a pause, before the viewer stops waiting after 6 seconds.
  const { storage, host: never } = await visited({ rpc: full });
  const waiting = connect(never).request(summary);
  await settle();
  never.expire();
  await waiting;
  assert.equal(never.status.textContent, "Backend unavailable. Reload this page to try again.");
  assert.equal(never.pending.aborted, true);
  assert.equal(never.calls.length, 2);
  assert.equal(storage.records.size, 1);

  // Still one request at a time.
  const { host: twice } = await visited({ rpc: full });
  const eager = connect(twice);
  const first = eager.request(summary);
  await settle();
  await eager.request(summary);
  await first;
  assert.equal(twice.status.textContent, "Viewer request denied. Start a new Between invocation.");
  assert.equal(twice.calls.length, 2);
});

test("nothing that may have been processed is sent again", async () => {
  const other = body => ({ ...jsonResponse(body), ok: false, status: 503 });
  const lost = () => { throw new TypeError("network"); };
  const answersThatEnd = [() => refused(503), () => other({ error: "other" }), () => other({ error: "request rejected", more: 1 }), () => refused(408), () => refused(502), lost];
  for (const answer of answersThatEnd) {
    const { host } = await visited({ rpc: answer });
    await connect(host).request(summary);
    assert.equal(host.calls.length, 2);
    assert.equal(host.status.textContent, "Backend unavailable. Reload this page to try again.");
    const { host: opening } = await visited({ replies: { redeem: answer } });
    assert.equal(opening.calls.length, 1);
    assert.equal(opening.status.textContent, "Session initialization failed. Reload this page to try again.");
  }
  // A local session has no such answer, and its page never repeats.
  const unopened = await setup({ session: full });
  assert.equal(unopened.calls.length, 1);
  assert.equal(unopened.status.textContent, "Session initialization failed. Start a new Between invocation.");
  const local = await setup({ rpc: full });
  await connect(local).request(summary);
  assert.equal(local.calls.length, 2);
  assert.equal(local.removed, true);
});

test("a denied challenge ends the session and deletes the key", async () => {
  const { storage, host } = await visited();
  host.unload();
  const denied = await visit(storage, { replies: { challenge: () => refused(403) } });
  assert.equal(storage.records.size, 1, "one denial can come from an earlier page that is still opening the link");
  for (let turn = 0; turn < 4; turn++) { denied.expire(); await settle(); }
  assert.equal(denied.calls.length, 4);
  const waits = denied.delays.filter(delay => delay !== 5000 && delay !== 2000);
  assert.ok(waits.length === 3 && new Set(waits).size === 3 && waits.every(delay => delay >= 200 && delay < 1000), "two pages do not stay in step");
  assert.equal(denied.status.textContent, "This session has ended. Ask for a new link.");
  assert.equal(storage.records.size, 0);
  assert.equal(denied.frame, undefined);
});

test("a denied signature gets another challenge, because another request can use one up", async () => {
  const { storage, host } = await visited();
  host.unload();
  let denied = 1;
  const once = await visit(storage, { replies: { continue: () => denied-- > 0 ? refused(403) : answers.continue() } });
  once.expire();
  await settle();
  assert.ok(once.frame);
  once.unload();
  const always = await visit(storage, { replies: { continue: () => refused(403) } });
  for (let turn = 0; turn < 4; turn++) { always.expire(); await settle(); }
  assert.equal(always.calls.length, 8);
  assert.equal(always.status.textContent, "The session could not be continued. Reload this page to try again.");
  assert.equal(storage.records.size, 1, "the backend still has the session");
});

test("a failed network keeps the key", async () => {
  const lost = () => { throw new TypeError("network"); };
  for (const replies of [{ challenge: lost }, { continue: lost }, { challenge: () => refused(502) }]) {
    const { storage, host } = await visited();
    host.unload();
    const next = await visit(storage, { replies });
    assert.equal(next.status.textContent, "The session could not be continued. Reload this page to try again.");
    assert.equal(storage.records.size, 1);
    assert.ok((await visit(storage)).frame, "the next reload continues");
  }
  // The backend can have accepted the ticket before the answer was lost.
  const { storage, host } = await visited({ replies: { redeem: lost } });
  assert.equal(host.status.textContent, "Session initialization failed. Reload this page to try again.");
  assert.equal(storage.records.size, 1);
  const during = await visited({ rpc: lost });
  await connect(during.host).request({ v: 11, id: 1, op: "session:read", resource: null });
  assert.equal(during.host.status.textContent, "Backend unavailable. Reload this page to try again.");
  assert.equal(during.host.removed, true);
  assert.equal(during.storage.records.size, 1);
});

test("a viewer that breaks a rule or an invalid answer deletes the key", async () => {
  const summary = { v: 11, id: 1, op: "session:read", resource: null };
  const ends = {
    "wrong marker": host => { host.load(); host.message({ v: 1, kind: "ready", nonce: "wrong" }, [port()]); },
    "second load": host => { host.load(); host.load(); },
    "second bootstrap": host => { connect(host); host.message({ v: 1, kind: "ready", nonce: marker }, [port()]); },
    "unknown operation": host => connect(host).request({ ...summary, op: "session:other" }),
    "read without a session": host => connect(host).request({ v: 11, id: 1, op: "diff:manifest", resource: "demo-a", generation: 1, after: 0 }),
    "two at once": host => { const channel = connect(host); void channel.request(summary); return channel.request(summary); },
    "unreadable message": host => connect(host).onmessageerror(),
  };
  for (const [name, end] of Object.entries(ends)) {
    const { storage, host } = await visited();
    const before = storage.log.length;
    const ended = end(host);
    // It starts at once, and not after something else that takes time.
    if (name !== "two at once") assert.equal(storage.log[before], "clear", name);
    host.unload();
    await ended;
    await settle();
    assert.equal(storage.records.size, 0, name);
  }
  for (const [name, rpc] of Object.entries({ denied: () => refused(403), invalid: () => jsonResponse({ v: 11, id: 2, result: {} }) })) {
    const { storage, host } = await visited({ rpc });
    await connect(host).request(summary);
    await settle();
    assert.equal(storage.records.size, 0, name);
  }
  for (const replies of [{ challenge: () => jsonResponse({ challenge: "x" }) }, { continue: () => jsonResponse({ token, more: 1 }) }]) {
    const { storage, host } = await visited();
    host.unload();
    const next = await visit(storage, { replies });
    assert.equal(next.status.textContent, "Invalid backend response. Ask for a new link.");
    assert.equal(storage.records.size, 0);
    assert.equal(next.frame, undefined);
  }
  const storage = createStorage();
  await visit(storage, { ticket: true, replies: { redeem: () => refused(403) } });
  await settle();
  assert.equal(storage.records.size, 0, "denied ticket");
});

test("a page that lost its session to another one leaves the key to it", async () => {
  const { storage, host } = await visited({ rpc: () => refused(403) });
  const channel = connect(host);
  const second = await visit(storage);
  assert.ok(second.frame);
  await channel.request({ v: 11, id: 1, op: "session:read", resource: null });
  await settle();
  assert.equal(host.removed, true);
  assert.equal(storage.records.size, 1);
  assert.ok((await visit(storage)).frame);
});

test("closing a shared page keeps the key, and a page that comes back as it was reloads", async () => {
  const { storage, host } = await visited();
  const channel = connect(host);
  host.unload();
  await settle();
  assert.equal(channel.closed, true);
  assert.equal(storage.records.size, 1);
  host.show(false);
  assert.equal(host.location.reloads, 0);
  host.show(true);
  assert.equal(host.location.reloads, 1);
});

test("a page with a ticket uses the stored key, and continues with it when the ticket is used", async () => {
  const usedLink = { ticket: true, replies: { redeem: () => refused(403) } };
  const { storage, host } = await visited();
  host.unload();
  const [{ publicKey }] = storage.records.values();
  const next = await visit(storage, { ticket: true });
  assert.deepEqual(paths(next), ["redeem"]);
  assert.deepEqual(next.calls[0].body, { ticket, key: publicKey });
  assert.ok(next.frame);
  next.unload();
  const again = await visit(storage, usedLink);
  assert.deepEqual(paths(again), ["redeem", "challenge", "continue"]);
  assert.ok(again.frame);
  assert.deepEqual([...storage.records.values()].map(value => value.publicKey), [publicKey]);
  again.unload();

  const ended = await visit(storage, { ticket: true, replies: { redeem: () => refused(403), challenge: () => refused(403) } });
  for (let turn = 0; turn < 4; turn++) { ended.expire(); await settle(); }
  assert.equal(ended.status.textContent, "This session has ended. Ask for a new link.");
  assert.equal(storage.records.size, 0);
  // No key from before, so the one that was just made is of no use.
  const stranger = await visit(storage, usedLink);
  await settle();
  assert.deepEqual(paths(stranger), ["redeem"]);
  assert.equal(stranger.status.textContent, "Launch ticket denied or expired. Start a new Between invocation.");
  assert.equal(storage.records.size, 0);
  assert.equal(stranger.frame, undefined);
});

test("a stored key that is slow to load is not deleted", async () => {
  const { storage, host } = await visited();
  host.unload();
  const slow = createStorage({ failing: "late" });
  slow.records = storage.records;
  const next = await visit(slow, { ticket: true, replies: { redeem: () => refused(403) } });
  assert.equal(next.calls.length, 0);
  assert.deepEqual(next.delays, [2000]);
  next.expire();
  await settle();
  assert.deepEqual(next.calls.map(call => call.body), [{ ticket }]);
  assert.match(next.status.textContent, /^Launch ticket denied/);
  while (slow.late.length > 0) { slow.late.shift()(); await settle(); }
  assert.deepEqual(slow.log, []);
  assert.equal(storage.records.size, 1);
});

test("an invalid answer to a ticket is no reason to continue with the stored key", async () => {
  const { storage, host } = await visited();
  host.unload();
  const next = await visit(storage, { ticket: true, replies: { redeem: () => jsonResponse({ token: "x" }) } });
  await settle();
  assert.deepEqual(paths(next), ["redeem"]);
  assert.equal(next.frame, undefined);
  assert.match(next.status.textContent, /^Launch ticket denied/);
  assert.equal(storage.records.size, 0);
});

test("a link that is opened again in the tab of its page", async () => {
  const { host } = await visited();
  connect(host);
  host.changeHash();
  assert.equal(host.location.hash, "", "the ticket leaves the address");
  assert.equal(host.location.reloads, 0);
  assert.equal(host.removed, false);
  host.unload();
  host.changeHash();
  assert.equal(host.location.reloads, 1);
  const local = await setup();
  local.unload();
  local.changeHash();
  assert.equal(local.location.reloads, 0);
});

test("a stored value that is not such a key is not used", async () => {
  const pair = await globalThis.crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
  const publicKey = "04" + "a".repeat(128);
  for (const value of [{}, { publicKey }, { privateKey: "x", publicKey }, { privateKey: pair.privateKey, publicKey }]) {
    const storage = createStorage();
    storage.records.set(storage.next++, value);
    const host = await visit(storage);
    assert.equal(host.calls.length, 0);
    assert.match(host.status.textContent, /^Missing or invalid launch ticket/);
    const opened = await visit(storage, { ticket: true });
    assert.notEqual(opened.calls[0].body.key, publicKey);
    assert.deepEqual([...storage.records.values()].map(stored => stored.publicKey), [opened.calls[0].body.key]);
  }
});

test("a local page uses neither storage nor keys", async () => {
  const touched = [];
  const trap = name => ({ get() { touched.push(name); }, enumerable: true, configurable: true });
  const globals = Object.defineProperties({}, {
    indexedDB: trap("indexedDB"), CryptoKey: trap("CryptoKey"),
    crypto: { enumerable: true, configurable: true, value: Object.defineProperty({ randomUUID: () => marker }, "subtle", trap("subtle")) },
  });
  for (const fragment of ["#ticket=" + ticket, ""]) {
    const host = await setup({ globals, fragment });
    await settle();
    if (fragment) {
      assert.deepEqual(host.calls[0].body, { ticket });
      await connect(host).request({ v: 11, id: 1, op: "session:other", resource: null });
    } else assert.equal(host.status.textContent, "Missing or invalid launch ticket. Start a new Between invocation.");
    host.unload();
    host.show(true);
    assert.equal(host.location.reloads, 0);
  }
  assert.deepEqual(touched, []);
});

// ---- US-061: the code of `--confirm`. SR-05, SR-06, SR-41, SR-43 ----

const code = "012345";
const askFor = left => jsonResponse({ attemptsLeft: left });
const openAgain = "Open the link again to type the code. If that does not work, ask for a new link.";
/** A backend that asks for `code`, as Between does. */
function asking(more = {}) {
  let left = 5;
  return { ...more, redeem: body => {
    if (body.code === code) return answers.redeem();
    if (body.code !== undefined) left--;
    return askFor(left);
  } };
}
const waits = host => !host.form.confirm.hidden && host.status.textContent === "Waiting for the code";

test("a page asks for the code, and only the right one opens the viewer", async () => {
  const { storage, host } = await visited({ replies: asking() });
  assert.ok(waits(host));
  assert.equal(host.form["code-note"].textContent, "5 attempts left.");
  assert.equal(host.form.code["aria-invalid"], "false");
  assert.equal(host.form.code.focused, true);
  assert.equal(host.location.hash, "");
  assert.equal(host.mark, "code");
  assert.equal(host.frame, undefined);
  for (const [left, text] of [[4, "4 attempts left."], [3, "3 attempts left."], [2, "2 attempts left."], [1, "1 attempt left."]]) {
    await host.type("999999");
    assert.equal(host.calls.length, 6 - left);
    assert.equal(host.form["code-note"].textContent, "This code is wrong. " + text);
    assert.equal(host.form.code["aria-invalid"], "true");
    assert.equal(host.form.code.value, "");
    assert.equal(host.frame, undefined);
    assert.ok(waits(host));
  }
  await host.type(" 012 345\t", "Enter");
  const [{ publicKey }] = storage.records.values();
  const last = host.calls.at(-1);
  assert.equal(JSON.stringify(last.body) === JSON.stringify({ ticket, key: publicKey, code }), true);
  assert.equal(last.headers.Authorization === "Ticket " + ticket, true);
  assert.ok(host.frame);
  assert.equal(host.form.confirm.hidden, true);
  assert.equal(host.form.code.value, "");
  assert.equal(host.mark, null);
  const channel = connect(host);
  const received = JSON.stringify([host.sent, channel.messages, host.frame.src]);
  for (const secret of [ticket, token, code]) assert.equal(received.includes(secret), false);
  assert.equal(storage.records.size, 1);
});

test("what is not six digits is not sent", async () => {
  const { host } = await visited({ replies: asking() });
  for (const text of ["", " ", "12345", "1234567", "12345a", "١٢٣٤٥٦", "-12345", "<b>"]) {
    await host.type(text);
    assert.equal(host.calls.length, 1, text);
    assert.equal(host.form["code-note"].textContent, "Type the 6 digits of the code. 5 attempts left.");
    assert.equal(host.form.code.value, text, "it can be corrected");
  }
  await host.type(code, "Tab");
  assert.equal(host.calls.length, 1);
});

test("a double click sends the code once", async () => {
  const { host } = await visited({ replies: asking() });
  host.form.code.value = "999999";
  const { onclick } = host.form["code-button"];
  onclick();
  host.form.code.value = "888888";
  onclick();
  host.form.code.onkeydown({ key: "Enter", repeat: false });
  assert.equal(host.form["code-button"].disabled, true);
  await settle();
  assert.equal(host.calls.length, 2);
  assert.equal(host.form["code-note"].textContent, "This code is wrong. 4 attempts left.");
  assert.equal(host.form["code-button"].disabled, false);
});

test("the fifth wrong code ends the page and deletes the key", async () => {
  const { storage, host } = await visited({ replies: asking() });
  for (let turn = 0; turn < 5; turn++) await host.type("999999");
  assert.equal(host.status.textContent, "Too many wrong codes. This session has ended. Ask for a new link.");
  assert.equal(host.form.confirm.hidden, true);
  assert.equal(host.frame, undefined);
  assert.equal(host.mark, null);
  assert.equal(storage.records.size, 0);
  await host.type(code);
  assert.equal(host.calls.length, 6);
});

test("a typed code is sent again only if Between had no place for it", async () => {
  let full503 = 0;
  const backend = asking();
  const { host } = await visited({ replies: { redeem: body => body.code && full503-- > 0 ? full() : backend.redeem(body) } });
  full503 = 2;
  await host.type("999999");
  assert.equal(host.status.textContent, "Between is busy. Trying again…");
  for (let turn = 0; turn < 2; turn++) { host.expire(); await settle(); }
  assert.equal(host.calls.length, 4);
  assert.equal(host.form["code-note"].textContent, "This code is wrong. 4 attempts left.");

  const lost = () => { throw new TypeError("network"); };
  for (const answer of [() => refused(503), () => refused(502), () => refused(408), lost]) {
    const { storage, host: other } = await visited({ replies: { redeem: body => body.code ? answer() : askFor(5) } });
    await other.type(code);
    other.expire();
    await settle();
    assert.equal(other.calls.length, 2, "it can have been processed");
    assert.equal(other.status.textContent, "Session initialization failed. Reload this page to try again.");
    assert.equal(other.form.confirm.hidden, true);
    // If the lost answer was the token, the key continues.
    const next = await visit(storage, { historyState: other.mark });
    assert.deepEqual(paths(next), ["challenge", "continue"]);
    assert.ok(next.frame);
    assert.equal(next.mark, null);
  }
});

test("a reload before the code asks to open the link again", async () => {
  const { storage, host } = await visited({ replies: asking() });
  host.form.code.value = "0123";
  host.unload();
  assert.equal(host.form.code.value, "");
  assert.equal(host.form.confirm.hidden, true);
  await host.type(code);
  assert.equal(host.calls.length, 1, "a page that is closed sends nothing");
  const next = await visit(storage, { historyState: host.mark, replies: { challenge: () => refused(403) } });
  for (let turn = 0; turn < 4; turn++) { next.expire(); await settle(); }
  assert.equal(next.status.textContent, openAgain);
  assert.equal(storage.records.size, 0);
  // And once more, now without a key.
  const last = await visit(storage, { historyState: next.mark });
  assert.equal(last.status.textContent, openAgain);
  assert.equal(last.calls.length, 0);
  const again = await visit(storage, { ticket: true, historyState: last.mark, replies: asking() });
  assert.ok(waits(again));
  await again.type(code);
  assert.ok(again.frame);
});

test("a page that comes back as it was does not continue to ask", async () => {
  const { host } = await visited({ replies: asking() });
  host.unload();
  host.show(true);
  assert.equal(host.location.reloads, 1);
  await host.type(code);
  assert.equal(host.calls.length, 1);
});

test("the link opened again in the tab that waits changes nothing", async () => {
  const { host } = await visited({ replies: asking() });
  await host.type("999999");
  host.changeHash();
  assert.equal(host.location.hash, "");
  assert.equal(host.location.reloads, 0);
  assert.equal(host.mark, "code");
  assert.ok(waits(host));
  await host.type(code);
  assert.ok(host.frame);
});

test("a link that was used or expired while the page waited", async () => {
  // Nobody of this browser: the key gives nothing.
  const denied = { redeem: body => body.code ? refused(403) : askFor(5), challenge: () => refused(403) };
  const { storage, host } = await visited({ replies: denied });
  await host.type(code);
  for (let turn = 0; turn < 4; turn++) { host.expire(); await settle(); }
  assert.equal(host.status.textContent, "This session has ended. Ask for a new link.");
  assert.equal(storage.records.size, 0);
  assert.equal(host.mark, null);
  // Another tab of this browser typed the code, with the same key.
  const { host: second } = await visited({ replies: { redeem: denied.redeem } });
  await second.type(code);
  assert.deepEqual(paths(second), ["redeem", "redeem", "challenge", "continue"]);
  assert.ok(second.frame);
});

test("the key of the session is stored after the code, also if another tab deleted it", async () => {
  const { storage, host } = await visited({ replies: asking() });
  storage.records.clear();
  await host.type(code);
  assert.deepEqual([...storage.records.values()].map(value => value.publicKey), [host.calls[1].body.key]);
  assert.ok(host.frame);
});

test("without storage the code opens the page, and a failure leads back to the link", async () => {
  const storage = createStorage({ failing: "open" });
  const host = await visit(storage, { ticket: true, replies: asking() });
  await host.type(code);
  assert.equal(JSON.stringify(host.calls[1].body) === JSON.stringify({ ticket, code }), true);
  assert.ok(host.frame);
  const failing = await visit(createStorage({ failing: "open" }), { ticket: true, replies: { redeem: body => body.code ? refused(502) : askFor(5) } });
  await failing.type(code);
  assert.equal(failing.status.textContent, "Session initialization failed. " + openAgain);
});

test("only the exact answer asks for a code, and never in a local page", async () => {
  for (const body of [{ attemptsLeft: 0 }, { attemptsLeft: 6 }, { attemptsLeft: -1 }, { attemptsLeft: 1.5 }, { attemptsLeft: "5" }, { attemptsLeft: null }, { attemptsLeft: 5, token }, { attemptsLeft: 5, more: 1 }, { attempts: 5 }, [5]]) {
    const storage = createStorage();
    const host = await visit(storage, { ticket: true, replies: { redeem: () => jsonResponse(body) } });
    assert.equal(host.form.confirm.hidden, true, JSON.stringify(body));
    assert.equal(host.status.textContent, "Launch ticket denied or expired. Start a new Between invocation.");
    assert.equal(host.frame, undefined);
    assert.equal(storage.records.size, 0);
  }
  const local = await setup({ session: () => askFor(5), historyState: "code" });
  assert.equal(local.form.confirm.hidden, true);
  assert.equal(local.status.textContent, "Launch ticket denied or expired. Start a new Between invocation.");
  const reloaded = await setup({ fragment: "", historyState: "code" });
  assert.equal(reloaded.status.textContent, "Missing or invalid launch ticket. Start a new Between invocation.");
});

test("the field for the code is no form and is hidden at the start", async () => {
  const html = await readFile(new URL("../../src/web/host.html", import.meta.url), "utf8");
  assert.match(html, /<section id="confirm" [^>]*hidden>/);
  assert.match(html, /<label for="code">Code<\/label>/);
  assert.match(html, /<input id="code" type="text" inputmode="numeric" autocomplete="one-time-code" /);
  assert.match(html, /<p id="code-note" role="alert"><\/p>/);
  assert.equal(/<form|\bname="code"/.test(html), false);
});

// US-073: comments of a reviewer. SR-44, SR-47; TR-01 to TR-03. The browsers check
// the panels themselves in review.mjs.
const reviewScopes = [...both, "review:send"];
async function reviewing({ remaining = 7200, answer = () => jsonResponse({ received: true }), globals } = {}) {
  const panels = {}, asked = [];
  const run = await connected({
    panels, globals, scopes: reviewScopes, review: { remaining }, detail: () => fixture[0].detail,
    pages: [{ id: "demo-a", text: "Synthetic comparison A", generation: 1, listed: true, total: demoFiles.length, after: 0, files: demoFiles }],
    session: async (path, body, options) => {
      if (path === "/api/session/redeem") return jsonResponse({ token });
      asked.push({ path, body, headers: options.headers });
      return answer(body, options);
    },
  });
  await run.manifest(0);
  await run.detail("f1");
  const rows = fixture[0].detail.hunks.flatMap(hunk => hunk.rows);
  const line = rows.find(row => row.new !== null).new;
  const place = { fileId: "f1", side: "new", first: line, last: line };
  return { ...run, panels, asked, rows, place,
    choose: (change = {}) => run.channel.request({ v: 1, kind: "choose", ...place, ...change }),
    press: id => panels[id].onclick({ currentTarget: panels[id] }),
    write(id, text) { panels[id].value = text; panels[id].oninput(); },
    async save(text) { this.write("comment-text", text); this.press("comment-save"); await tick(); },
  };
}

test("a choice of lines opens the panel, and the viewer gets only places", async () => {
  const run = await reviewing();
  assert.equal(run.panels["review-bar"].hidden, false);
  const before = run.channel.messages.length;
  await run.choose();
  assert.equal(run.panels["comment-panel"].hidden, false);
  assert.ok(run.panels["comment-place"].textContent.endsWith(`new line ${run.place.first}`));
  assert.equal(run.channel.messages.length, before, "a choice has no reply");
  // A valid choice while a panel is open is ignored, however many come.
  run.write("comment-text", "Being typed");
  for (let at = 0; at < 1000; at++) await run.choose();
  assert.equal(run.panels["comment-text"].value, "Being typed", "the text of the person stays");
  await run.save("Secret words");
  assert.deepEqual(JSON.parse(JSON.stringify(run.channel.messages.slice(before))), [{ v: 1, kind: "comments", places: [run.place] }]);
  assert.equal(run.channel.closed, false);
  assert.equal(run.asked.length, 0, "nothing is sent without the person");
});

test("a choice that no person can have made ends the page", async () => {
  const attempts = [{ v: 2 }, { fileId: "f2" }, { fileId: "f999" }, { fileId: "x" }, { side: "both" }, { first: 0 }, { first: 99999, last: 99999 }, { last: 99999 }, { last: 0 }, { text: "I approve" }, { kind: "comments" }, { kind: "send" }];
  for (const change of attempts) {
    const run = await reviewing();
    await run.choose(change);
    denied(run, 4, JSON.stringify(change));
    assert.equal(run.panels["comment-panel"].hidden, true);
  }
  // Also while a panel is open, and also with a port.
  const open = await reviewing();
  await open.choose();
  await open.choose({ first: 99999, last: 99999 });
  denied(open, 4);
  const transferred = await reviewing();
  await transferred.channel.onmessage({ data: { v: 1, kind: "choose", ...transferred.place }, ports: [{ close() {} }] });
  denied(transferred, 4);
});

test("without the scope there is no panel, and a choice is a violation", async () => {
  const run = await paged(page(0, 2, 2));
  await run.manifest(0);
  await run.detail("f1");
  await run.channel.request({ v: 1, kind: "choose", fileId: "f1", side: "new", first: 1, last: 1 });
  denied(run, 4);
});

test("a session that says the scope without the time, or the time without the scope, is refused", async () => {
  for (const [scopes, review] of [[reviewScopes, undefined], [both, { remaining: 5 }], [[...reviewScopes, "diff:refresh"], { remaining: 5 }]]) {
    const run = await connected({ detail: () => ({}), pages: [], scopes, review, panels: {} });
    denied(run, 2);
  }
});

test("Send makes one request with the comments, and a request of the viewer waits for it", async () => {
  let release;
  const run = await reviewing({ answer: () => new Promise(resolve => { release = () => resolve(jsonResponse({ received: true })); }) });
  await run.choose();
  await run.save("One \ud800");
  run.press("review-open");
  run.write("general-text", "  \n");
  run.press("send-button");
  run.press("send-button");
  await tick();
  assert.deepEqual(run.asked, [{ path: "/api/review", headers: run.asked[0].headers, body: { v: 11, resource: "demo-a", generation: 1, comments: [{ ...run.place, text: "One \ufffd" }], general: null } }]);
  assert.equal(run.asked[0].headers.Authorization === "Bearer " + token, true);
  const calls = run.host.calls.length;
  const reading = run.detail("f1");
  await tick();
  assert.equal(run.host.calls.length, calls, "the backend has one request at a time");
  release();
  await reading;
  await tick();
  assert.equal(run.host.calls.length, calls, "after the end nothing is read");
  assert.equal(run.panels["ended-title"].textContent, "Feedback sent");
  assert.ok(run.panels["ended-text"].value.includes("One"));
});

test("each answer to the feedback has its own words, and nothing is sent again by itself", async () => {
  // Only Between answers with this body. The same status from anything on the way
  // says nothing about the feedback, and a time limit (408) never does.
  const status = (code, body = { error: "request rejected" }) => () => ({ ...jsonResponse(body), ok: false, status: code });
  const foreign = [400, 403, 413, 503].flatMap(code => [{ error: "bad request" }, { error: "request rejected", more: 1 }, "request rejected", null].map(body => [status(code, body), /not known whether/]));
  for (const [answer, note, title] of [
    [status(400), /refused the feedback/], [status(413), /refused the feedback/], [status(503), /still busy/],
    ...foreign, [status(408), /not known whether/], [status(502), /not known whether/], [() => ({ ok: false, status: 503 }), /not known whether/],
    [() => { throw new TypeError("network"); }, /not known whether/], [status(500), /not known whether/],
    [() => jsonResponse({ received: false }), /not known whether/], [() => jsonResponse({ received: true, more: 1 }), /not known whether/],
    [status(403), undefined, "The feedback was not sent"],
  ]) {
    const run = await reviewing({ answer });
    await run.choose();
    await run.save("Kept");
    run.press("review-open");
    run.press("send-button");
    await tick(); await tick();
    assert.equal(run.asked.length, 1);
    if (title) {
      assert.equal(run.panels["ended-title"].textContent, title);
      assert.ok(run.panels["ended-text"].value.endsWith("Kept"));
    } else {
      assert.match(run.panels["send-note"].textContent, note);
      assert.equal(run.host.removed, false);
      run.press("send-button");
      await tick(); await tick();
      assert.equal(run.asked.length, 2, "the person can send again");
    }
  }
});

test("the page asks before a reload only while something unsent exists", async () => {
  const run = await reviewing();
  const asks = () => run.host.asksBeforeLeaving;
  assert.equal(asks(), false);
  await run.choose();
  assert.equal(asks(), false, "an open panel is nothing to lose");
  run.write("comment-text", "x");
  assert.equal(asks(), true);
  run.write("comment-text", " ");
  assert.equal(asks(), false);
  await run.save("Saved");
  assert.equal(asks(), true);
  await run.choose();
  run.press("comment-remove");
  assert.equal(asks(), false);
  run.press("review-open");
  run.write("general-text", "General");
  assert.equal(asks(), true);
  run.host.unload();
  assert.equal(asks(), false, "not after the end");
  assert.ok(run.panels["ended-text"].value.endsWith("General"));
});

test("the warning comes ten minutes before the end", async () => {
  for (const [remaining, delay] of [[7200, 6600_000], [601, 1000], [600, 0], [5, 0]]) {
    const run = await reviewing({ remaining });
    assert.ok(run.host.delays.includes(delay) && run.host.delays.includes(remaining * 1000), String(remaining));
  }
});

test("the warning also comes when the page is seen again after its timer slept", async () => {
  let now = Date.UTC(2030, 0, 1);
  const run = await reviewing({ globals: { Date: class extends Date { static now() { return now; } } } });
  const time = run.panels["review-time"];
  for (const [minutes, hidden, words] of [[0, true], [109, true], [111, false, /^This session ends at .*cannot be sent after that/], [121, false, /was to end at .*copy your text/]]) {
    now = Date.UTC(2030, 0, 1, 0, minutes);
    run.host.look();
    assert.equal(time.hidden, hidden, String(minutes));
    if (words) assert.match(time.textContent, words);
  }
  assert.equal(run.host.removed, false, "the clock of the device alone does not end the page");
});

test("a comment and the whole request have their limits", async () => {
  const run = await reviewing();
  await run.choose();
  run.write("comment-text", "x".repeat(4000));
  assert.equal(run.panels["comment-save"]["aria-disabled"], "false");
  run.write("comment-text", "x".repeat(4001));
  assert.equal(run.panels["comment-save"]["aria-disabled"], "true");
  assert.equal(run.panels["comment-room"].textContent, "1 byte too long");
  // JSON writes this character with six bytes, so three texts fill the request.
  const long = "\u0001".repeat(4000);
  await run.save(long);
  const old = run.rows.find(row => row.old !== null).old;
  await run.choose({ side: "old", first: old, last: old });
  await run.save(long);
  run.press("review-open");
  run.write("general-text", long);
  assert.match(run.panels["general-room"].textContent, /^[\d,]+ bytes too long$/);
  assert.equal(run.panels["send-button"]["aria-disabled"], "true");
  run.press("send-button");
  await tick();
  assert.equal(run.asked.length, 0);
  run.write("general-text", long.slice(0, 2000));
  assert.equal(run.panels["send-button"]["aria-disabled"], "false");
});

// ---- US-074: the comments of a shared page. SR-45 to SR-49; TR-02, TR-05, TR-07, TR-11 ----

const entryName = "between-review";
const rejected = status => ({ ...jsonResponse({ error: "request rejected" }), ok: false, status });

/** The session storage of one tab. It outlives a page, and counts what is used. */
function createTab(entry) {
  const tab = { entries: new Map(), used: 0, full: false, blocked: false };
  if (entry !== undefined) tab.entries.set(entryName, typeof entry === "string" ? entry : JSON.stringify(entry));
  const use = action => (...values) => {
    tab.used++;
    if (tab.blocked) throw new Error("blocked");
    return action(...values);
  };
  tab.sessionStorage = {
    getItem: use(name => tab.entries.get(name) ?? null),
    setItem: use((name, value) => {
      if (tab.full) throw new Error("full");
      tab.entries.set(name, value);
    }),
    removeItem: use(name => tab.entries.delete(name)),
  };
  Object.defineProperty(tab, "stored", { get: () => tab.entries.has(entryName) ? JSON.parse(tab.entries.get(entryName)) : undefined });
  return tab;
}

/** One page of a shared review: a first one with the ticket, or a reload. */
async function sharedReview(storage, tab, { withTicket = false, answer = () => jsonResponse({ received: true }), replies = {}, comparison = "demo-a", scopes = reviewScopes, list = true, rpc } = {}) {
  const panels = {}, asked = [];
  const host = await visit(storage, {
    ticket: withTicket, panels, replies: { ...replies, review: body => { asked.push(body); return answer(body); } },
    globals: { crypto: { subtle: globalThis.crypto.subtle, randomUUID: () => marker }, CryptoKey, indexedDB: storage.indexedDB, sessionStorage: tab.sessionStorage },
    rpc: options => {
      const call = JSON.parse(options.body);
      if (rpc) return rpc(call);
      const result = call.op === "session:read" ? { comparison, generation: 1, scopes, ...scopes === reviewScopes && { review: { remaining: 7200 } } } :
        call.op === "diff:manifest" ? { id: comparison, text: "Synthetic comparison A", generation: 1, listed: true, total: demoFiles.length, after: 0, files: demoFiles } :
        { id: comparison, generation: 1, fileId: call.fileId, detail: fixture[0].detail };
      return jsonResponse({ v: 11, id: call.id, result });
    },
  });
  const page = { host, panels, asked,
    press: id => panels[id].onclick({ currentTarget: panels[id] }),
    write(id, text) { panels[id].value = text; panels[id].oninput(); },
    async save(text) { this.write("comment-text", text); this.press("comment-save"); await settle(); },
    async sendAll() { this.press("review-open"); this.press("send-button"); await settle(); },
  };
  if (!host.frame) return page;
  const channel = connect(host);
  let id = 0;
  const send = (op, fields = {}) => channel.request({ v: 11, id: ++id, op, resource: op === "session:read" ? null : comparison, ...op !== "session:read" && { generation: 1 }, ...fields });
  Object.assign(page, { channel, send, session: () => send("session:read"), manifest: () => send("diff:manifest", { after: 0 }),
    detail: () => send("diff:detail", { fileId: "f1", open: false, after: 0 }),
    choose: (line = firstLine) => channel.request({ v: 1, kind: "choose", fileId: "f1", side: "new", first: line, last: line }),
    marks: () => JSON.parse(JSON.stringify(channel.messages.filter(message => message.kind === "comments").map(message => message.places))) });
  if (list) { await page.session(); await page.manifest(); }
  return page;
}
const firstLine = fixture[0].detail.hunks.flatMap(hunk => hunk.rows).find(row => row.new !== null).new;
const onLine = { fileId: "f1", side: "new", first: firstLine, last: firstLine };
const entryWith = change => ({ v: 1, comparison: "demo-a", comments: [{ ...onLine, text: "Stored" }], general: "All", draft: null, began: false, ...change });

/** A page that saved one comment and then went away. */
async function leftBehind(options) {
  const storage = createStorage(), tab = createTab();
  const page = await sharedReview(storage, tab, { withTicket: true, ...options });
  await page.detail();
  await page.choose();
  await page.save("Saved words");
  return { storage, tab, page };
}

test("a reload keeps the comments, marks their lines and can send them without their code", async () => {
  const { storage, tab, page } = await leftBehind();
  page.press("review-open");
  page.write("general-text", "In general");
  assert.equal(page.host.asksBeforeLeaving, false, "a reload loses nothing");
  page.host.unload();
  assert.deepEqual(tab.stored, entryWith({ comments: [{ ...onLine, text: "Saved words" }], general: "In general" }));
  assert.equal(page.panels["ended-title"].textContent, "Your comments are kept in this tab");

  const next = await sharedReview(storage, tab, { list: false });
  await next.session();
  assert.equal(next.panels["review-bar"].hidden, true, "not before they were compared with the files");
  await next.manifest();
  assert.equal(next.panels["review-bar"].hidden, false);
  assert.equal(next.panels["review-note"].textContent, "1 comment, not sent");
  assert.deepEqual(next.marks(), [[onLine]]);
  await next.sendAll();
  assert.equal(next.panels["send-list"].items.length, 1);
  assert.deepEqual(next.asked, [{ v: 11, resource: "demo-a", generation: 1, comments: [{ ...onLine, text: "Saved words" }], general: "In general" }]);
  assert.equal(next.panels["ended-title"].textContent, "Feedback sent");
  assert.equal(tab.entries.size, 0);
  assert.equal(storage.records.size, 0);
});

test("a comment that was being written comes back, and its lines when they are loaded", async () => {
  const { storage, tab, page } = await leftBehind();
  await page.choose();
  page.write("comment-text", "Changed words");
  page.host.unload();
  assert.deepEqual(tab.stored.draft, { ...onLine, text: "Changed words", index: 0 });
  const next = await sharedReview(storage, tab);
  const code = () => next.panels["comment-code"].textContent;
  assert.equal(next.panels["comment-panel"].hidden, false);
  assert.equal(next.panels["comment-text"].value, "Changed words");
  assert.match(code(), /not loaded yet/);
  next.press("comment-cancel");
  assert.match(next.panels["comment-note"].textContent, /not saved/, "the first Cancel only warns");
  await next.detail();
  assert.doesNotMatch(code(), /not loaded/);
  assert.ok(code().startsWith(`${firstLine}  `));
  next.press("comment-save");
  assert.deepEqual(tab.stored.comments, [{ ...onLine, text: "Changed words" }]);
  assert.equal(tab.stored.draft, null);
});

test("another session read in the same page makes no second review", async () => {
  for (const blocked of [false, true]) {
    const tab = createTab();
    // Without a storage, a second review would start without the comments.
    tab.blocked = blocked;
    const page = await sharedReview(createStorage(), tab, { withTicket: true });
    await page.detail(); await page.choose(); await page.save("Saved words");
    await page.session(); await page.manifest(); await page.session(); await page.manifest();
    assert.equal(page.panels["review-note"].textContent, "1 comment, not sent");
    await page.sendAll();
    assert.equal(page.asked.length, 1);
    assert.deepEqual(page.asked[0].comments.map(comment => comment.text), ["Saved words"]);
  }
});

test("stored comments are used only when everything in them is right", async () => {
  const many = Array.from({ length: 101 }, () => ({ ...onLine, text: "x" }));
  const one = change => ({ comments: [{ ...onLine, text: "Stored", ...change }] });
  const storage = createStorage();
  (await sharedReview(storage, createTab(), { withTicket: true })).host.unload();
  // The positive control: the same entry without a mistake.
  for (const good of [entryWith(), entryWith({ draft: { ...onLine, text: "", index: null } }), entryWith({ comments: many.slice(1) })]) {
    const tab = createTab(good);
    const page = await sharedReview(storage, tab);
    assert.deepEqual(page.marks().map(places => places.length), [good.comments.length]);
    page.host.unload();
  }
  for (const wrong of [
    "", "{", "null", "[]", "x".repeat(300_000), entryWith({ v: 2 }), entryWith({ more: 1 }), entryWith({ comparison: "demo-b" }), entryWith({ comparison: 1 }),
    entryWith({ comments: {} }), entryWith({ comments: many }), entryWith({ general: null }), entryWith({ general: "x".repeat(65537) }), entryWith({ began: 1 }),
    entryWith(one({ text: " " })), entryWith(one({ text: "x".repeat(4001) })), entryWith(one({ text: 1 })), entryWith(one({ side: "both" })), entryWith(one({ first: 0 })),
    entryWith(one({ last: firstLine + 200 })), entryWith(one({ fileId: "x" })), entryWith(one({ fileId: "f999" })), entryWith(one({ path: "x" })),
    entryWith({ comments: Array.from({ length: 20 }, () => ({ ...onLine, text: "x".repeat(4000) })) }),
    entryWith({ draft: {} }), entryWith({ draft: { ...onLine, text: "x" } }), entryWith({ draft: { ...onLine, text: "x", index: 1 } }), entryWith({ draft: { ...onLine, text: "x", index: "0" } }),
    entryWith({ draft: { ...onLine, fileId: "f999", text: "x", index: null } }), entryWith({ comments: many.slice(1), draft: { ...onLine, text: "x", index: null } }),
  ]) {
    const tab = createTab(wrong);
    const page = await sharedReview(storage, tab);
    const name = JSON.stringify(wrong).slice(0, 200);
    assert.equal(tab.entries.size, 0, name);
    assert.deepEqual(page.marks(), [], name);
    assert.equal(page.host.removed, false, name);
    assert.equal(page.panels["comment-panel"].hidden, true, name);
    assert.equal(page.panels["review-note"].textContent, "Press a line number to comment on it.", name);
    page.host.unload();
  }
});

test("without a usable storage the page keeps the comments itself and warns", async () => {
  for (const failing of ["blocked", "full"]) {
    const storage = createStorage(), tab = createTab();
    tab[failing] = true;
    const page = await sharedReview(storage, tab, { withTicket: true });
    await page.detail();
    await page.choose();
    await page.save("In memory");
    assert.equal(page.host.asksBeforeLeaving, true, failing);
    page.host.unload();
    assert.equal(page.panels["ended-title"].textContent, "Copy your text before you reload");
    assert.ok(page.panels["ended-text"].value.endsWith("In memory"));
    assert.equal(page.host.asksBeforeLeaving, true, "also after the end that a reload can repair");
  }
  // A browser without the key cannot continue, so nothing is stored at all.
  const tab = createTab();
  const page = await sharedReview(createStorage({ failing: "open" }), tab, { withTicket: true });
  await page.detail();
  await page.choose();
  await page.save("In memory");
  assert.equal(tab.entries.size, 0);
  assert.equal(page.host.asksBeforeLeaving, true);
  // A local page does not even look.
  const local = createTab();
  const run = await reviewing({ globals: { sessionStorage: local.sessionStorage } });
  await run.choose();
  await run.save("Local");
  run.host.unload();
  assert.equal(local.used, 0);
});

test("a write that fails later removes the entry, and the warning follows each write", async () => {
  const { tab, page } = await leftBehind();
  assert.equal(page.host.asksBeforeLeaving, false);
  tab.full = true;
  await page.choose();
  page.write("comment-text", "More");
  assert.equal(page.host.asksBeforeLeaving, true);
  assert.equal(tab.entries.size, 0, "an old state is not left there");
  tab.full = false;
  page.write("comment-text", "More words");
  assert.equal(page.host.asksBeforeLeaving, false);
  assert.equal(tab.stored.draft.text, "More words");
  // A text without end is not stored either.
  page.write("comment-text", "x".repeat(65537));
  assert.equal(page.host.asksBeforeLeaving, true);
  page.write("comment-text", "x");
  assert.equal(page.host.asksBeforeLeaving, false);
});

test("only an end that a reload can repair keeps the entry", async () => {
  const ends = {
    pagehide: [true, page => page.host.unload()],
    "no connection": [true, page => page.detail(), () => { throw new TypeError("network"); }],
    denied: [false, page => page.detail(), () => rejected(403)],
    "a viewer that breaks a rule": [false, page => page.choose(99999)],
    "a wrong answer": [false, page => page.detail(), () => jsonResponse({ v: 11 })],
    "the time limit": [false, page => page.host.expire()],
  };
  for (const [name, [kept, end, fail]] of Object.entries(ends)) {
    const { storage, tab, page: first } = await leftBehind();
    first.host.unload();
    let failing = false;
    const page = await sharedReview(storage, tab, { rpc: call => {
      if (failing) return fail();
      const result = call.op === "session:read" ? { comparison: "demo-a", generation: 1, scopes: reviewScopes, review: { remaining: 7200 } } :
        { id: "demo-a", text: "Synthetic comparison A", generation: 1, listed: true, total: demoFiles.length, after: 0, files: demoFiles };
      return jsonResponse({ v: 11, id: call.id, result });
    } });
    assert.equal(page.host.removed, false, name);
    failing = fail !== undefined;
    await end(page);
    await settle();
    assert.equal(page.host.removed, true, name);
    assert.equal(tab.entries.size, kept ? 1 : 0, name);
    assert.equal(page.panels["ended-title"].textContent, kept ? "Your comments are kept in this tab" : "The feedback was not sent", name);
    assert.ok(page.panels["ended-text"].value.endsWith("Saved words"), name);
  }
});

test("after a reload while the feedback was sent, a denial says that nobody knows", async () => {
  const { storage, tab, page } = await leftBehind({ answer: () => new Promise(() => {}) });
  page.press("review-open");
  assert.equal(tab.stored.began, false);
  page.press("send-button");
  assert.equal(tab.stored.began, true, "stored before the request can leave");
  await settle();
  assert.equal(page.asked.length, 1);
  page.host.unload();
  const denied = { replies: { challenge: () => rejected(403) } };
  const next = await sharedReview(storage, tab, denied);
  for (let pause = 0; pause < 3; pause++) { next.host.wake(); await settle(); }
  assert.equal(next.host.frame, undefined);
  assert.equal(next.panels["ended-title"].textContent, "It is not known whether the feedback arrived");
  assert.equal(next.panels["ended-text"].value, `File 1, new line ${firstLine}\nSaved words`);
  assert.equal(tab.entries.size, 0);
  // Without a request that began, the same denial knows that nothing was sent.
  const other = await leftBehind();
  other.page.host.unload();
  const last = await sharedReview(other.storage, other.tab, denied);
  for (let pause = 0; pause < 3; pause++) { last.host.wake(); await settle(); }
  assert.equal(last.panels["ended-title"].textContent, "The feedback was not sent");
  assert.equal(other.tab.entries.size, 0);
});

test("a session that continues shows that the earlier request did not arrive", async () => {
  const { storage, tab, page } = await leftBehind({ answer: () => { throw new TypeError("network"); } });
  await page.sendAll();
  assert.match(page.panels["send-note"].textContent, /not known whether/);
  assert.equal(tab.stored.began, true);
  page.host.unload();
  const next = await sharedReview(storage, tab);
  assert.equal(tab.stored.began, false);
  await next.sendAll();
  assert.equal(next.panels["ended-title"].textContent, "Feedback sent");
});

test("a refusal after a request without an answer does not say that nothing arrived", async () => {
  const replies = [() => { throw new TypeError("network"); }, () => rejected(503), () => rejected(403)];
  const { tab, page } = await leftBehind({ answer: () => replies.shift()() });
  await page.sendAll();
  page.press("send-button");
  await settle();
  assert.match(page.panels["send-note"].textContent, /still not known whether it arrived before/);
  assert.equal(tab.stored.began, true);
  page.press("send-button");
  await settle();
  assert.equal(page.panels["ended-title"].textContent, "It is not known whether the feedback arrived");
  // The positive control: with nothing before it, a refusal is clear.
  const alone = await leftBehind({ answer: () => rejected(503) });
  await alone.page.sendAll();
  assert.match(alone.page.panels["send-note"].textContent, /nothing was sent/);
  assert.equal(alone.tab.stored.began, false);
});

test("a page that another tab replaced does not take away the key of that tab", async () => {
  const { storage, page } = await leftBehind({ answer: () => rejected(403) });
  const other = await sharedReview(storage, createTab());
  await page.sendAll();
  assert.equal(page.panels["ended-title"].textContent, "The feedback was not sent");
  assert.equal(storage.records.size, 1);
  await other.detail();
  await other.choose();
  await other.save("From the other tab");
  await other.sendAll();
  assert.equal(other.panels["ended-title"].textContent, "Feedback sent");
  assert.equal(storage.records.size, 0);
});

test("a page that goes away before it knows its key or session keeps the entry", async () => {
  const { storage, tab, page } = await leftBehind();
  page.host.unload();
  const early = createStorage({ failing: "hangs" });
  const loading = await sharedReview(early, tab);
  loading.host.unload();
  assert.equal(tab.entries.size, 1);
  const continuing = await sharedReview(storage, tab, { replies: { challenge: () => new Promise(() => {}) } });
  continuing.host.unload();
  assert.equal(tab.entries.size, 1);
  // A page without a key has no way back.
  const lost = await sharedReview(createStorage(), tab);
  assert.equal(lost.panels["ended-title"].textContent, "The feedback was not sent");
  assert.equal(tab.entries.size, 0);
});

test("a shared page that only reads stores nothing", async () => {
  const tab = createTab(), storage = createStorage();
  const page = await sharedReview(storage, tab, { withTicket: true, scopes: both });
  tab.sessionStorage.setItem = () => assert.fail("stored");
  await page.detail();
  page.host.unload();
  assert.equal(tab.entries.size, 0);
  assert.notEqual(page.panels["ended-panel"]?.hidden, false);
});
