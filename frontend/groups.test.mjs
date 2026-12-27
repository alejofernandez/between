// US-054: a line beside the lines it was split into, or joined from. SR-23.
import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ stdin: { contents: 'export * from "./src/marks.ts"; export { arrange, createSplitLayout } from "./src/split.ts"; export { blockParts, createUnifiedLayout } from "./src/parts.ts"; export { joinPage } from "./src/contract.ts";', resolveDir: "." }, bundle: true, write: false, platform: "node", format: "esm" });
const { arrange, blockParts, createMarker, createSplitLayout, createUnifiedLayout, joinPage } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

const row = (kind, text, cut = null) => ({ kind, old: null, new: null, text, ending: "lf", cut });
const del = (text, cut) => row("deletion", text, cut);
const add = (text, cut) => row("addition", text, cut);
const same = text => row("context", text);
const page = (after, total, hunks) => ({ kind: "text", total, after, outline: null, rest: 0, hunks: hunks.map(([continues, rows]) => ({ continues, rows, oldStart: 1, oldCount: 1, newStart: 1, newCount: 1 })) });

// The pairs and marks of one complete block, as the viewer computes them.
function compare(rows) {
  const marker = createMarker();
  const [[marks = []]] = marker(joinPage(undefined, page(0, rows.length, [[false, rows]])));
  return { pairs: marker.pairs(rows[0]), marks: rows.map((_, i) => marks[i]) };
}
const block = (old, next) => [...old.map(text => del(text)), ...next.map(text => add(text))];
// The groups of a block, in both directions, which must be mirror images.
function groups(old, next) {
  const pairs = compare(block(old, next)).pairs;
  const mirrored = compare(block(next, old)).pairs;
  assert.deepEqual(mirrored.map(([i, j, a = 1, b = 1]) => [j, i, b, a]), pairs.map(([i, j, a = 1, b = 1]) => [i, j, a, b]), "the reverse has the same groups");
  return pairs;
}
const marked = (old, next) => {
  const rows = block(old, next);
  return compare(rows).marks.map((ranges, i) => (ranges ?? []).map(([a, b]) => rows[i].text.slice(a, b)));
};

const scroll = 'const scroll = () => { if (by !== 0) panel.scrollBy({ top: target - panel.scrollTop, behavior: "instant" }); };';
const scrollLines = ["const scroll = () => {", "  const by = target - panel.scrollTop;", '  if (by !== 0) panel.scrollBy({ top: by, behavior: "instant" });', "};"];

test("a line that becomes four lines, with a new one in the middle, is one group", () => {
  assert.deepEqual(groups([scroll], scrollLines), [[0, 0, 1, 4]]);
  assert.deepEqual(groups(["before();", scroll, "after();"], ["before(1);", ...scrollLines, "after(1);"]), [[0, 0], [1, 1, 1, 4], [2, 5]]);
  // Three of the lines have the same value, and share less.
  assert.deepEqual(groups([scroll], ["const scroll = () => {", "  let count = 0;", ` ${scroll.slice(22, -3)}`, "};"]), [[0, 0, 1, 4]]);
});

test("an edit that only breaks or joins lines has no marks", () => {
  for (const [one, ...many] of [
    ["  send(first, second, third);", "  send(", "    first,", "    second,", "    third", "  );"],
    ["\tsend(first, second);", "    send(first,", "         second);"],
    ["return first && second;", "return first", "", "  && second;"],
    // Moving a word by one place would keep more of the white space.
    ["[0,0, 0,0, 0,0, 0,0]", "[0,", " 0, 0,", " 0, 0,", " 0, 0,", " 0]"],
  ]) {
    assert.deepEqual(groups([one], many), [[0, 0, 1, many.length]], one);
    assert.deepEqual(marked([one], many).flat(), [], one);
    assert.deepEqual(marked(many, [one]).flat(), [], one);
  }
});

test("only what changed is marked, on both sides", () => {
  assert.deepEqual(marked(["send(first, second, third);"], ["send(", "  first,", "  other,", "  third,", ");"]),
    [["second"], [], [], ["other"], [","], []]);
  assert.deepEqual(marked(["send(", "  first,", "  other,", "  third,", ");"], ["send(first, second, third);"]),
    [[], [], ["other"], [","], [], ["second"]]);
  // White space that changed inside a line is an edit, unlike that at a break.
  assert.deepEqual(marked(["send(first,  second, third);"], ["send(first, second,   ", "\tthird);"]), [["  "], [" "], []]);
  assert.deepEqual(marked(["  send(first, second);"], ["      send(first,", "        second);"]), [[], [], []]);
  // A new line in the middle is marked completely, but not its indentation.
  assert.deepEqual(marked(["const total = price * count;"], ["const total =", "  // rounded", "  price * count;"]), [[], [], ["// rounded"], []]);
});

test("a comment that flows differently and a line of two statements", () => {
  assert.deepEqual(groups(["// Every page is read once, and then the list is complete."], ["// Every page is read once,", "// and then the list is complete."]), [[0, 0, 1, 2]]);
  assert.deepEqual(marked(["// Every page is read once, and then the list is complete."], ["// Every page is read once,", "// and then the list is complete."]), [[], [], ["//"]]);
  assert.deepEqual(groups(["first(alpha); second(beta);"], ["first(alpha);", "second(beta);"]), [[0, 0, 1, 2]]);
});

test("lines that are each too short for a pair are one group", () => {
  const one = "call(alpha1, bravo2, gamma3, delta4);";
  const many = ["call(", "  alpha1,", "  bravo2,", "  gamma3,", "  delta4,", ");"];
  for (const line of many) assert.deepEqual(groups([one], [line]), []);
  assert.deepEqual(groups([one], many), [[0, 0, 1, 6]]);
});

test("the first and the last word are the same, and those lines are not blank", () => {
  const many = ["send(first,", "  second);"];
  const one = "send(first, second);";
  assert.deepEqual(groups([one], many), [[0, 0, 1, 2]]);
  assert.deepEqual(groups([one], ["", ...many, "  "]), [[0, 1, 1, 2]]);
  assert.ok(groups([one], ["post(first,", "  second);"]).every(pair => pair.length === 2), "another first word");
  assert.ok(groups([one], ["send(first,", "  second),"]).every(pair => pair.length === 2), "another last word");
});

test("a group has at most 12 lines", () => {
  const names = count => Array.from({ length: count }, (_, i) => `name${i + 10}`);
  const call = count => [[`f(${names(count).join(", ")});`], ["f(", ...names(count).map((name, i) => `  ${name}${i < count - 1 ? "," : ""}`), ");"]];
  assert.deepEqual(groups(...call(10)), [[0, 0, 1, 12]]);
  assert.deepEqual(groups(...call(11)), []);
});

test("the words of a group are at most three times as long as those of the one line", () => {
  // 20 characters, and 60 or 61.
  const one = "aaaaaaaaaa bbbbb ccccc";
  assert.deepEqual(groups([one], ["aaaaaaaaaa bbbbb", "x".repeat(40), "ccccc"]), [[0, 0, 1, 3]]);
  assert.ok(groups([one], ["aaaaaaaaaa bbbbb", "x".repeat(41), "ccccc"]).every(pair => pair.length === 2));
});

test("the similarity of a short line is at least 0.6", () => {
  // Below 20 characters only the first way is possible: 30 of 50, and of 51.
  const lines = size => ["aaa", "bbb", "x".repeat(size), "ccc", "ddd", "eee"];
  assert.deepEqual(groups(["aaa bbb ccc ddd eee"], lines(20)), [[0, 0, 1, 6]]);
  assert.deepEqual(groups(["aaa bbb ccc ddd eee"], lines(21)), []);
});

test("a short group is at least 0.1 more similar than each of its lines", () => {
  // A line of 9 of the 11 characters has 18 of 20, and all of them have 1.
  assert.deepEqual(groups(["a bbbbbbbb cc"], ["a bbbbbbbb", "cc"]), [[0, 0, 1, 2]]);
  assert.deepEqual(groups(["a bbbbbbbbb c"], ["a bbbbbbbbb", "c"]), [[0, 0]]);
});

test("a longer line can have a lower similarity if most of it is shared", () => {
  // 20 characters, of which 17 are shared. 34 of 68 is 0.5.
  const one = "aaaaa bbbbb cccc ddd eee";
  const lines = size => ["aaaaa", "bbbbb", "x".repeat(size - 17), "cccc", "eee"];
  assert.deepEqual(groups([one], lines(48)), [[0, 0, 1, 5]]);
  assert.deepEqual(groups([one], lines(49)), []);
  // The same with 19 characters is not enough.
  const shorter = "aaaaa bbbbb cccc dd eee";
  assert.deepEqual(groups([shorter], lines(46)), []);
  // 14 of 20 are shared, or 13.
  assert.deepEqual(groups(["aaaaa bbbbb cccccc eeee"], ["aaaaa", "bbbbb", "x".repeat(16), "eeee"]), [[0, 0, 1, 4]]);
  assert.deepEqual(groups(["aaaaa bbbbb ccccccc eee"], ["aaaaa", "bbbbb", "x".repeat(16), "eee"]), []);
});

test("a longer group shares at least 0.15 more than each of its lines", () => {
  // The best line shares 17 of 20 and has a similarity above 0.9.
  assert.deepEqual(groups([`${"a".repeat(17)} ccc`], ["a".repeat(17), "ccc"]), [[0, 0, 1, 2]]);
  assert.deepEqual(groups([`${"a".repeat(18)} cc`], ["a".repeat(18), "cc"]), [[0, 0]]);
  // 0.7 and 0.55. As numbers of a computer, 0.55 + 0.15 is a little more than 0.7.
  assert.deepEqual(groups([`${"a".repeat(11)} cccccc bbb`], ["a".repeat(11), "x".repeat(16), "bbb"]), [[0, 0, 1, 3]]);
  assert.deepEqual(groups([`${"a".repeat(12)} cccccc bb`], ["a".repeat(12), "x".repeat(16), "bb"]), [[0, 0]]);
});

test("unrelated lines are not a group", () => {
  // Only punctuation is shared.
  assert.deepEqual(groups(["({ alpha });"], ["({", "  bravo,", "});"]), []);
  assert.deepEqual(groups(["[{ a }]"], ["[{", "  b", "}]"]).filter(pair => pair.length > 2), []);
  assert.deepEqual(groups(["});"], ["}", ");"]).filter(pair => pair.length > 2), []);
  // A similar line beside unrelated ones.
  assert.deepEqual(groups(["let total = price * count;"], ["let total = price * quantity;", "let other = 0;", "audit(other);"]), [[0, 0]]);
  assert.deepEqual(groups(["return total;"], ["return other;", "}", "return total;"]), [[0, 2]]);
});

test("a group does not cross a pair or take a line of a better one", () => {
  const one = "send(first, second);";
  // The middle line belongs to another deleted line.
  assert.deepEqual(groups([one, "audit(order, user, time);"], ["send(first,", "audit(order, user, date);", "second);"]), [[0, 0], [1, 1]]);
  assert.deepEqual(groups([one, "audit(order);"], ["audit(order);", "send(first,", "  second);"]).length, 1);
  // Two groups that follow each other.
  assert.deepEqual(groups([one, "post(third, fourth);"], ["send(first,", "  second);", "post(third,", "  fourth);"]), [[0, 0, 1, 2], [1, 2, 1, 2]]);
  // One of each direction.
  assert.deepEqual(groups([one, "post(third,", "  fourth);"], ["send(first,", "  second);", "post(third, fourth);"]), [[0, 0, 1, 2], [1, 2, 2, 1]]);
});

test("a shortened row is never in a group", () => {
  const cut = { before: 0, after: 9000 };
  const plain = [del("send(first, second);"), add("send("), add("  first,"), add("  second);")];
  assert.deepEqual(compare(plain).pairs, [[0, 0, 1, 3]]);
  for (const at of plain.keys()) {
    const rows = plain.map((entry, i) => i === at ? { ...entry, cut } : entry);
    assert.ok(compare(rows).pairs.every(pair => pair.length === 2), `row ${at}`);
  }
});

// ---- An independent version of the rules, without any limit of work.

const isBlank = value => /^\p{White_Space}/u.test(value);
const tokensOf = text => text.match(/[\p{L}\p{M}\p{Nd}_]+|\p{White_Space}+|[^]/gu) ?? [];
function trimmed(text) {
  const tokens = tokensOf(text);
  while (tokens.length && isBlank(tokens[0])) tokens.shift();
  while (tokens.length && isBlank(tokens.at(-1))) tokens.pop();
  return tokens;
}
const size = tokens => tokens.reduce((sum, value) => sum + (isBlank(value) ? 0 : value.length), 0);
// The tokens of `a` in the common subsequence of a plain table.
function sharedTokens(a, b) {
  let start = 0, endA = a.length, endB = b.length;
  while (start < endA && start < endB && a[start] === b[start]) start++;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) { endA--; endB--; }
  const x = a.slice(start, endA), y = b.slice(start, endB);
  const best = Array.from({ length: x.length + 1 }, () => new Array(y.length + 1).fill(0));
  for (let i = x.length - 1; i >= 0; i--) for (let j = y.length - 1; j >= 0; j--) best[i][j] = x[i] === y[j] ? best[i + 1][j + 1] + 1 : Math.max(best[i + 1][j], best[i][j + 1]);
  const middle = [];
  for (let i = 0, j = 0; i < x.length && j < y.length;) {
    if (x[i] === y[j]) { middle.push(x[i++]); j++; } else if (best[i][j] === best[i + 1][j]) i++; else j++;
  }
  return [...a.slice(0, start), ...middle, ...a.slice(endA)];
}
// Twice the shared length and the total length, counted with repetition.
function bag(a, b) {
  const rest = b.filter(value => !isBlank(value));
  const shared = size(a.filter(value => { const at = rest.indexOf(value); if (at >= 0) rest.splice(at, 1); return at >= 0; }));
  const total = size(a) + size(b);
  return total > 0 && 4 * shared >= total ? [2 * shared, total] : [0, 1];
}
const near = 1e-9;
function groupOf(one, many) {
  const a = trimmed(one), lines = many.map(trimmed), b = lines.flat();
  if (many.length < 2 || many.length > 12 || !a.length || !lines[0].length || !lines.at(-1).length) return;
  if (a[0] !== b[0] || a.at(-1) !== b.at(-1) || size(b) > 3 * size(a)) return;
  const common = sharedTokens(a, b);
  if (!common.some(value => /[\p{L}\p{Nd}]/u.test(value))) return;
  const similarity = 2 * size(common) / (size(a) + size(b)), share = size(common) / size(a);
  const single = Math.max(...lines.map(line => { const [x, y] = bag(a, line); return x / y; }));
  const alone = Math.max(...lines.map(line => size(sharedTokens(a, line)) / size(a)));
  const first = similarity >= 0.6 - near && similarity >= single + 0.1 - near;
  const second = size(a) >= 20 && similarity >= 0.5 - near && share >= 0.7 - near && share >= alone + 0.15 - near;
  if (first || second) return { value: Math.max(similarity, single + 0.01), share, lines: many.length };
}
// Every choice in order, and the best by total, share and lines.
function bestChoice(old, next) {
  const made = new Map();
  const after = (i, j) => {
    const key = `${i} ${j}`;
    if (!made.has(key)) made.set(key, choose(i, j));
    return made.get(key);
  };
  const choose = (i, j) => {
    if (i >= old.length || j >= next.length) return { value: 0, share: 0, lines: 0 };
    const choices = [after(i + 1, j), after(i, j + 1)];
    const use = (own, a, b) => { const rest = after(i + a, j + b); choices.push({ value: own.value + rest.value, share: own.share + rest.share, lines: own.lines + rest.lines }); };
    const [x, y] = bag(trimmed(old[i]), trimmed(next[j]));
    if (x > 0) use({ value: x / y, share: 0, lines: 0 }, 1, 1);
    for (let count = 2; j + count <= next.length; count++) { const own = groupOf(old[i], next.slice(j, j + count)); if (own) use(own, 1, count); }
    for (let count = 2; i + count <= old.length; count++) { const own = groupOf(next[j], old.slice(i, i + count)); if (own) use(own, count, 1); }
    return choices.reduce((a, b) => Math.abs(a.value - b.value) > near ? (a.value > b.value ? a : b) : Math.abs(a.share - b.share) > near ? (a.share > b.share ? a : b) : a.lines <= b.lines ? a : b);
  };
  return after(0, 0);
}

function generator(seed) {
  return limit => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; return (seed >>> 0) % limit; };
}
const names = ["alpha", "beta", "gamma", "delta", "total", "x", "count_of_items", "é", "7"];
const signs = [", ", ",", " + ", "(", ")", " ", " = "];
// Blocks where most added lines come from deleted ones that were broken, or the reverse.
function generated(random) {
  const line = () => {
    let text = names[random(3)];
    for (let i = random(9); i > 0; i--) text += signs[random(signs.length)] + names[random(names.length)];
    return text + (random(3) ? ";" : "");
  };
  const broken = text => {
    const lines = [""];
    for (const value of tokensOf(text)) {
      if (random(12) === 0) continue;
      if (random(12) === 0) lines[lines.length - 1] += names[random(names.length)];
      lines[lines.length - 1] += value;
      if (random(4) === 0 && lines.length < 5) lines.push(["", " ", "  ", "\t"][random(4)]);
      if (random(20) === 0) lines.push(line(), "");
    }
    return lines;
  };
  let old = Array.from({ length: 1 + random(3) }, line);
  let next = old.flatMap(text => random(4) === 0 ? [line()] : broken(text)).slice(0, 14);
  if (random(5) === 0) next.splice(random(next.length + 1), 0, line());
  return random(2) ? [old, next] : [next, old];
}

test("generated blocks: rows stay, groups do not cross, and the total is that of a complete search", () => {
  const random = generator(54);
  const seen = { split: 0, joined: 0, several: 0 };
  for (let run = 0; run < 6000; run++) {
    const [old, next] = generated(random);
    const rows = block(old, next);
    const name = JSON.stringify([old, next]);
    const { pairs } = compare(rows);
    // In order and apart, on both sides.
    let i = 0, j = 0;
    const total = { value: 0, share: 0, lines: 0 };
    for (const [deleted, added, a = 1, b = 1] of pairs) {
      assert.ok(deleted >= i && added >= j && a >= 1 && b >= 1 && (a === 1 || b === 1), name);
      i = deleted + a;
      j = added + b;
      const olds = old.slice(deleted, i), news = next.slice(added, j);
      const own = b > 1 ? groupOf(olds[0], news) : a > 1 ? groupOf(news[0], olds) : (([x, y]) => ({ value: x / y, share: 0, lines: 0 }))(bag(trimmed(olds[0]), trimmed(news[0])));
      assert.ok(own?.value > 0, `${name}: ${deleted} ${added} ${a} ${b}`);
      for (const key in total) total[key] += own[key];
      if (b > 1) seen.split++;
      if (a > 1) seen.joined++;
    }
    assert.ok(i <= old.length && j <= next.length, name);
    if (pairs.filter(pair => pair.length > 2).length > 1) seen.several++;
    const expected = bestChoice(old, next);
    for (const key in total) assert.ok(Math.abs(total[key] - expected[key]) < 1e-6, `${name}: ${key} ${total[key]} ${expected[key]} ${JSON.stringify(pairs)}`);
    // Every row once and in order, in both views.
    const places = arrange(rows, pairs);
    assert.deepEqual(places.flatMap(place => place.old ?? []), old.map((_, at) => at), name);
    assert.deepEqual(places.flatMap(place => place.new ?? []), next.map((_, at) => old.length + at), name);
    const order = blockParts(rows, pairs).flatMap(part => part.rows);
    assert.deepEqual(order.filter(at => at < old.length), old.map((_, at) => at), name);
    assert.deepEqual(order.filter(at => at >= old.length), next.map((_, at) => old.length + at), name);
  }
  assert.ok(seen.split > 1000 && seen.joined > 1000 && seen.several > 200, JSON.stringify(seen));
});

test("generated groups: what is not marked is the same on both sides", () => {
  const random = generator(55);
  let checked = 0;
  for (let run = 0; run < 4000; run++) {
    const [old, next] = generated(random);
    const rows = block(old, next);
    const { pairs, marks } = compare(rows);
    for (const [deleted, added, a = 1, b = 1] of pairs) {
      if (a + b === 2) continue;
      checked++;
      const texts = [[deleted, a], [old.length + added, b]].map(([from, count]) => {
        let result = "";
        for (let at = from; at < from + count; at++) {
          let end = 0;
          const { text } = rows[at];
          for (const [start, stop] of marks[at] ?? []) {
            assert.ok(start >= end && stop > start && stop <= text.length);
            // No mark has the white space at the start or the end of a line.
            assert.ok(/\S/.test(text.slice(0, stop)) && /\S/.test(text.slice(start)), JSON.stringify([text, start, stop]));
            result += text.slice(end, start);
            end = stop;
          }
          result += text.slice(end);
        }
        return result.replace(/\s/g, "");
      });
      assert.equal(texts[0], texts[1], JSON.stringify([old, next]));
    }
  }
  assert.ok(checked > 1000, `${checked}`);
});

test("generated lines that were only broken have no marks", () => {
  const random = generator(56);
  let checked = 0;
  for (let run = 0; run < 4000; run++) {
    const one = `f(${Array.from({ length: 2 + random(9) }, () => ["0", "a", "bb"][random(3)] + [",", ", ", " "][random(3)]).join("")});`;
    // A space or a place between two tokens becomes a break.
    const many = [""];
    for (const value of tokensOf(one)) {
      if (random(3) === 0 && many.length < 12) many.push(["", " ", "  "][random(3)] + (isBlank(value) ? "" : value));
      else many[many.length - 1] += value;
    }
    if (!compare(block([one], many)).pairs.some(([, , , count]) => count === many.length)) continue;
    checked++;
    assert.deepEqual(marked([one], many).flat(), [], JSON.stringify([one, many]));
    assert.deepEqual(marked(many, [one]).flat(), [], JSON.stringify([one, many]));
  }
  assert.ok(checked > 1000, `${checked}`);
});

test("beside a group stands no line that is not in it", () => {
  const rows = [del("a"), del("b"), del("c"), add("d"), add("e"), add("f"), add("g"), add("h")];
  const shape = pairs => arrange(rows, pairs).map(({ old, new: next }) => `${rows[old]?.text ?? "."}${rows[next]?.text ?? "."}`).join(" ");
  assert.equal(shape([[0, 0, 1, 3]]), "ad .e .f bg ch");
  assert.equal(shape([[1, 1, 1, 3]]), "ad be .f .g ch");
  assert.equal(shape([[0, 1, 3, 1]]), ".d ae b. c. .f .g .h");
  assert.equal(shape([[0, 0, 1, 2], [1, 2, 2, 1]]), "ad .e bf c. .g .h");
});

test("a group is one anchor of the parts, and its lines are not a gap", () => {
  const parts = (old, next, pairs) => blockParts(block(old, next), pairs).map(part => part.rows.map(i => i < old.length ? `-${i}` : `+${i - old.length}`).join(" ")).join(" | ");
  const word = count => Array(count).fill("word");
  assert.equal(parts(word(1), word(5), [[0, 0, 1, 5]]), "-0 +0 +1 +2 +3 +4");
  assert.equal(parts(word(1), word(8), [[0, 3, 1, 5]]), "+0 +1 +2 | -0 +3 +4 +5 +6 +7");
  assert.equal(parts(word(1), word(8), [[0, 0, 1, 5]]), "-0 +0 +1 +2 +3 +4 | +5 +6 +7");
  assert.equal(parts(word(8), word(1), [[0, 0, 5, 1]]), "-0 -1 -2 -3 -4 +0 | -5 -6 -7");
  assert.equal(parts(word(2), word(9), [[0, 0, 1, 3], [1, 6, 1, 3]]), "-0 +0 +1 +2 | +3 +4 +5 | -1 +6 +7 +8");
  // The letter or digit can be in any line of it.
  assert.equal(parts(["word"], ["a", "b", "c", "{", "word"], [[0, 3, 1, 2]]), "+0 +1 +2 | -0 +3 +4");
  assert.equal(parts(["word"], ["a", "b", "c", "{", "}"], [[0, 3, 1, 2]]), "-0 +0 +1 +2 +3 +4");
});

test("the same groups for every position of a page boundary, and none before the block is complete", () => {
  const rows = [same("top"), del("send(first, second, third);"), add("one();"), add("two();"), add("three();"), add("send("), add("  first,"), add("  second,"), add("  third);"), same("end")];
  const texts = pieces => pieces[0].flatMap(piece => piece.rows.map(entry => entry.text));
  for (let split = 1; split < rows.length; split++) {
    const marker = createMarker(), unified = createUnifiedLayout(), sides = createSplitLayout();
    let detail = joinPage(undefined, page(0, rows.length, [[false, rows.slice(0, split)]]));
    let marks = marker(detail);
    if (split < rows.length - 1) {
      if (split > 1) assert.equal(marker.pairs(rows[1]), undefined, `split at ${split}`);
      assert.deepEqual(texts(unified(detail, marks, marker.pairs)), rows.slice(0, split).map(entry => entry.text));
    }
    sides(detail, marks, marker.pairs, false);
    detail = joinPage(detail, page(split, rows.length, [[true, rows.slice(split)]]));
    marks = marker(detail);
    assert.deepEqual(marker.pairs(rows[1]), [[0, 3, 1, 4]], `split at ${split}`);
    assert.deepEqual(texts(unified(detail, marks, marker.pairs)), ["top", "one();", "two();", "three();", "send(first, second, third);", "send(", "  first,", "  second,", "  third);", "end"]);
    assert.deepEqual(sides(detail, marks, marker.pairs, false)[0].flatMap(unit => unit.lines.map(line => `${line.old?.row.text ?? ""}|${line.new?.row.text ?? ""}`)),
      ["top|top", "|one();", "|two();", "|three();", "send(first, second, third);|send(", "|  first,", "|  second,", "|  third);", "end|end"]);
  }
});

test("a block that needs too many comparisons has its pairs only", () => {
  // Each of these compares 250 with 250 tokens, which are the same in another
  // order: 251 × 256 cells.
  const long = Array.from({ length: 4 }, (_, i) => [`long${i}${"+".repeat(124)}${"-".repeat(124)};`, `long${i}${"-".repeat(99)}`, `${"-".repeat(25)}${"+".repeat(124)};`]);
  // And each of these 6 with 5: 7 × 32 cells. The limit is 262,144.
  const short = count => Array.from({ length: count }, (_, i) => [`send${i}(first, last${i}`, `send${i}(first`, `  , last${i}`]);
  const pairs = all => compare(block(all.map(lines => lines[0]), all.flatMap(lines => lines.slice(1)))).pairs;
  assert.deepEqual(pairs([...long, ...short(22)]).slice(-22), Array.from({ length: 22 }, (_, i) => [4 + i, 8 + 2 * i, 1, 2]));
  const over = pairs([...long, ...short(23)]);
  assert.ok(over.length >= 23);
  assert.ok(over.every(pair => pair.length === 2));
});

test("lines that only begin and end alike do not use up the comparisons", () => {
  const names = Array.from({ length: 20 }, (_, i) => String.fromCharCode(97 + i).repeat(12));
  const old = names.map(name => `const ${name}1 = ${name}2(${name}3, ${name}4);`);
  const next = names.flatMap(name => [`const ${name}1 = ${name}2(`, `  ${name}3,`, `  ${name}4);`]);
  assert.deepEqual(groups(old, next), names.map((_, i) => [i, 3 * i, 1, 3]));
  // Here each line alone is known to share too little, without a comparison.
  const calls = names.slice(0, 12);
  assert.deepEqual(groups(calls.map((name, i) => `assert.equal(count(${name}), ${i}, "${name} is counted");`),
    calls.flatMap((name, i) => ["assert.equal(", `  count(${name}),`, `  ${i},`, `  "${name} is counted",`, ");"])), calls.map((_, i) => [i, 5 * i, 1, 5]));
});

test("lines that are too long to compare exactly are not a group", () => {
  // The one line has 256 tokens, and the others together 256 or 257.
  const one = `a${"+".repeat(127)}b${"-".repeat(126)};`;
  assert.deepEqual(groups([one], [`a${"+".repeat(127)}`, `b${"-".repeat(126)};`]), [[0, 0, 1, 2]]);
  assert.ok(groups([one], [`a${"+".repeat(127)}`, `b${"-".repeat(127)};`]).every(pair => pair.length === 2));
});

// Every line begins and ends in the same way, so every place is a candidate. The
// times are for this machine.
test("blocks and pages at every limit are compared in time", () => {
  const random = generator(5);
  const line = size => `a${Array.from({ length: size }, () => "+-*/"[random(4)]).join("")};`;
  const lines = (removed, added, size) => [...Array.from({ length: removed }, () => del(line(size))), ...Array.from({ length: added }, () => add(line(size)))];
  const time = (name, limit, blocks) => {
    const times = [];
    for (let run = 0; run < 5; run++) {
      const rows = blocks.flatMap(rows => [...rows.map(entry => ({ ...entry })), same("")]);
      const detail = joinPage(undefined, page(0, rows.length, [[false, rows]]));
      const marker = createMarker();
      const start = performance.now();
      marker(detail);
      times.push(performance.now() - start);
    }
    console.log(`# ${name}: ${times.map(Math.round).join(", ")} ms`);
    assert.ok(Math.min(...times) < limit, `${name}: ${times.map(Math.round).join(", ")} ms`);
  };
  for (const size of [1, 8, 20, 60, 254]) time(`a block of 64 × 64 lines of ${size + 2}`, 50, [lines(64, 64, size)]);
  time("a block of 16 × 256 lines", 50, [lines(16, 256, 20)]);
  time("a block of 1 × 4,096 lines", 50, [lines(1, 4096, 40)]);
  // Three tokens beside 3,600, and the only word that they share is the last one.
  const word = "x".repeat(1300);
  const signs = () => Array.from({ length: 300 }, () => String.fromCodePoint(0x2200 + random(1000))).join("");
  const skewed = Array.from({ length: 19 }, () => [del(`a+${word};`), add(`a${signs()};`), ...Array.from({ length: 10 }, () => add(`${signs()};`)), add(`${signs().slice(150)}+${word};`)]);
  time("19 blocks of a short line beside long ones", 100, skewed);
  time("one block of these lines", 50, [skewed.slice(0, 18).flat()]);
  // As many blocks that reach the limit as one page of 2,048 rows and 256 KiB can have.
  for (const [removed, added, size] of [[2, 6, 30], [4, 4, 30], [6, 6, 30], [3, 12, 30], [12, 12, 15]]) {
    const count = Math.min(Math.floor(2048 / (removed + added + 1)), Math.floor(256 * 1024 / ((removed + added) * (size + 2))));
    time(`${count} blocks of ${removed} × ${added} lines of ${size + 2}`, 100, Array.from({ length: count }, () => lines(removed, added, size)));
  }
});
