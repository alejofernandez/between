// US-047: the order of the rows of a block in the unified view, so that an edited
// line stays next to its new version. No rendering happens here.
import type { ChangedFunction, JoinedText, Row } from "./contract";
import type { Pair, PageMarks } from "./marks";

// The positions of the rows of one part of a block, in the order they are shown.
export type Part = { rows: number[] };

// A run of lines of one kind becomes a part of its own from this length.
const ownPart = 3;
export const word = /[\p{L}\p{Nd}]/u;

// Whether rows of one kind have every line of an added or removed function, with
// the comments above it. The lines of their side follow each other, so the first
// and the last row are enough.
function holdsFunction(first: Row, last: Row, functions: readonly ChangedFunction[]) {
  return functions.some(({ change, old, new: next }) => {
    if (change === "changed") return false;
    const side = change === "added" ? "new" : "old";
    const { start, end } = (change === "added" ? next : old)!;
    return first[side] !== null && first[side] <= start && end <= last[side]!;
  });
}

// The parts of a block: deleted and added rows without a context row. The pairs
// are undefined while the block can continue on a page that is not loaded. The
// functions are those of the outline, if there is one.
//
// Only a pair or a group with a letter or digit on both sides holds its lines
// together. The lines between such pairs must be of one kind, or nothing is
// divided: rewritten code has both, and the pairs around it are often chance. A
// run of one kind is a part of its own from 3 lines, or if it holds a whole added
// or removed function, so that the function stays together.
// Inside a part the removed lines come first, so the lines of each kind never
// change their order.
export function blockParts(block: readonly Row[], pairs: readonly Pair[] | undefined, functions: readonly ChangedFunction[] | undefined): Part[] {
  const old: number[] = [];
  const next: number[] = [];
  block.forEach((row, index) => (row.kind === "deletion" ? old : next).push(index));
  const whole = () => [{ rows: block.map((_, index) => index) }];
  const named = (rows: number[]) => rows.some(index => word.test(block[index].text));
  const anchors = (pairs ?? []).filter(([deleted, added, olds = 1, news = 1]) => named(old.slice(deleted, deleted + olds)) && named(next.slice(added, added + news)));
  if (anchors.length === 0) return whole();
  // Where the parts begin and end, as positions among the old and new lines.
  const bounds: Pair[] = [[0, 0]];
  let i = 0;
  let j = 0;
  for (const [deleted, added, olds = 1, news = 1] of [...anchors, [old.length, next.length] as Pair]) {
    const removed = deleted - i;
    const inserted = added - j;
    if (removed > 0 && inserted > 0) return whole();
    const length = removed + inserted;
    const gap = removed > 0 ? old.slice(i, deleted) : next.slice(j, added);
    if (length >= ownPart || (length > 0 && functions && holdsFunction(block[gap[0]], block[gap[length - 1]], functions))) bounds.push([i, j], [deleted, added]);
    i = deleted + olds;
    j = added + news;
  }
  if (bounds.length === 1) return whole();
  bounds.push([old.length, next.length]);
  return bounds.slice(1).flatMap(([deleted, added], at) => {
    const [fromOld, fromNew] = bounds[at];
    const removed = old.slice(fromOld, deleted);
    const inserted = next.slice(fromNew, added);
    return removed.length + inserted.length === 0 ? [] : [{ rows: [...removed, ...inserted] }];
  });
}

// The rows that stand where one loaded page stands. Its key is its first loaded
// row, which stays when its rows change.
export type Piece = { key: Row; rows: Row[]; marks?: PageMarks };

// Keeps the order of one diff while its pages arrive. A block is ordered once,
// when it is complete. Its rows can then move between its pages, and each page
// keeps its number of rows. A page without such a move is returned as it is.
export function createUnifiedLayout() {
  // By the first row of a complete block: the position that is shown at each.
  const orders = new WeakMap<Row, number[]>();
  // The last moved rows of each page.
  const made = new WeakMap<Row[], { marks?: PageMarks; piece: Piece }>();
  // `marks` and `pairs` are those of one marker, after it has seen this detail.
  return ({ hunks, outline }: JoinedText, marks: (PageMarks | undefined)[][], pairs: (first: Row) => Pair[] | undefined): Piece[][] => hunks.map((hunk, h) => {
    // By position in the hunk, where another row is shown.
    const moved = new Map<number, number>();
    let block: Row[] = [];
    let start = 0;
    let position = 0;
    const finish = () => {
      if (block.length === 0) return;
      let order = orders.get(block[0]);
      const paired = order ? undefined : pairs(block[0]);
      if (paired) orders.set(block[0], order = blockParts(block, paired, outline?.functions).flatMap(part => part.rows));
      order?.forEach((from, to) => { if (from !== to) moved.set(start + to, start + from); });
      block = [];
    };
    for (const rows of hunk.pieces) for (const row of rows) {
      if (row.kind === "context") finish();
      else {
        if (block.length === 0) start = position;
        block.push(row);
      }
      position++;
    }
    finish();
    if (moved.size === 0) return hunk.pieces.map((rows, p) => ({ key: rows[0], rows, marks: marks[h][p] }));
    const all = hunk.pieces.flat();
    const found = hunk.pieces.flatMap((rows, p) => rows.map((_, at) => marks[h][p]?.[at]));
    let offset = 0;
    return hunk.pieces.map((rows, p) => {
      const from = rows.map((_, at) => moved.get(offset + at) ?? offset + at);
      offset += rows.length;
      if (from.every((position, at) => all[position] === rows[at])) return { key: rows[0], rows, marks: marks[h][p] };
      const earlier = made.get(rows);
      if (earlier && earlier.marks === marks[h][p] && from.every((position, at) => all[position] === earlier.piece.rows[at])) return earlier.piece;
      const piece = { key: rows[0], rows: from.map(position => all[position]), marks: from.map(position => found[position]) };
      made.set(rows, { marks: marks[h][p], piece });
      return piece;
    });
  });
}
