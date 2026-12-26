// US-043: what is notable about a file, and what a change without a diff says. SR-23, T-09.
import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ stdin: { contents: 'export * from "./src/facts.ts";', resolveDir: "." }, bundle: true, write: false, platform: "node", format: "esm" });
const { facts, metadataNote } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

const hex = text => Buffer.from(text).toString("hex");
const file = (change, [oldPath, oldMode], [newPath, newMode]) => ({ id: "0", change, oldPath: oldPath && hex(oldPath), newPath: newPath && hex(newPath), oldMode, newMode, closed: null });
const none = [null, null];
const regular = "100644", executable = "100755", link = "120000", submodule = "160000";
const labels = entries => entries.map(({ label, path }) => path === undefined ? label : `${label} ${path}`);

test("nothing notable gives no facts", () => {
  for (const change of [
    file("modified", ["a", regular], ["a", regular]),
    file("modified", ["a", executable], ["a", executable]),
    file("modified", ["a", link], ["a", link]),
    file("modified", ["a", submodule], ["a", submodule]),
    file("added", none, ["a", regular]),
    file("deleted", ["a", regular], none),
  ]) assert.deepEqual(facts(change), [], `${change.change} ${change.oldMode} ${change.newMode}`);
});

test("a changed path states only the old one", () => {
  assert.deepEqual(labels(facts(file("renamed", ["a/old", regular], ["b/new", regular]))), ["Renamed from a/old"]);
  assert.deepEqual(labels(facts(file("renamed", ["x", link], ["y", link]))), ["Renamed from x"]);
});

test("a changed mode states both modes, also for a changed type", () => {
  const text = "Mode changed from Regular file (100644) to Executable file (100755)";
  assert.deepEqual(labels(facts(file("mode-changed", ["a", regular], ["a", executable]))), [text]);
  assert.deepEqual(labels(facts(file("modified", ["a", regular], ["a", executable]))), [text]);
  assert.deepEqual(labels(facts(file("type-changed", ["a", regular], ["a", link]))),
    ["Mode changed from Regular file (100644) to Symbolic link (120000)"]);
});

test("a renamed file with a new mode states both", () => {
  assert.deepEqual(labels(facts(file("renamed", ["old", regular], ["new", executable]))),
    ["Renamed from old", "Mode changed from Regular file (100644) to Executable file (100755)"]);
});

test("an added or deleted file that is not regular states its mode", () => {
  for (const [mode, name] of [[executable, "Executable file"], [link, "Symbolic link"], [submodule, "Submodule"]]) {
    assert.deepEqual(labels(facts(file("added", none, ["a", mode]))), [`Mode ${name} (${mode})`]);
    assert.deepEqual(labels(facts(file("deleted", ["a", mode], none))), [`Mode ${name} (${mode})`]);
  }
});

// The old path is data, shown by its bytes and never cut.
test("a hostile and a very long old path are complete text", () => {
  const long = "d/".repeat(2000) + "<b>x</b>\u202e\\y";
  const [fact] = facts(file("renamed", [long, regular], ["new", regular]));
  assert.equal(fact.path, "d/".repeat(2000) + "<b>x</b>\\xe2\\x80\\xae\\\\y");
});

test("a change without a diff says what is true of it", () => {
  assert.equal(metadataNote("renamed"), "The content is the same, so there is no text diff.");
  assert.equal(metadataNote("mode-changed"), "The content is the same. Only the mode changed.");
  assert.equal(metadataNote("type-changed"), "The type of this file changed, so there is no text diff.");
  for (const change of ["added", "deleted", "modified"]) assert.equal(metadataNote(change), "No text diff is available for this change.");
});
