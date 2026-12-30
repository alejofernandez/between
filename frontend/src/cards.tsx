// US-052: all files of a comparison in one panel, each as a card.
import { useLayoutEffect, useMemo, useRef } from "preact/hooks";
import type { FileChange, Place, ShownDetail } from "./contract";
import { FileDetail, type CardActions } from "./file-card";
import { lineListeners, type Line } from "./line-choice";
import { memo } from "./memo";

const Card = memo(FileDetail);
const noPlaces: readonly Place[] = [];

type Props = {
  files: FileChange[];
  details: ReadonlyMap<string, ShownDetail>;
  collapsed: ReadonlySet<string>;
  /** Whether the buttons of all files must wait, or those of one file. */
  busy: boolean;
  busyFile?: string;
  split: boolean;
  allowed: boolean;
  /** Whether the list of files lies over the cards. */
  covered: boolean;
  wait?: number;
  /** The commented lines by file, only in a review, and where a range can begin. */
  places?: ReadonlyMap<string, readonly Place[]>;
  start?: Line;
  pick: (line: Line, extend: boolean) => void;
  /** The visible part can be another one, or the cards have another height. */
  look: () => void;
  /** A person uses something in the panel. */
  touch: () => void;
} & CardActions;

export const Cards = memo(function ({ files, details, collapsed, busy, busyFile, split, allowed, covered, wait, places, start, pick, look, touch, ...actions }: Props) {
  const panel = useRef<HTMLDivElement>(null);
  // A selection that starts in code has only code, in every card, and one that
  // starts on one side stays on it: the style depends on this attribute. It is set
  // before the browser begins the selection.
  useLayoutEffect(() => {
    const start = (event: PointerEvent) => {
      const node = panel.current!;
      const target = event.target as Element;
      const place = node.contains(target) ? target.closest("[data-side], .diff-row") : null;
      const side = place && (place.getAttribute("data-side") ?? "both");
      const current = node.getAttribute("data-selecting");
      // Only the main button selects. Shift extends the selection that there is.
      if (event.button !== 0 || (event.shiftKey && current)) return;
      if (!side) return node.removeAttribute("data-selecting");
      // An earlier selection of the other side would disturb the new one.
      if (current && current !== side) getSelection()?.removeAllRanges();
      if (current !== side) node.setAttribute("data-selecting", side);
    };
    document.addEventListener("pointerdown", start, true);
    return () => document.removeEventListener("pointerdown", start, true);
  }, []);
  const listeners = useMemo(() => places && lineListeners(pick), [places !== undefined, pick]);
  // The size of the window, or a list of functions that was opened.
  useLayoutEffect(() => {
    const observer = new ResizeObserver(() => look());
    for (const node of [panel.current!, panel.current!.firstElementChild!]) observer.observe(node);
    return () => observer.disconnect();
  }, []);
  return <div class="file-detail" data-review={places && ""} ref={panel} inert={covered} onScroll={look} onPointerDown={touch} {...listeners}>
    <div class="cards">{files.map(file => {
      const shown = details.get(file.id);
      // A card without a detail has no code and no buttons that wait, so nothing
      // that is about those renders it.
      return <Card key={file.id} file={file} shown={shown} collapsed={collapsed.has(file.id)} split={shown !== undefined && split} allowed={allowed}
        loading={shown !== undefined && (busy || busyFile === file.id)} wait={shown && wait} places={places && (places.get(file.id) ?? noPlaces)} start={start?.fileId === file.id ? start : undefined} {...actions} />;
    })}</div>
    <div class="room" />
  </div>;
});
