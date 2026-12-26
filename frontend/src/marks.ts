// US-037: which parts of an edited line changed. A hint on top of the exact line
// diff, from the loaded rows only. No rendering here.
import type { JoinedText, Row } from "./contract";

// UTF-16 positions in the text of a row, between code points.
export type Range = [start: number, end: number];
// One entry for each row of a page that has marks.
export type PageMarks = readonly (Range[] | undefined)[];

// A block above this many deleted × added rows is not compared.
const maxPairs = 4096;
// A changed middle above this many old × new tokens is marked completely.
const maxCells = 65536;
// A word, a run of white space, or one other code point. A token never ends
// inside a character as it is displayed, because a mark element there would move
// the rest of the line: combining marks and emoji modifiers stay with what is
// before them, and the two letters of a flag stay together.
const token = /[\p{L}\p{M}\p{Nd}_]+(?:\p{Emoji_Modifier}[\p{M}\p{Emoji_Modifier}]*)?|(?:\p{White_Space}(?![\p{M}\p{Emoji_Modifier}]))+|(?:\p{Regional_Indicator}{2}|[^])[\p{M}\p{Emoji_Modifier}]*/gu;
const blank = /^\p{White_Space}+$/u;

type Line = {
  // Equal tokens of one block have equal numbers. White space is negative.
  ids: Int32Array;
  ends: Int32Array;
  // The total length of the tokens that are not white space, how often each
  // of them occurs, and its length.
  length: number;
  counts: Map<number, number>;
  sizes: Map<number, number>;
};

function split(text: string, known: Map<string, number>): Line {
  const tokens = text.match(token) ?? [];
  const ids = new Int32Array(tokens.length);
  const ends = new Int32Array(tokens.length);
  const counts = new Map<number, number>();
  const sizes = new Map<number, number>();
  let length = 0;
  let end = 0;
  for (let i = 0; i < tokens.length; i++) {
    const value = tokens[i];
    let id = known.get(value);
    if (id === undefined) known.set(value, id = blank.test(value) ? -known.size - 1 : known.size);
    ids[i] = id;
    ends[i] = end += value.length;
    if (id >= 0) {
      length += value.length;
      counts.set(id, (counts.get(id) ?? 0) + 1);
      sizes.set(id, value.length);
    }
  }
  return { ids, ends, length, counts, sizes };
}

// The pairs that keep the order of both lists and have the highest total value.
// Only pairs with a value above 0 are used. Of equal choices, the earliest wins.
function inOrder(rows: number, columns: number, value: (row: number, column: number) => number): [number, number][] {
  const width = columns + 1;
  // The best total from each position to the end.
  const best = new Float64Array((rows + 1) * width);
  for (let i = rows - 1; i >= 0; i--) {
    for (let j = columns - 1; j >= 0; j--) {
      const at = i * width + j;
      const own = value(i, j);
      best[at] = Math.max(best[at + width], best[at + 1], own > 0 ? own + best[at + width + 1] : 0);
    }
  }
  const pairs: [number, number][] = [];
  for (let i = 0, j = 0; i < rows && j < columns;) {
    const at = i * width + j;
    const own = value(i, j);
    if (own > 0 && best[at] === own + best[at + width + 1]) pairs.push([i++, j++]);
    else if (best[at] === best[at + width]) i++;
    else j++;
  }
  return pairs;
}

// The similarity of every deleted and added line: twice the length of the words
// they share, over the length of all their words. 0 below the limit of 0.5.
function similarities(deleted: (Line | undefined)[], added: (Line | undefined)[], tokens: number) {
  const result = new Float64Array(deleted.length * added.length);
  // The words of each added line, each as its number, count and length.
  const others = added.map(line => line && Int32Array.from([...line.counts].flatMap(([id, count]) => [id, count, line.sizes.get(id)!])));
  // How often each word occurs in one deleted line.
  const own = new Int32Array(tokens);
  deleted.forEach((old, i) => {
    if (!old) return;
    for (const [id, count] of old.counts) own[id] = count;
    added.forEach((next, j) => {
      if (!next) return;
      const total = old.length + next.length;
      // No two lines of these lengths can reach the limit.
      if (4 * Math.min(old.length, next.length) < total) return;
      const other = others[j]!;
      let shared = 0;
      for (let k = 0; k < other.length; k += 3) shared += Math.min(own[other[k]], other[k + 1]) * other[k + 2];
      if (shared > 0 && 4 * shared >= total) result[i * added.length + j] = 2 * shared / total;
    });
    for (const id of old.counts.keys()) own[id] = 0;
  });
  return result;
}

// One bit for each new token of a middle, for every number of old tokens taken
// from the end. The size is bounded by `maxCells / 32` plus one word per row.
const table = new Uint32Array(2 * (maxCells + 1));

function bits(word: number) {
  word -= (word >>> 1) & 0x55555555;
  word = (word & 0x33333333) + ((word >>> 2) & 0x33333333);
  return Math.imul((word + (word >>> 4)) & 0x0f0f0f0f, 0x01010101) >>> 24;
}

// Which tokens of a pair are in their longest common subsequence.
function common(old: Int32Array, next: Int32Array): [Uint8Array, Uint8Array] {
  const kept: [Uint8Array, Uint8Array] = [new Uint8Array(old.length), new Uint8Array(next.length)];
  const keep = (i: number, j: number) => { kept[0][i] = 1; kept[1][j] = 1; };
  let start = 0;
  while (start < old.length && start < next.length && old[start] === next[start]) { keep(start, start); start++; }
  let oldEnd = old.length;
  let newEnd = next.length;
  while (oldEnd > start && newEnd > start && old[oldEnd - 1] === next[newEnd - 1]) keep(--oldEnd, --newEnd);
  const rows = oldEnd - start;
  const columns = newEnd - start;
  if (rows === 0 || columns === 0 || rows * columns > maxCells) return kept;
  // The usual table of lengths, with 32 columns in each word. Both middles are
  // read from their end. A 0 bit is a column where the length grows.
  const width = Math.ceil(columns / 32);
  const places = new Map<number, Uint32Array>();
  for (let j = 0; j < columns; j++) {
    const id = next[newEnd - 1 - j];
    let place = places.get(id);
    if (!place) places.set(id, place = new Uint32Array(width));
    place[j >>> 5] |= 1 << (j & 31);
  }
  table.fill(0xffffffff, 0, width);
  for (let i = 1; i <= rows; i++) {
    const place = places.get(old[oldEnd - i]);
    const at = i * width;
    if (!place) { table.copyWithin(at, at - width, at); continue; }
    let carry = 0;
    for (let w = 0; w < width; w++) {
      const before = table[at - width + w];
      const sum = before + ((before & place[w]) >>> 0) + carry;
      carry = sum > 0xffffffff ? 1 : 0;
      table[at + w] = sum | (before & ~place[w]);
    }
  }
  // The common length of the last `taken` old and `count` new tokens.
  const length = (taken: number, count: number) => {
    let result = count;
    const at = taken * width;
    for (let w = 0; w < count >>> 5; w++) result -= bits(table[at + w]);
    if (count & 31) result -= bits(table[at + (count >>> 5)] & ((1 << (count & 31)) - 1));
    return result;
  };
  for (let i = 0, j = 0; i < rows && j < columns;) {
    if (old[start + i] === next[start + j]) keep(start + i++, start + j++);
    else if (length(rows - i, columns - j) === length(rows - i - 1, columns - j)) i++;
    else j++;
  }
  return kept;
}

// The tokens that were not kept. Marks with only white space between them are one.
function ranges({ ids, ends }: Line, kept: Uint8Array): Range[] | undefined {
  const result: Range[] = [];
  let joinable = false;
  for (let i = 0; i < ids.length; i++) {
    if (kept[i]) {
      joinable &&= ids[i] < 0;
      continue;
    }
    if (joinable) result[result.length - 1][1] = ends[i];
    else result.push([i > 0 ? ends[i - 1] : 0, ends[i]]);
    joinable = true;
  }
  return result.length > 0 ? result : undefined;
}

// A pair of similar lines: the positions among the deleted and the added rows of
// their block.
export type Pair = [deleted: number, added: number];

// The marks of one complete block: deleted and added rows without a context row.
export function markBlock(block: readonly Row[]): (Range[] | undefined)[] {
  return compareBlock(block).marks;
}

function compareBlock(block: readonly Row[]) {
  const marks: (Range[] | undefined)[] = new Array(block.length);
  const deleted: number[] = [];
  const added: number[] = [];
  block.forEach((row, index) => (row.kind === "deletion" ? deleted : added).push(index));
  if (deleted.length === 0 || added.length === 0 || deleted.length * added.length > maxPairs) return { marks, pairs: [] };
  const known = new Map<string, number>();
  // A shortened row is not compared, because a part of it is missing.
  const line = (index: number) => block[index].cut ? undefined : split(block[index].text, known);
  const old = deleted.map(line);
  const next = added.map(line);
  const similarity = similarities(old, next, known.size);
  const pairs = inOrder(deleted.length, added.length, (i, j) => similarity[i * added.length + j]);
  for (const [i, j] of pairs) {
    const [kept, other] = common(old[i]!.ids, next[j]!.ids);
    marks[deleted[i]] = ranges(old[i]!, kept);
    marks[added[j]] = ranges(next[j]!, other);
  }
  return { marks, pairs };
}

// Keeps the marks of one diff while its pages arrive. A block is compared once,
// when it is complete, and only then does a page get another marks object.
export function createMarker() {
  const pages = new WeakMap<Row[], PageMarks>();
  // The pairs of each compared block, by its first row.
  const compared = new WeakMap<Row, Pair[]>();
  const mark = ({ hunks, total, received }: JoinedText): (PageMarks | undefined)[][] => hunks.map((hunk, index) => {
    let block: Row[] = [];
    // The page and position of each row of the block.
    let places: [Row[], number][] = [];
    const finish = () => {
      if (block.length > 0 && !compared.has(block[0])) {
        const { marks: found, pairs } = compareBlock(block);
        compared.set(block[0], pairs);
        const changed = new Map<Row[], (Range[] | undefined)[]>();
        found.forEach((marks, i) => {
          if (!marks) return;
          const [rows, at] = places[i];
          let page = changed.get(rows);
          if (!page) changed.set(rows, page = [...pages.get(rows) ?? []]);
          page[at] = marks;
        });
        for (const [rows, page] of changed) pages.set(rows, page);
      }
      block = [];
      places = [];
    };
    for (const rows of hunk.pieces) {
      rows.forEach((row, at) => {
        if (row.kind === "context") finish();
        else { block.push(row); places.push([rows, at]); }
      });
    }
    // The last hunk can continue on the next page.
    if (index < hunks.length - 1 || received === total) finish();
    return hunk.pieces.map(rows => pages.get(rows));
  });
  // Undefined until the block that begins with this row is complete.
  return Object.assign(mark, { pairs: (first: Row) => compared.get(first) });
}
