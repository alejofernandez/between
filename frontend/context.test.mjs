// US-041: the gaps of a diff and the choices to show them.
import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ entryPoints: ["src/context.ts"], bundle: true, write: false, platform: "neutral", format: "esm" });
const { findGaps, choicesOf, addLines, failLines } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

const diff = (hunks, rest, received = 9) => ({ kind: "text", total: 9, received, outline: null, rest, hunks: hunks.map(([newStart, newCount]) => ({ oldStart: 1, oldCount: 1, newStart, newCount, pieces: [] })) });
const rows = (from, count) => Array.from({ length: count }, (_, index) => ({ kind: "context", old: from + index, new: from + index, text: "", ending: "lf", cut: null }));
const brief = gap => gap && [gap.start, gap.hidden, gap.changeAbove, gap.changeBelow];

test("the gaps are before, between and after the hunks", () => {
  assert.deepEqual(findGaps(diff([[21, 5], [64, 7]], 12)).map(brief), [[1, 20, false, true], [26, 38, true, true], [71, 12, true, false]]);
  assert.deepEqual(findGaps(diff([[1, 5]], 0)), [undefined, undefined]);
  assert.deepEqual(findGaps(diff([[1, 5]], 12, 8)), [undefined, undefined], "a page is missing");
  // A hunk that only deletes stands after line 20.
  assert.deepEqual(findGaps(diff([[20, 0]], 3)).map(brief), [[1, 20, false, true], [21, 3, true, false]]);
});

test("shown lines shorten a gap from both ends until it is closed", () => {
  const detail = diff([[21, 5], [64, 7]], 12);
  let context = addLines(undefined, 26, "start", rows(26, 10));
  context = addLines(context, 26, "end", rows(54, 10));
  context = addLines(context, 26, "end", rows(50, 4));
  const gap = findGaps(detail, context)[1];
  assert.deepEqual(brief(gap), [36, 14, true, true]);
  assert.deepEqual(gap.below.map(page => page[0].new), [50, 54]);
  const closed = findGaps(detail, addLines(context, 26, "start", rows(36, 14)))[1];
  assert.equal(closed.hidden, 0);
  assert.deepEqual(choicesOf(closed), []);
  assert.equal(findGaps(detail, failLines(context, 26, "limit"))[1].failed, "limit");
  assert.equal(findGaps(detail, context)[0].above.length, 0);
});

test("the choices depend on the number of lines and the changes around them", () => {
  const choices = (hidden, changeAbove = true, changeBelow = true) => choicesOf({ hidden, changeAbove, changeBelow }).map(({ edge, count, all }) => `${edge} ${count}${all ? " all" : ""}`);
  assert.deepEqual(choices(1), ["start 1 all"]);
  assert.deepEqual(choices(20), ["start 20 all"]);
  assert.deepEqual(choices(21), ["start 20", "start 21 all", "end 20"]);
  assert.deepEqual(choices(500), ["start 20", "start 500 all", "end 20"]);
  assert.deepEqual(choices(501), ["start 100", "end 100"]);
  assert.deepEqual(choices(38, false), ["end 38 all", "end 20"]);
  assert.deepEqual(choices(38, true, false), ["start 20", "start 38 all"]);
  assert.deepEqual(choices(501, false), ["end 100"]);
  assert.deepEqual(choices(501, true, false), ["start 100"]);
});
