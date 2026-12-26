// US-037: the rendered rows, with Preact and a minimal stand-in for the DOM.
// SR-23, SR-31; T-11, T-14.
import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ stdin: { contents: 'export * from "./src/text-diff.tsx"; export * from "./src/contract.ts"; export { h, render, options } from "preact";', resolveDir: "." }, bundle: true, write: false, platform: "node", format: "esm" });
const { TextDiff, joinPage, displayText, h, render, options } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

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
  contains(node) { return node === this || this.childNodes.some(child => child.contains(node)); }
  // Elements with this class, at any depth.
  all(name) { return this.childNodes.flatMap(child => [...((child.class ?? child.getAttribute?.("class") ?? child.className ?? "").split(" ").includes(name) ? [child] : []), ...child.all(name)]); }
}
globalThis.document = {
  createElement: name => new Node(1, name),
  createElementNS: (_, name) => new Node(1, name),
  createTextNode: data => new Node(3, "#text", data),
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
const page = (after, total, rows, continues = false) => ({ kind: "text", total, after, hunks: [{ continues, rows, oldStart: 1, oldCount: 1, newStart: 1, newCount: 1 }] });
const show = (detail, root) => render(h(TextDiff, { detail, loading: false, more() {} }), root);
const texts = root => root.all("line-text").map(cell => cell.textContent);
const marks = root => root.all("mark").map(span => { assert.equal(span.localName, "span"); return span.textContent; });

test("hostile characters and markup are shown as before, inside and outside marks", () => {
  const hostile = ["<img src=x>", "\u202e", "\u2066", "\u0007", "\u001b", "\t", "\\", "\u2028", "\u200d", "\ufeff", "\u0085", "\ud800", "\udc00", "🚀", "&amp;"];
  const rows = [];
  for (const value of hostile) rows.push(row("deletion", `keep <b>bold</b> ${value} old${value} tail`), row("addition", `keep <b>bold</b> ${value}${value} new tail ${value}`), row("context", value));
  const root = new Node(1, "main");
  show(joinPage(undefined, page(0, rows.length, rows)), root);
  assert.deepEqual(texts(root), rows.map(entry => displayText(entry.text)));
  const shown = marks(root);
  assert.ok(shown.some(text => text.includes("\\u{202e}")), "a mark with a bidi control");
  assert.ok(shown.some(text => text.includes("\\\\")), "a mark with a backslash");
  assert.ok(shown.every(text => !/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u.test(text)), "no raw control inside a mark");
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
