import { files, visibleRows, lineNumber, marker } from "./model";

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text) node.textContent = text;
  return node;
}

const app = document.querySelector<HTMLElement>("#app")!;
const main = el("main", "layout");
const nav = el("nav", "files");
nav.setAttribute("aria-label", "Changed files");
nav.append(el("h2", "", "Changed files"));
const list = el("ul", "file-list");
const buttons = files.map(file => {
  const li = el("li");
  const button = el("button", "file");
  button.type = "button";
  button.dataset.file = String(file.id);
  button.append(el("span", "path", file.path), el("span", "status", file.status));
  button.addEventListener("click", () => { selected = file.id; render(); });
  li.append(button);
  list.append(li);
  return button;
});
nav.append(list);

const panel = el("section", "panel");
const header = el("header", "detail-header");
const heading = el("h2", "selected-path");
const toggle = el("button", "context-toggle");
toggle.id = "toggle-context";
toggle.type = "button";
toggle.addEventListener("click", () => { showContext = !showContext; render(); });
header.append(heading, toggle);
const detail = el("div", "detail");
panel.append(header, detail);
main.append(nav, panel);
app.append(main);

let selected = 0;
let showContext = true;

function render() {
  const file = files[selected];
  buttons.forEach((button, i) => button.setAttribute("aria-pressed", String(i === selected)));
  heading.textContent = file.path;
  toggle.textContent = showContext ? "Hide context" : "Show context";
  toggle.setAttribute("aria-pressed", String(showContext));
  toggle.disabled = Boolean(file.binary);
  if (file.binary) {
    detail.replaceChildren(el("p", "binary", "Binary file"));
    return;
  }
  const rows = el("ol", "rows");
  const fragment = document.createDocumentFragment();
  for (const row of visibleRows(file, showContext)) {
    const li = el("li", `row ${row.kind}`);
    li.append(
      el("span", "old-number", lineNumber(row.oldLine)),
      el("span", "new-number", lineNumber(row.newLine)),
      el("span", "marker", marker(row.kind)),
      el("code", "line-text", row.text),
    );
    fragment.append(li);
  }
  rows.append(fragment);
  detail.replaceChildren(rows);
}

render();
