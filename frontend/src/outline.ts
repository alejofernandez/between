// US-039: where the label of each changed function stands in the diff, and its
// words. US-048: which rows of hidden lines name a function. No rendering
// happens here.
import type { Gap } from "./context";
import type { ChangedFunction, Counts, JoinedHunk, JoinedText, Row, Span } from "./contract";
import type { Pair } from "./marks";
import { blockParts } from "./parts";

/** The functions, by their position in the outline, to name before a row. */
export type Labels = Map<Row, number[]>;

const covers = (value: ChangedFunction, row: Row) =>
  (row.old !== null && value.old !== null && row.old >= value.old.start && row.old <= value.old.end) ||
  (row.new !== null && value.new !== null && row.new >= value.new.start && row.new <= value.new.end);

// A label comes before the first shown row of its function. In a part of a block
// with deleted and added rows it comes before the part, because the pairs in it
// can belong to different functions. `pairs` is of the marker that has seen these
// rows.
export function placeLabels({ hunks, outline }: Pick<JoinedText, "outline"> & { hunks: Pick<JoinedHunk, "pieces">[] }, pairs: (first: Row) => readonly Pair[] | undefined): Labels {
  const labels: Labels = new Map();
  if (!outline) return labels;
  const { functions } = outline;
  const place = (row: Row, index: number) => {
    const before = labels.get(row);
    if (before) before.push(index);
    else labels.set(row, [index]);
  };
  // The functions of each side in the order of their lines, and the first one
  // that does not end before the current row.
  const sides = (["old", "new"] as const).map(side => ({
    side, at: 0,
    order: functions.map((_, index) => index).filter(index => functions[index][side]).sort((a, b) => functions[a][side]!.start - functions[b][side]!.start),
  }));
  const placed = new Set<number>();
  // The functions that begin at a row. The rows must come in the order shown,
  // which keeps the order of the lines of each side.
  const startsAt = (row: Row) => {
    const starts: number[] = [];
    for (const entry of sides) {
      const line = row[entry.side];
      if (line === null) continue;
      while (entry.at < entry.order.length && functions[entry.order[entry.at]][entry.side]!.end < line) entry.at++;
      const index = entry.order[entry.at];
      if (index !== undefined && !placed.has(index) && covers(functions[index], row)) {
        placed.add(index);
        starts.push(index);
      }
    }
    return starts.sort((a, b) => a - b);
  };
  for (const { pieces } of hunks) {
    let block: Row[] = [];
    const finish = () => {
      if (block.length === 0) return;
      for (const { rows, mixed } of blockParts(block, pairs(block[0]), functions)) {
        if (mixed) rows.flatMap(at => startsAt(block[at])).sort((a, b) => a - b).forEach(index => place(block[rows[0]], index));
        else for (const at of rows) startsAt(block[at]).forEach(index => place(block[at], index));
      }
      block = [];
    };
    for (const rows of pieces) for (const row of rows) {
      if (row.kind === "context") {
        finish();
        startsAt(row).forEach(index => place(row, index));
      } else block.push(row);
    }
    finish();
  }
  return labels;
}

// The function that a row of hidden lines names, by its position in the outline.
// With `label`, the row has its label and is its target.
export type GapName = { index: number; label: boolean };

const inside = (span: Span | null, line: number | null) => span !== null && line !== null && line >= span.start && line <= span.end;

// The row of hidden lines names the function that the next shown line is inside,
// on both sides, so only an unchanged line can give a name. A label that would
// stand before that line moves into the row, and `rows` is the labels without it.
// Else the label of the function is further up. `placed` is of placeLabels, and
// the gaps are those around the hunks, in order.
export function nameGaps({ hunks, outline }: Parameters<typeof placeLabels>[0], gaps: (Pick<Gap, "hidden" | "below"> | undefined)[], placed: Labels): { rows: Labels; names: (GapName | undefined)[] } {
  const rows: Labels = new Map(placed);
  const names = gaps.map((gap, at) => {
    // A closed gap has no row.
    const next = gap && gap.hidden > 0 ? gap.below[0]?.[0] ?? hunks[at]?.pieces[0][0] : undefined;
    if (!next || !outline) return undefined;
    const index = outline.functions.findIndex(value => inside(value.old, next.old) && inside(value.new, next.new));
    if (index < 0) return undefined;
    const before = rows.get(next) ?? [];
    const label = before.includes(index);
    if (label) {
      const others = before.filter(other => other !== index);
      if (others.length > 0) rows.set(next, others);
      else rows.delete(next);
    }
    return { index, label };
  });
  return { rows, names };
}

/** Changes when the labels of these rows change. */
export function labelKey(rows: Iterable<Row | undefined>, labels: Labels): string {
  if (labels.size === 0) return "";
  let key = "";
  let position = 0;
  for (const row of rows) {
    const found = row && labels.get(row);
    if (found) key += `${position}:${found.join()};`;
    position++;
  }
  return key;
}

/** For example `3 lines added, 1 removed`. */
export function countWords({ deletions, additions }: Counts, count: (value: number) => string): string {
  const lines = (value: number) => `${count(value)} ${value === 1 ? "line" : "lines"}`;
  if (additions === 0) return `${lines(deletions)} removed`;
  return `${lines(additions)} added${deletions === 0 ? "" : `, ${count(deletions)} removed`}`;
}
