// US-039: the functions that changed, checked, placed and shown.
// SR-23, SR-31; T-11, T-14.
import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ stdin: { contents: 'export * from "./src/outline.ts"; export * from "./src/contract.ts"; export { createMarker } from "./src/marks.ts"; export { TextDiff } from "./src/text-diff.tsx"; export { h, render } from "preact";', resolveDir: "." }, bundle: true, write: false, platform: "node", format: "esm" });
const { createMarker, placeLabels, labelKey, countWords, validDetail, createDetailAssembly, joinPage, limits, TextDiff, h, render } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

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
const order = root => root.all("function-row", "diff-row", "split-row").map(node => node.classes.includes("function-row") ? `# ${node.textContent}` :
  node.all("line-text").map(cell => cell.textContent.trim()).join("|"));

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

test("each part of a divided block has its labels, in both views", () => {
  for (const [name, lines, functions, unified, sides] of divided) {
    const detail = join(pages(lines, { functions, other: { deletions: 0, additions: 0 } }));
    for (const [split, expected] of [[false, unified], [true, sides]]) assert.deepEqual(order(show(detail, split)), expected, `${name}, ${split ? "side by side" : "unified"}`);
  }
});

test("the labels of a divided block do not depend on the pages", () => {
  const [, lines, functions, unified, sides] = divided[2];
  const outline = { functions, other: { deletions: 0, additions: 0 } };
  for (let at = 1; at < lines.length; at++) {
    const list = pages(lines, outline, at);
    // A diff only grows, so each view starts with a new one.
    for (const [split, expected] of [[false, unified], [true, sides]]) {
      const root = new Node(1, "main");
      for (const count of [1, 2]) show(join(list, count), split, root);
      assert.deepEqual(order(root), expected, `page boundary at ${at}, ${split ? "side by side" : "unified"}`);
    }
  }
});
