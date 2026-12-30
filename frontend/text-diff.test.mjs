// US-037: the rendered rows, with Preact and a minimal stand-in for the DOM.
// SR-23, SR-31; T-11, T-14.
import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ stdin: { contents: 'export * from "./src/text-diff.tsx"; export * from "./src/contract.ts"; export * from "./src/context.ts"; export * from "./src/file-card.tsx"; export * from "./src/cards.tsx"; export { h, render, options } from "preact";', resolveDir: "." }, bundle: true, write: false, platform: "node", format: "esm" });
const { Cards, FileDetail, TextDiff, ViewSwitch, joinPage, displayText, addLines, failLines, h, render, options } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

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
  getAttribute(name) { return this.attributes.find(attribute => attribute.name === name)?.value ?? null; }
  removeAttribute(name) { this.attributes = this.attributes.filter(attribute => attribute.name !== name); }
  remove() { this.parentNode?.removeChild(this); }
  addEventListener() {}
  removeEventListener() {}
  querySelector() { return null; }
  querySelectorAll() { return []; }
  contains(node) { return node === this || this.childNodes.some(child => child.contains(node)); }
  // Elements with this class, at any depth.
  all(name) { return this.childNodes.flatMap(child => [...((child.class ?? child.getAttribute?.("class") ?? child.className ?? "").split(" ").includes(name) ? [child] : []), ...child.all(name)]); }
}
globalThis.document = {
  createElement: name => new Node(1, name),
  createElementNS: (_, name) => new Node(1, name),
  createTextNode: data => new Node(3, "#text", data),
  addEventListener() {},
  removeEventListener() {},
};

// Every row element that Preact is asked to create, by its text.
let created = [];
const earlier = options.vnode;
options.vnode = vnode => {
  if (vnode.type === "div" && /^diff-row /.test(vnode.props.class)) created.push(vnode.key);
  earlier?.(vnode);
};

let number = 0;
const row = (kind, text, cut = null) => { number++; return { kind, old: kind === "addition" ? null : number, new: kind === "deletion" ? null : number, text, ending: "lf", cut }; };
const page = (after, total, rows, continues = false) => ({ kind: "text", total, after, outline: null, rest: 0, hunks: [{ continues, rows, oldStart: 1, oldCount: 1, newStart: 1, newCount: 1 }] });
const show = (detail, root, more = {}) => render(h(TextDiff, { id: "f1", detail, loading: false, more() {}, split: false, choose() {}, ...more }), root);
// US-042: line text as it is shown. A tab and a backslash stay, and each other
// hidden character is written as `\u{…}`.
const shownText = text => text.replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu, char => char === "\t" ? char : `\\u{${char.codePointAt(0).toString(16)}}`);
const nodesOf = node => [node, ...node.childNodes.flatMap(nodesOf)];
// The names of the elements in the line cells, by their class.
const elementsIn = root => root.all("line-text").flatMap(cell => nodesOf(cell).slice(1).filter(node => node.nodeType === 1).map(node => node.class ?? node.getAttribute("class") ?? node.localName));
const rawHidden = root => nodesOf(root).some(node => node.nodeType === 3 && /[^\t\P{Cc}]|[\p{Cf}\p{Zl}\p{Zp}]/u.test(node.data));
const texts = root => root.all("line-text").map(cell => cell.textContent);
const marks = root => root.all("mark").map(span => { assert.equal(span.localName, "span"); return span.textContent; });

test("hostile characters and markup are shown as before, inside and outside marks", () => {
  const hostile = ["<img src=x>", "\u202e", "\u2066", "\u0007", "\u001b", "\t", "\\", "\u2028", "\u200d", "\ufeff", "\u0085", "\ud800", "\udc00", "🚀", "&amp;"];
  const rows = [];
  for (const value of hostile) rows.push(row("deletion", `keep <b>bold</b> ${value} old${value} tail`), row("addition", `keep <b>bold</b> ${value}${value} new tail ${value}`), row("context", value));
  const root = new Node(1, "main");
  show(joinPage(undefined, page(0, rows.length, rows)), root);
  assert.deepEqual(texts(root), rows.map(entry => shownText(entry.text)));
  const shown = marks(root);
  assert.ok(shown.some(text => text.includes("\\u{202e}")), "a mark with a bidi control");
  assert.ok(shown.some(text => text.includes("\\")), "a mark with a backslash");
  assert.ok(!rawHidden(root), "no raw control anywhere");
  assert.equal(root.all("diff-row").flatMap(element => element.all("line-text")).flatMap(cell => cell.childNodes).filter(node => node.localName === "img" || node.localName === "b").length, 0);
});

test("displayText of pieces cut between code points equals displayText of the line", () => {
  const units = ["a", "\\", "\t", "\u0000", "\u202e", "\ud83d", "\ude80", "\ud800", "\udc00", "\u{e0001}", "é"];
  let seed = 7;
  const random = limit => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; return (seed >>> 0) % limit; };
  for (let run = 0; run < 5000; run++) {
    const text = Array.from({ length: random(8) }, () => units[random(units.length)]).join("");
    const cut = [...text].map(() => random(2));
    const slices = [...text].reduce((list, char, index) => { if (cut[index]) list.push(""); list[list.length - 1] += char; return list; }, [""]);
    assert.equal(slices.map(displayText).join(""), displayText(text), JSON.stringify(slices));
  }
});

test("loading a page renders an earlier page again only when its marks changed", () => {
  const first = [row("context", "s"), row("deletion", "a b c"), row("addition", "a b d"), row("context", "t"), row("deletion", "one two three")];
  const second = [row("addition", "one two four")];
  const third = [row("context", "u")];
  const fourth = [row("deletion", "rewritten completely here"), row("addition", "nothing shared at all")];
  const fifth = [row("context", "v")];
  const keys = rows => rows.map(entry => `${entry.old ?? "-"}:${entry.new ?? "-"}`);
  const root = new Node(1, "main");
  let detail, received = 0;
  const load = rows => {
    detail = joinPage(detail, page(received, 10, rows, received > 0));
    received += rows.length;
    created = [];
    show(detail, root);
    return created;
  };
  assert.deepEqual(load(first), keys(first));
  assert.deepEqual(marks(root), ["c", "d"]);
  assert.deepEqual(load(second), keys(second), "no earlier page");
  assert.deepEqual(marks(root), ["c", "d"], "the block can continue");
  // The context row completes the block that began on the first page.
  assert.deepEqual(load(third), [...keys(first), ...keys(second), ...keys(third)]);
  assert.deepEqual(marks(root), ["c", "d", "three", "four"]);
  assert.deepEqual(load(fourth), keys(fourth), "no earlier page");
  // A block without marks changes no page.
  assert.deepEqual(load(fifth), keys(fifth), "no earlier page");
});

// US-038: the side by side view.
const split = (detail, root, whole = false) => render(h(TextDiff, { detail, loading: false, more() {}, split: true, whole, choose() {} }), root);
// The rendered text of each row, side by side or across the full width.
const sideRows = root => root.all("split-row").map(element => element.all("line-text").map(cell => cell.textContent).join(" | "));
const attribute = (node, name) => node.getAttribute(name) ?? node[name];

test("side by side shows the same text, marks and labels, and hostile text as text", () => {
  const hostile = ["<img src=x>", "\u202e", "\u0007", "\t", "\\", "\u2028", "\ud800", "🚀", "&amp;"];
  const rows = [];
  for (const value of hostile) rows.push(row("deletion", `keep <b>bold</b> ${value} old${value} tail`), row("addition", `keep <b>bold</b> ${value}${value} new tail ${value}`), row("context", value));
  const root = new Node(1, "main");
  split(joinPage(undefined, page(0, rows.length, rows)), root);
  const expected = [];
  for (let i = 0; i < rows.length; i += 3) expected.push(`${shownText(rows[i].text)} | ${shownText(rows[i + 1].text)}`, `${shownText(rows[i + 2].text)} | ${shownText(rows[i + 2].text)}`);
  assert.deepEqual(sideRows(root), expected);
  const shown = marks(root);
  assert.ok(shown.some(text => text.includes("\\u{202e}")) && shown.some(text => text.includes("\\")), "marks with escaped text");
  assert.ok(!rawHidden(root), "no raw control anywhere");

  const unified = new Node(1, "main");
  const shortened = [{ ...row("deletion", "one two", { before: 3, after: 4 }), ending: "crlf" }, { ...row("addition", "one six"), ending: "none" }];
  show(joinPage(undefined, page(0, 2, shortened)), unified);
  split(joinPage(undefined, page(0, 2, shortened)), root);
  assert.deepEqual(sideRows(root), [texts(unified).join(" | ")], "the same label, ellipses and endings");
});

test("side by side keeps added code on its side, and an added file has no sides", () => {
  const added = [row("addition", "a"), row("addition", "b"), row("addition", "c"), row("addition", "d")];
  const rows = [row("context", "s"), ...added];
  const root = new Node(1, "main");
  split(joinPage(undefined, page(0, 5, rows)), root);
  assert.deepEqual(sideRows(root), ["s | s", " | a", " | b", " | c", " | d"]);
  const whole = new Node(1, "main");
  split(joinPage(undefined, page(0, 4, added)), whole, true);
  assert.deepEqual(sideRows(whole), ["a", "b", "c", "d"]);
});

test("side by side: loading a page renders only the block that was incomplete again", () => {
  const first = [row("context", "s"), row("deletion", "a b c"), row("addition", "a b d"), row("context", "t"), row("deletion", "one two three")];
  const root = new Node(1, "main");
  let detail, received = 0;
  const count = options.vnode;
  let made = [];
  options.vnode = vnode => {
    if (vnode.type === "div" && /^split-row/.test(vnode.props.class)) made.push(vnode.key);
    count(vnode);
  };
  const load = rows => {
    detail = joinPage(detail, page(received, 10, rows, received > 0));
    received += rows.length;
    made = [];
    split(detail, root);
    return made.length;
  };
  try {
    assert.equal(load(first), 4);
    assert.equal(load([row("addition", "one two four")]), 1, "the incomplete block");
    assert.equal(load([row("context", "u")]), 2, "the block once complete, and the new context row");
    assert.equal(load([row("context", "v")]), 1);
    assert.deepEqual(sideRows(root), ["s | s", "a b c | a b d", "t | t", "one two three | one two four", "u | u", "v | v"]);
  } finally {
    options.vnode = count;
  }
});

// US-047: an edited line stays next to its new version.
test("a divided block moves only the rows of its own pages", () => {
  const pages = [
    [row("context", "s"), row("context", "t")],
    [row("context", "u"), row("deletion", "function view(a) {"), row("addition", "function details() {")],
    [row("addition", "  return 1;"), row("addition", "}")],
    [row("addition", "function view(a, b) {"), row("context", "v")],
    [row("context", "w")],
  ];
  const keys = rows => rows.map(entry => `${entry.old ?? "-"}:${entry.new ?? "-"}`);
  const root = new Node(1, "main");
  let detail, received = 0;
  const load = rows => {
    detail = joinPage(detail, page(received, 12, rows, received > 0));
    received += rows.length;
    created = [];
    show(detail, root);
    return created;
  };
  for (const rows of pages.slice(0, 3)) assert.deepEqual(load(rows), keys(rows), "as received, and only the new page");
  assert.deepEqual(texts(root).slice(3, 6), ["function view(a) {", "function details() {", "  return 1;"]);
  // Complete: the rows of its three pages move, and the first page stays.
  const made = load(pages[3]);
  assert.deepEqual([...made].sort(), keys(pages.slice(1, 4).flat()).sort());
  assert.deepEqual(texts(root), ["s", "t", "u", "function details() {", "  return 1;", "}", "function view(a) {", "function view(a, b) {", "v"]);
  assert.equal(root.all("diff-row").length, 9);
  assert.deepEqual(load(pages[4]), keys(pages[4]), "no earlier page");
});

test("the view switch marks the active view", () => {
  const root = new Node(1, "main");
  for (const [chosen, pressed] of [[true, ["true", "false"]], [false, ["false", "true"]]]) {
    render(h(ViewSwitch, { split: chosen, choose() {} }), root);
    const [group] = root.all("view-switch");
    assert.equal(attribute(group, "role"), "group");
    assert.equal(attribute(group, "aria-label"), "Diff view");
    assert.deepEqual(group.childNodes.map(button => button.textContent), ["Side by side", "Unified"]);
    assert.deepEqual(group.childNodes.map(button => String(attribute(button, "aria-pressed"))), pressed);
  }
  // It is in the header of the comparison, not in the diff.
  show(joinPage(undefined, page(0, 1, [row("context", "s")])), root);
  assert.equal(root.all("view-switch").length, 0);
});

// US-042: code is shown as it is written.
test("a backslash and a tab stay, and a hidden character has its own element", () => {
  const typed = 'say("\\u{202e} C:\\dir \\t")';
  const rows = [row("context", typed), row("context", "\tif (a) {\t\t}"), row("context", `say("\u202e")`)];
  for (const view of [show, split]) {
    const root = new Node(1, "main");
    view(joinPage(undefined, page(0, rows.length, rows)), root);
    const cells = root.all("line-text").filter((_, index) => view === show || index % 2 === 0);
    assert.deepEqual(cells.map(cell => cell.textContent), [typed, "\tif (a) {\t\t}", 'say("\\u{202e}")']);
    assert.equal(nodesOf(cells[0]).filter(node => node.nodeType === 1).length, 1, "typed text is ordinary");
    const tabs = cells[1].all("tab");
    assert.deepEqual(tabs.map(tab => [tab.localName, tab.textContent]), Array(3).fill(["span", "\t"]));
    const [hidden] = cells[2].all("hidden-char");
    assert.deepEqual([hidden.localName, hidden.textContent, attribute(hidden, "title")], ["span", "\\u{202e}", "Hidden character U+202E"]);
    assert.equal(root.all("hidden-char").length, view === show ? 1 : 2);
  }
});

test("every kind of hidden character is written out, and never reaches the page", () => {
  const hidden = ["\u0000", "\u0007", "\r", "\n", "\u001b", "\u007f", "\u0085", "\u00ad", "\u200d", "\u202e", "\u2066", "\ufeff", "\u{e0001}", "\u2028", "\u2029"];
  const rows = hidden.flatMap(char => [row("context", `a${char}b<img src=x onerror=alert(1)>`)]);
  for (const view of [show, split]) {
    const root = new Node(1, "main");
    view(joinPage(undefined, page(0, rows.length, rows)), root);
    assert.deepEqual(root.all("hidden-char").slice(0, view === show ? Infinity : 0).map(node => [node.textContent, attribute(node, "title")]),
      (view === show ? hidden : []).map(char => [`\\u{${char.codePointAt(0).toString(16)}}`, `Hidden character U+${char.codePointAt(0).toString(16).toUpperCase().padStart(4, "0")}`]));
    assert.deepEqual(texts(root).filter((_, index) => view === show || index % 2 === 0), rows.map(entry => shownText(entry.text)));
    assert.ok(!rawHidden(root));
    assert.equal(nodesOf(root).filter(node => node.localName === "img").length, 0);
  }
});

test("only tabs and hidden characters get an element in a long line", () => {
  const root = new Node(1, "main");
  const long = "a\\ \"b\" 🚀 ".repeat(2000);
  show(joinPage(undefined, page(0, 1, [row("context", long)])), root);
  assert.deepEqual(elementsIn(root), []);
  assert.deepEqual(texts(root), [long]);
  show(joinPage(undefined, page(0, 1, [row("context", `${long}\t${long}\u202e`)])), root);
  assert.deepEqual(elementsIn(root), ["tab", "hidden-char"]);
});

test("marks that begin or end at a tab or a hidden character keep the elements", () => {
  const rows = [
    row("deletion", "one\u202e two\tthree \ud83d\ude80 end"), row("addition", "one two    three\t\t \ud83c\udf89 end\u2066"),
  ];
  for (const view of [show, split]) {
    const root = new Node(1, "main");
    view(joinPage(undefined, page(0, rows.length, rows)), root);
    assert.deepEqual(texts(root), rows.map(entry => shownText(entry.text)));
    const shown = marks(root);
    assert.ok(shown.includes("\\u{202e}") && shown.some(text => text.includes("\t")) && shown.includes("\\u{2066}"), JSON.stringify(shown));
    assert.ok(root.all("mark").some(mark => mark.all("hidden-char").length === 1) && root.all("mark").some(mark => mark.all("tab").length > 0));
    assert.ok(!rawHidden(root));
    assert.ok(nodesOf(root).every(node => node.nodeType !== 3 || String(node.data).isWellFormed()), "no surrogate pair is cut");
  }
});

test("a shortened line keeps its parts, and an empty line a break, with every ending", () => {
  const cut = row("context", "\ta\\b\u202e", { before: 3, after: 4 });
  const empty = ["lf", "crlf", "none"].map(ending => ({ ...row("context", ""), ending }));
  for (const view of [show, split]) {
    const root = new Node(1, "main");
    view(joinPage(undefined, page(0, 4, [cut, ...empty])), root);
    const cells = root.all("line-text").filter((_, index) => view === show || index % 2 === 0);
    assert.equal(cells[0].textContent, "Shortened: 7 of 14 bytes not shown…\ta\\b\\u{202e}…");
    assert.equal(cells[0].all("tab").length + cells[0].all("hidden-char").length, 2);
    // The break is last, so that a label before it stays on the line.
    assert.deepEqual(cells.slice(1).map(cell => cell.childNodes.at(-1).localName), ["br", "br", "br"]);
    assert.deepEqual(cells.slice(1).map(cell => cell.textContent), ["", " CRLF", " No newline"]);
    assert.equal(nodesOf(cells[0]).filter(node => node.localName === "br").length, 0);
  }
});

// US-041: a change at line 41 and one at line 81 of 700 lines.
const line = (number, extra = {}) => ({ kind: "context", old: number, new: number, text: `line ${number}`, ending: "lf", cut: null, ...extra });
const lines = (from, count, extra) => Array.from({ length: count }, (_, index) => line(from + index, extra));
const changeAt = number => ({ oldStart: number, oldCount: 1, newStart: number, newCount: 1, continues: false, rows: [line(number, { kind: "deletion", new: null, text: "old" }), line(number, { kind: "addition", old: null, text: "new" })] });
const gapped = (extra = {}) => joinPage(undefined, { kind: "text", total: 4, after: 0, outline: null, rest: 619, hunks: [changeAt(41), changeAt(81)], ...extra });
const calls = [];
const showContext = (detail, context, root, extra = {}) => render(h(TextDiff, { detail, context, loading: false, more() {}, split: false, choose() {}, allowed: true, show: (...call) => calls.push(call), ...extra }), root);
// The kind of each icon, and its name, which is also its title. An icon has no text.
const buttonsOf = root => root.all("gap-button").map(button => {
  assert.deepEqual([button.textContent, attribute(button, "title"), button.childNodes.map(node => [node.localName, attribute(node, "aria-hidden")])], ["", attribute(button, "aria-label"), [["svg", "true"]]]);
  return [button.childNodes[0].childNodes.map(node => attribute(node, "d")).join(), attribute(button, "aria-label")];
});
// The numbers of the shown lines, and the text of the rows between them.
const order = root => root.all("diff-rows")[0].childNodes.filter(node => node.localName === "div").flatMap(node => {
  const name = node.class ?? node.getAttribute("class");
  if (name === "gap-row") return [attribute(node, "title"), ...node.all("gap-name").map(value => value.textContent)];
  return /^(diff|split)-row/.test(name) ? [Number(node.all("new-number")[0].textContent || node.all("old-number")[0].textContent)] : [];
});

test("each gap has its icons with full names, and its number as a title", () => {
  for (const split of [false, true]) {
    const root = new Node(1, "main");
    showContext(gapped(), undefined, root, { split });
    assert.deepEqual(order(root), ["40 unchanged lines", ...split ? [41] : [41, 41], "39 unchanged lines", ...split ? [81] : [81, 81], "619 unchanged lines"]);
    const found = buttonsOf(root);
    assert.deepEqual(found.map(([, name]) => name), [
      "Show 20 more unchanged lines above line 41, 40 hidden",
      "Show 20 more unchanged lines below line 41, 39 hidden", "Show 20 more unchanged lines above line 81, 39 hidden",
      "Show 100 more unchanged lines below line 81, 619 hidden",
    ]);
    const [up, down] = found.map(([icon]) => icon);
    assert.ok(up && down && up !== down);
    assert.deepEqual(found.map(([icon]) => icon), [up, down, up, down]);
    assert.equal(root.all("gap-row").map(row => row.textContent).join(""), "", "no text without a name");
    // 20 lines or fewer: one icon for all of them.
    showContext(gapped({ rest: 20, hunks: [changeAt(21), changeAt(43)] }), undefined, root, { split });
    assert.deepEqual(buttonsOf(root).map(([icon, name]) => [icon !== up && icon !== down, name]), [
      [true, "Show all 20 unchanged lines, 1 to 20"], [false, "Show 20 more unchanged lines below line 21, 21 hidden"], [false, "Show 20 more unchanged lines above line 43, 21 hidden"], [true, "Show all 20 unchanged lines, 44 to 63"]]);
    showContext(gapped({ total: 9 }), undefined, root, { split });
    assert.equal(root.all("gap-row").length, 2, "nothing after the last loaded hunk");
    showContext(gapped(), undefined, root, { split, allowed: false });
    assert.deepEqual(root.all("gap-row").map(row => row.textContent), ["40 unchanged lines", "39 unchanged lines", "619 unchanged lines"], "text without the scope");
    assert.equal(root.all("gap-buttons").length + root.all("gap-button").length, 0);
    showContext(gapped({ rest: 1 }), undefined, root, { split });
    assert.equal(order(root).at(-1), "1 unchanged line");
    assert.equal(buttonsOf(root).at(-1)[1], "Show unchanged line 82");
  }
});

test("a wait disables every button, and a failure removes those of its gap", () => {
  const root = new Node(1, "main");
  showContext(gapped(), undefined, root, { wait: 40 });
  const disabled = () => root.all("gap-button").map(button => String(attribute(button, "aria-disabled")));
  assert.deepEqual(new Set(disabled()), new Set(["true"]));
  assert.ok(root.all("gap-note").length === 3 && root.all("gap-note").every(note => /Wait up to 40 seconds/.test(note.textContent)));
  showContext(gapped(), undefined, root);
  assert.deepEqual(new Set(disabled()), new Set(["false"]));
  assert.equal(root.all("gap-note").length, 0);
  showContext(gapped(), failLines(undefined, 42, "limit"), root);
  assert.equal(root.all("gap-row")[1].all("gap-button").length, 0);
  assert.match(root.all("gap-note")[0].textContent, /cannot be shown/);
  assert.equal(root.all("gap-button").length, 2);
});

test("shown lines stand in their place, and a closed gap has no row", () => {
  const detail = gapped({ rest: 0 });
  for (const split of [false, true]) {
    const root = new Node(1, "main");
    const changed = at => split ? [at] : [at, at];
    let context = addLines(undefined, 1, "end", lines(38, 3));
    context = addLines(context, 42, "start", lines(42, 2));
    showContext(detail, context, root, { split });
    assert.deepEqual(order(root), ["37 unchanged lines", 38, 39, 40, ...changed(41), 42, 43, "37 unchanged lines", ...changed(81)]);
    context = addLines(context, 42, "end", lines(60, 21));
    context = addLines(context, 42, "start", lines(44, 16));
    created = [];
    showContext(detail, context, root, { split });
    assert.deepEqual(order(root), ["37 unchanged lines", 38, 39, 40, ...changed(41), ...lines(42, 39).map(row => row.new), ...changed(81)]);
    if (!split) assert.equal(created.length, 37, "only the new lines are rendered");
  }
});

test("hostile text of shown lines is text", () => {
  const root = new Node(1, "main");
  const text = "<img src=x> \u202e \u0007 \\";
  showContext(gapped(), addLines(undefined, 1, "end", [line(40, { text })]), root);
  assert.equal(texts(root)[0], shownText(text));
  assert.deepEqual(elementsIn(root).slice(0, 2), ["hidden-char", "hidden-char"]);
});

test("a row names the function of its change without a label, also above the function", () => {
  const span = { start: 30, end: 60 };
  const outline = { functions: [{ change: "changed", name: "work", container: "impl A", old: span, new: span, deletions: 1, additions: 1 }], other: { deletions: 1, additions: 1 } };
  const rows = [line(38), line(39), line(40), line(41, { kind: "deletion", new: null }), line(41, { kind: "addition", old: null })];
  const detail = gapped({ outline, total: 7, hunks: [{ oldStart: 38, oldCount: 4, newStart: 38, newCount: 4, continues: false, rows }, changeAt(81)] });
  const inside = "work() impl A";
  for (const split of [false, true]) {
    const root = new Node(1, "main");
    const spans = [];
    const shown = (context, extra) => { showContext(detail, context, root, { split, span: (...call) => spans.push(call), ...extra }); return order(root).slice(0, 3); };
    assert.deepEqual(shown(), ["37 unchanged lines", inside, 38]);
    assert.equal(attribute(root.all("gap-name")[0], "title"), inside, "a name that is cut can be read");
    const [button] = root.all("whole-function");
    assert.deepEqual([button.localName, button.textContent, attribute(button, "aria-label")], ["button", "Show whole function", `Show whole function ${inside}`]);
    assert.deepEqual(shown(addLines(undefined, 1, "end", lines(31, 7))), ["30 unchanged lines", inside, 31]);
    assert.deepEqual(shown(addLines(undefined, 1, "end", lines(30, 8))), ["29 unchanged lines", inside, 30]);
    // The change is below, though the next line is before the function.
    assert.deepEqual(shown(addLines(undefined, 1, "end", lines(18, 20))), ["17 unchanged lines", inside, 18]);
    // Its last lines are in the next gap, whose row names nothing.
    assert.equal(root.all("whole-function").length, 1);
    assert.equal(root.all("diff-rows")[0].textContent.match(/Added|Removed|Modified/), null);
    shown(undefined, { wait: 3 });
    assert.equal(String(attribute(root.all("whole-function")[0], "aria-disabled")), "true");
  }
});

// US-048: the row of hidden lines has the buttons, the name and the note.
test("a row of hidden lines has its parts in order, and only other rows are rendered again", () => {
  const outline = { functions: [{ change: "changed", name: "work", container: "impl A", old: { start: 30, end: 90 }, new: { start: 30, end: 90 }, deletions: 2, additions: 2 }], other: { deletions: 0, additions: 0 } };
  const rows = [line(41), line(42, { kind: "deletion", new: null }), line(42, { kind: "addition", old: null }), line(43)];
  const detail = gapped({ outline, total: 6, hunks: [{ oldStart: 41, oldCount: 3, newStart: 41, newCount: 3, continues: false, rows }, changeAt(81)] });
  const root = new Node(1, "main");
  showContext(detail, undefined, root, { wait: 4 });
  const wanted = ["gap-buttons", "gap-button", "gap-name", "whole-function", "gap-note"];
  const parts = node => nodesOf(node).filter(node => node.nodeType === 1).map(child => child.class ?? child.getAttribute("class")).filter(name => wanted.includes(name));
  assert.deepEqual(parts(root.all("gap-row")[0]), wanted);
  assert.equal(attribute(root.all("gap-row")[0], "data-function"), "0");
  created = [];
  showContext(detail, addLines(undefined, 1, "end", lines(21, 20)), root);
  assert.equal(created.length, 20, "only the new lines");
});

// US-050: a file as one card.
const file = (id, name) => ({ id, change: "modified", oldPath: Buffer.from(name).toString("hex"), newPath: Buffer.from(name).toString("hex"), oldMode: "100644", newMode: "100644", closed: null });
const card = (id, name, detail, extra = {}) => h(FileDetail, { file: file(id, name), shown: detail && { fileId: id, generation: 1, detail }, collapsed: false, fold() {}, loading: false, load() {}, more() {}, show() {}, span() {}, allowed: true, split: false, ...extra });
const attributes = (root, name) => nodesOf(root).filter(node => node.nodeType === 1).map(node => node.getAttribute(name) ?? (name === "id" ? node.id : undefined)).filter(Boolean);
const paged = () => joinPage(undefined, page(0, 5, [row("context", "s")]));

test("two cards in one document have no ID twice, and each names its own parts", () => {
  const root = new Node(1, "main");
  render(h("div", {}, card("f1", "a.ts", paged()), card("f2", "b.ts", paged())), root);
  const ids = attributes(root, "id");
  assert.equal(new Set(ids).size, ids.length, JSON.stringify(ids));
  const cards = root.all("card");
  assert.equal(cards.length, 2);
  for (const [at, name] of ["a.ts", "b.ts"].entries()) {
    const [fold] = cards[at].all("fold");
    assert.deepEqual([attribute(fold, "aria-label"), String(attribute(fold, "aria-expanded"))], [`Collapse ${name}`, "true"]);
    const [more] = cards[at].all("show-more");
    assert.deepEqual(attributes(cards[at], "id"), [attribute(more, "aria-describedby")]);
    assert.equal(cards[at].all("rows-shown").length, 1);
  }
});

// US-053: all hidden lines of a file.
test("the header offers the hidden lines of a file while there are some that can be shown", () => {
  const root = new Node(1, "main");
  const offered = (detail, context, extra) => {
    render(card("f1", "src/a.ts", detail, { shown: { fileId: "f1", generation: 1, detail, context }, ...extra }), root);
    return root.all("expand").map(button => [button.localName, attribute(button, "aria-label"), attribute(button, "title"), String(attribute(button, "aria-disabled")), button.childNodes[0].localName]);
  };
  const name = "Show all unchanged lines of src/a.ts";
  const button = disabled => [["button", name, name, String(disabled), "svg"]];
  assert.deepEqual(offered(gapped()), button(false));
  assert.deepEqual(root.all("detail-bar")[0].childNodes.map(node => node.localName), ["button", "span", "h2", "button"], "after the path");
  assert.deepEqual([offered(gapped(), undefined, { loading: true }), offered(gapped(), undefined, { wait: 3 })], [button(true), button(true)]);
  assert.deepEqual(offered(gapped(), undefined, { allowed: false }), []);
  assert.deepEqual(offered(gapped(), undefined, { collapsed: true }), [], "nothing would be seen of it");
  let context = failLines(failLines(undefined, 1, "limit"), 42, "limit");
  assert.deepEqual(offered(gapped(), context), button(false));
  assert.deepEqual(offered(gapped({ rest: 0 }), context), [], "gaps that failed do not count");
  context = addLines(addLines(undefined, 1, "end", lines(1, 40)), 42, "end", lines(42, 39));
  assert.deepEqual(offered(gapped({ rest: 0 }), context), [], "nothing is hidden");
  for (const detail of [{ kind: "metadata" }, { kind: "unavailable", reason: "limit" }, joinPage(undefined, { ...page(0, 0, []), hunks: [] })]) assert.deepEqual(offered(detail), []);
});

test("a collapsed card keeps what it has, hidden below its header", () => {
  const root = new Node(1, "main");
  render(card("f1", "a.ts", paged(), { collapsed: true }), root);
  const [fold] = root.all("fold");
  assert.deepEqual([attribute(fold, "aria-label"), String(attribute(fold, "aria-expanded"))], ["Expand a.ts", "false"]);
  const [body] = root.all("card-body");
  assert.notEqual(attribute(body, "hidden"), null);
  assert.equal(body.all("diff-row").length, 1);
  render(card("f1", "a.ts", paged()), root);
  assert.equal(root.all("card-body")[0].getAttribute("hidden"), null);
});

test("of more than 6 functions the first 5 are shown, and `Other` stays last", () => {
  const range = { start: 1, count: 1 };
  const outline = (count, other) => ({ functions: Array.from({ length: count }, (_, index) => ({ name: `f${index + 1}`, container: "", change: "changed", old: range, new: range, additions: 1, deletions: 1 })), other: { additions: other, deletions: 0 } });
  for (const [count, other, expected] of [[6, 1, [1, 2, 3, 4, 5, 6, "Other"]], [6, 0, [1, 2, 3, 4, 5, 6]], [7, 1, [1, 2, 3, 4, 5, "Show all 7 functions", "Other"]], [7, 0, [1, 2, 3, 4, 5, "Show all 7 functions"]], [1, 0, [1]]]) {
    const root = new Node(1, "main");
    show(joinPage(undefined, { ...page(0, 1, [row("context", "s")]), outline: outline(count, other) }), root);
    const items = root.all("function-list")[0].childNodes.map(item => {
      const [name] = item.all("function-name");
      return name ? Number(name.textContent.slice(1, -2)) : item.all("all-functions").length ? item.textContent : "Other";
    });
    assert.deepEqual(items, expected, `${count} functions, other ${other}`);
  }
});

// US-052: all files in one panel.
test("a card is named by its path, also before it is loaded, and says that it loads", () => {
  const root = new Node(1, "main");
  render(card("f1", "src/a.ts"), root);
  const [shown] = root.all("card");
  assert.deepEqual([attribute(shown, "aria-label"), attribute(shown, "data-file-id"), root.all("file-path")[0].textContent], ["src/a.ts", "f1", "src/a.ts"]);
  assert.equal(root.all("detail-content")[0].textContent, "Loading…");
  render(card("f1", "src/a.ts", paged()), root);
  assert.equal(root.all("loading").length, 0);
  assert.equal(root.all("diff-row").length, 1);
});

test("the place of a file whose detail is short is lower", () => {
  for (const [change, short] of [[{}, false], [{ change: "added", oldPath: null, oldMode: null }, false], [{ closed: "lockfile" }, true], [{ closed: "large" }, true], [{ change: "mode-changed" }, true],
    [{ change: "type-changed" }, true], [{ oldMode: "120000", newMode: "120000" }, true], [{ change: "deleted", newPath: null, oldMode: "160000", newMode: null }, true]]) {
    const root = new Node(1, "main");
    render(card("f1", "a.ts", undefined, { file: { ...file("f1", "a.ts"), ...change } }), root);
    assert.equal(root.all("short").length, Number(short), JSON.stringify(change));
  }
});

test("a change in one file renders only its own card", () => {
  globalThis.ResizeObserver = class { observe() {} disconnect() {} };
  const files = Array.from({ length: 2000 }, (_, index) => file(`f${index + 1}`, `${index + 1}.ts`));
  const actions = { look() {}, touch() {}, fold() {}, load() {}, more() {}, show() {}, span() {} };
  const loaded = (...ids) => new Map(ids.map(id => [id, { fileId: id, generation: 1, detail: paged() }]));
  let rendered = [];
  const count = options.vnode;
  options.vnode = vnode => {
    if (vnode.type === "article") rendered.push(vnode.props["data-file-id"]);
    count?.(vnode);
  };
  try {
    const root = new Node(1, "main");
    const all = { files, details: loaded("f1", "f2"), collapsed: new Set(), busy: false, busyFile: undefined, split: false, allowed: true, wait: undefined, ...actions };
    const changed = change => { rendered = []; Object.assign(all, change); render(h(Cards, { ...all }), root); return rendered.sort().join(" "); };
    changed({});
    assert.equal(rendered.length, 2000);
    assert.equal(root.all("card").length, 2000);
    assert.equal(changed({}), "", "nothing changed");
    assert.equal(changed({ details: new Map([...all.details, ...loaded("f7")]) }), "f7", "a file is loaded");
    assert.equal(changed({ collapsed: new Set(["f9"]) }), "f9", "a file is collapsed");
    assert.equal(changed({ busyFile: "f2" }), "f2", "an action in one file");
    assert.equal(changed({ busyFile: undefined }), "f2");
    assert.equal(changed({ busy: true }), "f1 f2 f7", "no action is possible: only cards with buttons");
    assert.equal(changed({ busy: false }), "f1 f2 f7");
    assert.equal(changed({ wait: 5 }), "f1 f2 f7", "a wait");
    assert.equal(changed({ split: true }), "f1 f2 f7", "the other view");
  } finally { options.vnode = count; }
});

// US-073. The marks, the stop of the Tab key and the listener need real selectors,
// so tests/browser/review.mjs checks them.
test("line numbers are buttons only in a review, in both views", () => {
  const rows = [row("context", "same"), row("deletion", "a b c"), row("addition", "a b d")];
  const detail = joinPage(undefined, page(0, 3, rows));
  for (const split of [false, true]) {
    const plain = new Node(1, "main"), review = new Node(1, "main");
    show(detail, plain, { split });
    show(detail, review, { split, places: [] });
    const numbers = root => root.all("line-number").map(cell => cell.textContent);
    assert.deepEqual(numbers(review), numbers(plain));
    assert.equal(plain.all("line-button").length, 0);
    assert.ok(plain.all("line-number").every(cell => cell.childNodes.every(child => child.nodeType === 3)));
    const { old } = rows[1], { new: added } = rows[2];
    assert.deepEqual(review.all("line-button").map(button => button.getAttribute("aria-label")).sort(),
      [`Comment on old line ${rows[0].old}`, `Comment on new line ${rows[0].new}`, `Comment on old line ${old}`, `Comment on new line ${added}`].sort());
  }
});
