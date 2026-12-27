// US-037: marks inside a line. SR-23, SR-31; T-11, T-14.
import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ stdin: { contents: 'export * from "./src/marks.ts"; export { joinPage } from "./src/contract.ts";', resolveDir: "." }, bundle: true, write: false, platform: "node", format: "esm" });
const { compareBlock, markBlock, createMarker, joinPage } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

const row = (kind, text, cut = null) => ({ kind, old: null, new: null, text, ending: "lf", cut });
const del = text => row("deletion", text);
const add = text => row("addition", text);
const same = text => row("context", text);
// The marked parts of each row of a block.
const parts = rows => [...markBlock(rows)].map((ranges, index) => (ranges ?? []).map(([start, end]) => rows[index].text.slice(start, end)));
const pair = (old, next) => parts([del(old), add(next)]);

test("a changed word, argument, indentation, end of line, emoji and accented letter", () => {
  assert.deepEqual(pair("const total = count(items);", "const total = sum(items);"), [["count"], ["sum"]]);
  assert.deepEqual(pair("send(first, last);", "send(first, middle, last);"), [[], ["middle, "]]);
  assert.deepEqual(pair("  return total;", "    return total;"), [["  "], ["    "]]);
  assert.deepEqual(pair("\treturn total;", "    return total;"), [["\t"], ["    "]]);
  assert.deepEqual(pair("let apples = 1; // for now", "let apples = 1;"), [[" // for now"], []]);
  assert.deepEqual(pair("let apples = 1;   ", "let apples = 1;"), [["   "], []]);
  assert.deepEqual(pair("status: 🚀 ready", "status: 🎉 ready"), [["🚀"], ["🎉"]]);
  assert.deepEqual(pair("the café is open", "the cafè is open"), [["café"], ["cafè"]]);
  assert.deepEqual(pair("a cafe\u0301 table", "a cafe\u0300 table"), [["cafe\u0301"], ["cafe\u0300"]]);
});

// A span between these code points would draw two characters and move the line.
test("a mark never splits a character as it is displayed", () => {
  assert.deepEqual(pair('wave("👍🏽")', 'wave("👍🏿")'), [["👍🏽"], ["👍🏿"]]);
  assert.deepEqual(pair('wave("👍")', 'wave("👍🏽")'), [["👍"], ["👍🏽"]]);
  assert.deepEqual(pair("love ❤ this", "love ❤️ this"), [["❤"], ["❤️"]]);
  assert.deepEqual(pair("if (a = b)", "if (a =\u0338 b)"), [["="], ["=\u0338"]]);
  assert.deepEqual(pair("from 🇪🇸 to here", "from 🇪🇪 to here"), [["🇪🇸"], ["🇪🇪"]]);
  assert.deepEqual(pair("one \u0301two", "one two"), [[" \u0301"], [" "]]);
});

test("marks separated only by white space become one", () => {
  assert.deepEqual(pair("show (old value) now, please", "show (new label) now, please"), [["old value"], ["new label"]]);
  // A common token between them keeps them apart.
  assert.deepEqual(pair("show (old, value) now", "show (new, label) now"), [["old", "value"], ["new", "label"]]);
});

test("an edited line is found after an unrelated added line", () => {
  assert.deepEqual(parts([del("total = price * count;"), add("// rounding happens later"), add("total = price * quantity;")]),
    [["count"], [], ["quantity"]]);
});

test("the similarity limit is 0.5, and white space does not count", () => {
  // Two of four words are shared on each side: exactly 0.5.
  assert.deepEqual(pair("aa bb cc dd", "aa bb ee ff"), [["cc dd"], ["ee ff"]]);
  assert.deepEqual(pair("aa bb cc dd", "aa gg ee ff"), [[], []]);
  assert.deepEqual(pair("aa      bb cc dd", "ee      ff gg hh"), [[], []]);
  assert.deepEqual(pair("return the first value of the list", "throw new Error(message)"), [[], []]);
  assert.deepEqual(pair("    ", "  "), [[], []]);
  assert.deepEqual(pair("", "added"), [[], []]);
  // Shared tokens are counted with repetition.
  assert.deepEqual(pair("x x x y", "x z z z"), [[], []]);
});

test("similarity is measured by length: shared punctuation alone is not enough", () => {
  // Four of seven tokens are brackets and commas, but only 4 of 9 characters.
  assert.deepEqual(pair("foo(a, b);", "bar(c, d);"), [[], []]);
});

test("similarity is measured by length: one long shared word is enough", () => {
  // One of four and six tokens is shared, but it has 19 of 22 and 24 characters.
  assert.deepEqual(pair("configuration_value = 1;", "configuration_value: [2],"), [[" = 1;"], [": [2],"]]);
  // The better pair by length wins over the better pair by number.
  assert.deepEqual(parts([del("configuration_value = a;"), add("x = a;"), add("configuration_value: [2],")]), [[" = a;"], [], [": [2],"]]);
});

test("pairs keep the order of the lines, have the highest total and resolve ties the same way", () => {
  assert.deepEqual(parts([del("one two three"), add("one two four"), add("one two four")]), [["three"], ["four"], []]);
  assert.deepEqual(parts([del("one two four"), del("one two four"), add("one two three")]), [["four"], [], ["three"]]);
  // Crossing pairs are not possible, so only the better one stays.
  assert.deepEqual(parts([del("red green blue"), del("cat dog cow hen pig"), add("cat dog cow hen ram"), add("red green gray")]),
    [[], ["pig"], ["ram"], []]);
  // A higher total wins over an earlier, weaker pair.
  assert.deepEqual(parts([del("a b c d"), add("a b x y"), add("a b c z")]), [["d"], [], ["z"]]);
  // Without a context row, the order of deleted and added rows does not matter.
  assert.deepEqual(parts([add("one two four"), del("one two three")]), [["four"], ["three"]]);
});

test("a block above 4,096 deleted × added rows has no marks", () => {
  const block = (deleted, added) => [...Array.from({ length: deleted }, (_, i) => del(`item ${i} = old;`)), ...Array.from({ length: added }, (_, i) => add(`item ${i} = new;`))];
  assert.equal(parts(block(64, 64)).filter(ranges => ranges.length > 0).length, 128);
  assert.equal(parts(block(64, 65)).filter(ranges => ranges.length > 0).length, 0);
  assert.equal(parts(block(1, 4097)).filter(ranges => ranges.length > 0).length, 0);
});

test("a shortened row is never paired or marked", () => {
  const cut = { before: 0, after: 9000 };
  assert.deepEqual(parts([row("deletion", "one two three", cut), add("one two four")]), [[], []]);
  assert.deepEqual(parts([del("one two three"), row("addition", "one two four", cut)]), [[], []]);
  // It does not prevent another pair.
  assert.deepEqual(parts([del("one two three"), row("addition", "one two four", cut), add("one two five")]), [["three"], [], ["five"]]);
});

test("a very long changed middle is marked completely", () => {
  const long = (first, last) => `keep ${first}${"+".repeat(200)} common ${"-".repeat(200)}${last} end`;
  const [old, next] = pair(long("?", "?"), long("!", "!"));
  // 405 × 405 tokens are above 65,536, so the common word between is marked too.
  assert.deepEqual([old, next], [[long("?", "?").slice(5, -4)], [long("!", "!").slice(5, -4)]]);
  const short = (first, last) => `keep ${first}${"+".repeat(100)} common ${"-".repeat(100)}${last} end`;
  assert.deepEqual(pair(short("?", "?"), short("!", "!")), [["?", "?"], ["!", "!"]]);
});

// A small fixed generator, so that a failure can be repeated.
function generator(seed) {
  return limit => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; return (seed >>> 0) % limit; };
}
const pieces = ["alpha", "beta", "x1", "_", " ", "  ", "\t", "(", ")", ",", "=", "é", "e\u0301", "🚀", "👍🏽", "𝒜", "\\", "<b>", "\u202e", "\u0007", "\u2028", "\ud800", "\udc00", "\u0301", "\ufe0f", "🏽", "🇪"];
const line = random => Array.from({ length: random(14) }, () => pieces[random(pieces.length)]).join("");

test("generated blocks: unmarked parts are equal, and marks are ordered and on code points", () => {
  const random = generator(37);
  let marked = 0;
  for (let run = 0; run < 5000; run++) {
    const old = line(random);
    const chars = [...old];
    for (let edit = random(3) + 1; edit > 0; edit--) chars.splice(random(chars.length + 1), random(3), ...[...pieces[random(pieces.length)]]);
    const next = chars.join("");
    const rows = [del(old), add(next)];
    const unmarked = markBlock(rows);
    for (const [index, ranges] of [...unmarked].entries()) {
      const { text } = rows[index];
      let at = -1;
      for (const [start, end] of ranges ?? []) {
        marked++;
        assert.ok(start > at && end > start && end <= text.length, "sorted, apart, inside the line, not empty");
        for (const cut of [start, end]) assert.ok(!(text.codePointAt(cut - 1) > 0xffff), `inside a code point: ${JSON.stringify(text)}`);
        for (const cut of [start, end]) if (cut > 0) assert.ok(!/^[\p{M}\p{Emoji_Modifier}]/u.test(text.slice(cut)), `inside a character: ${JSON.stringify(text)}`);
        at = end;
      }
    }
    if (!unmarked[0] && !unmarked[1]) continue;
    const rest = rows.map(({ text }, index) => {
      let result = "", at = 0;
      for (const [start, end] of unmarked[index] ?? []) { result += text.slice(at, start); at = end; }
      return (result + text.slice(at)).replace(/\p{White_Space}/gu, "");
    });
    assert.equal(rest[0], rest[1], JSON.stringify([old, next]));
  }
  assert.ok(marked > 1000, "the generator produces pairs");

  // Larger blocks against a plain pairing by length. These words have no
  // character that needs more than one code point.
  const words = ["a", "b", "longer_name", "value", " ", "  ", "\t", "(", ")", ",", ";", "=", "é", "𝒜", "🚀"];
  const text = () => Array.from({ length: random(9) }, () => words[random(words.length)]).join("");
  let paired = 0;
  let grouped = 0;
  for (let run = 0; run < 3000; run++) {
    const old = Array.from({ length: 1 + random(4) }, text);
    // Most added lines are a deleted line with one or two words replaced.
    const next = Array.from({ length: 1 + random(4) }, () => {
      if (random(4) === 0) return text();
      const chars = [...old[random(old.length)]];
      for (let edit = 1 + random(2); edit > 0; edit--) chars.splice(random(chars.length + 1), random(3), ...words[random(words.length)]);
      return chars.join("");
    });
    // US-054: groups have their own complete search in groups.test.mjs.
    if (compareBlock([...old.map(del), ...next.map(add)]).pairs.some(pair => pair.length > 2)) { grouped++; continue; }
    const expected = new Array(old.length + next.length);
    for (const [i, j] of referencePairs(old, next)) {
      [expected[i], expected[old.length + j]] = reference(old[i], next[j]);
      paired++;
    }
    assert.deepEqual([...markBlock([...old.map(del), ...next.map(add)])], [...expected], JSON.stringify([old, next]));
  }
  assert.ok(paired > 1000, "the generator produces pairs in blocks");
  assert.ok(grouped < 300, `${grouped} blocks with a group`);
});

// Twice the length of the shared tokens, over the length of all tokens.
function referenceSimilarity(old, next) {
  const words = text => (text.match(/[\p{L}\p{M}\p{Nd}_]+|\p{White_Space}+|[^]/gu) ?? []).filter(value => !/^\p{White_Space}/u.test(value));
  const length = list => list.reduce((sum, value) => sum + value.length, 0);
  const a = words(old), rest = words(next), all = length(a) + length(rest);
  const shared = a.filter(value => { const at = rest.indexOf(value); if (at >= 0) rest.splice(at, 1); return at >= 0; });
  return all > 0 && 4 * length(shared) >= all ? 2 * length(shared) / all : 0;
}

// Every ordered choice of pairs, without a table. Of equal totals, the earliest.
function referencePairs(old, next) {
  const best = (i, j) => {
    if (i === old.length || j === next.length) return { total: 0, pairs: [] };
    const own = referenceSimilarity(old[i], next[j]);
    let chosen;
    if (own > 0) {
      const after = best(i + 1, j + 1);
      chosen = { total: own + after.total, pairs: [[i, j], ...after.pairs] };
    }
    for (const other of [best(i + 1, j), best(i, j + 1)]) if (!chosen || other.total > chosen.total) chosen = other;
    return chosen;
  };
  return best(0, 0).pairs;
}

// Marks of all loaded rows, in order, as marked text.
function loaded(mark, detail) {
  return mark(detail).flatMap((hunk, h) => hunk.flatMap((marks, p) => detail.hunks[h].pieces[p].map((entry, i) => (marks?.[i] ?? []).map(([start, end]) => entry.text.slice(start, end)))));
}
const page = (after, total, hunks) => ({ kind: "text", total, after, outline: null, rest: 0, hunks: hunks.map(([continues, rows]) => ({ continues, rows, oldStart: 1, oldCount: 1, newStart: 1, newCount: 1 })) });
const first = [same("top"), del("one two three"), del("red green blue"), add("one two four"), add("red green gray"), same("middle"), del("a b c"), add("a b d")];
const second = [add("cat dog cow"), del("cat dog pig")];
const all = [...first, ...second];
const expected = [[], ["three"], ["blue"], ["four"], ["gray"], [], ["c"], ["d"], ["cow"], ["pig"]];
function pages(split) {
  // The first hunk ends after `first`. The split may fall anywhere.
  const hunks = [[false, first], [false, second]];
  if (split === 0 || split === all.length) return [page(0, all.length, hunks)];
  if (split === first.length) return [page(0, all.length, [hunks[0]]), page(split, all.length, [hunks[1]])];
  return split < first.length ?
    [page(0, all.length, [[false, first.slice(0, split)]]), page(split, all.length, [[true, first.slice(split)], hunks[1]])] :
    [page(0, all.length, [hunks[0], [false, second.slice(0, split - first.length)]]), page(split, all.length, [[true, second.slice(split - first.length)]])];
}

test("the same marks for every position of a page boundary", () => {
  for (let split = 0; split <= all.length; split++) {
    const mark = createMarker();
    let detail;
    for (const next of pages(split)) { detail = joinPage(detail, next); mark(detail); }
    assert.deepEqual(loaded(mark, detail), expected, `split at ${split}`);
  }
  // And for one row on each page.
  const mark = createMarker();
  let detail;
  for (const [index, entry] of all.entries()) {
    detail = joinPage(detail, page(index, all.length, [[index !== 0 && index !== first.length, [entry]]]));
    mark(detail);
  }
  assert.deepEqual(loaded(mark, detail), expected);
});

test("an incomplete block has no marks until a context row, a new hunk or the end follows", () => {
  const block = [same("top"), del("one two three"), add("one two four")];
  const marked = (total, hunks) => loaded(createMarker(), joinPage(undefined, page(0, total, hunks))).filter(ranges => ranges.length > 0);
  // The next page can still add rows to this block.
  assert.deepEqual(marked(4, [[false, block]]), []);
  assert.deepEqual(marked(4, [[false, [...block, same("end")]]]), [["three"], ["four"]]);
  assert.deepEqual(marked(4, [[false, block], [false, [del("x")]]]), [["three"], ["four"]]);
  assert.deepEqual(marked(3, [[false, block]]), [["three"], ["four"]]);
});

test("a page keeps its marks object until its own marks change", () => {
  const mark = createMarker();
  let detail = joinPage(undefined, page(0, 6, [[false, [same("s"), del("a b c"), add("a b d"), same("t"), del("one two three")]]]));
  const [[before]] = mark(detail);
  assert.ok(before);
  assert.equal(mark(detail)[0][0], before);
  // The second block is completed by the next page, so the first page changes.
  detail = joinPage(detail, page(5, 7, [[true, [add("one two four")]]]));
  assert.equal(mark(detail)[0][0], before, "nothing was completed");
  detail = joinPage(detail, page(6, 7, [[true, [same("end")]]]));
  const [[after, , last]] = mark(detail);
  assert.notEqual(after, before);
  assert.equal(last, undefined);
});

// The same rules with a plain table, to check the faster one that the module uses.
function reference(old, next) {
  const split = text => text.match(/[\p{L}\p{M}\p{Nd}_]+|\p{White_Space}+|[^]/gu) ?? [];
  const a = split(old), b = split(next);
  let start = 0, oldEnd = a.length, newEnd = b.length;
  while (start < oldEnd && start < newEnd && a[start] === b[start]) start++;
  while (oldEnd > start && newEnd > start && a[oldEnd - 1] === b[newEnd - 1]) { oldEnd--; newEnd--; }
  const kept = [a.map((_, i) => i < start || i >= oldEnd), b.map((_, j) => j < start || j >= newEnd)];
  const x = a.slice(start, oldEnd), y = b.slice(start, newEnd);
  const best = Array.from({ length: x.length + 1 }, () => new Array(y.length + 1).fill(0));
  for (let i = x.length - 1; i >= 0; i--) for (let j = y.length - 1; j >= 0; j--) best[i][j] = x[i] === y[j] ? best[i + 1][j + 1] + 1 : Math.max(best[i + 1][j], best[i][j + 1]);
  for (let i = 0, j = 0; i < x.length && j < y.length;) {
    if (x[i] === y[j]) { kept[0][start + i++] = true; kept[1][start + j++] = true; } else if (best[i][j] === best[i + 1][j]) i++; else j++;
  }
  return [a, b].map((tokens, side) => {
    const marks = [];
    let joinable = false;
    for (const [i, value] of tokens.entries()) {
      if (kept[side][i]) { joinable &&= /^\p{White_Space}/u.test(value); continue; }
      if (joinable) marks[marks.length - 1][1] = tokens.slice(0, i + 1).join("").length;
      else marks.push([tokens.slice(0, i).join("").length, tokens.slice(0, i + 1).join("").length]);
      joinable = true;
    }
    return marks.length > 0 ? marks : undefined;
  });
}

test("long lines are marked as a plain table would mark them", () => {
  const random = generator(91);
  const symbols = ["+", "-", "*", "/", " ", "a", ",", "é"];
  // Lengths on both sides of each multiple of 32.
  for (const length of [1, 31, 32, 33, 63, 64, 65, 96, 127, 129, 200, 250]) {
    for (let run = 0; run < 40; run++) {
      const some = count => Array.from({ length: count }, () => symbols[random(2 + run % 7)]);
      const chars = some(length);
      const edited = [...chars];
      for (let edit = 1 + random(12); edit > 0; edit--) edited.splice(random(edited.length + 1), random(4), ...some(random(4)));
      const rows = [del(`common ${chars.join("")}`), add(`common ${edited.join("")}`)];
      const marks = [...markBlock(rows)];
      if (marks[0] || marks[1]) assert.deepEqual(marks, reference(rows[0].text, rows[1].text), JSON.stringify(rows.map(entry => entry.text)));
    }
  }
});

// Full blocks of long, similar lines on a page at the 256 KiB limit, which also
// completes a block of the page before. The time is for this machine.
test("the worst page that the limits allow is marked in under 100 ms", () => {
  const random = generator(5);
  for (const length of [200, 256]) {
    const text = () => Array.from({ length }, () => "+-*/"[random(4)]).join("");
    const block = () => [...Array.from({ length: 64 }, () => del(text())), ...Array.from({ length: 64 }, () => add(text())), same("")];
    const one = [same(""), ...block().slice(0, -1)];
    const two = [same("")];
    for (let bytes = 0; bytes + 128 * length <= 256 * 1024; bytes += 128 * length) two.push(...block());
    assert.ok(two.length <= 2048);
    const times = [];
    for (let run = 0; run < 3; run++) {
      const mark = createMarker();
      let detail = joinPage(undefined, page(0, one.length + two.length, [[false, one]]));
      mark(detail);
      detail = joinPage(detail, page(one.length, one.length + two.length, [[true, two]]));
      const start = performance.now();
      const marks = mark(detail);
      times.push(performance.now() - start);
      assert.ok(marks[0][0].some(Boolean), "the pending block is compared");
    }
    // The fastest run, so that other work on the machine matters less.
    assert.ok(Math.min(...times) < 100, `${length}: ${times.map(Math.round).join(", ")} ms`);
  }
});
