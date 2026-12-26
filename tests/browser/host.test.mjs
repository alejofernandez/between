// SR-05, SR-06, SR-15–SR-19, SR-23; T-04, T-05.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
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

async function setup({ fragment = "#ticket=" + ticket, rpc } = {}) {
  const handlers = {};
  const frameHandlers = {};
  const sent = [];
  const calls = [];
  const status = {};
  const location = { hash: fragment };
  let frame;
  let removed = false;
  let pending;
  let timerId = 0;
  const delays = [];
  const timers = new Map();
  const frameWindow = { postMessage: (data, origin) => sent.push({ data, origin }) };
  const page = {
    addEventListener: (name, handler) => { handlers[name] = handler; },
  };
  const container = { append(value) { frame = value; } };
  const ctx = {
    document: {
      getElementById: name => name === "status" ? status : container,
      createElement: () => ({
        contentWindow: frameWindow,
        setAttribute(name, value) { this[name] = value; },
        addEventListener(name, handler) { frameHandlers[name] = handler; },
        remove() { removed = true; },
      }),
    },
    window: page,
    location,
    history: { replaceState(_state, _title, url) {
      assert.equal(url, "/");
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
      if (path === "/api/session/redeem") return jsonResponse({ token });
      pending = options.signal;
      return rpc ? rpc(options) : jsonResponse({
        v: 9, id: 1, result: { comparison: "demo-a", generation: 1, scopes: ["session:read", "diff:read"] },
      });
    },
  };
  vm.runInNewContext(source, ctx);
  await tick();
  return {
    frame, calls, sent, status, location, delays,
    get removed() { return removed; },
    get pending() { return pending; },
    load: () => frameHandlers.load(),
    message: (data, ports = [], source = frameWindow, origin = "null") =>
      handlers.message({ data, ports, source, origin }),
    unload: () => handlers.pagehide(),
    expire: () => {
      for (const [id, callback] of timers) {
        timers.delete(id);
        callback();
      }
    },
  };
}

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
  await channel.request({ v: 9, id: 1, op: "session:read", resource: null });
  assert.equal(host.calls[1].path, "/api/rpc");
  assert.equal(host.calls[1].headers.Authorization === "Bearer " + token, true);
  assert.equal(channel.messages[1].result.comparison, "demo-a");
  assert.equal(JSON.stringify(channel.messages).includes(token), false);
  host.unload();
  assert.equal(channel.closed, true);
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
    { v: 9, id: 1, op: "other", resource: null },
    { v: 9, id: 1, op: "diff:read", resource: {} },
    { v: 9, id: 1, op: "session:read", resource: null, extra: true },
    { v: 9, id: Number.MAX_SAFE_INTEGER + 1, op: "session:read", resource: null },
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
  await channel.request({ v: 9, id: 1, op: "session:read", resource: null });
  assert.equal(host.calls.length, 2);
  assert.equal(channel.closed, true);
  assert.equal(host.removed, true);
  assert.match(host.status.textContent, /denied/);
});

test("subsequent load cancels a pending operation and suppresses late response", async () => {
  let finish;
  const host = await setup({ rpc: () => new Promise(resolve => { finish = resolve; }) });
  const channel = connect(host);
  const request = channel.request({ v: 9, id: 1, op: "session:read", resource: null });
  host.load();
  assert.equal(host.pending.aborted, true);
  finish(jsonResponse({
    v: 9, id: 1, result: { comparison: "demo-a", generation: 1, scopes: ["session:read"] },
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
  const request = channel.request({ v: 9, id: 1, op: "session:read", resource: null });
  await channel.request({ v: 9, id: 2, op: "session:read", resource: null });
  assert.equal(host.pending.aborted, true);
  assert.equal(host.calls.length, 2);
  assert.equal(channel.closed, true);
  finish(jsonResponse({
    v: 9, id: 1, result: { comparison: "demo-a", generation: 1, scopes: ["session:read"] },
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
    return jsonResponse({v:9,id:call.id,result:data});
  }});
  const channel = connect(host);
  await channel.request({v:9,id:1,op:"session:read",resource:null});
  await channel.request({v:9,id:2,op:"diff:manifest",resource:"demo-a",generation:1,after:0});
  assert.equal(channel.messages[2].result.files.length, demoFiles.length);
  await channel.request({v:9,id:3,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f1",open:false,after:0});
  assert.equal(channel.messages[3].result.fileId, "f1");
  await channel.request({v:9,id:4,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f64",open:false,after:0});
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
      return jsonResponse({v:9,id:call.id,result: call.op === "session:read" ? { comparison:"demo-a", generation:1, scopes:["session:read","diff:read"] } : result});
    }});
    const channel = connect(host);
    await channel.request({v:9,id:1,op:"session:read",resource:null});
    await channel.request({v:9,id:2,op:"diff:manifest",resource:"demo-a",generation:1,after:0});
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
async function connected({ detail, pages, scopes = both, refreshes = [], context }) {
  const host = await setup({ rpc: options => {
    const call = JSON.parse(options.body);
    const result = call.op === "session:read" ? { comparison: "demo-a", generation: 1, scopes } :
      call.op === "diff:manifest" ? pages.shift() : call.op === "diff:refresh" ? refreshes.shift() :
      call.op === "context:read" ? { id: "demo-a", generation: call.generation, fileId: call.fileId, start: call.start, context: context(call) } :
      { id: "demo-a", generation: call.generation, fileId: call.fileId, detail: detail(call) };
    return jsonResponse({ v: 9, id: call.id, result });
  } });
  const channel = connect(host);
  let id = 0;
  const send = (op, fields = {}) => channel.request({ v: 9, id: ++id, op, resource: op === "session:read" ? null : "demo-a", ...(op === "session:read" ? {} : { generation: 1 }), ...fields });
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
    ["after another detail", [["f1", false, 0], ["f2", false, 0]], ["f1", false, 2]],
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
  await channel.request({ v: 9, id: 1, op: "diff:refresh", resource: "demo-a", generation: 1 });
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
    ["concurrent request", (host, channel) => channel.request({ v: 9, id: 3, op: "diff:refresh", resource: "demo-a", generation: 1 })],
  ]) {
    let finish;
    const host = await setup({ rpc: options => {
      const call = JSON.parse(options.body);
      if (call.op === "session:read") return jsonResponse({ v: 9, id: call.id, result: { comparison: "demo-a", generation: 1, scopes: [...both, "diff:refresh"] } });
      return new Promise((resolve, reject) => { finish = resolve; options.signal.addEventListener("abort", () => reject(new Error("aborted"))); });
    } });
    const channel = connect(host);
    await channel.request({ v: 9, id: 1, op: "session:read", resource: null });
    const request = channel.request({ v: 9, id: 2, op: "diff:refresh", resource: "demo-a", generation: 1 });
    await tick();
    await end(host, channel);
    assert.equal(host.pending.aborted, true, name);
    finish(jsonResponse({ v: 9, id: 2, result: refreshed("refreshed", 2) }));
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
  assert.deepEqual(run.host.calls.at(-1).body, { v: 9, id: 9, op: "context:read", resource: "demo-a", generation: 1, fileId: "f1", open: false, start: 60, count: 1, edge: "start" });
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

test("host denies unchanged lines without a detail that was read just before", async () => {
  const reread = await withContext();
  await reread.session(); await reread.context(1, 2);
  denied(reread, 6);
  const other = await withContext();
  await other.detail("f2", true); await other.context(1, 2);
  denied(other, 6);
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
