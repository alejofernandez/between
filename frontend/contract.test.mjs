// M2-04–M2-06, SR-17, SR-23, SR-31, SR-32; T-05, T-09, T-11, T-14.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ entryPoints: ["src/contract.ts"], bundle: true, write: false, platform: "node", format: "esm" });
const { validPage, createListAssembly, validSession, validDetail, validRequest, validReply, displayText, displayBytes, limits } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));
const files = JSON.parse(await readFile(new URL("./test-fixture.json", import.meta.url), "utf8"));
const demo = () => ({ id: "demo-a", text: "Synthetic comparison A", generation: 1, listed: true, total: files.length, after: 0, files: files.map(({ detail, ...file }) => structuredClone(file)) });
// One complete single-page list: the page rules plus the assembly rules.
const valid = result => validPage(result, "demo-a", 1, 0) && createListAssembly().add(result);
const detailReply = (file, detail = file.detail) => ({ id: "demo-a", generation: 1, fileId: file.id, detail });
const goodDetail = (file, detail) => validDetail(detailReply(file, detail), "demo-a", 1, file);

test("all synthetic detail variants, empty comparison and byte representations", () => {
  assert.ok(valid(demo()));
  for (const file of files) assert.ok(goodDetail(file), file.id);
  assert.ok(valid({ ...demo(), total: 0, files: [] }));
  assert.equal(displayBytes("3c622e5c00ff"), "<b.\\\\\\x00\\xff");
  assert.equal(displayText("<em>literal</em>\t\u202e\\"), "<em>literal</em>\\t\\u{202e}\\\\");
  assert.ok(validSession({ comparison: "demo-a", generation: 1, scopes: ["session:read", "diff:read"] }));
  assert.equal(validSession({ comparison: "demo-a", generation: 1, scopes: ["diff:read", "diff:read"] }), false);
});

test("wrong comparison, unsupported shape, generation, duplicate selection and path", () => {
  for (const change of [
    value => { value.id = "demo-b"; },
    value => { value.generation = 0; },
    value => { value.generation = limits.generation + 1; },
    value => { value.extra = true; },
    value => { value.files.push(value.files[0]); value.total++; },
    value => { value.files[1].newPath = value.files[0].newPath; },
    value => { value.files[1].newPath = "invalid hex"; },
    value => { value.files[1].newPath = "6162\n"; },
    value => { value.files[1].id = "f2\n"; },
    value => { value.files[1].detail = { kind: "html" }; },
    value => { value.files[0].change = "added"; },

  ]) {
    const value = demo();
    change(value);
    assert.equal(valid(value), false);
  }
});

test("hunks must have correct ranges, changes, line numbers and final lines", () => {
  for (const change of [
    hunk => { hunk.oldCount++; },
    hunk => { hunk.oldStart = 0; },
    hunk => { hunk.rows[0].new++; },
    hunk => { hunk.rows[0].ending = "none"; },
    hunk => { hunk.rows[2].new = 3; },
    hunk => { hunk.rows[0].text = "embedded\nnewline"; },
    hunk => { hunk.rows[0].text = "\ud800"; },
    hunk => { hunk.rows[0].ending = "unknown"; },
    hunk => { hunk.rows = []; },
    hunk => { hunk.extra = true; },
  ]) {
    const detail = structuredClone(files[0].detail);
    change(detail.hunks[0]);
    assert.equal(goodDetail(files[0], detail), false);
  }
  const gap = structuredClone(files[0].detail);
  gap.hunks[1].newStart++;
  assert.equal(goodDetail(files[0], gap), false);
});

test("file, row, field and serialized response limits reject excess", () => {
  const metadata = count => ({ ...demo(), total: count, files: Array.from({ length: count }, (_, index) => ({ id: `f${index + 1}`, change: "added", oldPath: null, oldMode: null, newPath: Buffer.from(`file-${index}`).toString("hex"), newMode: "100644" })) });
  assert.ok(valid(metadata(limits.files)));
  assert.equal(valid(metadata(limits.files + 1)), false);
  const manyRows = count => ({ kind: "text", hunks: [{ oldStart: 0, oldCount: 0, newStart: 1, newCount: count, rows: Array.from({ length: count }, (_, index) => ({ kind: "addition", old: null, new: index + 1, text: "x", ending: "lf" })) }] });
  assert.ok(goodDetail(files[1], manyRows(limits.rows)));
  assert.equal(goodDetail(files[1], manyRows(limits.rows + 1)), false);
  const large = manyRows(1);
  large.hunks[0].rows[0].text = "a".repeat(limits.field);
  assert.ok(goodDetail(files[1], large));
  large.hunks[0].rows[0].text += "a";
  assert.equal(goodDetail(files[1], large), false);
  const escaped = manyRows(128);
  for (const row of escaped.hunks[0].rows) row.text = "\u0001".repeat(1024);
  assert.equal(goodDetail(files[1], escaped), false, "JSON escaping exceeds serialized size despite bounded raw text");
});


test("aggregate hunk count is bounded and duplicate or sparse arrays fail", () => {
  const manyHunks = count => ({ kind: "text", hunks: Array.from({ length: count }, (_, index) => {
    const line = index * 3 + 1;
    return { oldStart: line, oldCount: 1, newStart: line, newCount: 1, rows: [
      { kind: "deletion", old: line, new: null, text: "old", ending: "lf" },
      { kind: "addition", old: null, new: line, text: "new", ending: "lf" },
    ] };
  }) });
  assert.ok(goodDetail(files[0], manyHunks(limits.hunks)));
  assert.equal(goodDetail(files[0], manyHunks(limits.hunks + 1)), false);
  const sparse = demo();
  delete sparse.files[0];
  assert.equal(valid(sparse), false);
  const extra = demo();
  extra.files.unknown = true;
  assert.equal(valid(extra), false);
});


test("manifest/detail correlation, missing fields, scope-independent request shape, and empty addition", () => {
  const file = files[1];
  assert.ok(goodDetail(file, { kind: "text", hunks: [] }));
  assert.equal(goodDetail(files[0], { kind: "text", hunks: [] }), false);
  assert.equal(validDetail({...detailReply(file), fileId: "f1"}, "demo-a", 1, file), false);
  assert.equal(validDetail({...detailReply(file), generation: 2}, "demo-a", 1, file), false);
  assert.equal(goodDetail(files[6], { kind: "symlink", old: "zz", new: "aa" }), false);
  assert.equal(goodDetail(files[7], { kind: "gitlink", old: "deadbeef", new: "aa" }), false);
  assert.ok(validRequest({v:3, id:1, op:"session:read", resource:null}));
  assert.equal(validRequest({v:3,id:1,op:"session:read"}), false);
  assert.equal(validRequest({v:2,id:1,op:"session:read",resource:null}), false);
  const manifest = {v:3,id:2,op:"diff:manifest",resource:"demo-a",generation:1,after:0};
  assert.ok(validRequest(manifest));
  assert.ok(validRequest({...manifest, after: 1999}));
  for (const after of [-1, 1.5, 2000, "0", undefined]) assert.equal(validRequest({...manifest, after}), false, `after ${after}`);
  for (const fileId of ["f65", "f2000"]) assert.ok(validRequest({v:3,id:2,op:"diff:detail",resource:"demo-a",generation:1,fileId}));
  assert.equal(validRequest({v:3,id:2,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f2001"}), false);
  assert.ok(validRequest({v:3,id:2,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f1"}));
  assert.equal(validRequest({v:3,id:2,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f01"}), false);
});


test("full validated RPC envelope at exact 256 KiB boundary", () => {
  const file = files[1];
  const request = {v:3,id:2,op:"diff:detail",resource:"demo-a",generation:1,fileId:file.id};
  const rows = Array.from({length:64}, (_,index) => ({kind:"addition",old:null,new:index+1,text:"a".repeat(3900),ending:"lf"}));
  const reply = {v:3,id:2,result:detailReply(file,{kind:"text",hunks:[{oldStart:0,oldCount:0,newStart:1,newCount:64,rows}]})};
  let remaining = limits.responseBytes - Buffer.byteLength(JSON.stringify(reply));
  for (const row of rows) {
    const append = Math.min(remaining, 4095 - row.text.length);
    row.text += "a".repeat(append); remaining -= append;
    if (!remaining) break;
  }
  assert.equal(remaining,0);
  assert.equal(Buffer.byteLength(JSON.stringify(reply)),limits.responseBytes);
  assert.ok(validReply(reply,request,file));
  rows[0].text += "a";
  assert.equal(validReply(reply,request,file),false);
});

const hex = text => Buffer.from(text).toString("hex");
const added = (number, path = `file-${String(number).padStart(5, "0")}`) =>
  ({ id: `f${number}`, change: "added", oldPath: null, oldMode: null, newPath: hex(path), newMode: "100644" });
const page = (after, count, total, extra = {}) => ({ id: "demo-a", text: "Synthetic comparison A", generation: 1, listed: true, total, after,
  files: Array.from({ length: count }, (_, index) => added(after + index + 1)), ...extra });
const unlisted = (total, extra = {}) => page(0, 0, total, { listed: false, ...extra });
function assemble(...pages) {
  const list = createListAssembly();
  return pages.map(value => validPage(value, "demo-a", 1, value.after) && list.add(value));
}

test("a single page is exact, bounded and echoes its position", () => {
  assert.ok(validPage(page(0, 2, 5), "demo-a", 1, 0));
  assert.ok(validPage(page(2, 3, 5), "demo-a", 1, 2));
  assert.ok(validPage(page(0, 0, 0), "demo-a", 1, 0));
  assert.ok(validPage(unlisted(2001), "demo-a", 1, 0));
  assert.ok(validPage(unlisted(32768), "demo-a", 1, 0));
  for (const [name, value, after = value.after] of [
    ["empty non-final page", page(0, 0, 5), 0],
    ["empty later page", page(2, 0, 5), 2],
    ["other position", page(2, 1, 5), 1],
    ["more files than the total", page(0, 3, 2)],
    ["IDs that do not follow the position", page(2, 1, 5, { files: [added(1)] })],
    ["listed above the file limit", page(0, 1, 2001)],
    ["total above the reader limit", unlisted(32769)],
    ["unlisted with files", unlisted(2001, { files: [added(1)] })],
    ["unlisted at a later position", unlisted(2001, { after: 1 })],
    ["unlisted and empty", unlisted(0)],
    ["listed is not a boolean", page(0, 1, 1, { listed: 1 })],
    ["fractional total", page(0, 1, 1.5)],
  ]) assert.equal(validPage(value, "demo-a", 1, after), false, name);
  // The IDs follow the requested position, but the echoed position does not.
  assert.equal(validPage(page(2, 1, 5, { files: [added(2)] }), "demo-a", 1, 1), false, "position echo");
  const missing = page(0, 1, 1);
  delete missing.total;
  assert.equal(validPage(missing, "demo-a", 1, 0), false);
});

test("pages assemble in order and only a complete list is exposed", () => {
  const list = createListAssembly();
  assert.equal(list.next(), undefined);
  assert.ok(list.add(page(0, 1000, 2000)));
  assert.equal(list.next(), 1000);
  assert.equal(list.comparison(), undefined);
  assert.deepEqual(list.progress(), { received: 1000, total: 2000 });
  assert.ok(list.add(page(1000, 1000, 2000)));
  assert.equal(list.next(), undefined);
  assert.equal(list.comparison().files.length, 2000);
  assert.equal(list.comparison().files[1999].id, "f2000");
  assert.equal(list.add(page(1000, 1000, 2000)), false);
  const empty = createListAssembly();
  assert.ok(empty.add(page(0, 0, 0)));
  assert.deepEqual(empty.comparison().files, []);
  const large = createListAssembly();
  assert.ok(large.add(unlisted(2001)));
  assert.equal(large.comparison().listed, false);
  assert.equal(large.comparison().total, 2001);
  assert.equal(large.next(), undefined);
});

test("inconsistent page sequences are rejected", () => {
  const first = () => page(0, 2, 4);
  const second = extra => page(2, 2, 4, extra);
  assert.deepEqual(assemble(first(), second()), [true, true]);
  for (const [name, value] of [
    ["gap", page(3, 1, 4)],
    ["overlap", page(1, 2, 4)],
    ["repeated page", first()],
    ["changed total", second({ total: 5 })],
    ["changed title", second({ text: "other" })],
    ["changed ID", second({ id: "demo-b" })],
    ["changed generation", second({ generation: 2 })],
    ["changed listing", unlisted(4)],
    ["duplicate new path", second({ files: [added(3, "file-00001"), added(4)] })],
  ]) assert.equal(assemble(first(), value)[1], false, name);
  assert.equal(assemble(second())[0], false, "a later page first");
  const removed = (number, path) => ({ id: `f${number}`, change: "deleted", oldPath: hex(path), oldMode: "100644", newPath: null, newMode: null });
  assert.equal(assemble(page(0, 1, 2, { files: [removed(1, "same")] }), page(1, 1, 2, { files: [removed(2, "same")] }))[1], false, "duplicate old path");
  assert.equal(assemble(page(0, 2, 2, { files: [removed(1, "same"), removed(2, "same")] }))[0], false, "duplicate within a page");
});

// The assembly refuses these itself, without relying on the single-page rules.
test("assembly keeps identity and listing constant and takes nothing after completion", () => {
  for (const [name, extra] of [["ID", { id: "demo-b" }], ["generation", { generation: 2 }], ["listing", { listed: false }]]) {
    const list = createListAssembly();
    assert.ok(list.add(page(0, 2, 4)));
    assert.equal(list.add(page(2, 2, 4, extra)), false, name);
  }
  for (const value of [unlisted(2001), page(0, 0, 0)]) {
    const list = createListAssembly();
    assert.ok(list.add(value));
    assert.equal(list.add(structuredClone(value)), false);
  }
});

test("path limits: 8,192 per field and 2 MiB across the assembled list", () => {
  const long = (number, length) => added(number, String(number).padStart(5, "0") + "x".repeat(length - 5));
  assert.ok(validPage(page(0, 1, 1, { files: [long(1, 4096)] }), "demo-a", 1, 0));
  assert.equal(validPage(page(0, 1, 1, { files: [long(1, 4097)] }), "demo-a", 1, 0), false);
  const modified = number => { const file = long(number, 4096); return { ...file, change: "modified", oldPath: file.newPath, oldMode: "100644" }; };
  const fill = (total, extra) => {
    const list = createListAssembly();
    for (let after = 0; after < 128; after += 8) {
      const value = page(after, 8, total, { files: Array.from({ length: 8 }, (_, index) => modified(after + index + 1)) });
      assert.ok(validPage(value, "demo-a", 1, after));
      assert.ok(list.add(value));
    }
    return extra ? list.add(extra) : list.comparison() !== undefined;
  };
  assert.ok(fill(128), "exactly 2 MiB");
  assert.equal(fill(129, page(128, 1, 129, { files: [added(129, "z")] })), false);
});
