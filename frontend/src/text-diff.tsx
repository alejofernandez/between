// The rows of a text diff.
import { useMemo } from "preact/hooks";
import { byteLength, displayText, type Row, type Cut, type JoinedHunk, type JoinedText } from "./contract";
import { createMarker, type PageMarks, type Range } from "./marks";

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

// The rows of one page. A loaded page never changes, so it is rendered again only
// when the marks of its rows change.
function Rows({ rows, marks }: { rows: Row[]; marks?: PageMarks }) {
  return useMemo(() => <>{rows.map((row, index) => <div key={`${row.old ?? "-"}:${row.new ?? "-"}`} role="row" class={`diff-row ${row.kind}`}>
    <span role="cell" class="line-number old-number">{row.old ?? ""}</span>
    <span role="cell" class="line-number new-number">{row.new ?? ""}</span>
    <span role="cell" class="line-mark" aria-label={row.kind}>{rowMarks[row.kind]}</span>
    <code role="cell" class="line-text">{row.cut && <CutLabel cut={row.cut} text={row.text} />}{row.cut && row.cut.before > 0 && <span class="line-gap">…</span>}<MarkedText text={row.text} marks={marks?.[index]} />{row.cut && row.cut.after > 0 && <span class="line-gap">…</span>}{row.ending !== "lf" && <span class="line-ending">{row.ending === "crlf" ? " CRLF" : " No newline"}</span>}</code>
  </div>)}</>, [rows, marks]);
}

function TextHunk({ hunk, marks }: { hunk: JoinedHunk; marks: (PageMarks | undefined)[] }) {
  return <section class="hunk" aria-label="Diff hunk">
    <h3 class="hunk-header">@@ -{hunk.oldStart},{hunk.oldCount} +{hunk.newStart},{hunk.newCount} @@</h3>
    <div class="hunk-rows" role="table" aria-label="Unified diff lines">
      {hunk.pieces.map((rows, index) => <Rows key={index} rows={rows} marks={marks[index]} />)}
    </div>
  </section>;
}

// Hunks are only added at the end, so their position identifies them. The start
// of a hunk can change when its next rows arrive.
export function TextDiff({ detail, loading, more }: { detail: JoinedText; loading: boolean; more: () => void }) {
  const marker = useMemo(createMarker, []);
  const marks = useMemo(() => marker(detail), [detail]);
  if (detail.hunks.length === 0) return <div class="notice"><h3>Empty file</h3><p>No text lines to display.</p></div>;
  return <>
    {detail.hunks.map((hunk, index) => <TextHunk key={index} hunk={hunk} marks={marks[index]} />)}
    {detail.received < detail.total && <div class="more-rows">
      <p id="rows-shown">Showing {count(detail.received)} of {count(detail.total)} rows</p>
      <button id="more" class="read-button" type="button" aria-describedby="rows-shown" aria-disabled={loading} onClick={more}>Show more</button>
    </div>}
  </>;
}
