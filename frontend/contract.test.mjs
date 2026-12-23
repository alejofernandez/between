// M2-04–M2-06, SR-17, SR-23, SR-31, SR-32; T-05, T-09, T-11, T-14.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ entryPoints: ["src/contract.ts"], bundle: true, write: false, platform: "node", format: "esm" });
const { validComparison, validSession, displayText, displayBytes, limits } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));
const files = JSON.parse(await readFile(new URL("../src/web/demo-files.json", import.meta.url), "utf8"));
const demo = () => ({ id: "demo-a", text: "Synthetic comparison A", generation: 1, files: structuredClone(files) });
const valid = result => validComparison(result, "demo-a");

test("all synthetic detail variants, empty comparison and byte representations", () => {
  assert.ok(valid(demo()));
  assert.ok(valid({ ...demo(), files: [] }));
  assert.equal(displayBytes("3c622e5c00ff"), "<b.\\\\\\x00\\xff");
  assert.equal(displayText("<em>literal</em>\t\u202e\\"), "<em>literal</em>\\t\\u{202e}\\\\");
  assert.ok(validSession({ comparison: "demo-a", scopes: ["session:read", "diff:read"] }));
  assert.equal(validSession({ comparison: "demo-a", scopes: ["diff:read", "diff:read"] }), false);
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
    value => { value.files[1].detail.kind = "html"; },
    value => { value.files[0].detail.extra = true; },
    value => { value.files[0].change = "added"; },
    value => { value.files[6].detail.new = "invalid target"; },
    value => { value.files[7].detail.new = "deadbeef"; },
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
    const value = demo();
    change(value.files[0].detail.hunks[0]);
    assert.equal(valid(value), false);
  }
  const gap = demo();
  gap.files[0].detail.hunks[1].newStart++;
  assert.equal(valid(gap), false);
});

test("file, row, field and serialized response limits reject excess", () => {
  const metadata = count => ({ ...demo(), files: Array.from({ length: count }, (_, index) => ({ id: `f${index + 1}`, change: "added", oldPath: null, oldMode: null, newPath: Buffer.from(`file-${index}`).toString("hex"), newMode: "100644", detail: { kind: "binary" } })) });
  assert.ok(valid(metadata(limits.files)));
  assert.equal(valid(metadata(limits.files + 1)), false);
  const manyRows = count => ({ ...demo(), files: [{ ...files[1], detail: { kind: "text", hunks: [{ oldStart: 0, oldCount: 0, newStart: 1, newCount: count, rows: Array.from({ length: count }, (_, index) => ({ kind: "addition", old: null, new: index + 1, text: "x", ending: "lf" })) }] } }] });
  assert.ok(valid(manyRows(limits.rows)));
  assert.equal(valid(manyRows(limits.rows + 1)), false);
  const large = demo();
  large.files[1].detail.hunks[0].rows[0].text = "a".repeat(limits.field);
  assert.ok(valid(large));
  large.files[1].detail.hunks[0].rows[0].text += "a";
  assert.equal(valid(large), false);
  const escaped = manyRows(128);
  for (const row of escaped.files[0].detail.hunks[0].rows) row.text = "\u0001".repeat(1024);
  assert.equal(valid(escaped), false, "JSON escaping exceeds serialized size despite bounded raw text");
});


test("aggregate hunk count is bounded and duplicate or sparse arrays fail", () => {
  const manyHunks = count => ({ ...demo(), files: [{ ...files[0], detail: { kind: "text", hunks: Array.from({ length: count }, (_, index) => {
    const line = index * 3 + 1;
    return { oldStart: line, oldCount: 1, newStart: line, newCount: 1, rows: [
      { kind: "deletion", old: line, new: null, text: "old", ending: "lf" },
      { kind: "addition", old: null, new: line, text: "new", ending: "lf" },
    ] };
  }) } }] });
  assert.ok(valid(manyHunks(limits.hunks)));
  assert.equal(valid(manyHunks(limits.hunks + 1)), false);
  const sparse = demo();
  delete sparse.files[0];
  assert.equal(valid(sparse), false);
  const extra = demo();
  extra.files.unknown = true;
  assert.equal(valid(extra), false);
});
