// Unit-only viewer transport stand-ins; no browser, network or real credentials.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import vm from "node:vm";
import { build } from "esbuild";
const built = await build({ entryPoints: ["src/channel.ts"], bundle: true, write: false, platform: "neutral", format: "iife", globalName: "channelModule" });
const source = built.outputFiles[0].text;
const fixture = JSON.parse(await readFile(new URL("./test-fixture.json", import.meta.url), "utf8"));
const files = fixture.map(({detail, ...file}) => file);
const marker = "12345678-1234-1234-1234-123456789abc";

function setup() {
  const handlers = {}, posted = [], callbacks = [], progresses = [];
  let currentData, port;
  const parent = { postMessage() {} };
  const ctx = {
    window: { addEventListener(name, handler) { handlers[name] = handler; }, setTimeout() { return 1; } },
    clearTimeout() {}, parent, URL, TextEncoder,
    location: { href: `http://127.0.0.1:12345/viewer#${marker}`, hash: `#${marker}` },
    MessageChannel: class {
      constructor() {
        port = { postMessage(value) { posted.push(value); }, close() { this.closed = true; } };
        this.port1 = port; this.port2 = {};
      }
    },
  };
  vm.runInNewContext(source, ctx);
  const channel = ctx.channelModule.createViewerChannel({
    loading(session, comparison, selected, progress, detail) { callbacks.push("loading"); if (progress) progresses.push(progress); currentData = { session, comparison, selected, progress, detail }; },
    ready(session, comparison, selected, detail) { callbacks.push("ready"); currentData = { session, comparison, selected, detail }; },
    closed() { callbacks.push("closed"); currentData = undefined; },
  });
  function reply(data) { port.onmessage({ ports: [], data }); }
  handlers.message({ ports: [], data: { v: 1, kind: "probe", nonce: marker }, source: parent, origin: "http://127.0.0.1:12345" });
  reply({ v: 1, kind: "connected" });
  function summary(generation = 1) { reply({ v: 5, id: posted.at(-1).id, result: { comparison: "demo-a", generation, scopes: ["session:read", "diff:read"] } }); }
  function manifest(overrides = {}) { reply({ v: 5, id: posted.at(-1).id, result: { id: "demo-a", text: "Synthetic comparison A", generation: 1, listed: true, total: files.length, after: 0, files, ...overrides } }); }
  function detail(overrides = {}) {
    const request = posted.at(-1), file = fixture.find(file => file.id === request.fileId);
    reply({ v: 5, id: request.id, result: { id: "demo-a", generation: request.generation, fileId: request.fileId, detail: file.detail, ...overrides } });
  }
  return { channel, port, posted, callbacks, progresses, reply, summary, manifest, detail, get currentData() { return currentData; } };
}

test("viewer loads manifest then exactly one selected detail, clears on malformed reread", () => {
  const viewer = setup();
  viewer.summary(); viewer.manifest();
  assert.equal(viewer.posted.at(-1).op, "diff:detail");
  assert.equal(viewer.posted.at(-1).fileId, "f1");
  viewer.channel.selectFile("f2"); // ignored while the first detail is pending
  assert.equal(viewer.posted.length, 3);
  viewer.detail();
  assert.equal(viewer.currentData.detail.fileId, "f1");
  viewer.channel.selectFile("f2");
  assert.equal(viewer.currentData.detail, undefined);
  viewer.detail();
  viewer.channel.readComparison(); viewer.summary(); viewer.manifest();
  assert.equal(viewer.posted.at(-1).fileId, "f2");
  viewer.detail({ fileId: "f1" });
  assert.equal(viewer.currentData, undefined);
  assert.equal(viewer.port.closed, true);
  const count = viewer.posted.length;
  viewer.channel.readComparison();
  assert.equal(viewer.posted.length, count);
});

const closedDetail = { kind: "closed", reason: "large", old: { size: 600000, oid: "ab".repeat(20) }, new: { size: 1, oid: "cd".repeat(20) }, openable: true };
const closing = (...ids) => files.map(file => ids.includes(file.id) ? { ...file, closed: "large" } : file);

test("a closed file is opened only by an explicit load, and reading again closes it", () => {
  const viewer = setup(); viewer.summary(); viewer.manifest({ files: closing("f1") });
  assert.equal(viewer.posted.at(-1).fileId, "f2", "first file that is not closed");
  assert.equal(viewer.posted.at(-1).open, false);
  viewer.channel.loadSelected(); // ignored while the first detail is pending
  viewer.detail();
  const count = viewer.posted.length;
  viewer.channel.loadSelected();
  assert.equal(viewer.posted.length, count, "nothing to load for an open file");
  viewer.channel.selectFile("f1");
  assert.equal(viewer.posted.at(-1).open, false);
  viewer.detail({ detail: closedDetail });
  viewer.channel.loadSelected();
  assert.equal(viewer.posted.at(-1).open, true);
  assert.equal(viewer.posted.at(-1).fileId, "f1");
  assert.equal(viewer.currentData.selected, "f1");
  viewer.detail();
  assert.equal(viewer.currentData.detail.detail.kind, "text");
  const opened = viewer.posted.length;
  viewer.channel.loadSelected();
  assert.equal(viewer.posted.length, opened, "already open");
  viewer.channel.readComparison(); viewer.summary(); viewer.manifest({ files: closing("f1") });
  assert.equal(viewer.posted.at(-1).fileId, "f1");
  assert.equal(viewer.posted.at(-1).open, false);
  viewer.detail({ detail: closedDetail });
  assert.equal(viewer.currentData.detail.detail.kind, "closed");
});

test("a file above the limit is never requested, and only closed files select the first one", () => {
  const viewer = setup(); viewer.summary(); viewer.manifest({ files: files.slice(0, 1).map(file => ({ ...file, closed: "large" })), total: 1 });
  assert.equal(viewer.posted.at(-1).fileId, "f1");
  viewer.detail({ detail: { ...closedDetail, new: { size: 4194305, oid: "cd".repeat(20) }, openable: false } });
  assert.equal(viewer.callbacks.at(-1), "ready");
  const count = viewer.posted.length;
  viewer.channel.loadSelected();
  assert.equal(viewer.posted.length, count);
});

test("viewer closes when a reply does not match the list", () => {
  for (const [name, detail, open] of [
    ["content without a load", undefined, false],
    ["another reason", { ...closedDetail, reason: "lockfile" }, false],
    ["closed again after a load", closedDetail, true],
  ]) {
    const viewer = setup(); viewer.summary(); viewer.manifest({ files: closing("f1") }); viewer.detail();
    viewer.channel.selectFile("f1");
    if (open) { viewer.detail({ detail: closedDetail }); viewer.channel.loadSelected(); }
    viewer.detail(detail && { detail });
    assert.equal(viewer.callbacks.at(-1), "closed", name);
  }
});

test("viewer rejects stale request ID and invalid generation", () => {
  const stale = setup(); stale.summary();
  stale.reply({ v: 5, id: 1, result: { id: "demo-a", text: "Synthetic comparison A", generation: 1, listed: true, total: files.length, after: 0, files } });
  assert.equal(stale.callbacks.at(-1), "closed");
  const invalid = setup(); invalid.summary(); invalid.manifest({ generation: -1 });
  assert.equal(invalid.callbacks.at(-1), "closed");
});

test("new generation resets selection; unavailable detail preserves manifest", () => {
  const viewer = setup(); viewer.summary(); viewer.manifest(); viewer.detail();
  viewer.channel.selectFile("f2"); viewer.detail({ detail: {kind:"unavailable",reason:"limit"} });
  assert.equal(viewer.currentData.comparison.files.length, files.length);
  viewer.channel.readComparison(); viewer.summary(2); viewer.manifest({ generation: 2 });
  assert.equal(viewer.posted.at(-1).fileId, "f1"); viewer.detail();
  assert.equal(viewer.currentData.detail.generation, 2);
});

const added = number => ({ id: `f${number}`, change: "added", oldPath: null, oldMode: null, newPath: Buffer.from(`file-${String(number).padStart(5, "0")}`).toString("hex"), newMode: "100644", closed: null });
const page = (after, count, total) => ({ total, after, files: Array.from({ length: count }, (_, index) => added(after + index + 1)) });

test("viewer reads pages one at a time and shows only the complete list", () => {
  const viewer = setup(); viewer.summary();
  assert.equal(viewer.posted.at(-1).after, 0);
  viewer.manifest(page(0, 40, 100));
  assert.equal(viewer.posted.at(-1).op, "diff:manifest");
  assert.equal(viewer.posted.at(-1).after, 40);
  assert.equal(viewer.currentData.comparison, undefined);
  assert.deepEqual({ ...viewer.currentData.progress }, { received: 40, total: 100 });
  const count = viewer.posted.length;
  viewer.channel.selectFile("f1");
  viewer.channel.readComparison();
  assert.equal(viewer.posted.length, count, "nothing else starts while pages are read");
  viewer.manifest(page(40, 40, 100));
  viewer.manifest(page(80, 20, 100));
  assert.equal(viewer.posted.at(-1).op, "diff:detail");
  assert.equal(viewer.posted.at(-1).fileId, "f1");
  assert.equal(viewer.currentData.comparison.files.length, 100);
  assert.deepEqual(viewer.progresses.map(value => value.received), [40, 80]);
  viewer.detail({ fileId: "f1", detail: { kind: "unavailable", reason: "limit" } });
  viewer.channel.selectFile("f65");
  assert.equal(viewer.posted.at(-1).fileId, "f65");
});

test("viewer closes on every inconsistent page sequence", () => {
  for (const [name, second] of [
    ["gap", page(3, 1, 4)],
    ["overlap", page(1, 2, 4)],
    ["repeated page", page(0, 2, 4)],
    ["changed total", page(2, 2, 5)],
    ["duplicate path", { after: 2, total: 4, files: [{ ...added(3), newPath: added(1).newPath }, added(4)] }],
    ["empty non-final page", page(2, 0, 4)],
  ]) {
    const viewer = setup(); viewer.summary(); viewer.manifest(page(0, 2, 4)); viewer.manifest(second);
    assert.equal(viewer.callbacks.at(-1), "closed", name);
    assert.equal(viewer.port.closed, true, name);
  }
});

test("unlisted comparison stays connected, asks for no detail and can be read again", () => {
  const viewer = setup(); viewer.summary(); viewer.manifest(); viewer.detail();
  viewer.channel.selectFile("f2"); viewer.detail();
  viewer.channel.readComparison(); viewer.summary();
  const count = viewer.posted.length;
  viewer.manifest({ listed: false, total: 2001, files: [] });
  assert.equal(viewer.callbacks.at(-1), "ready");
  assert.equal(viewer.currentData.comparison.listed, false);
  assert.equal(viewer.currentData.comparison.total, 2001);
  assert.equal(viewer.currentData.selected, undefined);
  assert.equal(viewer.posted.length, count);
  viewer.channel.selectFile("f1");
  assert.equal(viewer.posted.length, count);
  viewer.channel.readComparison();
  assert.equal(viewer.posted.at(-1).op, "session:read");
  viewer.summary(); viewer.manifest();
  assert.equal(viewer.posted.at(-1).fileId, "f1");
});

// US-029: a page of a diff that only adds lines.
const rows = (after, count, total, extra = {}) => ({ detail: { kind: "text", total, after, hunks: [{ oldStart: 0, oldCount: 0, newStart: after + 1, newCount: count, continues: after > 0,
  rows: Array.from({ length: count }, (_, index) => ({ kind: "addition", old: null, new: after + index + 1, text: `line ${after + index + 1}`, ending: "lf" })), ...extra }] } });
function listed(closed = null) {
  const viewer = setup(); viewer.summary();
  viewer.manifest({ total: 2, files: [{ ...added(1), closed }, added(2)] });
  if (closed) { viewer.detail(rows(0, 1, 1)); viewer.channel.selectFile("f1"); viewer.detail({ detail: { ...closedDetail, reason: closed, old: null, new: closedDetail.old } }); viewer.channel.loadSelected(); }
  return viewer;
}
const shown = viewer => { const { hunks, received, total } = viewer.currentData.detail.detail; return [hunks.length, hunks[0].newCount, hunks[0].pieces.flat().length, received, total]; };

test("each request for more rows loads one page and keeps the rows already shown", () => {
  for (const closed of [null, "large"]) {
    const viewer = listed(closed);
    viewer.detail(rows(0, 2, 5));
    assert.deepEqual(shown(viewer), [1, 2, 2, 2, 5]);
    const first = viewer.currentData.detail.detail.hunks[0].pieces[0];
    const count = viewer.posted.length;
    viewer.channel.loadMore(); viewer.channel.loadMore();
    assert.equal(viewer.posted.length, count + 1, "one page for each request");
    const { fileId, open, after } = viewer.posted.at(-1);
    assert.deepEqual([fileId, open, after], ["f1", closed !== null, 2]);
    assert.equal(viewer.callbacks.at(-1), "loading");
    assert.deepEqual(shown(viewer), [1, 2, 2, 2, 5], "rows stay while the next page loads");
    viewer.channel.selectFile("f2");
    assert.equal(viewer.posted.length, count + 1, "other requests wait");
    viewer.detail(rows(2, 2, 5));
    assert.deepEqual(shown(viewer), [1, 4, 4, 4, 5]);
    assert.equal(viewer.currentData.detail.detail.hunks[0].pieces[0], first, "earlier rows are the same array");
    viewer.channel.loadMore(); viewer.detail(rows(4, 1, 5));
    assert.deepEqual(shown(viewer), [1, 5, 5, 5, 5]);
    viewer.channel.loadMore();
    assert.equal(viewer.posted.length, count + 2, "nothing after the last page");
  }
});

test("an unavailable page replaces the rows, and another selection starts again", () => {
  const viewer = listed("large");
  viewer.detail(rows(0, 2, 5)); viewer.channel.loadMore();
  viewer.detail({ detail: { kind: "unavailable", reason: "changed" } });
  assert.equal(viewer.callbacks.at(-1), "ready");
  assert.equal(viewer.currentData.detail.detail.kind, "unavailable");
  const count = viewer.posted.length;
  viewer.channel.loadMore();
  assert.equal(viewer.posted.length, count);
  const other = listed();
  other.detail(rows(0, 2, 5)); other.channel.selectFile("f2");
  assert.equal(other.currentData.detail, undefined);
  other.detail(rows(0, 1, 1)); other.channel.loadMore();
  assert.equal(other.posted.at(-1).fileId, "f2");
  assert.equal(other.posted.at(-1).after, 0);
  other.channel.selectFile("f1"); other.detail(rows(0, 2, 5));
  assert.deepEqual(shown(other), [1, 2, 2, 2, 5]);
  other.channel.loadMore(); other.detail(rows(2, 3, 5));
  other.channel.readComparison(); other.summary(); other.manifest({ total: 2, files: [added(1), added(2)] });
  assert.equal(other.posted.at(-1).after, 0);
});

test("viewer closes on every inconsistent detail page", () => {
  for (const [name, second] of [
    ["gap", rows(3, 1, 4)],
    ["overlap", rows(1, 2, 4)],
    ["repeated page", rows(0, 2, 4)],
    ["changed total", rows(2, 2, 5)],
    ["empty page", { detail: { kind: "text", total: 4, after: 2, hunks: [] } }],
    ["wrong continues", rows(2, 2, 4, { continues: false })],
    ["lines that do not follow", { detail: { ...rows(3, 1, 4).detail, after: 2 } }],
    ["another kind", { detail: { kind: "metadata" } }],
  ]) {
    const viewer = listed();
    viewer.detail(rows(0, 2, 4)); viewer.channel.loadMore(); viewer.detail(second);
    assert.equal(viewer.callbacks.at(-1), "closed", name);
    assert.equal(viewer.port.closed, true, name);
  }
  const viewer = listed();
  viewer.detail(rows(0, 2, 4, { continues: true }));
  assert.equal(viewer.callbacks.at(-1), "closed", "a first page that continues");
});
