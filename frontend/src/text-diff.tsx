// The rows of a text diff, unified or side by side.
import { useLayoutEffect, useMemo, useRef } from "preact/hooks";
import { byteLength, displayText, type ChangedFunction, type Outline, type Row, type Cut, type JoinedHunk, type JoinedText } from "./contract";
import { createMarker, type PageMarks, type Range } from "./marks";
import { countWords, labelKey, placeLabels, type Labels } from "./outline";
import { createSplitLayout, type Cell, type Line, type Unit } from "./split";

const rowMarks = { context: " ", addition: "+", deletion: "−" } as const;

export function count(value: number) { return value.toLocaleString("en-US"); }

function CutLabel({ cut, text }: { cut: Cut; text: string }) {
  const missing = cut.before + cut.after;
  return <span class="line-cut">Shortened: {count(missing)} of {count(missing + byteLength(text))} bytes not shown</span>;
}

// The line in pieces, each shown as text. The marked pieces get an element.
function MarkedText({ text, marks = [] }: { text: string; marks?: Range[] }) {
  let at = 0;
  return <>{marks.map(([start, end]) => {
    const before = text.slice(at, start);
    at = end;
    return <>{displayText(before)}<span class="mark">{displayText(text.slice(start, end))}</span></>;
  })}{displayText(text.slice(at))}</>;
}

// The text of a row, with what says that a part of it or of its ending differs.
function LineText({ row, marks }: Cell) {
  return <>{row.cut && <CutLabel cut={row.cut} text={row.text} />}{row.cut && row.cut.before > 0 && <span class="line-gap">…</span>}<MarkedText text={row.text} marks={marks} />{row.cut && row.cut.after > 0 && <span class="line-gap">…</span>}{row.ending !== "lf" && <span class="line-ending">{row.ending === "crlf" ? " CRLF" : " No newline"}</span>}</>;
}

const rowKey = (row: Row) => `${row.old ?? "-"}:${row.new ?? "-"}`;

const functionLabels = { added: "Added", removed: "Removed", changed: "Changed" } as const;

function FunctionName({ value }: { value: ChangedFunction }) {
  return <span class="function-name">{displayText(value.name)}(){value.container && <> <span class="function-container">{displayText(value.container)}</span></>}</span>;
}

// The functions that begin before a row. They are the targets of the list.
function functionRows(row: Row | undefined, labels: Labels, functions: ChangedFunction[]) {
  return ((row && labels.get(row)) ?? []).map(index => <div key={`function-${index}`} role="row" class="function-row" data-function={index} tabIndex={-1}>
    <span role="cell" aria-colspan={columns.length}><span class={`function-label ${functions[index].change}`}>{functionLabels[functions[index].change]}</span> <FunctionName value={functions[index]} /></span>
  </div>);
}

// The rows of one page. A loaded page never changes, so it is rendered again only
// when the marks or labels of its rows change.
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
// An empty line has a break, so that copied text keeps it.
function SideCells({ side, cell }: { side: Side; cell?: Cell }) {
  const row = cell?.row;
  const kind = row ? row.kind : "empty";
  const column = side === "old" ? 1 : 4;
  return <>
    <span role="cell" aria-colindex={column} data-side={side} class={`line-number ${side}-number ${kind}`}>{row?.[side] ?? ""}</span>
    <span role="cell" aria-colindex={column + 1} data-side={side} class={`line-mark ${kind}`} aria-label={row && changes[row.kind]}>{row && rowMarks[row.kind]}</span>
    <code role="cell" aria-colindex={column + 2} data-side={side} class={`line-text ${kind}`}>{cell && <LineText {...cell} />}{row && !row.text && !row.cut && row.ending === "lf" && <br />}</code>
  </>;
}

// Rows of the side by side view that change together. A unit that stays the same
// is not rendered again.
function SplitUnit({ unit, labels, functions }: { unit: Unit } & Named) {
  // The first row of the unit can be below other rows of its block.
  const before = (line: Line) => {
    const row = line.full ? line.full.row : (line.old ?? line.new)?.row;
    return row === unit.first ? undefined : row;
  };
  const key = labelKey([unit.first, ...labels.size > 0 ? unit.lines.map(before) : []], labels);
  return useMemo(() => <>
    {functionRows(unit.first, labels, functions)}
    {unit.only && !labels.has(unit.first) && <div role="row" class="only-row"><span role="cell" aria-colspan={columns.length} class={`only-label ${unit.only}`}>Only {changes[unit.only]}</span></div>}
    {unit.lines.flatMap(line => [...functionRows(before(line), labels, functions), line.full ?
      <div key={rowKey(line.full.row)} role="row" class="split-row full"><SideCells side={line.full.row.kind === "deletion" ? "old" : "new"} cell={line.full} /></div> :
      <div key={`${line.old ? rowKey(line.old.row) : ""}|${line.new ? rowKey(line.new.row) : ""}`} role="row" class="split-row">{sides.map(side => <SideCells key={side} side={side} cell={line[side]} />)}</div>])}
  </>, [unit, key, functions]);
}

function HunkHeader({ hunk }: { hunk: JoinedHunk }) {
  return <h3 class="hunk-header">@@ -{hunk.oldStart},{hunk.oldCount} +{hunk.newStart},{hunk.newCount} @@</h3>;
}

function TextHunk({ hunk, marks, ...named }: { hunk: JoinedHunk; marks: (PageMarks | undefined)[] } & Named) {
  return <section class="hunk" aria-label="Diff hunk">
    <HunkHeader hunk={hunk} />
    <div class="hunk-rows" role="table" aria-label="Unified diff lines">
      {hunk.pieces.map((rows, index) => <Rows key={index} rows={rows} marks={marks[index]} {...named} />)}
    </div>
  </section>;
}

// A selection that starts on one side stays on it: while the attribute is set,
// the style keeps the other side out of selections. It is set before the browser
// begins the selection.
function SplitHunks({ hunks, units, ...named }: { hunks: JoinedHunk[]; units: Unit[][] } & Named) {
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
  const wide = hunks.some(hunk => hunk.oldStart + hunk.oldCount > 10000 || hunk.newStart + hunk.newCount > 10000);
  return <div class={wide ? "split wide-numbers" : "split"} ref={content}>
    {hunks.map((hunk, index) => <section key={index} class="hunk" aria-label="Diff hunk">
      <HunkHeader hunk={hunk} />
      <div class="hunk-rows" role="table" aria-label="Side by side diff lines" aria-colcount={columns.length}>
        <div role="row" class="column-names">{columns.map(name => <span key={name} role="columnheader">{name}</span>)}</div>
        {units[index].map(unit => <SplitUnit key={rowKey(unit.first)} unit={unit} {...named} />)}
      </div>
    </section>)}
  </div>;
}

// The row elements of both views, in the order of reading.
const shownRows = ".diff-row, .split-row";

// Changes the view and keeps the first visible line where it is, or at the top
// if it was partly above it. Only the file detail is scrolled.
function keepLine(scroller: Element, change: () => void) {
  if (scroller.scrollTop === 0) return change();
  const top = scroller.getBoundingClientRect().top;
  const line = [...scroller.querySelectorAll(shownRows)].find(row => row.getBoundingClientRect().bottom > top + 1);
  if (!line) return change();
  const offset = Math.max(0, line.getBoundingClientRect().top - top);
  const numbers = sides.map(side => line.querySelector(`.${side}-number`)?.textContent);
  change();
  // Lines of both sides can be apart in the other view. The first one is used.
  const same = [...scroller.querySelectorAll(shownRows)].find(row => sides.some((side, index) => numbers[index] && row.querySelector(`.${side}-number`)?.textContent === numbers[index]));
  if (same) scroller.scrollTop += same.getBoundingClientRect().top - top - offset;
}

function ViewSwitch({ split, choose }: { split: boolean; choose: (split: boolean) => void }) {
  const button = (value: boolean, label: string) => <button type="button" aria-pressed={split === value} onClick={event => {
    const pressed = event.currentTarget;
    // Some browsers do not focus a button that is clicked.
    pressed.focus({ preventScroll: true });
    if (split !== value) keepLine(pressed.closest(".file-detail")!, () => choose(value));
  }}>{label}</button>;
  return <div class="view-switch" role="group" aria-label="Diff view">{button(true, "Side by side")}{button(false, "Unified")}</div>;
}

// Moves to the label of a function. Only the file detail is scrolled, and the
// code of the hunk back to its beginning.
function showFunction(button: Element, index: number) {
  const scroller = button.closest(".file-detail")!;
  const label = scroller.querySelector<HTMLElement>(`[data-function="${index}"]`);
  if (!label) return;
  label.parentElement!.scrollLeft = 0;
  label.focus({ preventScroll: true });
  scroller.scrollTop += label.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
}

function FunctionList({ outline: { functions, other }, labels }: { outline: Outline; labels: Labels }) {
  const loaded = new Set([...labels.values()].flat());
  return <ul class="function-list" aria-label="Functions that changed">
    {functions.map((value, index) => {
      const content = <>
        <span><span class={`function-label ${value.change}`}>{functionLabels[value.change]}</span></span>{" "}
        <FunctionName value={value} />{" "}
        <span class="function-counts">{countWords(value, count)}{!loaded.has(index) && ", further down, not loaded yet"}</span>{" "}
        <span class="function-line">{value.new ? `line ${count(value.new.start)}` : `was line ${count(value.old!.start)}`}</span>
      </>;
      return <li key={index}>{loaded.has(index) ? <button type="button" class="function-entry" onClick={event => showFunction(event.currentTarget, index)}>{content}</button> : <div class="function-entry">{content}</div>}</li>;
    })}
    {other.deletions + other.additions > 0 && <li><div class="function-entry">
      <span><span class="function-label">Other</span></span>{" "}
      <span>Outside these functions</span>{" "}
      <span class="function-counts">{countWords(other, count)}</span>
    </div></li>}
  </ul>;
}

const noFunctions: ChangedFunction[] = [];

// `whole` is for an added or deleted file.
type Props = { detail: JoinedText; loading: boolean; more: () => void; split: boolean; whole: boolean; choose: (split: boolean) => void };

// Hunks are only added at the end, so their position identifies them. The start
// of a hunk can change when its next rows arrive.
export function TextDiff({ detail, loading, more, split, whole, choose }: Props) {
  const marker = useMemo(createMarker, []);
  const layout = useMemo(createSplitLayout, []);
  const marks = useMemo(() => marker(detail), [detail]);
  const units = useMemo(() => split ? layout(detail, marks, marker.pairs, whole) : undefined, [marks, split, whole]);
  const labels = useMemo(() => placeLabels(detail), [detail]);
  const named = { labels, functions: detail.outline?.functions ?? noFunctions };
  if (detail.hunks.length === 0) return <div class="notice"><h3>Empty file</h3><p>No text lines to display.</p></div>;
  return <>
    {detail.outline && <FunctionList outline={detail.outline} labels={labels} />}
    <ViewSwitch split={split} choose={choose} />
    {units ? <SplitHunks hunks={detail.hunks} units={units} {...named} /> : detail.hunks.map((hunk, index) => <TextHunk key={index} hunk={hunk} marks={marks[index]} {...named} />)}
    {detail.received < detail.total && <div class="more-rows">
      <p id="rows-shown">Showing {count(detail.received)} of {count(detail.total)} rows</p>
      <button id="more" class="read-button" type="button" aria-describedby="rows-shown" aria-disabled={loading} onClick={more}>Show more</button>
    </div>}
  </>;
}
