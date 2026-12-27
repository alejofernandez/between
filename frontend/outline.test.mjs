// US-039: the functions that changed, checked, placed and shown.
// SR-23, SR-31; T-11, T-14.
import assert from "node:assert/strict";
import test from "node:test";
import { setFlagsFromString } from "node:v8";
import vm from "node:vm";
import { build } from "esbuild";

const built = await build({ stdin: { contents: 'export * from "./src/outline.ts"; export * from "./src/contract.ts"; export { findGaps, addLines } from "./src/context.ts"; export { createMarker } from "./src/marks.ts"; export { TextDiff } from "./src/text-diff.tsx"; export { h, render } from "preact";', resolveDir: "." }, bundle: true, write: false, platform: "node", format: "esm" });
const { createMarker, placeLabels, nameGaps, findGaps, addLines, labelKey, countWords, validDetail, createDetailAssembly, joinPage, limits, TextDiff, h, render } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

const file = { id: "f1", change: "modified", oldPath: "61", newPath: "61", oldMode: "100644", newMode: "100644", closed: null };
const span = (start, end) => ({ start, end });
const named = (change, name, old, next, deletions, additions, container = "") => ({ change, name, container, old: old && span(...old), new: next && span(...next), deletions, additions });

// Pages of a diff from lines that begin with ` `, `-` or `+`. A number skips
// that many unchanged lines. Each page ends after so many rows.
function pages(script, outline, ...sizes) {
  let old = 0, next = 0;
  const hunks = [[]];
  for (const entry of script) {
    if (typeof entry === "number") { old += entry; next += entry; hunks.push([]); continue; }
    const kind = { " ": "context", "-": "deletion", "+": "addition" }[entry[0]];
    hunks.at(-1).push({ kind, old: kind === "addition" ? null : ++old, new: kind === "deletion" ? null : ++next, text: entry.slice(1), ending: "lf", cut: null });
  }
  const total = hunks.flat().length;
  const result = [];
  let after = 0;
  let before = { old: 0, next: 0 };
  let rest = hunks.filter(rows => rows.length).map(rows => ({ rows, continues: false }));
  for (const size of [...sizes, total]) {
    const page = { kind: "text", total, after, outline: after === 0 ? outline : null, rest: 0, hunks: [] };
    let room = size;
    while (room > 0 && rest.length) {
      const { rows, continues } = rest[0];
      const part = rows.slice(0, room);
      const lines = side => part.map(row => row[side]).filter(line => line !== null);
      const [olds, news] = [lines("old"), lines("new")];
      // Without a line on one side, the start is the line before the hunk.
      const skipped = olds.length ? olds[0] - 1 - before.old : news[0] - 1 - before.next;
      page.hunks.push({ oldStart: olds[0] ?? before.old + skipped, oldCount: olds.length, newStart: news[0] ?? before.next + skipped, newCount: news.length, continues, rows: part });
      before = { old: olds.at(-1) ?? before.old + skipped, next: news.at(-1) ?? before.next + skipped };
      room -= part.length;
      after += part.length;
      rest = part.length < rows.length ? [{ rows: rows.slice(part.length), continues: true }, ...rest.slice(1)] : rest.slice(1);
    }
    if (page.hunks.length) result.push(page);
  }
  return result;
}

const reply = detail => ({ id: "demo-a", generation: 1, fileId: "f1", detail });
// The number of pages accepted, up to the first one that is refused.
function accepted(list, change = file) {
  const assembly = createDetailAssembly();
  const refused = list.findIndex(page => !validDetail(reply(page), "demo-a", 1, change, false, page.after) || !assembly.add(page));
  return refused < 0 ? list.length : refused;
}
const good = (list, change) => accepted(list, change) === list.length;

// Lines: old 1-12 and new 1-13, and two more functions 20 lines below.
const script = [
  " use", "-use a", "-fn gone {", "-  a", "-}",
  "+use b", "+fn fresh {", "+  b", "+}",
  " fn edit {", "-  one", "+  two", "+  three", " }",
  20, " fn far {", "-  x", " }",
];
const outline = () => ({
  functions: [
    named("removed", "gone", [3, 5], null, 3, 0),
    named("added", "fresh", null, [3, 5], 0, 3),
    named("changed", "edit", [6, 8], [6, 9], 1, 2, "impl A"),
    named("changed", "far", [29, 31], [30, 31], 1, 0),
  ],
  other: { deletions: 1, additions: 1 },
});

test("an outline is accepted with every division into pages", () => {
  const total = pages(script, null)[0].total;
  assert.ok(good(pages(script, null)));
  assert.ok(good(pages(script, outline())));
  for (let first = 1; first < total; first++) for (let second = 1; first + second <= total; second++) {
    const list = pages(script, outline(), first, second);
    assert.equal(accepted(list), list.length, `${first}, ${second}`);
  }
});

test("an outline with one wrong field, order, range or count is refused", () => {
  for (const [name, change] of [
    ["missing", page => { delete page.outline; }],
    ["not an object", page => { page.outline = []; }],
    ["extra field", page => { page.outline.extra = 1; }],
    ["no other counts", page => { delete page.outline.other; }],
    ["no function", page => { page.outline.functions = []; }],
    ["extra field in a function", page => { page.outline.functions[0].extra = 1; }],
    ["unknown change", page => { page.outline.functions[0].change = "moved"; }],
    ["no name", page => { page.outline.functions[0].name = ""; }],
    ["name is no text", page => { page.outline.functions[0].name = 1; }],
    ["half a character", page => { page.outline.functions[0].name = "\ud800"; }],
    ["long name", page => { page.outline.functions[0].name = "é".repeat(129); }],
    ["long container", page => { page.outline.functions[0].container = "a".repeat(257); }],
    ["removed with a new range", page => { page.outline.functions[0].new = span(3, 3); }],
    ["removed without a range", page => { page.outline.functions[0].old = null; }],
    ["added with an old range", page => { page.outline.functions[1].old = span(3, 3); }],
    ["changed with one range", page => { page.outline.functions[2].old = null; }],
    ["range from 0", page => { page.outline.functions[0].old.start = 0; }],
    ["range that ends before it starts", page => { page.outline.functions[0].old = span(5, 4); }],
    ["range above the limit", page => { page.outline.functions[3].new.end = limits.line + 1; }],
    ["range with a fraction", page => { page.outline.functions[3].new.end = 31.5; }],
    ["more changes than lines", page => { page.outline.functions[2].deletions = 4; }],
    ["negative count", page => { page.outline.other.deletions = -1; }],
    ["same function twice", page => { page.outline.functions[3].name = "edit"; page.outline.functions[3].container = "impl A"; }],
    ["overlapping new ranges", page => { page.outline.functions[2].new.start = 5; }],
    ["overlapping old ranges", page => { page.outline.functions[2].old.start = 5; }],
    ["added before removed", page => { const list = page.outline.functions; [list[0], list[1]] = [list[1], list[0]]; }],
    ["wrong order", page => { page.outline.functions.reverse(); }],
    ["not loaded before loaded", page => { const list = page.outline.functions; list.unshift(list.pop()); }],
    ["too few deletions in a function", page => { page.outline.functions[0].deletions = 2; page.outline.other.deletions = 2; }],
    ["too many deletions in a function", page => { page.outline.functions[2].deletions = 2; page.outline.other.deletions = 0; }],
    ["too few others", page => { page.outline.other.additions = 0; }],
    ["changes that no row can show", page => { page.outline.other.additions = 9; }],
    ["a range without its line", page => { page.outline.functions[2].new.start = 7; page.outline.functions[1].new.end = 6; }],
  ]) {
    // The last case is right for the rows: only the place of a line differs.
    const expected = name === "a range without its line";
    for (const sizes of [[], [14]]) {
      const list = pages(script, outline(), ...sizes);
      change(list[0]);
      assert.equal(accepted(list) > 0, expected, `${name}, ${sizes}`);
    }
  }
});

test("counts that the first page cannot decide are refused later", () => {
  const list = () => pages(script, outline(), 14);
  assert.equal(accepted(list()), 2);
  const other = list();
  other[0].outline.other.deletions = 2;
  assert.equal(accepted(other), 1);
  const moved = list();
  moved[0].outline.functions[3].deletions = 0;
  moved[0].outline.functions[3].additions = 1;
  assert.equal(accepted(moved), 1);
});

test("only the first page of a modified file has an outline", () => {
  const list = pages(script, outline(), 14);
  list[1].outline = outline();
  assert.equal(accepted(list), 1);
  const functions = [named("added", "a", null, [1, 1], 0, 1)];
  const added = pages(["+fn a"], { functions, other: { deletions: 0, additions: 0 } });
  assert.equal(accepted(added, { ...file, change: "added", oldPath: null, oldMode: null }), 0);
  assert.equal(accepted(pages(["+fn a"], null), { ...file, change: "added", oldPath: null, oldMode: null }), 1);
});

test("an outline has at most 200 functions and 64 KiB", () => {
  const many = (count, name = n => `f${n}`, container = "") => {
    const lines = Array.from({ length: count }, (_, n) => `+fn ${n}`);
    const functions = lines.map((_, n) => named("added", name(n), null, [n + 1, n + 1], 0, 1, container));
    return pages([...lines, " end"], { functions, other: { deletions: 0, additions: 0 } });
  };
  assert.ok(good(many(200)));
  assert.equal(good(many(201)), false);
  // The same names with `extra` more bytes, spread over all of them.
  const long = extra => many(200, n => "x".repeat(100 + Math.floor((extra + n) / 200)) + (1000 + n), "c".repeat(110));
  const room = limits.outlineBytes - Buffer.byteLength(JSON.stringify(long(0)[0].outline));
  assert.ok(room > 0 && room < 200 * 150);
  assert.ok(good(long(room)));
  assert.equal(good(long(room + 1)), false);
});

const loaded = (...sizes) => pages(script, outline(), ...sizes);
const join = (list, count = list.length) => list.slice(0, count).reduce((detail, page) => joinPage(detail, page), undefined);
const labelled = detail => { const marker = createMarker(); marker(detail); return placeLabels(detail, marker.pairs); };
const placed = detail => [...labelled(detail)].map(([row, indexes]) => `${indexes.join()} before ${row.text.trim()}`);

test("labels stand before the first row, or before a block with both kinds", () => {
  assert.deepEqual(placed(join(loaded())), ["0,1 before use a", "2 before fn edit {", "3 before fn far {"]);
  assert.deepEqual(placed(join(pages(script, null))), []);
  // While only deletions of the block are loaded, the label is at its row.
  assert.deepEqual(placed(join(loaded(2), 1)), []);
  assert.deepEqual(placed(join(loaded(5), 1)), ["0 before fn gone {"]);
  assert.deepEqual(placed(join(loaded(6), 1)), ["0 before use a"]);
  // A hunk can begin in the middle of a function, and a block of one kind can
  // have more than one.
  const functions = [named("changed", "a", [1, 21], [1, 22], 0, 1), named("added", "b", null, [23, 23], 0, 1), named("added", "c", null, [25, 25], 0, 1)];
  const list = pages([14, " x", "+y", " z", 4, " }", "+fn b", "+", "+fn c"], { functions, other: { deletions: 0, additions: 1 } });
  assert.ok(good(list));
  assert.deepEqual(placed(join(list)), ["0 before x", "1 before fn b", "2 before fn c"]);
  // The outline of the first page stays.
  assert.equal(join(loaded(3, 3)).outline.functions.length, 4);
});

test("a label key changes only with the labels of its rows", () => {
  const detail = join(loaded());
  const rows = detail.hunks[0].pieces[0];
  const labels = labelled(detail);
  assert.equal(labelKey(rows.slice(2, 5), labels), "");
  assert.notEqual(labelKey(rows, labels), "");
  assert.equal(labelKey(rows, new Map()), "");
});

test("counts are words", () => {
  const words = (deletions, additions) => countWords({ deletions, additions }, String);
  assert.deepEqual([words(1, 0), words(2, 0), words(0, 1), words(0, 4), words(2, 3), words(1, 1)],
    ["1 line removed", "2 lines removed", "1 line added", "4 lines added", "3 lines added, 2 removed", "1 line added, 1 removed"]);
});

// The rendered text in the order of the page, with a minimal DOM.
class Node {
  constructor(type, name, data) { this.nodeType = type; this.localName = name; this.data = data; this.childNodes = []; this.parentNode = null; this.attributes = []; this.namespaceURI = "http://www.w3.org/1999/xhtml"; }
  get firstChild() { return this.childNodes[0] ?? null; }
  get nextSibling() { return this.parentNode?.childNodes[this.parentNode.childNodes.indexOf(this) + 1] ?? null; }
  get textContent() { return this.nodeType === 3 ? this.data : this.childNodes.map(child => child.textContent).join(""); }
  insertBefore(child, before) {
    child.parentNode?.removeChild(child);
    this.childNodes.splice(before ? this.childNodes.indexOf(before) : this.childNodes.length, 0, child);
    child.parentNode = this;
    return child;
  }
  appendChild(child) { return this.insertBefore(child, null); }
  removeChild(child) { this.childNodes.splice(this.childNodes.indexOf(child), 1); child.parentNode = null; return child; }
  setAttribute(name, value) { this.removeAttribute(name); this.attributes.push({ name, value: String(value) }); }
  removeAttribute(name) { this.attributes = this.attributes.filter(attribute => attribute.name !== name); }
  remove() { this.parentNode?.removeChild(this); }
  addEventListener() {}
  removeEventListener() {}
  get classes() { return String(this.class ?? this.className ?? this.attributes.find(({ name }) => name === "class")?.value ?? "").split(" "); }
  all(...names) { return this.childNodes.flatMap(child => child.nodeType === 3 ? [] : [...(names.some(name => child.classes.includes(name)) ? [child] : []), ...child.all(...names)]); }
}
globalThis.document = {
  createElement: name => new Node(1, name),
  createElementNS: (_, name) => new Node(1, name),
  createTextNode: data => new Node(3, "#text", data),
  addEventListener() {},
  removeEventListener() {},
};
const show = (detail, split, root = new Node(1, "main")) => { render(h(TextDiff, { detail, loading: false, more() {}, split, whole: false, choose() {} }), root); return root; };
// A row of hidden lines counts here only with a name, which is in the place of a
// row of labels. A name without a label is the name of a function above.
const order = root => root.all("function-row", "gap-row", "diff-row", "split-row").flatMap(node => {
  if (node.classes.includes("function-row")) return [`# ${node.textContent}`];
  if (node.classes.includes("gap-row")) return node.all("gap-name").map(name => `# ${name.textContent}`);
  return [node.all("line-text").map(cell => cell.textContent.trim()).join("|")];
});

test("the list has a button for each loaded function", () => {
  const list = loaded(14);
  const root = show(join(list, 1), true);
  const entries = () => root.all("function-entry").map(node => `${node.localName}: ${node.textContent}`);
  assert.deepEqual(entries(), [
    "button: Removed gone() 3 lines removed was line 3",
    "button: Added fresh() 3 lines added line 3",
    "button: Modified edit() impl A 2 lines added, 1 removed line 6",
    "div: Modified far() 1 line removed, further down, not loaded yet line 30",
    "div: Other Outside these functions 1 line added, 1 removed",
  ]);
  show(join(list), true, root);
  assert.equal(entries()[3], "button: Modified far() 1 line removed line 30");
  const all = outline();
  all.other = { deletions: 0, additions: 0 };
  assert.equal(show({ ...join(list), outline: all }, true).all("function-entry").length, 4);
});

test("labels are rows of both views, and the other rows stay the same", () => {
  const plain = join(pages(script, null));
  for (const split of [false, true]) {
    const root = show(join(loaded()), split);
    const lines = order(root);
    const code = lines.filter(line => !line.startsWith("#"));
    assert.deepEqual(code, order(show(plain, split)));
    assert.equal(lines.indexOf("# Removed gone()"), 1);
    assert.equal(lines.indexOf("# Added fresh()"), 2);
    assert.equal(lines[lines.indexOf("# Modified edit() impl A") + 1], split ? "fn edit {|fn edit {" : "fn edit {");
    assert.equal(lines[lines.indexOf("# Modified far()") + 1], split ? "fn far {|fn far {" : "fn far {");
    assert.equal(show(plain, split).all("function-list", "function-row").length, 0);
  }
});

test("a function label stands inside a block of added code", () => {
  const block = ["+fn b", "+x", "+}", "+"];
  const at = (start, lines) => pages([" a", ...lines, " z"], { functions: [named("added", "b", null, [start, start + 2], 0, 3)], other: { deletions: 0, additions: lines.length - 3 } });
  const first = at(2, block);
  const later = at(3, ["+use", ...block]);
  assert.ok(good(first) && good(later));
  assert.deepEqual(order(show(join(first), true)), ["a|a", "# Added b()", "|fn b", "|x", "|}", "|", "z|z"]);
  assert.deepEqual(order(show(join(later), true)), ["a|a", "|use", "# Added b()", "|fn b", "|x", "|}", "|", "z|z"]);
});

test("names are shown as text, without raw control characters", () => {
  const value = outline();
  value.functions[2].name = "e\u202ed\u200dit";
  value.functions[2].container = "impl <img src=x> \u2066 \\ A";
  const list = pages(script, value);
  assert.ok(good(list));
  for (const split of [false, true]) {
    const root = show(join(list), split);
    const shown = "e\\u{202e}d\\u{200d}it() impl <img src=x> \\u{2066} \\\\ A";
    assert.deepEqual(root.all("function-name").map(node => node.textContent).filter(text => text.startsWith("e")), [shown, shown]);
    assert.equal(/[\p{Cc}\p{Cf}]/u.test(root.textContent), false);
  }
});

// US-047: in a divided block, each part has its labels.
const divided = [
  ["an added function above a changed one",
    [" top", "-fn view(a) {", "+fn details() {", "+  a", "+}", "+fn view(a, b) {", " body"],
    [named("added", "details", null, [2, 4], 0, 3), named("changed", "view", [2, 3], [5, 6], 1, 1)],
    ["top", "# Added details()", "fn details() {", "a", "}", "# Modified view()", "fn view(a) {", "fn view(a, b) {", "body"],
    ["top|top", "# Added details()", "|fn details() {", "|a", "|}", "# Modified view()", "fn view(a) {|fn view(a, b) {", "body|body"]],
  ["a removed function above a changed one",
    [" top", "-fn gone() {", "-  a", "-}", "-fn view(a) {", "+fn view(a, b) {", " body"],
    [named("removed", "gone", [2, 4], null, 3, 0), named("changed", "view", [5, 6], [2, 3], 1, 1)],
    ["top", "# Removed gone()", "fn gone() {", "a", "}", "# Modified view()", "fn view(a) {", "fn view(a, b) {", "body"],
    ["top|top", "# Removed gone()", "fn gone() {|", "a|", "}|", "# Modified view()", "fn view(a) {|fn view(a, b) {", "body|body"]],
  ["two added functions around a changed one",
    [" top", "-fn view(a) {", "+fn one() {", "+  x", "+}", "+fn view(a, b) {", "+fn two() {", "+  y", "+}", " body"],
    [named("added", "one", null, [2, 4], 0, 3), named("changed", "view", [2, 3], [5, 5], 1, 1), named("added", "two", null, [6, 8], 0, 3)],
    ["top", "# Added one()", "fn one() {", "x", "}", "# Modified view()", "fn view(a) {", "fn view(a, b) {", "# Added two()", "fn two() {", "y", "}", "body"],
    ["top|top", "# Added one()", "|fn one() {", "|x", "|}", "# Modified view()", "fn view(a) {|fn view(a, b) {", "# Added two()", "|fn two() {", "|y", "|}", "body|body"]],
  ["a rewritten function stays one part",
    [" top", "-fn calc(a) {", "-  let x = a;", "-  x", "+fn calc(b) {", "+  other();", "+  more();", "+  again();", " }"],
    [named("changed", "calc", [2, 5], [2, 6], 3, 4)],
    ["top", "# Modified calc()", "fn calc(a) {", "let x = a;", "x", "fn calc(b) {", "other();", "more();", "again();", "}"],
    ["top|top", "# Modified calc()", "fn calc(a) {|fn calc(b) {", "let x = a;|other();", "x|more();", "|again();", "}|}"]],
  ["comments added above a changed function start it",
    [" top", "-fn view(a) {", "+// about", "+// the", "+// view", "+fn view(a, b) {", " body"],
    [named("changed", "view", [2, 3], [2, 6], 1, 4)],
    ["top", "# Modified view()", "// about", "// the", "// view", "fn view(a) {", "fn view(a, b) {", "body"],
    ["top|top", "# Modified view()", "|// about", "|// the", "|// view", "fn view(a) {|fn view(a, b) {", "body|body"]],
  ["a part with both kinds that begins with added lines",
    [" top", "-fn view(a) {", "+// about", "+fn view(a, b) {", "+fn more() {", "+  x", "+}", " body"],
    [named("changed", "view", [2, 3], [2, 3], 1, 2), named("added", "more", null, [4, 6], 0, 3)],
    ["top", "# Modified view()", "fn view(a) {", "// about", "fn view(a, b) {", "# Added more()", "fn more() {", "x", "}", "body"],
    ["top|top", "# Modified view()", "|// about", "fn view(a) {|fn view(a, b) {", "# Added more()", "|fn more() {", "|x", "|}", "body|body"]],
];

// US-049: one line each, and no line of the changed function stayed.
const short = [" top", "-const placed = d => place(d);", "+const labelled = d => place(d, pairs);", "+const placed = d => labelled(d);", " body"];
const shortFunctions = [named("added", "labelled", null, [2, 2], 0, 1), named("changed", "placed", [2, 2], [3, 3], 1, 1)];
divided.push(
  ["a short added function above a short changed one", short, shortFunctions,
    ["top", "# Added labelled()", "const labelled = d => place(d, pairs);", "# Modified placed()", "const placed = d => place(d);", "const placed = d => labelled(d);", "body"],
    ["top|top", "# Added labelled()", "|const labelled = d => place(d, pairs);", "# Modified placed()", "const placed = d => place(d);|const placed = d => labelled(d);", "body|body"]],
  ["a short removed function above a short changed one",
    [" top", "-const old = d => place(d, pairs);", "-const placed = d => old(d);", "+const placed = d => place(d);", " body"],
    [named("removed", "old", [2, 2], null, 1, 0), named("changed", "placed", [3, 3], [2, 2], 1, 1)],
    ["top", "# Removed old()", "const old = d => place(d, pairs);", "# Modified placed()", "const placed = d => old(d);", "const placed = d => place(d);", "body"],
    ["top|top", "# Removed old()", "const old = d => place(d, pairs);|", "# Modified placed()", "const placed = d => old(d);|const placed = d => place(d);", "body|body"]]);

test("an outline with a rewritten function is accepted with every division into pages", () => {
  const outline = { functions: shortFunctions, other: { deletions: 0, additions: 0 } };
  for (let at = 1; at < short.length; at++) assert.ok(good(pages(short, outline, at)), `${at}`);
  assert.ok(good(pages(short, outline)));
});

test("each part of a divided block has its labels, in both views", () => {
  for (const [name, lines, functions, unified, sides] of divided) {
    const detail = join(pages(lines, { functions, other: { deletions: 0, additions: 0 } }));
    for (const [split, expected] of [[false, unified], [true, sides]]) assert.deepEqual(order(show(detail, split)), expected, `${name}, ${split ? "side by side" : "unified"}`);
  }
});

test("the labels of a divided block do not depend on the pages", () => {
  for (const [name, lines, functions, unified, sides] of [divided[2], divided.at(-2)]) boundaries(name, lines, functions, unified, sides);
});

function boundaries(name, lines, functions, unified, sides) {
  const outline = { functions, other: { deletions: 0, additions: 0 } };
  for (let at = 1; at < lines.length; at++) {
    const list = pages(lines, outline, at);
    // A diff only grows, so each view starts with a new one.
    for (const [split, expected] of [[false, unified], [true, sides]]) {
      const root = new Node(1, "main");
      for (const count of [1, 2]) show(join(list, count), split, root);
      assert.deepEqual(order(root), expected, `${name}, page boundary at ${at}, ${split ? "side by side" : "unified"}`);
    }
  }
}

// US-048: the row of hidden lines names the function of the line below it.
const at = (old, next) => ({ kind: old === null ? "addition" : next === null ? "deletion" : "context", old, new: next, text: "x", ending: "lf", cut: null });
const work = named("changed", "work", [10, 20], [30, 40], 1, 1);
const rest = named("changed", "rest", [21, 29], [41, 49], 1, 1);
// One gap with `hidden` lines before one hunk that begins with `first`.
function gapName(first, { labelled = [], hidden = 5, below = [], functions = [work, rest] } = {}) {
  const shown = below[0]?.[0] ?? first;
  const labels = new Map(labelled.length && shown ? [[shown, labelled]] : []);
  const before = JSON.stringify([...labels]);
  const hunks = first ? [{ pieces: [[first]] }] : [];
  const result = nameGaps({ hunks, outline: functions && { functions, other: { deletions: 0, additions: 0 } } }, [{ hidden, below }], labels);
  assert.equal(JSON.stringify([...labels]), before, "the labels given are not changed");
  return { name: result.names[0], left: result.rows.get(shown) ?? [] };
}

test("a row of hidden lines takes the label that would stand below it", () => {
  assert.deepEqual(gapName(at(10, 30), { labelled: [0] }), { name: { index: 0, label: true }, left: [] }, "a function that begins at the next line");
  assert.deepEqual(gapName(at(15, 35), { labelled: [0] }), { name: { index: 0, label: true }, left: [] });
  assert.deepEqual(gapName(at(15, 35), { labelled: [1, 0] }), { name: { index: 0, label: true }, left: [1] }, "another label stays");
  assert.deepEqual(gapName(at(25, 45), { labelled: [1] }), { name: { index: 1, label: true }, left: [] });
  // Labeled further up: the name without a label.
  assert.deepEqual(gapName(at(15, 35)), { name: { index: 0, label: false }, left: [] });
  // Lines shown on request are the next line.
  assert.deepEqual(gapName(at(25, 45), { below: [[at(15, 35)]], labelled: [0] }), { name: { index: 0, label: true }, left: [] });
  assert.equal(gapName(at(15, 35), { below: [[at(9, 29)]] }).name, undefined);
});

test("a row of hidden lines has no name when it is not clear", () => {
  for (const [why, first, options] of [
    ["a function that begins below the next line", at(9, 29), {}],
    ["a function that ended in the hidden lines", at(30, 50), {}],
    ["a different function on each side", at(15, 45), {}],
    ["a function on the old side only", at(15, 29), {}],
    ["a function on the new side only", at(9, 35), {}],
    ["a removed line", at(15, null), {}],
    ["an added line", at(null, 35), {}],
    ["an added function", at(2, 35), { functions: [named("added", "work", null, [30, 40], 0, 1)] }],
    ["a removed function", at(15, 2), { functions: [named("removed", "work", [10, 20], null, 1, 0)] }],
    ["no next line", undefined, {}],
    ["no hidden line", at(15, 35), { hidden: 0 }],
    ["no outline", at(15, 35), { functions: null }],
  ]) assert.deepEqual(gapName(first, { labelled: [0], ...options }), { name: undefined, left: first ? [0] : [] }, why);
  assert.deepEqual(nameGaps({ hunks: [], outline: { functions: [work] } }, [undefined], new Map()).names, [undefined]);
});

// Changes at the lines 50 and 77 of `work`, lines 30 to 90, and at line 214 of
// `tail`, lines 200 to 230.
const gapped = [46, " a", " b", " c", "-x", "+y", " d", " e", " f", 20, " g", " h", " i", "-x", "+y", " j", " k", " l", 130, " m", " n", " o", "-x", "+y", " p"];
const twoFunctions = (start = 30) => ({ functions: [named("changed", "work", [start, 90], [start, 90], 2, 2), named("changed", "tail", [200, 230], [200, 230], 1, 1)], other: { deletions: 0, additions: 0 } });
const unchanged = (from, to) => Array.from({ length: to - from + 1 }, (_, index) => ({ ...at(from + index, from + index), text: `line ${from + index}` }));

// The rows with labels and names, the first and last line between them, and the
// targets of the list.
function state(root) {
  const rows = root.all("function-row", "gap-row", "diff-row", "split-row").map(node => {
    if (node.classes.includes("function-row")) return `row ${node.textContent}`;
    if (node.classes.includes("gap-row")) return ["gap", ...node.all("gap-name").map(name => `${name.classes.includes("again") ? "again " : ""}${name.textContent}`)].join(" ");
    return Number(node.all("new-number")[0].textContent || node.all("old-number")[0].textContent);
  });
  const targets = root.all("function-row", "gap-row").flatMap(node => node.attributes.filter(({ name }) => name === "data-function").map(({ value }) => `${value} ${node.classes[0]}`));
  // What stands below each row of a label or of hidden lines.
  return { rows: rows.flatMap((row, index) => typeof row === "string" ? [row, ...typeof rows[index + 1] === "number" ? [rows[index + 1]] : []] : []), targets: targets.sort() };
}
const view = (detail, context, split, root) => { render(h(TextDiff, { detail, context, loading: false, more() {}, split, whole: false, allowed: true, show() {} }), root); return root; };

test("shown lines move the name, and each function keeps one label and one target", () => {
  const detail = join(pages(gapped, twoFunctions()));
  const steps = [
    [context => context, ["gap Modified work()", 47, "gap again work()", 74, "gap Modified tail()", 211], ["gap", "gap"]],
    // Lines below the first row of hidden lines, then above the second.
    [context => addLines(context, 1, "end", unchanged(40, 46)), ["gap Modified work()", 40, "gap again work()", 74, "gap Modified tail()", 211], ["gap", "gap"]],
    [context => addLines(context, 54, "start", unchanged(54, 58)), ["gap Modified work()", 40, "gap again work()", 74, "gap Modified tail()", 211], ["gap", "gap"]],
    // The function begins above the next line.
    [context => addLines(context, 1, "end", unchanged(29, 39)), ["gap", 29, "row Modified work()", 30, "gap again work()", 74, "gap Modified tail()", 211], ["function-row", "gap"]],
    [context => addLines(context, 81, "start", unchanged(81, 90)), ["gap", 29, "row Modified work()", 30, "gap again work()", 74, "gap Modified tail()", 211], ["function-row", "gap"]],
    [context => addLines(context, 81, "end", unchanged(200, 210)), ["gap", 29, "row Modified work()", 30, "gap again work()", 74, "gap Modified tail()", 200], ["function-row", "gap"]],
    [context => addLines(context, 81, "end", unchanged(196, 199)), ["gap", 29, "row Modified work()", 30, "gap again work()", 74, "gap", 196, "row Modified tail()", 200], ["function-row", "function-row"]],
    // Every gap closed.
    [context => addLines(context, 54, "end", unchanged(59, 73)), ["gap", 29, "row Modified work()", 30, "gap", 196, "row Modified tail()", 200], ["function-row", "function-row"]],
    [context => addLines(context, 1, "start", unchanged(1, 28)), ["row Modified work()", 30, "gap", 196, "row Modified tail()", 200], ["function-row", "function-row"]],
    [context => addLines(context, 81, "start", unchanged(91, 195)), ["row Modified work()", 30, "row Modified tail()", 200], ["function-row", "function-row"]],
  ];
  for (const split of [false, true]) {
    const root = new Node(1, "main");
    let context;
    for (const [index, [show, rows, targets]] of steps.entries()) {
      context = show(context);
      const found = state(view(detail, context, split, root));
      assert.deepEqual(found, { rows, targets: targets.map((target, number) => `${number} ${target === "gap" ? "gap-row" : target}`) }, `step ${index}, ${split}`);
      assert.equal(root.all("function-entry").filter(node => node.localName === "button").length, 2, "both functions are buttons");
    }
  }
});

test("a closed gap gives the label a row before the first line of the hunk", () => {
  const detail = join(pages(gapped, twoFunctions(47)));
  for (const split of [false, true]) {
    const root = view(detail, undefined, split, new Node(1, "main"));
    assert.deepEqual(state(root).rows.slice(0, 2), ["gap Modified work()", 47]);
    view(detail, addLines(undefined, 1, "start", unchanged(1, 46)), split, root);
    assert.deepEqual(state(root).rows.slice(0, 2), ["row Modified work()", 47]);
    assert.equal(root.all("function-row").length, 1);
  }
});

test("a next page names the row before its hunk, and the last row has no name", () => {
  const list = pages(gapped, twoFunctions(), 8);
  for (const split of [false, true]) {
    const root = view(join(list, 1), undefined, split, new Node(1, "main"));
    assert.deepEqual(state(root).rows, ["gap Modified work()", 47]);
    view({ ...join(list), rest: 3 }, undefined, split, root);
    assert.deepEqual(state(root).rows, ["gap Modified work()", 47, "gap again work()", 74, "gap Modified tail()", 211, "gap"]);
  }
});

// US-052: with 2,000 loaded files, each check that is not needed any more is freed.
test("the check of the outline is released with the last page, and the ranges stay", async () => {
  setFlagsFromString("--expose-gc");
  const collect = vm.runInNewContext("gc");
  const list = pages(script, outline(), 6);
  const assembly = createDetailAssembly();
  const functions = new WeakRef(list[0].outline.functions[0]);
  const alive = async () => { await new Promise(resolve => setTimeout(resolve)); collect(); return functions.deref() !== undefined; };
  for (const [index, page] of list.entries()) {
    assert.ok(assembly.add(page), `page ${index}`);
    // The page itself is gone, as after a message.
    list[index] = undefined;
    assert.equal(await alive(), index < list.length - 1, `after page ${index}`);
  }
  assert.deepEqual([assembly.gap(10, 20)?.start, assembly.gap(10, 21)], [10, undefined]);
});
