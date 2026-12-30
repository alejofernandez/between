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
  if (hidden === 0) return [];
  // If not all lines fit in one reply, the first ones are next to a change.
  if (hidden <= 20) return [{ edge: changeAbove ? "start" : "end", count: hidden, all: true }];
  const part = (edge: Edge) => ({ edge, count: hidden <= limits.contextLines ? 20 : 100, all: false });
  return [...changeAbove ? [part("start")] : [], ...changeBelow ? [part("end")] : []];
}

/** The hidden lines to request next, from one edge of a gap. */
export type Lines = { gap: number; start: number; count: number; edge: Edge };

/** Of all the lines from `first` to `last` on the new side, those to request next:
 * in the first gap that still hides some of them and has not failed. Lines are
 * always shown next to others that are shown. So a range inside a gap gives
 * nothing, and a function that a row names never has one. */
export function nextLines(gaps: readonly (Gap | undefined)[], first: number, last: number): Lines | undefined {
  for (const gap of gaps) {
    if (!gap || gap.failed) continue;
    const end = gap.start + gap.hidden - 1;
    const from = Math.max(first, gap.start);
    const to = Math.min(last, end);
    if (from > to || (from > gap.start && to < end)) continue;
    const count = Math.min(to - from + 1, limits.contextLines);
    // Below the row of the gap if possible, so that the row stays in its place.
    return to === end && (gap.changeBelow || from > gap.start) ? { gap: gap.id, start: to - count + 1, count, edge: "end" } : { gap: gap.id, start: from, count, edge: "start" };
  }
}

/** Why some of the lines from `first` to `last` cannot be shown: a gap has failed,
 * or they are after the last loaded row. */
export function missingLines(detail: JoinedText, context: ShownContext | undefined, first: number, last: number) {
  const { newStart, newCount } = detail.hunks[detail.hunks.length - 1];
  return {
    failed: findGaps(detail, context).some(gap => gap?.failed && gap.start <= last && gap.start + gap.hidden > first),
    later: detail.received < detail.total && last >= newStart + Math.max(newCount, 1),
  };
}

/** Whether every line from `first` to `last` of one side is shown. */
export function showsLines(detail: JoinedText, context: ShownContext | undefined, side: "old" | "new", first: number, last: number) {
  const pages = [...detail.hunks.flatMap(hunk => hunk.pieces), ...[...context?.values() ?? []].flatMap(({ above, below }) => [...above, ...below])];
  let found = 0;
  for (const rows of pages) for (const { [side]: line } of rows) if (line !== null && first <= line && line <= last) found++;
  return found === last - first + 1;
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
