// US-052: the panel that scrolls. It finds the cards around the visible part, and
// keeps the code in place when something above it changes its height.
import type { Near } from "./wanted";

/** The row elements of both views, in the order of reading. */
export const shownRows = ".diff-row, .split-row";
const lines = `${shownRows}, .gap-row`;

export const lineNumbers = (row: Element) => ["old", "new"].map(side => row.querySelector(`.${side}-number`)?.textContent);

// A docked header of a card covers the top of the panel. Every header has the
// same height.
const barHeight = (panel: Element) => panel.querySelector(".detail-bar")!.getBoundingClientRect().height;

/** The top of what can be seen of the code in the panel. */
export const visibleTop = (panel: Element) => panel.getBoundingClientRect().top + barHeight(panel);

// The first element for which this is true. It is true for all that follow, so a
// long list needs only a few measurements.
function firstOf<T>(items: ArrayLike<T>, test: (box: DOMRect) => boolean) {
  let low = 0;
  let high = items.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (test((items[middle] as Element).getBoundingClientRect())) high = middle;
    else low = middle + 1;
  }
  return low;
}

const cardsOf = (panel: Element) => panel.querySelector(".cards")!.children;

// What stays in place: the first visible line, found again by its numbers or its
// gap, or a card. `offset` is from the top of the visible code. `end` is where a
// card ends, for when it becomes too short to be seen. `followed` is for a card
// whose header is above the panel, with other cards visible below it.
type Line = { row: Element; offset: number; height: number; gap: string | null; numbers: (string | null | undefined)[] };
type Anchor = { card: Element; offset: number; end?: number; followed?: boolean; line?: Line };

// Where a card is, from the top of the panel.
const offsetOf = (panel: Element, card: Element) => card.getBoundingClientRect().top - panel.getBoundingClientRect().top;

// The first line that can be seen in any card. Without one, the first card stays.
// Who scrolls `up` comes from below: the end of the last card then stays, so that
// a file that loads there grows upwards and is met at its end.
function firstVisible(panel: Element, up: boolean): Anchor {
  const cards = cardsOf(panel);
  const box = panel.getBoundingClientRect();
  const top = visibleTop(panel);
  const first = firstOf(cards, card => card.bottom > box.top);
  let last = first;
  for (let at = first; at < cards.length && cards[at].getBoundingClientRect().top < box.bottom; at++) {
    last = at;
    const card = cards[at];
    const rows = card.querySelectorAll(lines);
    const row = rows[firstOf(rows, row => row.bottom > top + 1)];
    // The rows of a collapsed card have no box, so none is found there.
    const place = row?.getBoundingClientRect();
    if (!place || place.top >= box.bottom) continue;
    const gap = row.getAttribute("data-gap");
    // When the gap is closed, its first hidden line takes its place.
    const numbers = gap ? [undefined, row.getAttribute("data-first")] : lineNumbers(row);
    return { card, offset: offsetOf(panel, card), line: { row, offset: place.top - top, height: place.height, gap, numbers } };
  }
  const at = Math.min(up ? last : first, cards.length - 1);
  const offset = offsetOf(panel, cards[at]);
  const followed = up || offset < 0 && at + 1 < cards.length && cards[at + 1].getBoundingClientRect().top < box.bottom;
  return { card: cards[at], offset, end: offset + cards[at].getBoundingClientRect().height, followed };
}

const isSame = (row: Element, numbers: Line["numbers"]) => lineNumbers(row).some((number, side) => number && number === numbers[side]);

// The element of the line after a change. Other cards have the same numbers of
// gaps and lines. Lines of both sides can be apart in the other view, and the
// first one is used.
function rowAgain(card: Element, { row, gap, numbers }: Line) {
  if (card.classList.contains("collapsed")) return undefined;
  if (row.isConnected && (gap ? row.getAttribute("data-gap") === gap : isSame(row, numbers))) return row;
  return (gap && card.querySelector(`[data-gap="${gap}"]`)) || [...card.querySelectorAll(shownRows)].find(row => isSame(row, numbers));
}

export function createPlace() {
  // The position that the viewer left. A scroll event at this position is the
  // late one of its own scrolling, also after the browser rounded or limited it.
  let left = 0;
  // Empty space below the cards, while the code can only stay with it.
  let room = 0;
  // How far the last position is from the wanted one, because of rounding. It is
  // made good by a later change, so that many of them do not add up.
  let owed = 0;
  // Whether the reader last scrolled up. At the start nobody comes from below.
  let up = false;
  const rising = (panel: Element) => up && panel.scrollTop > 0;
  // What was first visible, for a change of size.
  let noted: Anchor | undefined;

  const find = () => document.querySelector<HTMLElement>(".file-detail") ?? undefined;
  function setRoom(panel: Element, value: number) {
    if (value === room) return;
    room = value;
    panel.querySelector<HTMLElement>(".room")!.style.height = `${value}px`;
  }
  // What is below the visible part can go without moving anything.
  function trimRoom(panel: Element) {
    if (room > 0) setRoom(panel, Math.max(0, Math.ceil(room - (panel.scrollHeight - panel.clientHeight - panel.scrollTop))));
  }
  // Scrolls by this much. Where the panel ends before, room below the cards makes
  // up for what is missing, except for the part that is `allowed` to be.
  // It scrolls once, to a whole pixel: WebKit rounds down, and can repeat the
  // second of two scrolls in one frame. `scrollBy` lets a scrolling that is under
  // way continue. It never asks for more than the panel can scroll: WebKit would
  // limit the page, but not the position from which the next turn of the wheel starts.
  function move(panel: Element, by: number, allowed = 0) {
    if (by !== 0) {
      const target = Math.round(panel.scrollTop + by);
      const end = () => panel.scrollHeight - panel.clientHeight;
      const missing = Math.ceil(target - end() - allowed);
      if (missing > 0) setRoom(panel, room + missing);
      const top = Math.max(0, Math.min(target, end())) - panel.scrollTop;
      if (top !== 0) panel.scrollBy({ top, behavior: "instant" });
    }
    trimRoom(panel);
    left = panel.scrollTop;
  }
  // Makes a change, and puts what is held back to its place.
  function hold(panel: Element, { card, offset, end, followed, line }: Anchor, change: () => void, whole = false) {
    change();
    const row = line && rowAgain(card, line);
    const height = (row ?? card).getBoundingClientRect().height;
    // The panel itself moves when the list above it is hidden.
    const place = () => row ? row.getBoundingClientRect().top - visibleTop(panel) : offsetOf(panel, card);
    // A distance of whole pixels needs no rounding. To make good for an earlier one
    // would then be a movement of its own, so it waits for another change.
    const due = (place() - (row ? line!.offset : offset)) % 1 === 0 ? 0 : owed;
    // A line that became shorter stays in the visible part. Another one does not
    // move, also if less than 2 pixels of it can be seen.
    const least = row && height !== line!.height ? 2 - height : -Infinity;
    const wanted = row ? Math.max(whole ? 0 : -Infinity, line!.offset - due, least) :
      // What follows a card stays. A card that became too short to be seen comes back
      // into view for the person who collapsed it.
      followed || offset + height < barHeight(panel) + 2 ? (end === undefined ? 0 : end - height - due) : offset - due;
    move(panel, place() - wanted);
    const rest = place() - wanted + owed - due;
    owed = Math.abs(rest) < 1 ? rest : 0;
  }

  return {
    /** Whether the reader has scrolled since the viewer did, or last asked. */
    moved() {
      const panel = find();
      if (!panel || panel.scrollTop === left) return false;
      // Firefox can still settle by a part of a pixel, which is no direction.
      if (Math.abs(panel.scrollTop - left) > 0.1) up = panel.scrollTop < left;
      trimRoom(panel);
      left = panel.scrollTop;
      owed = 0;
      return true;
    },
    /** Remembers what is first visible, or with `wanted` false forgets it. */
    note(wanted: boolean) {
      const panel = wanted ? find() : undefined;
      noted = panel && firstVisible(panel, rising(panel));
    },
    /** `keep` for a change of the size of the window. The code already has its new
     * width when anyone hears of it, so what was noted before stays in place. */
    resized(change: () => void) {
      const panel = find();
      if (!panel) return change();
      hold(panel, noted?.card.isConnected ? noted : firstVisible(panel, rising(panel)), change, true);
    },
    /** For a panel that was created again. */
    reset() { left = find()?.scrollTop ?? 0; room = 0; owed = 0; up = false; },
    atStart: () => (find()?.scrollTop ?? 0) === 0,
    /** Whether the header of this card is at the top. */
    isAtTop(card: number) {
      const panel = find()!;
      return Math.abs(offsetOf(panel, cardsOf(panel)[card])) < 1;
    },
    /** Puts the header of this card at the top, as far as the panel can scroll. */
    show(card: number) {
      const panel = find()!;
      move(panel, offsetOf(panel, cardsOf(panel)[card]), Infinity);
      owed = 0;
      up = false;
    },
    /** Makes a change and keeps the code where it is. With `whole`, a line that was
     * partly above the edge moves to it, because the two views have rows of
     * different heights. A line that wraps less after a change of width stays in
     * the visible part. */
    keep(change: () => void, whole = false) {
      const panel = find();
      if (!panel) return change();
      hold(panel, firstVisible(panel, rising(panel)), change, whole);
    },
    /** The same for what a person does with one card: its header stays, if any of
     * the card is visible. */
    keepCard(index: number, change: () => void) {
      const panel = find()!;
      const card = cardsOf(panel)[index];
      const box = card.getBoundingClientRect(), all = panel.getBoundingClientRect();
      const visible = box.bottom > all.top && box.top < all.bottom;
      hold(panel, visible ? { card, offset: offsetOf(panel, card) } : firstVisible(panel, rising(panel)), change);
    },
    /** Makes a change and puts the header of this card at the top. Where the panel
     * cannot scroll far enough, the card at least does not move down. */
    keepAtTop(index: number, change: () => void) {
      const panel = find()!;
      const card = cardsOf(panel)[index];
      const earlier = offsetOf(panel, card);
      change();
      move(panel, offsetOf(panel, card), Math.max(0, earlier));
      owed = 0;
    },
    /** The cards that can be seen, and those within one panel height around them. */
    near(): Near {
      const panel = find()!;
      const cards = cardsOf(panel);
      const { top, bottom, height } = panel.getBoundingClientRect();
      const from = (edge: number) => Math.min(firstOf(cards, card => card.bottom > edge + 1), cards.length - 1);
      const to = (edge: number) => firstOf(cards, card => card.top >= edge) - 1;
      return { above: from(top - height), first: from(top), last: to(bottom), below: to(bottom + height), up: rising(panel) };
    },
  };
}
