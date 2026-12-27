// US-039: the functions that changed, and the words of their list. US-048: which
// rows of hidden lines name a function. No rendering happens here.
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

/** The function that each row of hidden lines names, by its position in the
 * outline: the one that the next shown line is inside, on both sides. So only an
 * unchanged line can give a name. */
export function nameGaps({ hunks, outline }: Pick<JoinedText, "outline"> & { hunks: Pick<JoinedHunk, "pieces">[] }, gaps: (Pick<Gap, "hidden" | "below"> | undefined)[]): (number | undefined)[] {
  return gaps.map((gap, at) => {
    // A closed gap has no row.
    const next: Row | undefined = gap && gap.hidden > 0 ? gap.below[0]?.[0] ?? hunks[at]?.pieces[0][0] : undefined;
    const index = next && outline ? outline.functions.findIndex(value => inside(value.old, next.old) && inside(value.new, next.new)) : -1;
    return index < 0 ? undefined : index;
  });
}

/** For example `3 lines added, 1 removed`. */
export function countWords({ deletions, additions }: Counts, count: (value: number) => string): string {
  const lines = (value: number) => `${count(value)} ${value === 1 ? "line" : "lines"}`;
  if (additions === 0) return `${lines(deletions)} removed`;
  return `${lines(additions)} added${deletions === 0 ? "" : `, ${count(deletions)} removed`}`;
}
