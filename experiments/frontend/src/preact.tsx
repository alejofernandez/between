import { render } from "preact";
import { useState } from "preact/hooks";
import { files, visibleRows, lineNumber, marker } from "./model";

function Viewer() {
  const [selected, setSelected] = useState(0);
  const [showContext, setShowContext] = useState(true);
  const file = files[selected];
  return (
    <main class="layout">
      <nav class="files" aria-label="Changed files">
        <h2>Changed files</h2>
        <ul class="file-list">
          {files.map(item => (
            <li key={item.id}>
              <button type="button" class="file" data-file={item.id} aria-pressed={selected === item.id}
                onClick={() => setSelected(item.id)}>
                <span class="path">{item.path}</span><span class="status">{item.status}</span>
              </button>
            </li>
          ))}
        </ul>
      </nav>
      <section class="panel">
        <header class="detail-header">
          <h2 class="selected-path">{file.path}</h2>
          <button type="button" id="toggle-context" class="context-toggle" aria-pressed={showContext}
            disabled={Boolean(file.binary)} onClick={() => setShowContext(value => !value)}>
            {showContext ? "Hide context" : "Show context"}
          </button>
        </header>
        <div class="detail">
          {file.binary ? <p class="binary">Binary file</p> : (
            <ol class="rows">
              {visibleRows(file, showContext).map(row => (
                <li key={row.id} class={`row ${row.kind}`}>
                  <span class="old-number">{lineNumber(row.oldLine)}</span>
                  <span class="new-number">{lineNumber(row.newLine)}</span>
                  <span class="marker">{marker(row.kind)}</span>
                  <code class="line-text">{row.text}</code>
                </li>
              ))}
            </ol>
          )}
        </div>
      </section>
    </main>
  );
}

render(<Viewer />, document.querySelector("#app")!);
