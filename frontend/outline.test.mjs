// US-039: the functions that changed, checked, placed and shown.
// SR-23, SR-31; T-11, T-14.
import assert from "node:assert/strict";
import test from "node:test";
import { setFlagsFromString } from "node:v8";
import vm from "node:vm";
import { build } from "esbuild";

const built = await build({ stdin: { contents: 'export * from "./src/outline.ts"; export * from "./src/contract.ts"; export { findGaps, addLines, failLines } from "./src/context.ts"; export { TextDiff } from "./src/text-diff.tsx"; export { h, render } from "preact";', resolveDir: "." }, bundle: true, write: false, platform: "node", format: "esm" });
const { nameGaps, loadedFunctions, findGaps, addLines, failLines, countWords, validDetail, createDetailAssembly, joinPage, limits, TextDiff, h, render } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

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
// US-053: the list has a button for a function that has a line to jump to.
test("a function is loaded with the first of its lines, on either side", () => {
  const found = (detail, context) => [...loadedFunctions(detail, findGaps(detail, context))];
  assert.deepEqual(found(join(loaded())), [0, 1, 2, 3]);
  assert.deepEqual(found(join(pages(script, null))), []);
  assert.deepEqual([2, 3, 5, 6, 7, 9, 10, 14, 15].map(size => found(join(loaded(size), 1)).join()), ["", "0", "0", "0", "0,1", "0,1", "0,1,2", "0,1,2", "0,1,2,3"]);
  // Its first lines are in a gap, and its change is on a later page.
  const functions = [named("changed", "a", [2, 30], [2, 30], 1, 1)];
  const list = pages(["-x", "+y", 10, "-x", "+y", 10, " z", "-x", "+y"], { functions, other: { deletions: 2, additions: 2 } }, 4);
  list[0].outline.functions[0].old = list[0].outline.functions[0].new = span(5, 30);
  assert.deepEqual(found(join(list, 1)), [0]);
  list[0].outline.functions[0].old = list[0].outline.functions[0].new = span(13, 30);
  assert.deepEqual(found(join(list, 1)), []);
  const start = join(list, 1);
  start.outline.functions[0].old = start.outline.functions[0].new = span(5, 11);
  assert.deepEqual(found(start), []);
  assert.deepEqual(found(start, addLines(undefined, 2, "end", [at(10, 10), at(11, 11)])), [0]);
  assert.deepEqual(found(start, addLines(undefined, 2, "start", [at(2, 2), at(3, 3)])), []);
  assert.deepEqual(found(start, addLines(undefined, 2, "start", [2, 3, 4, 5].map(line => at(line, line)))), [0]);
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
// Everything in the diff, so that nothing can stand between the lines. A row of
// hidden lines counts only with a name.
const order = root => root.all("diff-rows")[0].childNodes.flatMap(node => {
  if (node.nodeType !== 1 || node.classes.includes("column-names")) return [];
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

test("no label stands in the code, which is the same without an outline", () => {
  const plain = join(pages(script, null));
  for (const split of [false, true]) {
    const root = show(join(loaded()), split);
    const lines = order(root);
    assert.deepEqual(lines.filter(line => !line.startsWith("#")), order(show(plain, split)));
    // Only the row of hidden lines has a name.
    assert.deepEqual(lines.filter(line => line.startsWith("#")), ["# far()"]);
    assert.equal(lines[lines.indexOf("# far()") + 1], split ? "fn far {|fn far {" : "fn far {");
    assert.equal(/Added|Removed|Modified/.test(root.all("diff-rows")[0].textContent), false);
    assert.equal(show(plain, split).all("function-list", "gap-name").length, 0);
  }
});

test("names are shown as text, without raw control characters", () => {
  const value = outline();
  for (const index of [2, 3]) {
    value.functions[index].name = index === 2 ? "e\u202ed\u200dit" : "e\u202ed\u200dit2";
    value.functions[index].container = "impl <img src=x> \u2066 \\ A";
  }
  const list = pages(script, value);
  assert.ok(good(list));
  for (const split of [false, true]) {
    const root = show(join(list), split);
    const shown = number => `e\\u{202e}d\\u{200d}it${number}() impl <img src=x> \\u{2066} \\\\ A`;
    // Both in the list, and the second one also in the row of hidden lines.
    assert.deepEqual(root.all("function-name").map(node => node.textContent).filter(text => text.startsWith("e")), ["", 2, 2].map(shown));
    const [name] = root.all("gap-name");
    assert.equal(name.title ?? name.attributes.find(({ name }) => name === "title").value, shown(2));
    assert.ok(root.all("whole-function").every(button => !/[\p{Cc}\p{Cf}]/u.test(JSON.stringify(button.attributes))));
    assert.equal(/[\p{Cc}\p{Cf}]/u.test(root.textContent), false);
  }
});

// US-047: the order of a divided block. No label shows where a part begins (US-053).
const divided = [
  ["an added function above a changed one",
    [" top", "-fn view(a) {", "+fn details() {", "+  a", "+}", "+fn view(a, b) {", " body"],
    [named("added", "details", null, [2, 4], 0, 3), named("changed", "view", [2, 3], [5, 6], 1, 1)],
    ["top", "fn details() {", "a", "}", "fn view(a) {", "fn view(a, b) {", "body"],
    ["top|top", "|fn details() {", "|a", "|}", "fn view(a) {|fn view(a, b) {", "body|body"]],
  ["a removed function above a changed one",
    [" top", "-fn gone() {", "-  a", "-}", "-fn view(a) {", "+fn view(a, b) {", " body"],
    [named("removed", "gone", [2, 4], null, 3, 0), named("changed", "view", [5, 6], [2, 3], 1, 1)],
    ["top", "fn gone() {", "a", "}", "fn view(a) {", "fn view(a, b) {", "body"],
    ["top|top", "fn gone() {|", "a|", "}|", "fn view(a) {|fn view(a, b) {", "body|body"]],
  ["two added functions around a changed one",
    [" top", "-fn view(a) {", "+fn one() {", "+  x", "+}", "+fn view(a, b) {", "+fn two() {", "+  y", "+}", " body"],
    [named("added", "one", null, [2, 4], 0, 3), named("changed", "view", [2, 3], [5, 5], 1, 1), named("added", "two", null, [6, 8], 0, 3)],
    ["top", "fn one() {", "x", "}", "fn view(a) {", "fn view(a, b) {", "fn two() {", "y", "}", "body"],
    ["top|top", "|fn one() {", "|x", "|}", "fn view(a) {|fn view(a, b) {", "|fn two() {", "|y", "|}", "body|body"]],
  ["a rewritten function stays one part",
    [" top", "-fn calc(a) {", "-  let x = a;", "-  x", "+fn calc(b) {", "+  other();", "+  more();", "+  again();", " }"],
    [named("changed", "calc", [2, 5], [2, 6], 3, 4)],
    ["top", "fn calc(a) {", "let x = a;", "x", "fn calc(b) {", "other();", "more();", "again();", "}"],
    ["top|top", "fn calc(a) {|fn calc(b) {", "let x = a;|other();", "x|more();", "|again();", "}|}"]],
  ["comments added above a changed function start it",
    [" top", "-fn view(a) {", "+// about", "+// the", "+// view", "+fn view(a, b) {", " body"],
    [named("changed", "view", [2, 3], [2, 6], 1, 4)],
    ["top", "// about", "// the", "// view", "fn view(a) {", "fn view(a, b) {", "body"],
    ["top|top", "|// about", "|// the", "|// view", "fn view(a) {|fn view(a, b) {", "body|body"]],
  ["a part with both kinds that begins with added lines",
    [" top", "-fn view(a) {", "+// about", "+fn view(a, b) {", "+fn more() {", "+  x", "+}", " body"],
    [named("changed", "view", [2, 3], [2, 3], 1, 2), named("added", "more", null, [4, 6], 0, 3)],
    ["top", "fn view(a) {", "// about", "fn view(a, b) {", "fn more() {", "x", "}", "body"],
    ["top|top", "|// about", "fn view(a) {|fn view(a, b) {", "|fn more() {", "|x", "|}", "body|body"]],
];

// US-049: one line each, and no line of the changed function stayed.
const short = [" top", "-const placed = d => place(d);", "+const labelled = d => place(d, pairs);", "+const placed = d => labelled(d);", " body"];
const shortFunctions = [named("added", "labelled", null, [2, 2], 0, 1), named("changed", "placed", [2, 2], [3, 3], 1, 1)];
divided.push(
  ["a short added function above a short changed one", short, shortFunctions,
    ["top", "const labelled = d => place(d, pairs);", "const placed = d => place(d);", "const placed = d => labelled(d);", "body"],
    ["top|top", "|const labelled = d => place(d, pairs);", "const placed = d => place(d);|const placed = d => labelled(d);", "body|body"]],
  ["a short removed function above a short changed one",
    [" top", "-const old = d => place(d, pairs);", "-const placed = d => old(d);", "+const placed = d => place(d);", " body"],
    [named("removed", "old", [2, 2], null, 1, 0), named("changed", "placed", [3, 3], [2, 2], 1, 1)],
    ["top", "const old = d => place(d, pairs);", "const placed = d => old(d);", "const placed = d => place(d);", "body"],
    ["top|top", "const old = d => place(d, pairs);|", "const placed = d => old(d);|const placed = d => place(d);", "body|body"]]);

test("an outline with a rewritten function is accepted with every division into pages", () => {
  const outline = { functions: shortFunctions, other: { deletions: 0, additions: 0 } };
  for (let at = 1; at < short.length; at++) assert.ok(good(pages(short, outline, at)), `${at}`);
  assert.ok(good(pages(short, outline)));
});

test("a whole added or removed function stays together, in both views", () => {
  for (const [name, lines, functions, unified, sides] of divided) {
    const detail = join(pages(lines, { functions, other: { deletions: 0, additions: 0 } }));
    for (const [split, expected] of [[false, unified], [true, sides]]) assert.deepEqual(order(show(detail, split)), expected, `${name}, ${split ? "side by side" : "unified"}`);
  }
});

test("the order of a divided block does not depend on the pages", () => {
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

// US-055: functions inside other functions. old 1-7, new 1-9.
const nestedScript = [" fn outer {", "+  start", " fn one {", "-  x", "+  y", " }", "+fn two {", "+  t", "+}", "-fn gone {", "-}", " }"];
const nested = () => ({
  functions: [
    named("changed", "outer", [1, 7], [1, 9], 0, 1),
    named("changed", "one", [2, 4], [3, 5], 1, 1, "outer"),
    named("added", "two", null, [6, 8], 0, 3, "outer"),
    named("removed", "gone", [5, 6], null, 2, 0, "outer"),
  ],
  other: { deletions: 0, additions: 0 },
});

test("functions inside each other are accepted with every division into pages", () => {
  const total = pages(nestedScript, null)[0].total;
  for (let first = 1; first < total; first++) for (let second = 1; first + second <= total; second++) {
    const list = pages(nestedScript, nested(), first, second);
    assert.equal(accepted(list), list.length, `${first}, ${second}`);
  }
  // Without the outer one in the list, and with lines of an inner one in no name.
  const inner = { functions: nested().functions.slice(1), other: { deletions: 0, additions: 1 } };
  assert.ok(good(pages(nestedScript, inner)));
  // First lines in hidden lines.
  const hidden = [" a", "-q", "+r", 40, " b", "-x", "+y", " c", 5, " d", "-z", " e"];
  const functions = [named("changed", "outer", [3, 70], [3, 70], 1, 0), named("changed", "one", [10, 50], [10, 50], 1, 1, "outer")];
  for (let size = 1; size < 8; size++) assert.ok(good(pages(hidden, { functions, other: { deletions: 1, additions: 1 } }, size)), `${size}`);
});

test("functions that cross, share an end or nest in one version only are refused", () => {
  const structure = change => {
    const list = pages(nestedScript, nested());
    change(list[0].outline.functions);
    return validDetail(reply(list[0]), "demo-a", 1, file, false, 0);
  };
  assert.ok(structure(() => {}));
  for (const [why, change] of [
    ["crossing", ([, one]) => { one.new = span(3, 7); }],
    ["crossing the one around", ([, one]) => { one.new = span(3, 10); }],
    ["the same first line", ([, one]) => { one.new = span(1, 5); }],
    ["the same last line", ([, one]) => { one.new = span(3, 9); }],
    ["the same lines", ([, one]) => { one.old = span(1, 7); one.new = span(1, 9); }],
    ["the same first old line", ([, one]) => { one.old = span(1, 4); }],
    ["the same last old line", ([, one]) => { one.old = span(2, 7); }],
    ["inside in one version only", ([, one]) => { one.old = span(8, 9); }],
    ["around another in each version", ([, one]) => { one.old = span(8, 9); one.new = span(10, 11); }],
    ["inside an added one", ([outer]) => { outer.change = "added"; outer.old = null; outer.deletions = 0; }],
    ["inside a removed one", ([outer]) => { outer.change = "removed"; outer.new = null; outer.additions = 0; outer.deletions = 1; }],
  ]) assert.equal(structure(change), false, why);
  // Nothing is inside an added function, also not an added one.
  assert.equal(structure(functions => {
    const [outer, , two] = functions;
    Object.assign(outer, { change: "added", old: null, deletions: 0 });
    functions.splice(0, 4, outer, two);
  }), false, "an added one inside an added one");
  // A function inside another one is inside the closest one in both versions.
  const chain = (inner, old = inner) => {
    const functions = [named("changed", "a", [1, 90], [1, 90], 1, 0), named("changed", "b", [10, 50], [10, 50], 1, 0), named("changed", "c", old, inner, 1, 0)];
    const detail = pages(["-x", " y"], { functions, other: { deletions: 0, additions: 0 } })[0];
    return validDetail(reply(detail), "demo-a", 1, file, false, 0);
  };
  assert.ok(chain([20, 30]));
  assert.ok(chain([60, 70]));
  assert.equal(chain([20, 30], [60, 70]), false);
  assert.equal(chain([60, 70], [20, 30]), false);
});

test("a changed line counts for the innermost function only", () => {
  for (const [why, change] of [
    ["an inner line counted outside", ([outer, one]) => { outer.additions = 2; one.additions = 0; }],
    ["an outer line counted inside", ([outer, one]) => { outer.additions = 0; outer.deletions = 1; one.additions = 2; one.deletions = 0; }],
    ["an added one counted outside", ([outer, , two]) => { outer.additions = 2; two.additions = 2; }],
    ["a removed one counted outside", ([outer, , , gone]) => { outer.deletions = 1; gone.deletions = 1; }],
  ]) {
    for (const sizes of [[], [4]]) {
      const list = pages(nestedScript, nested(), ...sizes);
      change(list[0].outline.functions);
      assert.ok(accepted(list) < list.length, `${why}, ${sizes}`);
    }
  }
});

test("200 functions inside each other are accepted", () => {
  const changed = [" top"];
  for (let n = 0; n < 200; n++) changed.push(` open ${n}`, "+own");
  for (let n = 199; n >= 0; n--) changed.push(` close ${n}`);
  // The old side has the top line, the opens and the closes, and the new side
  // also the own lines.
  const deep = Array.from({ length: 200 }, (_, n) => named("changed", `f${n}`, [n + 2, 401 - n], [2 * n + 2, 601 - n], 0, 1));
  const list = pages(changed, { functions: deep, other: { deletions: 0, additions: 0 } }, 100, 250);
  assert.equal(list.length, 3);
  assert.equal(accepted(list), list.length);
});

// US-048: the row of hidden lines names the function of the line below it.
const at = (old, next) => ({ kind: old === null ? "addition" : next === null ? "deletion" : "context", old, new: next, text: "x", ending: "lf", cut: null });
const work = named("changed", "work", [10, 20], [30, 40], 1, 1);
const rest = named("changed", "rest", [21, 29], [41, 49], 1, 1);
// One gap with `hidden` lines before one hunk with these rows.
function gapName(rows, { hidden = 5, below = [], functions = [work, rest] } = {}) {
  const hunks = rows.length ? [{ pieces: [rows] }] : [];
  return nameGaps({ hunks, outline: functions && { functions, other: { deletions: 0, additions: 0 } } }, [{ hidden, below }])[0];
}

// US-055: the first changed line decides, not the next line.
test("a row of hidden lines names the function of the first changed line below it", () => {
  assert.equal(gapName([at(15, null)]), 0, "a removed line, by the old side");
  assert.equal(gapName([at(null, 45)]), 1, "an added line, by the new side");
  assert.equal(gapName([at(9, 29), at(10, null)]), 0, "a function that begins below the next line");
  assert.equal(gapName([at(15, 35), at(25, null)]), 1, "the next line ends another function");
  assert.equal(gapName([at(15, 35), at(null, 40), at(25, null)]), 0, "the first one, not a later one");
  assert.equal(gapName([at(null, 30)]), 0, "its first line");
  assert.equal(gapName([at(null, 40)]), 0, "its last line");
  // Lines shown on request are read too, and every page of the hunk.
  assert.equal(gapName([at(null, 45)], { below: [[at(15, 35)]] }), 1);
  assert.equal(nameGaps({ hunks: [{ pieces: [[at(15, 35)], [at(null, 45)]] }], outline: { functions: [work, rest] } }, [{ hidden: 5, below: [] }])[0], 1);
});

test("a row of hidden lines names the innermost function of that line", () => {
  const functions = [named("changed", "work", [10, 60], [10, 60], 1, 1), named("changed", "one", [20, 40], [20, 40], 1, 1), named("changed", "two", [25, 30], [25, 30], 1, 1)];
  for (const [line, expected] of [[15, 0], [20, 1], [24, 1], [25, 2], [30, 2], [31, 1], [40, 1], [41, 0], [61, undefined]]) {
    assert.equal(gapName([at(line, null)], { functions }), expected, `old ${line}`);
    assert.equal(gapName([at(null, line)], { functions }), expected, `new ${line}`);
  }
});

test("a row of hidden lines has no name when its change is in no function", () => {
  for (const [why, rows, options] of [
    ["before every function", [at(null, 5), at(15, null)], {}],
    ["after a function that the next line is in", [at(15, 35), at(30, null)], {}],
    ["on the side without the function", [at(null, 15)], {}],
    ["no changed line", [at(15, 35)], {}],
    ["no next line", [], {}],
    ["no hidden line", [at(15, null)], { hidden: 0 }],
    ["no outline", [at(15, null)], { functions: null }],
  ]) assert.equal(gapName(rows, options), undefined, why);
  assert.deepEqual(nameGaps({ hunks: [], outline: { functions: [work] } }, [undefined]), [undefined]);
});

test("a row of hidden lines looks no further than the next such row", () => {
  const hunks = [{ pieces: [[at(15, 35)]] }, { pieces: [[at(16, null)]] }];
  const found = hidden => nameGaps({ hunks, outline: { functions: [work] } }, [{ hidden: 5, below: [] }, { hidden, below: [] }]);
  assert.deepEqual(found(3), [undefined, 0]);
  // A closed gap has no row.
  assert.deepEqual(found(0), [0, undefined]);
});

// Changes at the lines 50 and 77 of `work`, lines 30 to 90, and at line 214 of
// `tail`, lines 200 to 230.
const gapped = [46, " a", " b", " c", "-x", "+y", " d", " e", " f", 20, " g", " h", " i", "-x", "+y", " j", " k", " l", 130, " m", " n", " o", "-x", "+y", " p"];
const twoFunctions = (start = 30) => ({ functions: [named("changed", "work", [start, 90], [start, 90], 2, 2), named("changed", "tail", [200, 230], [200, 230], 1, 1)], other: { deletions: 0, additions: 0 } });
const unchanged = (from, to) => Array.from({ length: to - from + 1 }, (_, index) => ({ ...at(from + index, from + index), text: `line ${from + index}` }));

// The rows of hidden lines, with the function that they name and whether they can
// show all of it, and the first line below each.
function state(root) {
  const rows = root.all("gap-row", "diff-row", "split-row").map(node => {
    if (!node.classes.includes("gap-row")) return Number(node.all("new-number")[0].textContent || node.all("old-number")[0].textContent);
    const [name] = node.all("gap-name");
    const index = node.attributes.find(({ name }) => name === "data-function")?.value;
    assert.equal(index, name && String(["work()", "tail()"].indexOf(name.textContent)), "the list finds the row by its function");
    return ["gap", ...name ? [name.textContent] : [], ...node.all("whole-function").map(button => button.textContent)].join(" ");
  });
  return rows.flatMap((row, index) => typeof row === "string" ? [row, ...typeof rows[index + 1] === "number" ? [rows[index + 1]] : []] : []);
}
const view = (detail, context, split, root, extra = {}) => { render(h(TextDiff, { detail, context, loading: false, more() {}, split, whole: false, allowed: true, show() {}, span() {}, ...extra }), root); return root; };

test("shown lines move the name, and the whole function is offered while a part of it is hidden", () => {
  const detail = join(pages(gapped, twoFunctions()));
  const all = " Show whole function";
  const steps = [
    [context => context, [`gap work()${all}`, 47, `gap work()${all}`, 74, `gap tail()${all}`, 211]],
    // Lines below the first row of hidden lines, then above the second.
    [context => addLines(context, 1, "end", unchanged(40, 46)), [`gap work()${all}`, 40, `gap work()${all}`, 74, `gap tail()${all}`, 211]],
    [context => addLines(context, 54, "start", unchanged(54, 58)), [`gap work()${all}`, 40, `gap work()${all}`, 74, `gap tail()${all}`, 211]],
    // The change is below the next line. Other gaps still hide some of the function.
    [context => addLines(context, 1, "end", unchanged(29, 39)), [`gap work()${all}`, 29, `gap work()${all}`, 74, `gap tail()${all}`, 211]],
    [context => addLines(context, 81, "start", unchanged(81, 90)), [`gap work()${all}`, 29, `gap work()${all}`, 74, `gap tail()${all}`, 211]],
    // It begins at the next line, so nothing of it is hidden.
    [context => addLines(context, 81, "end", unchanged(200, 210)), [`gap work()${all}`, 29, `gap work()${all}`, 74, "gap tail()", 200]],
    [context => addLines(context, 81, "end", unchanged(196, 199)), [`gap work()${all}`, 29, `gap work()${all}`, 74, "gap tail()", 196]],
    // Every gap closed.
    [context => addLines(context, 54, "end", unchanged(59, 73)), ["gap work()", 29, "gap tail()", 196]],
    [context => addLines(context, 1, "start", unchanged(1, 28)), ["gap tail()", 196]],
    [context => addLines(context, 81, "start", unchanged(91, 195)), []],
  ];
  for (const split of [false, true]) {
    const root = new Node(1, "main");
    let context;
    for (const [index, [show, rows]] of steps.entries()) {
      context = show(context);
      assert.deepEqual(state(view(detail, context, split, root)), rows, `step ${index}, ${split}`);
      assert.equal(root.all("function-entry").filter(node => node.localName === "button").length, 2, "both functions are buttons");
    }
  }
});

test("the row of one gap offers what another gap hides of its function, but not what cannot be shown", () => {
  const detail = join(pages(gapped, twoFunctions(47)));
  const offered = (context, extra) => state(view(detail, context, false, new Node(1, "main"), extra)).filter(row => typeof row === "string");
  const all = " Show whole function";
  assert.deepEqual(offered(), [`gap work()${all}`, `gap work()${all}`, `gap tail()${all}`], "it begins at the next line, and goes on in two other gaps");
  assert.deepEqual(offered(failLines(undefined, 54, "limit")), [`gap work()${all}`, `gap work()${all}`, `gap tail()${all}`]);
  assert.deepEqual(offered(failLines(failLines(undefined, 54, "limit"), 81, "limit")), ["gap work()", "gap work()", "gap tail()"]);
  assert.deepEqual(offered(undefined, { allowed: false }), ["gap work()", "gap work()", "gap tail()"], "without the scope");
});

test("a next page names the row before its hunk, and the last row has no name", () => {
  const list = pages(gapped, twoFunctions(), 8);
  const all = " Show whole function";
  for (const split of [false, true]) {
    const root = view(join(list, 1), undefined, split, new Node(1, "main"));
    assert.deepEqual(state(root), [`gap work()${all}`, 47]);
    view({ ...join(list), rest: 3 }, undefined, split, root);
    assert.deepEqual(state(root), [`gap work()${all}`, 47, `gap work()${all}`, 74, `gap tail()${all}`, 211, "gap"]);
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
