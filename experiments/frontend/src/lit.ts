import { LitElement, html } from "lit";
import { repeat } from "lit/directives/repeat.js";
import { files, visibleRows, lineNumber, marker } from "./model";

class Viewer extends LitElement {
  static properties = { selected: { state: true }, showContext: { state: true } };
  selected = 0;
  showContext = true;

  // Use the same light DOM and external stylesheet as the other candidates.
  protected createRenderRoot() { return this; }

  protected render() {
    const file = files[this.selected];
    return html`
      <main class="layout">
        <nav class="files" aria-label="Changed files">
          <h2>Changed files</h2>
          <ul class="file-list">
            ${repeat(files, item => item.id, item => html`
              <li><button type="button" class="file" data-file=${item.id} aria-pressed=${this.selected === item.id}
                @click=${() => { this.selected = item.id; }}>
                <span class="path">${item.path}</span><span class="status">${item.status}</span>
              </button></li>`)}
          </ul>
        </nav>
        <section class="panel">
          <header class="detail-header">
            <h2 class="selected-path">${file.path}</h2>
            <button type="button" id="toggle-context" class="context-toggle" aria-pressed=${this.showContext}
              ?disabled=${Boolean(file.binary)} @click=${() => { this.showContext = !this.showContext; }}>
              ${this.showContext ? "Hide context" : "Show context"}
            </button>
          </header>
          <div class="detail">
            ${file.binary ? html`<p class="binary">Binary file</p>` : html`
              <ol class="rows">
                ${repeat(visibleRows(file, this.showContext), row => row.id, row => html`
                  <li class="row ${row.kind}">
                    <span class="old-number">${lineNumber(row.oldLine)}</span>
                    <span class="new-number">${lineNumber(row.newLine)}</span>
                    <span class="marker">${marker(row.kind)}</span>
                    <code class="line-text">${row.text}</code>
                  </li>`)}
              </ol>`}
          </div>
        </section>
      </main>`;
  }
}

customElements.define("between-spike-viewer", Viewer);
document.querySelector("#app")!.append(document.createElement("between-spike-viewer"));
