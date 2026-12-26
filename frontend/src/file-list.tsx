// The list of changed files: a filter and the tree (US-044).
import { useLayoutEffect, useMemo, useRef } from "preact/hooks";
import type { FileChange } from "./contract";
import { buildTree, matching, namedFiles, treeRows } from "./file-tree";
import { PathText } from "./path-text";

export const changeLabels = { added: "Added", deleted: "Deleted", modified: "Modified", renamed: "Renamed", "mode-changed": "Mode changed", "type-changed": "Type changed" } as const;
const closedLabels = { lockfile: "Lockfile", large: "Large file", deferred: "Not loaded" } as const;

// What lasts as long as the page, also over a refresh. Nothing is stored.
export type ListState = { closed: ReadonlySet<string>; filter: string; hidden: boolean; toggleFolder: (key: string) => void; setFilter: (filter: string) => void };

type Props = { files: FileChange[]; active?: FileChange; loading: boolean; choose: (fileId: string) => void } & ListState;

export function FileList({ files, active, loading, choose, closed, filter, hidden, toggleFolder, setFilter }: Props) {
  // The paths are shown and the tree is built only when the list or the filter changes.
  const named = useMemo(() => namedFiles(files), [files]);
  const found = useMemo(() => matching(named, filter), [named, filter]);
  const tree = useMemo(() => buildTree(found), [found]);
  const selected = active ? (active.newPath ?? active.oldPath) : null;
  const filtering = filter !== "";
  const rows = useMemo(() => treeRows(tree, closed, selected, filtering), [tree, closed, selected, filtering]);
  const panel = useRef<HTMLElement>(null);
  // When the list appears, at the start, after a refresh and when it is shown
  // again, the selected file or its closed folder is brought into view.
  useLayoutEffect(() => {
    const scroller = panel.current!;
    const row = scroller.querySelector(".file-button[aria-pressed=true], .folder-button.marked");
    if (hidden || !row) return;
    const box = row.getBoundingClientRect();
    const top = scroller.querySelector(".file-head")!.getBoundingClientRect().bottom;
    const bottom = scroller.getBoundingClientRect().bottom;
    if (box.top < top) scroller.scrollTop += box.top - top;
    else if (box.bottom > bottom) scroller.scrollTop += box.bottom - bottom;
  }, [hidden]);
  return <nav class="file-panel" id="file-panel" aria-label="Changed files" ref={panel} hidden={hidden}>
    <div class="file-head">
      <h2>Changed files <span>{filtering ? `${found.length} of ${files.length}` : files.length}</span></h2>
      {files.length > 0 && <input type="search" class="file-filter" aria-label="Filter files" placeholder="Filter files" autocomplete="off" autocapitalize="off" spellcheck={false} value={filter}
        onInput={event => setFilter(event.currentTarget.value)}
        onKeyDown={event => {
          if (event.key !== "Escape") return;
          event.preventDefault();
          setFilter("");
        }} />}
    </div>
    <ul class="file-list">{rows.map(row => row.kind === "folder" ?
      <li key={`folder-${row.key}`}>
        <button type="button" class={`folder-button depth-${row.depth}${row.marked ? " marked" : ""}`} aria-expanded={row.open} aria-disabled={filtering} title={row.name}
          aria-label={row.marked ? `${row.name}, contains the selected file` : undefined}
          onClick={event => {
            // Some browsers do not focus a button that is clicked.
            event.currentTarget.focus({ preventScroll: true });
            if (!filtering) toggleFolder(row.key);
          }}>
          <span class="folder-name"><PathText path={row.name} /></span>
          {row.marked && <span class="folder-mark" aria-hidden="true">●</span>}
        </button>
      </li> :
      <li key={row.file.id}>
        <button type="button" class={`file-button depth-${row.depth}`} data-file-id={row.file.id} title={row.path} aria-label={[row.path, changeLabels[row.file.change], row.file.closed && closedLabels[row.file.closed]].filter(Boolean).join(", ")}
          aria-pressed={row.file === active} aria-disabled={loading} onClick={() => choose(row.file.id)}>
          <span class="file-name"><PathText path={row.name} /></span>
          {row.file.closed && <span class="file-label">{closedLabels[row.file.closed]}</span>}
          <span class={`file-indicator ${row.file.change}`} aria-hidden="true">{changeLabels[row.file.change][0]}</span>
        </button>
      </li>)}</ul>
    {files.length === 0 && <p class="empty-list">No changed files.</p>}
    <p class="no-match" aria-live="polite">{filtering && found.length === 0 ? "No file matches the filter." : ""}</p>
  </nav>;
}

// The button that hides and shows the list, with a picture of a side panel.
export function ListButton({ hidden, toggle }: { hidden: boolean; toggle: () => void }) {
  return <button type="button" class="list-button" aria-label="File list" aria-expanded={!hidden} aria-controls="file-panel" title={hidden ? "Show the file list" : "Hide the file list"} onClick={event => {
    // Some browsers do not focus a button that is clicked.
    event.currentTarget.focus({ preventScroll: true });
    toggle();
  }}>
    <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true" focusable="false">
      <rect x="1.75" y="2.75" width="12.5" height="10.5" rx="1.5" />
      <path d="M6 3v10" />
    </svg>
  </button>;
}
