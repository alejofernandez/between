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
  const handlers = {}, posted = [], callbacks = [], progresses = [], delays = [];
  const timers = new Map(), waits = [];
  let currentData, port, during, lastTimer = 0;
  const parent = { postMessage() {} };
  const ctx = {
    window: { addEventListener(name, handler) { handlers[name] = handler; }, setTimeout(callback, delay) { delays.push(delay); timers.set(++lastTimer, callback); return lastTimer; } },
    clearTimeout(id) { timers.delete(id); }, parent, URL, TextEncoder,
    location: { href: `http://127.0.0.1:12345/viewer#${marker}`, hash: `#${marker}` },
    MessageChannel: class {
      constructor() {
        port = { postMessage(value) { posted.push(value); }, close() { this.closed = true; } };
        this.port1 = port; this.port2 = {};
      }
    },
  };
  vm.runInNewContext(source, ctx);
  // A viewer that wants one file at a time, the first one of a new list. It shows
  // what the channel has for that file.
  let selected;
  const raw = ctx.channelModule.createViewerChannel({
    changed(state, ended) {
      callbacks.push(state.running || state.kept ? "loading" : "ready");
      if (state.progress) progresses.push(state.progress);
      const another = state.comparison !== currentData?.comparison;
      if (another) selected = state.comparison.files[0]?.id;
      currentData = { ...state, selected, get detail() { return this.details.get(this.selected); }, outcome: ended?.outcome, context: ended?.context };
      if (during) during();
      else if (another) raw.want(selected ? [selected] : []);
    },
    waiting(seconds) { waits.push(seconds); during?.(); },
    closed() { callbacks.push("closed"); currentData = undefined; },
  });
  const channel = {
    raw,
    selectFile(fileId) { selected = fileId; if (currentData) currentData.selected = fileId; raw.want([fileId]); },
    loadSelected() { raw.act({ op: "load", fileId: selected }); },
    loadMore() { raw.act({ op: "more", fileId: selected }); },
    showLines(gap, edge, most) { raw.act({ op: "lines", fileId: selected, gap, edge, most }); },
    readComparison() { raw.act({ op: "read" }); },
    refresh() { raw.act({ op: "refresh" }); },
  };
  function reply(data) { port.onmessage({ ports: [], data }); }
  handlers.message({ ports: [], data: { v: 1, kind: "probe", nonce: marker }, source: parent, origin: "http://127.0.0.1:12345" });
  reply({ v: 1, kind: "connected" });
  function summary(generation = 1, ...more) { reply({ v: 9, id: posted.at(-1).id, result: { comparison: "demo-a", generation, scopes: ["session:read", "diff:read", ...more] } }); }
  function refreshed(outcome, generation, extra = {}) { reply({ v: 9, id: posted.at(-1).id, result: { id: "demo-a", generation, outcome, ...extra } }); }
  function manifest(overrides = {}) { reply({ v: 9, id: posted.at(-1).id, result: { id: "demo-a", text: "Synthetic comparison A", generation: 1, listed: true, total: files.length, after: 0, files, ...overrides } }); }
  function detail(overrides = {}) {
    const request = posted.at(-1), file = fixture.find(file => file.id === request.fileId);
    reply({ v: 9, id: request.id, result: { id: "demo-a", generation: request.generation, fileId: request.fileId, detail: file.detail, ...overrides } });
  }
  return { channel, port, posted, callbacks, progresses, delays, timers, waits, refreshed, reply, summary, manifest, detail, set during(action) { during = action; }, get currentData() { return currentData; } };
}

test("viewer loads the list and then the wanted files one by one, and clears on a malformed reread", () => {
  const viewer = setup();
  viewer.summary(); viewer.manifest();
  assert.equal(viewer.posted.at(-1).op, "diff:detail");
  assert.equal(viewer.posted.at(-1).fileId, "f1");
  viewer.channel.selectFile("f2"); // sent after the first detail
  assert.equal(viewer.posted.length, 3);
  viewer.detail();
  assert.equal(viewer.currentData.details.get("f1").fileId, "f1");
  assert.equal(viewer.currentData.detail, undefined);
  assert.deepEqual([viewer.posted.length, viewer.posted.at(-1).fileId], [4, "f2"]);
  viewer.detail();
  assert.deepEqual([...viewer.currentData.details.keys()], ["f1", "f2"]);
  viewer.channel.readComparison(); viewer.summary(); viewer.manifest();
  assert.equal(viewer.posted.at(-1).fileId, "f1");
  viewer.detail({ fileId: "f2" });
  assert.equal(viewer.currentData, undefined);
  assert.equal(viewer.port.closed, true);
  const count = viewer.posted.length;
  viewer.channel.readComparison(); viewer.channel.selectFile("f2");
  assert.deepEqual([viewer.posted.length, viewer.currentData], [count, undefined]);
});

const closedDetail = { kind: "closed", reason: "large", old: { size: 600000, oid: "ab".repeat(20) }, new: { size: 1, oid: "cd".repeat(20) }, openable: true };
const closing = (...ids) => files.map(file => ids.includes(file.id) ? { ...file, closed: "large" } : file);

test("a closed file is opened only by an explicit load, and reading again closes it", () => {
  const viewer = setup(); viewer.summary(); viewer.manifest({ files: closing("f1") });
  assert.deepEqual([viewer.posted.at(-1).fileId, viewer.posted.at(-1).open], ["f1", false], "a closed file is described without a load");
  viewer.channel.loadSelected(); // ignored while its description is pending
  viewer.detail({ detail: closedDetail });
  viewer.channel.selectFile("f2");
  viewer.detail();
  const count = viewer.posted.length;
  viewer.channel.loadSelected();
  assert.equal(viewer.posted.length, count, "nothing to load for an open file");
  viewer.channel.selectFile("f1");
  assert.equal(viewer.posted.length, count, "a file is read once");
  viewer.channel.loadSelected();
  assert.equal(viewer.posted.at(-1).open, true);
  assert.equal(viewer.posted.at(-1).fileId, "f1");
  assert.equal(viewer.currentData.detail.detail.kind, "closed", "the description stays until the reply");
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

test("the content of a file above the limit is never requested", () => {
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
    const viewer = setup(); viewer.summary(); viewer.manifest({ files: closing("f1") });
    if (open) { viewer.detail({ detail: closedDetail }); viewer.channel.loadSelected(); }
    viewer.detail(detail && { detail });
    assert.equal(viewer.callbacks.at(-1), "closed", name);
  }
});

test("viewer rejects stale request ID and invalid generation", () => {
  const stale = setup(); stale.summary();
  stale.reply({ v: 9, id: 1, result: { id: "demo-a", text: "Synthetic comparison A", generation: 1, listed: true, total: files.length, after: 0, files } });
  assert.equal(stale.callbacks.at(-1), "closed");
  const invalid = setup(); invalid.summary(); invalid.manifest({ generation: -1 });
  assert.equal(invalid.callbacks.at(-1), "closed");
});

test("another generation drops every detail; an unavailable detail preserves the list", () => {
  const viewer = setup(); viewer.summary(); viewer.manifest(); viewer.detail();
  viewer.channel.selectFile("f2"); viewer.detail({ detail: {kind:"unavailable",reason:"limit"} });
  assert.equal(viewer.currentData.comparison.files.length, files.length);
  assert.equal(viewer.currentData.details.get("f1").generation, 1);
  viewer.channel.readComparison(); viewer.summary(2); viewer.manifest({ generation: 2 });
  assert.equal(viewer.currentData.details.size, 0);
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
  assert.equal(viewer.currentData.progress, undefined);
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
const rows = (after, count, total, extra = {}) => ({ detail: { kind: "text", total, after, outline: null, rest: 0, hunks: [{ oldStart: 0, oldCount: 0, newStart: after + 1, newCount: count, continues: after > 0,
  rows: Array.from({ length: count }, (_, index) => ({ kind: "addition", old: null, new: after + index + 1, text: `line ${after + index + 1}`, ending: "lf", cut: null })), ...extra }] } });
function listed(closed = null) {
  const viewer = setup(); viewer.summary();
  viewer.manifest({ total: 2, files: [{ ...added(1), closed }, added(2)] });
  if (closed) { viewer.detail({ detail: { ...closedDetail, reason: closed, old: null, new: closedDetail.old } }); viewer.channel.loadSelected(); }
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
    assert.deepEqual([viewer.posted.length, viewer.posted.at(-1).fileId], [count + 2, "f2"], "and then follow");
    viewer.detail(rows(0, 1, 1));
    viewer.channel.selectFile("f1");
    assert.deepEqual(shown(viewer), [1, 4, 4, 4, 5]);
    assert.equal(viewer.currentData.detail.detail.hunks[0].pieces[0], first, "earlier rows are the same array");
    viewer.channel.loadMore(); viewer.detail(rows(4, 1, 5));
    assert.deepEqual(shown(viewer), [1, 5, 5, 5, 5]);
    viewer.channel.loadMore();
    assert.equal(viewer.posted.length, count + 3, "nothing after the last page");
  }
});

test("an unavailable page replaces the rows, and every other file keeps its own", () => {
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
  other.detail(rows(0, 1, 1));
  const requests = other.posted.length;
  other.channel.loadMore();
  assert.equal(other.posted.length, requests, "no page after the last one of this file");
  other.channel.selectFile("f1");
  assert.deepEqual(shown(other), [1, 2, 2, 2, 5]);
  other.channel.loadMore();
  assert.deepEqual([other.posted.at(-1).fileId, other.posted.at(-1).after], ["f1", 2]);
  other.detail(rows(2, 3, 5));
  other.channel.readComparison(); other.summary(); other.manifest({ total: 2, files: [added(1), added(2)] });
  assert.equal(other.posted.at(-1).after, 0);
});

// US-036: the viewer checks the sizes itself, and keeps them with the row.
test("viewer checks the sizes of a shortened row", () => {
  const shortened = cut => { const page = rows(0, 1, 1); Object.assign(page.detail.hunks[0].rows[0], { text: "x".repeat(512), cut }); return page; };
  const good = listed();
  good.detail(shortened({ before: 0, after: 3585 }));
  assert.deepEqual({ ...good.currentData.detail.detail.hunks[0].pieces[0][0].cut }, { before: 0, after: 3585 });
  for (const cut of [{ before: 0, after: 3584 }, { before: 0 }, undefined]) {
    const bad = listed();
    bad.detail(shortened(cut));
    assert.equal(bad.callbacks.at(-1), "closed");
  }
});

test("viewer closes on every inconsistent detail page", () => {
  for (const [name, second] of [
    ["gap", rows(3, 1, 4)],
    ["overlap", rows(1, 2, 4)],
    ["repeated page", rows(0, 2, 4)],
    ["changed total", rows(2, 2, 5)],
    ["empty page", { detail: { kind: "text", total: 4, after: 2, outline: null, rest: 0, hunks: [] } }],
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

// US-033: a viewer that shows one file per path. Each path is "old>new".
const listFiles = (paths, closed = []) => paths.map((path, index) => {
  const [old, next] = path.split(">").map(name => name ? Buffer.from(name).toString("hex") : null);
  return { id: `f${index + 1}`, change: !old ? "added" : !next ? "deleted" : old === next ? "modified" : "renamed", oldPath: old, newPath: next,
    oldMode: old && "100644", newMode: next && "100644", closed: closed.includes(path) ? "lockfile" : null };
});
const listOf = (paths, generation, closed) => ({ generation, total: paths.length, files: listFiles(paths, closed) });
const metadata = { kind: "metadata" };
const emptyText = { kind: "text", total: 0, after: 0, outline: null, rest: 0, hunks: [] };
function refreshable(paths = [">a", ">b", ">c"], closed) {
  const viewer = setup(); viewer.summary(1, "diff:refresh"); viewer.manifest(listOf(paths, 1, closed));
  if (paths.length) viewer.detail({ detail: paths[0].startsWith(">") ? emptyText : metadata });
  return viewer;
}

test("a refresh needs the scope, and is sent after the present request", () => {
  const viewer = setup(); viewer.channel.refresh?.(); viewer.summary(); viewer.manifest(); viewer.detail();
  const count = viewer.posted.length;
  viewer.channel.refresh();
  assert.equal(viewer.posted.length, count, "no scope");
  assert.equal(viewer.callbacks.at(-1), "ready");
  const busy = refreshable();
  busy.channel.selectFile("f2");
  const pending = busy.posted.length;
  busy.channel.refresh();
  assert.equal(busy.posted.length, pending, "another request is pending");
  assert.equal(busy.currentData.kept.op, "refresh");
  busy.detail({ detail: emptyText });
  busy.channel.refresh(); busy.channel.selectFile("f1"); busy.channel.readComparison();
  assert.equal(busy.posted.length, pending + 1, "one request, and nothing else meanwhile");
  assert.deepEqual({ ...busy.posted.at(-1) }, { v: 9, id: pending + 1, op: "diff:refresh", resource: "demo-a", generation: 1 });
  assert.equal(busy.delays.at(-1), 36000);
  assert.deepEqual([...new Set(busy.delays.slice(1, -1))], [6000]);
});

test("the earlier comparison stays visible until the refreshed list is complete", () => {
  const viewer = refreshable();
  const { comparison, detail } = viewer.currentData;
  const shown = () => viewer.currentData.comparison === comparison && viewer.currentData.detail === detail && viewer.currentData.selected === "f1" && viewer.currentData.running?.op === "refresh";
  viewer.channel.refresh();
  assert.equal(viewer.callbacks.at(-1), "loading");
  assert.ok(shown());
  viewer.refreshed("refreshed", 2);
  assert.ok(shown());
  assert.deepEqual({ ...viewer.posted.at(-1) }, { v: 9, id: viewer.posted.length, op: "diff:manifest", resource: "demo-a", generation: 2, after: 0 });
  viewer.manifest({ generation: 2, total: 2, files: listFiles([">0"]) });
  assert.ok(shown(), "not a partial list");
  assert.equal(viewer.posted.at(-1).after, 1);
  viewer.manifest({ generation: 2, total: 2, after: 1, files: listFiles([">0", ">a"]).slice(1) });
  assert.equal(viewer.currentData.comparison.generation, 2);
  assert.equal(viewer.currentData.details.size, 0);
  assert.equal(viewer.callbacks.at(-1), "ready");
  assert.equal(viewer.currentData.outcome, "refreshed");
  assert.equal(viewer.currentData.session.generation, 2);
  viewer.detail({ detail: emptyText });
  assert.equal(viewer.currentData.outcome, undefined, "reported once");
  viewer.channel.refresh();
  assert.equal(viewer.posted.at(-1).generation, 2);
});

test("a file that was loaded is closed again after a refresh", () => {
  const viewer = refreshable([">a", ">lock"], [">lock"]);
  const described = { ...closedDetail, reason: "lockfile", old: null, new: closedDetail.old };
  viewer.channel.selectFile("f2"); viewer.detail({ detail: described });
  viewer.channel.loadSelected(); viewer.detail({ detail: emptyText });
  viewer.channel.refresh(); viewer.refreshed("refreshed", 2); viewer.manifest(listOf([">lock"], 2, [">lock"]));
  assert.deepEqual([viewer.posted.at(-1).fileId, viewer.posted.at(-1).open], ["f1", false]);
  viewer.detail({ detail: described });
  assert.equal(viewer.currentData.detail.detail.kind, "closed");
});

test("a failed refresh keeps the comparison, the selection and the next page", () => {
  for (const outcome of ["changed", "limit", "unsupported", "unreadable"]) {
    const viewer = setup(); viewer.summary(1, "diff:refresh");
    viewer.manifest({ total: 2, files: [added(1), added(2)] });
    viewer.detail({ detail: emptyText });
    viewer.channel.selectFile("f2"); viewer.detail(rows(0, 2, 5));
    const { comparison, detail } = viewer.currentData;
    viewer.channel.refresh(); viewer.refreshed(outcome, 1);
    assert.equal(viewer.callbacks.at(-1), "ready");
    assert.equal(viewer.currentData.outcome, outcome);
    assert.ok(viewer.currentData.comparison === comparison && viewer.currentData.detail === detail && viewer.currentData.selected === "f2");
    viewer.channel.loadMore();
    assert.deepEqual([viewer.posted.at(-1).fileId, viewer.posted.at(-1).after, viewer.posted.at(-1).generation], ["f2", 2, 1]);
    viewer.detail(rows(2, 3, 5));
    assert.deepEqual(shown(viewer), [1, 5, 5, 5, 5]);
    assert.equal(viewer.currentData.outcome, undefined);
    viewer.channel.refresh(); viewer.refreshed("refreshed", 2);
    assert.equal(viewer.posted.at(-1).generation, 2, "a later refresh works");
  }
});

test("a refresh works from and to an empty or unlisted comparison", () => {
  const viewer = refreshable([]);
  assert.equal(viewer.callbacks.at(-1), "ready");
  viewer.channel.refresh(); viewer.refreshed("unreadable", 1);
  assert.equal(viewer.currentData.comparison.total, 0);
  viewer.channel.refresh(); viewer.refreshed("refreshed", 2); viewer.manifest(listOf([">a"], 2));
  viewer.detail({ detail: emptyText });
  viewer.channel.refresh(); viewer.refreshed("refreshed", 3); viewer.manifest({ generation: 3, listed: false, total: 2001, files: [] });
  const state = () => { const { selected, detail, outcome, comparison } = viewer.currentData; return [viewer.callbacks.at(-1), selected, detail, outcome, comparison.listed, comparison.total]; };
  assert.deepEqual(state(), ["ready", undefined, undefined, "refreshed", false, 2001]);
  viewer.channel.refresh(); viewer.refreshed("refreshed", 4); viewer.manifest(listOf([], 4));
  assert.deepEqual(state(), ["ready", undefined, undefined, "refreshed", true, 0]);
  viewer.channel.refresh(); viewer.refreshed("refreshed", 5); viewer.manifest(listOf([">a"], 5));
  assert.equal(viewer.posted.at(-1).fileId, "f1");
});

// SR-17: the viewer checks the generation itself.
test("viewer closes on every unexpected refresh reply", () => {
  for (const [name, ...reply] of [
    ["repeated generation", "refreshed", 1],
    ["skipped generation", "refreshed", 3],
    ["failure with the next generation", "changed", 2],
    ["unknown outcome", "partial", 1],
    ["unknown outcome with the next generation", "partial", 2],
    ["additional field", "refreshed", 2, { text: "x" }],
    ["another comparison", "refreshed", 2, { id: "demo-b" }],
  ]) {
    const viewer = refreshable();
    viewer.channel.refresh(); viewer.refreshed(...reply);
    assert.equal(viewer.callbacks.at(-1), "closed", name);
    assert.equal(viewer.port.closed, true, name);
  }
  const list = refreshable();
  list.channel.refresh(); list.refreshed("refreshed", 2); list.manifest(listOf([">a"], 1));
  assert.equal(list.callbacks.at(-1), "closed", "a list of the earlier generation");
});

// US-041: a change at line 21, and another one at line 41 on the next page. The
// file has 60 lines.
const unchanged = line => ({ kind: "context", old: line, new: line, text: `line ${line}`, ending: "lf", cut: null });
const gapped = after => ({ detail: { kind: "text", total: 4, after, outline: null, rest: 19, hunks: [{ oldStart: 21 + 10 * after, oldCount: 1, newStart: 21 + 10 * after, newCount: 1, continues: false,
  rows: [{ ...unchanged(21 + 10 * after), kind: "deletion", new: null }, { ...unchanged(21 + 10 * after), kind: "addition", old: null, text: "new" }] }] } });
const modified = number => ({ ...added(number), change: "modified", oldPath: added(number).newPath, oldMode: "100644" });
function gappy(...scopes) {
  const viewer = setup(); viewer.summary(1, ...scopes.length ? scopes : ["context:read", "diff:refresh"]);
  viewer.manifest({ total: 2, files: [modified(1), modified(2)] });
  viewer.detail(gapped(0));
  viewer.lines = (context, extra = {}) => {
    const { id, generation, fileId, start, count } = viewer.posted.at(-1);
    context ??= { kind: "lines", rows: Array.from({ length: count }, (_, index) => unchanged(start + index)) };
    viewer.reply({ v: 9, id, result: { id: "demo-a", generation, fileId, start, context, ...extra } });
  };
  // Copied, because the arrays of the viewer belong to its own context.
  viewer.gap = id => { const gap = viewer.currentData.detail.context.get(id); return [gap.above, gap.below].map(pages => Array.from(pages, rows => Array.from(rows, row => row.new)).flat()); };
  return viewer;
}

test("shown lines are requested at an edge of a gap and kept apart from the diff", () => {
  const viewer = gappy();
  const original = viewer.currentData.detail.detail;
  viewer.channel.showLines(1, "end", 2);
  assert.deepEqual({ ...viewer.posted.at(-1) }, { v: 9, id: 4, op: "context:read", resource: "demo-a", generation: 1, fileId: "f1", open: false, start: 19, count: 2, edge: "end" });
  assert.equal(viewer.callbacks.at(-1), "loading");
  viewer.channel.showLines(1, "end", 2); viewer.channel.loadMore();
  assert.equal(viewer.posted.length, 4, "one request at a time");
  viewer.lines();
  assert.equal(viewer.posted.length, 4, "nothing more for a file that was busy");
  assert.equal(viewer.currentData.context.start, 19);
  assert.deepEqual(viewer.gap(1), [[], [19, 20]]);
  viewer.channel.showLines(1, "start", 3); viewer.lines();
  viewer.channel.showLines(1, "end", 3);
  // Fewer lines than requested, from the edge.
  viewer.lines({ kind: "lines", rows: [unchanged(18)] });
  assert.deepEqual(viewer.gap(1), [[1, 2, 3], [18, 19, 20]]);
  viewer.channel.showLines(1, "start", 500);
  assert.deepEqual([viewer.posted.at(-1).start, viewer.posted.at(-1).count], [4, 14], "no more than the hidden lines");
  viewer.lines();
  assert.deepEqual(viewer.gap(1).flat(), Array.from({ length: 20 }, (_, index) => index + 1));
  const count = viewer.posted.length;
  viewer.channel.showLines(1, "start", 1); viewer.channel.showLines(22, "start", 1); viewer.channel.showLines(5, "start", 1);
  assert.equal(viewer.posted.length, count, "nothing is hidden, or not known yet");
  assert.equal(viewer.currentData.detail.detail, original, "the diff itself stays as it was");
  viewer.channel.loadMore(); viewer.detail(gapped(2));
  assert.equal(viewer.gap(1).flat().length, 20, "kept with the next page");
  viewer.channel.showLines(42, "start", 2); viewer.lines();
  assert.deepEqual(viewer.gap(42), [[42, 43], []]);
  // Another file keeps them, and a refresh drops them.
  viewer.channel.selectFile("f2"); viewer.detail(gapped(0));
  assert.equal(viewer.currentData.detail.context, undefined);
  viewer.channel.selectFile("f1");
  assert.deepEqual(viewer.gap(42), [[42, 43], []]);
  viewer.channel.refresh(); viewer.refreshed("refreshed", 2); viewer.manifest({ generation: 2, total: 1, files: [modified(1)] }); viewer.detail(gapped(0));
  assert.equal(viewer.currentData.detail.context, undefined);
});

test("no lines are requested without the scope or without a text diff", () => {
  const viewer = gappy("diff:refresh");
  viewer.channel.showLines(1, "end", 2);
  assert.equal(viewer.posted.length, 3);
  const other = gappy();
  other.channel.selectFile("f2"); other.detail({ detail: { kind: "unavailable", reason: "limit" } });
  other.channel.showLines(1, "end", 2);
  assert.equal(other.posted.length, 4);
  assert.equal(other.callbacks.at(-1), "ready");
});

test("lines that cannot be shown leave the diff and other gaps", () => {
  const viewer = gappy();
  viewer.channel.showLines(1, "end", 2); viewer.lines({ kind: "unavailable", reason: "limit" });
  assert.equal(viewer.callbacks.at(-1), "ready");
  assert.equal(viewer.currentData.detail.context.get(1).failed, "limit");
  assert.equal(viewer.currentData.detail.detail.kind, "text");
  viewer.channel.showLines(1, "end", 2);
  assert.equal(viewer.posted.length, 4);
  viewer.channel.loadMore(); viewer.detail(gapped(2));
  viewer.channel.showLines(22, "end", 2); viewer.lines();
  assert.deepEqual(viewer.gap(22), [[], [39, 40]]);
});

// A request during a wait would count as early, and five of them end the session.
test("nothing is requested during a wait, in any file or after a refresh", () => {
  const viewer = gappy();
  viewer.channel.showLines(1, "end", 2);
  const before = viewer.timers.size;
  viewer.lines({ kind: "wait", seconds: 7 });
  assert.ok(viewer.delays.at(-1) >= 7000 && viewer.delays.at(-1) < 8000);
  assert.equal(viewer.timers.size, before, "the wait replaces the time limit of the request");
  const [end] = [...viewer.timers.values()];
  assert.deepEqual(viewer.waits, [7]);
  assert.equal(viewer.callbacks.at(-1), "ready");
  const blocked = () => { const count = viewer.posted.length; viewer.channel.showLines(1, "end", 2); viewer.channel.showLines(1, "start", 2); assert.equal(viewer.posted.length, count); };
  blocked();
  viewer.channel.loadMore(); viewer.detail(gapped(2)); blocked();
  viewer.channel.selectFile("f2"); viewer.detail(gapped(0)); blocked();
  viewer.channel.refresh(); viewer.refreshed("refreshed", 2); viewer.manifest({ generation: 2, total: 1, files: [modified(1)] }); viewer.detail(gapped(0)); blocked();
  viewer.channel.readComparison(); viewer.summary(2, "context:read"); viewer.manifest({ generation: 2, total: 1, files: [modified(1)] }); viewer.detail(gapped(0)); blocked();
  assert.deepEqual(viewer.waits, [7]);
  end();
  assert.deepEqual(viewer.waits, [7, undefined]);
  viewer.channel.showLines(1, "end", 2);
  assert.equal(viewer.posted.at(-1).op, "context:read");
  viewer.lines();
  assert.deepEqual(viewer.gap(1), [[], [19, 20]]);
});

test("viewer closes on lines that are not those of the request", () => {
  for (const [name, context, extra] of [
    ["another edge", { kind: "lines", rows: [unchanged(18)] }],
    ["a hole", { kind: "lines", rows: [unchanged(18), unchanged(20)] }],
    ["other numbers", { kind: "lines", rows: [{ ...unchanged(20), old: 19 }] }],
    ["too many", { kind: "lines", rows: [17, 18, 19, 20].map(unchanged) }],
    ["a wrong start", undefined, { start: 17 }],
    ["another file", undefined, { fileId: "f2" }],
    ["changed without open", { kind: "unavailable", reason: "changed" }],
    ["no seconds", { kind: "wait", seconds: 0 }],
  ]) {
    const viewer = gappy();
    viewer.channel.showLines(1, "end", 3); viewer.lines(context, extra);
    assert.equal(viewer.callbacks.at(-1), "closed", name);
    assert.equal(viewer.port.closed, true, name);
  }
});

// US-052: several files. `raw` is the channel itself.
const many = (count, change = {}) => Array.from({ length: count }, (_, index) => ({ ...modified(index + 1), ...change[index + 1] }));
function panel(count = 8, change = {}, ...scopes) {
  const viewer = setup(); viewer.summary(1, "context:read", "diff:refresh", ...scopes);
  viewer.manifest({ total: count, files: many(count, change) });
  viewer.sent = () => { const { op, fileId, after, open } = viewer.posted.at(-1); return [op, fileId, after, open].filter(value => value !== undefined).join(" "); };
  viewer.lines = context => {
    const { id, generation, fileId, start, count: lines } = viewer.posted.at(-1);
    context ??= { kind: "lines", rows: Array.from({ length: lines }, (_, index) => unchanged(start + index)) };
    viewer.reply({ v: 9, id, result: { id: "demo-a", generation, fileId, start, context } });
  };
  return viewer;
}

test("wanted files load in their order, once each, and a new list replaces the earlier one", () => {
  const viewer = panel();
  const { raw } = viewer.channel;
  raw.want(["f1", "f5", "f4", "f6"]);
  assert.equal(viewer.sent(), "diff:detail f1 0 false", "the present request ends first");
  viewer.detail(gapped(0));
  assert.equal(viewer.sent(), "diff:detail f5 0 false");
  raw.want(["f8", "f5", "f1", "f2"]);
  viewer.detail(gapped(0)); assert.equal(viewer.sent(), "diff:detail f8 0 false");
  viewer.detail(gapped(0)); assert.equal(viewer.sent(), "diff:detail f2 0 false", "loaded files are not read again");
  viewer.detail(gapped(0));
  const count = viewer.posted.length;
  raw.want(["f1", "f2", "f5", "f8"]); raw.want([]); raw.want(["f999"]);
  assert.equal(viewer.posted.length, count);
  assert.deepEqual([...viewer.currentData.details.keys()], ["f1", "f5", "f8", "f2"]);
});

test("a file that loads by itself says nothing and disables nothing", () => {
  const viewer = panel();
  viewer.channel.raw.want(["f1", "f2"]);
  const calls = viewer.callbacks.length;
  viewer.detail(gapped(0)); viewer.detail(gapped(0));
  assert.deepEqual(viewer.callbacks.slice(calls), ["ready", "ready"]);
  assert.deepEqual([viewer.currentData.running, viewer.currentData.kept, viewer.currentData.outcome, viewer.currentData.context], Array(4).fill(undefined));
});

test("what a person asks for is kept during a request, and goes before the wanted files", () => {
  const closed = { 3: { closed: "large" } };
  for (const [name, action, expected] of [
    ["load", { op: "load", fileId: "f3" }, "diff:detail f3 0 true"],
    ["more", { op: "more", fileId: "f2" }, "diff:detail f2 2 false"],
    ["lines", { op: "lines", fileId: "f2", gap: 1, edge: "end", most: 2 }, "context:read f2 false"],
    ["refresh", { op: "refresh" }, "diff:refresh"],
    ["read", { op: "read" }, "session:read"],
  ]) {
    const viewer = panel(8, closed);
    const { raw } = viewer.channel;
    raw.want(["f1", "f2", "f3", "f4", "f5", "f6"]);
    viewer.detail(gapped(0)); viewer.detail(gapped(0)); viewer.detail({ detail: closedDetail });
    assert.equal(viewer.sent(), "diff:detail f4 0 false");
    const count = viewer.posted.length;
    raw.act(action);
    assert.equal(viewer.posted.length, count, name);
    assert.equal(viewer.currentData.kept, action, `${name} is kept`);
    // Only one is kept.
    raw.act({ op: "more", fileId: "f1" }); raw.act({ op: "refresh" }); raw.act(action);
    assert.equal(viewer.currentData.kept, action, name);
    viewer.detail(gapped(0));
    assert.equal(viewer.sent(), expected, name);
    assert.equal(viewer.posted.length, count + 1);
    assert.deepEqual([viewer.currentData.running, viewer.currentData.kept], [action, undefined], name);
    raw.act(action);
    assert.equal(viewer.currentData.kept, undefined, `${name}: not twice for one file`);
  }
});

test("another file can be asked for while the first action runs", () => {
  const viewer = panel();
  const { raw } = viewer.channel;
  raw.want(["f1", "f2", "f3"]);
  viewer.detail(gapped(0)); viewer.detail(gapped(0)); viewer.detail(gapped(0));
  raw.act({ op: "more", fileId: "f1" });
  raw.act({ op: "lines", fileId: "f2", gap: 1, edge: "end", most: 3 });
  raw.want(["f7"]);
  viewer.detail(gapped(2));
  assert.equal(viewer.sent(), "context:read f2 false");
  viewer.lines();
  assert.equal(viewer.sent(), "diff:detail f7 0 false", "and then the wanted files");
  const { details } = viewer.currentData;
  assert.deepEqual([1, 2, 3].map(number => details.get(`f${number}`).detail.received), [4, 2, 2]);
  assert.deepEqual([1, 2, 3].map(number => details.get(`f${number}`).context?.size), [undefined, 1, undefined]);
});

test("the other files keep the same objects when one changes", () => {
  const viewer = panel();
  viewer.channel.raw.want(["f1", "f2"]);
  viewer.detail(gapped(0));
  const first = viewer.currentData.details.get("f1");
  viewer.detail(gapped(0));
  viewer.channel.raw.act({ op: "more", fileId: "f2" }); viewer.detail(gapped(2));
  assert.equal(viewer.currentData.details.get("f1"), first);
});

test("a wait that begins drops the lines that are kept, and other actions stay", () => {
  for (const [action, expected] of [[{ op: "lines", fileId: "f2", gap: 1, edge: "end", most: 3 }, "diff:detail f5 0 false"], [{ op: "more", fileId: "f2" }, "diff:detail f2 2 false"]]) {
    const viewer = panel();
    const { raw } = viewer.channel;
    raw.want(["f1", "f2"]);
    viewer.detail(gapped(0)); viewer.detail(gapped(0));
    raw.act({ op: "lines", fileId: "f1", gap: 1, edge: "end", most: 2 });
    raw.act(action);
    raw.want(["f5"]);
    viewer.lines({ kind: "wait", seconds: 5 });
    assert.equal(viewer.sent(), expected);
    assert.equal(viewer.currentData.kept, undefined);
    assert.equal(viewer.waits.at(-1), 5);
  }
});

test("a reply for another file closes the viewer", () => {
  for (const ask of [
    () => {},
    raw => raw.act({ op: "more", fileId: "f1" }),
    raw => raw.act({ op: "lines", fileId: "f1", gap: 1, edge: "end", most: 2 }),
  ]) {
    const viewer = panel();
    const { raw } = viewer.channel;
    raw.want(["f1", "f2"]); viewer.detail(gapped(0)); viewer.detail(gapped(0));
    raw.want(["f3"]); ask(raw);
    if (viewer.currentData.kept) viewer.detail(gapped(0));
    const { id, op } = viewer.posted.at(-1);
    viewer.reply({ v: 9, id, result: op === "context:read" ? { id: "demo-a", generation: 1, fileId: "f2", start: 19, context: { kind: "lines", rows: [unchanged(19), unchanged(20)] } } :
      { id: "demo-a", generation: 1, fileId: "f2", ...gapped(viewer.posted.at(-1).after) } });
    assert.equal(viewer.callbacks.at(-1), "closed");
  }
});

test("a refresh during automatic loading: failed, it goes on; done, nothing of the old list is asked", () => {
  for (const outcome of ["changed", "refreshed"]) {
    const viewer = panel();
    const { raw } = viewer.channel;
    raw.want(["f1", "f2", "f3"]);
    viewer.detail(gapped(0));
    raw.act({ op: "refresh" });
    viewer.detail(gapped(0));
    assert.equal(viewer.sent(), "diff:refresh");
    const count = viewer.posted.length;
    raw.want(["f4"]); raw.act({ op: "more", fileId: "f1" }); raw.act({ op: "read" });
    assert.equal(viewer.posted.length, count);
    assert.equal(viewer.currentData.kept, undefined, "nothing is kept that the new list would drop");
    if (outcome === "changed") {
      viewer.refreshed(outcome, 1);
      assert.equal(viewer.sent(), "diff:detail f4 0 false");
      viewer.detail(gapped(0));
      raw.act({ op: "more", fileId: "f1" });
      assert.equal(viewer.sent(), "diff:detail f1 2 false");
    } else {
      viewer.refreshed(outcome, 2);
      raw.want(["f4"]); raw.act({ op: "more", fileId: "f1" });
      assert.deepEqual([viewer.posted.length, viewer.sent()], [count + 1, "diff:manifest 0"]);
      viewer.manifest({ generation: 2, total: 2, files: many(2) });
      assert.deepEqual([viewer.sent(), viewer.posted.at(-1).generation, viewer.currentData.details.size], ["diff:detail f1 0 false", 2, 0]);
    }
  }
});

// The viewer looks at its panel in every event, also in those between two requests.
test("files wanted in the middle of an event wait for what goes before them", () => {
  const viewer = panel();
  const { raw } = viewer.channel;
  raw.want(["f1", "f2"]);
  viewer.detail(gapped(0)); viewer.detail(gapped(0));
  raw.act({ op: "lines", fileId: "f1", gap: 1, edge: "end", most: 2 });
  raw.act({ op: "more", fileId: "f2" });
  viewer.during = () => raw.want(["f6"]);
  viewer.lines({ kind: "wait", seconds: 5 });
  assert.equal(viewer.sent(), "diff:detail f2 2 false", "the action that was kept");
  viewer.detail(gapped(2));
  assert.equal(viewer.sent(), "diff:detail f6 0 false");
  viewer.detail(gapped(0));
  raw.act({ op: "refresh" }); viewer.refreshed("refreshed", 2);
  viewer.during = () => raw.want(["f7"]);
  viewer.manifest({ generation: 2, total: 8, files: many(8).slice(0, 5) });
  assert.equal(viewer.sent(), "diff:manifest 5", "the next page of the list");
});

test("a new list drops the wanted files of the earlier one", () => {
  const viewer = panel();
  viewer.detail(gapped(0));
  viewer.during = () => {};
  viewer.channel.raw.want(["f2", "f3", "f4"]);
  viewer.channel.raw.act({ op: "refresh" });
  viewer.detail(gapped(0));
  viewer.refreshed("refreshed", 2);
  const count = viewer.posted.length;
  viewer.manifest({ generation: 2, total: 8, files: many(8) });
  assert.equal(viewer.posted.length, count);
});

test("reading again keeps the earlier comparison until the list is complete", () => {
  const viewer = panel();
  viewer.detail(gapped(0));
  const { comparison, detail } = viewer.currentData;
  const same = () => viewer.currentData.comparison === comparison && viewer.currentData.detail === detail;
  viewer.channel.readComparison(); assert.ok(same());
  viewer.summary(); viewer.manifest({ total: 2, files: many(1) }); assert.ok(same());
  viewer.manifest({ total: 2, after: 1, files: many(2).slice(1) });
  assert.equal(viewer.currentData.comparison.files.length, 2);
  assert.equal(viewer.currentData.details.size, 0);
});

// A model of the rules of the host, and of what a person sees. Files have 2 pages,
// or are closed. In every step anything can happen that the viewer permits.
test("generated clicks, places, waits and refreshes never send a wrong request or lose a click", t => {
  const totals = { requests: 0, actions: 0, kept: 0, waits: 0, refreshes: 0, disabled: 0 };
  let seed = 52;
  const random = limit => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; return (seed >>> 0) % limit; };
  for (let run = 0; run < 600; run++) {
    const size = 1 + random(9);
    const closed = Object.fromEntries(Array.from({ length: size }, (_, index) => [index + 1, random(4) === 0 ? { closed: "large" } : {}]));
    const viewer = panel(size, closed);
    const { raw } = viewer.channel;
    let answered = viewer.posted.length - 1, generation = 1, listing = false, waiting = false;
    // By file: the value of `open`, the pages received, and the hidden lines 1 to 20.
    const host = new Map();
    // `lately` also has what was wanted earlier in the same step.
    let asked, wanted = ["f1"], lately = [];
    const somewhere = () => { lately.push(...wanted); wanted = Array.from({ length: random(5) }, () => `f${1 + random(size)}`); raw.want(wanted); };
    // The panel is looked at in every event.
    viewer.during = () => { if (random(2)) somewhere(); else raw.want(wanted); };
    const inspect = () => {
      assert.ok(viewer.port.closed !== true, "the session goes on");
      assert.ok(viewer.posted.length - answered <= 1, "one request at a time");
      if (viewer.posted.length === answered) return;
      const request = viewer.posted.at(-1);
      if (request === asked) return;
      asked = request;
      totals.requests++;
      if (request.op !== "session:read") assert.equal(request.generation, generation);
      if (request.op === "diff:manifest") return assert.ok(listing);
      assert.ok(!listing, `${request.op} while the list is read`);
      const known = host.get(request.fileId);
      if (request.op === "context:read") {
        assert.ok(!waiting, "no early request");
        assert.ok(known && known.open === request.open && request.start >= known.hidden[0] && request.start + request.count - 1 <= known.hidden[1]);
      } else if (request.op === "diff:detail" && request.after > 0) assert.ok(known && known.open === request.open && known.received === request.after && request.after < 4);
      else if (request.op === "diff:detail") {
        if (request.open) assert.ok(known?.closed, "opened only after its description");
        else {
          assert.equal(known, undefined, "a file is read once");
          assert.ok([...lately, ...wanted].includes(request.fileId), "only a wanted file loads by itself");
        }
      }
    };
    const answer = () => {
      const request = viewer.posted.at(-1);
      answered = viewer.posted.length;
      if (request.op === "session:read") { host.clear(); listing = true; viewer.summary(generation, "context:read", "diff:refresh"); }
      else if (request.op === "diff:refresh") {
        if (random(2)) { viewer.refreshed("changed", generation); return; }
        generation++; host.clear(); listing = true; totals.refreshes++;
        viewer.refreshed("refreshed", generation);
      } else if (request.op === "diff:manifest") { listing = false; wanted = ["f1"]; viewer.manifest({ generation, total: size, files: many(size, closed) }); }
      else if (request.op === "context:read") {
        if (random(3) === 0) { waiting = true; totals.waits++; viewer.lines({ kind: "wait", seconds: 9 }); return; }
        const { hidden } = host.get(request.fileId);
        if (request.edge === "start") hidden[0] += request.count; else hidden[1] -= request.count;
        viewer.lines();
      } else if (closed[Number(request.fileId.slice(1))].closed && !request.open) {
        host.set(request.fileId, { closed: true });
        viewer.detail({ detail: closedDetail });
      } else if (random(12) === 0) {
        host.set(request.fileId, {});
        viewer.detail({ detail: { kind: "unavailable", reason: "limit" } });
      } else {
        const known = host.get(request.fileId);
        host.set(request.fileId, { open: request.open, received: request.after + 2, hidden: request.after ? known.hidden : [1, 20] });
        viewer.detail(gapped(request.after));
      }
    };
    // Whether a person sees this button, and whether it is enabled.
    const offered = action => {
      const known = host.get(action.fileId);
      if (!("fileId" in action)) return true;
      if (action.op === "load") return known?.closed === true;
      if (action.op === "more") return known?.received === 2;
      return known?.received > 0 && known.hidden[0] <= known.hidden[1] && !waiting;
    };
    const enabled = ({ running, kept }, action) => !kept && running?.op !== "read" && running?.op !== "refresh" && !("fileId" in action && running?.fileId === action.fileId);
    inspect();
    for (let step = 0; step < 60; step++) {
      const kind = random(10);
      lately = [];
      if (kind < 4) { if (viewer.posted.length > answered) answer(); }
      else if (kind < 6) somewhere();
      else if (kind === 6 && waiting) {
        // The timer of the wait is older than the one of any request.
        const [[id, end]] = viewer.timers;
        waiting = false; viewer.timers.delete(id); end();
      }
      else {
        const fileId = `f${1 + random(size)}`;
        const action = [{ op: "load", fileId }, { op: "more", fileId }, { op: "lines", fileId, gap: 1, edge: random(2) ? "start" : "end", most: 1 + random(12) }, { op: "lines", fileId, gap: 1, edge: "end", most: 500 }, { op: "refresh" }, { op: "read" }][random(20) === 0 ? 4 + random(2) : random(4)];
        const usable = enabled(viewer.currentData, action);
        const before = [viewer.currentData.running, viewer.currentData.kept];
        const possible = offered(action);
        raw.act(action);
        const { running, kept } = viewer.currentData;
        if (usable && possible) {
          assert.ok(running === action || kept === action, `an enabled button did nothing: ${JSON.stringify(action)}`);
          totals.actions++;
          if (kept === action) totals.kept++;
        } else {
          assert.deepEqual([running, kept], before);
          totals.disabled++;
        }
      }
      inspect();
    }
    // In the end every kept action and wanted file gets its request.
    for (let rest = 0; rest < 40 && viewer.posted.length > answered; rest++) { lately = []; answer(); inspect(); }
    assert.deepEqual([viewer.currentData.running, viewer.currentData.kept], [undefined, undefined]);
    assert.ok(wanted.every(fileId => Number(fileId.slice(1)) > size || viewer.currentData.details.has(fileId)), "every wanted file is loaded");
  }
  t.diagnostic(JSON.stringify(totals));
  for (const [name, value] of Object.entries(totals)) assert.ok(value > 100, `${name}: ${value}`);
});
