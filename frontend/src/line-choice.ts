// US-073: line numbers as buttons in a review. The rows only have the buttons.
// Everything about them is here, with one listener for all files, so that a large
// diff has no listener for each row and is not rendered again for a mark.
import type { Place } from "./contract";
import { shownRows } from "./panel";

type Side = Place["side"];
export type Line = { fileId: string; side: Side; line: number };

const buttons = ".line-button";
const sideOf = (button: Element): Side => button.parentElement!.classList.contains("old-number") ? "old" : "new";
const lineOf = (button: Element) => Number(button.textContent);
const cardOf = (button: Element) => button.closest<HTMLElement>("[data-file-id]")!;
const buttonIn = (row: Element, side: Side) => row.querySelector<HTMLElement>(`.${side}-number > ${buttons}`);

// Only one number of a file is a stop of the Tab key. The arrow keys move from it,
// and the stop moves with the focus.
function setStop(button: HTMLElement) {
  for (const earlier of cardOf(button).querySelectorAll<HTMLElement>(`${buttons}[tabindex="0"]`)) earlier.tabIndex = -1;
  button.tabIndex = 0;
}

/** After rows were added or replaced, the file still has its one stop. */
export function keepStop(content: Element) {
  if (content.querySelector(`${buttons}[tabindex="0"]`)) return;
  const first = content.querySelector<HTMLElement>(buttons);
  if (first) first.tabIndex = 0;
}

/** Marks the lines of one file with a comment, and the one from which a range
 * can start. What a mark says is also in the name of the button. */
export function markLines(content: Element, places: readonly Place[], start: Line | undefined) {
  for (const cell of content.querySelectorAll(".line-number:is(.commented, .chosen)")) {
    cell.classList.remove("commented", "chosen");
    name(cell.firstElementChild!, "");
  }
  if (places.length === 0 && !start) return;
  for (const button of content.querySelectorAll(buttons)) {
    const side = sideOf(button), line = lineOf(button);
    const commented = places.some(place => place.side === side && place.first <= line && line <= place.last);
    const chosen = start?.side === side && start.line === line;
    if (commented) button.parentElement!.classList.add("commented");
    if (chosen) button.parentElement!.classList.add("chosen");
    if (commented || chosen) name(button, commented ? ", has a comment" : ", start of a range");
  }
}
export const buttonName = (side: Side, line: number) => `Comment on ${side} line ${line}`;
const name = (button: Element, more: string) => button.setAttribute("aria-label", buttonName(sideOf(button), lineOf(button)) + more);

function next(button: HTMLElement, key: string): HTMLElement | null | undefined {
  const side = sideOf(button);
  const row = button.closest(shownRows)!;
  if (key === "ArrowLeft") return buttonIn(row, "old");
  if (key === "ArrowRight") return buttonIn(row, "new");
  const all = [...cardOf(button).querySelectorAll<HTMLElement>(`.${side}-number > ${buttons}`)];
  if (key === "Home") return all[0];
  if (key === "End") return all[all.length - 1];
  const at = all.indexOf(button);
  return key === "ArrowUp" ? all[at - 1] : key === "ArrowDown" ? all[at + 1] : undefined;
}

// The panel of the host takes the focus, and then this document has none.
let pressed: HTMLElement | undefined;
/** The focus comes back to this window, and here to the number that was pressed. */
export function returnFocus() {
  if (document.activeElement === document.body) pressed?.focus({ preventScroll: true });
  pressed = undefined;
}

/** That panel makes this window lower. The line it is about stays in view,
 * also when the panel grows with more lines. */
export function keepInView() {
  if (!pressed || document.hasFocus()) return;
  // After the panel of all files has its new size and its place.
  requestAnimationFrame(() => pressed?.scrollIntoView({ block: "nearest" }));
}

/** The listeners for the panel that holds all files. */
export function lineListeners(pick: (line: Line, extend: boolean) => void) {
  const buttonOf = (event: Event) => (event.target as Element).closest<HTMLElement>(buttons);
  const chosen = (button: HTMLElement, extend: boolean) => {
    pressed = button;
    pick({ fileId: cardOf(button).dataset.fileId!, side: sideOf(button), line: lineOf(button) }, extend);
  };
  return {
    onClick(event: MouseEvent) {
      const button = buttonOf(event);
      if (!button) return;
      // Some browsers do not focus a button that is clicked.
      button.focus({ preventScroll: true });
      chosen(button, event.shiftKey);
    },
    onKeyDown(event: KeyboardEvent) {
      const button = buttonOf(event);
      if (!button || event.altKey || event.ctrlKey || event.metaKey) return;
      if (event.key === "Enter" && event.shiftKey) {
        // Not every browser says in the click that Shift was pressed.
        event.preventDefault();
        if (!event.repeat) chosen(button, true);
        return;
      }
      if (!/^(?:Arrow(?:Up|Down|Left|Right)|Home|End)$/.test(event.key)) return;
      // The panel must not also scroll.
      event.preventDefault();
      next(button, event.key)?.focus();
    },
    onFocusIn(event: FocusEvent) {
      const button = buttonOf(event);
      if (button) setStop(button);
    },
  };
}
