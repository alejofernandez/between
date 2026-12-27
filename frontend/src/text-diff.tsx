// The rows of a text diff, unified or side by side.
import { useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import type { ComponentChildren } from "preact";
import { byteLength, displayText, linePieces, type ChangedFunction, type Edge, type Outline, type Reason, type Row, type Cut, type JoinedText } from "./contract";
import { choicesOf, findGaps, type Choice, type Gap, type ShownContext } from "./context";
import { createMarker, type PageMarks, type Range } from "./marks";
import { countWords, labelKey, nameGaps, placeLabels, type GapName, type Labels } from "./outline";
import { createUnifiedLayout, type Piece } from "./parts";
import { contextUnit, createSplitLayout, type Cell, type Unit } from "./split";

const rowMarks = { context: " ", addition: "+", deletion: "−" } as const;

export function count(value: number) { return value.toLocaleString("en-US"); }

function CutLabel({ cut, text }: { cut: Cut; text: string }) {
  const missing = cut.before + cut.after;
  return <span class="line-cut">Shortened: {count(missing)} of {count(missing + byteLength(text))} bytes not shown</span>;
}

// Text as it is written. A tab stays a tab. A hidden character is written out in
// an element with its own look, so that the same characters typed in the code are
// not taken for it, and the character itself never reaches the page.
function codeText(text: string) {
  return linePieces(text).map((piece, index) => {
    if (index % 2 === 0) return piece || null;
    if (piece === "\t") return <span class="tab">{piece}</span>;
    const code = piece.codePointAt(0)!.toString(16);
    return <span class="hidden-char" title={`Hidden character U+${code.toUpperCase().padStart(4, "0")}`}>{`\\u{${code}}`}</span>;
  });
}

// The line in pieces, each shown as text. The marked pieces get an element.
function MarkedText({ text, marks = [] }: { text: string; marks?: Range[] }) {
  let at = 0;
  return <>{marks.map(([start, end]) => {
    const before = text.slice(at, start);
    at = end;
    return <>{codeText(before)}<span class="mark">{codeText(text.slice(start, end))}</span></>;
  })}{codeText(text.slice(at))}</>;
}

// The text of a row, with what says that a part of it or of its ending differs.
// An empty line has a break, after any label, so that copied text keeps it.
function LineText({ row, marks }: Cell) {
  return <>{row.cut && <CutLabel cut={row.cut} text={row.text} />}{row.cut && row.cut.before > 0 && <span class="line-gap">…</span>}<MarkedText text={row.text} marks={marks} />{row.cut && row.cut.after > 0 && <span class="line-gap">…</span>}{row.ending !== "lf" && <span class="line-ending">{row.ending === "crlf" ? " CRLF" : " No newline"}</span>}{!row.text && !row.cut && <br />}</>;
}

const rowKey = (row: Row) => `${row.old ?? "-"}:${row.new ?? "-"}`;

const functionLabels = { added: "Added", removed: "Removed", changed: "Modified" } as const;

function FunctionName({ value }: { value: ChangedFunction }) {
  return <span class="function-name">{displayText(value.name)}(){value.container && <> <span class="function-container">{displayText(value.container)}</span></>}</span>;
}

// The label and the name, as a row in the diff shows them.
function Labelled({ value }: { value: ChangedFunction }) {
  return <><span class={`function-label ${value.change}`}>{functionLabels[value.change]}</span> <FunctionName value={value} /></>;
}

// The functions that begin before a row. They are the targets of the list.
function functionRows(row: Row | undefined, labels: Labels, functions: ChangedFunction[]) {
  return ((row && labels.get(row)) ?? []).map(index => <div key={`function-${index}`} role="row" class="function-row" data-function={index} tabIndex={-1}>
    <span role="cell" aria-colspan={columns.length}><Labelled value={functions[index]} /></span>
  </div>);
}

// The rows that stand where one page stands. A loaded page never changes, so it
// is rendered again only when the order, marks or labels of its rows change.
function Rows({ rows, marks, labels, functions }: { rows: Row[]; marks?: PageMarks } & Named) {
  return useMemo(() => <>{rows.flatMap((row, index) => [...functionRows(row, labels, functions), <div key={rowKey(row)} role="row" class={`diff-row ${row.kind}`}>
    <span role="cell" class="line-number old-number">{row.old ?? ""}</span>
    <span role="cell" class="line-number new-number">{row.new ?? ""}</span>
    <span role="cell" class="line-mark" aria-label={row.kind}>{rowMarks[row.kind]}</span>
    <code role="cell" class="line-text"><LineText row={row} marks={marks?.[index]} /></code>
  </div>])}</>, [rows, marks, labelKey(rows, labels), functions]);
}

type Named = { labels: Labels; functions: ChangedFunction[] };

const sides = ["old", "new"] as const;
type Side = typeof sides[number];
const changes = { context: undefined, addition: "added", deletion: "removed" } as const;
const columns = ["Old line number", "Old change", "Old code", "New line number", "New change", "New code"];

// The three cells of one side. A side without a row here is shown as empty.
function SideCells({ side, cell }: { side: Side; cell?: Cell }) {
  const row = cell?.row;
  const kind = row ? row.kind : "empty";
  const column = side === "old" ? 1 : 4;
  return <>
    <span role="cell" aria-colindex={column} data-side={side} class={`line-number ${side}-number ${kind}`}>{row?.[side] ?? ""}</span>
    <span role="cell" aria-colindex={column + 1} data-side={side} class={`line-mark ${kind}`} aria-label={row && changes[row.kind]}>{row && rowMarks[row.kind]}</span>
    <code role="cell" aria-colindex={column + 2} data-side={side} class={`line-text ${kind}`}>{cell && <LineText {...cell} />}</code>
  </>;
}

// Rows of the side by side view that change together. A unit that stays the same
// is not rendered again.
function SplitUnit({ unit, labels, functions }: { unit: Unit } & Named) {
  const key = labelKey(labels.size > 0 ? unit.lines.map(line => line.at) : [], labels);
  return useMemo(() => <>
    {unit.lines.flatMap(line => [...functionRows(line.at, labels, functions), line.full ?
      <div key={rowKey(line.full.row)} role="row" class="split-row full"><SideCells side={line.full.row.kind === "deletion" ? "old" : "new"} cell={line.full} /></div> :
      <div key={`${line.old ? rowKey(line.old.row) : ""}|${line.new ? rowKey(line.new.row) : ""}`} role="row" class="split-row">{sides.map(side => <SideCells key={side} side={side} cell={line[side]} />)}</div>])}
  </>, [unit, key, functions]);
}

const failures: Record<Reason, string> = {
  limit: "the file exceeds the limits for reading or displaying one file",
  changed: "the working file no longer matches this comparison, or it cannot be read safely",
  unreadable: "a Git object of this file is missing, damaged or does not match its ID",
};

// How to show hidden lines. Without the scope there is only their number.
export type Showing = { allowed: boolean; loading: boolean; wait?: number; show: (gap: number, edge: Edge, count: number) => void };

export function unchangedLines(value: number) { return `${count(value)} unchanged ${value === 1 ? "line" : "lines"}`; }

function choiceName({ start, hidden }: Gap, { edge, count: lines, all }: Choice) {
  if (all) return hidden === 1 ? `Show unchanged line ${count(start)}` : `Show all ${unchangedLines(hidden)}, ${count(start)} to ${count(start + hidden - 1)}`;
  return `Show ${lines} more unchanged lines ${edge === "start" ? `below line ${count(start - 1)}` : `above line ${count(start + hidden)}`}`;
}

// Stands for the lines that are hidden between the rows around it. It can name
// the function of the line below it, and then be the target of the list.
function GapRow({ gap, name, functions, allowed, loading, wait, show }: { gap: Gap; name?: GapName; functions: ChangedFunction[] } & Showing) {
  const { id, start, hidden, failed } = gap;
  const disabled = loading || wait !== undefined;
  const value = name && functions[name.index];
  return <div role="row" class="gap-row" data-gap={id} data-first={start} data-function={name?.label ? name.index : undefined} tabIndex={-1}>
    <span role="cell" aria-colspan={columns.length} class="gap-content">
      {allowed && !failed && choicesOf(gap).map(choice => <button key={choice.all ? "all" : choice.edge} type="button" class="gap-button" aria-label={choiceName(gap, choice)} aria-disabled={disabled} onClick={event => {
        // Some browsers do not focus a button that is clicked.
        event.currentTarget.focus({ preventScroll: true });
        if (!disabled) show(id, choice.edge, choice.count);
      }}>{choice.all ? hidden === 1 ? "Show it" : "Show all" : <><span aria-hidden="true">{choice.edge === "start" ? "↓" : "↑"}</span> Show {choice.count} more</>}</button>)}
      <span class="gap-count">{unchangedLines(hidden)}</span>
      {value && <span class={name.label ? "gap-name" : "gap-name again"}>{name.label ? <Labelled value={value} /> : <FunctionName value={value} />}</span>}
      {failed ? <span class="gap-note">These lines cannot be shown: {failures[failed]}.</span> :
        allowed && wait !== undefined && <span class="gap-note">Many lines were shown. Wait up to {count(wait)} {wait === 1 ? "second" : "seconds"} to show more.</span>}
    </span>
  </div>;
}

// The rows of the diff with the gaps around its hunks. Every part has a key that
// stays the same when lines or pages are added, so only new parts are rendered.
type Gaps = { gaps: (Gap | undefined)[]; names: (GapName | undefined)[]; showing: Showing };

function withGaps({ gaps, names, showing }: Gaps, functions: ChangedFunction[], hunks: ComponentChildren[], lines: (rows: Row[]) => ComponentChildren) {
  return gaps.map((gap, index) => <>
    {gap && <>
      {gap.above.map(lines)}
      {gap.hidden > 0 && <GapRow key={`gap-${gap.id}`} gap={gap} name={names[index]} functions={functions} {...showing} />}
      {gap.below.map(lines)}
    </>}
    {hunks[index]}
  </>);
}

function UnifiedRows({ gaps, names, pieces, showing, ...named }: { pieces: Piece[][] } & Gaps & Named) {
  const part = ({ key, rows, marks }: Piece) => <Rows key={rowKey(key)} rows={rows} marks={marks} {...named} />;
  return <div class="diff-table"><div class="diff-rows" role="table" aria-label="Unified diff lines">
    {withGaps({ gaps, names, showing }, named.functions, pieces.map(pieces => pieces.map(part)), rows => part({ key: rows[0], rows }))}
  </div></div>;
}

// A selection that starts on one side stays on it: while the attribute is set,
// the style keeps the other side out of selections. It is set before the browser
// begins the selection.
function SplitRows({ detail: { hunks, rest }, gaps, names, units, showing, ...named }: { detail: JoinedText; units: Unit[][] } & Gaps & Named) {
  const content = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const start = (event: PointerEvent) => {
      const node = content.current!;
      const target = event.target as Element;
      const side = node.contains(target) ? target.closest("[data-side]")?.getAttribute("data-side") : undefined;
      const current = node.getAttribute("data-selecting");
      // Only the main button selects. Shift extends the selection that there is.
      if (event.button !== 0 || (event.shiftKey && current)) return;
      if (!side) return node.removeAttribute("data-selecting");
      // An earlier selection of the other side would disturb the new one.
      if (current && current !== side) getSelection()?.removeAllRanges();
      node.setAttribute("data-selecting", side);
    };
    document.addEventListener("pointerdown", start, true);
    return () => document.removeEventListener("pointerdown", start, true);
  }, []);
  // Numbers from 10,000 need wider columns.
  const last = hunks[hunks.length - 1];
  const wide = Math.max(last.oldStart + last.oldCount, last.newStart + last.newCount) + rest > 10000;
  const part = (unit: Unit) => <SplitUnit key={rowKey(unit.first)} unit={unit} {...named} />;
  return <div class={wide ? "diff-table split wide-numbers" : "diff-table split"} ref={content}>
    <div class="diff-rows" role="table" aria-label="Side by side diff lines" aria-colcount={columns.length}>
      <div role="row" class="column-names">{columns.map(name => <span key={name} role="columnheader">{name}</span>)}</div>
      {withGaps({ gaps, names, showing }, named.functions, units.map(units => units.map(part)), rows => part(contextUnit(rows)))}
    </div>
  </div>;
}

// The row elements of both views, in the order of reading.
const shownRows = ".diff-row, .split-row";

const lineNumbers = (row: Element) => sides.map(side => row.querySelector(`.${side}-number`)?.textContent);

// The top of what can be seen of the panel that scrolls. A docked header of a
// card covers the part above, and every header has the same height.
const visibleTop = (scroller: Element) => scroller.getBoundingClientRect().top + scroller.querySelector(".detail-bar")!.getBoundingClientRect().height;

// Makes a change and keeps the first visible line of the panel where it is. Only
// the panel is scrolled. A row of hidden lines counts as a line: lines shown below
// it are in the visible part, and lines shown above it are not. With `whole`, a
// line that was partly above the edge moves to it, because the views have rows of
// different heights. A line that wraps less after a change of width stays in the
// visible part.
export function keepLine(scroller: Element, change: () => void, whole = false) {
  if (scroller.scrollTop === 0) return change();
  const top = visibleTop(scroller);
  const line = [...scroller.querySelectorAll(`${shownRows}, .gap-row`)].find(row => row.getBoundingClientRect().bottom > top + 1);
  if (!line) return change();
  // Other cards have the same numbers of gaps and lines.
  const card = line.closest(".card")!;
  const offset = Math.max(whole ? 0 : -Infinity, line.getBoundingClientRect().top - top);
  const gap = line.getAttribute("data-gap");
  // When the gap is closed, its first hidden line takes its place.
  const numbers = gap ? [undefined, line.getAttribute("data-first")] : lineNumbers(line);
  change();
  // Lines of both sides can be apart in the other view. The first one is used.
  const same = (gap && card.querySelector(`[data-gap="${gap}"]`)) ||
    [...card.querySelectorAll(shownRows)].find(row => lineNumbers(row).some((number, side) => number && number === numbers[side]));
  if (!same) return;
  // The panel itself moves when the list above it is hidden.
  const box = same.getBoundingClientRect();
  scroller.scrollTop += box.top - visibleTop(scroller) - Math.max(offset, 2 - box.height);
}

export function ViewSwitch({ split, choose }: { split: boolean; choose: (split: boolean) => void }) {
  const button = (value: boolean, label: string) => <button type="button" aria-pressed={split === value} onClick={event => {
    const pressed = event.currentTarget;
    // Some browsers do not focus a button that is clicked.
    pressed.focus({ preventScroll: true });
    if (split !== value) choose(value);
  }}>{label}</button>;
  return <div class="view-switch" role="group" aria-label="Diff view">{button(true, "Side by side")}{button(false, "Unified")}</div>;
}

// Moves to the label of a function of the same card. Only the panel is scrolled,
// and the code back to its beginning.
function showFunction(button: Element, index: number) {
  const scroller = button.closest(".file-detail")!;
  const label = button.closest(".card")!.querySelector<HTMLElement>(`[data-function="${index}"]`);
  if (!label) return;
  label.parentElement!.scrollLeft = 0;
  label.focus({ preventScroll: true });
  scroller.scrollTop += label.getBoundingClientRect().top - visibleTop(scroller);
}

function FunctionList({ outline: { functions, other }, labels }: { outline: Outline; labels: Labels }) {
  const loaded = new Set([...labels.values()].flat());
  // A long list shows its start until all of it is asked for.
  const [all, setAll] = useState(false);
  const list = useRef<HTMLUListElement>(null);
  const long = functions.length > shownFunctions + 1;
  // The button is gone, so the focus moves to the first function that was added.
  useLayoutEffect(() => {
    if (all) (list.current!.children[shownFunctions].firstElementChild as HTMLElement).focus({ preventScroll: true });
  }, [all]);
  return <ul class="function-list" aria-label="Functions that changed" ref={list}>
    {(long && !all ? functions.slice(0, shownFunctions) : functions).map((value, index) => {
      const content = <>
        <span><span class={`function-label ${value.change}`}>{functionLabels[value.change]}</span></span>{" "}
        <FunctionName value={value} />{" "}
        <span class="function-counts">{countWords(value, count)}{!loaded.has(index) && ", further down, not loaded yet"}</span>{" "}
        <span class="function-line">{value.new ? `line ${count(value.new.start)}` : `was line ${count(value.old!.start)}`}</span>
      </>;
      return <li key={index}>{loaded.has(index) ? <button type="button" class="function-entry" onClick={event => showFunction(event.currentTarget, index)}>{content}</button> : <div class="function-entry" tabIndex={all && index === shownFunctions ? -1 : undefined}>{content}</div>}</li>;
    })}
    {long && !all && <li key="all"><button type="button" class="all-functions" onClick={() => setAll(true)}>Show all {count(functions.length)} functions</button></li>}
    {other.deletions + other.additions > 0 && <li key="other"><div class="function-entry">
      <span><span class="function-label">Other</span></span>{" "}
      <span>Outside these functions</span>{" "}
      <span class="function-counts">{countWords(other, count)}</span>
    </div></li>}
  </ul>;
}

// A list of more than 6 functions shows the first 5.
const shownFunctions = 5;

const noFunctions: ChangedFunction[] = [];

// After lines were shown, the button that was used can be gone. The focus then
// goes to another one of its gap, or to the first new line. It stays where a
// person moved it meanwhile.
function useGapFocus(gaps: (Gap | undefined)[], show: Showing["show"]) {
  const content = useRef<HTMLDivElement>(null);
  const asked = useRef<{ id: number; gaps: typeof gaps; first: number } | undefined>(undefined);
  useLayoutEffect(() => {
    const before = asked.current;
    if (!before || before.gaps === gaps) return;
    asked.current = undefined;
    if (document.activeElement !== document.body) return;
    const row = content.current!.querySelector<HTMLElement>(`[data-gap="${before.id}"]`);
    const line = row ?? [...content.current!.querySelectorAll<HTMLElement>(shownRows)].find(line => lineNumbers(line)[1] === String(before.first));
    if (line) line.tabIndex = -1;
    (row?.querySelector("button") ?? line)?.focus({ preventScroll: true });
  }, [gaps]);
  const ask: Showing["show"] = (id, edge, count) => {
    const gap = gaps.find(gap => gap?.id === id)!;
    asked.current = { id, gaps, first: edge === "start" ? gap.start : gap.start + gap.hidden - Math.min(count, gap.hidden) };
    show(id, edge, count);
  };
  return { content, ask };
}

// `whole` is for an added or deleted file.
type Props = { id: string; detail: JoinedText; context?: ShownContext; loading: boolean; more: () => void; split: boolean; whole: boolean } & Omit<Showing, "loading">;

// The shown unchanged lines are only joined here. Everything that belongs to the
// diff, such as its marks and counts, comes from the diff alone.
export function TextDiff({ id, detail, context, loading, more, split, whole, allowed, wait, show }: Props) {
  const marker = useMemo(createMarker, []);
  const layout = useMemo(createSplitLayout, []);
  const marks = useMemo(() => marker(detail), [detail]);
  const unified = useMemo(createUnifiedLayout, []);
  const pieces = useMemo(() => split ? undefined : unified(detail, marks, marker.pairs), [marks, split]);
  const units = useMemo(() => split ? layout(detail, marks, marker.pairs, whole) : undefined, [marks, split, whole]);
  const gaps = useMemo(() => findGaps(detail, context), [detail, context]);
  // `placed` has every label, also those that rows of hidden lines then take.
  const { placed, rows: labels, names } = useMemo(() => {
    const placed = placeLabels({
      outline: detail.outline,
      hunks: gaps.flatMap((gap, index) => [{ pieces: gap ? [...gap.above, ...gap.below] : [] }, ...detail.hunks.slice(index, index + 1)]),
    }, marker.pairs);
    return { placed, ...nameGaps(detail, gaps, placed) };
  }, [detail, gaps]);
  const { content, ask } = useGapFocus(gaps, show);
  if (detail.hunks.length === 0) return <div class="notice"><h3>Empty file</h3><p>No text lines to display.</p></div>;
  const shared = { detail, gaps, names, labels, functions: detail.outline?.functions ?? noFunctions, showing: { allowed, loading, wait, show: ask } };
  return <>
    {detail.outline && <FunctionList outline={detail.outline} labels={placed} />}
    <div ref={content}>{units ? <SplitRows units={units} {...shared} /> : <UnifiedRows pieces={pieces!} {...shared} />}</div>
    {detail.received < detail.total && <div class="more-rows">
      <p class="rows-shown" id={`rows-shown-${id}`}>Showing {count(detail.received)} of {count(detail.total)} rows</p>
      <button class="read-button show-more" type="button" aria-describedby={`rows-shown-${id}`} aria-disabled={loading} onClick={more}>Show more</button>
    </div>}
  </>;
}
