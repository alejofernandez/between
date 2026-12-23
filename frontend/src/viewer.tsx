import { render } from "preact";
import { useState } from "preact/hooks";
import { displayBytes, displayText, type FileChange, type Comparison, type Session, type Hunk } from "./contract";
import { createViewerChannel } from "./channel";

const labels = { added: "Added", deleted: "Deleted", modified: "Modified", renamed: "Renamed", "mode-changed": "Mode changed", "type-changed": "Type changed" } as const;
const rowMarks = { context: " ", addition: "+", deletion: "−" } as const;
const modeLabels = { "100644": "Regular file", "100755": "Executable file", "120000": "Symbolic link", "160000": "Submodule" } as const;

type View = { status: "connecting" | "loading" | "ready" | "closed"; message: string; session?: Session; comparison?: Comparison };

function pathLabel(hex: string | null) { return hex === null ? "—" : displayBytes(hex); }
function filePath(file: FileChange) { return pathLabel(file.newPath ?? file.oldPath); }
function modeLabel(mode: FileChange["oldMode"]) { return mode === null ? "—" : `${modeLabels[mode]} (${mode})`; }

function TextHunk({ hunk }: { hunk: Hunk }) {
  return <section class="hunk" aria-label="Diff hunk">
    <h3 class="hunk-header">@@ -{hunk.oldStart},{hunk.oldCount} +{hunk.newStart},{hunk.newCount} @@</h3>
    <div class="hunk-rows" role="table" aria-label="Unified diff lines">
      {hunk.rows.map(row => <div key={`${row.old ?? "-"}:${row.new ?? "-"}`} role="row" class={`diff-row ${row.kind}`}>
        <span role="cell" class="line-number old-number">{row.old ?? ""}</span>
        <span role="cell" class="line-number new-number">{row.new ?? ""}</span>
        <span role="cell" class="line-mark" aria-label={row.kind}>{rowMarks[row.kind]}</span>
        <code role="cell" class="line-text">{displayText(row.text)}{row.ending !== "lf" && <span class="line-ending">{row.ending === "crlf" ? " CRLF" : " No newline"}</span>}</code>
      </div>)}
    </div>
  </section>;
}

function FileDetail({ file }: { file: FileChange }) {
  const detail = file.detail;
  return <article class="file-detail" aria-label="Selected file detail">
    <div class="detail-heading">
      <span class={`change-label ${file.change}`}>{labels[file.change]}</span>
      <h2 id="selected-path">{filePath(file)}</h2>
      <dl class="metadata">
        <div><dt>Old path</dt><dd>{pathLabel(file.oldPath)}</dd></div>
        <div><dt>New path</dt><dd>{pathLabel(file.newPath)}</dd></div>
        <div><dt>Old mode</dt><dd>{modeLabel(file.oldMode)}</dd></div>
        <div><dt>New mode</dt><dd>{modeLabel(file.newMode)}</dd></div>
      </dl>
    </div>
    <div class="detail-content" id="file-content">
      {detail.kind === "text" ? detail.hunks.map(hunk => <TextHunk key={`${hunk.oldStart}:${hunk.newStart}`} hunk={hunk} />) :
        detail.kind === "symlink" || detail.kind === "gitlink" ? <div class="notice">
          <h3>{detail.kind === "symlink" ? "Symbolic link targets" : "Submodule references"}</h3>
          <dl class="reference-values"><dt>Old</dt><dd>{detail.old === null ? "—" : detail.kind === "symlink" ? displayBytes(detail.old) : detail.old}</dd><dt>New</dt><dd>{detail.new === null ? "—" : detail.kind === "symlink" ? displayBytes(detail.new) : detail.new}</dd></dl>
        </div> : <div class="notice"><h3>{detail.kind === "binary" ? "Binary file" : detail.kind === "unavailable" ? "Diff unavailable" : "Metadata change"}</h3>
          <p>{detail.kind === "binary" ? "No text diff is available for binary content." : detail.kind === "unavailable" ? "This file’s diff exceeds the available synthetic detail budget." : "Inspect the old and new paths and modes above."}</p></div>}
    </div>
  </article>;
}

function Workspace({ comparison, loading }: { comparison: Comparison; loading: boolean }) {
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const active = comparison.files.find(file => file.id === selectedId) ?? comparison.files[0];
  return <div class="workspace" aria-busy={loading}>
    <nav class="file-panel" aria-label="Changed files">
      <h2>Changed files <span>{comparison.files.length}</span></h2>
      <ul class="file-list">{comparison.files.map(file => <li key={file.id}>
        <button type="button" class="file-button" data-file-id={file.id} aria-pressed={file === active} disabled={loading} onClick={() => setSelectedId(file.id)}>
          <span class={`file-indicator ${file.change}`} aria-hidden="true">{labels[file.change][0]}</span>
          <span class="file-caption"><span class="file-path">{filePath(file)}</span><span class="file-kind">{labels[file.change]}</span></span>
        </button>
      </li>)}</ul>
      {comparison.files.length === 0 && <p class="empty-list">No changed files.</p>}
    </nav>
    {active ? <FileDetail key={active.id} file={active} /> : <div class="notice empty-detail"><h2>No changes to display</h2></div>}
  </div>;
}

function Viewer({ view, read }: { view: View; read: () => void }) {
  return <main class="viewer-shell">
    <header class="viewer-toolbar">
      <div><h1 id="diff">{view.comparison ? displayText(view.comparison.text) : "Synthetic comparison"}</h1>
        <div class="session-meta"><span>Comparison <strong id="comparison">{view.session?.comparison ?? "—"}</strong></span><span>Scopes <strong id="scopes">{view.session?.scopes.join(", ") ?? "—"}</strong></span>{view.comparison && <span>Generation <strong>{view.comparison.generation}</strong></span>}</div>
      </div>
      <button id="read" class="read-button" type="button" disabled={view.status !== "ready"} onClick={read}>Read again</button>
    </header>
    <p id="status" class="viewer-status" role="status">{view.message}</p>
    {view.comparison ? <Workspace key={`${view.comparison.id}:${view.comparison.generation}`} comparison={view.comparison} loading={view.status !== "ready"} /> :
      <div class="notice empty-detail"><h2>{view.status === "closed" ? "Comparison unavailable" : "Waiting for comparison"}</h2></div>}
  </main>;
}

const root = document.getElementById("app")!;
let view: View = { status: "connecting", message: "Connecting to Between…" };
const channel = createViewerChannel({
  loading() { view = { ...view, status: "loading", message: "Reading comparison…" }; update(); },
  ready(session, comparison) { view = { status: "ready", message: "Comparison ready", session, comparison }; update(); },
  closed(message) { view = { status: "closed", message }; update(); },
});
function update() { render(<Viewer view={view} read={channel.readComparison} />, root); }
update();
