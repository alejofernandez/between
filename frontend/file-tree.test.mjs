// US-044: the tree of changed files. SR-23, SR-35; T-14.
import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ stdin: { contents: 'export * from "./src/file-tree.ts";', resolveDir: "." }, bundle: true, write: false, platform: "node", format: "esm" });
const { namedFiles, matching, buildTree, treeRows, maxDepth } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

const hex = text => Buffer.from(text, "latin1").toString("hex");
let id = 0;
function file(path, change = "modified", old = path) {
  const added = change === "added", deleted = change === "deleted";
  return { id: `f${++id}`, change, oldPath: added ? null : hex(old), newPath: deleted ? null : hex(path), oldMode: added ? null : "100644", newMode: deleted ? null : "100644", closed: null };
}
const files = (...paths) => paths.map(path => typeof path === "string" ? file(path) : path);
const none = new Set();
function rowsOf(list, { closed = none, filter = "", selected = null } = {}) {
  return treeRows(buildTree(matching(namedFiles(list), filter)), closed, selected, filter !== "");
}
// One line for each row: its depth, the name, and `/` after a folder.
const drawn = rows => rows.map(row => `${"  ".repeat(row.depth)}${row.name}${row.kind === "folder" ? row.open ? "/" : "/ closed" : ""}${row.marked ? " marked" : ""}`);
const tree = (...paths) => drawn(rowsOf(files(...paths)));
const key = folder => hex(folder + "/");

test("files at the top have no folder", () => {
  assert.deepEqual(tree("Cargo.toml", "README.md"), ["Cargo.toml", "README.md"]);
  assert.deepEqual(tree(), []);
});

test("a folder with only one folder is joined with it", () => {
  assert.deepEqual(tree("src/session/a.rs", "src/session/b.rs"), ["src/session/", "  a.rs", "  b.rs"]);
  assert.deepEqual(tree("a/b/c/d.txt"), ["a/b/c/", "  d.txt"]);
});

test("a folder with a file or two folders is not joined", () => {
  assert.deepEqual(tree("src/main.rs", "src/session/a.rs"), ["src/", "  main.rs", "  session/", "    a.rs"]);
  assert.deepEqual(tree("src/session/a.rs", "src/main.rs"), ["src/", "  session/", "    a.rs", "  main.rs"]);
  assert.deepEqual(tree("src/a/x", "src/b/y"), ["src/", "  a/", "    x", "  b/", "    y"]);
  // The upper row is split again when a later file needs it.
  assert.deepEqual(tree("a/b/c/x", "a/b/y", "a/z"), ["a/", "  b/", "    c/", "      x", "    y", "  z"]);
});

test("a folder is where its first file is, and nothing is listed twice", () => {
  assert.deepEqual(tree("b/1", "a", "c/1", "b/2"), ["b/", "  1", "  2", "a", "c/", "  1"]);
  assert.deepEqual(tree("a", "a-b", "a/b"), ["a", "a-b", "a/", "  b"]);
  assert.deepEqual(tree("a-b/x", "a/x", "ab/x"), ["a-b/", "  x", "a/", "  x", "ab/", "  x"]);
});

test("renamed files are at their new path, deleted files at their old one", () => {
  assert.deepEqual(tree(file("new/name.txt", "renamed", "old/name.txt"), file("gone/it.txt", "deleted")),
    ["new/", "  name.txt", "gone/", "  it.txt"]);
});

test("a file replaced by a folder of the same name stays a file beside the folder", () => {
  const rows = rowsOf(files(file("tools", "deleted"), file("tools/run.sh", "added")));
  assert.deepEqual(drawn(rows), ["tools", "tools/", "  run.sh"]);
  assert.deepEqual(rows.map(row => row.kind), ["file", "folder", "file"]);
});

test("equal names in different folders are different folders", () => {
  const rows = rowsOf(files("a/lib/x", "a/y", "b/lib/x", "b/y"));
  const libs = rows.filter(row => row.name === "lib");
  assert.deepEqual(libs.map(row => row.key), [key("a/lib"), key("b/lib")]);
  assert.deepEqual(drawn(rowsOf(files("a/lib/x", "a/y", "b/lib/x", "b/y"), { closed: new Set([key("a/lib")]) })),
    ["a/", "  lib/ closed", "  y", "b/", "  lib/", "    x", "  y"]);
});

test("names are shown as text, with the bytes written out", () => {
  assert.deepEqual(tree("<img src=x>\u00e2\u0080\u00ae/a\\b.txt"), ["<img src=x>\\u{202e}/", "  a\\\\b.txt"]);
  // A backslash does not separate folders, and neither does a shown `\x2f`.
  assert.deepEqual(tree("a\\x2fb"), ["a\\\\x2fb"]);
});

test("a path is split at the byte 2f, never at an odd position", () => {
  // 0x12 0xf0 contains "2f" at an odd position.
  const path = "12f0";
  const list = [{ id: "f1", change: "added", oldPath: null, newPath: path, oldMode: null, newMode: "100644", closed: null }];
  assert.deepEqual(drawn(rowsOf(list)), ["\\u{12}\\xf0"]);
  const two = [{ ...list[0], newPath: "12f0" + "2f" + "61" }, { ...list[0], id: "f2", newPath: "12f0" + "2f" + "62" }];
  assert.deepEqual(drawn(rowsOf(two)), ["\\u{12}\\xf0/", "  a", "  b"]);
  assert.equal(rowsOf(two)[0].key, "12f02f");
});

test("a folder is recognized by its bytes, not by its shown text", () => {
  // Byte 0xff and the four characters \xff are shown differently, but each only through its bytes.
  const rows = rowsOf(files("\u00ff/a", "\\xff/a"));
  assert.deepEqual(rows.filter(row => row.kind === "folder").map(row => row.key), ["ff2f", hex("\\xff/")]);
});

test("empty parts of a path do not fail", () => {
  assert.equal(rowsOf(files("/a", "b//c", "d/")).filter(row => row.kind === "file").length, 3);
});

test("depth is at most 8 levels", () => {
  assert.equal(maxDepth, 8);
  const paths = Array.from({ length: 12 }, (_, level) => "d/".repeat(level + 1) + "f");
  const rows = rowsOf(files(...paths));
  assert.equal(rows.length, 24);
  assert.deepEqual(rows.filter(row => row.kind === "folder").map(row => row.depth), [0, 1, 2, 3, 4, 5, 6, 7, 8, 8, 8, 8]);
  assert.equal(Math.max(...rows.map(row => row.depth)), 8);
});

test("a closed folder hides what is in it", () => {
  const list = files("src/a/x", "src/a/y", "src/b", "z");
  assert.deepEqual(drawn(rowsOf(list, { closed: new Set([key("src/a")]) })), ["src/", "  a/ closed", "  b", "z"]);
  assert.deepEqual(drawn(rowsOf(list, { closed: new Set([key("src"), key("src/a")]) })), ["src/ closed", "z"]);
});

test("only a closed folder with the selected file is marked", () => {
  const list = files("a/x", "a-b/x", "a/deep/y", "a/deep/z");
  const marked = (selected, ...closed) => drawn(rowsOf(list, { closed: new Set(closed.map(key)), selected: hex(selected) })).filter(row => row.includes("marked"));
  assert.deepEqual(marked("a/deep/y"), []);
  assert.deepEqual(marked("a/deep/y", "a/deep"), ["  deep/ closed marked"]);
  assert.deepEqual(marked("a/deep/y", "a"), ["a/ closed marked"]);
  // `a-b` begins like `a`, and is not in it.
  assert.deepEqual(marked("a-b/x", "a", "a-b"), ["a-b/ closed marked"]);
});

test("the path of a folder is compared from the start of the selected path", () => {
  const rows = drawn(rowsOf(files("src/a", "lib/src/x.ts"), { closed: new Set([key("src")]), selected: hex("lib/src/x.ts") }));
  assert.deepEqual(rows, ["src/ closed", "lib/src/", "  x.ts"]);
  // The digits of `a/`, 612f, are also inside 16 12 f0, at an odd position.
  const inside = drawn(rowsOf(files("a/y", "\x16\x12\xf0"), { closed: new Set([key("a")]), selected: "1612f0" }));
  assert.deepEqual(inside, ["a/ closed", "\\u{16}\\u{12}\\xf0"]);
});

test("the closed state is that of a path, when rows split and join", () => {
  const closed = new Set([key("a/b")]);
  assert.deepEqual(drawn(rowsOf(files("a/b/x", "a/b/y"), { closed })), ["a/b/ closed"]);
  // A file beside `b` splits the row. The lower row stays closed.
  assert.deepEqual(drawn(rowsOf(files("a/b/x", "a/b/y", "a/new"), { closed })), ["a/", "  b/ closed", "  new"]);
  // A folder that was closed and is now only a part of a longer row is open.
  assert.deepEqual(drawn(rowsOf(files("a/b/x"), { closed: new Set([key("a")]) })), ["a/b/", "  x"]);
});

test("the filter keeps the files whose shown path contains the text", () => {
  const list = files("src/Session/a.rs", "src/b.rs", "docs/c.md", "bad\u00ff.txt", file("new/n", "renamed", "session/o"));
  const found = filter => matching(namedFiles(list), filter).map(entry => entry.path);
  assert.deepEqual(found(""), ["src/Session/a.rs", "src/b.rs", "docs/c.md", "bad\\xff.txt", "new/n"]);
  assert.deepEqual(found("SESSION"), ["src/Session/a.rs"]);
  assert.deepEqual(found("c/b"), ["src/b.rs"]);
  assert.deepEqual(found("\\xFF"), ["bad\\xff.txt"]);
  assert.deepEqual(found("<img src=x onerror=alert(1)>"), []);
  assert.deepEqual(found(".*"), []);
});

test("every folder with a result is open during a filter, and as before after it", () => {
  const list = files("src/a/x.rs", "src/a/y.rs", "src/z.md");
  const closed = new Set([key("src/a")]);
  assert.deepEqual(drawn(rowsOf(list, { closed, filter: "x.rs" })), ["src/a/", "  x.rs"]);
  assert.deepEqual(drawn(rowsOf(list, { closed, filter: "src", selected: hex("src/a/x.rs") })), ["src/", "  a/", "    x.rs", "    y.rs", "  z.md"]);
  assert.deepEqual(drawn(rowsOf(list, { closed })), ["src/", "  a/ closed", "  z.md"]);
});

// The limit cases. Each time is printed, with a loose bound against a slow algorithm.
function measured(name, list, check) {
  test(name, () => {
    const started = performance.now();
    const named = namedFiles(list);
    const built = buildTree(matching(named, ""));
    const rows = treeRows(built, none, list[list.length - 1].newPath);
    const all = performance.now() - started;
    const again = performance.now();
    const filtered = treeRows(buildTree(matching(named, "f")), none, null);
    console.log(`  MEASURE ${name}: ${rows.length} rows in ${all.toFixed(1)} ms, filtered again in ${(performance.now() - again).toFixed(1)} ms`);
    check(rows, filtered);
    assert.ok(all < 2000, `${all} ms`);
    // One flat list: no row holds another.
    assert.ok(rows.every(row => Object.values(row).every(value => !Array.isArray(value))));
  });
}
const added = path => ({ id: `f${++id}`, change: "added", oldPath: null, newPath: path, oldMode: null, newMode: "100644", closed: null });

measured("2,000 files", Array.from({ length: 2000 }, (_, n) => added(hex(`src/module-${n % 20}/part-${n % 7}/file-${n}.ts`))),
  rows => assert.equal(rows.filter(row => row.kind === "file").length, 2000));
// 8192 hexadecimal digits are the longest path.
measured("one path of the greatest length with one-letter folders", [added("612f".repeat(2047) + "6162")], rows => {
  assert.equal(rows.length, 2);
  assert.equal(rows[0].name, "a/".repeat(2046) + "a");
  assert.equal(rows[0].key.length, 2047 * 4);
});
// More path data than a list can have, to show that the module itself does not fail.
measured("2,000 files in a tree of 2,000 levels", Array.from({ length: 2000 }, (_, n) => added("612f".repeat(n + 1) + "66")), rows => {
  assert.equal(rows.length, 4000);
  assert.equal(Math.max(...rows.map(row => row.depth)), 8);
});
// The deepest tree within the 2 MiB of encoded path data.
measured("the deepest tree of a list", Array.from({ length: 1022 }, (_, n) => added("612f".repeat(n + 1) + "66")), rows => assert.equal(rows.length, 2044));
