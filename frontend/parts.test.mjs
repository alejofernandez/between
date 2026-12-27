// US-047: an edited line stays next to its new version. SR-23.
import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ stdin: { contents: 'export * from "./src/parts.ts"; export { createMarker } from "./src/marks.ts"; export { joinPage } from "./src/contract.ts";', resolveDir: "." }, bundle: true, write: false, platform: "node", format: "esm" });
const { blockParts, createUnifiedLayout, createMarker, joinPage } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

let number = 0;
const row = (kind, text) => { number++; return { kind, old: kind === "addition" ? null : number, new: kind === "deletion" ? null : number, text, ending: "lf", cut: null }; };
const del = text => row("deletion", text);
const add = text => row("addition", text);
const same = text => row("context", text);

// A block with `removed` deletions and then `added` additions, as the backend
// sends it, and the order of its parts as rows such as `-0 +0 +1 | -1 +2`.
function shape(removed, added, pairs, text = () => "word") {
  const block = [...Array.from({ length: removed }, (_, i) => del(text("-", i))), ...Array.from({ length: added }, (_, i) => add(text("+", i)))];
  return blockParts(block, pairs).map(part => part.rows.map(i => i < removed ? `-${i}` : `+${i - removed}`).join(" ")).join(" | ");
}
const whole = (removed, added) => [...Array.from({ length: removed }, (_, i) => `-${i}`), ...Array.from({ length: added }, (_, i) => `+${i}`)].join(" ");

test("a gap of 3 lines of one kind is its own part, and one of 2 lines is not", () => {
  // Before the anchor, added and removed.
  assert.equal(shape(1, 3, [[0, 2]]), whole(1, 3));
  assert.equal(shape(1, 4, [[0, 3]]), "+0 +1 +2 | -0 +3");
  assert.equal(shape(3, 1, [[2, 0]]), whole(3, 1));
  assert.equal(shape(4, 1, [[3, 0]]), "-0 -1 -2 | -3 +0");
  // After it.
  assert.equal(shape(1, 3, [[0, 0]]), whole(1, 3));
  assert.equal(shape(1, 4, [[0, 0]]), "-0 +0 | +1 +2 +3");
  assert.equal(shape(3, 1, [[0, 0]]), whole(3, 1));
  assert.equal(shape(4, 1, [[0, 0]]), "-0 +0 | -1 -2 -3");
  // Between two.
  assert.equal(shape(2, 4, [[0, 0], [1, 3]]), whole(2, 4));
  assert.equal(shape(2, 5, [[0, 0], [1, 4]]), "-0 +0 | +1 +2 +3 | -1 +4");
  assert.equal(shape(4, 2, [[0, 0], [3, 1]]), whole(4, 2));
  assert.equal(shape(5, 2, [[0, 0], [4, 1]]), "-0 +0 | -1 -2 -3 | -4 +1");
  // Small gaps stay with the anchors around them, as one run of edits.
  assert.equal(shape(2, 6, [[0, 3], [1, 5]]), "+0 +1 +2 | -0 -1 +3 +4 +5");
  assert.equal(shape(4, 4, [[0, 0], [1, 1], [2, 2], [3, 3]]), whole(4, 4));
});

test("a block with a mixed gap, without an anchor or with one kind stays as received", () => {
  // A mixed gap before, between and after.
  assert.equal(shape(2, 5, [[1, 4]]), whole(2, 5));
  assert.equal(shape(3, 6, [[0, 3], [2, 5]]), whole(3, 6));
  assert.equal(shape(2, 5, [[0, 3]]), whole(2, 5));
  assert.equal(shape(4, 6, []), whole(4, 6));
  assert.equal(shape(4, 6, undefined), whole(4, 6));
  assert.equal(shape(0, 9, []), whole(0, 9));
  assert.equal(shape(9, 0, []), whole(9, 0));
  // A pair without a letter or digit is no anchor, on either side.
  for (const side of ["-", "+"]) assert.equal(shape(1, 4, [[0, 3]], kind => kind === side ? "  });" : "word"), whole(1, 4));
  // It is then a line without a pair, so this gap is mixed.
  assert.equal(shape(2, 5, [[0, 3], [1, 4]], (kind, i) => (kind === "-" && i === 1) || (kind === "+" && i === 4) ? "}" : "word"), whole(2, 5));
  // A digit or a letter of another script makes an anchor.
  for (const text of ["7", "é", "ж"]) assert.equal(shape(1, 4, [[0, 3]], () => text), "+0 +1 +2 | -0 +3");
  // Without a run of 3 there is no part to sort, so another order stays.
  assert.deepEqual(blockParts([add("word"), del("word")], [[0, 0]]).map(part => part.rows), [[0, 1]]);
});

test("a part says whether it has both kinds", () => {
  const block = [del("word"), add("a"), add("b"), add("c"), add("word")];
  assert.deepEqual(blockParts(block, [[0, 3]]).map(part => part.mixed), [false, true]);
  assert.deepEqual(blockParts(block, undefined).map(part => part.mixed), [true]);
  assert.deepEqual(blockParts(block.slice(1), []).map(part => part.mixed), [false]);
});

// US-049. A function of the outline by its lines on one side.
const added = (from, to) => ({ change: "added", old: null, new: { start: from, end: to } });
const removed = (from, to) => ({ change: "removed", old: { start: from, end: to }, new: null });
// `shape`, for lines numbered from 1 on each side.
function divided(dels, adds, pairs, functions) {
  const block = [...Array.from({ length: dels }, (_, i) => ({ ...del("word"), old: i + 1 })), ...Array.from({ length: adds }, (_, i) => ({ ...add("word"), new: i + 1 }))];
  return blockParts(block, pairs, functions).map(part => part.rows.map(i => i < dels ? `-${i}` : `+${i - dels}`).join(" ")).join(" | ");
}

test("a whole added or removed function is its own part at any length", () => {
  // 1 and 2 added lines, before, between and after the anchors. Lines 1 and 2
  // of a side are the positions 0 and 1.
  assert.equal(divided(1, 2, [[0, 1]], [added(1, 1)]), "+0 | -0 +1");
  assert.equal(divided(1, 3, [[0, 2]], [added(1, 2)]), "+0 +1 | -0 +2");
  assert.equal(divided(2, 3, [[0, 0], [1, 2]], [added(2, 2)]), "-0 +0 | +1 | -1 +2");
  assert.equal(divided(2, 4, [[0, 0], [1, 3]], [added(2, 3)]), "-0 +0 | +1 +2 | -1 +3");
  assert.equal(divided(1, 2, [[0, 0]], [added(2, 2)]), "-0 +0 | +1");
  assert.equal(divided(1, 3, [[0, 0]], [added(2, 3)]), "-0 +0 | +1 +2");
  // And removed lines.
  assert.equal(divided(2, 1, [[1, 0]], [removed(1, 1)]), "-0 | -1 +0");
  assert.equal(divided(3, 1, [[2, 0]], [removed(1, 2)]), "-0 -1 | -2 +0");
  assert.equal(divided(3, 2, [[0, 0], [2, 1]], [removed(2, 2)]), "-0 +0 | -1 | -2 +1");
  assert.equal(divided(4, 2, [[0, 0], [3, 1]], [removed(2, 3)]), "-0 +0 | -1 -2 | -3 +1");
  assert.equal(divided(2, 1, [[0, 0]], [removed(2, 2)]), "-0 +0 | -1");
  assert.equal(divided(3, 1, [[0, 0]], [removed(2, 3)]), "-0 +0 | -1 -2");
  // A comment above belongs to the function, so both lines are in its range.
  assert.equal(divided(1, 3, [[0, 2]], [added(1, 2), added(9, 9)]), "+0 +1 | -0 +2");
});

test("only a whole added or removed function makes a short gap its own part", () => {
  const all = (dels, adds, pairs, functions, why) => assert.equal(divided(dels, adds, pairs, functions), whole(dels, adds), why);
  all(1, 2, [[0, 1]], undefined, "no outline");
  all(1, 2, [[0, 1]], [], "no function");
  all(1, 2, [[0, 1]], [added(1, 2)], "it ends after the gap");
  all(1, 3, [[0, 0]], [added(1, 2)], "it begins before the gap, at the anchor");
  all(3, 1, [[0, 0]], [removed(1, 2)], "the same on the old side");
  all(1, 2, [[0, 1]], [added(2, 2)], "it is the anchor");
  all(1, 2, [[0, 1]], [removed(1, 1)], "the gap has only new lines");
  all(2, 1, [[1, 0]], [added(1, 1)], "the gap has only old lines");
  all(1, 2, [[0, 1]], [{ change: "changed", old: { start: 1, end: 1 }, new: { start: 1, end: 1 } }], "a changed function");
  all(2, 1, [[1, 0]], [{ change: "changed", old: { start: 1, end: 1 }, new: { start: 1, end: 1 } }], "a changed function in a gap of old lines");
  // A mixed gap still keeps the whole block.
  all(2, 3, [[1, 2]], [added(1, 1)], "a mixed gap");
  all(1, 2, [], [added(1, 1)], "no anchor");
});

// The parts by the rules of the brief, decided in another way than the viewer:
// each row is counted into the gap or the anchor where it stands.
function expectedParts(block, pairs, functions = []) {
  const old = block.flatMap((entry, i) => entry.kind === "deletion" ? [i] : []);
  const next = block.flatMap((entry, i) => entry.kind === "addition" ? [i] : []);
  const word = /[\p{L}\p{Nd}]/u;
  const anchors = pairs.map(([a, b]) => [old[a], next[b]]).filter(([a, b]) => word.test(block[a].text) && word.test(block[b].text));
  // Position 2n is the gap after n anchors, and 2n + 1 the anchor after it.
  const stands = block.map((entry, i) => {
    const side = entry.kind === "deletion" ? 0 : 1;
    const anchor = anchors.findIndex(pair => pair[side] === i);
    return anchor >= 0 ? 2 * anchor + 1 : 2 * anchors.filter(pair => pair[side] < i).length;
  });
  const gaps = Array.from({ length: anchors.length + 1 }, (_, n) => block.filter((_, i) => stands[i] === 2 * n));
  const received = block.map((_, i) => i);
  // A gap stands alone by its length, or by the lines of one added or removed
  // function, all of which it has.
  const alone = gap => gap.length >= 3 || functions.some(({ change, old, new: next }) => {
    if (change === "changed") return false;
    const [span, side] = change === "added" ? [next, "new"] : [old, "old"];
    return Array.from({ length: span.end - span.start + 1 }, (_, i) => span.start + i).every(line => gap.some(entry => entry[side] === line));
  });
  if (anchors.length === 0 || gaps.some(gap => new Set(gap.map(entry => entry.kind)).size === 2) || !gaps.some(alone)) return [received];
  const parts = [[]];
  for (let at = 0; at <= 2 * anchors.length; at++) {
    const here = received.filter(i => stands[i] === at);
    if (at % 2 === 0 && alone(here.map(i => block[i]))) parts.push(here, []);
    else parts.at(-1).push(...here);
  }
  return parts.filter(part => part.length).map(part => [...part].sort((a, b) => (block[a].kind === "addition") - (block[b].kind === "addition") || a - b));
}

// Functions that do not overlap, anywhere in the lines of one block, numbered
// from 1 on each side.
function generated(block, random) {
  const functions = [];
  for (const [kind, change, side] of [["deletion", "removed", "old"], ["addition", "added", "new"]]) {
    let line = 0;
    const lines = block.filter(entry => entry.kind === kind);
    for (const entry of lines) entry[side] = ++line;
    for (let start = 1 + random(3); start <= line; start += 1 + random(3)) {
      const end = start + random(3);
      functions.push({ change: random(5) === 0 ? "changed" : change, old: side === "old" ? { start, end } : null, new: side === "new" ? { start, end } : null });
      start = end;
    }
  }
  return functions;
}

test("generated blocks keep every row and the order of each kind", () => {
  let seed = 11;
  const random = limit => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; return (seed >>> 0) % limit; };
  let longer = 0;
  let shorter = 0;
  for (let run = 0; run < 20000; run++) {
    // Mostly one side much longer than the other, so that there are pure gaps.
    const removed = random(run % 2 ? 4 : 12), added = random(12);
    const text = () => random(8) === 0 ? "}" : "word";
    const block = [...Array.from({ length: removed }, () => del(text())), ...Array.from({ length: added }, () => add(text()))];
    if (block.length === 0) continue;
    const pairs = [];
    for (let a = random(2), b = random(5); a < removed && b < added; a += 1 + (random(4) === 0), b += 1 + (random(3) === 0 ? random(6) : 0)) pairs.push([a, b]);
    const name = `${removed} ${added} ${JSON.stringify(pairs)} ${block.map(entry => entry.text[0]).join("")}`;
    const functions = run % 4 < 2 ? undefined : generated(block, random);
    const parts = blockParts(block, pairs, functions);
    const order = parts.flatMap(part => part.rows);
    assert.deepEqual([...order].sort((a, b) => a - b), block.map((_, i) => i), `${name}: every row once`);
    for (const kind of ["deletion", "addition"]) {
      const kept = order.filter(i => block[i].kind === kind);
      assert.deepEqual(kept, [...kept].sort((a, b) => a - b), `${name}: order of ${kind}`);
    }
    assert.deepEqual(parts.map(part => part.rows), expectedParts(block, pairs, functions), `${name} ${JSON.stringify(functions)}`);
    for (const part of parts) assert.equal(part.mixed, new Set(part.rows.map(i => block[i].kind)).size === 2, name);
    if (parts.length > 1) longer++;
    if (functions && parts.length > blockParts(block, pairs).length) shorter++;
  }
  assert.ok(longer > 1000, `${longer} divided blocks`);
  assert.ok(shorter > 150, `${shorter} blocks divided for a function`);
});

const page = (after, total, hunks) => ({ kind: "text", total, after, outline: null, rest: 0, hunks: hunks.map(([continues, rows]) => ({ continues, rows, oldStart: 1, oldCount: 1, newStart: 1, newCount: 1 })) });
function loader() {
  const marker = createMarker(), layout = createUnifiedLayout();
  let detail;
  return next => {
    detail = joinPage(detail, next);
    return layout(detail, marker(detail), marker.pairs);
  };
}
// Each shown row with its marks, by hunk.
const shown = pieces => pieces.map(hunk => hunk.flatMap(({ rows, marks }) => rows.map((entry, i) =>
  `${entry.kind[0]} ${entry.text}${(marks?.[i] ?? []).map(([a, b]) => `[${entry.text.slice(a, b)}]`).join("")}`)));

const first = [same("top"), del("export function viewer(props) {"),
  add("function details(value) {"), add("  return value.name;"), add("}"), add("export function viewer(props, more) {"),
  same("  body();"), del("total = price * quantity;"), add("total = price * count;"), add("audit(order);"), add("notify(order);"), add("log(order);")];
const second = [del("let kept = 1;"), add("let kept = 2;"), add("one();"), add("two();"), add("three();")];
const all = [...first, ...second];
const expected = [["c top", "a function details(value) {", "a   return value.name;", "a }",
  "d export function viewer(props) {", "a export function viewer(props, more) {[, more]", "c   body();",
  "d total = price * quantity;[quantity]", "a total = price * count;[count]", "a audit(order);", "a notify(order);", "a log(order);"],
["d let kept = 1;[1]", "a let kept = 2;[2]", "a one();", "a two();", "a three();"]];
// The pages of `all` with a boundary before row `split`. The first hunk ends after `first`.
function pages(split) {
  const hunks = [[false, first], [false, second]];
  if (split === 0 || split === all.length) return [page(0, all.length, hunks)];
  if (split === first.length) return [page(0, all.length, [hunks[0]]), page(split, all.length, [hunks[1]])];
  return split < first.length ?
    [page(0, all.length, [[false, first.slice(0, split)]]), page(split, all.length, [[true, first.slice(split)], hunks[1]])] :
    [page(0, all.length, [hunks[0], [false, second.slice(0, split - first.length)]]), page(split, all.length, [[true, second.slice(split - first.length)]])];
}

test("the same order for every position of a page boundary", () => {
  for (let split = 0; split <= all.length; split++) {
    const load = loader();
    assert.deepEqual(shown(pages(split).map(load).at(-1)), expected, `split at ${split}`);
  }
  const load = loader();
  const single = all.map((entry, index) => page(index, all.length, [[index !== 0 && index !== first.length, [entry]]]));
  assert.deepEqual(shown(single.map(load).at(-1)), expected, "one row on each page");
});

// US-049: a short function, whose outline came with the first page.
test("the same order with a short function for every page boundary", () => {
  const rows = [same("top"), del("const placed = d => place(d);"), add("const labelled = d => place(d, pairs);"), add("const placed = d => labelled(d);"), same("t")];
  rows.forEach((entry, i) => { if (entry.kind === "addition") entry.new = i - 1; });
  const outline = { functions: [added(1, 1)], other: { deletions: 0, additions: 0 } };
  const expected = [["c top", "a const labelled = d => place(d, pairs);", "d const placed = d => place(d);", "a const placed = d => labelled(d);[labelled]", "c t"]];
  for (let at = 1; at < rows.length; at++) {
    const load = loader();
    load({ ...page(0, rows.length, [[false, rows.slice(0, at)]]), outline });
    const result = shown(load(page(at, rows.length, [[true, rows.slice(at)]])));
    assert.deepEqual(result.map(hunk => hunk.map(line => line.replace(/\[.*\]/, ""))), expected.map(hunk => hunk.map(line => line.replace(/\[.*\]/, ""))), `split at ${at}`);
  }
});

test("a block stays as received until it is complete", () => {
  const block = [same("top"), del("export function viewer(props) {"), add("a();"), add("b();"), add("c();"), add("export function viewer(props, more) {")];
  const load = loader();
  assert.deepEqual(shown(load(page(0, 7, [[false, block]])))[0].slice(1, 3), ["d export function viewer(props) {", "a a();"]);
  assert.deepEqual(shown(load(page(6, 7, [[true, [same("end")]]])))[0].slice(1, 5), ["a a();", "a b();", "a c();", "d export function viewer(props) {"]);
});

test("a page keeps its rows and marks unless they change", () => {
  const load = loader();
  let received = 0;
  const next = rows => load(page((received += rows.length) - rows.length, 20, [[received > rows.length, rows]]))[0];
  const pieces = [[same("s"), del("export function viewer(props) {"), add("a();")], [add("b();")], [add("c();"), add("export function viewer(props, more) {")], [same("t")], [same("u")]];
  const one = next(pieces[0]);
  const two = next(pieces[1]);
  assert.equal(two[0].rows, one[0].rows);
  const three = next(pieces[2]);
  assert.deepEqual([0, 1].map(i => three[i].rows === two[i].rows), [true, true]);
  // The block is complete: all of its pages have other rows, of the same number.
  const four = next(pieces[3]);
  assert.deepEqual(four.map(piece => piece.rows.length), [3, 1, 2, 1]);
  assert.deepEqual([0, 1, 2].map(i => four[i].rows === three[i].rows), [false, false, false]);
  // The key of a page stays, whatever row it now begins with.
  assert.deepEqual(four.map(piece => piece.key), pieces.slice(0, 4).map(rows => rows[0]));
  const five = next(pieces[4]);
  assert.deepEqual(four.map((piece, i) => five[i].rows === piece.rows && five[i].marks === piece.marks), [true, true, true, true]);
});

test("a later block on a moved page gives it new marks", () => {
  const load = loader();
  const block = [del("export function viewer(props) {"), add("a();"), add("b();"), add("c();"), add("export function viewer(props, more) {"), same("t"), del("one two three")];
  const before = load(page(0, 9, [[false, block]]))[0][0];
  const after = load(page(7, 9, [[true, [add("one two four"), same("u")]]]))[0][0];
  assert.equal(shown([[after]])[0].at(-1), "d one two three[three]");
  assert.equal(after.rows.length, before.rows.length);
});

// The second block moves rows of a page that already has moved rows, and marks
// nothing on it: only words were added to its edited line.
test("a moved page is made again when a later block moves its rows", () => {
  const edited = [del("export function viewer(props) {"), add("a();"), add("b();"), add("c();"), add("export function viewer(props, more) {")];
  const later = [del("export function footer(props) {"), add("d();"), add("e();"), add("f();"), add("export function footer(props, more) {")];
  const one = [...edited, same("t"), ...later.slice(0, 3)];
  const two = [...later.slice(3), same("u")];
  const load = loader();
  const texts = pieces => pieces[0].map(piece => piece.rows.map(entry => entry.text));
  const first = texts(load(page(0, 13, [[false, one]])));
  assert.deepEqual(first, [["a();", "b();", "c();", edited[0].text, edited[4].text, "t", later[0].text, "d();", "e();"]]);
  assert.deepEqual(texts(load(page(one.length, 13, [[true, two]]))), [
    ["a();", "b();", "c();", edited[0].text, edited[4].text, "t", "d();", "e();", "f();"],
    [later[0].text, later[4].text, "u"],
  ]);
});

test("every row of generated diffs is shown once after each page", () => {
  let seed = 3;
  const random = limit => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; return (seed >>> 0) % limit; };
  let moves = 0;
  for (let run = 0; run < 2000; run++) {
    // Blocks with an edited line, whose words are only added to it, and with
    // added lines before and after it.
    const rows = [same("top")];
    for (let block = 0, blocks = 1 + random(4); block < blocks; block++) {
      const lines = () => Array.from({ length: random(6) }, (_, i) => add(`line${run}x${block}x${i}();`));
      const name = `export function viewer${block}(props`;
      rows.push(del(`${name}) {`), ...lines(), add(random(2) ? `${name}, more) {` : `${name}) {`), ...lines(), same("between"));
    }
    const load = loader();
    for (let after = 0; after < rows.length;) {
      const part = rows.slice(after, after + 1 + random(9));
      const pieces = load(page(after, rows.length, [[after > 0, part]]))[0];
      after += part.length;
      const shownRows = pieces.flatMap(piece => piece.rows);
      assert.equal(shownRows.length, after, `run ${run}`);
      assert.equal(new Set(shownRows).size, after, `run ${run}: a row is shown twice`);
      assert.ok(rows.slice(0, after).every(entry => shownRows.includes(entry)), `run ${run}: a row is lost`);
      if (shownRows.some((entry, i) => entry !== rows[i])) moves++;
    }
  }
  assert.ok(moves > 1000, `${moves} pages with moved rows`);
});

test("the worst pages that the limits allow are ordered in under 100 ms with their marks", () => {
  const time = (name, pages) => {
    const times = [];
    for (let run = 0; run < 3; run++) {
      const marker = createMarker(), layout = createUnifiedLayout();
      let detail;
      for (const next of pages.slice(0, -1)) detail = joinPage(detail, next);
      if (detail) layout(detail, marker(detail), marker.pairs);
      detail = joinPage(detail, pages.at(-1));
      const start = performance.now();
      const pieces = layout(detail, marker(detail), marker.pairs);
      times.push(performance.now() - start);
      assert.ok(pieces.length > 0);
    }
    console.log(`# ${name}: ${times.map(Math.round).join(", ")} ms`);
    assert.ok(Math.min(...times) < 100, `${name}: ${times.map(Math.round).join(", ")} ms`);
  };
  // Blocks of 6 rows that all change their order.
  const small = Array.from({ length: 2048 }, (_, i) => [del("aa bb"), add("x"), add("y"), add("z"), add("aa cc"), same("s")][i % 6]).map(entry => ({ ...entry }));
  time("2,048 rows of small divided blocks", [page(0, 2048, [[false, small]])]);
  // Every row that one diff can have, in divided blocks across pages.
  const many = [];
  for (let after = 0; after < 262144; after += 2048) many.push(page(after, 262144, [[after > 0, Array.from({ length: 2048 }, (_, i) => ({ ...small[(after + i) % 6] }))]]));
  time("262,144 rows of small divided blocks", many);
});
