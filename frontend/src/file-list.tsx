// The list of changed files: a filter and the tree (US-044).
import { useLayoutEffect, useMemo, useRef } from "preact/hooks";
import type { FileChange } from "./contract";
import { buildTree, matching, namedFiles, treeRows } from "./file-tree";
import { memo } from "./memo";
import { PathText } from "./path-text";

export const changeLabels = { added: "Added", deleted: "Deleted", modified: "Modified", renamed: "Renamed", "mode-changed": "Mode changed", "type-changed": "Type changed" } as const;
const closedLabels = { lockfile: "Lockfile", large: "Large file", deferred: "Not loaded" } as const;

// What lasts as long as the page, also over a refresh. Nothing is stored.
export type ListState = { closed: ReadonlySet<string>; filter: string; hidden: boolean; toggleFolder: (key: string) => void; setFilter: (filter: string) => void };

type Props = { files: FileChange[]; active?: FileChange; choose: (fileId: string) => void } & ListState;

// Each row has only properties of its own, so another current file renders two
// rows again, and not up to 2,000.
const FolderRow = memo(function ({ id, name, depth, open, marked, filtering, toggle }: { id: string; name: string; depth: number; open: boolean; marked: boolean; filtering: boolean; toggle: (key: string) => void }) {
  return <li>
    <button type="button" class={`folder-button depth-${depth}${marked ? " marked" : ""}`} aria-expanded={open} aria-disabled={filtering} title={name}
      aria-label={marked ? `${name}, contains the selected file` : undefined}
      onClick={event => {
        // Some browsers do not focus a button that is clicked.
        event.currentTarget.focus({ preventScroll: true });
        if (!filtering) toggle(id);
      }}>
      <span class="folder-name"><PathText path={name} /></span>
      {marked && <span class="folder-mark" aria-hidden="true">●</span>}
    </button>
  </li>;
});

const FileRow = memo(function ({ file, name, path, depth, current, choose }: { file: FileChange; name: string; path: string; depth: number; current: boolean; choose: (fileId: string) => void }) {
  return <li>
    <button type="button" class={`file-button depth-${depth}`} data-file-id={file.id} title={path} aria-label={[path, changeLabels[file.change], file.closed && closedLabels[file.closed]].filter(Boolean).join(", ")}
      aria-current={current ? "true" : undefined} onClick={event => {
        // Some browsers do not focus a button that is clicked.
        event.currentTarget.focus({ preventScroll: true });
        choose(file.id);
      }}>
      <span class="file-name"><PathText path={name} /></span>
      {file.closed && <span class="file-label">{closedLabels[file.closed]}</span>}
      <span class={`file-indicator ${file.change}`} aria-hidden="true">{changeLabels[file.change][0]}</span>
    </button>
  </li>;
});

export const FileList = memo(function ({ files, active, choose, closed, filter, hidden, toggleFolder, setFilter }: Props) {
  // The paths are shown and the tree is built only when the list or the filter changes.
  const named = useMemo(() => namedFiles(files), [files]);
  const found = useMemo(() => matching(named, filter), [named, filter]);
  const tree = useMemo(() => buildTree(found), [found]);
  const selected = active ? (active.newPath ?? active.oldPath) : null;
  const filtering = filter !== "";
  const rows = useMemo(() => treeRows(tree, closed, selected, filtering), [tree, closed, selected, filtering]);
  const panel = useRef<HTMLElement>(null);
  // When the list appears and when another file becomes the current one, that file
  // or its closed folder is brought into view, with as little scrolling as needed.
  useLayoutEffect(() => {
    const scroller = panel.current!;
    const row = scroller.querySelector(".file-button[aria-current], .folder-button.marked");
    if (hidden || !row) return;
    const box = row.getBoundingClientRect();
    const top = scroller.querySelector(".file-head")!.getBoundingClientRect().bottom;
    const bottom = scroller.getBoundingClientRect().bottom;
    if (box.top < top) scroller.scrollTop += box.top - top;
    else if (box.bottom > bottom) scroller.scrollTop += box.bottom - bottom;
  }, [hidden, active]);
  return <nav class="file-panel" id="file-panel" aria-label="Changed files" ref={panel} hidden={hidden}>
    <div class="file-head">
      <h2>Changed files <span>{filtering ? `${found.length} of ${files.length}` : files.length}</span></h2>
      {files.length > 0 && <input type="search" class="file-filter" aria-label="Filter files" placeholder="Filter files" autocomplete="off" autocapitalize="off" spellcheck={false} value={filter}
        onInput={event => setFilter(event.currentTarget.value)}
        onKeyDown={event => {
          // An empty filter leaves the key to the viewer, which can close the list.
          if (event.key !== "Escape" || event.currentTarget.value === "") return;
          event.preventDefault();
          setFilter("");
        }} />}
    </div>
    <ul class="file-list">{rows.map(row => row.kind === "folder" ?
      <FolderRow key={`folder-${row.key}`} id={row.key} name={row.name} depth={row.depth} open={row.open} marked={row.marked} filtering={filtering} toggle={toggleFolder} /> :
      <FileRow key={row.file.id} file={row.file} name={row.name} path={row.path} depth={row.depth} current={row.file === active} choose={choose} />)}</ul>
    {files.length === 0 && <p class="empty-list">No changed files.</p>}
    <p class="no-match" aria-live="polite">{filtering && found.length === 0 ? "No file matches the filter." : ""}</p>
  </nav>;
});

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
