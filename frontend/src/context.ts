// US-041: the unchanged lines that a diff leaves out, and those shown on request.
// They stay apart from the diff itself. No rendering happens here.
import { limits, type Edge, type JoinedText, type Reason, type Row } from "./contract";

// The lines shown at both ends of one gap, as they arrived.
export type ShownGap = { above: Row[][]; below: Row[][]; failed?: Reason };
/** By the first line of the gap on the new side, which never changes. */
export type ShownContext = ReadonlyMap<number, ShownGap>;
/** One gap, with the lines of the new side that are still hidden, if any. */
export type Gap = ShownGap & { id: number; start: number; hidden: number; changeAbove: boolean; changeBelow: boolean };

const size = (pages: Row[][]) => pages.reduce((sum, rows) => sum + rows.length, 0);

/** The gap before each hunk, and then the one after the last. Nothing is known
 * about the lines after the last hunk while pages are missing. */
export function findGaps({ hunks, total, received, rest }: JoinedText, context?: ShownContext): (Gap | undefined)[] {
  const gap = (id: number, lines: number, changeAbove: boolean, changeBelow: boolean): Gap | undefined => {
    if (lines === 0) return undefined;
    const shown = context?.get(id) ?? { above: [], below: [] };
    return { ...shown, id, start: id + size(shown.above), hidden: lines - size(shown.above) - size(shown.below), changeAbove, changeBelow };
  };
  let next = 1;
  const result = hunks.map(({ newStart, newCount }, index) => {
    const start = newCount > 0 ? newStart : newStart + 1;
    const before = gap(next, start - next, index > 0, true);
    next = start + newCount;
    return before;
  });
  return [...result, received === total ? gap(next, rest, true, false) : undefined];
}

export type Choice = { edge: Edge; count: number; all: boolean };

/** What a person can show of a gap, from its top to its bottom. */
export function choicesOf({ hidden, changeAbove, changeBelow }: Gap): Choice[] {
  const all = hidden <= limits.contextLines;
  const count = all ? 20 : 100;
  const part = (edge: Edge) => ({ edge, count, all: false });
  return [
    ...hidden > 20 && changeAbove ? [part("start")] : [],
    // If not all lines fit in one reply, the first ones are next to a change.
    ...all && hidden > 0 ? [{ edge: changeAbove ? "start" : "end", count: hidden, all } as const] : [],
    ...hidden > 20 && changeBelow ? [part("end")] : [],
  ];
}

function change(context: ShownContext | undefined, id: number, next: (shown: ShownGap) => ShownGap): ShownContext {
  return new Map(context).set(id, next(context?.get(id) ?? { above: [], below: [] }));
}

export function addLines(context: ShownContext | undefined, id: number, edge: Edge, rows: Row[]): ShownContext {
  return change(context, id, ({ above, below }) => edge === "start" ? { above: [...above, rows], below } : { above, below: [rows, ...below] });
}

export function failLines(context: ShownContext | undefined, id: number, failed: Reason): ShownContext {
  return change(context, id, shown => ({ ...shown, failed }));
}
