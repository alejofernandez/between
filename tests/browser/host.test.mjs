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
    setTimeout(callback) {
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
        v: 2, id: 1, result: { comparison: "demo-a", generation: 1, scopes: ["session:read", "diff:read"] },
      });
    },
  };
  vm.runInNewContext(source, ctx);
  await tick();
  return {
    frame, calls, sent, status, location,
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
  await channel.request({ v: 2, id: 1, op: "session:read", resource: null });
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
    { v: 2, id: 1, op: "other", resource: null },
    { v: 2, id: 1, op: "diff:read", resource: {} },
    { v: 2, id: 1, op: "session:read", resource: null, extra: true },
    { v: 2, id: Number.MAX_SAFE_INTEGER + 1, op: "session:read", resource: null },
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
  await channel.request({ v: 2, id: 1, op: "session:read", resource: null });
  assert.equal(host.calls.length, 2);
  assert.equal(channel.closed, true);
  assert.equal(host.removed, true);
  assert.match(host.status.textContent, /denied/);
});

test("subsequent load cancels a pending operation and suppresses late response", async () => {
  let finish;
  const host = await setup({ rpc: () => new Promise(resolve => { finish = resolve; }) });
  const channel = connect(host);
  const request = channel.request({ v: 2, id: 1, op: "session:read", resource: null });
  host.load();
  assert.equal(host.pending.aborted, true);
  finish(jsonResponse({
    v: 2, id: 1, result: { comparison: "demo-a", generation: 1, scopes: ["session:read"] },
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
  const request = channel.request({ v: 2, id: 1, op: "session:read", resource: null });
  await channel.request({ v: 2, id: 2, op: "session:read", resource: null });
  assert.equal(host.pending.aborted, true);
  assert.equal(host.calls.length, 2);
  assert.equal(channel.closed, true);
  finish(jsonResponse({
    v: 2, id: 1, result: { comparison: "demo-a", generation: 1, scopes: ["session:read"] },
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
  const result = { id: "demo-a", text: "Synthetic comparison A", generation: 1, files: demoFiles };
  const host = await setup({ rpc: options => {
    const call = JSON.parse(options.body);
    const data = call.op === "session:read" ? { comparison:"demo-a", generation:1, scopes:["session:read","diff:read"] } :
      call.op === "diff:manifest" ? result : { id:"demo-a",generation:1,fileId:call.fileId,detail:fixture[0].detail };
    return jsonResponse({v:2,id:call.id,result:data});
  }});
  const channel = connect(host);
  await channel.request({v:2,id:1,op:"session:read",resource:null});
  await channel.request({v:2,id:2,op:"diff:manifest",resource:"demo-a",generation:1});
  assert.equal(channel.messages[2].result.files.length, demoFiles.length);
  await channel.request({v:2,id:3,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f1"});
  assert.equal(channel.messages[3].result.fileId, "f1");
  await channel.request({v:2,id:4,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f64"});
  assert.equal(channel.closed,true);
  assert.equal(host.calls.length,4);
});

test("invalid and oversized responses fail closed without forwarding partial data", async () => {
  for (const result of [
    { id: "demo-b", text: "wrong", generation: 1, files: [] },
    { id: "demo-a", text: "wrong generation", generation: 2, files: [] },
    { id: "demo-a", text: "oversized".repeat(40000), generation: 1, files: [] },
    { id: "demo-a", text: "duplicate", generation: 1, files: [demoFiles[0], demoFiles[0]] },
  ]) {
    const host = await setup({ rpc: options => {
      const call = JSON.parse(options.body);
      return jsonResponse({v:2,id:call.id,result: call.op === "session:read" ? { comparison:"demo-a", generation:1, scopes:["session:read","diff:read"] } : result});
    }});
    const channel = connect(host);
    await channel.request({v:2,id:1,op:"session:read",resource:null});
    await channel.request({v:2,id:2,op:"diff:manifest",resource:"demo-a",generation:1});
    assert.equal(channel.messages.length, 2);
    assert.equal(channel.closed, true);
    assert.equal(host.removed, true);
  }
});
