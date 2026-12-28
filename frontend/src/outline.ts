// US-039: the functions that changed, and the words of their list. US-048 and
// US-055: which rows of hidden lines name a function. No rendering happens here.
import type { Gap } from "./context";
import type { ChangedFunction, Counts, JoinedHunk, JoinedText, Row, Span } from "./contract";

const inside = (span: Span | null, line: number | null) => span !== null && line !== null && line >= span.start && line <= span.end;

/** Whether a line belongs to a function, by its number on either side. */
export const covers = (value: ChangedFunction, old: number | null, next: number | null) => inside(value.old, old) || inside(value.new, next);

/** The functions with a line that is shown, by their position in the outline. The
 * gaps are those around the hunks, in order. */
export function loadedFunctions({ hunks, outline }: Pick<JoinedText, "outline" | "hunks">, gaps: (Pick<Gap, "above" | "below"> | undefined)[]): Set<number> {
  // Lines that follow each other on both sides.
  const spans: { old: Span; new: Span }[] = [
    ...hunks.map(({ oldStart, oldCount, newStart, newCount }) => ({ old: { start: oldStart, end: oldStart + oldCount - 1 }, new: { start: newStart, end: newStart + newCount - 1 } })),
    ...gaps.flatMap(gap => gap ? [...gap.above, ...gap.below] : []).map(rows => {
      const [first, last] = [rows[0], rows[rows.length - 1]];
      return { old: { start: first.old!, end: last.old! }, new: { start: first.new!, end: last.new! } };
    }),
  ];
  const meet = (value: Span | null, span: Span) => value !== null && span.start <= span.end && value.start <= span.end && span.start <= value.end;
  const loaded = new Set<number>();
  outline?.functions.forEach((value, index) => { if (spans.some(span => meet(value.old, span.old) || meet(value.new, span.new))) loaded.add(index); });
  return loaded;
}

/** The innermost function that a line is in, by its position in the outline, or
 * -1. Ranges are inside each other in the same way in both versions, so the new
 * number of a line decides if it is in a function there. */
export function innermost(functions: readonly ChangedFunction[], old: number | null, next: number | null): number {
  let found = -1;
  for (const [side, line] of [["new", next], ["old", old]] as const) {
    functions.forEach((value, index) => { if (inside(value[side], line) && (found < 0 || value[side]!.start > functions[found][side]!.start)) found = index; });
    if (found >= 0) break;
  }
  return found;
}

/** The function that each row of hidden lines names, by its position in the
 * outline: the one with the first changed line below it, before the next such
 * row. None if that line is in no function. */
export function nameGaps({ hunks, outline }: Pick<JoinedText, "outline"> & { hunks: Pick<JoinedHunk, "pieces">[] }, gaps: (Pick<Gap, "hidden"> | undefined)[]): (number | undefined)[] {
  const names: (number | undefined)[] = gaps.map(() => undefined);
  // From the end, the first changed line before the next row. Lines that are
  // shown on request never have a change.
  let changed: Row | undefined;
  for (let at = gaps.length - 1; at >= 0; at--) {
    for (const rows of hunks[at]?.pieces ?? []) {
      const found = rows.find(row => row.kind !== "context");
      if (found) { changed = found; break; }
    }
    // A closed gap has no row.
    if (!gaps[at] || gaps[at]!.hidden === 0) continue;
    const index = changed && outline ? innermost(outline.functions, changed.old, changed.new) : -1;
    if (index >= 0) names[at] = index;
    changed = undefined;
  }
  return names;
}

/** For example `3 lines added, 1 removed`. */
export function countWords({ deletions, additions }: Counts, count: (value: number) => string): string {
  const lines = (value: number) => `${count(value)} ${value === 1 ? "line" : "lines"}`;
  if (additions === 0) return `${lines(deletions)} removed`;
  return `${lines(additions)} added${deletions === 0 ? "" : `, ${count(deletions)} removed`}`;
}
