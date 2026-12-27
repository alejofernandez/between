// US-041: the gaps of a diff and the choices to show them.
import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ entryPoints: ["src/context.ts"], bundle: true, write: false, platform: "neutral", format: "esm" });
const { findGaps, choicesOf, nextLines, missingLines, addLines, failLines } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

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
  assert.deepEqual(choices(0), []);
  assert.deepEqual(choices(1), ["start 1 all"]);
  assert.deepEqual(choices(20), ["start 20 all"]);
  assert.deepEqual(choices(20, false), ["end 20 all"]);
  assert.deepEqual(choices(21), ["start 20", "end 20"]);
  assert.deepEqual(choices(500), ["start 20", "end 20"]);
  assert.deepEqual(choices(501), ["start 100", "end 100"]);
  assert.deepEqual(choices(38, false), ["end 20"]);
  assert.deepEqual(choices(38, true, false), ["start 20"]);
  assert.deepEqual(choices(501, false), ["end 100"]);
  assert.deepEqual(choices(501, true, false), ["start 100"]);
});

// US-053: the lines of a function or of a file, one request after another.
test("the next lines of a span are in its first gap, next to lines that are shown", () => {
  // The gaps 1 to 700, 706 to 1,000 and, after the last hunk, 1,011 to 1,700.
  const detail = diff([[701, 5], [1001, 10]], 690);
  const next = (first, last, context) => { const found = nextLines(findGaps(detail, context), first, last); return found && [found.gap, found.start, found.count, found.edge]; };
  assert.deepEqual(next(600, 1200), [1, 600, 101, "end"]);
  assert.deepEqual(next(1, 9999), [1, 201, 500, "end"], "at most 500");
  assert.deepEqual(next(701, 800), [706, 706, 95, "start"], "only its own lines");
  assert.deepEqual(next(701, 1000), [706, 706, 295, "end"]);
  assert.deepEqual(next(1000, 1005), [706, 1000, 1, "end"]);
  assert.deepEqual(next(706, 706), [706, 706, 1, "start"]);
  // The last gap has no change below it, so its lines come from the top.
  assert.deepEqual(next(1005, 9999), [1011, 1011, 500, "start"]);
  assert.deepEqual(next(701, 705), undefined, "all of it is shown");
  assert.deepEqual(next(1701, 9999), undefined, "after the file");
  assert.deepEqual(next(720, 800), undefined, "no request can show only these");
  // What is shown at either end is not asked for again.
  let context = addLines(undefined, 706, "start", rows(706, 20));
  context = addLines(context, 706, "end", rows(981, 20));
  assert.deepEqual(next(701, 800, context), [706, 726, 75, "start"]);
  assert.deepEqual(next(701, 1000, context), [706, 726, 255, "end"]);
  assert.deepEqual(next(701, 725, context), undefined);
  assert.deepEqual(next(701, 1100, failLines(context, 706, "limit")), [1011, 1011, 90, "start"], "a gap that failed is left out");
});

test("what a span still misses is known", () => {
  const missing = (detail, first, last, context) => { const { failed, later } = missingLines(detail, context, first, last); return [failed, later]; };
  const all = diff([[21, 5], [64, 7]], 12), part = diff([[21, 5], [64, 7]], 12, 8);
  assert.deepEqual(missing(all, 1, 9999), [false, false]);
  assert.deepEqual(missing(part, 1, 70), [false, false]);
  assert.deepEqual(missing(part, 1, 71), [false, true], "it goes on after the last loaded row");
  const failed = failLines(undefined, 26, "limit");
  assert.deepEqual([missing(all, 25, 26, failed), missing(all, 63, 64, failed), missing(all, 1, 25, failed), missing(all, 64, 99, failed)], [[true, false], [true, false], [false, false], [false, false]]);
});
