// Actual compiled synthetic application. SR-05, SR-06, SR-09, SR-15–SR-24.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { mkdir, writeFile } from "node:fs/promises";
import { chromium, firefox, webkit } from "playwright";
import { createRepository, hostile } from "./repository.mjs";

const executable = fileURLToPath(new URL("../../target/debug/between", import.meta.url));
const visual = process.argv.includes("--visual");
const only = process.argv.find(value => value.startsWith("--engine="))?.slice("--engine=".length);
const visualDirectory = new URL("../../test-results/us-017/", import.meta.url);
const listDirectory = new URL("../../test-results/us-022/", import.meta.url);
const closedDirectory = new URL("../../test-results/us-024/", import.meta.url);
const longDirectory = new URL("../../test-results/us-029/", import.meta.url);
const refreshDirectory = new URL("../../test-results/us-033/", import.meta.url);
const workingDirectory = new URL("../../test-results/us-034/", import.meta.url);
const shortenedDirectory = new URL("../../test-results/us-036/", import.meta.url);
const marksDirectory = new URL("../../test-results/us-037/", import.meta.url);
const repositoryDirectory = new URL("../../test-results/us-031/", import.meta.url);
const outlineDirectory = new URL("../../test-results/us-039/", import.meta.url);
const contextDirectory = new URL("../../test-results/us-041/", import.meta.url);
const sidesDirectory = new URL("../../test-results/us-038/", import.meta.url);
const codeDirectory = new URL("../../test-results/us-042/", import.meta.url);
const headerDirectory = new URL("../../test-results/us-043/", import.meta.url);
const treeDirectory = new URL("../../test-results/us-044/", import.meta.url);
const namesDirectory = new URL("../../test-results/us-045/", import.meta.url);
const editsDirectory = new URL("../../test-results/us-047/", import.meta.url);
const namedDirectory = new URL("../../test-results/us-048/", import.meta.url);
const groupsDirectory = new URL("../../test-results/us-054/", import.meta.url);
const cardDirectory = new URL("../../test-results/us-050/", import.meta.url);
const panelDirectory = new URL("../../test-results/us-052/", import.meta.url);
const wholeDirectory = new URL("../../test-results/us-053/", import.meta.url);
const innerDirectory = new URL("../../test-results/us-055/", import.meta.url);
const phoneDirectory = new URL("../../test-results/us-069/", import.meta.url);

async function capture(page, name, directory = visualDirectory) {
  await page.evaluate(() => document.fonts.ready);
  const child = page.frames().find(frame => frame !== page.mainFrame());
  if (child) await child.evaluate(() => document.fonts.ready);
  // What was just scrolled into view is painted with the next frames.
  if (child) await child.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  const options = { animations: "disabled", caret: "hide" };
  const first = await page.screenshot(options);
  const second = await page.screenshot(options);
  await mkdir(directory, { recursive: true });
  await writeFile(new URL(`${name}.png`, directory), first);
  if (!first.equals(second)) {
    await writeFile(new URL(`${name}-repeat.png`, directory), second);
    throw new Error("visual capture differs on immediate repeat");
  }
  console.log(`  PASS repeatable visual capture ${name}`);
}

function check(condition, name) {
  if (!condition) throw new Error(name);
}

async function within(promise, milliseconds) {
  let timer;
  try {
    return await Promise.race([
      promise,
      new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error("deadline exceeded")), milliseconds);
      }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}

const startDemo = (options = []) => start(["--demo", ...options]);

// Without a home folder, Between has no personal ignore file to read. The other
// variables could name the real one, or the real configuration of Git.
async function start(args, home) {
  const environment = { ...process.env };
  for (const name of ["HOME", "XDG_CONFIG_HOME", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_COUNT", "GIT_CONFIG_PARAMETERS"]) delete environment[name];
  if (home) environment.HOME = home;
  const child = spawn(executable, args, { stdio: ["ignore", "pipe", "ignore"], env: environment });
  const exit = new Promise(resolve => {
    child.once("exit", resolve);
    child.once("error", resolve);
  });
  const lines = createInterface({ input: child.stdout });
  async function stop() {
    lines.close();
    if (child.exitCode === null && child.signalCode === null) child.kill("SIGTERM");
    try {
      await within(exit, 3000);
    } catch {
      child.kill("SIGKILL");
      await within(exit, 3000);
    }
  }
  try {
    const launch = await within(new Promise((resolve, reject) => {
      lines.once("line", resolve);
      child.once("error", reject);
      child.once("exit", () => reject(new Error("demo stopped")));
    }), 5000);
    const url = new URL(launch);
    check(url.protocol === "http:" && url.hostname === "127.0.0.1" &&
      url.port && url.pathname === "/" && !url.search &&
      /^#ticket=[0-9a-f]{64}$/.test(url.hash), "launch contract");
    return { launch, origin: url.origin, stop, exit };
  } catch {
    await stop();
    throw new Error("could not start Between");
  }
}

async function context(browser, callback) {
  const isolated = await browser.newContext({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 1, colorScheme: "light", reducedMotion: "reduce" });
  try {
    const page = await isolated.newPage();
    page.setDefaultTimeout(8000);
    page.setDefaultNavigationTimeout(8000);
    // US-069: across 640 pixels of width the viewer changes its view, and it hears
    // of a new size with the next frame. So a resize waits for two frames.
    const resize = page.setViewportSize.bind(page);
    page.setViewportSize = async size => {
      await resize(size);
      for (const frame of page.frames().filter(frame => frame !== page.mainFrame())) {
        await frame.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      }
    };
    await callback(page);
  } finally {
    await isolated.close();
  }
}

const demoComparison = { id: /^demo-a$/, text: "Synthetic comparison A: added greeting" };

// US-052 shows every file in one panel. Most scenarios are about one file, so they
// look at the card of the current file alone: the other cards are moved far above
// and below, in their order, and take no room. The scenarios of US-052 do not use this.
async function showAlone(page) {
  await page.addInitScript(() => {
    if (parent === window) return;
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(`
      html[data-isolated] .cards:has([data-alone]) .card:not([data-alone]) { position: fixed; visibility: hidden; left: 0; top: -1000000px; width: 800px; }
      html[data-isolated] .cards [data-alone] ~ .card:not([data-alone]) { top: 1000000px; }`);
    document.adoptedStyleSheets = [sheet];
    let path;
    const mark = fileId => {
      const root = document.documentElement;
      if (!root) return;
      const alone = !root.hasAttribute("data-neighbors");
      const again = alone !== root.hasAttribute("data-isolated");
      if (again) root.toggleAttribute("data-isolated", alone);
      // The same card as before, when the neighbors go.
      if (!alone || (again && document.querySelector("[data-alone]"))) return;
      const cards = [...document.querySelectorAll(".card")];
      const wanted = fileId ?? document.querySelector(".file-button[aria-current=true]")?.dataset.fileId;
      // The button of the current file can be in a closed folder.
      const card = cards.find(card => card.dataset.fileId === wanted) ?? cards.find(card => card.getAttribute("aria-label") === path) ?? cards[0];
      if (!card || card.hasAttribute("data-alone")) return;
      for (const other of cards) other.toggleAttribute("data-alone", other === card);
      path = card.getAttribute("aria-label");
    };
    document.addEventListener("click", event => {
      const button = event.target.closest?.(".file-button");
      if (button) mark(button.dataset.fileId);
    }, true);
    new MutationObserver(() => mark()).observe(document, { subtree: true, childList: true, attributeFilter: ["aria-current", "data-neighbors"] });
  });
}
// What is inside a card. The other cards have the same elements.
const inCard = /^(code|button|h2)?(\.|\[data-(function|gap|side))(card|detail-bar|detail-content|fold\b|file-path|facts?|fact-path|function|other|gap|diff|split|line|mark|hidden-char|tab\b|notice|closed-file|load|reference|show-more|rows-shown|more-rows|new-number|old-number|all-functions|whole-function|expand|=|\])/;
const aloneIn = frame => ({
  locator: (selector, options) => frame.locator(inCard.test(selector) ? selector.startsWith(".card") ? selector.replace(".card", ".card[data-alone]") : `.card[data-alone] :is(${selector})` : selector, options),
  getByRole: (...args) => frame.getByRole(...args),
  getByTitle: (...args) => frame.getByTitle(...args),
});

async function ready(page, launch, comparison = demoComparison) {
  if (!comparison.panel) await showAlone(page);
  await page.goto(launch, { waitUntil: "domcontentloaded" });
  await page.locator("#status").filter({ hasText: "Session connected" }).waitFor();
  const iframe = page.locator("iframe");
  check(await iframe.count() === 1, "one iframe");
  check(await iframe.getAttribute("sandbox") === "allow-scripts", "opaque sandbox");
  check(await page.evaluate(() => location.hash === ""), "launch fragment removed");
  const frame = comparison.panel ? page.frameLocator("iframe") : aloneIn(page.frameLocator("iframe"));
  await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
  check(comparison.id.test(await frame.locator("#comparison").textContent()), "comparison id");
  const refreshes = comparison.refreshes === true;
  check((await frame.locator("#scopes code").allTextContents()).join(", ") === `session:read, diff:read${comparison.repository ? ", context:read" : ""}${refreshes ? ", diff:refresh" : ""}`, "scopes");
  check(await frame.locator("#refresh").count() === Number(refreshes) && await frame.locator("#read").count() === Number(!refreshes), "refresh only with its scope");
  check(await frame.locator("#diff").textContent() === comparison.text, "comparison text");
  const child = page.frames().find(candidate => candidate !== page.mainFrame());
  check(child && await child.evaluate(() => self.origin === "null"), "opaque origin");
  check(await frame.locator(".workspace").evaluate(node => getComputedStyle(node).display === "grid"), "embedded viewer stylesheet applied");
  // The first three files load before anything else is measured.
  await frame.locator(".workspace:not(:has(.card:nth-child(-n + 3) .loading))").waitFor();
  return frame;
}

// A row of the tree shows the name alone. Its title has the complete path.
const fileButton = (frame, path) => frame.locator(".file-button").and(frame.getByTitle(path));

// The kind of change and the label of a file, from its accessible name.
const kindOf = button => {
  const title = button.getAttribute("title"), name = button.getAttribute("aria-label");
  return name.startsWith(`${title}, `) ? name.slice(title.length + 2).split(", ").join(" · ") : `unexpected name ${name}`;
};

// The chosen file is the current one, and its detail is there.
// In a list that is closed, the row of the chosen file is there but not seen.
async function fileShown(frame, button, state = "visible") {
  await button.and(frame.locator("[aria-current=true]")).waitFor({ state });
  await frame.locator(`.card[data-file-id="${await button.getAttribute("data-file-id")}"]:not(:has(.loading))`).waitFor();
}

async function selectFile(frame, path, keyboard = false) {
  const button = fileButton(frame, path);
  check(await button.count() === 1, "unique changed file");
  // US-069: on a compact screen the list is opened first, and the choice closes it.
  const list = frame.locator(".list-button[aria-expanded=false]");
  const compact = await frame.locator("body").evaluate(() => matchMedia("(max-width: 640px), (max-height: 480px)").matches);
  if (compact && await list.count() === 1) await list.click();
  if (keyboard) await button.press("Enter"); else await button.click();
  await fileShown(frame, button, compact ? "attached" : "visible");
  return await button.getAttribute("data-file-id");
}

async function refreshed(frame) {
  await frame.locator("#refresh").click();
  await frame.locator("#status").filter({ hasText: "Comparison refreshed" }).waitFor();
}

// The notable facts of the selected file, one after another. Empty without the row.
async function facts(frame) {
  return (await frame.locator(".facts p").allTextContents()).join("|");
}

// Side by side is the first view at this width. A scenario that checks the
// unified view chooses it, once a text diff is shown.
async function unified(frame) {
  const button = frame.getByRole("button", { name: "Unified", exact: true });
  await button.click();
  check(await button.getAttribute("aria-pressed") === "true", "unified view chosen");
}

// The kinds of the shown rows, from top to bottom, one letter each.
async function rowKinds(rows) {
  const boxes = await rows.evaluateAll(nodes => nodes.map(node =>
    [node.getBoundingClientRect().top, node.classList.contains("deletion") ? "-" : node.classList.contains("addition") ? "+" : " "]));
  return boxes.sort(([a], [b]) => a - b).map(([, kind]) => kind).join("");
}

async function inspectDetails(frame, captureText, captureLink) {
  const selections = [];
  check(await frame.locator(".file-button").count() === 14, "changed files visible");
  check(await frame.locator(".file-path").textContent() === "assets/icon.bin", "first sorted file selected");
  selections.push(await selectFile(frame,"src/greeting.ts"));
  await unified(frame);
  check(await frame.locator(".gap-row").count() === 1 && await frame.locator(".gap-button").count() === 0, "the hidden lines are counted, and the demo cannot show them");
  const blocks = (await rowKinds(frame.locator(".diff-row"))).split(" ").filter(Boolean);
  check(blocks.length === 2 && blocks.every(block => /^-+\++$/.test(block)), "deletions above their replacement");
  check(await frame.locator(".diff-row.deletion .old-number").first().textContent() === "3", "old line number");
  check(await frame.locator(".diff-row.addition .new-number").first().textContent() === "3", "new line number");
  check((await frame.locator(".diff-row.addition .line-text").first().textContent()).includes('<em>literal markup</em> & "quotes"'), "literal markup row");
  check(await frame.locator(".line-text em").count() === 0, "no parsed markup");
  check(await frame.locator(".line-ending").filter({ hasText: "CRLF" }).count() === 2, "CRLF distinction");
  check(await frame.locator(".line-ending").filter({ hasText: "No newline" }).count() === 2, "missing newline distinction");
  await captureText?.();
  selections.push(await selectFile(frame,"<b>literal</b>",true));
  check((await frame.locator(".file-path").textContent()).includes('<b>literal</b>'), "literal file path");
  check((await frame.locator(".file-path").textContent()).includes("\\xff"), "invalid path byte escaped");
  check(await frame.locator(".file-path b").count() === 0, "path remains text");
  check((await frame.locator(".line-text").first().textContent()).includes("\\u{202e}"), "bidi control escaped");
  selections.push(await selectFile(frame,"src/legacy.ts"));
  check(await frame.locator(".diff-row.deletion").count() === 1, "deleted file detail");
  selections.push(await selectFile(frame,"docs/overview.md"));
  check((await facts(frame)) === "Renamed from docs/intro.md", "rename old path");
  check(await frame.locator(".file-path").getAttribute("title") === "docs/overview.md", "rename new path");
  selections.push(await selectFile(frame,"scripts/check.sh"));
  check((await facts(frame)) === "Mode changed from Regular file (100644) to Executable file (100755)", "mode change");
  selections.push(await selectFile(frame,"current"));
  check((await frame.locator(".reference-values").textContent()).includes("new\\xfe"), "link target bytes as text");
  await captureLink?.();
  selections.push(await selectFile(frame,"vendor/example"));
  check((await frame.locator(".reference-values").textContent()).includes("0f".repeat(20)), "gitlink ID");
  selections.push(await selectFile(frame,"config"));
  check((await facts(frame)).includes("120000"), "type change mode");
  selections.push(await selectFile(frame,"generated/large.txt"));
  check(await frame.locator(".line-cut").textContent() === "Shortened: 3,585 of 4,097 bytes not shown", "shortened line");
  selections.push(await selectFile(frame,"src/empty.ts"));
  check(await frame.locator(".notice h3").textContent() === "Empty file", "empty file state");
  selections.push(await selectFile(frame,"assets/icon.bin"));
  check(await frame.locator(".notice h3").textContent() === "Binary file", "binary file state");
  check((await frame.locator(".reference-values").textContent()).includes(`2 bytes${"0c".repeat(20)}`), "binary size and object ID");
  return selections;
}

// Closed files show their reason, sizes and IDs, and content only after a load.
async function closedFiles(page, launch, engine) {
  const details = [];
  page.on("request", request => {
    if (request.method() !== "POST" || new URL(request.url()).pathname !== "/api/rpc") return;
    const call = request.postDataJSON();
    if (call.op === "diff:detail") details.push(call.open);
  });
  const frame = await ready(page, launch);
  const shot = name => visual && engine === "chromium" ? capture(page, name, closedDirectory) : undefined;
  const kind = path => fileButton(frame, path).evaluate(kindOf);
  const load = frame.locator(".load-diff");
  check(await frame.locator(".file-path").textContent() === "assets/icon.bin", "the first file is the current one");
  check(await kind("package-lock.json") === "Modified · Lockfile", "lockfile reason listed");
  check(await kind("data/records.csv") === "Modified · Large file" && await kind("data/archive.csv") === "Modified · Large file", "large reason listed");
  check(await kind("src/greeting.ts") === "Modified", "other files have no reason");

  await selectFile(frame, "package-lock.json");
  const described = await frame.locator(".closed-file").textContent();
  check(described.includes("Diff not loaded") && described.includes("Lockfiles are not loaded automatically"), "lockfile described");
  check(described.includes(" bytes" + "12".repeat(20)) && described.includes(" bytes" + "15".repeat(20)), "sizes and object IDs shown");
  check(described.includes("Each size is the one recorded for this comparison."), "recorded size stated");
  check(await frame.locator(".diff-row").count() === 0, "no content before a load");
  await shot("closed-lockfile");
  await load.press("Enter");
  await frame.locator(".diff-table").waitFor();
  check(await frame.locator("body").evaluate(() => document.activeElement?.className) === "detail-content", "focus moves to the loaded diff");
  await unified(frame);
  check((await frame.locator(".diff-row.addition").textContent()).includes("1.0.1"), "loaded lockfile diff");
  check(await rowKinds(frame.locator(".diff-row")) === "   -+   ", "deletion above its replacement");
  await shot("opened-lockfile");

  await frame.locator("#read").click();
  await frame.locator(".closed-file").waitFor();
  check((await frame.locator(".file-path").textContent()) === "package-lock.json" && await frame.locator(".diff-row").count() === 0, "reading again closes the file");

  await selectFile(frame, "data/records.csv");
  await shot("closed-large");
  await load.click();
  await frame.locator(".diff-table").waitFor();
  check(await frame.locator(".diff-row.addition").count() === 2045, "loaded large diff");
  await selectFile(frame, "data/archive.csv");
  check((await frame.locator(".closed-file").textContent()).includes("above the 4 MiB limit") && await load.count() === 0, "too large to load");
  await shot("closed-above-limit");
  check(details.join(",") === "false,false,false,false,true,false,false,true,false", `only a load opens a file: ${details}`);
}

// A diff with two pages in the real demo: 2,048 rows, then 12 that start inside
// the same hunk. Rows, focus and scroll position stay while the second page loads.
async function longDiff(page, launch, engine) {
  const details = [];
  let backend = async route => route.continue();
  await page.route("**/api/rpc", async route => {
    const call = route.request().postDataJSON();
    if (call.op !== "diff:detail") return route.continue();
    details.push(`${call.fileId}:${call.open}:${call.after}`);
    return call.after > 0 ? backend(route, call) : route.continue();
  });
  const frame = await ready(page, launch);
  const shot = name => visual && engine === "chromium" ? capture(page, name, longDirectory) : undefined;
  const rows = frame.locator(".diff-row");
  const more = frame.locator(".show-more");
  const scroller = frame.locator(".file-detail");
  const focused = () => frame.locator("body").evaluate(() => document.activeElement?.className);
  // The scroll position, and where the last row of the first page is on screen.
  const position = () => scroller.evaluate(node => [node.scrollTop, node.querySelectorAll("[data-alone] .diff-row")[2047].getBoundingClientRect().top].join());
  const hidden = async () => (await frame.locator(".gap-row").allTextContents()).join();
  const firstPage = async () => {
    await frame.locator(".load-diff").click();
    await more.waitFor();
    await unified(frame);
    check(await rows.count() === 2048, "first page shown at once");
    check(await frame.locator(".rows-shown").textContent() === "Showing 2,048 of 2,060 rows", "missing rows stated");
    check(await hidden() === "4,998 unchanged lines", "no hidden lines stated after the last loaded row");
    await more.scrollIntoViewIfNeeded();
  };
  const complete = async () => {
    await rows.nth(2059).waitFor();
    check(await rows.count() === 2060, "pieces appear as one hunk");
    check(await hidden() === "4,998 unchanged lines,8,942 unchanged lines,2 unchanged lines", `every hidden line stated: ${await hidden()}`);
    check(await more.count() === 0 && await frame.locator(".rows-shown").count() === 0, "nothing more to show");
    const numbers = await frame.locator(".new-number").allTextContents();
    check(numbers.slice(0, 2052).every((number, index) => Number(number) === 4999 + index), "every line once and in order");
  };

  await selectFile(frame, "data/records.csv");
  await firstPage();
  await shot("long-partial");
  const held = gate(() => true);
  backend = async (route, call) => { await held.hold(call); await route.continue(); };
  await more.focus();
  const before = await position();
  check(!before.startsWith("0,"), "diff scrolled");
  await page.keyboard.press("Enter");
  await within(held.waiting, 8000);
  await frame.locator("#status").filter({ hasText: "Reading more rows" }).waitFor();
  check(await rows.count() === 2048 && await more.getAttribute("aria-disabled") === "true", "rows stay while reading");
  check(await focused() === "read-button show-more" && await position() === before, "focus and scroll kept while reading");
  await page.keyboard.press("Enter");
  held.release();
  await complete();
  check(await focused() === "detail-content" && await position() === before, "focus and scroll kept after reading");
  await shot("long-complete");
  await frame.getByRole("button", { name: "Side by side", exact: true }).click();
  check(await fits(frame) && await frame.locator(".split .line-number").evaluateAll(nodes => nodes.every(node => node.scrollWidth <= node.clientWidth)),
    "numbers of five digits fit side by side");
  check(details.join() === "f1:false:0,f2:false:0,f3:false:0,f5:false:0,f5:true:0,f5:true:2048", `one page for each request: ${details}`);

  // With the mouse, after the file was closed by reading again.
  backend = async route => route.continue();
  await frame.locator("#read").click();
  await firstPage();
  const clicked = await position();
  await more.click();
  await complete();
  check(await position() === clicked, "scroll kept after click");

  // The working file changed between two pages.
  const answer = (route, call, detail) => route.fulfill({ status: 200, contentType: "application/json",
    body: JSON.stringify({ v: 11, id: call.id, result: { id: "demo-a", generation: 1, fileId: call.fileId, detail } }) });
  backend = async (route, call) => answer(route, call, { kind: "unavailable", reason: "changed" });
  await frame.locator("#read").click();
  await firstPage();
  await more.press("Enter");
  await frame.locator(".notice h3").filter({ hasText: "Diff unavailable" }).waitFor();
  check(await rows.count() === 0 && await more.count() === 0, "no rows of an unavailable diff");
  check(await focused() === "detail-content", "focus kept on the unavailable state");
  await shot("long-unavailable");

  // A page that does not follow ends the session in the host.
  backend = async (route, call) => answer(route, call, { kind: "text", total: 2060, after: 2048, outline: null, rest: 0, hunks: [{ oldStart: 5001, oldCount: 0, newStart: 7048, newCount: 1, continues: true,
    rows: [{ kind: "addition", old: null, new: 7048, text: "skipped a line", ending: "lf", cut: null }] }] });
  await frame.locator("#read").click();
  await firstPage();
  await more.press("Enter", { noWaitAfter: true });
  await page.locator("#status").filter({ hasText: "Invalid backend response" }).waitFor();
  check(await page.locator("iframe").count() === 0, "malformed page revokes the viewer");
}

// Real repositories, created by this suite. The names and contents are hostile.
const shownFolder = "<img src=x onerror=alert(1)>\\u{202e}";
const shownBranch = "<b>topic</b>\\u{202e}";
// A path is shown by its bytes, unlike other text.
const shownNewFile = "<b>new</b>\\u{202e}\\u{1b}[2J.txt";
const shownFile = "<script>alert(1)</script>\\u{1b}[2J.txt";

async function repositoryComparison(browser, engine, args, title, scenario, prepare) {
  const repository = createRepository();
  let session;
  try {
    repository.write("edited.txt", "staged\n");
    repository.write("Cargo.lock", "version = 3\n");
    repository.git("add", "--all");
    repository.write("edited.txt", "not staged\n");
    prepare?.(repository);
    session = await start([...args, "--repo", repository.path], repository.home);
    await context(browser, async page => {
      const problems = [];
      page.on("pageerror", () => problems.push("pageerror"));
      page.on("dialog", dialog => { problems.push("dialog"); void dialog.dismiss(); });
      page.on("console", message => { if (/content security policy|violates.*policy|refused to (?:load|apply|execute)/i.test(message.text())) problems.push("CSP"); });
      await scenario.before?.(page);
      const frame = await ready(page, session.launch, { id: /^[0-9a-f]{32}$/, text: `${shownFolder}: ${title}`, repository: true, panel: scenario.panel, refreshes: args.includes("INDEX") || args.includes("WORK") });
      await scenario({ page, frame, repository, engine });
      check(await frame.locator("img, script[src='x'], #diff *, .file-name :not(.path-part), .folder-name :not(.path-part), .path-part *, .line-text b, .line-text img").count() === 0, "repository text created no elements");
      check(problems.length === 0, "no script, page error or policy report");
    });
  } finally {
    try { await session?.stop(); } finally { repository.discard(); }
  }
}

async function listed(frame, expected) {
  const files = await frame.locator(".file-button").evaluateAll((buttons, source) => {
    const kindOf = new Function(`return ${source}`)();
    return buttons.map(button => `${button.getAttribute("title")}|${kindOf(button)}`);
  }, kindOf.toString());
  check(files.sort().join("\n") === [...expected].sort().join("\n"), "changed files");
}

const topicFiles = ["Cargo.lock|Modified · Lockfile", `${shownFile}|Added`, "edited.txt|Modified", "image.bin|Modified",
  "long.txt|Added", "new name.txt|Renamed", "removed.txt|Deleted"];

async function committedComparison({ page, frame, engine }) {
  await listed(frame, topicFiles);
  const rows = frame.locator(".diff-row");
  const capturing = visual && engine === "chromium";
  await selectFile(frame, "edited.txt");
  await unified(frame);
  check(await frame.locator(".diff-row.addition .line-text").textContent() === "<img src=x onerror=alert(1)>\\u{202e}", "hostile line shown as text");
  check(await frame.locator(".diff-row.deletion .line-text").textContent() === "two", "old line");
  if (capturing) await capture(page, "repository-text", repositoryDirectory);
  await selectFile(frame, "<script>");
  check(await frame.locator(".file-path").textContent() === shownFile, "hostile file name shown as text");
  await selectFile(frame, "new name.txt");
  check((await facts(frame)) === "Renamed from old name.txt", "rename");
  await selectFile(frame, "removed.txt");
  check(await rows.count() === 1 && await frame.locator(".diff-row.deletion").count() === 1, "deletion");
  await selectFile(frame, "image.bin");
  check(await frame.locator(".notice h3").textContent() === "Binary file", "binary file");
  await selectFile(frame, "Cargo.lock");
  check(await rows.count() === 0, "closed file not loaded");
  await frame.locator(".load-diff").click();
  await frame.locator(".diff-table").waitFor();
  check((await frame.locator(".diff-row.addition").textContent()).includes("version = 2"), "closed file loaded");
  await selectFile(frame, "long.txt");
  for (const count of [4096, 5000]) {
    await frame.locator(".show-more").click();
    await rows.nth(count - 1).waitFor();
  }
  check(await rows.count() === 5000 && await frame.locator(".gap-row").count() === 0 && await frame.locator(".show-more").count() === 0, "every page of a long diff");
  check(await rows.last().locator(".line-text").textContent() === "line 5000", "last row");
}

async function directComparison({ frame }) {
  await listed(frame, [...topicFiles, "main-only.txt|Deleted"]);
}

// Nothing after the start changes the comparison, except that an object can be
// lost. A refresh that needs a lost object fails and changes nothing.
async function stagedComparison({ frame, repository: { git, write, remove } }) {
  const expected = ["edited.txt|Modified", "Cargo.lock|Modified · Lockfile"];
  await listed(frame, expected);
  const lose = path => { const id = git("rev-parse", `:${path}`); remove(`.git/objects/${id.slice(0, 2)}/${id.slice(2)}`); };
  git("commit", "--quiet", "-m", "moved");
  git("branch", "--force", "main", "HEAD");
  write("edited.txt", "changed later\n");
  write("added later.txt", "changed later\n");
  git("add", "--all");
  lose("Cargo.lock");
  await selectFile(frame, "Cargo.lock");
  await selectFile(frame, "edited.txt");
  await unified(frame);
  await listed(frame, expected);
  check(await frame.locator(".diff-row.addition .line-text").textContent() === "staged", "captured content");
  await selectFile(frame, "Cargo.lock");
  await frame.locator(".load-diff").click();
  await frame.locator(".notice h3").filter({ hasText: "Diff unavailable" }).waitFor();
  check((await frame.locator(".detail-content").textContent()).includes("missing, damaged"), "lost object reported");
  lose("added later.txt");
  await frame.locator("#refresh").click();
  await frame.locator("#status").filter({ hasText: "Git data is missing or damaged, so the earlier comparison is still shown." }).waitFor();
  await listed(frame, expected);
  await selectFile(frame, "edited.txt");
  check(await frame.locator(".diff-row.addition .line-text").textContent() === "staged", "captured content after a failed refresh");
}

// US-033: every state change is made by Git in the repository, and reaches the
// viewer only through the button.
async function refreshedComparison({ page, frame, engine, repository: { git, write, conflict } }) {
  const calls = [];
  let hold;
  await page.route("**/api/rpc", async route => {
    const call = route.request().postDataJSON();
    calls.push(call);
    await hold?.(call);
    await route.continue();
  });
  const start = git("rev-parse", "HEAD");
  const button = frame.locator("#refresh");
  const status = text => frame.locator("#status").filter({ hasText: text }).waitFor();
  const refresh = async text => { await button.click(); await status(text); };
  const focused = () => frame.locator("body").evaluate(() => document.activeElement?.id);
  const pressed = () => frame.locator(".file-button[aria-current=true]").getAttribute("title");
  const added = () => frame.locator(".diff-row.addition .line-text").first().textContent();
  const shot = name => visual && engine === "chromium" ? capture(page, name, refreshDirectory) : undefined;
  const first = ["edited.txt|Modified", "Cargo.lock|Modified · Lockfile"];

  // Newly staged, changed and unstaged files, and a base branch that moved.
  await selectFile(frame, "edited.txt");
  await unified(frame);
  write("a new.txt", "new\n");
  write("edited.txt", "staged later\n");
  write("long.txt", Array.from({ length: 3000 }, (_, index) => `changed ${index + 1}\n`).join(""));
  git("add", "a new.txt", "edited.txt", "long.txt");
  git("reset", "--quiet", "HEAD", "Cargo.lock");
  git("commit", "--quiet", "-m", "moved");
  await selectFile(frame, "Cargo.lock");
  await selectFile(frame, "edited.txt");
  await listed(frame, first);
  check(await added() === "staged" && calls.every(call => call.op === "diff:detail" && call.generation === 1), "nothing changes before a refresh");
  await shot("refresh-button");

  // The earlier comparison stays while the new one is read, and so does the focus.
  const held = gate(call => call.op === "diff:refresh");
  const relisted = gate(call => call.op === "diff:manifest");
  hold = call => held.hold(call) ?? relisted.hold(call);
  calls.length = 0;
  await button.focus();
  await page.keyboard.press("Enter");
  const waiting = async () => {
    await status("Refreshing comparison…");
    await listed(frame, first);
    check(await added() === "staged" && await pressed() === "edited.txt", "earlier comparison visible");
    check(await button.getAttribute("aria-disabled") === "true" && await focused() === "refresh", "inactive button keeps the focus");
    await page.keyboard.press("Enter");
  };
  await within(held.waiting, 8000);
  await waiting();
  held.release();
  await within(relisted.waiting, 8000);
  await waiting();
  relisted.release();
  await status("Comparison refreshed");
  hold = undefined;
  // The viewer asks for the file only after the status, and then for the others.
  for (let tries = 0; calls.length < 3 && tries < 400; tries++) await page.waitForTimeout(20);
  const asked = calls.map(call => `${call.op}:${call.generation}`);
  check(asked.slice(0, 3).join() === "diff:refresh:1,diff:manifest:2,diff:detail:2" && asked.slice(3).every(call => call === "diff:detail:2"), `one refresh: ${asked}`);
  check(calls[2].fileId === await frame.locator(".file-button[aria-current=true]").getAttribute("data-file-id"), "the file at the top first");
  const second = ["a new.txt|Added", "edited.txt|Modified", "long.txt|Modified"];
  await listed(frame, second);
  check(await pressed() === "edited.txt" && await added() === "staged later", "same path selected, with its new content");
  check(await focused() === "refresh", "focus stays on the button");

  // An ordinary failure keeps the file, its rows and its next page.
  await selectFile(frame, "long.txt");
  const rows = frame.locator(".diff-row");
  await rows.nth(2047).waitFor();
  conflict("conflicted.txt");
  await refresh("such as unresolved conflicts, so the earlier comparison is still shown.");
  await listed(frame, second);
  check(await pressed() === "long.txt" && await rows.count() === 2048, "rows kept after a failure");
  await shot("refresh-failed");
  await frame.locator(".show-more").click();
  await rows.nth(2048).waitFor();
  check(await page.locator("#status").textContent() === "Session connected", "paging works after a failure");
  await status("Comparison ready");

  // The selected file is not staged any more. Then nothing is, then too much.
  git("reset", "--quiet", "--hard", start);
  write("Cargo.lock", "version = 4\n");
  write("edited.txt", "third\n");
  git("add", "--all");
  await refresh("Comparison refreshed");
  await listed(frame, first);
  check(await pressed() === "Cargo.lock", "the first file, because the current one is gone");
  await selectFile(frame, "Cargo.lock");
  await frame.locator(".load-diff").click();
  await frame.locator(".diff-table").waitFor();
  await refresh("Comparison refreshed");
  await frame.locator(".closed-file").waitFor();
  check(await pressed() === "Cargo.lock" && await rows.count() === 0, "loaded file closed again");
  git("reset", "--quiet", "--hard", start);
  await refresh("Comparison refreshed");
  check(await frame.locator(".empty-list").count() === 1 && await frame.locator(".file-button").count() === 0, "empty comparison");
  check(await frame.locator(".list-button").count() === 0 && await frame.getByRole("searchbox").count() === 0, "an empty list has no filter and cannot be hidden");
  check(await frame.locator(".view-switch").count() === 0, "no view to choose without files");
  const empty = await headerState(frame);
  check(empty.complete && empty.inside && empty.separate && empty.height <= 48 && await frame.locator(".facts").count() === 0, `the header of an empty comparison: ${JSON.stringify(empty)}`);
  for (let number = 0; number <= 2000; number++) write(`many/${number}.txt`, "many\n");
  git("add", "--all");
  await refresh("Comparison refreshed. Changed files not listed");
  check((await frame.locator("#unlisted").textContent()).includes("2,001 changed files"), "too many files");
  git("rm", "--quiet", "--cached", "-r", "many");
  git("rm", "--quiet", "--cached", "edited.txt");
  await refresh("Comparison refreshed");
  await listed(frame, ["edited.txt|Deleted"]);
  check(await frame.locator("#read").count() === 0, "one button");
}

function prepareWorking({ write, personalIgnore }) {
  personalIgnore("*.private\n");
  write(".gitignore", "*.log\n");
  write("debug.log", "ignored by the repository\n");
  write("notes.private", "ignored by the user\n");
  write("soon.hidden", "ignored later\n");
  write(hostile.newFile, `${hostile.line}\n`);
}

// US-034: files on disk reach the viewer at the start and through the button.
async function workingComparison({ page, frame, engine, repository: { write, remove, personalIgnore } }) {
  const calls = [];
  page.on("request", request => {
    if (request.method() === "POST" && new URL(request.url()).pathname === "/api/rpc") calls.push(request.postDataJSON());
  });
  const added = () => frame.locator(".diff-row.addition .line-text").first().textContent();
  const refresh = async text => {
    await frame.locator("#refresh").click();
    await frame.locator("#status").filter({ hasText: text }).waitFor();
  };
  // The complete list, so ignored files are absent.
  const first = [".gitignore|Added", "Cargo.lock|Modified · Lockfile", "edited.txt|Modified", "soon.hidden|Added", `${shownNewFile}|Added`];
  await listed(frame, first);
  await selectFile(frame, "<b>new</b>");
  await unified(frame);
  check(await frame.locator(".file-path").textContent() === shownNewFile, "hostile new file name shown as text");
  check(await added() === "<img src=x onerror=alert(1)>\\u{202e}", "hostile new line shown as text");
  await selectFile(frame, "edited.txt");
  check(await added() === "not staged", "unstaged edit");
  if (visual && engine === "chromium") await capture(page, "working-copy", workingDirectory);

  write("edited.txt", "edited later\n");
  write("Cargo.lock", "version = 5\n");
  write("added later.txt", "added later\n");
  remove("image.bin");
  remove(hostile.newFile);
  personalIgnore("*.private\n*.hidden\n");
  await selectFile(frame, "<b>new</b>");
  await selectFile(frame, "edited.txt");
  await listed(frame, first);
  check(await added() === "not staged" && calls.every(call => call.op === "diff:detail" && call.generation === 1), "nothing changes before a refresh");
  await selectFile(frame, "Cargo.lock");
  await frame.locator(".load-diff").click();
  await frame.locator(".notice h3").filter({ hasText: "Diff unavailable" }).waitFor();
  check((await frame.locator(".detail-content").textContent()).includes("The working file no longer matches this comparison"), "changed closed file reported");

  await refresh("Comparison refreshed");
  const second = [".gitignore|Added", "Cargo.lock|Modified · Lockfile", "added later.txt|Added", "edited.txt|Modified", "image.bin|Deleted"];
  await listed(frame, second);
  await selectFile(frame, "Cargo.lock");
  await frame.locator(".load-diff").click();
  await frame.locator(".diff-table").waitFor();
  check(await added() === "version = 5", "closed file loads after a refresh");
  await selectFile(frame, "edited.txt");
  check(await added() === "edited later", "edit shown after a refresh");

  // Unusable rules would leave the ignore status unknown.
  personalIgnore("*.private\0\n");
  write("edited.txt", "edited last\n");
  await refresh("cannot be read safely, so the earlier comparison is still shown.");
  await listed(frame, second);
  check(await added() === "edited later", "rows kept after a failure");
  personalIgnore("*.private\n*.hidden\n");
  await refresh("Comparison refreshed");
  await listed(frame, second);
  check(await added() === "edited last", "refresh works after a failure");
}

// The old side fills the first page and ends without a newline there, so every
// added line follows it on the second page.
function prepareUnfinished({ git, write }) {
  write("unfinished.txt", Array.from({ length: 2048 }, (_, index) => `old ${index + 1}`).join("\n"));
  git("add", "--all");
  git("commit", "--quiet", "-m", "unfinished");
  write("unfinished.txt", "first\nsecond\n");
  git("add", "--all");
}

async function unfinishedComparison({ page, frame }) {
  await listed(frame, ["unfinished.txt|Modified"]);
  await unified(frame);
  const rows = frame.locator(".diff-row");
  await rows.nth(2047).waitFor();
  check(await rows.count() === 2048 && await frame.locator(".diff-row.deletion").count() === 2048, "a page of deletions");
  check(await rows.last().locator(".line-ending").textContent() === " No newline", "old side ends on the first page");
  await frame.locator(".show-more").click();
  await rows.nth(2049).waitFor();
  check(await rowKinds(rows) === "-".repeat(2048) + "++", "additions after every deletion");
  check(await frame.locator(".gap-row").count() === 0 && await frame.locator(".show-more").count() === 0, "one complete hunk");
  check(await page.locator("#status").textContent() === "Session connected", "pages accepted");
}

// US-036: one line changes far from both ends, another long line does not, and a
// normal line imitates the label.
const imitation = "Shortened: 1 of 2 bytes not shown…";
const longContext = "c".repeat(5000);
function prepareShortened({ git, write }) {
  const content = (word, last) => ["first", longContext, "a".repeat(20000) + word + "b".repeat(14000), "between", last, ""].join("\n");
  write("bundle.js", content("old", "last"));
  git("add", "--all");
  git("commit", "--quiet", "-m", "bundle");
  write("bundle.js", content(hostile.line, imitation));
  git("add", "--all");
}

async function shortenedComparison({ page, frame, engine }) {
  await listed(frame, ["bundle.js|Modified"]);
  await unified(frame);
  const rows = frame.locator(".diff-row");
  check(await rowKinds(rows) === "  -+ -+", "every row shown");
  const texts = await rows.locator(".line-text").allTextContents();
  const label = (missing, total) => `Shortened: ${missing} of ${total} bytes not shown`;
  const labels = [label("4,488", "5,000"), label("33,491", "34,003"), label("33,519", "34,031")];
  check(texts.join("\n") === [
    "first",
    `${labels[0]}${"c".repeat(512)}…`,
    `${labels[1]}…${"a".repeat(32)}old${"b".repeat(477)}…`,
    `${labels[2]}…${"a".repeat(32)}<img src=x onerror=alert(1)>\\u{202e}${"b".repeat(449)}…`,
    "between", "last", imitation,
  ].join("\n"), "parts around the first difference, and complete normal lines");
  const cuts = frame.locator(".line-cut");
  check((await cuts.allTextContents()).join() === labels.join(), "only shortened lines have a label");
  check((await frame.locator(".line-gap").allTextContents()).join("") === "…".repeat(5), "marks where bytes are missing");
  for (const text of labels) check(await frame.getByRole("cell", { name: text }).count() === 1, "label is part of the cell");
  const visible = await cuts.evaluateAll(nodes => nodes.every(node => {
    const box = node.getBoundingClientRect(), table = node.closest(".diff-rows"), shown = table.getBoundingClientRect();
    return table.scrollLeft === 0 && box.width > 0 && box.left >= shown.left && box.right <= Math.min(shown.right, innerWidth);
  }));
  check(visible, "labels visible without scrolling sideways");
  for (const [kind, word] of [["deletion", "old"], ["addition", "<img"]]) {
    const shown = await frame.locator(`.diff-row.${kind} .line-text`).first().evaluate((cell, word) => {
      const text = [...cell.childNodes].find(node => node.nodeType === Node.TEXT_NODE && node.data.includes(word));
      const range = document.createRange();
      range.setStart(text, text.data.indexOf(word));
      range.setEnd(text, text.data.indexOf(word) + word.length);
      const box = range.getBoundingClientRect(), table = cell.closest(".diff-rows"), visible = table.getBoundingClientRect();
      return table.scrollLeft === 0 && box.width > 0 && box.left >= visible.left && box.right <= Math.min(visible.right, innerWidth);
    }, word);
    check(shown, "first difference visible without scrolling sideways");
  }
  if (visual && engine === "chromium") await capture(page, "shortened-lines", shortenedDirectory);
  // US-042: a copy has the ellipses of the shortened lines, and not their labels.
  const cells = rows.locator(".line-text");
  const copied = await dragged(page, frame, cells.first(), cells.last());
  check(copied === labels.reduce((text, label) => text.replace(label, ""), texts.join("\n")), "copied shortened lines");
}

// US-038: the side by side view. All code is invented.
const spaced = word => `const words = "${"tea and more ".repeat(30)}${word}";`;
const unbroken = word => `const key = "${"k".repeat(400)}${word}";`;
// Only in the old or the new version, or in both with another text.
const sideFile = [
  "export function receipt(order) {",
  "",
  ["  const total = sum(order.items);", "  const total = withTax(sum(order.items), order.country);"],
  [null, "  audit(order.id);"],
  ["  return total;", "  return format(total);"],
  "}",
  "// a rewritten block",
  ['  throw new Error("nothing left");', "  queue.push(basket, shelf);"],
  ["  // gone for good", "  await flush(queue);"],
  "// a short addition",
  [null, "start();"],
  [null, "serve();"],
  [null, "stop();"],
  "// a short removal",
  ["unused();", null],
  "// a long removal",
  ["drop(1);", null],
  ["drop(2);", null],
  ["drop(3);", null],
  ["drop(4);", null],
  "// a long addition",
  [null, "export function withTax(amount, country) {"],
  [null, "  const rate = rates[country] ?? 0;"],
  [null, "  return amount * (1 + rate);"],
  [null, "}"],
  "// long lines",
  [spaced("before"), spaced("after")],
  [unbroken("before"), unbroken("after")],
  ["let basket = 1;" + " ".repeat(200), "let basket = 1;"],
  "// hostile",
  ["show('<b>old</b> \u202e');", `show('${hostile.line} \u0007');`],
  "// end",
];
const versionOf = side => sideFile.map(entry => typeof entry === "string" ? entry : entry[side]).filter(line => line !== null);
const escaped = text => text.replaceAll("\u202e", "\\u{202e}").replaceAll("\u0007", "\\u{7}");
const smallFile = ["alpha();", "beta();", "gamma();", "delta();", "epsilon();"];
// Other text than the deleted file, so that Git sees no rename.
const newFile = ["one();", "two();", "three();", "four();", "five();"];

function prepareSides({ git, write, remove }) {
  const paged = word => Array.from({ length: 2400 }, (_, index) => `${pagedLine(index + 1, word)}${index % 40 === 0 ? ` // ${"long ".repeat(60)}` : ""}\n`).join("");
  // 2,040 removed lines and a context line, so that the block of 12 added lines
  // begins with 6 rows at the end of the first page.
  const removed = Array.from({ length: 2040 }, (_, index) => `old ${index}\n`).join("");
  const added = Array.from({ length: 12 }, (_, index) => `added ${index}\n`).join("");
  write("receipt.js", versionOf(0).join("\n") + "\n");
  write("removed.js", smallFile.join("\n") + "\n");
  write("paged.txt", paged("old"));
  write("grown.txt", `head\n${removed}sep\ntail\n`);
  git("add", "--all");
  git("commit", "--quiet", "-m", "sides");
  write("receipt.js", versionOf(1).join("\n") + "\n");
  write("added.js", newFile.join("\n") + "\n");
  remove("removed.js");
  write("paged.txt", paged("new"));
  write("grown.txt", `head\nsep\n${added}tail\n`);
  git("add", "--all");
}

// What each visual row shows: two sides or one full line. The numbers are checked
// apart.
function visualRows(frame) {
  return frame.locator(".split-row").evaluateAll(nodes => nodes.map(node => {
    const cells = [...node.querySelectorAll("[data-alone] .line-text")];
    if (node.classList.contains("full")) return [cells[0].textContent];
    return cells.map(cell => cell.classList.contains("empty") ? null : cell.textContent);
  }));
}

// The numbers and texts of one side, from top to bottom.
function sideLines(rows, side) {
  return rows.evaluateAll((nodes, side) => nodes.flatMap(node => {
    const number = node.querySelector(`.${side}-number:not(.empty)`);
    if (!number?.textContent) return [];
    // The text follows the number and the change mark.
    return [`${number.textContent} ${number.nextElementSibling.matches(".line-mark") ? number.nextElementSibling.nextElementSibling.textContent : node.querySelector("[data-alone] .line-text").textContent}`];
  }), side);
}

// Every cell is as high as its row, and nothing is wider than its place.
function fits(frame) {
  return frame.locator(".file-detail").evaluate(detail => {
    const wide = [detail, ...detail.querySelectorAll("[data-alone] .diff-rows, [data-alone] .line-text:not(.empty)")].filter(node => node.scrollWidth > node.clientWidth);
    const uneven = [...detail.querySelectorAll("[data-alone] .split-row")].filter(row => {
      const { top, height } = row.getBoundingClientRect();
      return [...row.children].some(cell => { const box = cell.getBoundingClientRect(); return Math.abs(box.top - top) > 0.5 || Math.abs(box.height - height) > 0.5; });
    });
    const halves = [...detail.querySelectorAll("[data-alone] .split-row:not(.full)")].filter(row => Math.abs(row.children[3].getBoundingClientRect().left - row.getBoundingClientRect().left - row.clientWidth / 2) > 1);
    return wide.length === 0 && uneven.length === 0 && halves.length === 0 && document.documentElement.scrollWidth <= innerWidth;
  });
}

// Drags from the start of one line to the end of another, and reads what is selected.
async function dragged(page, frame, from, to) {
  // Away from the edges, where a drag scrolls.
  await from.evaluate(node => { node.scrollIntoView({ block: "start" }); node.closest(".file-detail").scrollTop -= 80; });
  const first = await from.boundingBox();
  const last = await to.boundingBox();
  await page.mouse.move(first.x + 2.5, first.y + 8);
  await page.mouse.down();
  await page.mouse.move(first.x + 40, first.y + 8, { steps: 4 });
  await page.mouse.move(last.x + last.width - 4, last.y + last.height - 4, { steps: 12 });
  await page.mouse.up();
  return frame.locator("body").evaluate(() => getSelection().toString());
}

async function sideBySideComparison({ page, frame, engine }) {
  const calls = [];
  page.on("request", request => { if (request.method() === "POST") calls.push(request.url()); });
  const capturing = visual && engine === "chromium";
  const shot = name => capturing ? capture(page, name, sidesDirectory) : undefined;
  await listed(frame, ["added.js|Added", "grown.txt|Modified", "paged.txt|Modified", "receipt.js|Modified", "removed.js|Deleted"]);
  const rows = frame.locator(".split-row");
  const sideButton = frame.getByRole("button", { name: "Side by side", exact: true });
  const unifiedButton = frame.getByRole("button", { name: "Unified", exact: true });
  const pressed = async () => `${await sideButton.getAttribute("aria-pressed")} ${await unifiedButton.getAttribute("aria-pressed")}`;
  const focusedText = () => frame.locator("body").evaluate(() => document.activeElement?.textContent);

  await selectFile(frame, "receipt.js");
  check(await pressed() === "true false" && await frame.locator(".diff-row").count() === 0, "side by side first at this width");
  const shownSpaces = "let basket = 1;" + " ".repeat(200);
  const hostileOld = escaped("show('<b>old</b> \u202e');");
  const hostileNew = escaped(`show('${hostile.line} \u0007');`);
  const same = text => [text, text];
  check(JSON.stringify(await visualRows(frame)) === JSON.stringify([
    same("export function receipt(order) {"), same(""),
    ["  const total = sum(order.items);", "  const total = withTax(sum(order.items), order.country);"],
    [null, "  audit(order.id);"],
    ["  return total;", "  return format(total);"],
    same("}"), same("// a rewritten block"),
    ['  throw new Error("nothing left");', "  queue.push(basket, shelf);"],
    ["  // gone for good", "  await flush(queue);"],
    same("// a short addition"),
    [null, "start();"], [null, "serve();"], [null, "stop();"],
    same("// a short removal"),
    ["unused();", null],
    same("// a long removal"),
    ["drop(1);", null], ["drop(2);", null], ["drop(3);", null], ["drop(4);", null],
    same("// a long addition"),
    [null, "export function withTax(amount, country) {"], [null, "  const rate = rates[country] ?? 0;"], [null, "  return amount * (1 + rate);"], [null, "}"],
    same("// long lines"),
    [spaced("before"), spaced("after")], [unbroken("before"), unbroken("after")], [shownSpaces, "let basket = 1;"],
    same("// hostile"),
    [hostileOld, hostileNew],
    same("// end"),
  ]), "the layout of every kind of block");
  const numbered = lines => lines.map((line, index) => `${index + 1} ${escaped(line)}`).join("\n");
  const everyRow = frame.locator(".split-row");
  for (const [side, index] of [["old", 0], ["new", 1]]) {
    check((await sideLines(everyRow, side)).join("\n") === numbered(versionOf(index)), `every ${side} line once, with its number`);
  }
  check(await frame.locator(".line-text *:not(span.mark):not(span.hidden-char):not(span.tab):not(.line-ending):not(br)").count() === 0, "only mark elements in lines");
  check((await frame.locator(".line-text .mark").allTextContents()).includes(" ".repeat(200)), "white space at the end marked");
  const spaceMark = frame.locator(".mark").filter({ hasText: /^ {200}$/ });
  check(await spaceMark.evaluate(node => node.getClientRects().length > 1 && node.getBoundingClientRect().width > 100), "the mark of the spaces is visible on several lines");
  check(await frame.getByRole("columnheader").allTextContents().then(names => names.join()) === "Old line number,Old change,Old code,New line number,New change,New code", "columns have names");
  check(await frame.getByRole("cell", { name: "added", exact: true }).count() === await frame.locator(".line-mark.addition").count() &&
    await frame.getByRole("cell", { name: "removed", exact: true }).count() === await frame.locator(".line-mark.deletion").count() &&
    await frame.locator(".line-mark.addition").count() === 16, "changed lines are announced");
  check(await contrast(frame.locator(".split .mark")) >= 4.5, "contrast of text on a mark");
  check(await fits(frame), "rows of one height, halves, and no sideways scrolling at 1280");
  await shot("side-by-side");
  if (capturing) {
    await frame.locator(".line-text", { hasText: "export function withTax" }).evaluate(node => node.scrollIntoView({ block: "center" }));
    await shot("side-by-side-added-function");
    await frame.locator(".line-text", { hasText: "const words" }).first().evaluate(node => node.scrollIntoView({ block: "center" }));
    await shot("side-by-side-long-lines");
  }
  await page.setViewportSize({ width: 1100, height: 720 });
  check(await pressed() === "true false" && await fits(frame), "no sideways scrolling at 1100");
  if (capturing) {
    await frame.locator(".file-detail").evaluate(node => node.scrollTo(0, 0));
    await shot("side-by-side-1100");
  }
  await page.setViewportSize({ width: 1280, height: 720 });

  // One side only, with the copied lines of that side in order.
  const cell = (side, text) => frame.locator(`code.line-text[data-side=${side}]`).filter({ hasText: text }).first();
  const range = (version, from, to) => version.slice(version.indexOf(from), version.indexOf(to) + 1).join("\n");
  const selected = await dragged(page, frame, cell("old", "export function receipt"), cell("old", "// a rewritten block"));
  check(selected === range(versionOf(0), "export function receipt(order) {", "// a rewritten block"), "the old side alone, with its empty line");
  await shot("selected-old-side");
  const other = await dragged(page, frame, cell("new", "export function receipt"), cell("new", "// a rewritten block"));
  check(other === range(versionOf(1), "export function receipt(order) {", "// a rewritten block"), "the new side alone");
  // Across lines that only one side has.
  const full = await dragged(page, frame, cell("new", "// a long addition"), cell("new", "// long lines"));
  check(full === range(versionOf(1), "// a long addition", "// long lines"), "added lines of the new side");
  const removed = await dragged(page, frame, cell("old", "drop(1);"), cell("old", "// a long addition"));
  check(removed === range(versionOf(0), "drop(1);", "// a long addition"), "removed lines of the old side");
  await frame.locator("body").evaluate(() => getSelection().removeAllRanges());

  // Added and deleted files have no other side, so they use the full width.
  for (const [file, kind, lines] of [["added.js", "addition", newFile], ["removed.js", "deletion", smallFile]]) {
    await selectFile(frame, file);
    check(await pressed() === "true false", "the choice applies to every file");
    check(JSON.stringify(await visualRows(frame)) === JSON.stringify(lines.map(line => [line])), "every line in the full width");
    check(await frame.locator(`.split-row.full .line-mark.${kind}`).count() === lines.length, "lines of one side");
    check(await fits(frame), "full lines fit");
    if (file === "added.js") await shot("added-file");
  }

  // A block of one kind across two pages stays on its side.
  await selectFile(frame, "grown.txt");
  const before = await visualRows(frame);
  check(before.slice(-6).every((row, index) => row.length === 2 && row[0] === null && row[1] === `added ${index}`), "an incomplete block on its side");
  const firstAdded = frame.locator(".split-row").filter({ hasText: "added 0" }).first();
  await frame.locator(".show-more").scrollIntoViewIfNeeded();
  const lineBefore = await frame.locator(".split-row").filter({ hasText: "sep" }).evaluate(node => node.getBoundingClientRect().top);
  const firstTop = await firstAdded.evaluate(node => node.getBoundingClientRect().top);
  await frame.locator(".show-more").click();
  await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
  await frame.locator(".split-row").filter({ hasText: "added 11" }).waitFor();
  const afterwards = await visualRows(frame);
  check(await frame.locator(".split-row.full").count() === 0 && JSON.stringify([0, 1].map(side => afterwards.filter(row => row[side] === null).length)) === "[12,2040]", "added and removed lines on their sides once complete");
  check(await frame.locator(".split-row").filter({ hasText: "sep" }).evaluate(node => node.getBoundingClientRect().top) === lineBefore, "nothing above the block moves");
  check(await firstAdded.evaluate(node => node.getBoundingClientRect().top) === firstTop, "the first line stays");

  // A block with both kinds across two pages.
  await selectFile(frame, "paged.txt");
  const last = rows.filter({ hasText: pagedLine(1537, "old") });
  check(JSON.stringify((await visualRows(frame)).at(-1)) === JSON.stringify([pagedLine(1537, "old"), null]), "a deletion ends the first page");
  check(await last.locator(".mark").count() === 0, "no marks while the block can continue");
  await last.evaluate(node => node.scrollIntoView({ block: "center" }));
  const top = await last.evaluate(node => node.getBoundingClientRect().top);
  await frame.locator(".show-more").click();
  await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
  await rows.filter({ hasText: pagedLine(1537, "new") }).waitFor();
  check((await last.locator(".mark").allTextContents()).join() === "old,new", "paired and marked once complete");
  check(await last.evaluate(node => node.getBoundingClientRect().top) === top, "the first row of the block stays");
  await shot("across-pages");

  // The choice of view, with the keyboard: the focus stays, the first visible
  // line stays visible, the page header does not move, and nothing is sent.
  const scroller = frame.locator(".file-detail");
  // The first line below the bar, by its numbers.
  const firstLine = () => scroller.evaluate(node => {
    const edge = node.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom;
    const line = [...node.querySelectorAll("[data-alone] .diff-row, [data-alone] .split-row")].find(row => row.getBoundingClientRect().bottom > edge + 1);
    return ["old", "new"].map(side => line.querySelector(`.${side}-number`)?.textContent ?? "");
  });
  const visible = ([old, next]) => scroller.evaluate((node, [old, next]) => {
    const box = node.getBoundingClientRect();
    const edge = node.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom;
    return [...node.querySelectorAll("[data-alone] .diff-row, [data-alone] .split-row")].some(row => {
      const found = [["old", old], ["new", next]].some(([side, number]) => number && row.querySelector(`.${side}-number`)?.textContent === number);
      const { top, bottom } = row.getBoundingClientRect();
      return found && top >= edge - 1 && bottom <= box.bottom + 1;
    });
  }, [old, next]);
  const toolbar = () => frame.locator(".viewer-toolbar").evaluate(node => node.getBoundingClientRect().top);
  const header = await toolbar();
  const sent = calls.length;
  // Context lines, both lines of a pair, and lines far down a long file.
  for (const [number, key] of [[2, "Enter"], [44, "Space"], [1001, "Enter"], [1537, "Enter"], [2300, "Space"]]) {
    for (const [button, state, selector] of [[unifiedButton, "false true", ".diff-row"], [sideButton, "true false", ".split-row"]]) {
      const shown = state === "false true" ? ".split-row" : ".diff-row";
      await scroller.evaluate((node, [shown, number]) => {
        const row = [...node.querySelectorAll(shown)].find(row => row.querySelector(".new-number")?.textContent === String(number) || row.querySelector(".old-number")?.textContent === String(number));
        node.scrollTop += row.getBoundingClientRect().top - node.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom + 4;
      }, [shown, number]);
      const line = await firstLine();
      await button.evaluate(node => node.focus({ preventScroll: true }));
      await page.keyboard.press(key);
      check(await pressed() === state && await frame.locator(selector).count() > 0, "view changed with the keyboard");
      check(await focusedText() === await button.textContent(), "focus stays on the button");
      check(await visible(line), "the first visible line stays visible");
      check(await toolbar() === header, "the page header does not move");
    }
  }
  check(await page.evaluate(() => scrollY) === 0 && await frame.locator("body").evaluate(() => document.scrollingElement.scrollTop) === 0, "only the file detail scrolls");
  // With the pointer, with the first line partly below the bar.
  await scroller.evaluate(node => { node.scrollTop = node.querySelector("[data-alone] .split-row").offsetHeight * 40 + 8; });
  const near = await firstLine();
  const scrolled = await scroller.evaluate(node => node.scrollTop);
  await unifiedButton.evaluate(node => node.focus());
  check(await scroller.evaluate(node => node.scrollTop) === scrolled, "focus in the bar does not scroll the file");
  await unifiedButton.click();
  check(await pressed() === "false true" && await visible(near) && await focusedText() === "Unified", "view changed with the pointer");
  await shot("unified");
  await sideButton.click();
  check(await pressed() === "true false" && await visible(near) && await focusedText() === "Side by side", "view changed back with the pointer");
  check(calls.length === sent, "changing the view sends no request");

  // The choice survives a refresh.
  await unifiedButton.click();
  await frame.locator("#refresh").click();
  await frame.locator("#status").filter({ hasText: "Comparison refreshed" }).waitFor();
  await frame.locator(".diff-row").first().waitFor();
  check(await pressed() === "false true", "the choice survives a refresh");
  await selectFile(frame, "receipt.js");
  await shot("unified-edits");
}

// US-039: the functions that changed. All code is invented.
const shopBefore = `import { format } from "./format.js";

function sum(items) {
  let all = 0;
  for (const item of items) all += item.price;
  return all;
}

export function receipt(order) {
  const total = sum(order.items);
  audit(order);
  return format(total);
}

// Ten and more.
export function oldDiscount(order) {
  if (order.items.length > 10) return 0.1;
  return 0;
}

export function print(order) {
  console.log(receipt(order));
}

class Basket {
  static get size() {
    return 1;
  }

  add(item) {
    this.check();
    this.check(item);
    this.check(item.name);
    this.check(item.price);
    this.check(item.count);
    this.items.push(item);
  }
}
`;
const shopAfter = `import { format } from "./format.js";
import { rates } from "./rates.js";

function sum(items) {
  let all = 0;
  for (const item of items) all += item.price;
  return all;
}

export function receipt(order) {
  const total = withTax(sum(order.items), order.country);
  return format("Total", total);
}

// By country.
export function withTax(amount, country) {
  const rate = rates[country] ?? 0;
  const tax = amount * rate;
  return amount + tax;
}

export function print(order) {
  console.log(receipt(order));
}

function clear() {
  basket = undefined;
  total = 0;
}

class Basket {
  static get size() {
    return 2;
  }

  add(item) {
    this.check();
    this.check(item);
    this.check(item.name);
    this.check(item.price);
    this.check(item.count);
    this.items.unshift(item);
  }
}
`;
const joined = "count\u200dall";
const hostileCode = value => `impl Show<{ name("${hostile.line}") }> for Shelf {
    fn ${value === 1 ? "one" : "two"}() { ${value} }

    fn __proto__() {
        keep();
        call(${value});
    }
}
`;

function prepareOutline({ git, write }) {
  const far = value => `${Array.from({ length: 1400 }, (_, index) => `row(${index}, ${value});\n`).join("")}function ${joined}() {\n  keep();\n  return ${value};\n}\n`;
  const versions = [
    { "shop.js": shopBefore, "far.js": far(1), "hostile.rs": hostileCode(1), "notes.txt": "function a() {}\n", "unclear.js": "function a() {\n  one();\n}\n(\n" },
    { "shop.js": shopAfter, "far.js": far(2), "hostile.rs": hostileCode(2), "notes.txt": "function b() {}\n", "unclear.js": "function a() {\n  one();\n  two();\n}\n(\n" },
  ];
  versions.forEach((files, index) => {
    for (const [name, text] of Object.entries(files)) write(name, text);
    git("add", "--all");
    if (index === 0) git("commit", "--quiet", "-m", "functions");
  });
}

async function outlineComparison({ page, frame, engine }) {
  const capturing = visual && engine === "chromium";
  const shot = name => capturing ? capture(page, name, outlineDirectory) : undefined;
  await listed(frame, ["far.js|Modified", "hostile.rs|Modified", "notes.txt|Modified", "shop.js|Modified", "unclear.js|Modified"]);
  const entries = () => frame.locator(".function-entry").evaluateAll(nodes => nodes.map(node => `${node.localName}: ${node.textContent}`));
  const same = (actual, expected, name) => check(JSON.stringify(actual) === JSON.stringify(expected), `${name}: ${JSON.stringify(actual)}`);
  const unifiedButton = frame.getByRole("button", { name: "Unified", exact: true });
  const sideButton = frame.getByRole("button", { name: "Side by side", exact: true });

  await selectFile(frame, "shop.js");
  same(await entries(), [
    "button: Modified receipt() 2 lines added, 3 removed line 10",
    "button: Removed oldDiscount() 4 lines removed was line 15",
    "button: Added withTax() 5 lines added line 15",
    "button: Added clear() 4 lines added line 26",
    "button: Modified size() Basket static get 1 line added, 1 removed line 32",
    "button: Modified add() Basket 1 line added, 1 removed line 36",
    "div: Other Outside these functions 2 lines added",
  ], "the list");
  check(await frame.locator(".function-list").evaluate(node => Boolean(node.nextElementSibling.querySelector(":scope > .diff-table"))), "the list is above the diff");
  const rows = await visualRows(frame);
  same(rows.filter(row => row[0] === "// Ten and more."), [["// Ten and more.", "// By country."]], "a block with both kinds");
  same(rows.filter(row => row[1] === "function clear() {"), [[null, "function clear() {"]], "added code, which is on the new side");
  // US-053: the words of the list are nowhere in the code.
  const noLabel = async () => check(!/Added|Removed|Modified/.test((await frame.locator(".diff-rows").allTextContents()).join()) && await frame.locator(".diff-rows .function-label").count() === 0, "no label in the code");
  await noLabel();
  check(await fits(frame), "the view fits");
  for (const change of ["added", "removed", "changed"]) check(await contrast(frame.locator(`.function-label.${change}`)) >= 4.5, "contrast of a label");
  await shot("side-by-side");

  // With the pointer and with the keyboard, in both views.
  const jumped = async (index, text) => {
    const found = await frame.locator("body").evaluate(() => {
      const node = document.activeElement, end = node.closest(".file-detail");
      if (!node.matches(".diff-row, .split-row")) return { text: node.className };
      const box = end.getBoundingClientRect();
      const edge = end.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom;
      const { top, bottom } = node.getBoundingClientRect();
      return { text: node.textContent, visible: top >= edge - 1 && bottom <= box.bottom + 1,
        first: Math.abs(top - edge) <= 1 || end.scrollTop + end.clientHeight >= end.scrollHeight - 1 };
    });
    check(found.text.includes(text) && found.visible && found.first, `the first line of function ${index} has the focus and is at the top: ${JSON.stringify(found)}`);
    check(await frame.locator("body").evaluate(() => document.scrollingElement.scrollTop) === 0, "only the file detail scrolls");
  };
  const code = split => frame.locator(split ? ".split-row" : ".diff-row").evaluateAll(nodes => nodes.map(node => node.textContent));
  for (const split of [true, false]) {
    await (split ? sideButton : unifiedButton).click();
    await noLabel();
    for (const [index, key, text] of [[1, undefined, "// Ten and more."], [5, "Enter", "add(item) {"], [0, "Space", "export function receipt(order) {"], [4, undefined, "static get size() {"], [2, undefined, "// By country."], [3, "Enter", "function clear() {"]]) {
      const button = frame.locator("button.function-entry").nth(index);
      if (key) await button.press(key);
      else await button.click();
      await jumped(index, text);
      if (index === 1) await shot(split ? "side-by-side-jump" : "unified-jump");
    }
    check(await code(split).then(rows => rows.length) > 0, "rows");
  }
  await frame.locator(".file-detail").evaluate(node => node.scrollTo(0, 0));
  await shot("unified");

  // Copied code has the lines and nothing else.
  const line = (selector, text) => frame.locator(`${selector} code.line-text`).filter({ hasText: text }).first();
  const unifiedText = await dragged(page, frame, line(".diff-row", "console.log("), line(".diff-row", "total = 0;"));
  check(unifiedText.includes("console.log(") && unifiedText.includes("function clear() {") && unifiedText.includes("total = 0;") && !unifiedText.includes("Added"), "copied unified lines");
  await sideButton.click();
  const next = text => frame.locator("code.line-text[data-side=new]").filter({ hasText: text }).first();
  const wanted = shopAfter.split("\n");
  const range = (from, to) => wanted.slice(wanted.findIndex(line => line.includes(from)), wanted.findIndex(line => line.includes(to)) + 1).join("\n");
  check(await dragged(page, frame, next("return format("), next("const rate = ")) === range("return format(", "const rate = "), "copied lines across two functions");
  check(await dragged(page, frame, next("console.log("), next("total = 0;")) === range("console.log(", "total = 0;"), "copied lines across added code");
  await frame.locator("body").evaluate(() => { getSelection().removeAllRanges(); });
  await page.setViewportSize({ width: 600, height: 720 });
  await frame.locator(".file-detail").evaluate(node => node.scrollTo(0, 0));
  check(await frame.locator("body").evaluate(() => document.documentElement.scrollWidth <= innerWidth), "the list fits in a narrow window");
  await shot("narrow");
  await page.setViewportSize({ width: 1280, height: 720 });

  // A function on a later page.
  await selectFile(frame, "far.js");
  const shown = "count\\u{200d}all()";
  same(await entries(), [`div: Modified ${shown} 1 line added, 1 removed, further down, not loaded yet line 1,401`, "div: Other Outside these functions 1,400 lines added, 1,400 removed"], "a function that is not loaded");
  await shot("not-loaded");
  await frame.locator(".show-more").click();
  await frame.locator("button.function-entry").waitFor();
  same((await entries())[0], `button: Modified ${shown} 1 line added, 1 removed line 1,401`, "a function that is loaded");
  await frame.locator("button.function-entry").press("Enter");
  await jumped(0, "function count");
  await shot("later-page");

  // Names and containers are text.
  await selectFile(frame, "hostile.rs");
  const container = `impl Show<{ name("${escaped(hostile.line)}") }> for Shelf`;
  const names = await frame.locator(".function-entry .function-name").allTextContents();
  same(names, [`one() ${container}`, `two() ${container}`, `__proto__() ${container}`], "hostile names");
  check(await frame.locator(".function-list img, .diff-rows img").count() === 0, "no markup from a name");
  await shot("hostile");

  // Another language, and a file that is not clear.
  for (const name of ["notes.txt", "unclear.js"]) {
    await selectFile(frame, name);
    check(await frame.locator(".function-list, .gap-name").count() === 0 && await frame.locator(".split-row").count() > 0, "a diff without an outline");
    check(await frame.locator(".detail-content").evaluate(node => Boolean(node.firstElementChild.querySelector(":scope > .diff-table"))), "nothing above the diff");
    await shot(`without-outline-${name.split(".")[0]}`);
  }
}

// US-048 and US-055: the row of hidden lines names the function of the change
// below it. All code is invented.
const longContainer = `Shelf${"OfManyThings".repeat(12)}`, longMethod = `arrange${"EveryThing".repeat(14)}`;
const fillers = (name, count) => Array.from({ length: count }, (_, index) => `const ${name}_${index + 1} = ${index + 1};`);
const namedVersion = value => [
  ...fillers("top", 60),
  `class ${longContainer} {`, `  ${longMethod}(input) {`,
  ...Array.from({ length: 120 }, (_, index) => `    step(${index}${index === 40 || index === 100 ? `, ${value}` : ""});`),
  "  }", "}",
  ...fillers("middle", 40),
  "function near(input) {", `  return input + ${value};`, "}",
  ...fillers("low", 40),
  "function tail(input) {",
  ...Array.from({ length: 12 }, (_, index) => `  use(${index}${index === 6 ? `, ${value}` : ""});`),
  "}",
  ...fillers("end", 30),
].join("\n") + "\n";

function prepareNamed({ git, write }) {
  write("named.js", namedVersion(1));
  write("other.txt", "old\n");
  git("add", "--all");
  git("commit", "--quiet", "-m", "named");
  write("named.js", namedVersion(2));
  write("other.txt", "new\n");
  git("add", "--all");
}

async function namedRows({ page, frame, engine }) {
  const capturing = visual && engine === "chromium";
  const shot = name => capturing ? capture(page, name, namedDirectory) : undefined;
  const same = (actual, expected, name) => check(JSON.stringify(actual) === JSON.stringify(expected), `${name}: ${JSON.stringify(actual)}`);
  const button = name => frame.getByRole("button", { name, exact: true });
  const above = line => frame.getByRole("button", { name: `Show 20 more unchanged lines above line ${line}, ` });
  const long = `${longMethod}() ${longContainer}`;
  const wanted = namedVersion(2).split("\n");
  const numberOf = text => wanted.indexOf(text) + 1;
  // The names in the rows of hidden lines, from top to bottom.
  const named = () => frame.locator(".gap-row").evaluateAll(nodes => nodes.map(node => node.querySelector(".gap-name")?.textContent ?? ""));
  const gray = () => frame.locator(".gap-name").evaluateAll(nodes => Math.min(...nodes.map(node => {
    const luminance = color => color.match(/[\d.]+/g).slice(0, 3).map(value => value / 255)
      .map(value => value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4)
      .reduce((sum, value, index) => sum + value * [0.2126, 0.7152, 0.0722][index], 0);
    const colors = [node, node.querySelector(".function-container") ?? node].map(element => getComputedStyle(element).color);
    const back = luminance(getComputedStyle(node.closest(".gap-row")).backgroundColor);
    return Math.min(...colors.map(color => { const [low, high] = [luminance(color), back].sort((a, b) => a - b); return (high + 0.05) / (low + 0.05); }));
  })));
  const whole = [long, long, "near()", "tail()", ""];
  await listed(frame, ["named.js|Modified", "other.txt|Modified"]);
  await selectFile(frame, "named.js");

  for (const split of [true, false]) {
    const view = split ? "side-by-side" : "unified";
    await button(split ? "Side by side" : "Unified").click();
    for (const width of [1280, 600]) {
      await page.setViewportSize({ width, height: 720 });
      same(await named(), whole, `the rows of ${view} at ${width}`);
      check(await frame.locator("button.function-entry").count() === 3, "every function is a button");
      check(await gray() >= 4.5, "contrast of the gray name");
      // One line each. A long name gives way, and can be read as a title.
      const parts = await frame.locator(".gap-row").evaluateAll(nodes => nodes.map(node => {
        const right = node.getBoundingClientRect().right;
        const name = node.querySelector(".gap-name");
        const inside = [...node.querySelectorAll("button, .gap-name")].every(part => { const box = part.getBoundingClientRect(); return box.width > 0 && box.right <= right; });
        return [node.getBoundingClientRect().height, inside && node.scrollWidth <= node.clientWidth, name ? name.title === name.textContent : true, name ? name.scrollWidth > name.clientWidth : false];
      }));
      same(parts, [true, true, false, false, false].map(cut => [28, true, true, cut]), `the rows at ${width}`);
      check(await frame.locator("body").evaluate(() => document.documentElement.scrollWidth <= innerWidth), "the page does not scroll sideways");
      if (split) check(await fits(frame), "side by side does not scroll sideways");
      else check(await frame.locator(".diff-rows").evaluate(node => node.scrollWidth <= node.clientWidth), "the names make no sideways scrolling");
      await frame.locator(".file-detail").evaluate(node => node.scrollTo(0, 0));
      await shot(`${view}-${width}`);

      // The jump leads to the row, and Tab from there to its buttons.
      for (const [index, key] of [[0, undefined], [2, "Enter"]]) {
        const entry = frame.locator("button.function-entry").nth(index);
        if (key) await entry.press(key);
        else await entry.click();
        check(await frame.locator(`.gap-row[data-function="${index}"]`).first().evaluate(node => {
          const scroller = node.closest(".file-detail");
          const edge = scroller.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom;
          const { top, bottom } = node.getBoundingClientRect();
          // The last rows of a file cannot reach the top.
          const atTop = Math.abs(top - edge) <= 1 || scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 1;
          return document.activeElement === node && top >= edge - 1 && bottom <= scroller.getBoundingClientRect().bottom + 1 && atTop;
        }), `the jump to the row of function ${index}`);
        await shot(`${view}-${width}-jump-${index}`);
        await page.keyboard.press(engine === "webkit" ? "Alt+Tab" : "Tab");
        check(await frame.locator(`.gap-row[data-function="${index}"]`).first().evaluate(node => document.activeElement.matches(".gap-button") && node.contains(document.activeElement)),
          "Tab goes to a button of the row");
      }
    }
    await page.setViewportSize({ width: 1280, height: 720 });
  }

  // Lines shown below the row move the name, and the reading place stays.
  for (const split of [true, false]) {
    await selectFile(frame, "named.js");
    await button(split ? "Side by side" : "Unified").click();
    const first = numberOf("    step(37);");
    const top = () => frame.locator(".diff-row, .split-row").filter({ hasText: "step(37);" }).evaluate(node => node.getBoundingClientRect().top);
    await scrollTo(frame, "[data-gap='1']", null, 0);
    const before = await frame.locator(".gap-row").first().evaluate(node => node.getBoundingClientRect().top);
    await above(first).press("Enter");
    await frame.locator("#status").filter({ hasText: "Showing 20 unchanged lines" }).waitFor();
    same((await named()).slice(0, 2), [long, long], "the next line is still inside");
    check(Math.abs(await frame.locator(".gap-row").first().evaluate(node => node.getBoundingClientRect().top) - before) <= 1, "the row stays");
    await scrollTo(frame, ".diff-row, .split-row", first, 60);
    const read = await top();
    await above(first - 20).evaluate(node => node.click());
    await frame.locator("#status").filter({ hasText: `Showing 20 unchanged lines, ${first - 40}` }).waitFor();
    same((await named()).slice(0, 2), [long, long], "the change is below, though the next line is outside");
    check(Math.abs(await top() - read) <= 1, `the line that is read stays: ${await top()} and ${read}`);
    // The list then leads to the line itself, also when the gap is closed.
    const leads = async () => {
      await frame.locator("button.function-entry").first().click();
      return frame.locator("body").evaluate((_, name) => document.activeElement.matches(".diff-row, .split-row") && document.activeElement.textContent.includes(`${name}(input) {`), longMethod);
    };
    check(await leads(), "the jump to the first line of the function");
    await above(first - 40).click();
    await frame.locator("#status").filter({ hasText: `Showing 20 unchanged lines, ${first - 60}` }).waitFor();
    await above(first - 60).click();
    await frame.locator("#status").filter({ hasText: `Showing 20 unchanged lines, ${first - 80}` }).waitFor();
    await button(`Show all ${first - 81} unchanged lines, 1 to ${first - 81}`).click();
    await frame.locator("#status").filter({ hasText: `Showing ${first - 81} unchanged lines` }).waitFor();
    same(await named(), whole.slice(1), "a closed gap has no row");
    check(await leads(), "the jump without a row of hidden lines");
    await shot(`${split ? "side-by-side" : "unified"}-closed`);

    // Copied code has nothing of the row.
    const cell = text => frame.locator(`code.line-text${split ? "[data-side=new]" : ""}`).filter({ hasText: text }).first();
    const copied = await dragged(page, frame, cell("step(43);"), cell("step(98);"));
    check(copied.includes("step(43);") && copied.includes("step(98);") && !/unchanged|Show|Modified|arrange/.test(copied), `copied code without the row: ${JSON.stringify(copied)}`);
    await frame.locator("body").evaluate(() => getSelection().removeAllRanges());
    await selectFile(frame, "other.txt");
    // Only a refresh hides them again.
    await refreshed(frame);
  }
}

// US-055: a change in a function inside a long one. All code is invented.
const statements = (name, count, indent) => Array.from({ length: count }, (_, index) => `${indent}const ${name}_${index + 1} = map.${name}(${index + 1});`);
const placeVersion = (round, own = 1) => [
  "export function createPlace(map) {",
  "  const scale = map.scale(1);",
  ...statements("setup", 60, "  "),
  "  return {",
  "    open() {",
  ...statements("open", 10, "      "),
  "    },",
  "    move: (dx, dy) => {",
  ...statements("before", 14, "      "),
  "      const snap = value => {",
  "        const step = map.step;",
  `        return Math.${round}(value / step) * step;`,
  "      };",
  ...statements("after", 14, "      "),
  "      return snap(dx) + snap(dy);",
  "    },",
  "    close() {",
  ...statements("close", 10, "      "),
  "    },",
  "  };",
  `  map.done(${own});`,
  "}",
].join("\n") + "\n";

function prepareInner({ git, write }) {
  write("place.js", placeVersion("round"));
  write("both.js", placeVersion("round"));
  git("add", "--all");
  git("commit", "--quiet", "-m", "place");
  write("place.js", placeVersion("floor"));
  write("both.js", placeVersion("floor", 2));
  git("add", "--all");
}

async function innerFunctions({ page, frame, engine }) {
  const capturing = visual && engine === "chromium";
  const shot = name => capturing ? capture(page, name, innerDirectory) : undefined;
  const same = (actual, expected, name) => check(JSON.stringify(actual) === JSON.stringify(expected), `${name}: ${JSON.stringify(actual)}`);
  const entries = () => frame.locator(".function-entry").evaluateAll(nodes => nodes.map(node => `${node.localName}: ${node.textContent}`));
  const named = () => frame.locator(".gap-row").evaluateAll(nodes => nodes.map(node => node.querySelector(".gap-name")?.textContent ?? ""));
  const shownText = () => frame.locator(".diff-rows").textContent();
  const focused = () => frame.locator("body").evaluate(() => {
    const { activeElement: node } = document;
    return node.matches(".gap-row") ? `row of ${node.querySelector(".gap-name")?.textContent}` : node.querySelector(".line-text")?.textContent.trim();
  });
  const lines = placeVersion("floor").split("\n");
  const numberOf = text => lines.indexOf(text) + 1;
  const [first, last] = [numberOf("    move: (dx, dy) => {"), numberOf("    close() {") - 1];
  const move = "move() createPlace";
  await listed(frame, ["both.js|Modified", "place.js|Modified"]);
  for (const split of [true, false]) {
    const view = split ? "side-by-side" : "unified";
    // A refresh hides the shown lines again.
    await selectFile(frame, "place.js");
    await frame.getByRole("button", { name: split ? "Side by side" : "Unified", exact: true }).click();
    same(await entries(), [`button: Modified ${move} 1 line added, 1 removed line ${first}`], `the list in ${view}`);
    same(await named(), [move, ""], `the rows of hidden lines in ${view}`);
    check(await frame.locator(".function-entry .function-container").evaluate(node => {
      const name = node.closest(".function-name");
      return getComputedStyle(node).color !== getComputedStyle(name).color;
    }), "the outer name is in another color");
    await frame.locator(".file-detail").evaluate(node => node.scrollTo(0, 0));
    await shot(view);
    await frame.locator("button.function-entry").press("Enter");
    same(await focused(), `row of ${move}`, `the jump in ${view}`);
    await shot(`${view}-jump`);
    await frame.getByRole("button", { name: `Show whole function ${move}`, exact: true }).click();
    await frame.locator(".whole-function").waitFor({ state: "detached" });
    const text = await shownText();
    check(lines.slice(first - 1, last).every(line => text.includes(line.trim())), `all lines of the function in ${view}`);
    check(!text.includes("createPlace(map)") && !text.includes("close_1 ="), "and no other");
    await frame.locator("button.function-entry").press("Enter");
    // The row directly above its first line still names it.
    same(await focused(), `row of ${move}`, `the jump once all of it is shown in ${view}`);
    await shot(`${view}-whole`);

    // The outer function is listed for its own change only, and the jump leads
    // there, past the lines of the inner one that are shown before.
    await selectFile(frame, "both.js");
    same(await entries(), [
      "button: Modified createPlace() 1 line added, 1 removed line 1",
      `button: Modified ${move} 1 line added, 1 removed line ${first}`,
    ], `both functions in ${view}`);
    same(await named(), [move, "createPlace()"], `each row names the function of its change in ${view}`);
    for (const [index, expected] of [[0, "row of createPlace()"], [1, `row of ${move}`]]) {
      await frame.locator("button.function-entry").nth(index).press("Enter");
      same(await focused(), expected, `the jump to function ${index} in ${view}`);
    }
    await frame.locator(".file-detail").evaluate(node => node.scrollTo(0, 0));
    await shot(`${view}-both`);
    await refreshed(frame);
  }
}

// US-047: an edited line stays next to its new version. All code is invented.
const viewerOld = "export function Viewer(props) {", viewerNew = "export function Viewer(props, wide) {";
const viewerBody = ["  const title = props.title;", "  return render(title);", "}"];
const detailsFunction = extra => ["export function Details(session) {", "  const rows = session.rows;", ...extra, "  return rows;", "}", ""];
const shortDetails = detailsFunction(["  const total = rows.length;"]);
const longDetails = detailsFunction(Array.from({ length: 36 }, (_, index) => `  rows.push(${index});`));
// Edited lines far above the block: one hunk of 36 rows and 43 of 46 rows. They
// leave room on the first page for the 3 lines before the block, its removed line
// and 30 of its added ones. With all of them in one block the diff engine does not
// find the unchanged lines again, and more than 128 hunks would end the page sooner.
const earlierLines = value => Array.from({ length: 1750 }, (_, index) => `let earlier_${index} = ${(index >= 1 && index <= 16) || (index >= 30 && (index - 30) % 40 < 20) ? value : 0};`);
// Edits below the block, so that there is code to scroll to after it.
const laterLines = value => Array.from({ length: 40 }, (_, index) => `let later_${index} = ${index >= 10 && index < 30 ? value : 0};`);
const version = (...parts) => `${parts.flat().join("\n")}\n`;
// US-049: an added function of one line above a changed one, of which no line stayed.
const useLine = 'import { place, show } from "./place.js";';
const shownOld = "export const shown = detail => [...place(detail)].map(show);";
const markedNew = "export const marked = detail => place(detail, pairs);";
const shownNew = "export const shown = detail => [...marked(detail)].map(show);";
const shortRest = ["", "export const end = 1;"];

function prepareEdits({ git, write }) {
  const start = ['import { render } from "./render.js";', ""];
  write("viewer.js", version(start, viewerOld, viewerBody));
  write("placed.js", version(useLine, shownOld, shortRest));
  write("paged.js", version(earlierLines(0), viewerOld, viewerBody, laterLines(0)));
  git("add", "--all");
  git("commit", "--quiet", "-m", "edits");
  write("viewer.js", version(start, shortDetails, viewerNew, viewerBody));
  write("placed.js", version(useLine, markedNew, shownNew, shortRest));
  write("paged.js", version(earlierLines(1), longDetails, viewerNew, viewerBody, laterLines(1)));
  git("add", "--all");
}

async function editedLines({ page, frame, engine }) {
  const capturing = visual && engine === "chromium";
  const shot = name => capturing ? capture(page, name, editsDirectory) : undefined;
  const same = (actual, expected, name) => check(JSON.stringify(actual) === JSON.stringify(expected), `${name}: ${JSON.stringify(actual)}`);
  const unifiedButton = frame.getByRole("button", { name: "Unified", exact: true });
  const sideButton = frame.getByRole("button", { name: "Side by side", exact: true });
  // The code of the unified view, from top to bottom.
  const unifiedRows = () => frame.locator(".diff-row .line-text").allTextContents();
  await listed(frame, ["paged.js|Modified", "placed.js|Modified", "viewer.js|Modified"]);

  await selectFile(frame, "viewer.js");
  const added = shortDetails.map(line => [null, line]);
  const both = line => [line, line];
  same(await visualRows(frame), [both('import { render } from "./render.js";'), both(""), ...added,
    [viewerOld, viewerNew], ...viewerBody.map(both)], "the edited line side by side");
  await shot("side-by-side");
  // The word of each label fits its column of the list, also in a narrow window.
  for (const width of [1280, 600]) {
    await page.setViewportSize({ width, height: 720 });
    check(await frame.locator(".function-entry > :first-child").evaluateAll(cells => cells.every(cell =>
      cell.firstElementChild.getBoundingClientRect().right <= cell.getBoundingClientRect().left + 74 && cell.firstElementChild.getClientRects().length === 1)), `the labels fit at ${width}`);
    await shot(`list-${width}`);
  }
  await page.setViewportSize({ width: 1280, height: 720 });
  // Both jumps lead to the start of the function.
  const jumps = async expected => {
    for (const [index, key] of [[0, undefined], [1, "Enter"]]) {
      const button = frame.locator("button.function-entry").nth(index);
      if (key) await button.press(key);
      else await button.click();
      check(await frame.locator("body").evaluate((_, text) => document.activeElement.matches(".diff-row, .split-row") && document.activeElement.textContent.includes(text), expected[index]),
        `the jump to function ${index}`);
    }
  };
  await jumps(["export function Details", viewerOld]);
  await unifiedButton.click();
  same(await unifiedRows(), ['import { render } from "./render.js";', "", ...shortDetails,
    viewerOld, viewerNew, ...viewerBody], "the unified view");
  same(await rowKinds(frame.locator(".diff-row")), "  ++++++-+   ", "the kinds of rows");
  await jumps(["export function Details", viewerOld]);
  await frame.locator(".file-detail").evaluate(node => node.scrollTo(0, 0));
  await frame.locator("body").evaluate(() => { document.activeElement.blur(); getSelection().removeAllRanges(); });
  await shot("unified");
  const line = text => frame.locator(".diff-row code.line-text").filter({ hasText: text }).first();
  same(await dragged(page, frame, line("export function Details"), line(viewerNew)), [...shortDetails, viewerOld, viewerNew].join("\n"), "copied across the parts");

  // US-049: functions of one line, in the view that is shown and then the other.
  await selectFile(frame, "placed.js");
  same(await frame.locator(".function-entry").allTextContents(), ["Added marked() 1 line added line 2", "Modified shown() 1 line added, 1 removed line 3"], "the list of short functions");
  same(await unifiedRows(), [useLine, markedNew, shownOld, shownNew, ...shortRest], "short functions in the unified view");
  await jumps([markedNew, shownOld]);
  await frame.locator(".file-detail").evaluate(node => node.scrollTo(0, 0));
  await frame.locator("body").evaluate(() => { document.activeElement.blur(); getSelection().removeAllRanges(); });
  await shot("short-unified");
  await sideButton.click();
  same(await visualRows(frame), [both(useLine), [null, markedNew], [shownOld, shownNew], ...shortRest.map(both)], "short functions side by side");
  await jumps([markedNew, shownNew]);
  await frame.locator(".file-detail").evaluate(node => node.scrollTo(0, 0));
  await frame.locator("body").evaluate(() => { document.activeElement.blur(); getSelection().removeAllRanges(); });
  await shot("short-side-by-side");
  await unifiedButton.click();

  // A block that the second page completes. Until then it is as received.
  await selectFile(frame, "paged.js");
  const count = () => frame.locator(".diff-row").count();
check(await count() === 2048, "one page");
  const received = await unifiedRows();
  same(received.slice(-32), ["let earlier_1749 = 0;", viewerOld, ...longDetails.slice(0, 30)], "the block as received");
  const oldLine = frame.locator(".diff-row.deletion").filter({ hasText: viewerOld });
  const topOfOld = () => oldLine.evaluate(node => node.getBoundingClientRect().top);
  // The old line is the first visible one. WebKit rounds the position, so 3 pixels
  // more hide the line above it completely.
  await oldLine.evaluate(node => { const scroller = node.closest(".file-detail"); scroller.scrollTop += node.getBoundingClientRect().top - scroller.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom + 3; });
  const before = await topOfOld();
  // A click of the pointer would first scroll to the button.
  await frame.locator(".show-more").evaluate(node => node.click());
  await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
  await frame.locator(".diff-row").filter({ hasText: viewerNew }).waitFor();
  check(Math.abs(await topOfOld() - before) <= 1, "the first visible line stays in place");
  const complete = await unifiedRows();
  same(complete.slice(2016, 2063), ["let earlier_1749 = 0;", ...longDetails, viewerOld, viewerNew, ...viewerBody], "the block once complete");
  // The rest of the block and its 3 lines after it, and then the hunk below.
  check(await count() === 2048 + longDetails.length - 30 + 1 + viewerBody.length + 46, "no row lost or doubled");
  await shot("across-pages");
  // Another view and back, from the first visible line.
  const visible = () => frame.locator(".diff-row, .split-row").filter({ hasText: viewerOld }).evaluate(node => {
    const scroller = node.closest(".file-detail");
    const { top, bottom } = node.getBoundingClientRect();
    return top >= scroller.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom - 1 && bottom <= scroller.getBoundingClientRect().bottom + 1;
  });
  for (const button of [sideButton, unifiedButton]) {
    await button.click();
    check(await visible(), "the first visible line stays visible");
  }
}

// US-054: one line that became several, and several that became one. All code is invented.
const scrollOld = 'const scroll = () => { if (by !== 0) panel.scrollBy({ top: target - panel.scrollTop, behavior: "instant" }); };';
const scrollNew = ["const scroll = () => {", "  const by = target - panel.scrollTop;", '  if (by !== 0) panel.scrollBy({ top: by, behavior: "instant" });', "};"];
const noticeOld = ["notify(", "  session.name,", '  "The panel was moved",', "  target,", ");"];
const noticeNew = 'notify(session.id, "The panel was moved", target);';
const importOld = 'import { choose, close, load, open, show } from "./panel.js";';
const importNew = ["import {", "  choose,", "  close,", "  load,", "  open,", "  show,", '} from "./panel.js";'];
const splitRest = ["", "// These lines stay as they are.", ""];

function prepareSplit({ git, write }) {
  write("panel.js", version(scrollOld, splitRest, noticeOld, splitRest, importOld, splitRest));
  write("paged.js", version(earlierLines(0), scrollOld, viewerBody, laterLines(0)));
  git("add", "--all");
  git("commit", "--quiet", "-m", "split");
  write("panel.js", version(scrollNew, splitRest, noticeNew, splitRest, importNew, splitRest));
  write("paged.js", version(earlierLines(1), pagedNew, viewerBody, laterLines(1)));
  git("add", "--all");
}
// 28 added lines, so that the first page ends after two of the four lines.
const pagedNew = [...Array.from({ length: 28 }, (_, index) => `rows.push(${index});`), ...scrollNew];

async function splitLines({ page, frame, engine }) {
  const capturing = visual && engine === "chromium";
  const shot = name => capturing ? capture(page, name, groupsDirectory) : undefined;
  const same = (actual, expected, name) => check(JSON.stringify(actual) === JSON.stringify(expected), `${name}: ${JSON.stringify(actual)}`);
  const unifiedButton = frame.getByRole("button", { name: "Unified", exact: true });
  const sideButton = frame.getByRole("button", { name: "Side by side", exact: true });
  const code = async () => (await visualRows(frame)).filter(row => Array.isArray(row));
  const unifiedRows = () => frame.locator(".diff-row").evaluateAll(nodes => nodes.map(node => node.querySelector("[data-alone] .line-text").textContent));
  // The marked text of each line with marks, by its change.
  const marks = () => frame.locator(".line-text:has(.mark)").evaluateAll(nodes => nodes.map(node =>
    [node.classList.contains("deletion") ? "-" : "+", ...[...node.querySelectorAll(".mark")].map(mark => mark.textContent)]));
  const both = line => [line, line];
  const atTop = async () => {
    await frame.locator(".file-detail").evaluate(node => node.scrollTo(0, 0));
    await frame.locator("body").evaluate(() => { document.activeElement.blur(); getSelection().removeAllRanges(); });
  };

  await selectFile(frame, "panel.js");
  same(await code(), [[scrollOld, scrollNew[0]], ...scrollNew.slice(1).map(line => [null, line]), ...splitRest.map(both),
    [noticeOld[0], noticeNew], ...noticeOld.slice(1).map(line => [line, null]), ...splitRest.map(both),
    [importOld, importNew[0]], ...importNew.slice(1).map(line => [null, line]), ...splitRest.map(both)], "one line beside the first of several");
  check(await fits(frame), "a long line beside a short one fits");
  // The last comma of the call is gone, and that of the import is new.
  same(await marks(), [["-", "target - panel.scrollTop"], ["+", "const by = target - panel.scrollTop;"], ["+", "by"], ["+", "id"], ["-", "name"], ["-", ","], ["+", ","]], "only what changed is marked");
  await atTop();
  await shot("side-by-side");
  const cell = (side, text) => frame.locator(`.split-row .line-text[data-side=${side}]:not(.empty)`).filter({ hasText: text });
  same(await dragged(page, frame, cell("new", scrollNew[0]), cell("new", scrollNew[2])), scrollNew.slice(0, 3).join("\n"), "copied from the new side");
  same(await dragged(page, frame, cell("old", noticeOld[0]), cell("old", noticeOld[3])), noticeOld.slice(0, 4).join("\n"), "copied from the old side");
  same(await dragged(page, frame, cell("old", scrollOld), cell("old", noticeOld[0])), [scrollOld, ...splitRest, noticeOld[0]].join("\n"), "copied across empty cells");

  await unifiedButton.click();
  same(await unifiedRows(), [scrollOld, ...scrollNew, ...splitRest, ...noticeOld, noticeNew, ...splitRest, importOld, ...importNew, ...splitRest], "the unified view");
  await atTop();
  await shot("unified");
  const line = text => frame.locator(".diff-row code.line-text").filter({ hasText: text });
  same(await dragged(page, frame, line(scrollOld), line(scrollNew[2])), [scrollOld, ...scrollNew.slice(0, 3)].join("\n"), "copied from both sides");

  // A group that the second page completes. Until then nothing is matched.
  for (const [button, rows] of [[unifiedButton, ".diff-row"], [sideButton, ".split-row"]]) {
    await frame.locator("#refresh").click();
    await frame.locator("#status").filter({ hasText: "Comparison refreshed" }).waitFor();
    await selectFile(frame, "paged.js");
    await button.click();
    // Side by side, the old line stood beside the first added one, which stays.
    const kept = frame.locator(rows).filter({ hasText: rows === ".diff-row" ? scrollOld : pagedNew[0] });
    const view = async () => rows === ".diff-row" ? (await unifiedRows()).slice(-31) : (await code()).slice(-30);
    same(await view(), rows === ".diff-row" ? [scrollOld, ...pagedNew.slice(0, 30)] : pagedNew.slice(0, 30).map((text, index) => [index === 0 ? scrollOld : null, text]), "the block as received");
    // It is the first visible line.
    await kept.evaluate(node => { const scroller = node.closest(".file-detail"); scroller.scrollTop += node.getBoundingClientRect().top - scroller.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom; });
    const top = () => kept.evaluate(node => node.getBoundingClientRect().top);
    const before = await top();
    await frame.locator(".show-more").evaluate(node => node.click());
    await frame.locator(rows).filter({ hasText: scrollNew[2] }).waitFor();
    check(Math.abs(await top() - before) <= 1, "the first visible line stays in place");
    const all = rows === ".diff-row" ? await unifiedRows() : await code();
    const start = all.findIndex(row => String(row).includes(pagedNew[0]));
    const expected = rows === ".diff-row" ? [...pagedNew.slice(0, 28), scrollOld, ...scrollNew] :
      [...pagedNew.slice(0, 28).map(text => [null, text]), [scrollOld, scrollNew[0]], ...scrollNew.slice(1).map(text => [null, text])];
    same(all.slice(start, start + expected.length), expected, "the group once the block is complete");
    await frame.locator(rows).filter({ hasText: scrollOld }).evaluate(node => node.scrollIntoView({ block: "center" }));
    await shot(rows === ".diff-row" ? "across-pages-unified" : "across-pages-side-by-side");
  }
}

// US-036 in the side by side view.
async function shortenedSides({ frame }) {
  await listed(frame, ["bundle.js|Modified"]);
  const label = (missing, total) => `Shortened: ${missing} of ${total} bytes not shown`;
  const changed = [label("4,488", "5,000"), label("33,491", "34,003"), label("33,519", "34,031")];
  const context = `${changed[0]}${"c".repeat(512)}…`;
  check(JSON.stringify(await visualRows(frame)) === JSON.stringify([
    ["first", "first"], [context, context],
    [`${changed[1]}…${"a".repeat(32)}old${"b".repeat(477)}…`, `${changed[2]}…${"a".repeat(32)}<img src=x onerror=alert(1)>\\u{202e}${"b".repeat(449)}…`],
    ["between", "between"], ["last", imitation],
  ]), "shortened lines as in the unified view");
  check(await frame.locator(".line-cut").count() === 4 && await frame.locator(".line-gap").count() === 6, "labels and ellipses on both sides");
  check(await frame.locator(".split-row").nth(2).locator(".mark").count() === 0, "a shortened line is not marked");
  check(await fits(frame), "shortened lines fit");
}

// US-042: code is shown and copied as it is, and the bar stays. All code is invented.
const steps = Array.from({ length: 30 }, (_, index) => `// step ${index + 1}`);
const codeVersion = next => [
  "function paths() {",
  `\treturn "C:\\\\temp\\\\${next ? "new" : "old"}";`,
  "}",
  "",
  ...steps,
  "",
  "function check(value) {",
  "\tif (value) {",
  `\t\treturn value.split("\\n");${next ? "" : " // old"}`,
  "\t}",
  "",
  `\tconst typed = "\\u{202e}", hidden = "${next ? "\u202e" : ""}";`,
  "\treturn typed;\t// end",
  "}",
  ...Array.from({ length: 30 }, (_, index) => `// after ${index + 1}`),
  "",
].join("\n");
const endingFiles = {
  "blank-end.txt": "x\n\ny\n\n",
  "crlf.txt": "one\r\n\r\n\ttwo \\ three\r\n\r\nlast\\\r\n\r\n",
  "open.txt": "a\n\n\tb \\",
};
// `\u{202e}` is 8 characters as it is written out.
// The two changed lines are placed so that every line is in the diff.
const tabLines = changed => ["\tx", "a\tx", "abc\tx", changed, "    x", "abcd\tx", "        x", `q ${changed.slice(-3)}`, "\t\tx", "\u202e\tx", "            x", ""].join("\n");
const deepPath = `${Array.from({ length: 8 }, (_, index) => `a_rather_long_folder_name_${index}`).join("/")}/component.js`;
const widePath = `short/${"wide_".repeat(40)}name.txt`;
const renamedPath = "renamed/to here.txt";
const scrolling = word => Array.from({ length: 120 }, (_, index) => `\t${word} ${index + 1}\n`).join("");

function prepareCode({ git, write, remove }) {
  write("code.js", codeVersion(false));
  write("tabs.txt", tabLines("ab x old"));
  write("image.bin", Buffer.from("\0old"));
  write("from here.txt", scrolling("same"));
  write(deepPath, scrolling("old"));
  write(widePath, scrolling("old"));
  git("add", "--all");
  git("commit", "--quiet", "-m", "code");
  write("code.js", codeVersion(true));
  write("tabs.txt", tabLines("ab\tx new"));
  write("image.bin", Buffer.from("\0new!"));
  remove("from here.txt");
  write(renamedPath, scrolling("same"));
  write(deepPath, scrolling("new"));
  write(widePath, scrolling("new"));
  for (const [name, text] of Object.entries(endingFiles)) write(name, text);
  git("add", "--all");
}

// A line as it is shown and copied: a hidden character written out.
const copiedLine = line => line.replace(/\r$/, "").replaceAll("\u202e", "\\u{202e}");
// The lines of the hunks of one file, as Git gives them, without their sign.
function hunkLines(git, path, signs) {
  return git("diff", "--cached", "--no-color", "--unified=3", "--", path).split("\n")
    .slice(4).filter(line => signs.includes(line[0])).map(line => copiedLine(line.slice(1)));
}

const selectedText = frame => frame.locator("body").evaluate(() => getSelection().toString());
// All rows of the diff, and nothing that is above or below it.
const selectAll = frame => frame.locator(".diff-rows").evaluate(node => {
  getSelection().selectAllChildren(node);
  return getSelection().toString();
});

// Where the bar and what it shows are.
const barState = frame => frame.locator(".file-detail").evaluate(detail => {
  const bar = detail.querySelector("[data-alone] .detail-bar");
  const box = bar.getBoundingClientRect();
  const middle = box.top + box.height / 2;
  const cut = node => node !== null && node.scrollWidth > node.clientWidth;
  const hit = [0.1, 0.5, 0.9].every(part => bar.contains(document.elementFromPoint(box.left + box.width * part, box.bottom - 3)));
  return {
    // US-050: below the margin and border of its card, until it is docked.
    stays: Math.abs(box.top - detail.getBoundingClientRect().top - Math.max(0, 13 - detail.scrollTop)) < 1, height: box.height, on: hit,
    oneLine: [...bar.children].every(child => { const { top, height } = child.getBoundingClientRect(); return height < box.height && Math.abs(top + height / 2 - middle) < 2; }),
    fits: bar.scrollWidth <= bar.clientWidth && [...bar.children].every(child => child.getBoundingClientRect().right <= box.right),
    folderCut: cut(bar.querySelector(".path-folder")), nameCut: cut(bar.querySelector(".path-name")),
    folderWidth: bar.querySelector(".path-folder")?.getBoundingClientRect().width,
  };
});
// Where a docked header ends. It is there also before the header is docked.
const barBottom = frame => frame.locator(".file-detail").evaluate(node => node.getBoundingClientRect().top + 44);

async function codeAsItIs({ page, frame, engine, repository: { git } }) {
  const shot = name => visual && engine === "chromium" ? capture(page, name, codeDirectory) : undefined;
  const unifiedButton = frame.getByRole("button", { name: "Unified", exact: true });
  const sideButton = frame.getByRole("button", { name: "Side by side", exact: true });
  const scroller = frame.locator(".file-detail");
  const scrollTop = () => scroller.evaluate(node => node.scrollTop);
  const equal = (actual, expected, name) => check(actual === expected, `${name}: ${JSON.stringify(actual)} instead of ${JSON.stringify(expected)}`);
  // Selections of whole files need every line in view.
  await page.setViewportSize({ width: 1280, height: 1800 });

  // Copying. Across a row of hidden lines.
  await selectFile(frame, "code.js");
  await unified(frame);
  check(await frame.locator(".gap-row").count() >= 2, "rows of hidden lines between the lines");
  const cells = frame.locator(".diff-row code.line-text");
  const unifiedLines = hunkLines(git, "code.js", " +-");
  check(unifiedLines.some(line => line === "") && unifiedLines.some(line => line.includes("\t\t")) && unifiedLines.some(line => line.includes("C:\\\\temp")), "empty lines, tabs and backslashes in the fixture");
  equal(await dragged(page, frame, cells.first(), cells.last()), unifiedLines.join("\n"), "copied unified lines");
  await shot("unified-selected");
  await frame.locator("body").evaluate(() => getSelection().removeAllRanges());
  await shot("unified-code");

  // Each tab and each hidden character, as it is in the page.
  const hidden = frame.locator(".hidden-char");
  equal((await hidden.allTextContents()).join(), "\\u{202e}", "one hidden character");
  equal(await hidden.getAttribute("title"), "Hidden character U+202E", "its title");
  check(!await frame.locator("body").evaluate(body => body.innerHTML.includes("\u202e")), "the raw character is not in the page");
  const look = await hidden.evaluate(node => [getComputedStyle(node).outlineStyle, getComputedStyle(node.closest(".line-text")).outlineStyle].join());
  equal(look, "dashed,none", "a look of its own that is not only a color");
  await page.emulateMedia({ forcedColors: "active" });
  equal(await hidden.evaluate(node => getComputedStyle(node).outlineStyle), "dashed", "the look with forced colors");
  await page.emulateMedia({ forcedColors: "none" });
  const codeStart = () => frame.locator("code.line-text").first().evaluate(node => getComputedStyle(node).paddingLeft + " " + getComputedStyle(node).tabSize);
  const unifiedStart = await codeStart();
  const arrows = await frame.locator(".tab").evaluateAll(nodes => nodes.map(node => getComputedStyle(node, "::before").content));
  check(arrows.length >= 6 && arrows.every(content => content.startsWith('"→"')), "every tab has an arrow");
  await sideButton.click();
  equal(await codeStart(), unifiedStart, "the code column begins alike in both views");
  for (const [side, signs] of [["old", " -"], ["new", " +"]]) {
    const side_ = frame.locator(`.split-row code.line-text[data-side=${side}]:not(.empty)`);
    equal(await dragged(page, frame, side_.first(), side_.last()), hunkLines(git, "code.js", signs).join("\n"), `copied ${side} side`);
    await frame.locator("body").evaluate(() => getSelection().removeAllRanges());
  }
  await shot("side-by-side-code");

  // A tab goes to the next multiple of 4 columns from the start of the code, also
  // after other elements. Each group ends in the same column as its spaces.
  await selectFile(frame, "tabs.txt");
  for (const view of [unifiedButton, sideButton]) {
    await view.click();
    const places = await frame.locator("code.line-text:not(.empty)").evaluateAll(cells => cells.map(cell => {
      const walker = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
      for (let text = walker.nextNode(); text; text = walker.nextNode()) {
        const at = text.data.indexOf("x");
        if (at < 0) continue;
        const range = document.createRange();
        range.setStart(text, at);
        range.setEnd(text, at + 1);
        return [cell.textContent.replaceAll("\t", ">"), range.getBoundingClientRect().left - cell.getBoundingClientRect().left];
      }
    }).filter(Boolean));
    for (const [spaces, others] of [["    x", [">x", "a>x", "abc>x", "ab>x new"]], ["        x", ["abcd>x", ">>x"]], ["            x", ["\\u{202e}>x"]]]) {
      const column = places.find(([text]) => text === spaces)[1];
      for (const text of others) {
        const found = places.find(place => place[0] === text);
        check(found && Math.abs(found[1] - column) < 1.5, `the column after the tab in ${text}: ${JSON.stringify(places)}`);
      }
    }
    check(await frame.locator(".mark > .tab").count() > 0, "a changed tab is in a mark");
  }
  await shot("tabs-side-by-side");

  // Every kind of ending, and empty lines, also the last one.
  for (const [name, text] of Object.entries(endingFiles)) {
    const lines = text.split("\n").map(copiedLine);
    if (text.endsWith("\n")) lines.pop();
    for (const view of [unifiedButton, sideButton]) {
      await selectFile(frame, name);
      await view.click();
      const rows = frame.locator("code.line-text:not(.empty)");
      check(await rows.count() === lines.length, `every line of ${name}`);
      // Selecting the whole table can add one break after it, as Firefox does.
      const all = await selectAll(frame);
      check(all === lines.join("\n") || all === `${lines.join("\n")}\n`, `all of ${name}: ${JSON.stringify(all)}`);
      await frame.locator("body").evaluate(() => getSelection().removeAllRanges());
      equal(await dragged(page, frame, rows.first(), rows.last()), lines.join("\n"), `dragged over ${name}`);
      await frame.locator("body").evaluate(() => getSelection().removeAllRanges());
    }
  }

  // The bar. At the top, in the middle and at the end, in a wide and a narrow window.
  await page.setViewportSize({ width: 1280, height: 720 });
  for (const width of [1280, 641, 600]) {
    await page.setViewportSize({ width, height: 720 });
    for (const [path, expected] of [[deepPath, { folderCut: true, nameCut: false }], [widePath, { nameCut: true }], [renamedPath, undefined], ["code.js", { nameCut: false }], ["image.bin", { nameCut: false }]]) {
      await selectFile(frame, path);
      const diff = path !== "image.bin" && path !== renamedPath;
      check(await frame.locator(".viewer-toolbar > .view-switch").count() === 1 && await frame.locator(".view-switch").count() === 1, `view buttons in the header for every file, with or without a diff (${diff}): ${path}`);
      for (const part of [0, 0.5, 1]) {
        await scroller.evaluate((node, part) => { node.scrollTop = (node.scrollHeight - node.clientHeight) * part; }, part);
        const state = await barState(frame);
        check(state.stays && state.on && state.height === 44 && state.oneLine && state.fits, `the bar of ${path} at ${width}, ${part}: ${JSON.stringify(state)}`);
        for (const [key, value] of Object.entries(expected ?? {})) check(state[key] === value, `${key} of ${path} at ${width}`);
        if (path === widePath) check(state.folderWidth < 12, "the folder gives way first");
      }
      const heading = frame.locator("h2.file-path");
      equal(await heading.textContent(), path, "the heading");
      equal(await heading.getAttribute("title"), path, "the complete path in the title");
      check(await frame.getByRole("heading", { level: 2, name: path, exact: true }).count() === 1, "the name of the heading");
      // US-043: a path that did not change is not stated again below the bar.
      if (path === renamedPath) check((await facts(frame)) === "Renamed from from here.txt", "the old path below");
      else check(await frame.locator(".facts").count() === 0, `nothing notable below the bar: ${path}`);
      if (path === deepPath) {
        await scroller.evaluate(node => { node.scrollTop = 600; });
        await shot(`bar-scrolled-${width}`);
        await scroller.evaluate(node => { node.scrollTop = 0; });
        await shot(`long-path-${width}`);
      }
      if (path === widePath) await shot(`long-name-${width}`);
      if (path === renamedPath) await shot(`rename-${width}`);
    }
    await selectFile(frame, "code.js");
    if (width <= 640) {
      await frame.locator(".split-row").first().waitFor({ state: "detached" });
      await shot(`code-${width}`);
      continue;
    }
    await unifiedButton.click();
    await shot(`code-${width}`);
    await sideButton.click();
    check(await fits(frame), `no sideways scrolling side by side at ${width}`);
    await shot(`code-side-by-side-${width}`);
  }
  await page.setViewportSize({ width: 1280, height: 400 });

  // Heading, view, outline, diff.
  check(await frame.locator(".file-detail").evaluate(detail => {
    const parts = ["h2", ".function-list", ".diff-rows"].map(selector => detail.querySelector(`[data-alone] ${selector}`));
    return parts.every((part, index) => index === 0 || parts[index - 1].compareDocumentPosition(part) & Node.DOCUMENT_POSITION_FOLLOWING);
  }), "the order of the parts");

  // Focus is never behind the bar, also for what is only partly behind it. The
  // rows of the diff take focus only without scrolling.
  await unifiedButton.click();
  const under = async (selector, above) => {
    const target = frame.locator(selector).first();
    await frame.locator("body").evaluate(() => document.activeElement?.blur());
    await target.evaluate((node, above) => {
      const detail = node.closest(".file-detail");
      detail.scrollTop += node.getBoundingClientRect().top - (detail.getBoundingClientRect().top + 44) + above;
    }, above);
    const hiddenBefore = await target.evaluate(node => node.getBoundingClientRect().top) < await barBottom(frame);
    await target.evaluate(node => node.focus());
    // Firefox does not scroll to what is focused while about two thirds of it can be seen.
    const clear = await target.evaluate((node, part) => {
      const { top, height } = node.getBoundingClientRect();
      return document.activeElement === node && top >= node.closest(".file-detail").querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom - Math.max(1.5, height * part);
    }, engine === "firefox" ? 0.36 : 0);
    check(!hiddenBefore || clear, `focus behind the bar: ${selector}, ${above}`);
    check(hiddenBefore, `it was behind the bar before: ${selector}, ${above}`);
  };
  for (const above of [8, 40]) {
    await under(".gap-button", above);
    await under("button.function-entry", above);
  }
  // Backwards with the keyboard from the end. WebKit needs Option to reach buttons.
  await scroller.evaluate(node => { node.scrollTop = node.scrollHeight; });
  await frame.locator(".gap-button").last().evaluate(node => node.focus({ preventScroll: true }));
  let visited = 0;
  for (let step = 0; step < 20; step++) {
    await page.keyboard.press(engine === "webkit" ? "Alt+Shift+Tab" : "Shift+Tab");
    const found = await frame.locator("body").evaluate(() => {
      const node = document.activeElement;
      const detail = node?.closest(".detail-content");
      return detail && node !== detail ? node.getBoundingClientRect().top - node.closest(".file-detail").querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom : null;
    });
    if (found === null) break;
    check(found >= -1.5, `focus behind the bar with the keyboard, ${found}`);
    visited++;
  }
  check(visited >= 4, "buttons reached with the keyboard");
  // The buttons of the bar do not move the file.
  await scroller.evaluate(node => { node.scrollTop = 120; });
  for (const button of [unifiedButton, sideButton]) {
    await button.evaluate(node => node.focus());
    check(await scrollTop() === 120, "focus in the bar does not scroll the file");
  }

  // The reading place is the first line below the bar, not one behind it. A row of
  // hidden lines is behind the bar, and lines appear between it and what is read.
  await unifiedButton.click();
  const gapRow = frame.locator(".gap-row").first();
  await gapRow.evaluate(node => {
    const detail = node.closest(".file-detail");
    detail.scrollTop += node.getBoundingClientRect().bottom - (detail.getBoundingClientRect().top + 44);
  });
  const read = frame.locator(".diff-row").filter({ hasText: "function check" });
  const top = () => read.evaluate(node => node.getBoundingClientRect().top);
  const before = await top();
  await gapRow.locator(".gap-button").last().evaluate(node => node.click());
  await frame.locator("#status").filter({ hasText: "Showing" }).waitFor();
  check(Math.abs(await top() - before) < 1, `shown lines keep the reading place: ${await top()} and ${before}`);
  // The same for a change of view, with a line wholly behind the bar.
  await selectFile(frame, deepPath);
  await unifiedButton.click();
  const row = number => frame.locator(".diff-row, .split-row").filter({ hasText: new RegExp(`new ${number}$`) }).first();
  await row(50).evaluate(node => {
    const detail = node.closest(".file-detail");
    detail.scrollTop += node.getBoundingClientRect().top - (detail.getBoundingClientRect().top + 44);
  });
  await sideButton.click();
  check(Math.abs(await row(50).evaluate(node => node.getBoundingClientRect().top) - await barBottom(frame)) < 1, "a change of view keeps the first line below the bar");
}

// US-043: the headers give their space to the code. All files are invented.
const longFolder = "a-very-long-folder-name/".repeat(8);
const longOld = `${longFolder}<b>old\u202e.txt`;
const longNew = "<b>renamed.txt";
const shownLongOld = `${longFolder}<b>old\\u{202e}.txt`;
const toolLines = Array.from({ length: 200 }, (_, index) => `tool line ${index + 1}\n`).join("");

function prepareHeaders({ git, write, path }) {
  const object = content => { write("target.tmp", content); const id = git("hash-object", "-w", "target.tmp"); rmSync(join(path, "target.tmp")); return id; };
  const entry = (mode, id, name) => git("update-index", "--add", "--cacheinfo", `${mode},${id},${name}`);
  const executable = name => git("update-index", "--chmod=+x", name);
  const link = object("first-target");
  write("middle.txt", "alpha\nbeta\ngamma\n");
  write("start/tool.sh", "run the tool\n");
  write("before name.txt", "kept words\n");
  write("only-mode.sh", "same words\n");
  write("edit-and-mode.sh", "old words\n");
  write("gone-tool.sh", "gone tool\n");
  write("gone-plain.txt", "gone plain\n");
  write("kind", "a file that becomes a link\n");
  write(longOld, "hostile words\n");
  git("add", "--all");
  executable("gone-tool.sh");
  entry("120000", link, "gone-link");
  entry("120000", link, "points");
  git("commit", "--quiet", "-m", "headers");

  write("middle.txt", "alpha\nchanged\ngamma\n");
  write("edit-and-mode.sh", "new words\n");
  write("fresh-plain.txt", "fresh plain\n");
  write("fresh-tool.sh", toolLines);
  git("add", "middle.txt", "edit-and-mode.sh", "fresh-plain.txt", "fresh-tool.sh");
  executable("edit-and-mode.sh");
  executable("fresh-tool.sh");
  mkdirSync(join(path, "moved"));
  git("mv", "start/tool.sh", "moved/tool now.sh");
  executable("moved/tool now.sh");
  git("mv", "before name.txt", "after name.txt");
  git("mv", longOld, longNew);
  executable("only-mode.sh");
  git("rm", "--quiet", "--cached", "gone-tool.sh", "gone-plain.txt", "gone-link");
  entry("120000", object("second-target"), "points");
  entry("120000", object("link-target"), "kind");
  entry("120000", object("fresh-target"), "fresh-link");
  entry("160000", git("rev-parse", "HEAD"), "vendor/sub");
}

const regular = "Regular file (100644)", runnable = "Executable file (100755)", symbolic = "Symbolic link (120000)";
const sameContent = "The content is the same, so there is no text diff.";
// The file, its facts, and the text of its notice if it has no diff.
const headerFiles = [
  ["middle.txt", ""],
  ["moved/tool now.sh", `Renamed from start/tool.sh|Mode changed from ${regular} to ${runnable}`, sameContent],
  ["after name.txt", "Renamed from before name.txt", sameContent],
  [longNew, `Renamed from ${shownLongOld}`, sameContent],
  ["only-mode.sh", `Mode changed from ${regular} to ${runnable}`, "The content is the same. Only the mode changed."],
  ["edit-and-mode.sh", `Mode changed from ${regular} to ${runnable}`],
  ["gone-tool.sh", `Mode ${runnable}`],
  ["gone-plain.txt", ""],
  ["gone-link", `Mode ${symbolic}`],
  ["kind", `Mode changed from ${regular} to ${symbolic}`, "The type of this file changed, so there is no text diff."],
  ["points", ""],
  ["fresh-plain.txt", ""],
  ["fresh-tool.sh", `Mode ${runnable}`],
  ["fresh-link", `Mode ${symbolic}`],
  ["vendor/sub", "Mode Submodule (160000)"],
];

// Every message of the viewer that can be long, and the shortest one.
const messages = [
  "Comparison ready",
  "Files changed while they were read, or cannot be read safely, so the earlier comparison is still shown.",
  "The comparison now exceeds a size, count or time limit, so the earlier comparison is still shown.",
  "The repository is in a state that Between does not support, such as unresolved conflicts, so the earlier comparison is still shown.",
  "Git data is missing or damaged, so the earlier comparison is still shown.",
  "Many unchanged lines were shown. Wait 60 seconds to show more",
  "Showing 500 unchanged lines, 199,501 to 200,000",
  "Reading changed files… 1,400 of 2,000",
  "Comparison refreshed. Changed files not listed",
  "Backend unavailable. Start a new Between invocation.",
];

// The top of the first row of the diff, from the top of the window.
const firstRowTop = async frame => (await frame.locator(".diff-row, .split-row, .gap-row").first().boundingBox()).y;
// Where the header of the comparison and what it shows are.
const headerState = frame => frame.locator(".viewer-toolbar").evaluate(header => {
  const box = node => node.getBoundingClientRect();
  const status = header.querySelector("#status"), title = header.querySelector("h1");
  const lineHeight = parseFloat(getComputedStyle(status).lineHeight);
  const inside = node => box(node).left >= box(header).left - 0.5 && box(node).right <= box(header).right + 0.5 &&
    box(node).top >= box(header).top - 0.5 && box(node).bottom <= box(header).bottom + 0.5;
  const apart = (a, b) => box(a).right <= box(b).left + 0.5 || box(b).right <= box(a).left + 0.5 || box(a).bottom <= box(b).top + 0.5 || box(b).bottom <= box(a).top + 0.5;
  const parts = [title, status, header.querySelector("details"), header.querySelector(".read-button"), ...header.querySelectorAll(".list-button")];
  return {
    height: box(header).height,
    complete: status.scrollWidth <= status.clientWidth && status.scrollHeight <= status.clientHeight + 1,
    lines: Math.round(status.scrollHeight / lineHeight),
    ownRow: box(status).top >= box(title).bottom - 0.5,
    inside: parts.every(inside), separate: parts.every((part, index) => parts.slice(index + 1).every(other => apart(part, other))),
    titleLines: Math.round(box(title).height / parseFloat(getComputedStyle(title).lineHeight)),
    wide: document.documentElement.scrollWidth <= innerWidth,
  };
});
// The status text is changed where it is, so that Preact can change it again.
const writeStatus = (frame, text) => frame.locator("#status").evaluate((node, text) => { node.firstChild.data = text; }, text);

// US-069: every message is complete on a phone, and moves neither code nor bar.
async function phoneMessages(page, frame) {
  await page.setViewportSize(phone);
  await frame.locator(".split-row").first().waitFor({ state: "detached" });
  const status = frame.locator("#status");
  // The text is changed where it is, so a quiet message has to be made a seen one.
  await status.evaluate(node => node.classList.remove("quiet"));
  const place = await firstRowTop(frame);
  for (const message of messages) {
    await writeStatus(frame, message);
    await seenAsStrip(frame, `the message on a phone: ${message}`);
    check(await status.evaluate(node => node.scrollWidth <= node.clientWidth && node.scrollHeight <= node.clientHeight + 1), `complete on a phone: ${message}`);
    const bar = await phoneBar(frame);
    check(bar.oneRow && bar.height <= 48, `the bar with a message: ${JSON.stringify(bar)}`);
    check(await firstRowTop(frame) === place, `the code moved on a phone: ${message}`);
  }
  await writeStatus(frame, "Comparison ready");
  await status.evaluate(node => node.classList.add("quiet"));
}

// Where the open panel is, and whether it is in front.
const panelState = frame => frame.locator(".details-panel").evaluate(panel => {
  const box = panel.getBoundingClientRect();
  const front = (x, y) => panel.contains(document.elementFromPoint(x, y));
  const bar = document.querySelector("[data-alone] .detail-bar")?.getBoundingClientRect();
  const overlaps = Boolean(bar) && box.top < bar.bottom && box.bottom > bar.top && box.left < bar.right && box.right > bar.left;
  return {
    inside: box.left >= 0 && box.right <= innerWidth && box.top >= 0 && box.bottom <= innerHeight && panel.scrollHeight <= panel.clientHeight,
    corners: [[box.left + 3, box.top + 3], [box.right - 3, box.top + 3], [box.left + 3, box.bottom - 3], [box.right - 3, box.bottom - 3]].every(([x, y]) => front(x, y)),
    overBar: overlaps && front((Math.max(box.left, bar.left) + Math.min(box.right, bar.right)) / 2, (Math.max(box.top, bar.top) + Math.min(box.bottom, bar.bottom)) / 2),
    overlaps,
  };
});

async function slimHeaders({ page, frame, engine, repository: { git, write, conflict } }) {
  const capturing = visual && engine === "chromium";
  const shot = async name => {
    if (!capturing) return;
    for (const width of [1280, 600]) {
      await page.setViewportSize({ width, height: 720 });
      await capture(page, `${name}-${width}`, headerDirectory);
    }
    await page.setViewportSize({ width: 1280, height: 720 });
  };
  const summary = frame.locator(".viewer-toolbar summary");
  const details = frame.locator(".viewer-toolbar details");
  const open = () => details.evaluate(node => node.open);
  const hostBar = async () => (await page.locator(".host-bar").boundingBox()).height;

  // Every kind of change, with and without each fact.
  for (const [path, expected, notice] of headerFiles) {
    await selectFile(frame, path);
    check(await facts(frame) === expected, `facts of ${path}: ${await facts(frame)}`);
    check(await frame.locator(".facts").count() === Number(expected !== ""), `a row only for what is notable: ${path}`);
    check(await frame.locator(".file-path").getAttribute("title") === path, `the complete path in the title: ${path}`);
    check(await frame.locator(".metadata").count() === 0 && !/Old path|New path|Old mode|New mode/.test(await frame.locator(".file-detail").textContent()), `no permanent fields: ${path}`);
    if (notice) check(await frame.locator(".notice p").textContent() === notice, `notice of ${path}: ${await frame.locator(".notice p").textContent()}`);
    else check(!/above/.test(await frame.locator(".detail-content").textContent()), `no pointer to what is not there: ${path}`);
  }
  check(await frame.locator(".file-detail *").evaluateAll(nodes => nodes.every(node => !["B", "IMG", "SCRIPT"].includes(node.tagName))), "paths are text");

  // A long hostile old path is complete, and wraps without a sideways scroll.
  await selectFile(frame, longNew);
  for (const width of [1280, 600]) {
    await page.setViewportSize({ width, height: 720 });
    // An inline span has no own scroll size, so its lines are measured.
    check(await frame.locator(".file-detail").evaluate(node => {
      const right = node.querySelector("[data-alone] .facts").getBoundingClientRect().right;
      return node.scrollWidth <= node.clientWidth && [...node.querySelectorAll("[data-alone] .facts p, [data-alone] .facts span")].every(part => [...part.getClientRects()].every(line => line.right <= right + 0.5)) &&
        [...node.querySelectorAll("[data-alone] .facts, [data-alone] .facts p")].every(part => part.scrollWidth <= part.clientWidth);
    }), `the old path wraps at ${width}`);
  }
  await page.setViewportSize({ width: 1280, height: 720 });
  await shot("hostile-rename");
  await selectFile(frame, "moved/tool now.sh");
  await shot("renamed-with-new-mode");
  await selectFile(frame, "fresh-tool.sh");
  await shot("added-executable");
  // The facts scroll away with the content.
  const scroller = frame.locator(".file-detail");
  await scroller.evaluate(node => { node.scrollTop = 600; });
  check(await frame.locator(".facts").evaluate(node => node.getBoundingClientRect().bottom <= node.closest(".file-detail").querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom), "the facts scroll away");
  await scroller.evaluate(node => { node.scrollTop = 0; });

  // The result to reach, for a modified file without an outline.
  await selectFile(frame, "middle.txt");
  check(await frame.locator(".function-list").count() === 0 && await frame.locator(".gap-row").count() === 0, "no outline");
  const top = await firstRowTop(frame);
  console.log(`  first row of the diff at ${top} pixels`);
  check(await hostBar() <= 32, `the host bar: ${await hostBar()}`);
  check((await headerState(frame)).height <= 48, "one row");
  check(top <= 145, `the first row at ${top}`);
  const space = await scroller.evaluate(node => {
    const table = node.querySelector("[data-alone] .diff-table").getBoundingClientRect();
    return [table.top - node.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom, table.left - node.getBoundingClientRect().left, node.getBoundingClientRect().right - table.right].map(Math.round).join();
  });
  // US-050: the margin and border of the card, and nothing between its parts.
  check(space === "0,17,17", `space around the diff: ${space}`);
  await shot("modified-file");

  // The title is one line, shortened, and complete in its title.
  const title = frame.locator("#diff");
  check(await title.getAttribute("title") === await title.textContent(), "the complete title");
  await page.setViewportSize({ width: 600, height: 720 });
  const long = await title.evaluate(node => {
    const text = node.firstChild.data;
    node.firstChild.data = text.repeat(4);
    const style = getComputedStyle(node);
    const found = [node.scrollWidth > node.clientWidth, style.textOverflow, node.getBoundingClientRect().height <= parseFloat(style.lineHeight) + 0.5].join();
    node.firstChild.data = text;
    return found;
  });
  check(long === "true,ellipsis,true", `a long title: ${long}`);

  // No message moves the code or is cut, at any width.
  check(await frame.getByRole("status").count() === 1 && await frame.locator("#status").getAttribute("role") === "status", "announced as a status");
  // US-050: the view switch is in the header, so the status needs its own row
  // in wider windows than before.
  await phoneMessages(page, frame);
  for (const width of [900, 1100, 1101, 1280]) {
    await page.setViewportSize({ width, height: 720 });
    await frame.locator(".split-row").first().waitFor();
    const place = await firstRowTop(frame);
    for (const message of messages) {
      await writeStatus(frame, message);
      const state = await headerState(frame);
      check(state.complete && state.inside && state.separate && state.wide && state.titleLines === 1 && state.lines <= 2, `the message at ${width}: ${message}: ${JSON.stringify(state)}`);
      check(state.ownRow === width <= 1100, `the status row at ${width}: ${JSON.stringify(state)}`);
      check(width <= 1100 || state.height <= 48, `one row at ${width}: ${state.height}`);
      check(await firstRowTop(frame) === place, `the code moved at ${width}: ${message}`);
    }
    await writeStatus(frame, "Comparison ready");
  }
  await page.setViewportSize({ width: 1280, height: 720 });

  // Details, closed at first, opens over the content with the keyboard.
  check(!await open(), "closed at first");
  check(!await frame.locator("#scopes").isVisible() && !await frame.locator("#comparison").isVisible(), "not shown while closed");
  for (const width of [1280, 900, 600]) {
    await page.setViewportSize({ width, height: 720 });
    await frame.locator(".split-row").first().waitFor({ state: width > 640 ? "visible" : "detached" });
    const place = await firstRowTop(frame);
    await summary.focus();
    await page.keyboard.press("Enter");
    check(await open() && await frame.locator("#scopes").isVisible(), `opened with Enter at ${width}`);
    check(await firstRowTop(frame) === place, `opening moves nothing at ${width}`);
    const state = await panelState(frame);
    check(state.inside && state.corners, `the panel is complete at ${width}: ${JSON.stringify(state)}`);
    check(width < 900 || state.overlaps && state.overBar, `over the bar at ${width}: ${JSON.stringify(state)}`);
    await page.keyboard.press("Space");
    check(!await open() && await firstRowTop(frame) === place, `closed with Space at ${width}`);
  }
  await page.setViewportSize({ width: 1280, height: 720 });
  await summary.press("Enter");
  const panel = await frame.locator(".details-panel").textContent();
  for (const words of ["Comparison", "Scopes", "Generation", "session:readRead the state of this session", "diff:readRead the changed files and their differences", "context:readShow unchanged lines", "diff:refreshCapture the comparison again"]) {
    check(panel.includes(words), `Details: ${words}`);
  }
  check(/^[0-9a-f]{32}$/.test(await frame.locator("#comparison").textContent()), "the ID of the comparison");
  check(await frame.locator("#generation").textContent() === "1", "the generation");
  await shot("details-open");
  await page.emulateMedia({ forcedColors: "active" });
  check(await frame.locator(".details-panel").evaluate(node => getComputedStyle(node).borderTopStyle === "solid" && parseFloat(getComputedStyle(node).borderTopWidth) >= 1), "a border with forced colors");
  check(await summary.evaluate(node => getComputedStyle(node).borderTopStyle === "solid"), "the button with forced colors");
  check((await headerState(frame)).complete, "the status with forced colors");
  if (capturing) await capture(page, "details-forced-colors", headerDirectory);
  await page.emulateMedia({ forcedColors: "none" });

  // It stays open while the content changes and during and after a refresh.
  await selectFile(frame, "fresh-plain.txt");
  check(await open(), "open with another file");
  let hold;
  await page.route("**/api/rpc", async route => { await hold?.(route.request().postDataJSON()); await route.continue(); });
  const held = gate(call => call.op === "diff:refresh");
  hold = held.hold;
  write("middle.txt", "alpha\nchanged again\ngamma\n");
  git("add", "middle.txt");
  await frame.locator("#refresh").press("Enter");
  await within(held.waiting, 8000);
  await frame.locator("#status").filter({ hasText: "Refreshing comparison…" }).waitFor();
  check(await open(), "open during a refresh");
  await summary.press("Enter");
  check(!await open(), "closed with the keyboard during a refresh");
  await summary.press("Enter");
  check(await open(), "opened with the keyboard during a refresh");
  held.release();
  await frame.locator("#status").filter({ hasText: "Comparison refreshed" }).waitFor();
  check(await open() && await frame.locator("#generation").textContent() === "2", "open after a refresh, with the new generation");
  await summary.press("Space");
  check(!await open(), "closed after a refresh");

  // A real failure does not move the code either.
  await selectFile(frame, "middle.txt");
  hold = undefined;
  conflict("conflicted.txt");
  for (const width of [1280, 600]) {
    await page.setViewportSize({ width, height: 720 });
    await frame.locator("#refresh").click();
    await frame.locator("#status").filter({ hasText: "such as unresolved conflicts" }).waitFor();
    await frame.locator(".split-row").first().waitFor({ state: width > 640 ? "visible" : "detached" });
    if (width > 640) {
      const state = await headerState(frame);
      check(state.complete && state.inside && state.separate, `the failure at ${width}: ${JSON.stringify(state)}`);
    } else await seenAsStrip(frame, `the failure at ${width}`);
    const place = await firstRowTop(frame);
    await selectFile(frame, "fresh-plain.txt");
    await selectFile(frame, "middle.txt");
    check(await firstRowTop(frame) === place, `the same place with the shortest message at ${width}`);
    await frame.locator("#refresh").click();
    await frame.locator("#status").filter({ hasText: "such as unresolved conflicts" }).waitFor();
    if (capturing) await capture(page, `longest-failure-${width}`, headerDirectory);
  }
}

// The first view depends on the width when the viewer loads, not later.
const firstView = width => async (page, launch, engine) => {
  await page.setViewportSize({ width, height: 720 });
  const frame = await ready(page, launch);
  const side = width >= 1100;
  check(await frame.locator(".view-switch").count() === 1, "the buttons are there also for a binary file");
  await selectFile(frame, "src/greeting.ts");
  if (visual && engine === "chromium" && side) {
    for (const shown of [1280, 600]) {
      await page.setViewportSize({ width: shown, height: 720 });
      await capture(page, `demo-${shown}`, headerDirectory);
    }
    await page.setViewportSize({ width, height: 720 });
  }
  const chosen = () => frame.locator(".view-switch button[aria-pressed=true]").textContent();
  check(await chosen() === (side ? "Side by side" : "Unified"), "first view");
  await page.setViewportSize({ width: side ? 800 : 1280, height: 720 });
  await selectFile(frame, "src/legacy.ts");
  check(await chosen() === (side ? "Side by side" : "Unified"), "a later size change keeps the view");
  for (const file of ["assets/icon.bin", "current", "src/empty.ts", "package-lock.json", "scripts/check.sh"]) {
    await selectFile(frame, file);
    check(await frame.locator(".view-switch").count() === 1, "the buttons stay for every file");
  }
};

// US-069: on a small screen the code gets the room.
const phone = { width: 390, height: 664 }, heldSideways = { width: 844, height: 390 };
// Where the code is, from the top left of the window of the page.
const codeBox = async frame => {
  const { x, y, width, height } = await frame.locator(".file-detail").boundingBox();
  return { x: Math.round(x), y: Math.round(y), width: Math.round(width), height: Math.round(height) };
};
// The bar of the comparison: whether it is one row, and its buttons.
const phoneBar = frame => frame.locator(".viewer-toolbar").evaluate(header => {
  const shown = node => node.getClientRects().length > 0;
  const parts = [...header.children].filter(node => shown(node) && node.id !== "status").map(node => node.getBoundingClientRect());
  const middle = box => (box.top + box.bottom) / 2;
  return {
    height: header.getBoundingClientRect().height,
    oneRow: parts.every((box, index) => Math.abs(middle(box) - middle(parts[0])) <= 1 && box.right <= innerWidth && (index === 0 || parts[index - 1].right <= box.left)),
    small: [...header.querySelectorAll("button, summary")].filter(shown).filter(node => node.getBoundingClientRect().width < 40 || node.getBoundingClientRect().height < 40).length,
  };
});
// Whether the status can be seen, and where it then is.
const statusState = frame => frame.locator("#status").evaluate(node => {
  const box = node.getBoundingClientRect();
  return { seen: box.width > 1 && box.height > 1, below: innerHeight - box.bottom, inside: box.left >= 0 && box.right <= innerWidth && box.top > innerHeight / 2, input: getComputedStyle(node).pointerEvents };
});
const seenAsStrip = async (frame, name) => {
  const state = await statusState(frame);
  check(state.seen && state.inside && state.below <= 16 && state.input === "none", `${name}: ${JSON.stringify(state)}`);
};
// Whether the list lies over the whole workspace, and the code is out of reach.
const coverState = frame => frame.locator(".workspace").evaluate(workspace => {
  const panel = workspace.querySelector(".file-panel"), detail = workspace.querySelector(".file-detail");
  const all = workspace.getBoundingClientRect(), box = panel.getBoundingClientRect();
  return {
    over: ["left", "top", "width", "height"].every(side => Math.abs(box[side] - all[side]) <= 1),
    front: [0.1, 0.5, 0.9].every(part => panel.contains(document.elementFromPoint(box.left + box.width * part, box.top + box.height * part))),
    inert: detail.inert,
  };
});
const overscroll = (locator, side = "Y") => locator.evaluate((node, side) => getComputedStyle(node)[`overscrollBehavior${side}`], side);
const iconButton = async (locator, name) => check(await locator.count() === 1 && await locator.getAttribute("title") === name && await locator.getAttribute("aria-label") === name &&
  (await locator.textContent()).trim() === "" && await locator.locator("svg[aria-hidden=true]").count() === 1, `the button with a picture: ${name}`);

// A capture shows the panel with all of its files, as a person sees it.
async function phoneShot(page, frame, name) {
  const neighbors = on => frame.locator("html").evaluate((node, on) => node.toggleAttribute("data-neighbors", on), on);
  await neighbors(true);
  await frame.locator(".file-detail:not(:has(.card:nth-child(-n + 3) .loading))").waitFor();
  await capture(page, name, phoneDirectory);
  await neighbors(false);
}

// The demo, loaded at the size of a phone.
async function phoneStart(page, launch, engine) {
  const capturing = visual && engine === "chromium";
  await page.setViewportSize(phone);
  const frame = await ready(page, launch);
  const toggle = frame.getByRole("button", { name: "File list", exact: true });
  check(await toggle.getAttribute("aria-expanded") === "false" && !await frame.locator(".file-panel").isVisible(), "the list is closed at first");
  const code = await codeBox(frame);
  console.log(`  code at ${phone.width}x${phone.height}: top ${code.y}, height ${code.height}`);
  check(code.y <= 80 && code.height >= 580 && code.width === phone.width, `the room of the code: ${JSON.stringify(code)}`);
  const bar = await phoneBar(frame);
  check(bar.oneRow && bar.height <= 48 && bar.small === 0, `the bar on a phone: ${JSON.stringify(bar)}`);
  check(!await frame.locator(".view-switch").isVisible(), "no view to choose");

  // The names of the buttons with pictures.
  await iconButton(frame.locator(".viewer-toolbar summary"), "Details");
  await iconButton(frame.getByRole("button", { name: "Read again", exact: true }), "Read again");

  // The host bar stays low also when it says that the comparison is shared.
  const shared = hidden => page.locator("#shared").evaluate((node, hidden) => { node.hidden = hidden; }, hidden);
  await shared(false);
  check((await page.locator(".host-bar").boundingBox()).height <= 32 && (await codeBox(frame)).y <= 80, "the host bar of a shared comparison on a phone");
  await shared(true);

  // A quiet message is for screen readers only.
  check(await frame.getByRole("status").count() === 1 && await frame.locator("#status").textContent() === "Comparison ready" && !(await statusState(frame)).seen, "a quiet status takes no room");
  if (capturing) await phoneShot(page, frame, "closed-390");

  await toggle.click();
  if (capturing) await phoneShot(page, frame, "open-390");
  const link = fileButton(frame, "src/greeting.ts");
  await link.click();
  await frame.locator(".diff-row").first().waitFor();
  check(await toggle.getAttribute("aria-expanded") === "false" && await frame.locator(".split-row").count() === 0, "unified on a phone");

  // Nothing that scrolls lets a pull reload the page.
  for (const [name, node] of [["host page", page.locator("html")], ["host body", page.locator("body")], ["viewer", frame.locator("html")], ["viewer body", frame.locator("body")]]) {
    check(await overscroll(node) === "none", `no reload by a pull: ${name}`);
  }
  for (const selector of [".file-detail", ".file-panel", ".details-panel"]) check(await overscroll(frame.locator(selector)) === "contain", `a pull stays in ${selector}`);
  // Code scrolls sideways alone, and a swipe up and down goes on to the panel.
  const rows = frame.locator("[data-alone] .diff-rows");
  check(await overscroll(rows, "X") === "contain" && await overscroll(rows) === "auto", "a swipe on the code");

  await frame.locator(".viewer-toolbar summary").click();
  const panel = await panelState(frame);
  check(panel.inside && panel.corners, `Details on a phone: ${JSON.stringify(panel)}`);
  await frame.locator(".viewer-toolbar summary").click();

  await page.setViewportSize(heldSideways);
  await frame.locator(".view-switch").waitFor();
  const low = await codeBox(frame), lowBar = await phoneBar(frame);
  console.log(`  code at ${heldSideways.width}x${heldSideways.height}: top ${low.y}, height ${low.height}`);
  check(lowBar.oneRow && lowBar.height <= 48 && lowBar.small === 0 && low.y <= 80 && low.width === heldSideways.width, `held sideways: ${JSON.stringify([lowBar, low])}`);
  check(await toggle.getAttribute("aria-expanded") === "false", "closed when held sideways");
  if (capturing) await phoneShot(page, frame, "sideways-844");
  await page.setViewportSize({ width: 1280, height: 720 });
  await frame.locator(".file-panel").waitFor();
  await iconButton(frame.locator(".viewer-toolbar summary"), "Details");
  if (capturing) await phoneShot(page, frame, "large-1280");
  // Forced colors keep the pictures.
  await page.emulateMedia({ forcedColors: "active" });
  for (const button of [frame.locator(".viewer-toolbar summary"), frame.locator("#read")]) {
    check(await button.evaluate(node => {
      const picture = node.querySelector("svg");
      return getComputedStyle(picture.querySelector("path")).stroke === getComputedStyle(node).color && picture.getBoundingClientRect().width >= 14 && getComputedStyle(node).borderTopStyle === "solid";
    }), "a picture with forced colors");
  }
  await page.emulateMedia({ forcedColors: "none" });
}

async function phoneList({ page, frame, engine, repository: { git, write, conflict } }) {
  const capturing = visual && engine === "chromium";
  const large = { width: 1280, height: 720 };
  const toggle = frame.getByRole("button", { name: "File list", exact: true });
  const panel = frame.locator(".file-panel");
  const filter = frame.getByRole("searchbox", { name: "Filter files", exact: true });
  const focused = () => toggle.evaluate(node => node === document.activeElement);
  const expanded = async () => await toggle.getAttribute("aria-expanded") === "true";
  const splitRows = () => frame.locator(".split-row").count();
  const isOpen = async name => {
    const state = await coverState(frame);
    check(await expanded() && await panel.isVisible() && state.over && state.front && state.inert, `${name}: ${JSON.stringify(state)}`);
  };
  const isClosed = async name => check(!await expanded() && !await panel.isVisible() && !await frame.locator(".file-detail").evaluate(node => node.inert), name);
  const size = async (viewport, rows) => {
    await page.setViewportSize(viewport);
    await frame.locator(rows).first().waitFor();
  };
  // The first line below the bar of the file, and how far it is from the bar.
  const place = () => frame.locator(".file-detail").evaluate(scroller => {
    const top = scroller.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom;
    const row = [...scroller.querySelectorAll("[data-alone] .diff-row, [data-alone] .split-row")].find(row => row.getBoundingClientRect().bottom > top + 1);
    return [row.querySelector(".new-number").textContent || row.querySelector(".old-number").textContent, Math.round(row.getBoundingClientRect().top - top)];
  });
  const open = async () => { await toggle.click(); await isOpen("opened with the button"); };

  await selectFile(frame, "src/session/mod.rs");
  check(await splitRows() > 0, "side by side at first");
  // The same line stays first, although the two sides wrap when they get narrow.
  await frame.locator(".file-detail").evaluate(node => {
    const bar = node.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom;
    node.scrollTop += node.querySelectorAll("[data-alone] .split-row")[40].getBoundingClientRect().top - bar;
  });
  // The browser tells the viewer of the scroll with the next frame. Only a script
  // could change the size before that.
  await frame.locator("body").evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  const [line] = await place();
  await size(phone, ".diff-row");
  check(await splitRows() === 0, "unified on a narrow screen");
  same((await place())[0], line, "the line, after the screen got narrow");
  await size(large, ".split-row");
  same((await place())[0], line, "the line, side by side again");
  await size(phone, ".diff-row");
  await isClosed("closed on a phone");

  // Opening and closing do not move the code.
  await frame.locator(".file-detail").evaluate(node => {
    const bar = node.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom;
    const rows = node.querySelectorAll("[data-alone] .diff-row");
    node.scrollTop += rows[Math.floor(rows.length / 2)].getBoundingClientRect().top - bar + 7;
  });
  const before = await place(), box = await codeBox(frame);
  const unmoved = async name => {
    same(await place(), before, `the line, ${name}`);
    same(await codeBox(frame), box, `the size of the code, ${name}`);
  };
  await open();
  check(await focused(), "the button keeps the focus");
  await unmoved("with the list open");
  check(await frame.locator("[data-alone] .fold").evaluate(node => { node.focus(); return document.activeElement !== node; }), "the covered code cannot be focused");
  check(await filter.evaluate(node => getComputedStyle(node).fontSize === "16px"), "a filter that a phone does not enlarge");
  check(await overscroll(panel) === "contain", "a pull stays in the list");

  // Escape clears a filter that has text, and else closes the list.
  await filter.fill("mod");
  await filter.press("Escape");
  check(await filter.inputValue() === "" && await expanded(), "Escape clears the filter first");
  await filter.press("Escape");
  await isClosed("Escape closes from the empty filter");
  check(await focused(), "the focus after Escape");
  await unmoved("after closing");
  await open();
  await page.keyboard.press("Escape");
  await isClosed("Escape closes from the button");

  // A folder and the filter do not close it, the button does.
  await open();
  await folder(frame, "web").click();
  await isOpen("a folder keeps it open");
  await folder(frame, "web").click();
  await filter.fill("README");
  await isOpen("the filter keeps it open");
  await filter.fill("");
  await toggle.click();
  await isClosed("closed with the button");
  await unmoved("after closing with the button");

  // A chosen file closes the list, and is at the top. Every card is in the panel
  // here, so that there is room to move.
  const neighbors = on => frame.locator("html").evaluate((node, on) => node.toggleAttribute("data-neighbors", on), on);
  await neighbors(true);
  for (const [path, keyboard] of [["README.md", false], ["src/session/mod.rs", true]]) {
    await open();
    if (keyboard) await fileButton(frame, path).press("Enter"); else await fileButton(frame, path).click();
    await isClosed(`closed by the choice of ${path}`);
    check(await focused(), "the focus goes to the list button");
    const card = frame.locator(`.file-detail [data-file-id][aria-label="${path}"]`);
    await card.locator(".loading").waitFor({ state: "detached" });
    check(await card.evaluate(node => Math.abs(node.getBoundingClientRect().top - node.closest(".file-detail").getBoundingClientRect().top) < 1), `${path} is at the top`);
  }
  await neighbors(false);

  // Each size keeps its own state of the list.
  await open();
  await size(large, ".split-row");
  check(await panel.isVisible() && await expanded() && !(await coverState(frame)).inert && !(await coverState(frame)).over, "a list that was open is beside the code, not over it");
  check(await frame.getByRole("button", { name: "Side by side", exact: true }).getAttribute("aria-pressed") === "true", "side by side comes back");
  await toggle.click();
  await isClosed("hidden on a large screen");
  await size(phone, ".diff-row");
  await isOpen("still open on a phone, although hidden on a large screen");
  await toggle.click();
  await size(large, ".split-row");
  await isClosed("still hidden on a large screen, although closed on a phone");
  await toggle.click();
  await size(phone, ".diff-row");
  await isClosed("still closed on a phone, although shown on a large screen");
  await size(large, ".split-row");
  check(await panel.isVisible() && await expanded(), "shown on a large screen");

  // A low screen is compact, and has room for two columns.
  await page.setViewportSize(heldSideways);
  await frame.locator(".file-panel").waitFor({ state: "hidden" });
  check(await splitRows() > 0 && await frame.locator(".view-switch").isVisible(), "side by side when held sideways");
  await size(phone, ".diff-row");
  // A choice of unified on a large screen stays.
  await size(large, ".split-row");
  await frame.getByRole("button", { name: "Unified", exact: true }).click();
  await size(phone, ".diff-row");
  await size(large, ".diff-row");
  check(await splitRows() === 0, "the chosen view comes back");
  await size(phone, ".diff-row");

  // An action of the person is seen while it runs, and its quiet end is not.
  let hold;
  await page.route("**/api/rpc", async route => { await hold?.(route.request().postDataJSON()); await route.continue(); });
  const held = gate(call => call.op === "diff:refresh");
  hold = held.hold;
  await iconButton(frame.getByRole("button", { name: "Refresh", exact: true }), "Refresh");
  const still = await codeBox(frame);
  await open();
  await frame.locator("#refresh").click();
  await within(held.waiting, 8000);
  await frame.locator("#status").filter({ hasText: "Refreshing comparison…" }).waitFor();
  await seenAsStrip(frame, "a refresh that runs is seen");
  same(await codeBox(frame), still, "the status moves no code");
  held.release();
  await frame.locator("#status").filter({ hasText: "Comparison refreshed" }).waitFor();
  check(!(await statusState(frame)).seen, "a quiet end is not seen");
  await isOpen("open after a refresh");
  await toggle.click();

  // An empty comparison has no list to open.
  hold = undefined;
  git("reset", "--quiet", "HEAD");
  await open();
  await frame.locator("#refresh").click();
  await frame.locator(".empty-detail").filter({ hasText: "No changes to display" }).waitFor();
  check(await toggle.count() === 0 && !await panel.isVisible(), "no list over an empty comparison");
  git("add", "--all");
  await frame.locator("#refresh").click();
  await frame.locator(".file-detail .diff-row").first().waitFor({ state: "attached" });
  await isClosed("closed after an empty comparison");

  // A problem stays visible.
  conflict("conflicted.txt");
  const kept = await codeBox(frame);
  await frame.locator("#refresh").click();
  await frame.locator("#status").filter({ hasText: "such as unresolved conflicts" }).waitFor();
  await seenAsStrip(frame, "a problem is seen");
  same(await codeBox(frame), kept, "a problem moves no code");
  if (capturing) await phoneShot(page, frame, "problem-390");
  await open();
  await seenAsStrip(frame, "a problem over the list");
}

// Generated RPC responses for lists the synthetic demo does not contain. The
// actual host and viewer validate them; the backend paging has its own HTTP test.
// US-037: one edit of each kind, each between unchanged lines. All text is invented.
const marked = [
  // [old line, new line, marked old parts, marked new parts]
  ['const fruit = "apple";', 'const fruit = "pear";', ["apple"], ["pear"]],
  ["send(first, last);", "send(first, middle, last);", [], ["middle, "]],
  ["\treturn fruit;", "    return fruit;", ["\t"], ["    "]],
  ["let basket = 1;   // for now   ", "let basket = 1;", ["   // for now   "], []],
  ['status("🚀 ready");', 'status("🎉 ready");', ["🚀"], ["🎉"]],
  ['thumb("👍🏽", "❤️");', 'thumb("👍🏿", "💙");', ["👍🏽", "❤️"], ["👍🏿", "💙"]],
  ['place = "café cafe\u0301";', 'place = "cafè cafe\u0300";', ["café cafe\u0301"], ["cafè cafe\u0300"]],
  ['title = "<b>old</b> \u202e end";', 'title = "<i>new</i> \u2066 end";', ["b", "old", "b", "\\u{202e}"], ["i", "new", "i", "\\u{2066}"]],
  ["from 🇪🇸 to here", "from 🇪🇪 to here", ["🇪🇸"], ["🇪🇪"]],
  ["office = fi ffl waffle;", "office = fi ffl muffin;", ["waffle"], ["muffin"]],
  ["throw the whole thing away", "nothing(here, is, shared);", [], []],
];
const shownLine = line => line.replaceAll("\u202e", "\\u{202e}").replaceAll("\u2066", "\\u{2066}");
// A block of this file lies across the first two pages: rows 2,048 and 2,049.
const pagedLine = (number, word) => `item_${number} = "${number >= 4 && (number - 4) % 3 === 0 ? word : "same"}";`;
function prepareMarks({ git, write }) {
  const paged = word => Array.from({ length: 2400 }, (_, index) => `${pagedLine(index + 1, word)}\n`).join("");
  const notes = side => [...marked.flatMap((entry, index) => [entry[side], `// part ${index}`]),
    ...side === 0 ? ["total = price * count;"] : ["// rounding happens later", "total = price * quantity;"], "// end", ""].join("\n");
  write("notes.js", notes(0));
  write("paged.txt", paged("old"));
  git("add", "--all");
  git("commit", "--quiet", "-m", "notes");
  write("notes.js", notes(1));
  write("paged.txt", paged("new"));
  git("add", "--all");
}

// Where every character, line and table is, in the order they are shown.
function geometry(rows) {
  return rows.evaluateAll(nodes => nodes.map(node => {
    const box = element => { const { x, y, width, height } = element.getBoundingClientRect(); return [x, y, width, height]; };
    const cell = node.querySelector("[data-alone] .line-text");
    const walker = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
    const characters = [];
    for (let text = walker.nextNode(); text; text = walker.nextNode()) {
      let at = 0;
      for (const character of text.data) {
        const range = document.createRange();
        range.setStart(text, at);
        range.setEnd(text, at += character.length);
        const { x, y, width } = range.getBoundingClientRect();
        characters.push([character, x, y, width]);
      }
    }
    return { row: box(node), cell: box(cell), table: node.closest(".diff-rows").scrollWidth, characters };
  }));
}

// The lowest contrast of the text of a mark with its own background.
function contrast(marks) {
  return marks.evaluateAll(nodes => Math.min(...nodes.map(node => {
    const luminance = color => color.match(/[\d.]+/g).slice(0, 3).map(value => value / 255)
      .map(value => value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4)
      .reduce((sum, value, index) => sum + value * [0.2126, 0.7152, 0.0722][index], 0);
    const style = getComputedStyle(node);
    // A transparent background would make this measure the wrong color.
    const line = node.closest(".diff-row, code.line-text.addition, code.line-text.deletion") ?? node.parentElement;
    if (!/^rgb\(/.test(style.backgroundColor) || style.backgroundColor === getComputedStyle(line).backgroundColor) return 0;
    const [low, high] = [luminance(style.color), luminance(style.backgroundColor)].sort((a, b) => a - b);
    return (high + 0.05) / (low + 0.05);
  })));
}

async function marksComparison({ page, frame, engine }) {
  await listed(frame, ["notes.js|Modified", "paged.txt|Modified"]);
  await selectFile(frame, "notes.js");
  await unified(frame);
  const rows = frame.locator(".diff-row");
  const shown = () => rows.evaluateAll(nodes => nodes.filter(node => !node.classList.contains("context")).map(node => [
    node.classList.contains("deletion") ? "-" : "+",
    node.querySelector("[data-alone] .line-text").textContent,
    [...node.querySelectorAll("[data-alone] .line-text .mark")].map(mark => mark.textContent),
  ]));
  const expected = [
    ...marked.flatMap(([old, next, oldMarks, newMarks]) => [["-", shownLine(old), oldMarks], ["+", shownLine(next), newMarks]]),
    ["-", "total = price * count;", ["count"]], ["+", "// rounding happens later", []], ["+", "total = price * quantity;", ["quantity"]],
  ];
  check(JSON.stringify(await shown()) === JSON.stringify(expected), "marked text, and complete lines");
  for (const [, text] of expected.slice(0, 4)) {
    check(await frame.getByRole("cell", { name: text.trim(), exact: true }).count() === 1, "a cell is named by its complete line");
  }
  check(await frame.locator(".line-text *:not(span.mark):not(span.hidden-char):not(span.tab):not(.line-ending):not(br)").count() === 0, "only mark elements in lines");
  const marks = frame.locator(".mark");
  check(await contrast(marks) >= 4.5, "contrast of text on a mark");
  if (visual && engine === "chromium") await capture(page, "marks", marksDirectory);
  if (visual && engine === "chromium") {
    await rows.last().evaluate(node => node.scrollIntoView({ block: "end" }));
    await capture(page, "marks-lower", marksDirectory);
    await rows.first().evaluate(node => node.closest(".file-detail").scrollTo(0, 0));
  }
  await page.emulateMedia({ forcedColors: "active" });
  const child = page.frames().find(candidate => candidate !== page.mainFrame());
  // Not every engine can emulate forced colors.
  if (await child.evaluate(() => matchMedia("(forced-colors: active)").matches)) {
    check(await marks.evaluateAll(nodes => nodes.every(node => getComputedStyle(node).textDecorationLine === "underline")), "underlined in forced colors");
    if (visual && engine === "chromium") await capture(page, "marks-forced-colors", marksDirectory);
  }
  await page.emulateMedia({ forcedColors: "none" });

  // The same lines without the mark elements are the layout without marks.
  const withMarks = await geometry(rows);
  await rows.evaluateAll(nodes => {
    for (const node of nodes) {
      const cell = node.querySelector("[data-alone] .line-text");
      for (const mark of cell.querySelectorAll(".mark")) mark.replaceWith(...mark.childNodes);
      cell.normalize();
    }
  });
  check(await marks.count() === 0, "marks removed for the comparison");
  const without = await geometry(rows);
  check(withMarks.length === without.length, "same lines");
  for (const [index, row] of withMarks.entries()) {
    const other = without[index];
    check(JSON.stringify([row.row, row.cell, row.table]) === JSON.stringify([other.row, other.cell, other.table]), "same line positions and width");
    // Text in several elements is rounded to subpixels in another way.
    check(row.characters.length === other.characters.length && row.characters.every(([character, x, y], at) =>
      character === other.characters[at][0] && Math.abs(x - other.characters[at][1]) < 1 && Math.abs(y - other.characters[at][2]) < 1), "no character moves");
  }

  await selectFile(frame, "paged.txt");
  check(await rows.count() === 2048, "first page");
  const last = rows.nth(2047);
  check(await last.locator(".line-text").textContent() === pagedLine(1537, "old"), "a deletion ends the first page");
  check(await last.locator(".mark").count() === 0, "no marks while the block can continue");
  check((await rows.nth(2043).locator(".mark").textContent()) === "old", "complete blocks of the first page are marked");
  const before = await rows.nth(2043).evaluate(node => { node.scrollIntoView({ block: "center" }); return node.getBoundingClientRect().top; });
  await frame.locator(".show-more").click();
  await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
  await rows.nth(2048).waitFor();
  check((await last.locator(".mark").textContent()) === "old" && (await rows.nth(2048).locator(".mark").textContent()) === "new", "marked once the block is complete");
  check(await rows.nth(2043).evaluate(node => node.getBoundingClientRect().top) === before, "rows stay in place");
  if (visual && engine === "chromium") {
    await last.evaluate(node => node.scrollIntoView({ block: "center" }));
    await capture(page, "marks-across-pages", marksDirectory);
  }
}

const pageFiles = 700;
function generatedFile(number) {
  const path = Buffer.from(`src/module-${String(Math.ceil(number / 100)).padStart(2, "0")}/file-${String(number).padStart(4, "0")}.ts`).toString("hex");
  return { id: `f${number}`, change: "added", oldPath: null, oldMode: null, newPath: path, newMode: "100644", closed: null };
}

async function generatedBackend(page, total, listed, files) {
  const backend = { calls: [], hold: undefined, sentAt: {} };
  await page.route("**/api/rpc", async route => {
    const call = route.request().postDataJSON();
    backend.calls.push(call);
    let result;
    if (call.op === "session:read") {
      result = { comparison: "demo-a", generation: 1, scopes: ["session:read", "diff:read"] };
    } else if (call.op === "diff:manifest") {
      let count = listed ? Math.min(pageFiles, total - call.after) : 0;
      // Long paths are sent in as many pages as the limit of a response needs.
      for (let size = 0, index = 0; files && index < count; index++) {
        size += files[call.after + index].newPath.length + 200;
        if (size > 200000) count = index;
      }
      result = { id: "demo-a", text: "Generated comparison", generation: 1, listed, total, after: call.after,
        files: files ? files.slice(call.after, call.after + count) : Array.from({ length: count }, (_, index) => generatedFile(call.after + index + 1)) };
    } else {
      result = { id: "demo-a", generation: 1, fileId: call.fileId, detail: { kind: "text", total: 1, after: 0, outline: null, rest: 0, hunks: [{ oldStart: 0, oldCount: 0, newStart: 1, newCount: 1, continues: false,
        rows: [{ kind: "addition", old: null, new: 1, text: `generated line for ${call.fileId}`, ending: "lf", cut: null }] }] } };
    }
    await backend.hold?.(call);
    backend.sentAt[`${call.op}:${call.after ?? call.fileId ?? ""}`] = Date.now();
    await route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ v: 11, id: call.id, result }) });
  });
  return backend;
}

// US-041: unchanged lines. `story.txt` has gaps of 37, 45, 566 and 12 lines. One
// line is replaced by two, so the numbers of the sides differ below it.
const storyLine = number => number === 60 ? hostile.line : `story ${number}`;
const storyFile = changes => Array.from({ length: 713 }, (_, index) => changes[index + 1] ?? storyLine(index + 1)).join("\n") + "\n";
const storyVersions = [storyFile({}), storyFile({ 41: "first change\nand one more", 93: "second change", 666: "third change", 698: "fourth change" })];
function prepareContext({ git, write }) {
  const functions = value => `const top = 1;\n${"far();\n".repeat(40)}function wide() {\n${Array.from({ length: 30 }, (_, index) => `  step(${index});\n`).join("")}  return ${value};\n}\n${"end();\n".repeat(30)}`;
  const long = extra => [...Array.from({ length: 200 }, (_, index) => `row ${index + 1}${index === 40 ? extra : ""}`), ...extra ? Array.from({ length: 2100 }, (_, index) => `more ${index + 1}`) : [], ...Array.from({ length: 30 }, (_, index) => `last ${index + 1}`)].join("\n") + "\n";
  // Four gaps of 500 lines use the whole allowance. The next one has 60.
  const changes = [504, 1011, 1518, 2025];
  const many = word => Array.from({ length: 2088 }, (_, index) => changes.includes(index + 1) ? word : `many ${index + 1}`).join("\n") + "\n";
  for (const version of [0, 1]) {
    write("story.txt", storyVersions[version]);
    write("shop.js", functions(version));
    write("long.txt", long(version ? " changed" : ""));
    write("many.txt", many(version ? "new" : "old"));
    git("add", "--all");
    if (version === 0) git("commit", "--quiet", "-m", "context");
  }
}
const contextFiles = ["long.txt|Modified", "many.txt|Modified", "shop.js|Modified", "story.txt|Modified"];
// Each row of hidden lines: their number, and its icons.
const gapsOf = frame => frame.locator(".gap-row").evaluateAll(nodes => nodes.map(node => [node.title, ...[...node.querySelectorAll(".gap-button")].map(button => {
  const [, lines, edge] = /^Show (\d+) more unchanged lines (above|below) /.exec(button.getAttribute("aria-label")) ?? [];
  return lines ? `${edge === "above" ? "↑" : "↓"}${lines}` : "all";
})].join("|")));
// A button by its name. The number of hidden lines can be left out.
const buttonIn = frame => name => frame.getByRole("button", { name: /^Show \d+ more /.test(name) ? new RegExp(`^${name}, [0-9,]+ hidden$`) : name, exact: true });
const focusedOn = frame => frame.locator("body").evaluate(() => { const node = document.activeElement; return node.getAttribute("aria-label") ?? (node.matches(".gap-row") ? "gap" : node.querySelector(".new-number")?.textContent ?? node.id); });
const scrollTo = (frame, selector, number, below) => frame.locator(".file-detail").evaluate((node, [selector, number, below]) => {
  const row = [...node.querySelectorAll(selector)].find(row => row.closest("[data-alone]") && (number === null || row.querySelector(".new-number")?.textContent === String(number)));
  node.scrollTop += row.getBoundingClientRect().top - node.getBoundingClientRect().top - 44 - below;
}, [selector, number, below]);
const rowTop = (frame, number) => frame.locator(".diff-row, .split-row").evaluateAll((nodes, number) => nodes.find(node => node.querySelector(".new-number")?.textContent === String(number))?.getBoundingClientRect().top, number);

async function contextComparison({ page, frame, engine }) {
  const calls = [];
  page.on("request", request => { if (request.method() === "POST" && request.url().endsWith("/api/rpc")) calls.push(request.postDataJSON()); });
  const shot = name => visual && engine === "chromium" ? capture(page, name, contextDirectory) : undefined;
  const same = (actual, expected, name) => check(JSON.stringify(actual) === JSON.stringify(expected), name);
  const status = text => frame.locator("#status").filter({ hasText: text }).waitFor();
  const rows = frame.locator(".diff-row, .split-row");
  const button = buttonIn(frame);
  await listed(frame, contextFiles);

  for (const split of [true, false]) {
    const view = split ? "side-by-side" : "unified";
    await selectFile(frame, "story.txt");
    await button(split ? "Side by side" : "Unified").click();
    const whole = ["37 unchanged lines|↑20", "45 unchanged lines|↓20|↑20", "566 unchanged lines|↓100|↑100", "25 unchanged lines|↓20|↑20", "12 unchanged lines|all"];
    same(await gapsOf(frame), whole, "the gaps and their buttons");
    if (split) check(await fits(frame), "gap rows fit");
    await shot(`${view}-gap`);

    // Above the first change, with the keyboard. The row of the gap is the first
    // thing in view, so it stays and the new lines appear below it.
    await scrollTo(frame, ".diff-row, .split-row", 38, 34);
    const gapTop = () => frame.locator(".gap-row").first().evaluate(node => node.getBoundingClientRect().top);
    let top = await gapTop();
    await button("Show 20 more unchanged lines above line 38").evaluate(node => node.focus({ preventScroll: true }));
    await page.keyboard.press("Enter");
    await status("Showing 20 unchanged lines, 18 to 37");
    const sent = calls.findLast(call => call.op === "context:read");
    same({ ...sent, id: 0, resource: "" }, { v: 11, id: 0, op: "context:read", resource: "", generation: split ? 1 : 2, fileId: sent.fileId, open: false, start: 18, count: 20, edge: "end" }, "one exact request");
    same((await gapsOf(frame))[0], "17 unchanged lines|all", "a shorter gap");
    check(await focusedOn(frame) === "Show all 17 unchanged lines, 1 to 17", "focus on another button of the gap");
    check(await scrollerTop(frame) > 0 && Math.abs(await gapTop() - top) < 1, `the row of the gap stays: ${await scrollerTop(frame)}, ${top} and ${await gapTop()}`);

    // The last lines above the change: lines before the visible part.
    await scrollTo(frame, ".diff-row, .split-row", 25, 0);
    top = await rowTop(frame, 25);
    await button("Show all 17 unchanged lines, 1 to 17").evaluate(node => node.click());
    await status("Showing 17 unchanged lines, 1 to 17");
    check(Math.abs(await rowTop(frame, 25) - top) < 1, "lines above the visible part do not move it");
    check(await focusedOn(frame) === "1", "focus on the first new line of a closed gap");
    same((await gapsOf(frame)).length, 4, "a closed gap has no row");

    // Between two changes, from both ends, then the rest.
    await scrollTo(frame, "[data-gap='46']", null, 100);
    top = await rowTop(frame, 45);
    await button("Show 20 more unchanged lines below line 45").click();
    await status("Showing 20 unchanged lines, 46 to 65");
    check(Math.abs(await rowTop(frame, 45) - top) < 1, "the line above the button stays");
    check(await frame.locator(".line-text", { hasText: shownLine(hostile.line) }).first().isVisible() && await frame.locator(".line-text img").count() === 0, "hostile text is text");
    await button("Show 20 more unchanged lines above line 91").click();
    await status("Showing 20 unchanged lines, 71 to 90");
    same((await gapsOf(frame))[0], "5 unchanged lines|all", "shown from both ends");
    await scrollTo(frame, "[data-gap='46']", null, 200);
    await shot(`${view}-partly-shown`);
    top = await rowTop(frame, 65);
    await button("Show all 5 unchanged lines, 66 to 70").press("Space");
    await status("Showing 5 unchanged lines, 66 to 70");
    check(await focusedOn(frame) === "66" && Math.abs(await rowTop(frame, 65) - top) < 1, "focus on the first new line, in its place");
    await shot(`${view}-closed-gap`);

    // More than 500 lines, and the last gap.
    await button("Show 100 more unchanged lines below line 97").click();
    await status("Showing 100 unchanged lines, 98 to 197");
    same((await gapsOf(frame))[0], "466 unchanged lines|↓20|↑20", "a smaller gap has other buttons");
    await button("Show all 12 unchanged lines, 703 to 714").click();
    await status("Showing 12 unchanged lines, 703 to 714");
    await button("Show all unchanged lines of story.txt").click();
    await status(/^Showing 491 unchanged lines$/);
    same(await gapsOf(frame), [], "every gap is closed");
    for (const [side, version] of [["old", 0], ["new", 1]]) {
      const wanted = storyVersions[version].trimEnd().split("\n").map((line, index) => `${index + 1} ${shownLine(line)}`);
      same(await sideLines(rows, side), wanted, `the complete ${side} file, once and in order`);
    }

    // The other view shows the same lines, without a request.
    const requests = calls.length;
    await button(split ? "Unified" : "Side by side").click();
    same([await gapsOf(frame), calls.length], [[], requests], "the other view keeps the lines");
    await button(split ? "Side by side" : "Unified").click();

    // Copied code is the file itself.
    const cell = text => frame.locator(`code.line-text${split ? "[data-side=new]" : ""}`).filter({ hasText: text }).first();
    const copied = await dragged(page, frame, cell(/^story 86$/), cell(/^story 98$/));
    const wanted = storyVersions[1].split("\n").slice(86, 99);
    if (split) same(copied, wanted.join("\n"), "copied code across shown lines");
    else check(["story 86", "story 89", "second change", "story 98"].every(text => copied.includes(text)) && !copied.includes("unchanged"), "copied unified code across shown lines");
    await frame.locator("body").evaluate(() => getSelection().removeAllRanges());

    // Another file does not hide them, and a refresh does.
    await selectFile(frame, "shop.js");
    await selectFile(frame, "story.txt");
    same(await gapsOf(frame), [], "a file keeps its lines");
    await refreshed(frame);
    await fileShown(frame, fileButton(frame, "story.txt"));
    same(await gapsOf(frame), whole, "a file starts closed after a refresh");
  }

  // Copied code beside a gap has nothing of its row.
  const unifiedCell = text => frame.locator(".diff-row code.line-text").filter({ hasText: text }).first();
  const beside = await dragged(page, frame, unifiedCell(/^story 42$/), unifiedCell(/^story 94$/));
  check(beside.includes("story 44") && beside.includes("second change") && !/unchanged|Show/.test(beside), "a gap is not copied");
  await frame.locator("body").evaluate(() => getSelection().removeAllRanges());

  // When the first line of a function is shown, the list leads to it.
  await selectFile(frame, "shop.js");
  for (const split of [true, false]) {
    await button(split ? "Side by side" : "Unified").click();
    if (split) {
      await button("Show 20 more unchanged lines above line 70").click();
      await status("Showing 20 unchanged lines, 50 to 69");
      await button("Show 20 more unchanged lines above line 50").click();
      await status("Showing 20 unchanged lines, 30 to 49");
    }
    await frame.locator("button.function-entry").press("Enter");
    check(await focusedOn(frame) === "42" && await frame.locator(".diff-row:focus, .split-row:focus").evaluate(node => Math.abs(node.getBoundingClientRect().top - node.closest(".file-detail").querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom) <= 1), "the jump leads to the first line");
  }

  // The next page keeps shown lines. There is no gap after the last loaded row.
  await selectFile(frame, "long.txt");
  same(await gapsOf(frame), ["37 unchanged lines|↑20", "153 unchanged lines|↓20|↑20"], "gaps of the first page");
  await button("Show 20 more unchanged lines below line 44").click();
  await status("Showing 20 unchanged lines, 45 to 64");
  await frame.locator(".show-more").scrollIntoViewIfNeeded();
  const scrolled = await scrollerTop(frame);
  await frame.locator(".show-more").click();
  await frame.locator(".show-more").waitFor({ state: "detached" });
  same(await gapsOf(frame), ["37 unchanged lines|↑20", "133 unchanged lines|↓20|↑20", "27 unchanged lines|↓20"], "shown lines stay with the next page");
  check(await scrollerTop(frame) === scrolled, "the next page moves nothing");
  await button("Show 20 more unchanged lines below line 2,303").click();
  await status("Showing 20 unchanged lines, 2,304 to 2,323");
  await button("Show all 7 unchanged lines, 2,324 to 2,330").click();
  await status("Showing 7 unchanged lines, 2,324 to 2,330");

  // A refresh drops them.
  await frame.locator("#refresh").click();
  await status("Comparison refreshed");
  await rows.first().waitFor();
  same((await gapsOf(frame))[1], "153 unchanged lines|↓20|↑20", "a refresh starts again");

  // Lines that cannot be shown.
  await selectFile(frame, "story.txt");
  await page.route("**/api/rpc", async route => {
    const call = route.request().postDataJSON();
    if (call.op !== "context:read") return route.fallback();
    await route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ v: 11, id: call.id, result: {
      id: call.resource, generation: call.generation, fileId: call.fileId, start: call.start, context: { kind: "unavailable", reason: "limit" } } }) });
  });
  const shownRows = await rows.count();
  await button("Show 20 more unchanged lines above line 38").click();
  await status("The unchanged lines cannot be shown");
  check(await rows.count() === shownRows && await focusedOn(frame) === "gap", "the diff stays, and the row has the focus");
  check((await frame.locator(".gap-row").first().textContent()).includes("cannot be shown") && await frame.locator(".gap-row").first().locator("button").count() === 0, "the row says so");
  await frame.locator(".file-detail").evaluate(node => node.scrollTo(0, 0));
  await shot("unavailable");

  // A narrow window, where a problem is seen over the lower edge. Side by side
  // needs more than 640 pixels.
  await page.setViewportSize({ width: 600, height: 720 });
  await seenAsStrip(frame, "lines that cannot be shown are seen");
  for (const [width, split] of [[600, false], [641, true]]) {
    await page.setViewportSize({ width, height: 720 });
    if (split) await button("Side by side").click();
    await scrollTo(frame, "[data-gap='46']", null, 200);
    check(await frame.locator("body").evaluate(() => document.documentElement.scrollWidth <= innerWidth) && await frame.locator(".gap-row button").evaluateAll(nodes => nodes.every(node => { const box = node.getBoundingClientRect(); return box.left >= 0 && box.right <= innerWidth; })), "every button is in a narrow window");
    await shot(`${split ? "side-by-side" : "unified"}-${width}`);
  }
}
const scrollerTop = frame => frame.locator(".file-detail").evaluate(node => node.scrollTop);

// The real limit: four gaps use the allowance, then every button waits. Nothing
// is sent meanwhile, and the buttons work again without a new page.
async function contextWait({ page, frame, engine }) {
  const calls = [];
  page.on("request", request => { if (request.method() === "POST" && request.url().endsWith("/api/rpc")) calls.push(request.postDataJSON().op); });
  await selectFile(frame, "many.txt");
  const last = frame.getByRole("button", { name: "Show all unchanged lines of many.txt" });
  await last.click();
  await frame.locator("#status").filter({ hasText: /^Showing 2,000 unchanged lines. Wait \d+ seconds to show more$/ }).waitFor();
  same(await gapsOf(frame), ["60 unchanged lines|↓20"], "the lines that arrived stay");
  const seconds = Number(/Wait (\d+)/.exec(await frame.locator("#status").textContent())[1]);
  const started = Date.now();
  check(seconds >= 5 && seconds <= 12, "the time that the lines need");
  const disabled = () => frame.locator(".gap-button, .expand").evaluateAll(nodes => nodes.length > 0 && nodes.every(node => node.getAttribute("aria-disabled") === "true"));
  check(await disabled() && await last.evaluate(node => document.activeElement === node), "every button is disabled, and the focus stays");
  // US-069: a wait is seen on a small screen.
  await page.setViewportSize(phone);
  await seenAsStrip(frame, "a wait is seen");
  await page.setViewportSize({ width: 1280, height: 720 });
  if (visual && engine === "chromium") { await frame.locator(".gap-row").scrollIntoViewIfNeeded(); await capture(page, "wait", contextDirectory); }
  const sent = calls.filter(op => op === "context:read").length;
  await last.press("Enter");
  await selectFile(frame, "story.txt");
  check(await disabled(), "the wait holds for every file");
  await frame.locator(".gap-button").first().press("Enter");
  await frame.locator("#refresh").click();
  await frame.locator("#status").filter({ hasText: "Comparison refreshed" }).waitFor();
  await frame.locator(".gap-button").first().waitFor();
  check(await disabled(), "a refresh does not end the wait");
  await frame.locator(".gap-button").first().press("Enter");
  check(calls.filter(op => op === "context:read").length === sent, "nothing is sent during the wait");
  await frame.locator(".gap-button[aria-disabled=false]").first().waitFor({ timeout: 15000 });
  check(Date.now() - started >= seconds * 1000 - 500, "the buttons wait long enough");
  await frame.getByRole("button", { name: "Show all 12 unchanged lines, 703 to 714" }).click();
  await frame.locator("#status").filter({ hasText: "Showing 12 unchanged lines, 703 to 714" }).waitFor();
  await page.setViewportSize(phone);
  check(!(await statusState(frame)).seen, "lines that arrived are not announced on a small screen");
  check(await page.locator("#status").textContent() === "Session connected", "the session goes on");
}

// US-053: small rows of hidden lines, and all lines of one function. All code is
// invented. `several` begins in the middle of the first gap and has three changes,
// the hidden lines of `betweenName` are one whole gap, and `far` hides more lines
// than one request may ask for.
const betweenName = `between_${"two_changes_".repeat(12)}end`;
const wholeBody = (name, count, changes, version) => [`function ${name}(input) {`, ...Array.from({ length: count }, (_, index) => `  ${name.slice(0, 7)}_step(${index + 1}${changes.includes(index + 1) ? `, ${version}` : ""});`), "}", ""];
const wholeRest = (word, count) => [...Array.from({ length: count }, (_, index) => `${word}(${index + 1});`), ""];
const wholeFile = version => [
  ...wholeRest("top", 40),
  ...wholeBody("several", 130, [30, 60, 100], version),
  ...wholeRest("middle", 30),
  ...wholeBody(betweenName, 50, [1, 50], version),
  ...wholeRest("near", 12),
  ...version === 1 ? wholeBody("removed", 5, [], version) : [],
  ...wholeRest("later", 30),
  ...version === 2 ? wholeBody("added", 6, [], version) : [],
  ...wholeRest("then", 30),
  ...wholeBody("far", 620, [618], version),
  ...wholeRest("last", 30),
].join("\n") + "\n";
const partFile = (part, version) => [1, 2, 3].flatMap(number => [...wholeRest(`rest_${number}`, 25), ...wholeBody(`part_${part}_${number}`, 60, [28, 55], version)]).join("\n") + "\n";
function prepareWhole({ git, write }) {
  for (const version of [1, 2]) {
    write("whole.js", wholeFile(version));
    for (let part = 1; part <= 9; part++) write(`part-${part}.js`, partFile(part, version));
    git("add", "--all");
    if (version === 1) git("commit", "--quiet", "-m", "whole");
  }
}

const wholeFunctions = split => async ({ page, frame, engine }) => {
  const view = split ? "side-by-side" : "unified";
  // With a selector, that row is in view at both sizes.
  const shot = async (name, selector) => {
    if (!visual || engine !== "chromium") return;
    for (const width of [1280, 600]) {
      await page.setViewportSize({ width, height: 720 });
      if (selector) await scrollTo(frame, selector, null, 120);
      // Chromium can draw the parts that stay at the left one frame after a jump.
      await frame.locator("body").evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      await capture(page, `${name}-${view}-${width}`, wholeDirectory);
    }
    await page.setViewportSize({ width: 1280, height: 720 });
  };
  const requests = await panelRequests(page);
  const reads = () => requests.calls.filter(call => call.op === "context:read").map(call => [call.start, call.count]);
  const button = buttonIn(frame);
  const wholeOf = name => button(`Show whole function ${name}()`);
  const status = text => frame.locator("#status").filter({ hasText: text }).waitFor();
  const rows = frame.locator(".diff-row, .split-row");
  const files = [1, 2].map(version => wholeFile(version).split("\n").slice(0, -1));
  const lineOf = text => files[1].indexOf(text) + 1;
  const numbers = lines => lines.map(line => Number(line.split(" ", 1)[0]));
  const range = (first, last) => Array.from({ length: last - first + 1 }, (_, index) => first + index);
  // The lines on the screen are these lines of the file, and no others.
  const exactly = async (wanted, name) => same(await sideLines(rows, "new"), [...new Set(wanted)].sort((a, b) => a - b).map(number => `${number} ${files[1][number - 1]}`), name);
  const visible = async () => numbers(await sideLines(rows, "new"));
  const first = name => lineOf(`function ${name}(input) {`);
  const last = name => first(name) + files[1].slice(first(name) - 1).indexOf("}");
  const top = selector => frame.locator(selector).first().evaluate(node => node.getBoundingClientRect().top);
  const focused = () => frame.locator("body").evaluate(() => { const node = document.activeElement; return node.getAttribute("aria-label") ?? (node.matches(".diff-row, .split-row") ? node.querySelector(".new-number").textContent : node.className); });
  const noLabel = async () => {
    check(!/Added|Removed|Modified/.test(await frame.locator(".diff-rows").evaluate(node => [node.textContent, ...[...node.querySelectorAll("[title], [aria-label]")].map(part => `${part.title} ${part.getAttribute("aria-label")}`)].join())), "no label in the code");
    same(await frame.locator(".function-label").allTextContents(), ["Modified", "Modified", "Removed", "Added", "Modified", "Other"], "the labels of the list");
  };
  // Where the list leads: a row of hidden lines with a name, or a line.
  const leads = async names => {
    const found = [];
    for (let index = 0; index < 5; index++) {
      await frame.locator("button.function-entry").nth(index).press("Enter");
      found.push(await frame.locator("body").evaluate(() => {
        const node = document.activeElement;
        return node.matches(".gap-row") ? `row ${node.querySelector(".function-name").textContent}` : [...node.querySelectorAll(".line-text")].map(cell => cell.textContent).find(Boolean);
      }));
    }
    same(found, names, "where the list leads");
  };

  await selectFile(frame, "whole.js");
  await button(split ? "Side by side" : "Unified").click();
  await noLabel();
  const start = await visible();
  await exactly(start, "the lines of the file");

  // The rows: one line, icons as wide as the columns, and the number in the title.
  const gaps = await frame.locator(".gap-row").evaluateAll(nodes => nodes.map(node => {
    const style = getComputedStyle(node);
    return { title: node.title, text: node.textContent, height: node.getBoundingClientRect().height, icons: node.querySelector(".gap-buttons").getBoundingClientRect().width, lines: style.borderTopWidth + style.borderBottomWidth };
  }));
  check(gaps.length === 9 && gaps.every(gap => gap.height === 28 && gap.lines === "0px0px" && !/\d/.test(gap.text) && /^[\d,]+ unchanged lines$/.test(gap.title)), `the rows: ${JSON.stringify(gaps)}`);
  const columns = await frame.locator(split ? ".split-row" : ".diff-row").first().evaluate((node, split) => {
    const parts = [...node.querySelectorAll(".old-number, .new-number, .line-mark")].slice(0, split ? 2 : 3);
    return parts.at(-1).getBoundingClientRect().right - node.getBoundingClientRect().left;
  }, split);
  check(gaps.every(gap => Math.abs(gap.icons - columns) <= 1) && columns === (split ? 66 : 110), `the icons are as wide as the columns: ${gaps[0].icons} and ${columns}`);
  const names = await frame.locator(".gap-row button").evaluateAll(nodes => nodes.map(node => [node.getAttribute("aria-label"), node.title]));
  check(names.every(([name, title]) => name === title) && names.some(([name]) => /^Show 20 more unchanged lines above line 69, 68 hidden$/.test(name)), `the names of the buttons: ${names[0]}`);
  same(await button("Show all unchanged lines of whole.js").getAttribute("title"), "Show all unchanged lines of whole.js", "the button of the file");

  // With forced colors the icons can be seen.
  await page.emulateMedia({ forcedColors: "active" });
  check(await frame.locator(".gap-button, .expand").evaluateAll(nodes => nodes.every(node => {
    const icon = node.querySelector("svg"), box = icon.getBoundingClientRect();
    let back = node;
    while (getComputedStyle(back).backgroundColor === "rgba(0, 0, 0, 0)") back = back.parentElement;
    return box.width === 16 && box.height === 16 && getComputedStyle(icon).stroke !== getComputedStyle(back).backgroundColor;
  })), "the icons with forced colors");
  await shot("forced-colors", ".gap-row");
  await page.emulateMedia({ forcedColors: "none" });

  // Each kind of row.
  await shot("first-gap", ".gap-row");
  await shot("between-changes", `[data-gap="${first("several") + 34}"]`);
  await shot("few-lines", ".gap-row[title^='9 ']");
  const cut = await frame.locator(".gap-name").filter({ hasText: betweenName }).first().evaluate(node => [node.title, node.scrollWidth > node.clientWidth]);
  same(cut, [`${betweenName}()`, true], "a long name is cut, and its title is complete");
  await shot("long-name", `[data-gap="${first(betweenName) + 5}"]`);
  await leads([`row several()`, `function ${betweenName}(input) {`, "function removed(input) {", "function added(input) {", "row far()"]);

  // Copied code has neither names nor buttons.
  const cell = text => frame.locator(`code.line-text${split ? "[data-side=new]" : ""}`).filter({ hasText: text }).first();
  const copied = await dragged(page, frame, cell(/several_step\(33\)/), cell(/several_step\(57\)/));
  check(copied.includes("several_step(33)") && copied.includes("several_step(57)") && copied.split("\n").every(line => /^ {2}several_step\(\d+\);$/.test(line)), `copied code across a row: ${JSON.stringify(copied)}`);
  await frame.locator("body").evaluate(() => getSelection().removeAllRanges());

  // One function in several gaps, with the keyboard. Its replies come one by one,
  // and the row keeps its place after each.
  await scrollTo(frame, ".gap-row", null, 120);
  const place = await top(".gap-row");
  const second = gate(call => call.op === "context:read" && call.start !== lineOf("function several(input) {"));
  requests.delay = second.hold;
  requests.calls.length = 0;
  await wholeOf("several").first().evaluate(node => node.focus({ preventScroll: true }));
  await page.keyboard.press("Enter");
  await within(second.waiting, 8000);
  await rows.filter({ hasText: "function several(input) {" }).first().waitFor();
  check(Math.abs(await top(".gap-row") - place) < 1, "the row stays after the first reply");
  check(await frame.locator(".gap-button, .whole-function, .expand").evaluateAll(nodes => nodes.every(node => node.getAttribute("aria-disabled") === "true")), "the buttons wait until the last reply");
  same(await frame.locator("#status").textContent(), "Reading unchanged lines…", "the status meanwhile");
  second.release();
  requests.delay = undefined;
  await status(/^Showing \d+ unchanged lines$/);
  const several = [...start, ...range(first("several"), last("several"))];
  await exactly(several, "exactly the lines of the function");
  same(await frame.locator("#status").textContent(), `Showing ${new Set(several).size - start.length} unchanged lines`, "the number of new lines");
  same(reads().length, 4, "one request for each gap");
  check(Math.abs(await top(".gap-row") - place) < 1, "the row stays after the last reply");
  check((await frame.locator(".gap-row").first().evaluate(node => node.nextElementSibling.textContent)).includes("function several(input) {"), "the function follows the row");
  check(await wholeOf("several").count() === 0, "nothing of the function is hidden");
  same(await focused(), "Show 20 more unchanged lines above line 42, 41 hidden", "focus on a button of the same row");
  await shot("whole-function");

  // One whole gap. Its row goes away.
  requests.calls.length = 0;
  const [gapStart] = range(first(betweenName), last(betweenName)).filter(number => !start.includes(number));
  // US-055: the row above its first change names it too. The second row is the
  // one that hides the lines.
  same(await wholeOf(betweenName).count(), 2, "both rows above its changes offer it");
  await wholeOf(betweenName).nth(1).press("Space");
  await status(/^Showing \d+ unchanged lines$/);
  const between = [...several, ...range(first(betweenName), last(betweenName))];
  await exactly(between, "exactly the lines of the second function");
  same([reads().length, await focused()], [1, String(gapStart)], "one request, and focus on the first new line");

  // More lines than one request may ask for.
  requests.calls.length = 0;
  await wholeOf("far").first().evaluate(node => { node.focus({ preventScroll: true }); node.click(); });
  await status(/^Showing 6\d\d unchanged lines$/);
  await exactly([...between, ...range(first("far"), last("far"))], "exactly the lines of the last function");
  check(reads().length === 2 && reads().every(([, count]) => count <= 500), `two requests: ${JSON.stringify(reads())}`);
  await leads(["row several()", `function ${betweenName}(input) {`, "function removed(input) {", "function added(input) {", "row far()"]);

  // The rest of the file. Its button goes away, and the focus goes to the code.
  const expand = button("Show all unchanged lines of whole.js");
  await expand.press("Enter");
  await status(/^Showing \d+ unchanged lines$/);
  for (const [side, lines] of [["old", files[0]], ["new", files[1]]]) same(await sideLines(rows, side), lines.map((line, index) => `${index + 1} ${line}`), `the complete ${side} file`);
  check(await frame.locator(".gap-row").count() === 0 && await expand.count() === 0, "nothing is hidden");
  same(await focused(), "detail-content", "focus in the card");
  await noLabel();
  await leads(["function several(input) {", `function ${betweenName}(input) {`, "function removed(input) {", "function added(input) {", "function far(input) {"]);
  await shot("whole-file");

  // A refresh during a span ends it with the reply under way.
  await selectFile(frame, "part-1.js");
  const held = gate(call => call.op === "context:read");
  requests.delay = held.hold;
  requests.calls.length = 0;
  await button("Show all unchanged lines of part-1.js").click();
  await within(held.waiting, 8000);
  await frame.locator("#refresh").click();
  held.release();
  requests.delay = undefined;
  await status("Comparison refreshed");
  same(requests.calls.slice(0, 2).map(call => call.op), ["context:read", "diff:refresh"], "the refresh is next");

  // A wait after the first lines of a function. Its reply is made here, the real
  // limit has its own test. Asked again, the same button shows the rest.
  await selectFile(frame, "part-1.js");
  const seconds = visual ? 10 : 2;
  const begun = await visible();
  let asked = 0;
  await page.route("**/api/rpc", async route => {
    const call = route.request().postDataJSON();
    if (call.op !== "context:read" || ++asked !== 2) return route.fallback();
    await route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ v: 11, id: call.id, result: {
      id: call.resource, generation: call.generation, fileId: call.fileId, start: call.start, context: { kind: "wait", seconds } } }) });
  });
  await wholeOf("part_1_1").first().click();
  await status(new RegExp(`^Showing 25 unchanged lines. Wait ${seconds} seconds to show more$`));
  check((await frame.locator(".gap-row").first().textContent()).includes(`Wait up to ${seconds} seconds`), "the row says it");
  await shot("wait", ".gap-row");
  await frame.locator("#status").filter({ hasText: "More unchanged lines can be shown again" }).waitFor({ timeout: 15000 });
  check(asked === 2, "nothing is asked again without a person");
  await wholeOf("part_1_1").first().click();
  await status(/^Showing 23 unchanged lines$/);
  same(await visible(), [...new Set([...begun, ...range(27, 88)])].sort((a, b) => a - b), "exactly the lines of the function after a wait");

  // A line of which less than 2 pixels can be seen stays too. Only WebKit has rows
  // with a part of a pixel, so the others may have no such place.
  await selectFile(frame, "whole.js");
  const between1And2 = await frame.locator(".file-detail").evaluate(async node => {
    const rows = [...node.querySelectorAll("[data-alone] :is(.diff-row, .split-row)")];
    const edge = () => node.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom;
    for (const row of rows.slice(0, 200)) {
      node.scrollTop += row.getBoundingClientRect().bottom - edge() - 1.5;
      const left = row.getBoundingClientRect().bottom - edge();
      if (left > 1.05 && left < 1.95) { row.dataset.watched = ""; await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))); return true; }
    }
    return false;
  });
  if (engine === "webkit") check(between1And2, "a line with less than 2 pixels");
  if (between1And2) {
    const line = await top("[data-watched]");
    await frame.locator(".gap-button").last().evaluate(node => node.click());
    await status(/^Showing 20 unchanged lines, /);
    check(Math.abs(await top("[data-watched]") - line) < 0.5, `it stays: ${line} and ${await top("[data-watched]")}`);
  }
  await connected(page, "whole functions");
};

// Holds the first matching response until released.
function gate(matches) {
  let release;
  let reached;
  const opened = new Promise(resolve => { release = resolve; });
  const waiting = new Promise(resolve => { reached = resolve; });
  return { waiting, release, hold: call => { if (matches(call)) { reached(); return opened; } } };
}

async function largeList(page, launch, engine) {
  const backend = await generatedBackend(page, 2000, true);
  const last = gate(call => call.op === "diff:manifest" && call.after === 2 * pageFiles);
  backend.hold = last.hold;
  await showAlone(page);
  await page.goto(launch, { waitUntil: "domcontentloaded" });
  const frame = aloneIn(page.frameLocator("iframe"));
  await within(last.waiting, 8000);
  await frame.locator("#status").filter({ hasText: "Reading changed files… 1,400 of 2,000" }).waitFor();
  check(await frame.locator(".file-button").count() === 0 && await frame.locator(".file-panel").count() === 0, "no partial list");
  check(await frame.locator("#read").isDisabled(), "read unavailable while paging");
  const child = page.frames().find(candidate => candidate !== page.mainFrame());
  await child.evaluate(() => {
    const observer = new MutationObserver(() => {
      if (!document.querySelector('[data-file-id="f2000"]')) return;
      observer.disconnect();
      requestAnimationFrame(() => setTimeout(() => { window.listShownAt = Date.now(); }));
    });
    observer.observe(document.body, { childList: true, subtree: true });
  });
  last.release();
  await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
  await child.waitForFunction(() => window.listShownAt);
  const listTime = await child.evaluate(() => window.listShownAt) - backend.sentAt[`diff:manifest:${2 * pageFiles}`];
  check(backend.calls.filter(call => call.op === "diff:manifest").map(call => call.after).join(",") === "0,700,1400", "pages requested in order");
  check(await frame.locator(".file-button").count() === 2000, "all files listed");
  check(await frame.locator(".file-panel h2 span").textContent() === "2000", "file count");

  const panel = frame.locator(".file-panel");
  const scrollTop = () => panel.evaluate(node => node.scrollTop);
  const focused = () => frame.locator("body").evaluate(() => document.activeElement?.getAttribute("data-file-id"));
  const button = id => frame.locator(`.file-button[data-file-id="${id}"]`);
  const shown = async id => {
    await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
    await frame.locator(".line-text").filter({ hasText: `generated line for ${id}` }).waitFor();
    check(await button(id).getAttribute("aria-current") === "true", "selection shown");
  };

  // Keyboard: focus and scroll position stay while the detail is read and shown.
  await button("f1500").focus();
  const before = await scrollTop();
  check(before > 0, "list scrolled");
  const detail = gate(call => call.op === "diff:detail" && call.fileId === "f1500");
  backend.hold = detail.hold;
  await page.keyboard.press("Enter");
  await within(detail.waiting, 8000);
  await frame.locator(".card .loading").waitFor();
  check(await frame.locator("#status").textContent() === "Comparison ready", "a file that loads does not change the status");
  check(await focused() === "f1500" && await scrollTop() === before, "focus and scroll kept while reading");
  detail.release();
  await shown("f1500");
  check(await focused() === "f1500" && await scrollTop() === before, "focus and scroll kept after reading");
  // WebKit on macOS moves focus to buttons with Option+Tab.
  const tab = engine === "webkit" && process.platform === "darwin" ? "Alt+Tab" : "Tab";
  await page.keyboard.press(tab);
  check(await frame.locator("body").evaluate(() => document.activeElement.textContent) === "module-16", "tab reaches the next folder");
  await page.keyboard.press(tab);
  check(await focused() === "f1501", "tab reaches the next file");
  await page.keyboard.press("Space");
  await shown("f1501");
  check(await focused() === "f1501", "focus kept after space");

  // Mouse: a click far down the list keeps the scroll position.
  await button("f2000").scrollIntoViewIfNeeded();
  const bottom = await scrollTop();
  await button("f2000").evaluate(node => {
    node.addEventListener("click", () => {
      const started = performance.now();
      const observer = new MutationObserver(() => {
        if (!document.querySelector("[data-alone] .line-text")?.textContent.includes("generated line for f2000")) return;
        observer.disconnect();
        requestAnimationFrame(() => setTimeout(() => { window.detailTime = performance.now() - started; }));
      });
      observer.observe(document.body, { childList: true, subtree: true, characterData: true });
    }, { once: true, capture: true });
  });
  await button("f2000").click();
  await shown("f2000");
  await child.waitForFunction(() => window.detailTime !== undefined);
  check(await scrollTop() === bottom, "scroll kept after click");
  if (engine === "chromium") {
    console.log(`  MEASURE last page to usable list ${listTime} ms; click to shown detail ${Math.round(await child.evaluate(() => window.detailTime))} ms`);
  }
  await button("f1").click();
  await shown("f1");
  if (visual && engine === "chromium") await capture(page, "list-2000", listDirectory);

  // Up to 640 pixels the count and the filter share a row, also with the
  // longest count.
  const filter = frame.getByRole("searchbox", { name: "Filter files", exact: true });
  await filter.fill("file-");
  await page.setViewportSize({ width: 640, height: 720 });
  await frame.getByRole("button", { name: "File list", exact: true }).click();
  for (const width of [640, 320]) {
    await page.setViewportSize({ width, height: 720 });
    const head = await listHead(frame);
    check(head.count === "2000 of 2000" && head.height <= 41 && head.oneRow && head.complete && head.field >= 100, `the head of 2,000 files at ${width}: ${JSON.stringify(head)}`);
  }
  await filter.fill("file-1999");
  check((await listHead(frame)).count === "1 of 2000" && await frame.locator(".file-button").count() === 1, "the filter works at 320 pixels");
  await page.setViewportSize({ width: 641, height: 720 });
  const wide = await listHead(frame);
  check(wide.height === 72 && !wide.oneRow && wide.margin === "72px", `two rows from 641 pixels: ${JSON.stringify(wide)}`);
}

async function unlistedList(page, launch, engine) {
  const backend = await generatedBackend(page, 2001, false);
  await page.goto(launch, { waitUntil: "domcontentloaded" });
  const frame = page.frameLocator("iframe");
  const ready = () => frame.locator("#status").filter({ hasText: "Changed files not listed" }).waitFor();
  await ready();
  const text = await frame.locator("#unlisted").textContent();
  check(text.includes("2,001 changed files") && text.includes("up to 2,000 changed files") && text.includes("2 MiB"), "total and limits shown");
  check(await frame.locator(".file-button").count() === 0 && !(await frame.locator("body").textContent()).includes("No change"), "not an empty comparison");
  check(await frame.locator(".list-button").count() === 0, "no button to hide a list that is not there");
  check(await frame.locator(".view-switch").count() === 0, "no view to choose without a list");
  check(await page.locator("#status").textContent() === "Session connected", "session stays connected");
  await page.setViewportSize({ width: 600, height: 720 });
  const bar = await phoneBar(frame);
  check(bar.oneRow && bar.height <= 48 && bar.small === 0 && !(await statusState(frame)).seen, `the header without a list at 600: ${JSON.stringify(bar)}`);
  await page.setViewportSize({ width: 1280, height: 720 });
  const state = await headerState(frame);
  check(state.complete && state.inside && state.separate && state.height <= 48, `the header without a list at 1280: ${JSON.stringify(state)}`);
  if (visual && engine === "chromium") await capture(page, "list-unlisted", listDirectory);
  await frame.locator("#read").click();
  await ready();
  check(backend.calls.map(call => call.op).join(",") === "session:read,diff:manifest,session:read,diff:manifest", "read again, no detail requested");
}

// US-044: the changed files as a tree. A small invented project.
const longName = "a-very-long-descriptive-name-of-a-fixture-that-does-not-fit-the-list.json";
const sessionLine = (number, word) => `    let value_${number} = allowance.take(${number}, "${word} words that are long enough to wrap in one side of the side by side view of a narrow window");`;
const sessionFile = word => Array.from({ length: 120 }, (_, index) => sessionLine(index + 1, index % 7 === 3 ? word : "plain")).join("\n") + "\n";
const changedPaths = [
  "Cargo.lock", "Cargo.toml", "README.md", "assets/logo.svg", "docs/guide.md", "docs/setup.md",
  "src/main.rs", "src/render/html/escape.rs", "src/render/html/page.rs", "src/session/allowance.rs", "src/session/clock.rs", "src/session/mod.rs",
  "src/session/tokens.rs", "src/store/index.rs", "src/store/journal.rs", `tests/fixtures/data/${longName}`, "tests/smoke.sh",
  "web/components/button.tsx", "web/components/tree/filter.tsx", "web/components/tree/list.tsx", "web/components/tree/row.tsx", "web/styles/base.css",
];
function prepareTree({ git, write, path }) {
  for (const name of changedPaths) write(name, name === "src/session/mod.rs" ? sessionFile("earlier") : "earlier\n");
  write("scripts/publish.sh", "publish the release\n".repeat(20));
  write("src/store/old_index.rs", "gone\n");
  git("add", "--all");
  git("commit", "--quiet", "-m", "tree");
  for (const name of changedPaths) write(name, name === "src/session/mod.rs" ? sessionFile("later") : "later\n");
  git("mv", "scripts/publish.sh", "scripts/release.sh");
  rmSync(join(path, "src/store/old_index.rs"));
  git("add", "--all");
}

// Every row of the list: its depth, its name, and `/` after a folder.
const treeOf = frame => frame.locator(".file-list li > button").evaluateAll(buttons => buttons.map(button => {
  const depth = Number(/depth-(\d)/.exec(button.className)[1]);
  const open = button.getAttribute("aria-expanded");
  return `${"  ".repeat(depth)}${button.querySelector(".folder-name, .file-name").textContent}${open === null ? "" : open === "true" ? "/" : "/ closed"}${button.classList.contains("marked") ? " marked" : ""}`;
}));
const projectTree = [
  "Cargo.lock", "Cargo.toml", "README.md", "assets/", "  logo.svg", "docs/", "  guide.md", "  setup.md", "scripts/", "  release.sh",
  "src/", "  main.rs", "  render/html/", "    escape.rs", "    page.rs", "  session/", "    allowance.rs", "    clock.rs", "    mod.rs", "    tokens.rs",
  "  store/", "    index.rs", "    journal.rs", "    old_index.rs", "tests/", "  fixtures/data/", `    ${longName}`, "  smoke.sh",
  "web/", "  components/", "    button.tsx", "    tree/", "      filter.tsx", "      list.tsx", "      row.tsx", "  styles/", "    base.css",
];
const folder = (frame, name) => frame.locator(".folder-button").filter({ has: frame.locator(".folder-name").getByText(name, { exact: true }) });
const same = (actual, expected, name) => check(JSON.stringify(actual) === JSON.stringify(expected), `${name}: ${JSON.stringify(actual)}`);

// The panel of the list and where its rows are.
const listState = frame => frame.locator(".workspace").evaluate(workspace => {
  const panel = workspace.querySelector(".file-panel"), detail = workspace.querySelector(".file-detail");
  const box = panel.getBoundingClientRect();
  return {
    width: Math.round(box.width), shown: box.width > 0 && box.height > 0, detailWidth: Math.round(detail.getBoundingClientRect().width),
    above: box.height > 0 && box.bottom <= detail.getBoundingClientRect().top + 0.5, window: innerWidth,
    sideways: panel.scrollWidth > panel.clientWidth,
    heights: [...new Set([...panel.querySelectorAll(".file-list li")].map(row => Math.round(row.getBoundingClientRect().height)))],
  };
});
// The count and the filter above the rows.
const listHead = frame => frame.locator(".file-head").evaluate(head => {
  const box = node => node.getBoundingClientRect();
  const title = head.querySelector("h2"), count = title.querySelector("span"), field = head.querySelector("input");
  return {
    height: Math.round(box(head).height), count: count.textContent, field: Math.round(box(field).width),
    oneRow: box(title).right <= box(field).left && box(title).top < box(field).bottom && box(field).top < box(title).bottom,
    complete: title.scrollWidth <= title.clientWidth && count.getClientRects().length === 1 && box(count).left >= box(head).left && box(field).right <= box(head).right,
    margin: getComputedStyle(head.closest(".file-panel").querySelector(".file-list button")).scrollMarginTop,
  };
});
// Whether the selected file, or the marked folder, is inside the visible part of the list.
const inView = frame => frame.locator(".file-panel").evaluate(panel => {
  const row = panel.querySelector(".file-button[aria-current=true], .folder-button.marked").getBoundingClientRect();
  return row.top >= panel.querySelector(".file-head").getBoundingClientRect().bottom - 0.5 && row.bottom <= panel.getBoundingClientRect().bottom + 0.5;
});

async function treeComparison({ page, frame, engine, repository: { git, write } }) {
  const capturing = visual && engine === "chromium";
  const shot = async name => {
    if (!capturing) return;
    for (const width of [1280, 600]) {
      await page.setViewportSize({ width, height: 720 });
      await capture(page, `${name}-${width}`, treeDirectory);
    }
    await page.setViewportSize({ width: 1280, height: 720 });
  };
  const calls = [];
  page.on("request", request => {
    if (request.method() === "POST" && new URL(request.url()).pathname === "/api/rpc") calls.push(request.postDataJSON());
  });
  const active = () => frame.locator("body").evaluate(() => document.activeElement.querySelector(".folder-name")?.textContent);
  const count = () => frame.locator(".file-panel h2 span").textContent();
  const filter = frame.getByRole("searchbox", { name: "Filter files", exact: true });
  const refresh = async () => {
    await frame.locator("#refresh").click();
    await frame.locator("#status").filter({ hasText: "Comparison refreshed" }).waitFor();
  };
  const heading = () => frame.locator(".file-path").textContent();

  same(await treeOf(frame), projectTree, "the tree");
  check(await count() === "24", `count ${await count()}`);
  const state = await listState(frame);
  same(state.heights, [28], "one line for each row");
  check(!state.sideways && state.width === 282, `the width at 1280: ${state.width}`);
  check(await frame.locator(".file-list li li").count() === 0, "one flat list");

  // Names, titles and labels.
  for (const [path, name] of [["src/session/mod.rs", "src/session/mod.rs, Modified"], ["Cargo.lock", "Cargo.lock, Modified, Lockfile"],
    ["scripts/release.sh", "scripts/release.sh, Renamed"], ["src/store/old_index.rs", "src/store/old_index.rs, Deleted"], [`tests/fixtures/data/${longName}`, `tests/fixtures/data/${longName}, Modified`]]) {
    const button = frame.getByRole("button", { name, exact: true });
    check(await button.count() === 1 && await button.getAttribute("title") === path, `the accessible name of ${path}`);
  }
  check(await frame.getByRole("button", { name: "Cargo.lock" }).locator(".file-label").textContent() === "Lockfile", "label shown");
  check(await frame.getByRole("button", { name: "Cargo.lock" }).locator(".file-indicator").textContent() === "M", "letter shown");
  check(await fileButton(frame, longName).locator(".file-name").evaluate(node => node.scrollWidth > node.clientWidth && getComputedStyle(node).textOverflow === "ellipsis"), "a long name is shortened");
  const indents = await frame.locator(".file-list li > button").evaluateAll(buttons => buttons.map(button => `${/depth-(\d)/.exec(button.className)[1]}:${getComputedStyle(button).paddingLeft}`));
  same([...new Set(indents)].sort(), ["0:8px", "1:20px", "2:32px", "3:44px"], "12 pixels for each level");
  await selectFile(frame, "src/session/mod.rs");
  await shot("project");

  // Keyboard and mouse.
  const session = folder(frame, "session");
  await session.press("Enter");
  check(await session.getAttribute("aria-expanded") === "false" && await fileButton(frame, "src/session/clock.rs").count() === 0 && await active() === "session", "closed with Enter, focus stays");
  check((await treeOf(frame)).includes("  session/ closed marked"), "the folder of the selected file is marked");
  check(await frame.getByRole("button", { name: "session, contains the selected file", exact: true }).count() === 1, "the mark has words");
  await session.press("Space");
  check(await session.getAttribute("aria-expanded") === "true" && await fileButton(frame, "src/session/clock.rs").count() === 1, "opened with Space");
  await folder(frame, "src").click();
  await folder(frame, "web").click();
  same((await treeOf(frame)).filter(row => row.includes("closed")), ["src/ closed marked", "web/ closed"], "closed folders");
  check(await heading() === "src/session/mod.rs", "closing changes no selection");
  await shot("closed-with-selected");

  // The filter.
  const before = calls.length;
  await filter.fill("SESSION/");
  check(await count() === "4 of 24", `count of the filter: ${await count()}`);
  same(await treeOf(frame), ["src/session/", "  allowance.rs", "  clock.rs", "  mod.rs", "  tokens.rs"], "folders are open during a filter");
  await shot("filter-results");
  await filter.fill("web/");
  check(await count() === "5 of 24" && await folder(frame, "web").getAttribute("aria-expanded") === "true" && await fileButton(frame, "web/styles/base.css").count() === 1, "a closed folder with a result is open during a filter");
  await filter.fill("SESSION/");
  await folder(frame, "src/session").click({ force: true });
  check(await folder(frame, "src/session").getAttribute("aria-expanded") === "true" && await folder(frame, "src/session").getAttribute("aria-disabled") === "true", "a folder does not close during a filter");
  await filter.fill("<img src=x onerror=alert(1)>");
  check(await count() === "0 of 24" && await frame.locator(".no-match").textContent() === "No file matches the filter." && await frame.locator(".file-button").count() === 0, "no result is said");
  check(await heading() === "src/session/mod.rs" && await frame.locator(".file-panel img").count() === 0, "a filter changes no selection");
  await shot("filter-without-results");
  await filter.press("Escape");
  check(await filter.inputValue() === "" && await filter.evaluate(node => node === document.activeElement), "Escape clears the field");
  check(await count() === "24" && await frame.locator(".no-match").textContent() === "", "all files again");
  same((await treeOf(frame)).filter(row => row.includes("closed")), ["src/ closed marked", "web/ closed"], "the folders are as before");
  await folder(frame, "src").click();
  same((await treeOf(frame)).filter(row => row.includes("closed")), ["web/ closed"], "a click during the filter closed nothing");
  await folder(frame, "src").click();
  check(calls.length === before, "a filter sends nothing");

  // Over a refresh, also when a folder disappears and comes back.
  write("docs/new.md", "new\n");
  git("add", "docs/new.md");
  git("reset", "--quiet", "HEAD", "web");
  await refresh();
  same((await treeOf(frame)).filter(row => row.includes("closed")), ["src/ closed marked"], "closed after a refresh");
  check(await folder(frame, "web").count() === 0, "the folder disappeared");
  await filter.fill("store");
  git("add", "web");
  await refresh();
  check(await filter.inputValue() === "store" && await count() === "3 of 25" && await folder(frame, "src/store").count() === 1, "the filter stays over a refresh");
  await filter.press("Escape");
  same((await treeOf(frame)).filter(row => row.includes("closed")), ["src/ closed marked", "web/ closed"], "a folder that came back is closed as before");

  // The selected file is in view after a refresh.
  await folder(frame, "src").click();
  await folder(frame, "web").click();
  await selectFile(frame, "web/styles/base.css");
  const panel = frame.locator(".file-panel");
  await panel.evaluate(node => { node.scrollTop = 0; });
  check(!await inView(frame), "the selected file is outside of the list");
  await refresh();
  check(await inView(frame), "in view after a refresh");
  await panel.evaluate(node => { node.scrollTop = node.scrollHeight; });
  await selectFile(frame, "tests/smoke.sh");
  check(await panel.evaluate(node => Math.abs(node.scrollTop + node.clientHeight - node.scrollHeight) <= 1), "a click on a visible row does not scroll");

  // A row that is focused is not hidden behind the filter.
  await selectFile(frame, "web/styles/base.css");
  await fileButton(frame, "docs/guide.md").evaluate(node => node.focus());
  check(await fileButton(frame, "docs/guide.md").evaluate(node => node.getBoundingClientRect().top >= node.closest(".file-panel").querySelector(".file-head").getBoundingClientRect().bottom - 0.5), "focus is below the filter");

  for (const [width, expected] of [[900, 220], [1600, 320], [1280, 282]]) {
    await page.setViewportSize({ width, height: 720 });
    check((await listState(frame)).width === expected, `the width at ${width}: ${(await listState(frame)).width}`);
  }
  await page.setViewportSize({ width: 600, height: 720 });
  await frame.locator(".file-panel").waitFor({ state: "hidden" });
  await frame.locator(".list-button").click();
  const covering = await coverState(frame);
  check(covering.over && covering.front, `over the code up to 640 pixels: ${JSON.stringify(covering)}`);
  const narrow = await listHead(frame);
  check(narrow.height <= 41 && narrow.oneRow && narrow.complete && narrow.margin === "40px", `one row above the files at 600: ${JSON.stringify(narrow)}`);
  await frame.locator(".list-button").click();
  await page.setViewportSize({ width: 1280, height: 720 });

  // Forced colors keep the icon of the button and the mark.
  await folder(frame, "web").click();
  await page.emulateMedia({ forcedColors: "active" });
  const icon = await frame.locator(".list-button").evaluate(button => ({
    stroke: getComputedStyle(button.querySelector("svg rect")).stroke, color: getComputedStyle(button).color, width: button.querySelector("svg").getBoundingClientRect().width,
  }));
  check(icon.stroke === icon.color && icon.width >= 14, `the icon in forced colors: ${JSON.stringify(icon)}`);
  check(await folder(frame, "web").locator(".folder-mark").isVisible(), "the mark is visible without color");
  await shot("forced-colors");
  await page.emulateMedia({ forcedColors: null });
}

async function hidingList({ page, frame, engine, repository: { git } }) {
  const capturing = visual && engine === "chromium";
  const toggle = frame.getByRole("button", { name: "File list", exact: true });
  const focused = () => toggle.evaluate(node => node === document.activeElement);
  // The first line below the bar, and how far it is from the bar.
  const place = () => frame.locator(".file-detail").evaluate(scroller => {
    const top = scroller.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom;
    const row = [...scroller.querySelectorAll("[data-alone] .diff-row, [data-alone] .split-row")].find(row => row.getBoundingClientRect().bottom > top + 1);
    return [row.querySelector(".new-number").textContent || row.querySelector(".old-number").textContent, Math.round(row.getBoundingClientRect().top - top), Math.round(row.getBoundingClientRect().height)];
  });
  check(await toggle.getAttribute("aria-expanded") === "true" && await frame.locator(".viewer-toolbar > *").first().getAttribute("class") === "list-button", "at the start of the header");
  await selectFile(frame, "src/session/mod.rs");

  for (const view of ["Side by side", "Unified"]) {
    for (const width of [1280, 900, 641]) {
      await page.setViewportSize({ width, height: 720 });
      await frame.getByRole("button", { name: view, exact: true }).click();
      const scroller = frame.locator(".file-detail");
      // In the middle of the diff, and a few pixels into a line.
      await scroller.evaluate(node => {
        node.scrollTop = 0;
        const bar = node.querySelector("[data-alone] .detail-bar").getBoundingClientRect().bottom;
        const rows = node.querySelectorAll("[data-alone] .diff-row, [data-alone] .split-row");
        node.scrollTop = rows[Math.floor(rows.length / 2)].getBoundingClientRect().top - bar + 7;
      });
      const before = await place();
      await toggle.click();
      const hidden = await listState(frame);
      check(!hidden.shown && hidden.detailWidth === width, `the code has the whole width: ${JSON.stringify(hidden)}`);
      check(await toggle.getAttribute("aria-expanded") === "false" && await focused(), "the button keeps the focus");
      const after = await place();
      check(after[0] === before[0] && Math.abs(after[1] - Math.max(before[1], 2 - after[2])) <= 1, `reading place when hiding, ${view} at ${width}: ${before} to ${after}`);
      if (capturing && view === "Side by side" && width !== 900) await capture(page, `hidden-list-${width}`, treeDirectory);
      await page.keyboard.press("Enter");
      const shown = await listState(frame);
      check(shown.shown && await focused() && await toggle.getAttribute("aria-expanded") === "true", "shown again with the keyboard");
      const again = await place();
      check(again[0] === after[0] && Math.abs(again[1] - Math.max(after[1], 2 - again[2])) <= 1, `reading place when showing, ${view} at ${width}: ${after} to ${again}`);
      check(!shown.above, `the list is beside the code at ${width}`);
    }
  }
  await page.setViewportSize({ width: 1280, height: 720 });

  // Over a refresh. Nothing but the button shows the list again.
  await selectFile(frame, "web/styles/base.css");
  await toggle.click();
  await frame.locator("#refresh").click();
  await frame.locator("#status").filter({ hasText: "Comparison refreshed" }).waitFor();
  check(!(await listState(frame)).shown && await toggle.getAttribute("aria-expanded") === "false", "hidden after a refresh");
  await toggle.click();
  check((await listState(frame)).shown && await inView(frame), "the selected file is in view");

  // An empty comparison has no button, and shows its empty list.
  await toggle.click();
  git("reset", "--quiet", "HEAD");
  await frame.locator("#refresh").click();
  await frame.locator(".empty-list").waitFor();
  check(await toggle.count() === 0 && await frame.locator(".file-panel").isVisible(), "an empty list is not hidden");
  git("add", "--all");
  await frame.locator("#refresh").click();
  await frame.locator(".file-detail").waitFor();
  check(await toggle.getAttribute("aria-expanded") === "false" && !(await listState(frame)).shown, "the choice lasts as long as the page");
}

// Hostile names, and more levels than are indented.
const hostileNames = [
  `${hostile.folder}/<b>bold</b>.txt`,
  `${hostile.folder}/a"quoted' name.txt`,
  "back\\slash/x\\x2fy.txt",
  `long ${"name ".repeat(30)}folder/inside.txt`,
  ...Array.from({ length: 12 }, (_, level) => `${Array.from({ length: level + 1 }, (_, index) => `level-${index + 1}`).join("/")}/file.txt`),
];
function prepareHostileTree({ git, write }) {
  for (const name of hostileNames) write(name, "new\n");
  git("add", "--all");
}

async function hostileTree({ page, frame, engine }) {
  const rows = await treeOf(frame);
  for (const expected of ["<img src=x onerror=alert(1)>\\u{202e}/", "back\\\\slash/", "  x\\\\x2fy.txt"]) check(rows.includes(expected) || rows.some(row => row.trim() === expected.trim()), `shown as text: ${expected} in ${JSON.stringify(rows)}`);
  check(await fileButton(frame, "<b>bold").getAttribute("aria-label") === `<img src=x onerror=alert(1)>\\u{202e}/<b>bold</b>.txt, Added`, "a hostile name in the accessible name");
  const deepest = `${Array.from({ length: 12 }, (_, index) => `level-${index + 1}`).join("/")}/file.txt`;
  check(await fileButton(frame, deepest).getAttribute("title") === deepest, "the complete deep path");
  check((await fileButton(frame, deepest).getAttribute("class")).includes("depth-8") && await frame.locator(".file-list [class*=depth-9]").count() === 0, "at most 8 levels");
  for (const width of [1280, 600]) {
    await page.setViewportSize({ width, height: 720 });
    if (width <= 640) await frame.locator(".list-button").click();
    const state = await listState(frame);
    same(state.heights, [28], `one line for each row at ${width}`);
    check(!state.sideways, `no sideways scroll at ${width}`);
    if (visual && engine === "chromium") await capture(page, `hostile-and-deep-${width}`, treeDirectory);
  }
  check(await frame.locator(".file-panel :is(b, img, script)").count() === 0, "names are text");
  // The deepest rows, for the captures.
  for (const width of [1280, 600]) {
    await page.setViewportSize({ width, height: 720 });
    await frame.locator(".file-panel").evaluate(node => { node.scrollTop = node.scrollHeight; });
    if (visual && engine === "chromium") await capture(page, `deep-levels-${width}`, treeDirectory);
  }
}

// US-045: names in many scripts, as they are written. All files are invented. The
// names are put into the index by their bytes, because macOS may not keep two
// forms of a name apart, and Git composes the names of its arguments.
const composed = name => name.normalize("NFC"), decomposed = name => name.normalize("NFD");
const longArabic = "مجلد طويل جدا ".repeat(5).trim();
const internationalPaths = [
  composed("문서/한글.md"), composed("문서/") + decomposed("조합형.md"), composed("문서/" + "아주 긴 한글 파일 이름 ".repeat(6) + "설명.md"),
  composed("ni\u00f1o.txt"), decomposed("canci\u00f3n.txt"), "日本語/ファイル.txt", "中文/说明.md", "Русский/отчёт.txt", "Ελληνικά/λόγος.md",
  "مجلد/تقرير.txt", "תיקייה/קובץ.txt", "ไทย/ที่นี่.txt", "हिन्दी/क्षत्रिय.txt", "emoji 🎉/party 🎈.txt",
  "docs/مجلد/תיקייה/قسم/ملف 2024.txt", `${longArabic}/${longArabic}.txt`,
];
const oldForm = decomposed("names/caf\u00e9.txt"), newForm = composed("names/caf\u00e9.txt");
const oldMixed = "names/paypal.txt", newMixed = "names/p\u0430ypal.txt";
// A rename from right-to-left folders, for the path in the facts.
const oldFolders = "مجلد/תיקייה/قديم.txt", newFolders = "names/moved.txt";
const linkOld = composed("문서/한글.md"), linkNew = "../مجلد/تقرير.txt";
function prepareNames({ git, blob, stage }) {
  const file = (name, content) => ["100644", blob(content), name];
  const kept = "kept words\n".repeat(4), moved = "moved words\n".repeat(4), folders = "folder words\n".repeat(4);
  stage([...internationalPaths.map(name => file(name, "earlier\n")), file(oldForm, kept), file(oldMixed, moved), file(oldFolders, folders), ["120000", blob(linkOld), "link"]]);
  git("commit", "--quiet", "-m", "names");
  const none = "0".repeat(40);
  stage([["0", none, oldForm], ["0", none, oldMixed], ["0", none, oldFolders],
    ...internationalPaths.map(name => file(name, "later\n")), file(newForm, kept), file(newMixed, moved), file(newFolders, folders), ["120000", blob(linkNew), "link"]]);
}

// Where each part of a path is, measured by its text alone: from the left of its
// first character to the right of its last one, and the right edge of its last
// character. It reads no element of its own, so it does not depend on the markup.
const partBoxes = (locator, path) => locator.evaluate((node, path) => {
  const walker = document.createTreeWalker(node, NodeFilter.SHOW_TEXT), texts = [];
  let all = "";
  while (walker.nextNode()) { texts.push([walker.currentNode, all.length]); all += walker.currentNode.data; }
  const start = all.indexOf(path);
  if (start < 0) return [];
  const boxes = (from, to) => {
    const range = document.createRange();
    const place = at => texts.findLast(([, begin]) => begin <= at);
    const [first, firstAt] = place(from), [last, lastAt] = place(to - 1);
    range.setStart(first, from - firstAt);
    range.setEnd(last, to - lastAt);
    return [...range.getClientRects()].filter(box => box.width > 0);
  };
  // Whether a box of this text is partly cut off by an element around it.
  const cut = (from, rects) => {
    for (let element = texts.findLast(([, begin]) => begin <= from)[0].parentElement; element && element !== node.parentElement; element = element.parentElement) {
      if (getComputedStyle(element).overflowX !== "hidden") continue;
      const around = element.getBoundingClientRect();
      if (rects.some(box => box.left < around.left - 0.5 || box.right > around.right + 0.5)) return true;
    }
    return false;
  };
  let at = start;
  return path.split("/").filter(Boolean).map(part => {
    const rects = boxes(at, at + part.length);
    const last = boxes(at + part.length - Array.from(part).at(-1).length, at + part.length);
    const hidden = cut(at, rects);
    at += part.length + 1;
    return { cut: hidden, left: Math.min(...rects.map(box => box.left)), right: Math.max(...rects.map(box => box.right)), end: Math.max(...last.map(box => box.right)), tops: new Set(rects.map(box => Math.round(box.top))).size };
  });
}, path);
// The parts are in the order of the path from left to right, and each one ends
// with its last character. A part that wraps over lines is not measured, and one
// that is shortened only when that is allowed.
async function inOrder(locator, path, what, shortened = false) {
  const boxes = await partBoxes(locator, path);
  check(boxes.length === path.split("/").filter(Boolean).length, `all parts of ${what} ${JSON.stringify(path)}`);
  const measured = box => box.tops === 1 && !box.cut;
  check(shortened || boxes.every(box => !box.cut), `nothing of ${what} ${JSON.stringify(path)} is cut off ${JSON.stringify(boxes)}`);
  for (const [at, box] of boxes.entries()) {
    if (!measured(box)) continue;
    check(at === 0 || !measured(boxes[at - 1]) || boxes[at - 1].right <= box.left + 0.5, `the order of the parts of ${what} ${JSON.stringify(path)} ${JSON.stringify(boxes)}`);
    // A right-to-left word ends at its left, so only an extension is checked.
    check(!/[a-z0-9]$/i.test(path.split("/").filter(Boolean)[at]) || box.right - box.end <= 1, `the end of a part at its right in ${what} ${JSON.stringify(path)} ${JSON.stringify(boxes)}`);
  }
}

// What a copy of a selection gives, without the clipboard of the computer: the
// data that the viewer writes, or else the selected text, which the browser would
// copy. The event is sent where a browser sends it, at the start of the selection.
const copyOf = (frame, how) => frame.locator(".file-path").evaluate((heading, how) => {
  const texts = [], walker = document.createTreeWalker(heading, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) texts.push(walker.currentNode);
  const range = document.createRange(), last = texts.at(-1);
  range.selectNodeContents(heading);
  if (how === "texts" || how === "short") {
    range.setStart(texts[0], 0);
    range.setEnd(last, last.length - (how === "short" ? 1 : 0));
  }
  if (how === "name") range.selectNodeContents(heading.querySelector(".path-name"));
  if (how === "beyond") range.setEndAfter(heading);
  if (how === "code") range.selectNodeContents(document.querySelector("[data-alone] .line-text"));
  getSelection().removeAllRanges();
  getSelection().addRange(range);
  const written = [], event = new Event("copy", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "clipboardData", { value: { setData: (type, data) => written.push([type, data]) } });
  const start = range.startContainer;
  (start.nodeType === Node.TEXT_NODE ? start.parentElement : start).dispatchEvent(event);
  const selected = getSelection().toString();
  getSelection().removeAllRanges();
  const plain = written.length === 1 && written[0][0] === "text/plain";
  return { prevented: event.defaultPrevented, written, result: event.defaultPrevented && plain ? written[0][1] : selected };
}, how);

// US-045: spaces are part of a name. The width of the text is measured, so that
// repeated spaces and spaces at an end take their room.
const spacedPaths = ["sp/a b.txt", "sp/a  b.txt", "sp/lead.txt", "sp/ lead.txt", "sp/trail", "sp/trail  ", "  in  /x.txt"];
const spacedOld = "sp/old  name ", spacedNew = "sp/renamed.txt", spacedTarget = " to  a  target ";
function prepareSpaces({ git, blob, stage }) {
  const file = (name, content) => ["100644", blob(content), name];
  const kept = "kept words\n".repeat(4);
  stage([...spacedPaths.map(name => file(name, "earlier\n")), file(spacedOld, kept), ["120000", blob("to a target"), "link"]]);
  git("commit", "--quiet", "-m", "spaces");
  stage([["0", "0".repeat(40), spacedOld], ...spacedPaths.map(name => file(name, "later\n")), file(spacedNew, kept), ["120000", blob(spacedTarget), "link"]]);
}

// The width of the text of an element, and of one character of its font.
const textWidth = locator => locator.evaluate(node => {
  const range = document.createRange();
  range.selectNodeContents(node);
  const rects = [...range.getClientRects()].filter(box => box.width > 0);
  const probe = document.createElement("span");
  probe.textContent = "0".repeat(20);
  probe.style.whiteSpace = "nowrap";
  node.append(probe);
  const one = probe.getBoundingClientRect().width / 20;
  probe.remove();
  return { width: Math.max(...rects.map(box => box.right)) - Math.min(...rects.map(box => box.left)), one };
});
async function asWide(locator, text, what) {
  check(await locator.textContent() === text, `the text of ${what}: ${JSON.stringify(await locator.textContent())}`);
  const { width, one } = await textWidth(locator);
  check(Math.abs(width - text.length * one) < 1, `every space of ${what} ${JSON.stringify(text)} has its width: ${width} for ${text.length} of ${one}`);
}

async function spacedNames({ page, frame, engine }) {
  const all = [...spacedPaths, spacedNew, "link"];
  const titles = await frame.locator(".file-button").evaluateAll(buttons => buttons.map(button => button.getAttribute("title")));
  same([...titles].sort(), [...all].sort(), "every name with its spaces");
  const choose = async path => {
    await frame.locator(`.file-button[title="${path}"]`).click();
    await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
    await frame.locator(`.file-button[title="${path}"][aria-current=true]`).waitFor();
  };
  for (const path of spacedPaths) {
    await choose(path);
    const name = path.slice(path.lastIndexOf("/") + 1);
    await asWide(frame.locator(`.file-button[title="${path}"] .file-name`), name, "a row");
    await asWide(frame.locator(".file-path"), path, "the heading");
    for (const how of ["all", "texts"]) {
      const copied = await copyOf(frame, how);
      check(copied.result === path, `the copied heading of ${JSON.stringify(path)}: ${JSON.stringify(copied)}`);
    }
  }
  await asWide(frame.locator(".folder-name").filter({ hasText: "in" }), "  in  ", "a folder row");
  // Only a selection of the whole heading, and of nothing else, is replaced.
  for (const how of ["short", "name", "beyond", "code"]) {
    const copied = await copyOf(frame, how);
    check(!copied.prevented && copied.written.length === 0, `a copy that is left alone, ${how}: ${JSON.stringify(copied)}`);
  }
  await choose(spacedNew);
  await asWide(frame.locator(".fact-path"), spacedOld, "the facts");
  await choose("link");
  await asWide(frame.locator(".reference-values dd").nth(1), spacedTarget, "a link target");
  await namesShot(page, engine, "spaces-link");
  await choose("sp/a  b.txt");
  await namesShot(page, engine, "spaces");
}

// Heading, title, accessible name and row of a selected file.
async function shownAs(frame, path, change) {
  const button = fileButton(frame, path);
  await selectFile(frame, path);
  const heading = frame.locator(".file-path");
  check(await heading.textContent() === path && await heading.getAttribute("title") === path && await heading.getAttribute("aria-label") === path, `the heading of ${JSON.stringify(path)}`);
  check(await button.getAttribute("aria-label") === `${path}, ${change}`, `the accessible name of ${JSON.stringify(path)}`);
  check(await button.locator(".file-name").textContent() === path.slice(path.lastIndexOf("/") + 1), `the row of ${JSON.stringify(path)}`);
  const copied = await copyOf(frame, "all");
  check(copied.result === path, `the copied heading of ${JSON.stringify(path)}: ${JSON.stringify(copied)}`);
}

async function namesShot(page, engine, name) {
  if (!visual || engine !== "chromium") return;
  for (const width of [1280, 600]) {
    await page.setViewportSize({ width, height: 720 });
    await capture(page, `${name}-${width}`, namesDirectory);
  }
  await page.setViewportSize({ width: 1280, height: 720 });
}

const sameNames = "The names look the same, but their characters are different.";
const mixedNames = "This path mixes Latin letters with Cyrillic or Greek ones, which can look the same.";

async function internationalNames({ page, frame, engine }) {
  const all = [...internationalPaths, newForm, newMixed, newFolders, "link"];
  check(await frame.locator(".file-button").count() === all.length, `the files: ${await frame.locator(".file-button").count()}`);
  const titles = await frame.locator(".file-button").evaluateAll(buttons => buttons.map(button => button.getAttribute("title")));
  same([...titles].sort(), [...all].sort(), "every name as it is written, in its own form");
  const rows = await treeOf(frame);
  for (const row of ["문서/", "日本語/", "  ファイル.txt", "مجلد/", "  تقرير.txt", "docs/مجلد/תיקייה/قسم/", "  ملف 2024.txt"]) check(rows.includes(row), `the row ${row} in ${JSON.stringify(rows)}`);

  for (const path of internationalPaths) {
    await shownAs(frame, path, "Modified");
    await inOrder(frame.locator(".file-path"), path, "the heading at 1280", path.length > 60);
  }
  await shownAs(frame, newForm, "Renamed");
  check(await facts(frame) === `Renamed from ${oldForm}|${sameNames}`, `a rename between forms: ${await facts(frame)}`);
  await namesShot(page, engine, "fact-forms");
  await shownAs(frame, newMixed, "Renamed");
  check(await facts(frame) === `Renamed from ${oldMixed}|${mixedNames}`, `a mixed name: ${await facts(frame)}`);
  await namesShot(page, engine, "fact-mixed");
  await shownAs(frame, newFolders, "Renamed");
  check(await facts(frame) === `Renamed from ${oldFolders}`, `a plain rename: ${await facts(frame)}`);
  await inOrder(frame.locator(".fact-path"), oldFolders, "the old path in the facts");
  await namesShot(page, engine, "fact-old-path");
  await selectFile(frame, "문서/한글.md");
  check(await facts(frame) === "", "no fact for a name in one script");
  await namesShot(page, engine, "scripts-korean");
  await selectFile(frame, "Русский/отчёт.txt");
  check(await facts(frame) === "", "no fact for a Cyrillic folder beside a Latin extension");

  // Link targets, as paths.
  await selectFile(frame, "link");
  const targets = frame.locator(".reference-values dd");
  same(await targets.allTextContents(), [linkOld, linkNew], "link targets");
  await inOrder(targets.nth(0), linkOld, "a link target");
  await inOrder(targets.nth(1), linkNew, "a link target");

  // The rows keep one height, and the parts their order, at every width.
  const deep = "docs/مجلد/תיקייה/قسم/ملف 2024.txt";
  for (const width of [1280, 600]) {
    await page.setViewportSize({ width, height: 720 });
    if (width <= 640) await frame.locator(".list-button").click();
    const state = await listState(frame);
    same(state.heights, [28], `one line for each row at ${width}`);
    check(!state.sideways, `no sideways scroll at ${width}`);
    check(await frame.locator(".file-list li > button").evaluateAll(buttons => buttons.every(button => {
      const row = button.getBoundingClientRect(), name = button.querySelector(".file-name, .folder-name"), box = name.getBoundingClientRect();
      return box.top >= row.top - 0.5 && box.bottom <= row.bottom + 0.5 && getComputedStyle(name).overflow === "hidden";
    })), `no name paints over another row at ${width}`);
    await inOrder(frame.locator(".folder-name").filter({ hasText: "תיקייה/قسم" }), "docs/مجلد/תיקייה/قسم", `a joined folder at ${width}`);
    await selectFile(frame, deep);
    await inOrder(frame.locator(".file-path"), deep, `the heading at ${width}`);
    check(await frame.locator(".file-detail").evaluate(node => node.scrollWidth <= node.clientWidth), `the heading fits at ${width}`);
  }
  await page.setViewportSize({ width: 1280, height: 720 });
  await selectFile(frame, "مجلد/تقرير.txt");
  await namesShot(page, engine, "arabic");
  await selectFile(frame, "תיקייה/קובץ.txt");
  await namesShot(page, engine, "hebrew");
  await selectFile(frame, deep);
  await namesShot(page, engine, "right-to-left-folders");
  await selectFile(frame, `${longArabic}/${longArabic}.txt`);
  await namesShot(page, engine, "long-arabic");
  await selectFile(frame, internationalPaths[2]);
  await namesShot(page, engine, "long-korean");

  // The filter, with each form typed against each form stored.
  const filter = frame.getByRole("searchbox", { name: "Filter files", exact: true });
  for (const form of ["NFC", "NFD"]) {
    for (const [typed, found] of [["한글", "문서/한글.md"], ["조합형", internationalPaths[1]], ["NI\u00d1", internationalPaths[3]], ["canci\u00f3", internationalPaths[4]]]) {
      await filter.fill(typed.normalize(form));
      const result = await frame.locator(".file-button").evaluateAll(buttons => buttons.map(button => button.getAttribute("title")));
      check(result.includes(found) && result.every(path => composed(path.toLowerCase()).includes(composed(typed.toLowerCase()))), `filter ${form} ${typed}: ${JSON.stringify(result)}`);
    }
  }
  await filter.press("Escape");
}

// Names that hide what they are. Hidden characters are written as escapes.
const hostilePaths = [
  ["h/\u202egnp.exe", "h/\\u{202e}gnp.exe"],
  ["h/a\u3164b.txt", "h/a\\u{3164}b.txt"],
  ["h/no\u00a0break.txt", "h/no\\u{a0}break.txt"],
  ["h/\u2800blank.txt", "h/\\u{2800}blank.txt"],
  ["h/\ue000private\u0378.txt", "h/\\u{e000}private\\u{378}.txt"],
  ["h/👩\u200d💻 \u2764\ufe0f.txt", "h/👩\\u{200d}💻 \u2764\\u{fe0f}.txt"],
  ["\u0338folder/\u0301mark.txt", "\\u{338}folder/\\u{301}mark.txt"],
  [`h/e${"\u0301".repeat(12)}.txt`, `h/e${"\u0301".repeat(4)}${"\\u{301}".repeat(8)}.txt`],
  [`h/ก${"\u0e49".repeat(30)}.txt`, `h/ก${"\u0e49".repeat(4)}${"\\u{e49}".repeat(26)}.txt`],
  ["h/p\u0430ypal.txt", "h/p\u0430ypal.txt"],
  [Buffer.concat([Buffer.from("h/"), Buffer.from([0xff, 0xc0, 0xaf, 0xed, 0xa0, 0x80]), Buffer.from("кот\ufffd.txt")]), "h/\\xff\\xc0\\xaf\\xed\\xa0\\x80кот\ufffd.txt"],
];
function prepareHostileNames({ git, blob, stage }) {
  git("commit", "--quiet", "--allow-empty", "-m", "names");
  stage(hostilePaths.map(([name]) => ["100644", blob("new\n"), name]));
}

async function hostileInternationalNames({ page, frame, engine }) {
  const titles = await frame.locator(".file-button").evaluateAll(buttons => buttons.map(button => button.getAttribute("title")));
  same([...titles].sort(), hostilePaths.map(([, shown]) => shown).sort(), "every hidden character written out");
  check((await treeOf(frame)).includes("\\u{338}folder/"), "a mark at the start of a folder");
  for (const [, path] of hostilePaths) await shownAs(frame, path, "Added");
  await selectFile(frame, "h/p\u0430ypal.txt");
  check(await facts(frame) === mixedNames, `a mixed added name: ${await facts(frame)}`);
  await selectFile(frame, hostilePaths[0][1]);
  check(await facts(frame) === "", "no fact for a written-out name");
  for (const width of [1280, 600]) {
    await page.setViewportSize({ width, height: 720 });
    if (width <= 640) await frame.locator(".list-button").click();
    same((await listState(frame)).heights, [28], `one line for each row at ${width}`);
  }
  await page.setViewportSize({ width: 1280, height: 720 });
  // A copy of a heading has the written-out characters, never the hidden ones.
  for (const [, path] of hostilePaths) {
    await selectFile(frame, path);
    const copied = await copyOf(frame, "all");
    check(copied.prevented && copied.result === path && !/[\p{Cf}\p{Co}\p{Default_Ignorable_Code_Point}\u00a0\u2800]/u.test(copied.result), `the copy of a hidden character ${JSON.stringify(path)}: ${JSON.stringify(copied)}`);
  }
  await selectFile(frame, hostilePaths[7][1]);
  await namesShot(page, engine, "hostile-marks");
  await selectFile(frame, hostilePaths[5][1]);
  await namesShot(page, engine, "hostile");
}

// US-045: 2,000 long names in Korean, half of them decomposed. The time is from
// the last page to the usable list, and to the result of a filter.
async function koreanList(page, launch, engine) {
  const files = Array.from({ length: 2000 }, (_, number) => {
    const path = `문서 모음-${number % 20}/${"아주 긴 한글 파일 이름 ".repeat(3)}${number}.md`.normalize(number % 2 ? "NFD" : "NFC");
    return { id: `f${number + 1}`, change: "added", oldPath: null, oldMode: null, newPath: Buffer.from(path).toString("hex"), newMode: "100644", closed: null };
  });
  const backend = await generatedBackend(page, files.length, true, files);
  await page.goto(launch, { waitUntil: "domcontentloaded" });
  const frame = page.frameLocator("iframe");
  await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor({ timeout: 30000 });
  const lastPage = backend.calls.filter(call => call.op === "diff:manifest").at(-1).after;
  const listTime = Date.now() - backend.sentAt[`diff:manifest:${lastPage}`];
  check(await frame.locator(".file-button").count() === 2000, "all files listed");
  const child = page.frames().find(candidate => candidate !== page.mainFrame());
  const filtering = await child.evaluate(async () => {
    const started = performance.now();
    const field = document.querySelector("input");
    field.value = "파일 이름";
    field.dispatchEvent(new Event("input", { bubbles: true }));
    await new Promise(resolve => requestAnimationFrame(() => setTimeout(resolve)));
    return Math.round(performance.now() - started);
  });
  check(await frame.locator(".file-button").count() === 2000, "both forms found");
  if (engine === "chromium") console.log(`  MEASURE 2,000 long Korean names, ${backend.calls.filter(call => call.op === "diff:manifest").length} pages: last page to ready ${listTime} ms, filter ${filtering} ms`);
}

// The deepest tree that a list can have: a file at each of 1,020 levels, and one
// path of the greatest length.
async function deepTree(page, launch, engine) {
  const files = [...Array.from({ length: 1020 }, (_, index) => "612f".repeat(index + 1) + "66"), "622f".repeat(2047) + "6162"]
    .map((path, index) => ({ id: `f${index + 1}`, change: "added", oldPath: null, oldMode: null, newPath: path, newMode: "100644", closed: null }));
  const backend = await generatedBackend(page, files.length, true, files);
  await page.goto(launch, { waitUntil: "domcontentloaded" });
  const frame = page.frameLocator("iframe");
  await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor({ timeout: 30000 });
  const lastPage = backend.calls.filter(call => call.op === "diff:manifest").at(-1).after;
  const listTime = Date.now() - backend.sentAt[`diff:manifest:${lastPage}`];
  check(await frame.locator(".file-button").count() === 1021 && await frame.locator(".folder-button").count() === 1021, "every level and file");
  check(await frame.locator(".file-list li li").count() === 0, "one flat list");
  const child = page.frames().find(candidate => candidate !== page.mainFrame());
  const measure = action => child.evaluate(async action => {
    const started = performance.now();
    if (action === "filter") {
      const field = document.querySelector("input");
      field.value = "a/a/f";
      field.dispatchEvent(new Event("input", { bubbles: true }));
    } else document.querySelector(".folder-button").click();
    await new Promise(resolve => requestAnimationFrame(() => setTimeout(resolve)));
    return Math.round(performance.now() - started);
  }, action);
  const closing = await measure("close");
  check(await frame.locator(".file-button").count() === 1, "the first folder closes all below it");
  const opening = await measure("close");
  const filtering = await measure("filter");
  check(await frame.locator(".file-button").count() === 1019, "filtered");
  if (engine === "chromium") {
    const last = backend.calls.filter(call => call.op === "diff:manifest").length;
    console.log(`  MEASURE deepest tree, ${last} pages: last page to ready ${listTime} ms, close ${closing} ms, open ${opening} ms, filter ${filtering} ms`);
  }
}

// US-050: a file as one card. All code is invented.
const cardNames = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf"];
// Functions with unchanged lines between them, so that rows of hidden lines and
// jumps have room. The first one has a line that is wider than any view.
const cardFile = (count, other, version) => [`const version = ${other ? version : 1};`, ...cardNames.slice(0, count).flatMap((name, at) => [
  ...Array.from({ length: 24 }, (_, line) => `// ${name} note ${line + 1}`),
  `function ${name}() {`,
  ...at === 0 ? [`  const wide = "${"wide words ".repeat(40)}${version}";`] : [],
  ...Array.from({ length: 8 }, (_, line) => `  const ${name}_${line} = ${line};`),
  `  return ${version};`,
  "}",
])].join("\n") + "\n";
// The sixth and seventh function are on the second page.
const pagedFile = version => [
  ...cardNames.slice(0, 5).flatMap((name, at) => [`function ${name}() {`, ...at === 4 ? Array.from({ length: 2100 }, (_, line) => `  step_${line}(${version});`) : [`  return ${version};`], "}", "const between = 0;"]),
  ...cardNames.slice(5).flatMap(name => [`function ${name}() {`, `  return ${version};`, "}", "const between = 0;"]),
].join("\n") + "\n";
const cardScripts = [["seven.js", 7, true], ["seven-plain.js", 7, false], ["six.js", 6, true], ["six-plain.js", 6, false]];

function prepareCard({ git, write, remove, blob, stage }) {
  const link = text => blob(text);
  for (const [name, count, other] of cardScripts) write(name, cardFile(count, other, 1));
  write("paged.js", pagedFile(1));
  write("empty.txt", "gone soon\n");
  write("moved.txt", "moved\n");
  write("package-lock.json", "{}\n");
  git("add", "--all");
  stage([["120000", link("first-target"), "points"], ["160000", "1".repeat(40), "vendor"]]);
  git("commit", "--quiet", "-m", "card");
  for (const [name, count, other] of cardScripts) write(name, cardFile(count, other, 2));
  write("paged.js", pagedFile(2));
  write("empty.txt", "");
  write("package-lock.json", "{\"changed\": true}\n");
  git("add", "--all");
  git("mv", "moved.txt", "moved here.txt");
  git("update-index", "--chmod=+x", "moved here.txt");
  stage([["120000", link("second-target"), "points"], ["160000", "2".repeat(40), "vendor"]]);
}

async function cardComparison({ page, frame, engine }) {
  const { idle } = await panelTools(page);
  const capturing = visual && engine === "chromium";
  const shot = async name => {
    if (!capturing) return;
    for (const width of [1280, 600]) {
      await page.setViewportSize({ width, height: 720 });
      await capture(page, `${name}-${width}`, cardDirectory);
    }
    await page.setViewportSize({ width: 1280, height: 720 });
  };
  const requests = [];
  page.on("request", request => { if (request.method() === "POST" && request.url().endsWith("/api/rpc")) requests.push(request.postDataJSON().op); });
  const same = (actual, expected, name) => check(JSON.stringify(actual) === JSON.stringify(expected), `${name}: ${JSON.stringify(actual)}`);
  const button = name => frame.getByRole("button", { name, exact: true });
  const card = frame.locator(".card");
  const panel = frame.locator(".file-detail");
  const fold = card.locator(".fold");
  const rows = card.locator(".diff-row, .split-row");
  const top = () => panel.evaluate(node => node.scrollTo(0, 0));
  const scrollBy = amount => panel.evaluate((node, amount) => { node.scrollTop = amount; }, amount);
  // Where the card and its header are, from the top of the panel.
  const place = () => card.evaluate(node => {
    const from = node.closest(".file-detail").getBoundingClientRect().top;
    const header = node.querySelector("[data-alone] .detail-bar").getBoundingClientRect();
    return { card: Math.round(node.getBoundingClientRect().top - from), header: Math.round(header.top - from), height: Math.round(header.height), cardHeight: Math.round(node.getBoundingClientRect().height) };
  });
  // With the cards of the other files before and after it, or alone.
  const surround = () => frame.locator("html").evaluate(node => node.setAttribute("data-neighbors", ""));
  const alone = () => frame.locator("html").evaluate(node => node.removeAttribute("data-neighbors"));
  const uniqueIds = () => frame.locator("[id]").evaluateAll(nodes => new Set(nodes.map(node => node.id)).size === nodes.length);

  await selectFile(frame, "seven.js");

  // One frame, with a gray header of 44 pixels and nothing framed inside.
  const look = await card.evaluate(node => {
    const style = element => getComputedStyle(element);
    const framed = [...node.querySelectorAll(".function-list, .diff-table, .notice")].filter(part => style(part).borderLeftWidth !== "0px" || style(part).borderRadius !== "0px");
    return [style(node).borderTopWidth, style(node).borderTopLeftRadius, style(node).overflowX, style(node).overflowY, style(node.querySelector("[data-alone] .detail-bar")).backgroundColor, framed.length];
  });
  same(look, ["1px", "6px", "clip", "clip", "rgb(246, 248, 250)", 0], "the card");
  same((await place()).height, 44, "the height of the header");
  check(await uniqueIds(), "no ID twice");
  check(await frame.locator("#selected-path, #file-content, #more, #load, #closed-file, #rows-shown").count() === 0, "no fixed ID in the card");

  // The header stays at the top, in both views and with wide lines.
  for (const view of ["Side by side", "Unified"]) {
    await button(view).click();
    await top();
    same((await place()).header, 13, `the header at the top in ${view}`);
    await scrollBy(500);
    const docked = await place();
    check(Math.abs(docked.header) <= 1 && docked.card < 0, `the header is docked in ${view}: ${JSON.stringify(docked)}`);
    check(await card.locator(".detail-bar").evaluate(node => { const box = node.getBoundingClientRect(); return node.contains(document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2)); }), `the header is in front in ${view}`);
    check(await panel.evaluate(node => node.scrollWidth <= node.clientWidth), `the panel does not scroll sideways in ${view}`);
    await shot(`${view === "Unified" ? "unified" : "side-by-side"}-docked`);
    await top();
    await shot(`${view === "Unified" ? "unified" : "side-by-side"}-top`);
  }
  check(await card.locator(".diff-rows").evaluate(node => node.scrollWidth > node.clientWidth), "the unified view has lines wider than the card");

  // The first 5 of more than 6 functions, and `Other` after the button.
  const entries = () => card.locator(".function-list > li").evaluateAll(nodes => nodes.map(node => node.querySelector(".function-name")?.textContent ?? (node.querySelector(".all-functions") ?? node).textContent.replace(/ [0-9]+ (deletions?|additions?|lines?) .*$/, "")));
  const five = cardNames.slice(0, 5).map(name => `${name}()`);
  const other = "Other Outside these functions";
  for (const [file, count, rest] of [["seven.js", 7, [other]], ["seven-plain.js", 7, []], ["six.js", 6, [other]], ["six-plain.js", 6, []]]) {
    await selectFile(frame, file);
    const all = cardNames.slice(0, count).map(name => `${name}()`);
    same(await entries(), count > 6 ? [...five, `Show all ${count} functions`, ...rest] : [...all, ...rest], `the list of ${file}`);
    same([...new Set(await card.locator(".gap-name").allTextContents())], all, `the names in the rows of hidden lines: ${file}`);
    if (count <= 6) continue;
    if (file === "seven.js") {
      await shot("seven-functions");
      await button("Show all 7 functions").click();
    } else await button("Show all 7 functions").press("Enter");
    same(await entries(), [...all, ...rest], `all of ${file}`);
    check(await card.locator(".function-entry").nth(5).evaluate(node => document.activeElement === node), `the focus is on the sixth: ${file}`);
  }

  // A jump to a function that was not shown, in a card after another one.
  await selectFile(frame, "seven.js");
  check(await button("Show all 7 functions").count() === 0, "the file still shows all functions");
  await surround();
  for (const [index, key] of [[6, undefined], [1, "Enter"]]) {
    const entry = card.locator("button.function-entry").nth(index);
    if (key) await entry.press(key); else await entry.evaluate(node => node.click());
    // The comment above a function belongs to it, and begins above the hidden lines.
    const jumped = await card.locator(".diff-row, .split-row").filter({ hasText: `// ${cardNames[index]} note 1` }).first().evaluate(node => {
      const bar = node.closest(".card").querySelector("[data-alone] .detail-bar").getBoundingClientRect();
      return { focused: document.activeElement === node, under: Math.round(node.getBoundingClientRect().top - bar.bottom) };
    });
    check(jumped.focused && Math.abs(jumped.under) <= 1, `the jump to function ${index} in its own card: ${JSON.stringify(jumped)}`);
  }

  // A view change and hiding the list keep the first visible line of the card.
  // Its number is that of the new side, and it is read where it is.
  const first = () => rows.evaluateAll(nodes => {
    const edge = nodes[0].closest(".file-detail").getBoundingClientRect().top + 44;
    const line = nodes.find(node => node.getBoundingClientRect().bottom > edge + 2 && node.querySelector(".new-number").textContent);
    return { number: line.querySelector(".new-number").textContent, offset: Math.round(line.getBoundingClientRect().top - edge) };
  });
  const offsetOf = number => rows.evaluateAll((nodes, number) => {
    const line = nodes.find(node => node.querySelector(".new-number").textContent === number);
    return Math.round(line.getBoundingClientRect().top - line.closest(".file-detail").getBoundingClientRect().top - 44);
  }, number);
  const scrollToLine = number => rows.filter({ hasText: `const charlie_${number} = ${number};` }).first().evaluate(node => {
    const panel = node.closest(".file-detail");
    panel.scrollTop += node.getBoundingClientRect().top - panel.getBoundingClientRect().top - 44;
  });
  await alone();
  await surround();
  await scrollToLine(6);
  for (const [name, change] of [["a view change", () => button("Side by side").evaluate(node => node.click())], ["hiding the list", () => button("File list").evaluate(node => node.click())], ["showing the list", () => button("File list").evaluate(node => node.click())]]) {
    const before = await first();
    await change();
    const offset = await offsetOf(before.number);
    check(Math.abs(offset - before.offset) <= 2, `${name} keeps the line: ${JSON.stringify([before, offset])}`);
  }

  // The same when the first visible line is a row of hidden lines. A file that loads
  // above it can move it by less than a pixel, so that the line before it can be seen.
  await alone();
  await surround();
  // Rounded up: WebKit scrolls in whole pixels, and a row that ends below the bar
  // leaves a part of the line before it in view.
  const toGap = () => card.locator(".gap-row").nth(3).evaluate(node => { const panel = node.closest(".file-detail"); panel.scrollTop += Math.ceil(node.getBoundingClientRect().top - panel.getBoundingClientRect().top - 44); });
  await toGap();
  await idle();
  const gapTop = () => card.locator(".gap-row").nth(3).evaluate(node => Math.round(node.getBoundingClientRect().top - node.closest(".file-detail").getBoundingClientRect().top - 44));
  await toGap();
  for (const name of ["Unified", "Side by side"]) {
    const before = await gapTop();
    await button(name).evaluate(node => node.click());
    check(Math.abs(await gapTop() - before) <= 2, `the row of hidden lines stays in ${name}: ${before} and ${await gapTop()}`);
  }

  // Lines that were shown, in a card after another one.
  await alone();
  await surround();
  const gap = card.locator(".gap-row").nth(2);
  const closing = await gap.locator(".gap-button").first().getAttribute("aria-label");
  await gap.locator(".gap-button").first().evaluate(node => { node.focus({ preventScroll: true }); node.click(); });
  await frame.locator("#status").filter({ hasText: /^Showing / }).waitFor();
  check(await card.evaluate(node => node.contains(document.activeElement)), `the focus stays in the card after ${closing}`);
  await alone();

  // Collapsing at the top: only the header, and no request.
  await top();
  const shown = await rows.count();
  const state = async () => [await rows.count(), await card.locator(".function-list > li").count(), await card.locator(".gap-row").count()];
  const kept = await state();
  const sent = requests.length;
  same([await fold.getAttribute("aria-label"), await fold.getAttribute("aria-expanded")], ["Collapse seven.js", "true"], "the button of an open file");
  for (const act of [() => fold.click(), () => fold.press("Enter"), () => fold.press("Space")]) {
    const open = await fold.getAttribute("aria-expanded") === "true";
    await act();
    same([await fold.getAttribute("aria-label"), await fold.getAttribute("aria-expanded")], [`${open ? "Expand" : "Collapse"} seven.js`, String(!open)], "the button");
    check(await card.locator(".facts, .function-list, .diff-table").evaluateAll(nodes => nodes.every(node => node.getClientRects().length === 0)) === open, "only the header of a collapsed file");
    check(await fold.evaluate(node => document.activeElement === node), "the button keeps the focus");
    same((await place()).card, 12, "the card at the top");
    if (open) same((await place()).cardHeight, 46, "the height of a collapsed card");
    if (open) await shot("collapsed");
  }
  // After three presses the file is collapsed. Expanded, everything is as before.
  await fold.click();
  same(await state(), kept, "pages, lines and functions are kept");
  check(shown > 0 && requests.length === sent, "collapsing sends no request");

  // Collapsing with a docked header keeps the card at the top of the panel.
  for (const act of [() => fold.evaluate(node => node.click()), () => fold.press("Enter")]) {
    await surround();
    await card.evaluate(node => { const panel = node.closest(".file-detail"); panel.scrollTop += node.getBoundingClientRect().top - panel.getBoundingClientRect().top + 600; });
    check(Math.abs((await place()).header) <= 1, `docked before: ${JSON.stringify(await place())}`);
    await act();
    const collapsed = await place();
    check(Math.abs(collapsed.card) <= 1 && collapsed.header - collapsed.card === 1, `the card is at the top: ${JSON.stringify(collapsed)}`);
    await act();
    check(Math.abs((await place()).card - collapsed.card) <= 1, "expanding does not move the card");
    await alone();
  }

  // Expanding a file that is partly above the panel does not move the panel.
  await top();
  await surround();
  await fold.evaluate(node => node.click());
  await card.evaluate(node => { const panel = node.closest(".file-detail"); panel.scrollTop += node.getBoundingClientRect().top - panel.getBoundingClientRect().top + 20; });
  const above = (await place()).card;
  await fold.evaluate(node => node.click());
  check(above < -10 && Math.abs((await place()).card - above) <= 1, `expanding keeps the place: ${above} and ${(await place()).card}`);
  await alone();

  // The state belongs to the file. Choosing a file in the list expands it.
  await top();
  await fold.click();
  await selectFile(frame, "six.js");
  same(await fold.getAttribute("aria-expanded"), "true", "another file is open");
  await selectFile(frame, "seven.js");
  same(await fold.getAttribute("aria-expanded"), "true", "a chosen file is expanded");
  await fold.click();
  await selectFile(frame, "seven.js");
  same(await fold.getAttribute("aria-expanded"), "true", "the same file chosen again is expanded");
  await fold.click();
  await button("Refresh").click();
  await frame.locator("#status").filter({ hasText: "Comparison refreshed" }).waitFor();
  same(await fold.getAttribute("aria-expanded"), "true", "a refresh expands");

  // A sixth function on a later page is not a button, and gets the focus.
  await selectFile(frame, "paged.js");
  await button("Show all 7 functions").click();
  check(await card.locator(".function-entry").nth(5).evaluate(node => node.localName === "div" && document.activeElement === node), "the focus is on the sixth, which is not loaded");
  check(await card.locator(".show-more").evaluate(node => document.getElementById(node.getAttribute("aria-describedby")).textContent.startsWith("Showing ")), "the button is described");
  check(await card.evaluate(node => node.lastElementChild.lastElementChild.lastElementChild.matches(".more-rows")), "`Show more` is at the end of the card");
  for (let page = 2; page <= 3; page++) {
    await card.locator(".show-more").click();
    await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
  }
  await card.locator(".show-more").waitFor({ state: "detached" });
  check(await card.locator("button.function-entry").count() === 7, "a loaded function has a button");
  await card.locator("button.function-entry").nth(6).click();
  check((await card.locator(".diff-row:focus, .split-row:focus").textContent()).includes("function golf() {"), "the jump to the seventh");

  // Every kind of detail, and its facts, are in the card.
  const kinds = [["points", "Symbolic link targets"], ["vendor", "Submodule references"], ["moved here.txt", "Metadata change"],
    ["empty.txt", null], ["package-lock.json", "Diff not loaded"]];
  for (const [path, heading] of kinds) {
    await selectFile(frame, path);
    check(await frame.locator(".card").count() === 1 && await card.locator(".detail-bar .fold").count() === 1, `a card: ${path}`);
    check(await card.locator(".facts").count() === await frame.locator(".facts").count() && await card.locator(".notice, .diff-table").count() === await frame.locator(".notice, .diff-table").count(), `facts and details in the card: ${path}`);
    if (heading) same(await card.locator(".notice h3").textContent(), heading, path);
    same(await card.locator(".notice").evaluateAll(nodes => nodes.map(node => getComputedStyle(node).borderTopWidth)), await card.locator(".notice").evaluateAll(nodes => nodes.map(() => "0px")), `no inner frame: ${path}`);
    for (const view of ["Side by side", "Unified"]) check(await button(view).isVisible(), `the view can be chosen: ${path}`);
    if (path === "package-lock.json") await shot("closed-file");
    await fold.click();
    check(await card.locator(".notice, .facts").evaluateAll(nodes => nodes.every(node => node.getClientRects().length === 0)), `collapsed: ${path}`);
    await fold.click();
  }

  // The view switch is in the header of the comparison, before `Details`.
  check(await frame.locator(".viewer-toolbar > .view-switch + .session-details").count() === 1 && await frame.locator(".view-switch").count() === 1, "one view switch, before the details");
  await selectFile(frame, "seven.js");
  await phoneMessages(page, frame);
  for (const width of [900, 1100, 1101, 1280]) {
    await page.setViewportSize({ width, height: 720 });
    await frame.locator(".split-row").first().waitFor();
    const line = await firstRowTop(frame);
    for (const message of messages) {
      await writeStatus(frame, message);
      const state = await headerState(frame);
      check(state.complete && state.inside && state.separate && state.wide && state.titleLines === 1 && state.lines <= 2, `the header at ${width}: ${message}: ${JSON.stringify(state)}`);
      check(await firstRowTop(frame) === line, `the code moved at ${width}: ${message}`);
    }
    await writeStatus(frame, "Comparison ready");
    check(await frame.locator(".view-switch button").evaluateAll(nodes => nodes.every(node => node.getBoundingClientRect().height < 40)), `the names of the view switch are one line at ${width}`);
  }
  await page.setViewportSize({ width: 1280, height: 720 });
}

// US-052: every file in one panel. All code is invented. These scenarios look at
// the real panel, with all of its cards.
const areaOf = number => `area-${String(Math.ceil(number / 10)).padStart(2, "0")}`;
const nameOf = number => number % 10 === 5 ? `${areaOf(number)}/f-${String(number).padStart(3, "0")}/package-lock.json` : `${areaOf(number)}/f-${String(number).padStart(3, "0")}.${number % 10 === 3 ? "bin" : number % 10 === 7 ? "link" : "txt"}`;
const panelFiles = 100;
// Files of 20 to 360 lines, with changes far enough apart for hidden lines.
// Every sixth line wraps side by side.
const panelLine = (number, line, word) => `file ${number} line ${line} ${word}${line % 6 === 0 ? " and many more words that need a second and a third row side by side".repeat(2) : ""}`;
const panelText = (number, version) => Array.from({ length: [360, 90, 45, 0, 30, 0, 20, 0, 290, 140][number % 10] }, (_, index) => {
  const line = index + 1;
  return panelLine(number, line, version === 1 && (line % 40) > 6 && (line % 40) < 30 ? "after" : "same");
}).join("\n") + "\n";
function preparePanel({ git, write, blob, stage }) {
  git("rm", "--quiet", "-r", "-f", "--cached", ".");
  // It does not change, so it is not listed.
  write("edited.txt", "the same\n");
  git("add", "edited.txt");
  const links = version => Array.from({ length: panelFiles }, (_, index) => index + 1).filter(number => number % 10 === 7).map(number => ["120000", blob(`target-${version}-${number}`), nameOf(number)]);
  for (const version of [0, 1]) {
    for (let number = 1; number <= panelFiles; number++) {
      if (number % 10 === 7) continue;
      write(nameOf(number), number % 10 === 3 ? Buffer.from(`\0${version}`) : number % 10 === 5 ? `{"version": ${version}}\n` : panelText(number, version));
    }
    git("add", ...Array.from({ length: 10 }, (_, index) => areaOf(index * 10 + 1)));
    stage(links(version));
    if (version === 0) git("commit", "--quiet", "-m", "panel");
  }
}

// What the scenarios do and measure inside the viewer.
async function panelTools(page) {
  const child = page.frames().find(candidate => candidate !== page.mainFrame());
  await child.evaluate(() => {
    const panel = () => document.querySelector(".file-detail");
    const cards = () => [...document.querySelectorAll(".card")];
    const from = node => node.getBoundingClientRect().top - panel().getBoundingClientRect().top;
    const tools = window.tools = {
      panel, cards, from,
      card: fileId => document.querySelector(`.card[data-file-id="${fileId}"]`),
      // The first line that can be seen below the docked header, or the first card.
      first() {
        const height = panel().clientHeight;
        const start = panel().getBoundingClientRect().top;
        const visible = cards().filter(card => { const box = card.getBoundingClientRect(); return box.bottom > start && box.top < start + height; });
        for (const card of visible) {
          if (card.classList.contains("collapsed")) continue;
          const row = [...card.querySelectorAll(".diff-row, .split-row, .gap-row")].find(row => from(row) + row.getBoundingClientRect().height > 45);
          if (row && from(row) < height) return row;
        }
        return visible[0];
      },
      // Whether every file near the visible part is loaded.
      idle: () => {
        const box = panel().getBoundingClientRect();
        return [...document.querySelectorAll(".card:not(.collapsed) .loading")].every(node => {
          const { top, bottom } = node.closest(".card").getBoundingClientRect();
          return bottom <= box.top - box.height - 2 || top >= box.bottom + box.height;
        });
      },
      current: () => document.querySelector(".file-button[aria-current=true]")?.dataset.fileId,
      frames: async count => { for (let index = 0; index < count; index++) await new Promise(resolve => requestAnimationFrame(resolve)); },
      // Looks at the same line in every frame. `pause` is for what a person does.
      watch() {
        const moves = [];
        const waiting = new Map();
        let last, going = true, up = false, list = document.querySelector(".cards");
        // The header of a chosen file stays at the top, and else the first line stays.
        const note = () => {
          // After a refresh, the same file is at the top as if it was chosen.
          if (list !== document.querySelector(".cards")) { list = document.querySelector(".cards"); watching.chosen = tools.current(); up = false; }
          const card = watching.chosen && tools.card(watching.chosen);
          let node = card && Math.abs(from(card)) < 1 ? card : tools.first();
          // US-072: without a line, who scrolls up keeps the end of the last card.
          const byEnd = up && panel().scrollTop > 0 && node !== card && node?.matches(".card");
          if (byEnd) node = cards().findLast(card => card.getBoundingClientRect().height > 0 && from(card) < panel().clientHeight);
          for (const asked of waiting.keys()) waiting.set(asked, { top: from(asked), visible: from(asked) + asked.offsetHeight > 0 && from(asked) < panel().clientHeight });
          last = node && { node, byEnd, top: from(node), end: from(node) + node.offsetHeight, followed: from(node) < 0 && node.nextElementSibling?.matches(".card") && from(node.nextElementSibling) < panel().clientHeight };
          // It can still get there with its own detail.
          if (card && node !== card && card.querySelector(".loading")) last = undefined;
        };
        const look = () => {
          if (!going) return;
          // A person waits for the content that takes the place of a notice. Its
          // header stays, and only what follows it can move.
          let asked = false;
          for (const [card, { top, visible }] of waiting) {
            if (card.isConnected && card.querySelector(".load-diff")) continue;
            waiting.delete(card);
            if (!card.isConnected || !visible) continue;
            if (Math.abs(from(card) - top) >= 1 && top + card.offsetHeight >= 46) moves.push(`the header of ${card.dataset.fileId}: ${top} to ${from(card)}`);
            asked ||= Boolean(last && (last.node === card || card.compareDocumentPosition(last.node) & Node.DOCUMENT_POSITION_FOLLOWING));
          }
          if (last?.byEnd && last.node.isConnected) {
            const end = from(last.node) + last.node.offsetHeight;
            // Above the start there is nothing that could make up for a shorter file.
            const atStart = panel().scrollTop === 0 && end < last.end;
            // Of two files in one frame, the first can show a line above the other one.
            // From then on that line stays, and the other file grows from its header.
            const line = tools.first();
            const read = Math.abs(from(last.node) - last.top) < 1 && !line.matches(".card") && Boolean(line.compareDocumentPosition(last.node) & Node.DOCUMENT_POSITION_FOLLOWING);
            if (Math.abs(end - last.end) >= 1 && !asked && !atStart && !read) moves.push(`the end of ${last.node.dataset.fileId}: ${last.end} to ${end}`);
          } else if (last && last.node.isConnected && last.node.getClientRects().length > 0) {
            const now = from(last.node);
            // Without a line, a card ends where it ended if it became too short to be
            // seen, or if its header is above and other cards are visible below it.
            const height = last.node.offsetHeight;
            const short = last.node.matches(".card") && Math.abs(now + height - last.end) < 1 && (last.followed || last.top + height < 46);
            if (Math.abs(now - last.top) >= 1 && !short && !asked) moves.push(`${last.node.textContent.slice(0, 40)}: ${last.top} to ${now}`);
          }
          note();
          requestAnimationFrame(look);
        };
        const watching = {
          chosen: undefined,
          // Runs what a person does, which can move the code. Its effect is over
          // when it returns.
          person(act) {
            const chosen = watching.chosen;
            act();
            if (watching.chosen && watching.chosen !== chosen) up = false;
            note();
          },
          // Not every change of the position is one of the person: the viewer also
          // makes good for what an action moves.
          scroll(by) {
            const at = panel().scrollTop;
            panel().scrollTop = at + by;
            if (panel().scrollTop !== at) up = panel().scrollTop < at;
          },
          asked(card) { waiting.set(card, {}); },
          end() { going = false; return moves; },
        };
        look();
        return watching;
      },
    };
  });
  const idle = () => child.waitForFunction(() => window.tools.idle());
  return { child, idle, inside: (action, value) => child.evaluate(action, value) };
}
// Every request of the viewer. Replies can be made to wait.
async function panelRequests(page) {
  const requests = { calls: [], delay: undefined, details: () => requests.calls.filter(call => call.op === "diff:detail").map(call => call.fileId) };
  await page.route("**/api/rpc", async route => {
    const call = route.request().postDataJSON();
    requests.calls.push(call);
    await requests.delay?.(call);
    await route.continue().catch(() => {});
  });
  return requests;
}
const pause = (least, most) => { let seed = 7; return () => new Promise(resolve => { seed = seed * 1103515245 % 2147483647; setTimeout(resolve, least + seed % (most - least)); }); };
const connected = async (page, what) => check(await page.locator("#status").textContent() === "Session connected", `the session goes on: ${what}`);

async function panelLoads({ page, frame, engine }) {
  const { inside, idle } = await panelTools(page);
  await idle();
  const requests = await panelRequests(page);
  // The comparison is read again, now with every request seen.
  await refreshed(frame);
  await idle();
  const list = await frame.locator(".card").evaluateAll(cards => cards.map(card => card.dataset.fileId));
  same(await frame.locator(".file-button").evaluateAll(buttons => buttons.map(button => button.dataset.fileId)), list, "one card for each file, in the order of the list");
  check(list.length === panelFiles && await frame.locator(".card h2").count() === panelFiles, "one heading for each file");
  same(await frame.locator(".card").evaluateAll(cards => cards.every(card => card.getAttribute("aria-label") === card.querySelector("h2").textContent)), true, "a card is named by its path");
  const start = requests.details();
  same(start, list.slice(0, start.length), "the first files, in their order");
  check(start.length >= 3 && start.length <= 8, `only files near the visible part: ${start.length}`);
  await inside(() => window.tools.frames(30));
  check(requests.details().length === start.length, "nothing more without scrolling");
  await connected(page, "start");

  // A jump far down loads the files there, and none on the way.
  await inside(() => { window.tools.panel().scrollTop = window.tools.panel().scrollHeight * 0.6; });
  await idle();
  const jumped = requests.details().slice(start.length).map(fileId => list.indexOf(fileId));
  check(jumped.length > 0 && jumped.length <= 12 && Math.min(...jumped) > 30, `only the files at the new place: ${jumped}`);
  check(new Set(requests.details()).size === requests.details().length, "no file is read twice");

  // The end, by the wheel, the keyboard and the scroll bar.
  const atEnd = () => inside(() => { const node = window.tools.panel(); return node.scrollTop + node.clientHeight >= node.scrollHeight - 1; });
  const complete = async how => {
    await idle();
    check(await inside(() => { const last = window.tools.cards().at(-1), box = last.getBoundingClientRect(); return !last.querySelector(".loading") && box.bottom <= innerHeight && innerHeight - box.bottom < 40; }), `the last file ends the panel, by ${how}`);
    check(await inside(() => document.querySelector(".room").offsetHeight) === 0, `no empty room at the end, by ${how}`);
    await connected(page, how);
  };
  const reach = async (how, step, frames = 1) => {
    await inside(() => { window.tools.panel().scrollTop = 0; });
    await inside(() => window.tools.frames(2));
    let place = -1, still = 0;
    for (let index = 0; index < 1500; index++) {
      await step(index);
      await inside(count => window.tools.frames(count), frames);
      if (await atEnd() && await inside(() => window.tools.idle())) {
        // A file that loaded just now can have moved the end.
        await inside(() => window.tools.frames(3));
        if (await atEnd()) break;
      }
      // Seldom (about 1 of 100 runs), WebKit ignores all turns down before the end.
      // Its own copy of the position is then beyond the end, for a reason that is not
      // known. A turn up ends that. It must not go unseen.
      const now = await inside(() => window.tools.panel().scrollTop);
      still = now === place ? still + 1 : 0;
      place = now;
      if (engine === "webkit" && how === "the wheel" && still === 60) {
        console.log(`  NOTE webkit ignored 60 turns of the wheel at ${now}`);
        await page.mouse.wheel(0, -300);
        still = 0;
      }
    }
    check(await atEnd(), `the end is reached by ${how}`);
    await complete(how);
  };
  await page.mouse.move(800, 400);
  await reach("the wheel", () => page.mouse.wheel(0, 1500));
  await inside(() => { window.tools.panel().scrollTop = 0; });
  await inside(() => window.tools.frames(2));
  await frame.locator(".card").first().locator("code.line-text").first().click();
  // A press during the movement of an earlier one can have no effect.
  // WebKit often stops up to 50 pixels before the end if the content grows while End
  // scrolls, also on a page without any script that scrolls. A key upwards helps.
  const again = index => engine === "webkit" && index % 10 === 9;
  await reach("the keyboard", index => page.keyboard.press(index < 12 ? "Space" : again(index) ? "PageUp" : "End"), 12);
  await reach("the scroll bar", () => inside(() => { window.tools.panel().scrollTop += 20000; }));
  check(new Set(requests.details()).size === requests.details().length, "no file is read twice");
  check(await frame.locator("[id]").evaluateAll(nodes => new Set(nodes.map(node => node.id)).size === nodes.length), "no ID twice");
  check(await frame.locator(".diff-row, .split-row").count() > 500, "many rows are there");
  if (engine === "chromium") console.log(`  requests at the start ${start.length}, after the jump ${jumped.length}`);
}
panelLoads.panel = true;

// The code does not move by itself: after a jump, and while the reader scrolls up
// into files that are loaded at that moment. Checked in every frame.
async function panelStays({ page, frame }) {
  const { inside, idle } = await panelTools(page);
  await idle();
  const requests = await panelRequests(page);
  for (const [split, least, most] of [[true, 0, 0], [true, 40, 160], [false, 20, 90]]) {
    await frame.getByRole("button", { name: split ? "Side by side" : "Unified", exact: true }).click();
    await refreshed(frame);
    requests.delay = most ? pause(least, most) : undefined;
    const what = `${split ? "side by side" : "unified"}, replies after ${least} to ${most} ms`;
    const before = requests.details().length;
    const result = await inside(async () => {
      const { tools } = window, panel = tools.panel();
      panel.scrollTop = panel.scrollHeight * 0.7;
      const watch = tools.watch();
      const until = async (test, limit) => { for (let frame = 0; frame < limit && !test(); frame++) await tools.frames(1); return test(); };
      await until(tools.idle, 900);
      const jumped = watch.end();
      // Upwards, a few pixels in each frame, and with short stops.
      const up = tools.watch(), wrong = [];
      let steps = 0, seen = new Set();
      for (; steps < 900 && panel.scrollTop > 0 && seen.size < 16; steps++) {
        up.person(() => {
          const node = tools.first(), top = tools.from(node), at = panel.scrollTop;
          up.scroll(-67);
          const moved = tools.from(node) - top;
          if (Math.abs(moved - (at - panel.scrollTop)) >= 1) wrong.push([moved, at - panel.scrollTop]);
        });
        await tools.frames(steps % 40 === 39 ? 12 : 1);
        seen.add(tools.current());
      }
      return { jumped, moves: up.end(), wrong, steps, seen: seen.size };
    });
    same([result.jumped, result.moves, result.wrong], [[], [], []], `nothing moves, ${what}`);
    check(result.seen >= 10 && requests.details().length - before >= 8, `many files were passed: ${result.seen} in ${result.steps} steps, ${what}`);
    await connected(page, what);
  }
  requests.delay = undefined;

  // US-072: the reader scrolls up faster than files load, until only places of
  // files can be seen. The end of the last one stays where it is, and that file
  // loads first, so nothing between it and the reader is skipped.
  let release;
  const held = new Promise(resolve => { release = resolve; });
  await refreshed(frame);
  await frame.locator(".file-button").last().click();
  await idle();
  requests.delay = () => held;
  const seenCards = () => inside(() => {
    const { tools } = window, height = tools.panel().clientHeight;
    return tools.cards().map((card, index) => ({ index, loading: Boolean(card.querySelector(".loading")), top: tools.from(card), end: tools.from(card) + card.offsetHeight })).filter(({ top, end }) => end > 0 && top < height);
  });
  let places = [];
  for (let step = 0; step < 200 && !(places.length > 1 && places.every(card => card.loading)); step++) {
    await inside(async () => { window.tools.panel().scrollBy(0, -200); await window.tools.frames(2); });
    places = await seenCards();
  }
  check(places.length > 1 && places.every(card => card.loading), "only places of files that are not loaded");
  const lowest = places.at(-1);
  release();
  requests.delay = undefined;
  await idle();
  const now = (await seenCards()).at(-1);
  check(now.index === lowest.index && !now.loading && Math.abs(now.end - lowest.end) < 1, `the end of the last file stays for who scrolls up: ${JSON.stringify([lowest, now])}`);
  await connected(page, "faster than the files");

  // The wheel, which scrolls on its own thread. A line moves only with it: down.
  await refreshed(frame);
  requests.delay = pause(10, 80);
  await inside(() => { window.tools.panel().scrollTop = window.tools.panel().scrollHeight * 0.5; });
  await page.mouse.move(800, 400);
  await inside(() => {
    const { tools } = window;
    let last, going = true;
    window.back = [];
    const look = () => {
      if (!going) return;
      if (last?.node.isConnected) {
        // Without a line, the end of the last card moves only with the wheel.
        const by = tools.from(last.node) - last.top, ends = by + last.node.offsetHeight - last.height;
        const moved = last.node.matches(".card") ? ends : by;
        if (moved < -1 || moved > 700) window.back.push(`${last.node.className} ${Math.round(by)}, its end ${Math.round(ends)}`);
      }
      let node = tools.first();
      if (node.matches(".card")) node = tools.cards().findLast(card => tools.from(card) < tools.panel().clientHeight);
      last = { node, top: tools.from(node), height: node.offsetHeight };
      requestAnimationFrame(look);
    };
    look();
    window.stopLooking = () => { going = false; return window.back; };
  });
  for (let turn = 0; turn < 60; turn++) { await page.mouse.wheel(0, -120); await inside(() => window.tools.frames(1)); }
  await idle();
  same(await inside(() => window.stopLooking()), [], "no jump back during the wheel");
  await connected(page, "wheel");
}
panelStays.panel = true;

// How the panel keeps its place where the files give it a reason to move.
async function panelPlaces({ page, frame }) {
  const { inside, idle } = await panelTools(page);
  await idle();
  const requests = await panelRequests(page);
  const button = number => frame.locator(".file-button").and(frame.getByTitle(nameOf(number), { exact: true }));
  const idOf = number => button(number).getAttribute("data-file-id");
  const fold = async number => inside(fileId => window.tools.card(fileId).querySelector(".fold").click(), await idOf(number));
  const topOf = async number => inside(fileId => window.tools.from(window.tools.card(fileId)), await idOf(number));
  const isLoaded = async number => inside(fileId => !window.tools.card(fileId).querySelector(".loading"), await idOf(number));
  const loaded = async number => child(page).waitForFunction(fileId => !window.tools.card(fileId).querySelector(".loading"), await idOf(number));
  const room = () => inside(() => document.querySelector(".room").offsetHeight);
  const scroll = async by => { await inside(by => { window.tools.panel().scrollTop += by; }, by); await inside(() => window.tools.frames(2)); await idle(); };
  // Replies for some files wait until they are released.
  const holding = async (...numbers) => {
    const gates = new Map();
    for (const number of numbers) {
      let release;
      const held = new Promise(resolve => { release = resolve; });
      gates.set(await idOf(number), { held, release });
    }
    requests.delay = call => call.op === "diff:detail" ? gates.get(call.fileId)?.held : undefined;
    return async number => gates.get(await idOf(number)).release();
  };

  check(await inside(() => [...document.querySelectorAll(".diff-row, .split-row")].every(row => Number.isInteger(row.getBoundingClientRect().height))), "rows are whole pixels high");
  check(await inside(() => ["none", undefined].includes(getComputedStyle(window.tools.panel()).overflowAnchor)), "the browser does not move the code too");

  // The last file is collapsed at the end of the panel. Its header comes to the
  // top, with empty room below, which goes as the reader scrolls away from it.
  for (let turn = 0; turn < 4; turn++) await scroll(1e7);
  check(await topOf(100) < -100, "within the last file");
  await fold(100);
  check(Math.abs(await topOf(100)) < 1 && await room() > 300, `the collapsed header stays in view: ${[await topOf(100), await room()]}`);
  await scroll(-200);
  const less = await room();
  await scroll(-2000);
  check(less > 0 && less < 500 && await room() === 0, `the empty room goes: ${[less, await room()]}`);

  // A chosen file is above one that is loaded already, whose lines are visible
  // while the chosen one still loads.
  await refreshed(frame);
  await idle();
  await fold(61);
  await button(62).click();
  await idle();
  check(await isLoaded(62) && !await isLoaded(61), "only the lower one is loaded");
  let release = await holding(61);
  await button(61).click();
  check(Math.abs(await topOf(61)) < 1 && !await isLoaded(61), "chosen, and still loading");
  await release(61);
  await loaded(61);
  check(Math.abs(await topOf(61)) < 1, `the chosen header stays above loaded lines: ${await topOf(61)}`);
  requests.delay = undefined;

  // A chosen file near the end, where the panel cannot scroll far enough.
  const nearEnd = async () => {
    await inside(() => { window.tools.panel().scrollTop = 0; });
    await refreshed(frame);
    await idle();
    for (const number of [99, 100]) await fold(number);
    const release = await holding(96, 97, 98);
    await button(97).click();
    await inside(() => window.tools.frames(2));
    const top = await topOf(97);
    check(top > 5 && !await isLoaded(97), `it cannot get to the top: ${top}`);
    return { release, top };
  };
  let end = await nearEnd();
  await end.release(97);
  await loaded(97);
  const own = await topOf(97);
  check(own > 5 && !await isLoaded(96) && !await isLoaded(98), `nor with its own detail: ${own}`);
  // Only the end of the file before it is visible, and no line of code. What
  // follows that end stays when the file loads.
  check(await topOf(96) < 0, "the header of the earlier file is above");
  await end.release(96);
  await loaded(96);
  check(Math.abs(await topOf(97) - own) < 1, `an earlier file does not push it down: ${own} to ${await topOf(97)}`);
  await end.release(98);
  await loaded(98);
  check(Math.abs(await topOf(97) - own) < 1, `another file does not take it there later: ${own} to ${await topOf(97)}`);
  await idle();
  requests.delay = undefined;
  // The same after something that the person did in another file.
  end = await nearEnd();
  await fold(99);
  check(Math.abs(await topOf(97) - end.top) < 1, `an action does not take it there: ${end.top} to ${await topOf(97)}`);
  for (const number of [96, 97, 98]) await end.release(number);
  await idle();
  requests.delay = undefined;

  // Hiding the list changes the width of the code. The first line stays where it
  // is, also at the start of the panel, if something above it changes its height.
  await inside(() => {
    window.tools.panel().scrollTop = 0;
    window.style = new CSSStyleSheet();
    document.adoptedStyleSheets = [window.style];
    window.style.replaceSync(".list-hidden .card:first-child .detail-bar { margin-bottom: 30px; }");
  });
  await inside(() => window.tools.frames(2));
  const firstLine = await inside(() => window.tools.from(window.tools.first()));
  for (let turn = 0; turn < 2; turn++) {
    await frame.locator(".list-button").click();
    check(Math.abs(await inside(() => window.tools.from(window.tools.first())) - firstLine) < 1, "the first line stays when the list is hidden or shown");
  }

  // Heights that are not whole pixels, such as with a zoom: many small roundings
  // do not add up.
  await inside(() => window.style.replaceSync(".card:not(.collapsed) { padding-bottom: 10.4px; }"));
  await button(62).click();
  await idle();
  await scroll(200);
  const drift = await inside(() => {
    const { tools } = window, node = tools.first(), top = tools.from(node), above = tools.cards().slice(40, 55);
    for (const card of above) card.querySelector(".fold").click();
    return tools.from(node) - top;
  });
  check(Math.abs(drift) < 1, `small roundings do not add up: ${drift}`);
  await connected(page, "places");
}
panelPlaces.panel = true;

// WebKit keeps its own copy of the position for the wheel. If the viewer scrolls
// by more than the panel can, and the panel grows in the same frame, that copy
// stays beyond the place on the screen, and the next turn jumps.
async function panelTurns({ page, frame }) {
  const { inside, idle } = await panelTools(page);
  await idle();
  const button = number => frame.locator(".file-button").and(frame.getByTitle(nameOf(number), { exact: true }));
  const position = () => inside(() => window.tools.panel().scrollTop);
  const settled = async () => {
    let last = -1;
    for (let turn = 0; turn < 50 && last !== await position(); turn++) { last = await position(); await inside(() => window.tools.frames(12)); }
    return position();
  };
  for (const split of [false, true]) {
    await frame.getByRole("button", { name: split ? "Side by side" : "Unified", exact: true }).click();
    for (const [what, number, by] of [["the last file", 100, -240], ["the first file", 1, 240], ["a file near the end, and growth in the same frame", 98, -240]]) {
      await refreshed(frame);
      await idle();
      await page.mouse.move(800, 400);
      // The first file is chosen from the end, so that the panel scrolls up to it.
      if (number === 1) { await button(100).click(); await idle(); await settled(); }
      if (number === 98) {
        await inside(names => {
          const { tools } = window;
          const cards = names.map(name => tools.cards().find(card => card.getAttribute("aria-label") === name));
          for (const card of cards.slice(1)) card.querySelector(".fold").click();
          document.querySelector(`.file-button[data-file-id="${cards[0].dataset.fileId}"]`).click();
          for (const card of cards.slice(1)) card.querySelector(".fold").click();
        }, [98, 99, 100].map(nameOf));
      } else await button(number).click();
      await idle();
      const before = await settled();
      const line = await inside(() => { window.line = window.tools.first(); return window.tools.from(window.line); });
      await page.mouse.move(800, 400);
      await page.mouse.wheel(0, by);
      await child(page).waitForFunction(before => window.tools.panel().scrollTop !== before, before);
      await settled();
      // The panel can move by another distance, if a file above loads meanwhile.
      const moved = await inside(() => window.tools.from(window.line));
      check(Math.abs(moved - line + by) < 1, `one turn after ${what}, ${split ? "side by side" : "unified"}: the code moved by ${moved - line}`);
    }
  }
  await connected(page, "turns");
}
panelTurns.panel = true;

async function panelChoice({ page, frame }) {
  const { inside, idle } = await panelTools(page);
  await idle();
  const requests = await panelRequests(page);
  const button = number => frame.locator(".file-button").and(frame.getByTitle(nameOf(number), { exact: true }));
  const idOf = number => button(number).getAttribute("data-file-id");
  const headerOf = fileId => inside(fileId => Math.round(window.tools.from(window.tools.card(fileId)) * 100) / 100, fileId);
  const state = fileId => inside(fileId => {
    const { tools } = window;
    return { top: Math.abs(tools.from(tools.card(fileId))) < 1, current: tools.current() === fileId, currents: document.querySelectorAll("[aria-current]").length, focus: document.activeElement?.dataset.fileId === fileId, pressed: document.querySelectorAll(".file-button[aria-pressed]").length };
  }, fileId);
  const chosen = { top: true, current: true, currents: 1, focus: true, pressed: 0 };
  // Every frame while the files around the chosen one load.
  const steady = fileId => inside(async fileId => {
    const { tools } = window, off = [];
    for (let frame = 0; frame < 600 && !tools.idle(); frame++) {
      const top = tools.from(tools.card(fileId));
      if (Math.abs(top) >= 1 || tools.current() !== fileId) off.push([top, tools.current()]);
      await tools.frames(1);
    }
    return off;
  }, fileId);

  for (const [what, number] of [["near the end", 90], ["far above", 11], ["next to it", 12], ["a binary file", 63], ["a closed file", 45]]) {
    requests.delay = pause(20, 80);
    const fileId = await idOf(number);
    const sent = requests.calls.length;
    const loaded = await inside(fileId => !window.tools.card(fileId).querySelector(".loading"), fileId);
    await button(number).click();
    same(await state(fileId), chosen, `the chosen file, ${what}`);
    same(await steady(fileId), [], `its header stays, ${what}`);
    same(await state(fileId), chosen, `the chosen file after the others, ${what}`);
    const next = requests.calls.slice(sent).map(call => call.fileId);
    check(loaded ? !next.includes(fileId) : next.indexOf(fileId) >= 0 && next.indexOf(fileId) <= 1, `it is requested next, ${what}: ${next}`);
    check(await frame.locator("#status").textContent() === "Comparison ready", "choosing says nothing in the status");
  }

  // The reader scrolls: then the file at the top is the current one, and in view in the list.
  await page.mouse.move(800, 400);
  await page.mouse.wheel(0, 900);
  await child(page).waitForFunction(fileId => window.tools.current() !== fileId, await idOf(45));
  for (const share of [0.2, 0.9, 0.5]) {
    await inside(share => { window.tools.panel().scrollTop = window.tools.panel().scrollHeight * share; }, share);
    await idle();
    await inside(() => window.tools.frames(2));
    const { expected, current, shown } = await inside(() => {
      const { tools } = window;
      const row = document.querySelector("[aria-current=true]").getBoundingClientRect(), list = document.querySelector(".file-panel").getBoundingClientRect(), head = document.querySelector(".file-head").getBoundingClientRect();
      return { expected: tools.cards().find(card => tools.from(card) + card.offsetHeight > 1).dataset.fileId, current: tools.current(), shown: row.top >= head.bottom - 1 && row.bottom <= list.bottom + 1 };
    });
    check(expected === current && shown, `the file at the top is the current one: ${[expected, current, shown]}`);
  }

  // The last file cannot reach the top. It is the current one until the reader scrolls.
  const last = await idOf(100);
  await button(100).click();
  await idle();
  const end = await state(last);
  same([end.current, end.currents, end.focus], [true, 1, true], "the last file is the current one");
  const place = await headerOf(last);
  await inside(() => window.tools.frames(5));
  check(await headerOf(last) === place && await inside(() => document.querySelector(".room").offsetHeight) === 0, "it stays, without empty room");
  await page.mouse.move(800, 400);
  await page.mouse.wheel(0, -200);
  await child(page).waitForFunction(fileId => window.tools.current() !== fileId, last);

  // A collapsed file is expanded, and one in a closed folder is chosen before the
  // folder closes: the folder is marked.
  const collapsedId = await idOf(21);
  await button(21).click();
  await idle();
  await inside(fileId => window.tools.card(fileId).querySelector(".fold").click(), collapsedId);
  check(await inside(fileId => window.tools.card(fileId).classList.contains("collapsed"), collapsedId), "collapsed");
  await button(80).click();
  await idle();
  await button(21).click();
  same(await state(collapsedId), chosen, "a collapsed file");
  check(!await inside(fileId => window.tools.card(fileId).classList.contains("collapsed"), collapsedId), "it is expanded");
  const closing = folder(frame, "area-07");
  await closing.click();
  await inside(() => { const { tools } = window; const card = tools.cards().find(card => card.getAttribute("aria-label").startsWith("area-07/f-064")); tools.panel().scrollTop += tools.from(card) + 5; });
  await inside(() => window.tools.frames(2));
  await idle();
  check(await closing.evaluate(node => node.classList.contains("marked")) && await frame.locator("[aria-current]").count() === 0, "the closed folder of the current file is marked");
  await closing.click();
  await button(66).click();
  same(await state(await idOf(66)), chosen, "a file of the folder that is open again");

  // Several choices while a reply waits: the present request ends, and then the
  // last choice is next.
  await refreshed(frame);
  await idle();
  let release;
  const held = new Promise(resolve => { release = resolve; });
  const reached = gate(call => call.op === "diff:detail");
  requests.delay = call => { void reached.hold(call); return held; };
  const sent = requests.calls.length;
  await button(31).click();
  await within(reached.waiting, 8000);
  for (const number of [71, 42, 88, 52]) await button(number).click();
  const lastId = await idOf(52);
  same(await state(lastId), chosen, "the last choice is shown at once");
  check(await frame.locator(`.card[data-file-id="${lastId}"] .loading`).isVisible(), "while it loads, it says so");
  release();
  requests.delay = undefined;
  same(await steady(lastId), [], "it stays");
  await idle();
  const order = requests.details().slice(-(requests.calls.length - sent));
  same(order.slice(0, 2), [await idOf(31), lastId], "the present request, and then the last choice");
  for (const number of [71, 88]) check(!order.includes(await idOf(number)), "an earlier choice is not read");

  // A choice during a refresh, and the same path after it.
  const refreshing = gate(call => call.op === "diff:refresh");
  requests.delay = refreshing.hold;
  await frame.locator("#refresh").click();
  await within(refreshing.waiting, 8000);
  await button(34).click();
  same(await state(await idOf(34)), chosen, "a file can be chosen during a refresh");
  refreshing.release();
  await frame.locator("#status").filter({ hasText: "Comparison refreshed" }).waitFor();
  await idle();
  const again = await state(await idOf(34));
  same([again.top, again.current], [true, true], "the same path is at the top after a refresh");
  await inside(() => { window.tools.panel().scrollTop = 0; });
  await refreshed(frame);
  check(await inside(() => window.tools.panel().scrollTop) === 0 && await inside(() => window.tools.current() === window.tools.cards()[0].dataset.fileId), "the beginning stays the beginning");
  await connected(page, "choices");
}
panelChoice.panel = true;
const child = page => page.frames().find(candidate => candidate !== page.mainFrame());

// What a person asks for, while files load by themselves.
async function panelActions({ page, frame, repository: { conflict, git } }) {
  const { inside, idle } = await panelTools(page);
  await idle();
  const requests = await panelRequests(page);
  const button = number => frame.locator(".file-button").and(frame.getByTitle(nameOf(number), { exact: true }));
  const cardOf = number => frame.locator(`article[aria-label="${nameOf(number)}"]`);
  const status = text => frame.locator("#status").filter({ hasText: text }).waitFor();
  const disabled = locator => locator.evaluateAll(nodes => nodes.map(node => node.getAttribute("aria-disabled")).join());
  await button(45).click();
  await idle();
  // The reader scrolls, and a file further up waits for its reply.
  const first = gate(call => call.op === "diff:detail" && !call.open);
  requests.delay = first.hold;
  await inside(() => { window.tools.panel().scrollTop -= 900; });
  await within(first.waiting, 8000);
  const load = cardOf(45).locator(".load-diff");
  same([await disabled(load), await disabled(frame.locator("#refresh")), await frame.locator("#status").textContent()], ["false", "false", "Comparison ready"], "a file that loads by itself disables nothing and says nothing");
  await load.evaluate(node => { node.focus({ preventScroll: true }); node.click(); });
  await status("Reading file detail…");
  same([await disabled(load), await disabled(frame.locator("#refresh"))], ["true", "true"], "while an action waits, no other one can be asked for");
  const waiting = requests.calls.length;
  await load.evaluate(node => node.click());
  await frame.locator("#refresh").evaluate(node => node.click());
  check(requests.calls.length === waiting, "nothing is sent early");
  requests.delay = undefined;
  first.release();
  await cardOf(45).locator(".diff-table").waitFor();
  await status("Comparison ready");
  const next = requests.calls[waiting];
  same([next.op, next.open], ["diff:detail", true], "the action goes before the files that load by themselves");
  check(await cardOf(45).evaluate(node => document.activeElement === node.querySelector(".detail-content")), "the focus goes to the loaded diff");

  // Hidden lines in one file, while another file has its own.
  await button(10).click();
  await idle();
  const before = await cardOf(10).locator(".diff-row, .split-row").count();
  await cardOf(10).locator(".gap-button").first().click();
  await status(/^Showing /);
  const rows = await cardOf(10).locator(".diff-row, .split-row").count();
  check(rows > before, "lines shown");
  await button(20).click();
  await idle();
  await button(10).click();
  check(await cardOf(10).locator(".diff-row, .split-row").count() === rows, "an earlier file keeps its lines");

  // A refresh that fails keeps everything, and files go on loading.
  conflict("conflicted.txt");
  await frame.locator("#refresh").click();
  await status("such as unresolved conflicts");
  check(await cardOf(10).locator(".diff-row, .split-row").count() === rows, "a failed refresh keeps the lines");
  await inside(() => { window.tools.panel().scrollTop = window.tools.panel().scrollHeight * 0.8; });
  await idle();
  check((await frame.locator("#status").textContent()).includes("such as unresolved conflicts"), "files that load do not replace the message");
  git("rm", "--quiet", "--cached", "conflicted.txt");
  await refreshed(frame);
  await idle();
  await connected(page, "actions");
}
panelActions.panel = true;

// Anything in any order, against the real host, which ends the session after a
// request that does not follow. The code moves only when a person does something.
async function panelAnything({ page, frame, engine }) {
  const { inside, idle } = await panelTools(page);
  const requests = await panelRequests(page);
  let seed = 52;
  requests.delay = () => new Promise(resolve => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; setTimeout(resolve, (seed >>> 0) % 70); });
  const result = await inside(async () => {
    const { tools } = window;
    let seed = 1952;
    const random = limit => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; return (seed >>> 0) % limit; };
    const counts = {};
    const watch = tools.watch(), lost = [];
    const visible = selector => [...document.querySelectorAll(selector)].filter(node => { const box = node.getBoundingClientRect(); return box.height > 0 && box.top >= 44 && box.bottom <= innerHeight; });
    let scrolled = false;
    for (let step = 0; step < 500; step++) {
      const kind = ["scroll", "scroll", "scroll", "far", "choose", "gap-button", "gap-button", "whole-function", "whole-function", "expand", "load-diff", "load-diff", "fold", "view", "refresh", "list"][random(16)];
      if (["refresh", "fold"].includes(kind) && random(3)) continue;
      // The browser tells the viewer once in a frame that the panel was scrolled. Two
      // movements in one frame that end where they began are not seen by it, and of
      // others it sees only the sum. A click between them changes nothing about that.
      const scrolls = ["scroll", "far", "load-diff"].includes(kind);
      if (scrolls && scrolled) { await tools.frames(1); scrolled = false; }
      scrolled ||= scrolls;
      watch.person(() => {
        const panel = tools.panel();
        const click = (name, nodes) => {
          const node = nodes[random(nodes.length)];
          if (!node || node.getAttribute("aria-disabled") === "true") return;
          counts[name] = (counts[name] ?? 0) + 1;
          const before = document.querySelector("#status").textContent;
          const card = node.closest(".card");
          node.click();
          if (name === "choose") watch.chosen = node.dataset.fileId;
          if (name === "load-diff") watch.asked(card);
          // An enabled button of an action always answers at once.
          if (["gap-button", "whole-function", "expand", "load-diff", "refresh"].includes(name) && !document.querySelector("#status").textContent.startsWith("Re")) lost.push(`${name}: ${before}`);
        };
        const place = panel.scrollTop;
        if (kind === "scroll") watch.scroll(random(1200) - 600);
        else if (kind === "far") watch.scroll(random(panel.scrollHeight) - panel.scrollTop);
        else if (kind === "choose") click(kind, [...document.querySelectorAll(".file-button")]);
        else if (kind === "view") click(kind, [...document.querySelectorAll(".view-switch button")]);
        else if (kind === "refresh") click(kind, [...document.querySelectorAll("#refresh")]);
        else if (kind === "list") click(kind, [...document.querySelectorAll(".list-button")]);
        else if (kind === "load-diff") {
          const [node] = [...document.querySelectorAll(".load-diff")].slice(random(3));
          if (node) watch.scroll(tools.from(node.closest(".card")) - random(200));
          click(kind, visible(".load-diff"));
        }
        else click(kind, visible(`.${kind}`));
        if (scrolls && panel.scrollTop !== place) watch.chosen = undefined;
      });
      const frames = random(4) === 0 ? 1 + random(15) : random(3);
      await tools.frames(frames);
      if (frames > 0) scrolled = false;
    }
    return { counts, moves: watch.end(), lost };
  });
  same([result.moves, result.lost], [[], []], "nothing moves by itself, and no click is lost");
  requests.delay = undefined;
  await idle();
  await connected(page, "anything");
  if (engine === "chromium") console.log(`  ${requests.calls.length} requests, ${JSON.stringify(result.counts)}`);
}
panelAnything.panel = true;

// Every kind of detail between others, and one copy from two files.
async function panelKinds({ page, frame, repository: { git } }) {
  const { inside, idle } = await panelTools(page);
  await idle();
  const button = path => frame.locator(".file-button").and(frame.getByTitle(path, { exact: true }));
  const cardOf = path => frame.locator(`article[aria-label="${path}"]`);
  // One file cannot be shown.
  const failing = await button("six.js").getAttribute("data-file-id");
  await page.route("**/api/rpc", async route => {
    const call = route.request().postDataJSON();
    if (call.op !== "diff:detail" || call.fileId !== failing) return route.fallback();
    await route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ v: 11, id: call.id, result: { id: call.resource, generation: call.generation, fileId: call.fileId, detail: { kind: "unavailable", reason: "limit" } } }) });
  });
  await refreshed(frame);
  await idle();
  const expected = [["empty.txt", null, ""], ["moved here.txt", "Metadata change", "Renamed from moved.txt|Mode changed from Regular file (100644) to Executable file (100755)"], ["package-lock.json", "Diff not loaded", ""],
    ["points", "Symbolic link targets", ""], ["vendor", "Submodule references", ""], ["six.js", "Diff unavailable", ""]];
  for (const [path, heading, said] of expected) {
    await button(path).click();
    await idle();
    const card = cardOf(path);
    same([await card.locator(".notice h3").allTextContents(), (await card.locator(".facts p").allTextContents()).join("|")], [heading ? [heading] : [], said], `the detail and facts of ${path}`);
    check(await card.locator("h2").count() === 1 && await card.locator(".loading").count() === 0, `one loaded card: ${path}`);
  }
  // The reader goes through all of them.
  for (const fileId of await inside(() => window.tools.cards().map(card => card.dataset.fileId))) {
    await inside(fileId => { window.tools.panel().scrollTop += window.tools.from(window.tools.card(fileId)); }, fileId);
    await inside(() => window.tools.frames(2));
    await idle();
  }
  check(await cardOf("seven.js").locator(".diff-row, .split-row").count() > 0, "a file next to one that cannot be shown");
  check(await frame.locator(".loading").count() === 0, "all of them are loaded");
  check(await frame.locator("[id]").evaluateAll(nodes => new Set(nodes.map(node => node.id)).size === nodes.length), "no ID twice");
  await connected(page, "kinds");

  // One file is a panel too.
  await page.unroute("**/api/rpc");
  git("reset", "--quiet", "HEAD");
  git("add", "seven.js");
  await refreshed(frame);
  await idle();
  same([await frame.locator(".card").count(), await inside(() => window.tools.panel().scrollTop), await inside(() => window.tools.current())], [1, 0, "f1"], "one file");
}
panelKinds.panel = true;

async function panelCopies({ page, frame }) {
  const { inside, idle } = await panelTools(page);
  await idle();
  const lineOf = number => (line, word) => panelLine(number, line, word);
  const first = lineOf(41), second = lineOf(42);
  for (const split of [true, false]) {
    await frame.getByRole("button", { name: split ? "Side by side" : "Unified", exact: true }).click();
    await frame.locator(".file-button").and(frame.getByTitle(nameOf(42), { exact: true })).click();
    await idle();
    for (const side of ["new", "old"]) {
      const word = side === "new" ? "after" : "same";
      const cell = text => frame.locator(split ? `code.line-text[data-side=${side}]` : `.diff-row.${side === "new" ? "addition" : "deletion"} code.line-text`).filter({ hasText: text });
      const copied = await dragged(page, frame, cell(first(88, word)).first(), split ? cell(second(8, word)).first() : frame.locator(".diff-row.context code.line-text").filter({ hasText: second(5, "same") }));
      const lines = copied.split("\n").filter(Boolean);
      if (split) same(lines, [first(88, word), first(89, word), first(90, word), ...[4, 5, 6].map(line => second(line, "same")), second(7, word), second(8, word)], `the ${side} side of two files`);
      else {
        check(lines.every(line => /^file 4[12] line \d+ (same|after)/.test(line)), `only code, unified, ${side}: ${JSON.stringify(lines)}`);
        check([first(88, word), first(90, word), second(4, "same"), second(5, "same")].every(line => lines.includes(line)), `the lines of both files, unified, ${side}`);
      }
      await inside(() => getSelection().removeAllRanges());
    }
  }
}
panelCopies.panel = true;

// The times are from the viewer itself, up to the next frame.
async function measured(page, what) {
  const { inside, idle } = await panelTools(page);
  await inside(() => {
    window.timed = async (act, done) => {
      const started = performance.now();
      act();
      while (!done()) await new Promise(resolve => { const observer = new MutationObserver(() => { observer.disconnect(); resolve(); }); observer.observe(document.body, { subtree: true, childList: true, attributes: true }); });
      await new Promise(resolve => requestAnimationFrame(() => setTimeout(resolve)));
      return Math.round(performance.now() - started);
    };
  });
  const first = await inside(() => Math.round(window.firstFileAt));
  await idle();
  const one = await inside(() => {
    const { tools } = window, id = tools.cards().at(-9).dataset.fileId;
    return window.timed(() => document.querySelector(`.file-button[data-file-id="${id}"]`).click(), () => !tools.card(id).querySelector(".loading"));
  });
  await idle();
  // Down through the whole panel. In each frame, less than the files that load ahead.
  const scrolling = await inside(async () => {
    const { tools } = window, panel = tools.panel(), tasks = [];
    const observer = new PerformanceObserver(list => tasks.push(...list.getEntries().map(entry => entry.duration)));
    if (PerformanceObserver.supportedEntryTypes.includes("longtask")) observer.observe({ type: "longtask" });
    panel.scrollTop = 0;
    let longest = 0, frames = 0, last = await new Promise(requestAnimationFrame);
    while (frames < 6000 && (panel.scrollTop + panel.clientHeight < panel.scrollHeight - 1 || !tools.idle())) {
      panel.scrollBy(0, 250);
      const now = await new Promise(requestAnimationFrame);
      longest = Math.max(longest, now - last);
      last = now;
      frames++;
    }
    await new Promise(resolve => setTimeout(resolve));
    observer.disconnect();
    return { longest: Math.round(longest), frames, task: tasks.length ? Math.round(Math.max(...tasks)) : undefined };
  });
  // The rest, which a fast reader passed.
  await inside(async () => {
    const { tools } = window;
    for (let rounds = 0; rounds < 3000; rounds++) {
      const card = document.querySelector(".loading")?.closest(".card");
      if (!card) return;
      tools.panel().scrollTop += tools.from(card);
      do await tools.frames(1); while (!tools.idle());
    }
  });
  const all = await inside(() => ({ elements: document.querySelectorAll("*").length, rows: document.querySelectorAll(".diff-row, .split-row").length, loading: document.querySelectorAll(".loading").length }));
  check(all.loading === 0, "every file is loaded");
  await inside(() => { window.tools.panel().scrollTop = window.tools.panel().scrollHeight / 2; });
  await inside(() => window.tools.frames(3));
  const views = [];
  for (const name of ["Unified", "Side by side"]) views.push(await inside(name => window.timed(() => [...document.querySelectorAll(".view-switch button")].find(button => button.textContent === name).click(), () => true), name));
  const step = await inside(async () => {
    const { tools } = window, panel = tools.panel();
    let longest = 0, last = await new Promise(requestAnimationFrame);
    for (let index = 0; index < 60; index++) { panel.scrollBy(0, -250); const now = await new Promise(requestAnimationFrame); longest = Math.max(longest, now - last); last = now; }
    return Math.round(longest);
  });
  const folding = await inside(() => window.timed(() => window.tools.cards().find(card => window.tools.from(card) > 0).querySelector(".fold").click(), () => true));
  console.log(`  MEASURE ${what}: first file ${first} ms after the viewer starts, one more file ${one} ms, longest frame while files load ${scrolling.longest} ms${scrolling.task === undefined ? "" : ` (longest task ${scrolling.task} ms)`} and when all are loaded ${step} ms, unified ${views[0]} ms, side by side ${views[1]} ms, collapsing one ${folding} ms, ${all.rows} rows, ${all.elements} elements`);
  await connected(page, what);
}
// The time when the first file can be seen, from the start of the viewer.
const markFirstFile = page => page.addInitScript(() => {
  if (parent === window) return;
  const observer = new MutationObserver(() => {
    if (!document.querySelector(".card") || document.querySelector(".card .loading")?.closest(".card") === document.querySelector(".card")) return;
    observer.disconnect();
    requestAnimationFrame(() => setTimeout(() => { window.firstFileAt = performance.now(); }));
  });
  observer.observe(document, { childList: true, subtree: true });
});
async function panelSpeed({ page }) {
  await child(page).waitForFunction(() => window.firstFileAt);
  await measured(page, `${panelFiles} files`);
}
panelSpeed.panel = true;
panelSpeed.before = markFirstFile;

async function largePanel(page, launch) {
  const backend = await generatedBackend(page, 2000, true);
  await markFirstFile(page);
  await page.goto(launch, { waitUntil: "domcontentloaded" });
  const frame = page.frameLocator("iframe");
  await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
  await child(page).waitForFunction(() => window.firstFileAt);
  check(await frame.locator(".card").count() === 2000 && await frame.locator(".card h2").count() === 2000, "a card for each file");
  // One change renders only its own card: the others keep their elements, and
  // Preact does not look at them.
  await measured(page, "2,000 files of one line");
  check(new Set(backend.calls.filter(call => call.op === "diff:detail").map(call => call.fileId)).size === 2000 && backend.calls.filter(call => call.op === "diff:detail").length === 2000, "each file is read once");
}

// The captures of US-052, in both views and widths.
async function panelCaptures({ page, frame, engine }) {
  if (!visual || engine !== "chromium") return;
  const { inside, idle } = await panelTools(page);
  const requests = await panelRequests(page);
  await idle();
  for (const width of [1280, 600]) {
    await page.setViewportSize({ width, height: 720 });
    // Up to 640 pixels there is one view.
    for (const split of width > 640 ? [true, false] : [false]) {
      const shot = async name => { await inside(() => window.tools.frames(2)); await capture(page, `${name}-${split ? "side-by-side" : "unified"}-${width}`, panelDirectory); };
      const scrollToFile = (number, below) => inside(([path, below]) => { const { tools } = window; tools.panel().scrollTop += tools.from(tools.cards().find(card => card.getAttribute("aria-label") === path)) - below; }, [nameOf(number), below]);
      const place = async (number, below) => { for (let turn = 0; turn < 3; turn++) { await scrollToFile(number, below); await inside(() => window.tools.frames(2)); await idle(); } };
      if (width > 640) await frame.getByRole("button", { name: split ? "Side by side" : "Unified", exact: true }).click();
      await refreshed(frame);
      await inside(() => { window.tools.panel().scrollTop = 0; });
      await idle();
      await shot("start");
      await place(2, 24);
      await shot("next-file");
      // There the list is opened first, and the choice closes it.
      if (width <= 640) await frame.locator(".list-button").click();
      await frame.locator(".file-button").and(frame.getByTitle(nameOf(68), { exact: true })).click();
      await idle();
      await shot("jump");
      await place(3, 200);
      await shot("binary-between");
      await place(5, 200);
      await shot("closed-between");
      const held = gate(call => call.op === "diff:detail");
      requests.delay = held.hold;
      await scrollToFile(81, 150);
      await within(held.waiting, 8000);
      await shot("loading");
      requests.delay = undefined;
      held.release();
      await idle();
    }
  }
}
panelCaptures.panel = true;

async function main() {
  let failed = false;
  const engines = Object.entries({ chromium, firefox, webkit }).filter(([name]) => only === undefined || name === only);
  if (engines.length === 0) throw new Error("--engine must be chromium, firefox or webkit");
  for (const [name, engine] of engines) {
    let browser;
    let demo;
    let stage = "browser launch";
    try {
      // For captures, Chromium draws each frame completely. Redrawing only parts
      // of one can change the edge of a round corner by one level of color, so
      // that two immediate captures of one page differ.
      browser = await engine.launch({ headless: true, timeout: 10000, args: visual && name === "chromium" ? ["--disable-partial-raster"] : [] });
      console.log(name + " " + browser.version());

      stage = "malformed launch";
      demo = await startDemo();
      await context(browser, async page => {
        await page.goto(demo.origin + "/#ticket=invalid", { waitUntil: "domcontentloaded" });
        await page.locator("#status").filter({ hasText: "Missing or invalid launch ticket" }).waitFor();
        check(await page.locator("iframe").count() === 0, "missing viewer");
        check(await page.evaluate(() => location.hash === ""), "invalid fragment cleared");
      });
      console.log("  PASS " + stage);

      stage = "normal launch and host-mediated RPC";
      await context(browser, async page => {
        const operations = [];
        page.on("request", request => {
          if (request.method() !== "POST") return;
          const path = new URL(request.url()).pathname;
          if (path === "/api/session/redeem" || path === "/api/rpc") {
            operations.push({ path, fromHost: request.frame() === page.mainFrame(), call: path === "/api/rpc" ? request.postDataJSON() : undefined });
          }
        });
        const diagnostics = [];
        page.on("pageerror", () => diagnostics.push("pageerror"));
        page.on("console", message => { if (/content security policy|violates.*policy|refused to (?:load|apply|execute)/i.test(message.text())) diagnostics.push("CSP"); });
        const frame = await ready(page, demo.launch);
        check(operations.length === 6 && operations.slice(1).map(item=>item.call.op).join(",") === "session:read,diff:manifest,diff:detail,diff:detail,diff:detail", "the first three files requested");
        check(await frame.locator(".list-button[aria-expanded=true]").count() === 1 && await frame.getByRole("searchbox").count() === 1, "the demo has the filter and the button");
        check((await page.locator(".host-bar").boundingBox()).height <= 32 && (await headerState(frame)).height <= 48, "slim headers in the demo");
        const selections = await inspectDetails(frame, visual && name === "chromium" ? () => capture(page,"text-diff") : undefined, visual && name === "chromium" ? () => capture(page, "link-detail") : undefined);
        if (visual && name === "chromium") await capture(page, "binary-detail");
        check(diagnostics.length === 0, "no page errors or CSP diagnostics");
        const loaded = [...new Set(["f1", "f2", "f3", ...selections])];
        check(operations.length === 3 + loaded.length && operations.every(item => item.fromHost), "host-only requests");
        check(operations.slice(3).every((item,i)=>item.call.op === "diff:detail" && item.call.open === false && item.call.after === 0 && item.call.resource === "demo-a" && item.call.generation === 1 && item.call.fileId === loaded[i]), "one generation-bound detail request for each file");
        check(operations[0].path === "/api/session/redeem" &&
          operations.slice(1).every(item => item.path === "/api/rpc"), "operation order");
        console.log("  PASS " + stage);
        stage = "reload requires new invocation";
        await page.reload({ waitUntil: "domcontentloaded" });
        await page.locator("#status").filter({ hasText: "Missing or invalid launch ticket" }).waitFor();
        check(await page.locator("iframe").count() === 0, "reload denies viewer");
      });
      console.log("  PASS " + stage);

      stage = "reused launch denied";
      await context(browser, async page => {
        await page.goto(demo.launch, { waitUntil: "domcontentloaded" });
        await page.locator("#status").filter({ hasText: "Launch ticket denied or expired" }).waitFor();
        check(await page.locator("iframe").count() === 0, "replay denies viewer");
      });
      console.log("  PASS " + stage);
      await demo.stop();
      demo = undefined;

      for (const [title, scenario] of [["2,000 file list through generated pages", largeList], ["2,000 files in one panel", largePanel], ["unlisted comparison state", unlistedList], ["closed files", closedFiles], ["long diff in pages", longDiff],
        ["the deepest tree through generated pages", deepTree],
        ["2,000 long Korean names through generated pages", koreanList],
        ["first view on a phone", phoneStart], ["first view at 1099 pixels", firstView(1099)], ["first view at 1100 pixels", firstView(1100)]]) {
        stage = title;
        demo = await startDemo();
        await context(browser, page => scenario(page, demo.launch, name));
        console.log("  PASS " + stage);
        await demo.stop();
        demo = undefined;
      }

      for (const [title, args, text, scenario, prepare] of [
        ["committed comparison of a repository", ["main", hostile.branch], `main → ${shownBranch} (since they diverged)`, committedComparison],
        ["direct comparison of a repository", ["main", "HEAD", "--mode", "direct"], "main → HEAD", directComparison],
        ["staged comparison of a repository", ["HEAD", "INDEX"], "HEAD → staged changes", stagedComparison],
        ["refreshed comparison of a repository", ["HEAD", "INDEX"], "HEAD → staged changes", refreshedComparison],
        ["working copy comparison of a repository", ["HEAD", "WORK"], "HEAD → working copy", workingComparison, prepareWorking],
        ["missing final newline across pages", ["HEAD", "INDEX"], "HEAD → staged changes", unfinishedComparison, prepareUnfinished],
        ["shortened lines of a repository", ["HEAD", "INDEX"], "HEAD → staged changes", shortenedComparison, prepareShortened],
        ["marks inside edited lines", ["HEAD", "INDEX"], "HEAD → staged changes", marksComparison, prepareMarks],
        ["side by side view", ["HEAD", "INDEX"], "HEAD → staged changes", sideBySideComparison, prepareSides],
        ["functions that changed", ["HEAD", "INDEX"], "HEAD → staged changes", outlineComparison, prepareOutline],
        ["edited lines next to their new version", ["HEAD", "INDEX"], "HEAD → staged changes", editedLines, prepareEdits],
        ["a line beside the lines it was split into", ["HEAD", "INDEX"], "HEAD → staged changes", splitLines, prepareSplit],
        ["names in the rows of hidden lines", ["HEAD", "INDEX"], "HEAD → staged changes", namedRows, prepareNamed],
        ["the inner function that changed", ["HEAD", "INDEX"], "HEAD → staged changes", innerFunctions, prepareInner],
        ["unchanged lines on request", ["HEAD", "INDEX"], "HEAD → staged changes", contextComparison, prepareContext],
        ["the wait after many unchanged lines", ["HEAD", "INDEX"], "HEAD → staged changes", contextWait, prepareContext],
        ["whole functions side by side", ["HEAD", "INDEX"], "HEAD → staged changes", wholeFunctions(true), prepareWhole],
        ["whole functions in the unified view", ["HEAD", "INDEX"], "HEAD → staged changes", wholeFunctions(false), prepareWhole],
        ["shortened lines side by side", ["HEAD", "INDEX"], "HEAD → staged changes", shortenedSides, prepareShortened],
        ["code as it is, and the bar", ["HEAD", "INDEX"], "HEAD → staged changes", codeAsItIs, prepareCode],
        ["headers that give space to the code", ["HEAD", "INDEX"], "HEAD → staged changes", slimHeaders, prepareHeaders],
        ["the changed files as a tree", ["HEAD", "INDEX"], "HEAD → staged changes", treeComparison, prepareTree],
        ["hiding the list of files", ["HEAD", "INDEX"], "HEAD → staged changes", hidingList, prepareTree],
        ["the list and the bar on a phone", ["HEAD", "INDEX"], "HEAD → staged changes", phoneList, prepareTree],
        ["international names", ["HEAD", "INDEX"], "HEAD → staged changes", internationalNames, prepareNames],
        ["names with spaces", ["HEAD", "INDEX"], "HEAD → staged changes", spacedNames, prepareSpaces],
        ["a file as one card", ["HEAD", "INDEX"], "HEAD → staged changes", cardComparison, prepareCard],
        ["files that load near the visible part", ["HEAD", "INDEX"], "HEAD → staged changes", panelLoads, preparePanel],
        ["code that stays while files load", ["HEAD", "INDEX"], "HEAD → staged changes", panelStays, preparePanel],
        ["places where the panel has a reason to move", ["HEAD", "INDEX"], "HEAD → staged changes", panelPlaces, preparePanel],
        ["a turn of the wheel after a choice", ["HEAD", "INDEX"], "HEAD → staged changes", panelTurns, preparePanel],
        ["choosing a file of the panel", ["HEAD", "INDEX"], "HEAD → staged changes", panelChoice, preparePanel],
        ["actions while files load", ["HEAD", "INDEX"], "HEAD → staged changes", panelActions, preparePanel],
        ["anything in any order", ["HEAD", "INDEX"], "HEAD → staged changes", panelAnything, preparePanel],
        ["anything in any order with functions", ["HEAD", "INDEX"], "HEAD → staged changes", panelAnything, prepareWhole],
        ["every kind of detail in one panel", ["HEAD", "INDEX"], "HEAD → staged changes", panelKinds, prepareCard],
        ["a copy from two files", ["HEAD", "INDEX"], "HEAD → staged changes", panelCopies, preparePanel],
        ["the times of the panel", ["HEAD", "INDEX"], "HEAD → staged changes", panelSpeed, preparePanel],
        ...visual ? [["the look of the panel", ["HEAD", "INDEX"], "HEAD → staged changes", panelCaptures, preparePanel]] : [],
        ["hostile names", ["HEAD", "INDEX"], "HEAD → staged changes", hostileInternationalNames, prepareHostileNames],
        ["hostile and deep names in the tree", ["HEAD", "INDEX"], "HEAD → staged changes", hostileTree, prepareHostileTree],
      ]) {
        stage = title;
        await repositoryComparison(browser, name, args, text, scenario, prepare);
        console.log("  PASS " + stage);
      }

      stage = "browser credential hygiene and DOM isolation";
      demo = await startDemo();
      await context(browser, async page => {
        // Observe the synthetic response within the test runner only. Neither
        // credential is ever passed to the viewer or written to an artifact.
        const redemption = page.waitForResponse(response =>
          new URL(response.url()).pathname === "/api/session/redeem" && response.status() === 200);
        const operations = [];
        page.on("request", request => {
          if (request.method() === "POST" && new URL(request.url()).pathname === "/api/rpc") {
            operations.push({host: request.frame() === page.mainFrame(), call: request.postDataJSON()});
          }
        });
        const [frame, response] = await Promise.all([ready(page, demo.launch), redemption]);
        const { token } = await response.json();
        const ticket = new URL(demo.launch).hash.slice("#ticket=".length);
        check(typeof token === "string" && /^[0-9a-f]{64}$/.test(token), "session token shape");
        const child = page.frames().find(candidate => candidate !== page.mainFrame());
        check(child && await child.evaluate(() => {
          try {
            void parent.document;
            return false;
          } catch (error) {
            return error.name === "SecurityError";
          }
        }), "opaque viewer cannot read host DOM");
        for (const observed of [await page.content(), page.url(), await child.content(), child.url()]) {
          check(!observed.includes(ticket) && !observed.includes(token), "credential-free DOM and current URL");
        }
        const storage = await page.context().storageState({ indexedDB: true });
        check(storage.cookies.length === 0 && storage.origins.every(origin =>
          origin.localStorage.length === 0 && !origin.indexedDB?.length), "no persistent browser state");
        check(await page.evaluate(() => sessionStorage.length === 0), "no host session storage");
        console.log("  PASS " + stage);

        stage = "repeated authorized read";
        const selected = await selectFile(frame,"src/greeting.ts");
        check(operations.length === 6 && operations.every(item=>item.host), "initial RPCs from host");
        await frame.locator(".fold").click();
        check(await frame.locator(".fold").getAttribute("aria-expanded") === "false", "collapsed before reading again");
        await frame.locator("#read").click();
        await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
        await fileShown(frame, fileButton(frame, "src/greeting.ts"));
        check(await frame.locator(".fold").getAttribute("aria-expanded") === "true", "reading again expands");
        check(operations.length === 9 && operations.every(item=>item.host), "repeated RPCs from host");
        check(operations.at(-1).call.fileId === selected, "reread requested previous selected detail");
        check(await frame.locator("#diff").textContent() === "Synthetic comparison A: added greeting", "repeated synthetic text");
        check(await frame.locator(`.file-button[data-file-id="${selected}"]`).getAttribute("aria-current") === "true", "same-generation selection preserved");
        check(await frame.locator(".diff-table").count() === 1, "same-generation detail preserved");
        console.log("  PASS " + stage);

        stage = "ordinary iframe reload revokes viewer";
        // Schedule an ordinary reload in the viewer itself. Assigning an
        // unchanged src is not a navigation in every engine.
        await child.evaluate(() => { setTimeout(() => location.reload(), 0); });
        await page.locator("#status").filter({ hasText: "Viewer changed" }).waitFor();
        check(await page.locator("iframe").count() === 0, "viewer removed after reload");
        check(operations.length === 9, "no new RPC after ordinary reload");
      });
      console.log("  PASS " + stage);
      await demo.stop();
      demo = undefined;

      stage = "expired session unavailable on read";
      demo = await startDemo(["--session-ttl", "5s"]);
      await context(browser, async page => {
        const frame = await ready(page, demo.launch);
        check(await within(demo.exit, 8000) === 0, "session expires with controlled exit");
        await frame.locator("#read").click({ noWaitAfter: true });
        await page.locator("#status").filter({ hasText: "Backend unavailable" }).waitFor();
        check(await page.locator("iframe").count() === 0, "expiry revokes viewer on next read");
      });
      console.log("  PASS " + stage);
      await demo.stop();
      demo = undefined;

      stage = "backend loss reported on read";
      demo = await startDemo();
      await context(browser, async page => {
        const frame = await ready(page, demo.launch);
        await demo.stop();
        await frame.locator("#read").click({ noWaitAfter: true });
        await page.locator("#status").filter({ hasText: "Backend unavailable" }).waitFor();
        check(await page.locator("iframe").count() === 0, "backend loss revokes viewer");
        check(!(await page.locator("body").textContent()).includes("src/greeting.ts"), "obsolete data cleared");
        for (const width of [600, 1280]) {
          await page.setViewportSize({ width, height: 720 });
          check((await page.locator(".host-bar").boundingBox()).height <= 32, `the host bar of a closed session at ${width}`);
        }
        if (visual && name === "chromium") await capture(page, "backend-unavailable");
      });
      console.log("  PASS " + stage);
    } catch (error) {
      // Browser exceptions can contain the single-use launch URL. Print only
      // the stage and the lines of this file, never the message.
      const lines = [...String(error?.stack).matchAll(/\/app\.mjs:(\d+):\d+\)?$/gm)].map(match => match[1]);
      console.log(`  FAIL ${name} ${stage} (app.mjs line ${lines.slice(0, 4).join(" < ") || "unknown"})`);
      failed = true;
    } finally {
      try {
        await demo?.stop();
      } catch {
        console.log("  FAIL demo cleanup");
        failed = true;
      }
      try {
        await browser?.close();
      } catch {
        console.log("  FAIL browser cleanup");
        failed = true;
      }
    }
  }
  if (failed) process.exitCode = 1;
}

await main();
