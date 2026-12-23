// Unit-only viewer transport stand-ins; no browser, network or real credentials.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import vm from "node:vm";
import { build } from "esbuild";
const built = await build({ entryPoints: ["src/channel.ts"], bundle: true, write: false, platform: "neutral", format: "iife", globalName: "channelModule" });
const source = built.outputFiles[0].text;
const files = JSON.parse(await readFile(new URL("../src/web/demo-files.json", import.meta.url), "utf8"));
const marker = "12345678-1234-1234-1234-123456789abc";

function setup() {
  const handlers = {};
  const posted = [];
  const callbacks = [];
  let currentData;
  let port;
  const parent = { postMessage() {} };
  const ctx = {
    window: { addEventListener(name, handler) { handlers[name] = handler; }, setTimeout() { return 1; } },
    clearTimeout() {},
    parent, URL, TextEncoder,
    location: { href: `http://127.0.0.1:12345/viewer#${marker}`, hash: `#${marker}` },
    MessageChannel: class {
      constructor() {
        port = { postMessage(value) { posted.push(value); }, close() { this.closed = true; } };
        this.port1 = port;
        this.port2 = {};
      }
    },
  };
  vm.runInNewContext(source, ctx);
  const channel = ctx.channelModule.createViewerChannel({
    loading() { callbacks.push("loading"); },
    ready(session, comparison) { callbacks.push("ready"); currentData = { session, comparison }; },
    closed() { callbacks.push("closed"); currentData = undefined; },
  });
  function reply(data) { port.onmessage({ ports: [], data }); }
  handlers.message({ ports: [], data: { v: 1, kind: "probe", nonce: marker }, source: parent, origin: "http://127.0.0.1:12345" });
  reply({ v: 1, kind: "connected" });
  function summary() {
    reply({ v: 1, id: posted.at(-1).id, result: { comparison: "demo-a", scopes: ["session:read", "diff:read"] } });
  }
  function comparison(overrides = {}) {
    reply({ v: 1, id: posted.at(-1).id, result: { id: "demo-a", text: "Synthetic comparison A", generation: 1, files, ...overrides } });
  }
  return { channel, port, posted, callbacks, reply, summary, comparison, get currentData() { return currentData; } };
}

test("viewer independently validates comparison before displaying it and clears prior data on malformed reread", () => {
  const viewer = setup();
  viewer.summary();
  viewer.comparison();
  assert.equal(viewer.currentData.comparison.files.length, files.length);
  viewer.channel.readComparison();
  viewer.summary();
  viewer.comparison({ files: [files[0], files[0]] });
  assert.deepEqual(viewer.callbacks, ["loading", "ready", "loading", "closed"]);
  assert.equal(viewer.currentData, undefined);
  assert.equal(viewer.port.closed, true);
  const count = viewer.posted.length;
  viewer.channel.readComparison();
  assert.equal(viewer.posted.length, count);
});

test("viewer rejects stale request ID and invalid generation", () => {
  const stale = setup();
  stale.summary();
  stale.reply({ v: 1, id: 1, result: { id: "demo-a", text: "Synthetic comparison A", generation: 1, files } });
  assert.deepEqual(stale.callbacks, ["loading", "closed"]);
  const invalid = setup();
  invalid.summary();
  invalid.comparison({ generation: -1 });
  assert.deepEqual(invalid.callbacks, ["loading", "closed"]);
});
