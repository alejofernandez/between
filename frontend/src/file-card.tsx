// One file as a card: its header, facts, functions and code (US-050).
import { useLayoutEffect, useRef } from "preact/hooks";
import { displayBytes, limits, type FileChange, type Content, type ShownDetail } from "./contract";
import { facts, metadataNote } from "./facts";
import { changeLabels } from "./file-list";
import { PathText } from "./path-text";
import { count, TextDiff, type Showing } from "./text-diff";

type Detail = ShownDetail["detail"];

const closedReasons = {
  lockfile: "Lockfiles are not loaded automatically.",
  large: `Files above ${limits.largeBytes / 1024} KiB are not loaded automatically.`,
  deferred: "This comparison reached its limit for loaded content before this file.",
} as const;
const unavailableReasons = {
  limit: "This file’s diff exceeds the limits for reading or displaying one file.",
  changed: "The working file no longer matches this comparison, or it cannot be read safely.",
  unreadable: "A Git object of this file is missing, damaged or does not match its ID.",
} as const;

function pathLabel(hex: string | null) { return hex === null ? "—" : displayBytes(hex); }
function filePath(file: FileChange) { return pathLabel(file.newPath ?? file.oldPath); }

function Facts({ file }: { file: FileChange }) {
  const found = facts(file);
  return found.length === 0 ? null : <div class="facts">{found.map(({ label, path }) => <p key={label}>{label}{path !== undefined && <> <span class="fact-path"><PathText path={path} /></span></>}</p>)}</div>;
}

// A copy of the whole heading is the shown path, with its written-out
// characters. The folder and the name are separate boxes, so a browser would add
// a line break, or leave out a folder that has no room. Every other copy is left
// to the browser.
function copyPath(event: ClipboardEvent, path: string) {
  const heading = event.currentTarget as HTMLElement;
  const selection = getSelection();
  if (!event.clipboardData || selection?.rangeCount !== 1) return;
  const range = selection.getRangeAt(0);
  // The text of a range is that of the page, also where nothing is drawn.
  if (!heading.contains(range.startContainer) || !heading.contains(range.endContainer) || range.toString() !== path) return;
  event.clipboardData.setData("text/plain", path);
  event.preventDefault();
}

// The folder is shortened before the last part of a path.
function PathHeading({ path }: { path: string }) {
  const at = path.lastIndexOf("/") + 1;
  return <h2 class="file-path" title={path} aria-label={path} onCopy={event => copyPath(event, path)}>{at > 0 && <span class="path-folder"><PathText path={path.slice(0, at)} /></span>}<span class="path-name"><PathText path={path.slice(at)} /></span></h2>;
}

// A side of a symbolic link, as a path, or the object name of a submodule.
function Reference({ kind, value }: { kind: "symlink" | "gitlink"; value: string | null }) {
  return <dd>{value === null ? "—" : kind === "symlink" ? <PathText path={displayBytes(value)} /> : value}</dd>;
}

function Contents({ old, next }: { old: Content | null; next: Content | null }) {
  const value = (content: Content | null) => content === null ? <dd>—</dd> :
    <dd>{count(content.size)} bytes<br />{content.oid}</dd>;
  return <dl class="reference-values"><dt>Old</dt>{value(old)}<dt>New</dt>{value(next)}</dl>;
}

function ClosedFile({ detail, loading, load }: { detail: Extract<Detail, { kind: "closed" }>; loading: boolean; load: () => void }) {
  return <div class="notice closed-file">
    <h3>Diff not loaded</h3>
    <p>{closedReasons[detail.reason]}</p>
    <Contents old={detail.old} next={detail.new} />
    <p>Each size is the one recorded for this comparison.</p>
    {detail.openable ? <button class="read-button load-diff" type="button" aria-disabled={loading} onClick={load}>Load diff</button> :
      <p>This file is above the {limits.openBytes / (1024 * 1024)} MiB limit, so its diff cannot be loaded.</p>}
  </div>;
}

export type CardActions = { load: () => void; more: () => void } & Pick<Showing, "show" | "wait">;

type Props = { file: FileChange; shown?: ShownDetail; collapsed: boolean; fold: () => void; loading: boolean; split: boolean } & CardActions & Pick<Showing, "allowed">;

// It is one of the cards of the panel that scrolls, and looks only inside itself
// and at that panel.
export function FileDetail({ file, shown, collapsed, fold, loading, load, more, split, ...showing }: Props) {
  const detail = shown?.detail;
  const path = filePath(file);
  const card = useRef<HTMLElement>(null);
  // With a docked header the reader is inside the file. Collapsing it then keeps
  // the card at the top, so that the reader does not land somewhere else.
  const docked = useRef(false);
  const foldHere = (event: MouseEvent) => {
    // Some browsers do not focus a button that is clicked.
    (event.currentTarget as HTMLElement).focus({ preventScroll: true });
    docked.current = !collapsed && card.current!.getBoundingClientRect().top < card.current!.closest(".file-detail")!.getBoundingClientRect().top;
    fold();
  };
  useLayoutEffect(() => {
    if (!docked.current) return;
    docked.current = false;
    const panel = card.current!.closest(".file-detail")!;
    panel.scrollTop += card.current!.getBoundingClientRect().top - panel.getBoundingClientRect().top;
  }, [collapsed]);
  const content = useRef<HTMLDivElement>(null);
  // The button disappears while the diff is read, so keep the focus in its place.
  const loadHere = () => { if (loading) return; content.current?.focus(); load(); };
  // "Show more" keeps the focus until the last page arrives and removes it.
  const asked = useRef(false);
  const moreHere = () => { if (loading) return; asked.current = true; more(); };
  useLayoutEffect(() => {
    if (asked.current && document.activeElement === document.body) content.current?.focus({ preventScroll: true });
    asked.current = false;
  }, [detail]);
  return <article class={collapsed ? "card collapsed" : "card"} aria-label="Selected file detail" ref={card}>
    <div class="detail-bar">
      <button type="button" class="fold" aria-label={`${collapsed ? "Expand" : "Collapse"} ${path}`} aria-expanded={!collapsed} onClick={foldHere} />
      <span class={`change-label ${file.change}`}>{changeLabels[file.change]}</span>
      <PathHeading path={path} />
    </div>
    {/* Hidden and not removed, so that nothing that was loaded or shown is lost. */}
    <div class="card-body" hidden={collapsed}>
    <Facts file={file} />
    <div class="detail-content" ref={content} tabIndex={-1}>
      {!detail ? <div class="notice"><h3>Loading file detail…</h3></div> : detail.kind === "text" ? <TextDiff id={file.id} detail={detail} context={shown?.context} {...showing} loading={loading} more={moreHere} split={split} whole={file.change === "added" || file.change === "deleted"} /> :
        detail.kind === "symlink" || detail.kind === "gitlink" ? <div class="notice">
          <h3>{detail.kind === "symlink" ? "Symbolic link targets" : "Submodule references"}</h3>
          <dl class="reference-values"><dt>Old</dt><Reference kind={detail.kind} value={detail.old} /><dt>New</dt><Reference kind={detail.kind} value={detail.new} /></dl>
        </div> : detail.kind === "closed" ? <ClosedFile detail={detail} loading={loading} load={loadHere} /> :
        detail.kind === "binary" ? <div class="notice"><h3>Binary file</h3><p>No text diff is available for binary content.</p><Contents old={detail.old} next={detail.new} /></div> :
        <div class="notice"><h3>{detail.kind === "unavailable" ? "Diff unavailable" : "Metadata change"}</h3>
          <p>{detail.kind === "unavailable" ? unavailableReasons[detail.reason] : metadataNote(file.change)}</p></div>}
    </div>
    </div>
  </article>;
}

