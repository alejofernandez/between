// Actual compiled synthetic application. SR-05, SR-06, SR-09, SR-15–SR-24.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { mkdir, writeFile } from "node:fs/promises";
import { chromium, firefox, webkit } from "playwright";
import { createRepository, hostile } from "./repository.mjs";

const executable = fileURLToPath(new URL("../../target/debug/between", import.meta.url));
const visual = process.argv.includes("--visual");
const visualDirectory = new URL("../../test-results/us-017/", import.meta.url);
const listDirectory = new URL("../../test-results/us-022/", import.meta.url);
const closedDirectory = new URL("../../test-results/us-024/", import.meta.url);
const longDirectory = new URL("../../test-results/us-029/", import.meta.url);
const refreshDirectory = new URL("../../test-results/us-033/", import.meta.url);
const workingDirectory = new URL("../../test-results/us-034/", import.meta.url);
const shortenedDirectory = new URL("../../test-results/us-036/", import.meta.url);
const marksDirectory = new URL("../../test-results/us-037/", import.meta.url);
const repositoryDirectory = new URL("../../test-results/us-031/", import.meta.url);

async function capture(page, name, directory = visualDirectory) {
  await page.evaluate(() => document.fonts.ready);
  const child = page.frames().find(frame => frame !== page.mainFrame());
  if (child) await child.evaluate(() => document.fonts.ready);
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

// Without a home folder, Between has no personal ignore file to read.
async function start(args, home) {
  const { HOME: _, ...environment } = process.env;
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
    await callback(page);
  } finally {
    await isolated.close();
  }
}

const demoComparison = { id: /^demo-a$/, text: "Synthetic comparison A: added greeting" };

async function ready(page, launch, comparison = demoComparison) {
  await page.goto(launch, { waitUntil: "domcontentloaded" });
  await page.locator("#status").filter({ hasText: "Session connected" }).waitFor();
  const iframe = page.locator("iframe");
  check(await iframe.count() === 1, "one iframe");
  check(await iframe.getAttribute("sandbox") === "allow-scripts", "opaque sandbox");
  check(await page.evaluate(() => location.hash === ""), "launch fragment removed");
  const frame = page.frameLocator("iframe");
  await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
  check(comparison.id.test(await frame.locator("#comparison").textContent()), "comparison id");
  const refreshes = comparison.refreshes === true;
  check(await frame.locator("#scopes").textContent() === `session:read, diff:read${refreshes ? ", diff:refresh" : ""}`, "scopes");
  check(await frame.locator("#refresh").count() === Number(refreshes) && await frame.locator("#read").count() === Number(!refreshes), "refresh only with its scope");
  check(await frame.locator("#diff").textContent() === comparison.text, "comparison text");
  const child = page.frames().find(candidate => candidate !== page.mainFrame());
  check(child && await child.evaluate(() => self.origin === "null"), "opaque origin");
  check(await frame.locator(".workspace").evaluate(node => getComputedStyle(node).display === "grid"), "embedded viewer stylesheet applied");
  return frame;
}

async function selectFile(frame, path, keyboard = false) {
  const button = frame.locator(".file-button").filter({ hasText: path });
  check(await button.count() === 1, "unique changed file");
  if (keyboard) await button.press("Enter"); else await button.click();
  await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
  check(await button.getAttribute("aria-pressed") === "true", "file selection");
  return await button.getAttribute("data-file-id");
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
  check(await frame.locator("#selected-path").textContent() === "assets/icon.bin", "first sorted file selected");
  selections.push(await selectFile(frame,"src/greeting.ts"));
  check(await frame.locator(".hunk").count() === 2, "multiple computed hunks visible");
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
  check((await frame.locator("#selected-path").textContent()).includes('<b>literal</b>'), "literal file path");
  check((await frame.locator("#selected-path").textContent()).includes("\\xff"), "invalid path byte escaped");
  check(await frame.locator("#selected-path b").count() === 0, "path remains text");
  check((await frame.locator(".line-text").first().textContent()).includes("\\u{202e}"), "bidi control escaped");
  selections.push(await selectFile(frame,"src/legacy.ts"));
  check(await frame.locator(".diff-row.deletion").count() === 1, "deleted file detail");
  selections.push(await selectFile(frame,"docs/overview.md"));
  check((await frame.locator(".metadata").textContent()).includes("docs/intro.md"), "rename old path");
  check((await frame.locator(".metadata").textContent()).includes("docs/overview.md"), "rename new path");
  selections.push(await selectFile(frame,"scripts/check.sh"));
  check((await frame.locator(".metadata").textContent()).includes("100755"), "mode change");
  selections.push(await selectFile(frame,"current"));
  check((await frame.locator(".reference-values").textContent()).includes("new\\xfe"), "link target bytes as text");
  await captureLink?.();
  selections.push(await selectFile(frame,"vendor/example"));
  check((await frame.locator(".reference-values").textContent()).includes("0f".repeat(20)), "gitlink ID");
  selections.push(await selectFile(frame,"config"));
  check((await frame.locator(".metadata").textContent()).includes("120000"), "type change mode");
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
  const kind = path => frame.locator(".file-button").filter({ hasText: path }).locator(".file-kind").textContent();
  const load = frame.locator("#load");
  check(await frame.locator("#selected-path").textContent() === "assets/icon.bin", "first file that is not closed selected");
  check(await kind("package-lock.json") === "Modified · Lockfile", "lockfile reason listed");
  check(await kind("data/records.csv") === "Modified · Large file" && await kind("data/archive.csv") === "Modified · Large file", "large reason listed");
  check(await kind("src/greeting.ts") === "Modified", "other files have no reason");

  await selectFile(frame, "package-lock.json");
  const described = await frame.locator("#closed-file").textContent();
  check(described.includes("Diff not loaded") && described.includes("Lockfiles are not loaded automatically"), "lockfile described");
  check(described.includes(" bytes" + "12".repeat(20)) && described.includes(" bytes" + "15".repeat(20)), "sizes and object IDs shown");
  check(described.includes("Each size is the one recorded for this comparison."), "recorded size stated");
  check(await frame.locator(".diff-row").count() === 0, "no content before a load");
  await shot("closed-lockfile");
  await load.press("Enter");
  await frame.locator(".hunk").waitFor();
  check((await frame.locator(".diff-row.addition").textContent()).includes("1.0.1"), "loaded lockfile diff");
  check(await rowKinds(frame.locator(".diff-row")) === "   -+   ", "deletion above its replacement");
  check(await frame.locator("body").evaluate(() => document.activeElement?.id) === "file-content", "focus moves to the loaded diff");
  await shot("opened-lockfile");

  await frame.locator("#read").click();
  await frame.locator("#closed-file").waitFor();
  check((await frame.locator("#selected-path").textContent()) === "package-lock.json" && await frame.locator(".diff-row").count() === 0, "reading again closes the file");

  await selectFile(frame, "data/records.csv");
  await shot("closed-large");
  await load.click();
  await frame.locator(".hunk").waitFor();
  check(await frame.locator(".diff-row.addition").count() === 2045, "loaded large diff");
  await selectFile(frame, "data/archive.csv");
  check((await frame.locator("#closed-file").textContent()).includes("above the 4 MiB limit") && await load.count() === 0, "too large to load");
  await shot("closed-above-limit");
  check(details.join(",") === "false,false,true,false,false,true,false", "only a load opens a file");
}

// A diff with two pages in the real demo: 2,048 rows, then 12 that start inside
// the same hunk. Rows, focus and scroll position stay while the second page loads.
async function longDiff(page, launch, engine) {
  const details = [];
  let backend = async route => route.continue();
  await page.route("**/api/rpc", async route => {
    const call = route.request().postDataJSON();
    if (call.op !== "diff:detail") return route.continue();
    details.push(`${call.open}:${call.after}`);
    return call.after > 0 ? backend(route, call) : route.continue();
  });
  const frame = await ready(page, launch);
  const shot = name => visual && engine === "chromium" ? capture(page, name, longDirectory) : undefined;
  const rows = frame.locator(".diff-row");
  const more = frame.locator("#more");
  const scroller = frame.locator(".file-detail");
  const focused = () => frame.locator("body").evaluate(() => document.activeElement?.id);
  // The scroll position, and where the last row of the first page is on screen.
  const position = () => scroller.evaluate(node => [node.scrollTop, node.querySelectorAll(".diff-row")[2047].getBoundingClientRect().top].join());
  const header = index => frame.locator(".hunk-header").nth(index).textContent();
  const firstPage = async () => {
    await frame.locator("#load").click();
    await more.waitFor();
    check(await rows.count() === 2048 && await frame.locator(".hunk").count() === 1, "first page shown at once");
    check(await frame.locator("#rows-shown").textContent() === "Showing 2,048 of 2,060 rows", "missing rows stated");
    check(await header(0) === "@@ -4999,3 +4999,2048 @@", "header for the rows loaded so far");
    await more.scrollIntoViewIfNeeded();
  };
  const complete = async () => {
    await rows.nth(2059).waitFor();
    check(await rows.count() === 2060 && await frame.locator(".hunk").count() === 2, "pieces appear as one hunk");
    check(await header(0) === "@@ -4999,6 +4999,2052 @@" && await header(1) === "@@ -13947,7 +15993,7 @@", "complete headers");
    check(await more.count() === 0 && await frame.locator("#rows-shown").count() === 0, "nothing more to show");
    const numbers = await frame.locator(".hunk").first().locator(".new-number").allTextContents();
    check(numbers.every((number, index) => Number(number) === 4999 + index), "every line once and in order");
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
  check(await focused() === "more" && await position() === before, "focus and scroll kept while reading");
  await page.keyboard.press("Enter");
  held.release();
  await complete();
  check(await focused() === "file-content" && await position() === before, "focus and scroll kept after reading");
  await shot("long-complete");
  check(details.join() === "false:0,false:0,true:0,true:2048", "one page for each request");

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
    body: JSON.stringify({ v: 7, id: call.id, result: { id: "demo-a", generation: 1, fileId: call.fileId, detail } }) });
  backend = async (route, call) => answer(route, call, { kind: "unavailable", reason: "changed" });
  await frame.locator("#read").click();
  await firstPage();
  await more.press("Enter");
  await frame.locator(".notice h3").filter({ hasText: "Diff unavailable" }).waitFor();
  check(await rows.count() === 0 && await more.count() === 0, "no rows of an unavailable diff");
  check(await focused() === "file-content", "focus kept on the unavailable state");
  await shot("long-unavailable");

  // A page that does not follow ends the session in the host.
  backend = async (route, call) => answer(route, call, { kind: "text", total: 2060, after: 2048, hunks: [{ oldStart: 5001, oldCount: 0, newStart: 7048, newCount: 1, continues: true,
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
const shownNewFile = "<b>new</b>\\xe2\\x80\\xae\\x1b[2J.txt";
const shownFile = "<script>alert(1)</script>\\x1b[2J.txt";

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
      const frame = await ready(page, session.launch, { id: /^[0-9a-f]{32}$/, text: `${shownFolder}: ${title}`, refreshes: args.includes("INDEX") || args.includes("WORK") });
      await scenario({ page, frame, repository, engine });
      check(await frame.locator("img, script[src='x'], #diff *, .file-path *, .line-text b, .line-text img").count() === 0, "repository text created no elements");
      check(problems.length === 0, "no script, page error or policy report");
    });
  } finally {
    try { await session?.stop(); } finally { repository.discard(); }
  }
}

async function listed(frame, expected) {
  const files = await frame.locator(".file-button").evaluateAll(buttons => buttons.map(button =>
    `${button.querySelector(".file-path").textContent}|${button.querySelector(".file-kind").textContent}`));
  check(files.sort().join("\n") === [...expected].sort().join("\n"), "changed files");
}

const topicFiles = ["Cargo.lock|Modified · Lockfile", `${shownFile}|Added`, "edited.txt|Modified", "image.bin|Modified",
  "long.txt|Added", "new name.txt|Renamed", "removed.txt|Deleted"];

async function committedComparison({ page, frame, engine }) {
  await listed(frame, topicFiles);
  const rows = frame.locator(".diff-row");
  const capturing = visual && engine === "chromium";
  await selectFile(frame, "edited.txt");
  check(await frame.locator(".diff-row.addition .line-text").textContent() === "<img src=x onerror=alert(1)>\\u{202e}", "hostile line shown as text");
  check(await frame.locator(".diff-row.deletion .line-text").textContent() === "two", "old line");
  if (capturing) await capture(page, "repository-text", repositoryDirectory);
  await selectFile(frame, "<script>");
  check(await frame.locator("#selected-path").textContent() === shownFile, "hostile file name shown as text");
  await selectFile(frame, "new name.txt");
  check((await frame.locator(".metadata").textContent()).includes("old name.txt"), "rename");
  await selectFile(frame, "removed.txt");
  check(await rows.count() === 1 && await frame.locator(".diff-row.deletion").count() === 1, "deletion");
  await selectFile(frame, "image.bin");
  check(await frame.locator(".notice h3").textContent() === "Binary file", "binary file");
  await selectFile(frame, "Cargo.lock");
  check(await rows.count() === 0, "closed file not loaded");
  await frame.locator("#load").click();
  await frame.locator(".hunk").waitFor();
  check((await frame.locator(".diff-row.addition").textContent()).includes("version = 2"), "closed file loaded");
  await selectFile(frame, "long.txt");
  for (const count of [4096, 5000]) {
    await frame.locator("#more").click();
    await rows.nth(count - 1).waitFor();
  }
  check(await rows.count() === 5000 && await frame.locator(".hunk").count() === 1 && await frame.locator("#more").count() === 0, "every page of a long diff");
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
  await listed(frame, expected);
  check(await frame.locator(".diff-row.addition .line-text").textContent() === "staged", "captured content");
  await selectFile(frame, "Cargo.lock");
  await frame.locator("#load").click();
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
  const pressed = () => frame.locator(".file-button[aria-pressed=true] .file-path").textContent();
  const added = () => frame.locator(".diff-row.addition .line-text").first().textContent();
  const shot = name => visual && engine === "chromium" ? capture(page, name, refreshDirectory) : undefined;
  const first = ["edited.txt|Modified", "Cargo.lock|Modified · Lockfile"];

  // Newly staged, changed and unstaged files, and a base branch that moved.
  await selectFile(frame, "edited.txt");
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
    await frame.locator(".file-button").first().click({ force: true });
    await button.focus();
  };
  await within(held.waiting, 8000);
  await waiting();
  held.release();
  await within(relisted.waiting, 8000);
  await waiting();
  relisted.release();
  await status("Comparison refreshed");
  hold = undefined;
  check(calls.map(call => `${call.op}:${call.generation}`).join() === "diff:refresh:1,diff:manifest:2,diff:detail:2", "one refresh");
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
  await frame.locator("#more").click();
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
  check(await pressed() === "edited.txt", "first file that is not closed");
  await selectFile(frame, "Cargo.lock");
  await frame.locator("#load").click();
  await frame.locator(".hunk").waitFor();
  await refresh("Comparison refreshed");
  await frame.locator("#closed-file").waitFor();
  check(await pressed() === "Cargo.lock" && await rows.count() === 0, "loaded file closed again");
  git("reset", "--quiet", "--hard", start);
  await refresh("Comparison refreshed");
  check(await frame.locator(".empty-list").count() === 1 && await frame.locator(".file-button").count() === 0, "empty comparison");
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
  check(await frame.locator("#selected-path").textContent() === shownNewFile, "hostile new file name shown as text");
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
  await frame.locator("#load").click();
  await frame.locator(".notice h3").filter({ hasText: "Diff unavailable" }).waitFor();
  check((await frame.locator(".detail-content").textContent()).includes("The working file no longer matches this comparison"), "changed closed file reported");

  await refresh("Comparison refreshed");
  const second = [".gitignore|Added", "Cargo.lock|Modified · Lockfile", "added later.txt|Added", "edited.txt|Modified", "image.bin|Deleted"];
  await listed(frame, second);
  await selectFile(frame, "Cargo.lock");
  await frame.locator("#load").click();
  await frame.locator(".hunk").waitFor();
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
  const rows = frame.locator(".diff-row");
  await rows.nth(2047).waitFor();
  check(await rows.count() === 2048 && await frame.locator(".diff-row.deletion").count() === 2048, "a page of deletions");
  check(await rows.last().locator(".line-ending").textContent() === " No newline", "old side ends on the first page");
  await frame.locator("#more").click();
  await rows.nth(2049).waitFor();
  check(await rowKinds(rows) === "-".repeat(2048) + "++", "additions after every deletion");
  check(await frame.locator(".hunk").count() === 1 && await frame.locator("#more").count() === 0, "one complete hunk");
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
    const box = node.getBoundingClientRect(), table = node.closest(".hunk-rows"), shown = table.getBoundingClientRect();
    return table.scrollLeft === 0 && box.width > 0 && box.left >= shown.left && box.right <= Math.min(shown.right, innerWidth);
  }));
  check(visible, "labels visible without scrolling sideways");
  for (const [kind, word] of [["deletion", "old"], ["addition", "<img"]]) {
    const shown = await frame.locator(`.diff-row.${kind} .line-text`).first().evaluate((cell, word) => {
      const text = [...cell.childNodes].find(node => node.nodeType === Node.TEXT_NODE && node.data.includes(word));
      const range = document.createRange();
      range.setStart(text, text.data.indexOf(word));
      range.setEnd(text, text.data.indexOf(word) + word.length);
      const box = range.getBoundingClientRect(), table = cell.closest(".hunk-rows"), visible = table.getBoundingClientRect();
      return table.scrollLeft === 0 && box.width > 0 && box.left >= visible.left && box.right <= Math.min(visible.right, innerWidth);
    }, word);
    check(shown, "first difference visible without scrolling sideways");
  }
  if (visual && engine === "chromium") await capture(page, "shortened-lines", shortenedDirectory);
}

// Generated RPC responses for lists the synthetic demo does not contain. The
// actual host and viewer validate them; the backend paging has its own HTTP test.
// US-037: one edit of each kind, each between unchanged lines. All text is invented.
const marked = [
  // [old line, new line, marked old parts, marked new parts]
  ['const fruit = "apple";', 'const fruit = "pear";', ["apple"], ["pear"]],
  ["send(first, last);", "send(first, middle, last);", [], ["middle, "]],
  ["\treturn fruit;", "    return fruit;", ["\\t"], ["    "]],
  ["let basket = 1;   // for now   ", "let basket = 1;", ["   // for now   "], []],
  ['status("🚀 ready");', 'status("🎉 ready");', ["🚀"], ["🎉"]],
  ['thumb("👍🏽", "❤️");', 'thumb("👍🏿", "💙");', ["👍🏽", "❤️"], ["👍🏿", "💙"]],
  ['place = "café cafe\u0301";', 'place = "cafè cafe\u0300";', ["café cafe\u0301"], ["cafè cafe\u0300"]],
  ['title = "<b>old</b> \u202e end";', 'title = "<i>new</i> \u2066 end";', ["b", "old", "b", "\\u{202e}"], ["i", "new", "i", "\\u{2066}"]],
  ["from 🇪🇸 to here", "from 🇪🇪 to here", ["🇪🇸"], ["🇪🇪"]],
  ["office = fi ffl waffle;", "office = fi ffl muffin;", ["waffle"], ["muffin"]],
  ["throw the whole thing away", "nothing(here, is, shared);", [], []],
];
const shownLine = line => line.replaceAll("\t", "\\t").replaceAll("\u202e", "\\u{202e}").replaceAll("\u2066", "\\u{2066}");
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
    const cell = node.querySelector(".line-text");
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
    return { row: box(node), cell: box(cell), table: node.closest(".hunk-rows").scrollWidth, characters };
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
    if (!/^rgb\(/.test(style.backgroundColor) || style.backgroundColor === getComputedStyle(node.closest(".diff-row")).backgroundColor) return 0;
    const [low, high] = [luminance(style.color), luminance(style.backgroundColor)].sort((a, b) => a - b);
    return (high + 0.05) / (low + 0.05);
  })));
}

async function marksComparison({ page, frame, engine }) {
  await listed(frame, ["notes.js|Modified", "paged.txt|Modified"]);
  await selectFile(frame, "notes.js");
  const rows = frame.locator(".diff-row");
  const shown = () => rows.evaluateAll(nodes => nodes.filter(node => !node.classList.contains("context")).map(node => [
    node.classList.contains("deletion") ? "-" : "+",
    node.querySelector(".line-text").textContent,
    [...node.querySelectorAll(".line-text .mark")].map(mark => mark.textContent),
  ]));
  const expected = [
    ...marked.flatMap(([old, next, oldMarks, newMarks]) => [["-", shownLine(old), oldMarks], ["+", shownLine(next), newMarks]]),
    ["-", "total = price * count;", ["count"]], ["+", "// rounding happens later", []], ["+", "total = price * quantity;", ["quantity"]],
  ];
  check(JSON.stringify(await shown()) === JSON.stringify(expected), "marked text, and complete lines");
  for (const [, text] of expected.slice(0, 4)) {
    check(await frame.getByRole("cell", { name: text.trim(), exact: true }).count() === 1, "a cell is named by its complete line");
  }
  check(await frame.locator(".line-text *:not(span.mark):not(.line-ending)").count() === 0, "only mark elements in lines");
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
      const cell = node.querySelector(".line-text");
      for (const mark of cell.querySelectorAll(".mark")) mark.replaceWith(mark.textContent);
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
  await frame.locator("#more").click();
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

async function generatedBackend(page, total, listed) {
  const backend = { calls: [], hold: undefined, sentAt: {} };
  await page.route("**/api/rpc", async route => {
    const call = route.request().postDataJSON();
    backend.calls.push(call);
    let result;
    if (call.op === "session:read") {
      result = { comparison: "demo-a", generation: 1, scopes: ["session:read", "diff:read"] };
    } else if (call.op === "diff:manifest") {
      const count = listed ? Math.min(pageFiles, total - call.after) : 0;
      result = { id: "demo-a", text: "Generated comparison", generation: 1, listed, total, after: call.after,
        files: Array.from({ length: count }, (_, index) => generatedFile(call.after + index + 1)) };
    } else {
      result = { id: "demo-a", generation: 1, fileId: call.fileId, detail: { kind: "text", total: 1, after: 0, hunks: [{ oldStart: 0, oldCount: 0, newStart: 1, newCount: 1, continues: false,
        rows: [{ kind: "addition", old: null, new: 1, text: `generated line for ${call.fileId}`, ending: "lf", cut: null }] }] } };
    }
    await backend.hold?.(call);
    backend.sentAt[`${call.op}:${call.after ?? call.fileId ?? ""}`] = Date.now();
    await route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ v: 7, id: call.id, result }) });
  });
  return backend;
}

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
  await page.goto(launch, { waitUntil: "domcontentloaded" });
  const frame = page.frameLocator("iframe");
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
  const button = id => frame.locator(`[data-file-id="${id}"]`);
  const shown = async id => {
    await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
    await frame.locator(".line-text").filter({ hasText: `generated line for ${id}` }).waitFor();
    check(await button(id).getAttribute("aria-pressed") === "true", "selection shown");
  };

  // Keyboard: focus and scroll position stay while the detail is read and shown.
  await button("f1500").focus();
  const before = await scrollTop();
  check(before > 0, "list scrolled");
  const detail = gate(call => call.op === "diff:detail" && call.fileId === "f1500");
  backend.hold = detail.hold;
  await page.keyboard.press("Enter");
  await within(detail.waiting, 8000);
  await frame.locator("#status").filter({ hasText: "Reading file detail" }).waitFor();
  check(await focused() === "f1500" && await scrollTop() === before, "focus and scroll kept while reading");
  detail.release();
  await shown("f1500");
  check(await focused() === "f1500" && await scrollTop() === before, "focus and scroll kept after reading");
  // WebKit on macOS moves focus to buttons with Option+Tab.
  await page.keyboard.press(engine === "webkit" && process.platform === "darwin" ? "Alt+Tab" : "Tab");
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
        if (!document.querySelector(".line-text")?.textContent.includes("generated line for f2000")) return;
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
  check(await page.locator("#status").textContent() === "Session connected", "session stays connected");
  if (visual && engine === "chromium") await capture(page, "list-unlisted", listDirectory);
  await frame.locator("#read").click();
  await ready();
  check(backend.calls.map(call => call.op).join(",") === "session:read,diff:manifest,session:read,diff:manifest", "read again, no detail requested");
}

async function main() {
  let failed = false;
  for (const [name, engine] of Object.entries({ chromium, firefox, webkit })) {
    let browser;
    let demo;
    let stage = "browser launch";
    try {
      browser = await engine.launch({ headless: true, timeout: 10000 });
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
        check(operations.length === 4 && operations.slice(1).map(item=>item.call.op).join(",") === "session:read,diff:manifest,diff:detail", "one initial file detail requested");
        const initial = operations[3].call.fileId;
        const selections = await inspectDetails(frame, visual && name === "chromium" ? () => capture(page,"text-diff") : undefined, visual && name === "chromium" ? () => capture(page, "link-detail") : undefined);
        if (visual && name === "chromium") await capture(page, "binary-detail");
        check(diagnostics.length === 0, "no page errors or CSP diagnostics");
        check(operations.length === 4 + selections.length && operations.every(item => item.fromHost), "host-only requests");
        check(operations.slice(3).every((item,i)=>item.call.op === "diff:detail" && item.call.open === false && item.call.after === 0 && item.call.resource === "demo-a" && item.call.generation === 1 && item.call.fileId === [initial,...selections][i]), "one generation-bound detail request per selection");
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

      for (const [title, scenario] of [["2,000 file list through generated pages", largeList], ["unlisted comparison state", unlistedList], ["closed files", closedFiles], ["long diff in pages", longDiff]]) {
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
        check(operations.length === 3 && operations.every(item=>item.host), "initial RPCs from host");
        const selected = await selectFile(frame,"src/greeting.ts");
        await frame.locator("#read").click();
        await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
        check(operations.length === 7 && operations.every(item=>item.host), "repeated RPCs from host");
        check(operations.at(-1).call.fileId === selected, "reread requested previous selected detail");
        check(await frame.locator("#diff").textContent() === "Synthetic comparison A: added greeting", "repeated synthetic text");
        check(await frame.locator(`[data-file-id="${selected}"]`).getAttribute("aria-pressed") === "true", "same-generation selection preserved");
        check(await frame.locator(".hunk").count() === 2, "same-generation detail preserved");
        console.log("  PASS " + stage);

        stage = "ordinary iframe reload revokes viewer";
        // Schedule an ordinary reload in the viewer itself. Assigning an
        // unchanged src is not a navigation in every engine.
        await child.evaluate(() => { setTimeout(() => location.reload(), 0); });
        await page.locator("#status").filter({ hasText: "Viewer changed" }).waitFor();
        check(await page.locator("iframe").count() === 0, "viewer removed after reload");
        check(operations.length === 7, "no new RPC after ordinary reload");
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
