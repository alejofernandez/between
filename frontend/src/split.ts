// US-038: where each loaded row stands in the side by side view, from the pairs
// and marks of marks.ts. Every row appears, and no rendering happens here.
import type { JoinedText, Row } from "./contract";
import type { Pair, PageMarks, Range } from "./marks";

// The positions in a block that stand in one row of the two sides. A deleted line
// is always on the old side, and an added line on the new side.
export type Place = { old?: number; new?: number };

// The places of one block: deleted and added rows without a context row. The
// pairs are undefined while the block can continue on a page that is not loaded.
export function arrange(block: readonly Row[], pairs: readonly Pair[] | undefined): Place[] {
  const old: number[] = [];
  const next: number[] = [];
  block.forEach((row, index) => (row.kind === "deletion" ? old : next).push(index));
  const places: Place[] = [];
  let i = 0;
  let j = 0;
  // Fills both sides from the top, up to these positions of each.
  const fill = (oldEnd: number, newEnd: number) => {
    while (i < oldEnd || j < newEnd) places.push({ old: i < oldEnd ? old[i++] : undefined, new: j < newEnd ? next[j++] : undefined });
  };
  for (const [deleted, added, olds = 1, news = 1] of pairs ?? []) {
    fill(deleted, added);
    places.push({ old: old[i++], new: next[j++] });
    // The other lines of a group have nothing beside them.
    fill(deleted + olds, added + news);
  }
  fill(old.length, next.length);
  return places;
}

export type Cell = { row: Row; marks?: Range[] };
// The full width is for the lines of an added or deleted file.
export type Line = { full: Cell } | { full?: undefined; old?: Cell; new?: Cell };
// Lines that are rendered together. `first` is the first of their rows.
export type Unit = { first: Row; lines: Line[] };

const unitsOfLines = new WeakMap<readonly Row[], Unit>();
/** Unchanged lines that were shown on request. They always give the same unit. */
export function contextUnit(rows: readonly Row[]): Unit {
  let unit = unitsOfLines.get(rows);
  if (!unit) unitsOfLines.set(rows, unit = { first: rows[0], lines: rows.map(row => ({ old: { row }, new: { row } })) });
  return unit;
}

// Keeps the layout of one diff while its pages arrive. A unit that no later page
// can change is made once: the context rows of a page, the rows of a page of an
// added or deleted file, and a complete block.
export function createSplitLayout() {
  // By the first row of the unit.
  const made = new WeakMap<Row, Unit>();
  // `marks` and `pairs` are those of one marker, after it has seen this detail.
  // `whole` is for an added or deleted file.
  return ({ hunks }: JoinedText, marks: (PageMarks | undefined)[][], pairs: (first: Row) => Pair[] | undefined, whole: boolean): Unit[][] => hunks.map((hunk, h) => {
    const units: Unit[] = [];
    let block: Cell[] = [];
    const finish = () => {
      if (block.length === 0) return;
      const first = block[0].row;
      let unit = made.get(first);
      if (!unit) {
        const paired = pairs(first);
        const cell = (index?: number) => index === undefined ? undefined : block[index];
        unit = { first, lines: arrange(block.map(cell => cell.row), paired).map(place => ({ old: cell(place.old), new: cell(place.new) })) };
        if (paired) made.set(first, unit);
      }
      units.push(unit);
      block = [];
    };
    hunk.pieces.forEach((rows, p) => {
      // The rows of this page that are shown as they are: context, or all.
      let run: Row[] = [];
      const flush = () => {
        if (run.length === 0) return;
        const first = run[0];
        let unit = made.get(first);
        if (!unit) made.set(first, unit = { first, lines: run.map(row => whole ? { full: { row } } : { old: { row }, new: { row } }) });
        units.push(unit);
        run = [];
      };
      rows.forEach((row, at) => {
        if (whole || row.kind === "context") {
          finish();
          run.push(row);
        } else {
          flush();
          block.push({ row, marks: marks[h]?.[p]?.[at] });
        }
      });
      flush();
    });
    finish();
    return units;
  });
}
