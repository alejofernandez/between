// US-052: which files load for the place of the panel. SR-23.
import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ entryPoints: ["src/wanted.ts"], bundle: true, write: false, platform: "node", format: "esm" });
const { wantedFiles, samePath } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

const files = Array.from({ length: 12 }, (_, index) => ({ id: `f${index + 1}` }));
const all = () => true;
const wanted = (near, ...rest) => wantedFiles(files, near, ...rest).join(" ");
const near = { above: 2, first: 5, last: 6, below: 8 };

test("the chosen file comes first, then the visible ones, those below and those above", () => {
  assert.equal(wanted(near, all), "f6 f7 f8 f9 f5 f4 f3");
  assert.equal(wanted(near, all, "f7"), "f7 f6 f8 f9 f5 f4 f3");
  assert.equal(wanted(near, all, "f12"), "f12 f6 f7 f8 f9 f5 f4 f3", "also when it cannot be seen");
  assert.equal(wanted(near, id => !["f6", "f9", "f12"].includes(id), "f12"), "f7 f8 f5 f4 f3", "without loaded or collapsed ones");
  assert.equal(wanted({ above: 0, first: 0, last: 11, below: 11 }, all), files.map(file => file.id).join(" "));
});

test("who scrolls up gets the files from the last visible one, upwards", () => {
  const near = { above: 2, first: 5, last: 7, below: 9, up: true };
  assert.equal(wanted(near, all), "f8 f7 f6 f5 f4 f3 f9 f10");
  assert.equal(wanted(near, all, "f12"), "f12 f8 f7 f6 f5 f4 f3 f9 f10");
});

test("only the first 3 files load at the start, and then those around the visible part", () => {
  const start = { above: 0, first: 0, last: 2, below: 6 };
  const loaded = new Set();
  const missing = id => !loaded.has(id);
  for (const expected of ["f1 f2 f3", "f2 f3", "f3"]) {
    assert.equal(wanted(start, missing, undefined, true), expected);
    loaded.add(expected.split(" ")[0]);
  }
  assert.equal(wanted(start, missing, undefined, true), "f4 f5 f6 f7");
  assert.equal(wantedFiles(files.slice(0, 1), { above: 0, first: 0, last: 0, below: 0 }, all, undefined, true).join(), "f1");
  assert.deepEqual(wantedFiles([], { above: 0, first: 0, last: -1, below: -1 }, all, undefined, true), []);
});

// US-033. Each path is "old>new".
const listFiles = paths => paths.map((path, index) => {
  const [oldPath, newPath] = path.split(">").map(name => name || null);
  return { id: `f${index + 1}`, oldPath, newPath };
});

test("a file is found again in another list by its new path, and then by its old one", () => {
  for (const [name, before, after, expected] of [
    ["moved", ">b", [">0", ">a", ">b"], "f3"],
    ["new path first", "a>b", ["a>a", "b>b"], "f2"],
    ["then the old path", "a>b", ["0>0", "a>a"], "f2"],
    ["renamed since", "a>a", ["0>0", "a>b"], "f2"],
    ["deleted since", "a>a", ["0>0", "a>"], "f2"],
    ["restored since", "a>", ["0>0", "a>a"], "f2"],
    ["not listed any more", ">b", [">c", ">d"], undefined],
  ]) assert.equal(samePath(listFiles(after), listFiles([before])[0])?.id, expected, name);
  assert.equal(samePath(listFiles([">a"])), undefined);
});
