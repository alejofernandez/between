// US-039: where the label of each changed function stands in the diff, and its
// words. No rendering happens here.
import type { ChangedFunction, Counts, JoinedHunk, JoinedText, Row } from "./contract";

/** The functions, by their position in the outline, to name before a row. */
export type Labels = Map<Row, number[]>;

const covers = (value: ChangedFunction, row: Row) =>
  (row.old !== null && value.old !== null && row.old >= value.old.start && row.old <= value.old.end) ||
  (row.new !== null && value.new !== null && row.new >= value.new.start && row.new <= value.new.end);

// A label comes before the first loaded row of its function. In a block with
// deleted and added rows it comes before the block, because the pairs in it can
// belong to different functions.
export function placeLabels({ hunks, outline }: Pick<JoinedText, "outline"> & { hunks: Pick<JoinedHunk, "pieces">[] }): Labels {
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
  for (const { pieces } of hunks) {
    let block: { row: Row; starts: number[] }[] = [];
    const finish = () => {
      const mixed = block.some(({ row }) => row.kind === "deletion") && block.some(({ row }) => row.kind === "addition");
      if (mixed) block.flatMap(({ starts }) => starts).sort((a, b) => a - b).forEach(index => place(block[0].row, index));
      else for (const { row, starts } of block) starts.forEach(index => place(row, index));
      block = [];
    };
    for (const rows of pieces) for (const row of rows) {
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
      starts.sort((a, b) => a - b);
      if (row.kind === "context") {
        finish();
        starts.forEach(index => place(row, index));
      } else block.push({ row, starts });
    }
    finish();
  }
  return labels;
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
