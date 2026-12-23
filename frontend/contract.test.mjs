// M2-04–M2-06, SR-17, SR-23, SR-31, SR-32; T-05, T-09, T-11, T-14.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ entryPoints: ["src/contract.ts"], bundle: true, write: false, platform: "node", format: "esm" });
const { validComparison, validSession, validDetail, validRequest, validReply, displayText, displayBytes, limits } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));
const files = JSON.parse(await readFile(new URL("./test-fixture.json", import.meta.url), "utf8"));
const demo = () => ({ id: "demo-a", text: "Synthetic comparison A", generation: 1, files: files.map(({ detail, ...file }) => structuredClone(file)) });
const valid = result => validComparison(result, "demo-a", 1);
const detailReply = (file, detail = file.detail) => ({ id: "demo-a", generation: 1, fileId: file.id, detail });
const goodDetail = (file, detail) => validDetail(detailReply(file, detail), "demo-a", 1, file);

test("all synthetic detail variants, empty comparison and byte representations", () => {
  assert.ok(valid(demo()));
  for (const file of files) assert.ok(goodDetail(file), file.id);
  assert.ok(valid({ ...demo(), files: [] }));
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
    value => { value.files.push(value.files[0]); },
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
  const metadata = count => ({ ...demo(), files: Array.from({ length: count }, (_, index) => ({ id: `f${index + 1}`, change: "added", oldPath: null, oldMode: null, newPath: Buffer.from(`file-${index}`).toString("hex"), newMode: "100644" })) });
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
  assert.ok(validRequest({v:2, id:1, op:"session:read", resource:null}));
  assert.equal(validRequest({v:2,id:1,op:"session:read"}), false);
  assert.ok(validRequest({v:2,id:2,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f1"}));
  assert.equal(validRequest({v:2,id:2,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f01"}), false);
});


test("full validated RPC envelope at exact 256 KiB boundary", () => {
  const file = files[1];
  const request = {v:2,id:2,op:"diff:detail",resource:"demo-a",generation:1,fileId:file.id};
  const rows = Array.from({length:64}, (_,index) => ({kind:"addition",old:null,new:index+1,text:"a".repeat(3900),ending:"lf"}));
  const reply = {v:2,id:2,result:detailReply(file,{kind:"text",hunks:[{oldStart:0,oldCount:0,newStart:1,newCount:64,rows}]})};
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
