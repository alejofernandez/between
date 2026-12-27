// US-037: which parts of an edited line changed. US-054: which lines one line was
// split into or joined from. A hint on top of the exact line diff, from the loaded
// rows only. No rendering here.
import type { JoinedText, Row } from "./contract";
import { word } from "./parts";

// UTF-16 positions in the text of a row, between code points.
export type Range = [start: number, end: number];
// One entry for each row of a page that has marks.
export type PageMarks = readonly (Range[] | undefined)[];

// A block above this many deleted × added rows is not compared.
const maxPairs = 4096;
// A changed middle above this many old × new tokens is marked completely.
const maxCells = 65536;
// A group is one line and this many lines of the other kind at most.
const maxLines = 12;
// The table cells that all comparisons for the groups of one block can use.
const maxGroupCells = 262144;
// A word, a run of white space, or one other code point. A token never ends
// inside a character as it is displayed, because a mark element there would move
// the rest of the line: combining marks and emoji modifiers stay with what is
// before them, and the two letters of a flag stay together.
const token = /[\p{L}\p{M}\p{Nd}_]+(?:\p{Emoji_Modifier}[\p{M}\p{Emoji_Modifier}]*)?|(?:\p{White_Space}(?![\p{M}\p{Emoji_Modifier}]))+|(?:\p{Regional_Indicator}{2}|[^])[\p{M}\p{Emoji_Modifier}]*/gu;
const blank = /^\p{White_Space}+$/u;

type Line = {
  text: string;
  // Equal tokens of one block have equal numbers. White space is negative.
  ids: Int32Array;
  ends: Int32Array;
  // From the first token that is not white space to after the last one. Both are
  // 0 in a blank line.
  start: number;
  end: number;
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
  let position = 0;
  let start = 0;
  let end = 0;
  for (let i = 0; i < tokens.length; i++) {
    const value = tokens[i];
    let id = known.get(value);
    if (id === undefined) known.set(value, id = blank.test(value) ? -known.size - 1 : known.size);
    ids[i] = id;
    ends[i] = position += value.length;
    if (id >= 0) {
      if (end === 0) start = i;
      end = i + 1;
      length += value.length;
      counts.set(id, (counts.get(id) ?? 0) + 1);
      sizes.set(id, value.length);
    }
  }
  return { text, ids, ends, start, end, length, counts, sizes };
}

// One line and the lines it was split into or joined from: its place, its value,
// and how much of the one line it shares.
type Group = { pair: Pair; value: number; share: number };

// The pairs and groups that keep the order of both lists and have the highest
// total value. Only pairs with a value above 0 are used. Of equal choices, the one
// whose groups share more wins, then the one with fewer lines in its groups, then
// the earliest. `groups` has those that begin at each row and column.
function inOrder(rows: number, columns: number, value: (row: number, column: number) => number, groups: Map<number, Group[]>): Pair[] {
  const width = columns + 1;
  // The best choice from each position to the end: its total, share and lines.
  const best = new Float64Array(3 * (rows + 1) * width);
  // Above 0 if this and the best choice after it is better than that at `at`.
  const gain = (at: number, after: number, own: number, share: number, lines: number) =>
    own + best[after] - best[at] || share + best[after + 1] - best[at + 1] || best[at + 2] - lines - best[after + 2];
  const use = (at: number, after: number, own: number, share: number, lines: number) => {
    if (gain(at, after, own, share, lines) <= 0) return;
    best[at] = own + best[after];
    best[at + 1] = share + best[after + 1];
    best[at + 2] = lines + best[after + 2];
  };
  const down = 3 * width;
  for (let i = rows - 1; i >= 0; i--) {
    for (let j = columns - 1; j >= 0; j--) {
      const at = i * down + 3 * j;
      const own = value(i, j);
      use(at, at + down, 0, 0, 0);
      use(at, at + 3, 0, 0, 0);
      if (own > 0) use(at, at + down + 3, own, 0, 0);
      for (const { pair: [, , old, next], value, share } of groups.get(i * columns + j) ?? []) use(at, at + old! * down + 3 * next!, value, share, old! + next!);
    }
  }
  const pairs: Pair[] = [];
  for (let i = 0, j = 0; i < rows && j < columns;) {
    const at = i * down + 3 * j;
    const own = value(i, j);
    const group = groups.get(i * columns + j)?.find(({ pair: [, , old, next], value, share }) => gain(at, at + old! * down + 3 * next!, value, share, old! + next!) === 0);
    if (own > 0 && gain(at, at + down + 3, own, 0, 0) === 0) pairs.push([i++, j++]);
    else if (group) {
      pairs.push(group.pair);
      i += group.pair[2]!;
      j += group.pair[3]!;
    } else if (gain(at, at + down, 0, 0, 0) === 0) i++;
    else j++;
  }
  return pairs;
}

// For every deleted and added line, the length of the words they share, and the
// similarity: twice that over the length of all their words. 0 below the limit of
// 0.5.
function similarities(deleted: (Line | undefined)[], added: (Line | undefined)[], tokens: number) {
  const similarity = new Float64Array(deleted.length * added.length);
  const common = new Float64Array(deleted.length * added.length);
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
      const other = others[j]!;
      let shared = 0;
      for (let k = 0; k < other.length; k += 3) shared += Math.min(own[other[k]], other[k + 1]) * other[k + 2];
      common[i * added.length + j] = shared;
      if (shared > 0 && 4 * shared >= total) similarity[i * added.length + j] = 2 * shared / total;
    });
    for (const id of old.counts.keys()) own[id] = 0;
  });
  return { similarity, common };
}

// One bit for each new token of a middle, for every number of old tokens taken
// from the end. The size is bounded by `maxCells / 32` plus one word per row.
const table = new Uint32Array(2 * (maxCells + 1));
// The columns of each different old token, in the same words.
const columnsOf = new Uint32Array(2 * (maxCells + 1));
// A place for each token of a block. White space is negative.
const placeOf = (id: number) => id < 0 ? -2 * id - 1 : 2 * id;

function bits(word: number) {
  word -= (word >>> 1) & 0x55555555;
  word = (word & 0x33333333) + ((word >>> 2) & 0x33333333);
  return Math.imul((word + (word >>> 4)) & 0x0f0f0f0f, 0x01010101) >>> 24;
}

// Which tokens of a pair are in their longest common subsequence. `numbers` has a
// place for each token of the block, and only zeros before and after.
function common(old: Int32Array, next: Int32Array, numbers: Int32Array): [Uint8Array, Uint8Array] {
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
  let count = 0;
  for (let i = start; i < oldEnd; i++) numbers[placeOf(old[i])] ||= ++count;
  columnsOf.fill(0, 0, (count + 1) * width);
  for (let j = 0; j < columns; j++) {
    const number = numbers[placeOf(next[newEnd - 1 - j])];
    if (number) columnsOf[number * width + (j >>> 5)] |= 1 << (j & 31);
  }
  table.fill(0xffffffff, 0, width);
  for (let i = 1; i <= rows; i++) {
    const from = numbers[placeOf(old[oldEnd - i])] * width;
    const at = i * width;
    let carry = 0;
    for (let w = 0; w < width; w++) {
      const before = table[at - width + w];
      const same = columnsOf[from + w];
      const sum = before + ((before & same) >>> 0) + carry;
      carry = sum > 0xffffffff ? 1 : 0;
      table[at + w] = sum | (before & ~same);
    }
  }
  for (let i = start; i < oldEnd; i++) numbers[placeOf(old[i])] = 0;
  // The common length of the last `taken` old and `count` new tokens.
  const length = (taken: number, count: number) => {
    let result = count;
    const at = taken * width;
    for (let w = 0; w < count >>> 5; w++) result -= bits(table[at + w]);
    if (count & 31) result -= bits(table[at + (count >>> 5)] & ((1 << (count & 31)) - 1));
    return result;
  };
  // The common length of what is left, and the same without its first old token.
  // It is counted again only for another old token, so that this takes no more
  // steps than the table.
  let rest = length(rows, columns);
  let without = length(rows - 1, columns);
  for (let i = 0, j = 0; rest > 0;) {
    const same = old[start + i] === next[start + j];
    if (same || without === rest) {
      if (same) { keep(start + i, start + j++); rest--; }
      if (rest > 0) without = length(rows - ++i - 1, columns - j);
    } else {
      const last = columns - ++j;
      if (!(table[(rows - i - 1) * width + (last >>> 5)] & 1 << (last & 31))) without--;
    }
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

// The tokens of a line without the white space at its start and end, which comes
// with a break.
const trimmed = ({ ids, start, end }: Line) => ids.subarray(start, end);

// The tokens of the lines of one candidate, one after the other.
const tokens = new Int32Array(maxCells);

// Whether a value reaches a limit, also if it is just below it by rounding.
const reaches = (value: number, limit: number) => value > limit - 1e-9;

// The possible groups of a block, by the row and column where they begin. There
// are none if comparing them needs too many cells. The words that single lines
// share, in any order, are at least those that the group shares.
function findGroups(deleted: (Line | undefined)[], added: (Line | undefined)[], { similarity, common: shared }: ReturnType<typeof similarities>, numbers: Int32Array): Map<number, Group[]> {
  const groups = new Map<number, Group[]>();
  let left = maxGroupCells;
  // Each of the first lines with the second ones that follow each other. A blank
  // line has no word, so it is never the first or the last one of a group.
  const search = (ones: (Line | undefined)[], others: (Line | undefined)[], split: boolean) => ones.forEach((one, i) => {
    if (!one || one.length === 0) return;
    const place = (j: number) => split ? i * added.length + j : j * added.length + i;
    const own = trimmed(one);
    // For each of its tokens, the length without white space, and whether it has a
    // letter or digit.
    let sizes: Int32Array | undefined;
    let named: Uint8Array | undefined;
    // How much of the one line each other line shares alone, if it was needed.
    const alone: number[] = [];
    // How much of the one line is shared in order, as a part of its length, and
    // which of its tokens. All work that grows with the length of the lines is
    // here, so its cells are counted before it. The table has whole words of 32
    // columns and one more row, so no comparison counts for nothing.
    const compare = (next: Int32Array): [share: number, kept: Uint8Array] => {
      left -= (own.length + 1) * 32 * Math.ceil(next.length / 32);
      if (left < 0) return [0, new Uint8Array()];
      sizes ??= own.map(id => id < 0 ? 0 : one.sizes.get(id)!);
      const [kept] = common(own, next, numbers);
      let length = 0;
      for (let at = 0; at < own.length; at++) if (kept[at]) length += sizes[at];
      return [length / one.length, kept];
    };
    others.forEach((first, j) => {
      if (left < 0 || !first || first.ids[first.start] !== one.ids[one.start]) return;
      let length = 0;
      let count = 0;
      let single = 0;
      let most = 0;
      // The lines whose tokens are in `tokens`, and how many tokens that is.
      let copied = j;
      let filled = 0;
      for (let k = j; k < others.length && k < j + maxLines; k++) {
        const line = others[k];
        if (!line) return;
        length += line.length;
        if (length > 3 * one.length) return;
        // These lines are too long to compare them exactly.
        if (own.length * (count + line.end - line.start) > maxCells) return;
        count += line.end - line.start;
        single = Math.max(single, similarity[place(k)]);
        most += shared[place(k)];
        if (k === j || line.ids[line.end - 1] !== one.ids[one.end - 1]) continue;
        const possible = (share: number) => {
          const value = 2 * share * one.length / (one.length + length);
          if (reaches(value, 0.6) && reaches(value, single + 0.1)) return true;
          if (one.length < 20 || !reaches(value, 0.5) || !reaches(share, 0.7)) return false;
          for (let at = j; at <= k; at++) {
            // The words that a line shares in any order are at least those in order.
            if (reaches(share, shared[place(at)] / one.length + 0.15)) continue;
            if (!reaches(share, (alone[at] ??= compare(trimmed(others[at]!))[0]) + 0.15)) return false;
          }
          return true;
        };
        if (!possible(Math.min(most / one.length, 1))) continue;
        for (; copied <= k; copied++) {
          tokens.set(trimmed(others[copied]!), filled);
          filled += others[copied]!.end - others[copied]!.start;
        }
        const [share, kept] = compare(tokens.subarray(0, count));
        if (!possible(share)) continue;
        named ??= Uint8Array.from(own, (_, at) => Number(word.test(one.text.slice(one.ends[one.start + at - 1] ?? 0, one.ends[one.start + at]))));
        if (!named.some((value, at) => value && kept[at])) continue;
        const lines = k - j + 1;
        const group: Group = { pair: split ? [i, j, 1, lines] : [j, i, lines, 1], value: Math.max(2 * share * one.length / (one.length + length), single + 0.01), share };
        const before = groups.get(place(j));
        if (before) before.push(group);
        else groups.set(place(j), [group]);
      }
    });
  });
  search(deleted, added, true);
  search(added, deleted, false);
  return left < 0 ? new Map() : groups;
}

// The marks of a group: of the one line, and of each other line. White space at
// the start and the end of a line has none, and in the one line none where the
// others have a break.
function groupMarks(one: Line, lines: readonly Line[], numbers: Int32Array): [Range[] | undefined, (Range[] | undefined)[]] {
  const [own, others] = common(trimmed(one), Int32Array.from(lines.flatMap(line => [...trimmed(line)])), numbers);
  // The line of each kept token, in order.
  const at: number[] = [];
  let from = 0;
  const marks = lines.map((line, index) => {
    const kept = new Uint8Array(line.ids.length).fill(1);
    kept.set(others.subarray(from, from += line.end - line.start), line.start);
    for (let i = line.start; i < line.end; i++) if (kept[i]) at.push(index);
    return ranges(line, kept);
  });
  const kept = new Uint8Array(one.ids.length).fill(1);
  let count = 0;
  own.forEach((value, i) => {
    if (value) count++;
    else if (one.ids[one.start + i] >= 0 || at[count - 1] === at[count]) kept[one.start + i] = 0;
  });
  return [ranges(one, kept), marks];
}

// A pair of similar lines: the positions among the deleted and the added rows of
// their block. A group begins at these positions and says how many rows it has of
// each kind. One of them is 1.
export type Pair = [deleted: number, added: number, old?: number, next?: number];

// The marks of one complete block: deleted and added rows without a context row.
export function markBlock(block: readonly Row[]): (Range[] | undefined)[] {
  return compareBlock(block).marks;
}

export function compareBlock(block: readonly Row[]) {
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
  const words = similarities(old, next, known.size);
  const numbers = new Int32Array(2 * known.size);
  const pairs = inOrder(deleted.length, added.length, (i, j) => words.similarity[i * added.length + j], findGroups(old, next, words, numbers));
  for (const [i, j, olds = 1, news = 1] of pairs) {
    if (olds + news > 2) {
      const split = olds === 1;
      const [one, others] = split ? [old[i]!, next.slice(j, j + news)] : [next[j]!, old.slice(i, i + olds)];
      const [own, found] = groupMarks(one, others as Line[], numbers);
      marks[split ? deleted[i] : added[j]] = own;
      found.forEach((value, at) => marks[split ? added[j + at] : deleted[i + at]] = value);
      continue;
    }
    const [kept, other] = common(old[i]!.ids, next[j]!.ids, numbers);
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
