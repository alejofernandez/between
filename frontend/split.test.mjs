// US-038: where the loaded rows stand side by side. SR-23, SR-31; T-11, T-14.
import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ stdin: { contents: 'export * from "./src/split.ts"; export { blockParts } from "./src/parts.ts"; export { createMarker } from "./src/marks.ts"; export { joinPage } from "./src/contract.ts";', resolveDir: "." }, bundle: true, write: false, platform: "node", format: "esm" });
const { arrange, blockParts, createSplitLayout, createMarker, joinPage } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

let number = 0;
const row = (kind, text = kind) => { number++; return { kind, old: kind === "addition" ? null : number, new: kind === "deletion" ? null : number, text, ending: "lf", cut: null }; };
const del = text => row("deletion", text);
const add = text => row("addition", text);
const same = text => row("context", text);

// Every choice of ordered pairs of `old` deleted and `next` added lines.
function* matchings(old, next, i = 0, j = 0) {
  yield [];
  for (let a = i; a < old; a++) for (let b = j; b < next; b++) for (const rest of matchings(old, next, a + 1, b + 1)) yield [[a, b], ...rest];
}

// Checks one arrangement by the rules of the brief, without repeating how it was made.
function follows(block, pairs, places, name) {
  const old = block.flatMap((entry, i) => entry.kind === "deletion" ? [i] : []);
  const next = block.flatMap((entry, i) => entry.kind === "addition" ? [i] : []);
  const sides = ["old", "new"].map(side => places.map(place => place[side]));
  assert.deepEqual(sides[0].filter(i => i !== undefined), old, `${name}: every deleted row once, in order`);
  assert.deepEqual(sides[1].filter(i => i !== undefined), next, `${name}: every added row once, in order`);
  const paired = (pairs ?? []).map(([a, b]) => {
    const at = sides[0].indexOf(old[a]);
    assert.equal(sides[1][at], next[b], `${name}: a pair is in one row`);
    return at;
  });
  // Between two pairs, both sides are filled from the top: a side that has had
  // an empty cell has no line until the next pair.
  const ended = [false, false];
  places.forEach((place, at) => {
    assert.ok(place.old !== undefined || place.new !== undefined, `${name}: no row without a line`);
    if (paired.includes(at)) { ended.fill(false); return; }
    for (const [side, key] of ["old", "new"].entries()) {
      if (place[key] === undefined) ended[side] = true;
      else assert.ok(!ended[side], `${name}: an empty cell where a line could be`);
    }
    // And a pair ends both sides of the lines before it.
  });
}

test("generated blocks of every shape follow the layout rules", () => {
  let checked = 0;
  for (let length = 1; length <= 7; length++) {
    for (let kinds = 0; kinds < 1 << length; kinds++) {
      const block = Array.from({ length }, (_, i) => (kinds >> i) & 1 ? add() : del());
      const added = block.filter(entry => entry.kind === "addition").length;
      const name = block.map(entry => entry.kind === "addition" ? "+" : "-").join("");
      follows(block, undefined, arrange(block, undefined), `${name} incomplete`);
      for (const pairs of matchings(length - added, added)) {
        follows(block, pairs, arrange(block, pairs), `${name} ${JSON.stringify(pairs)}`);
        checked++;
      }
    }
  }
  assert.ok(checked > 1000);
});

// US-049: a part can now be one line. A line with rows of two parts would show
// them in another order than the unified view.
test("no line of generated blocks has rows of two parts", () => {
  let seed = 7;
  const random = limit => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; return (seed >>> 0) % limit; };
  let short = 0;
  for (let run = 0; run < 20000; run++) {
    const lines = [random(run % 2 ? 4 : 10), random(10)];
    const text = () => random(8) === 0 ? "}" : "word";
    const block = lines.flatMap((length, side) => Array.from({ length }, (_, i) => ({ ...(side ? add : del)(text()), ...side ? { new: i + 1 } : { old: i + 1 } })));
    if (block.length === 0) continue;
    const pairs = [];
    for (let a = random(2), b = random(4); a < lines[0] && b < lines[1]; a += 1 + (random(4) === 0), b += 1 + (random(3) === 0 ? random(4) : 0)) pairs.push([a, b]);
    // Short functions anywhere on each side.
    const functions = lines.flatMap((length, side) => {
      const found = [];
      for (let start = 1 + random(3); start <= length; start += 2 + random(3)) {
        const span = { start, end: start + random(2) };
        found.push({ change: side ? "added" : "removed", old: side ? null : span, new: side ? span : null });
      }
      return found;
    });
    const parts = blockParts(block, pairs, functions);
    const part = new Map(parts.flatMap(({ rows }, at) => rows.map(row => [row, at])));
    const order = arrange(block, pairs).map(place => {
      const found = new Set([place.old, place.new].filter(row => row !== undefined).map(row => part.get(row)));
      assert.equal(found.size, 1, `run ${run}`);
      return [...found][0];
    });
    assert.deepEqual(order, [...order].sort((a, b) => a - b), `run ${run}: the parts follow each other`);
    if (parts.length > blockParts(block, pairs).length) short++;
  }
  assert.ok(short > 150, `${short} blocks with parts for a function`);
});

test("a block of one kind stays on its side at any length", () => {
  for (const [side, make] of [["old", del], ["new", add]]) {
    for (const length of [1, 3, 4, 50]) {
      const block = Array.from({ length }, () => make());
      assert.deepEqual(arrange(block, []), block.map((_, i) => ({ old: undefined, new: undefined, [side]: i })));
    }
  }
});

const page = (after, total, hunks) => ({ kind: "text", total, after, outline: null, rest: 0, hunks: hunks.map(([continues, rows]) => ({ continues, rows, oldStart: 1, oldCount: 1, newStart: 1, newCount: 1 })) });

// The layout of all loaded rows, as text.
function shown(units) {
  return units.map(hunk => hunk.flatMap(unit => [...unit.lines.map(line => {
    const cell = value => value ? `${value.row.text}${(value.marks ?? []).map(([a, b]) => `[${value.row.text.slice(a, b)}]`).join("")}` : "";
    return line.full ? `full ${cell(line.full)}` : `${cell(line.old)} | ${cell(line.new)}`;
  })]));
}
function load(pages, whole = false) {
  const marker = createMarker(), layout = createSplitLayout();
  let detail, units;
  for (const next of pages) {
    detail = joinPage(detail, next);
    units = layout(detail, marker(detail), marker.pairs, whole);
  }
  return units;
}

const first = [same("top"), del("one two three"), del("red green blue"), add("one two four"), add("red green gray"), same("middle"),
  del("gone a"), del("gone b"), del("gone c"), del("gone d"), same("then"), add("new a"), same("after"),
  add("total = price * count;"), add("// rounding"), del("total = price * quantity;")];
const second = [add("w"), add("x"), add("y"), add("z")];
const all = [...first, ...second];
const expected = [["top | top", "one two three[three] | one two four[four]", "red green blue[blue] | red green gray[gray]", "middle | middle",
  "gone a | ", "gone b | ", "gone c | ", "gone d | ", "then | then", " | new a", "after | after",
  "total = price * quantity;[quantity] | total = price * count;[count]", " | // rounding"],
[" | w", " | x", " | y", " | z"]];
// The pages of `all` with a boundary before row `split`. The first hunk ends after `first`.
function pages(split) {
  const hunks = [[false, first], [false, second]];
  if (split === 0 || split === all.length) return [page(0, all.length, hunks)];
  if (split === first.length) return [page(0, all.length, [hunks[0]]), page(split, all.length, [hunks[1]])];
  return split < first.length ?
    [page(0, all.length, [[false, first.slice(0, split)]]), page(split, all.length, [[true, first.slice(split)], hunks[1]])] :
    [page(0, all.length, [hunks[0], [false, second.slice(0, split - first.length)]]), page(split, all.length, [[true, second.slice(split - first.length)]])];
}

test("the same layout for every position of a page boundary", () => {
  for (let split = 0; split <= all.length; split++) assert.deepEqual(shown(load(pages(split))), expected, `split at ${split}`);
  const single = all.map((entry, index) => page(index, all.length, [[index !== 0 && index !== first.length, [entry]]]));
  assert.deepEqual(shown(load(single)), expected, "one row on each page");
});

test("an incomplete block fills both sides from the top until it is complete", () => {
  const block = [same("top"), del("alpha beta"), del("one two three"), add("one two four"), add("a"), add("b")];
  const waiting = page(0, 9, [[false, block]]);
  assert.deepEqual(shown(load([waiting])), [["top | top", "alpha beta | one two four", "one two three | a", " | b"]]);
  assert.deepEqual(shown(load([waiting, page(6, 9, [[true, [same("end"), same("e2"), same("e3")]]])]))[0].slice(0, 5),
    ["top | top", "alpha beta | ", "one two three[three] | one two four[four]", " | a", " | b"]);
  // One kind has the same layout before and after it is complete.
  const added = [same("top"), add("a"), add("b"), add("c"), add("d")];
  assert.deepEqual(shown(load([page(0, 6, [[false, added]])])), [["top | top", " | a", " | b", " | c", " | d"]]);
  assert.deepEqual(shown(load([page(0, 5, [[false, added]])])), [["top | top", " | a", " | b", " | c", " | d"]]);
});

test("an added or deleted file uses the full width, one unit for each page", () => {
  for (const make of [add, del]) {
    const rows = [make("a"), make("b"), make("c"), make("d"), make("e")];
    const one = page(0, 5, [[false, rows.slice(0, 2)]]);
    const two = page(2, 5, [[true, rows.slice(2)]]);
    assert.deepEqual(shown(load([one], true)), [["full a", "full b"]]);
    const marker = createMarker(), layout = createSplitLayout();
    let detail = joinPage(undefined, one);
    const [[before]] = layout(detail, marker(detail), marker.pairs, true);
    detail = joinPage(detail, two);
    const units = layout(detail, marker(detail), marker.pairs, true);
    assert.deepEqual(shown(units), [["full a", "full b", "full c", "full d", "full e"]]);
    assert.equal(units[0][0], before, "the unit of the first page stays");
  }
});

test("a page keeps every unit except those of the block that was incomplete", () => {
  const marker = createMarker(), layout = createSplitLayout();
  let detail, earlier = [], received = 0;
  const loadRows = rows => {
    detail = joinPage(detail, page(received, 12, [[received > 0, rows]]));
    received += rows.length;
    const units = layout(detail, marker(detail), marker.pairs, false)[0];
    const kept = earlier.map(unit => units.includes(unit));
    earlier = units;
    return kept;
  };
  loadRows([same("s"), del("a b"), add("a c"), same("t"), del("one two")]);
  assert.deepEqual(loadRows([add("one three")]), [true, true, true, false]);
  assert.deepEqual(loadRows([same("u")]), [true, true, true, false]);
  assert.deepEqual(loadRows([del("x")]), [true, true, true, true, true]);
});

// The pages of the marking test of US-037, a page of tiny blocks, and a block of
// all other rows that the last page completes. The time is for this machine.
test("the worst page that the limits allow is laid out in under 100 ms with its marks", () => {
  let seed = 5;
  const random = limit => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; return (seed >>> 0) % limit; };
  const time = (name, pages, whole = false) => {
    const times = [];
    for (let run = 0; run < 3; run++) {
      const marker = createMarker(), layout = createSplitLayout();
      let detail;
      for (const next of pages.slice(0, -1)) detail = joinPage(detail, next);
      if (detail) layout(detail, marker(detail), marker.pairs, whole);
      detail = joinPage(detail, pages.at(-1));
      const start = performance.now();
      const units = layout(detail, marker(detail), marker.pairs, whole);
      times.push(performance.now() - start);
      assert.ok(units.length > 0);
    }
    console.log(`# ${name}: ${times.map(Math.round).join(", ")} ms`);
    assert.ok(Math.min(...times) < 100, `${name}: ${times.map(Math.round).join(", ")} ms`);
  };
  for (const length of [200, 256]) {
    const text = () => Array.from({ length }, () => "+-*/"[random(4)]).join("");
    const block = () => [...Array.from({ length: 64 }, () => del(text())), ...Array.from({ length: 64 }, () => add(text())), same("")];
    const one = [same(""), ...block().slice(0, -1)];
    const two = [same("")];
    for (let bytes = 0; bytes + 128 * length <= 256 * 1024; bytes += 128 * length) two.push(...block());
    time(`full blocks of ${length}`, [page(0, one.length + two.length, [[false, one]]), page(one.length, one.length + two.length, [[true, two]])]);
  }
  const tiny = Array.from({ length: 2048 }, (_, i) => i % 3 === 0 ? same("s") : i % 3 === 1 ? del("aa bb") : add("aa cc"));
  time("2,048 rows of tiny blocks", [page(0, 2048, [[false, tiny]])]);
  // Every row that one diff can have, in one block of one kind, and of both.
  for (const [name, make] of [["additions", () => add("")], ["both kinds", i => i < 131072 ? del("") : add("")]]) {
    const pages = [];
    for (let after = 0; after < 262144; after += 2048) pages.push(page(after, 262144, [[after > 0, Array.from({ length: 2048 }, (_, i) => make(after + i))]]));
    time(`262,144 rows of ${name}`, pages);
  }
});
