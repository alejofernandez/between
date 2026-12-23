// Actual compiled synthetic application. SR-05, SR-06, SR-09, SR-15–SR-24.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { mkdir, writeFile } from "node:fs/promises";
import { chromium, firefox, webkit } from "playwright";

const executable = fileURLToPath(new URL("../../target/debug/between", import.meta.url));
const visual = process.argv.includes("--visual");
const visualDirectory = new URL("../../test-results/us-017/", import.meta.url);

async function capture(page, name) {
  await page.evaluate(() => document.fonts.ready);
  const child = page.frames().find(frame => frame !== page.mainFrame());
  if (child) await child.evaluate(() => document.fonts.ready);
  const options = { animations: "disabled", caret: "hide" };
  const first = await page.screenshot(options);
  const second = await page.screenshot(options);
  await mkdir(visualDirectory, { recursive: true });
  await writeFile(new URL(`${name}.png`, visualDirectory), first);
  if (!first.equals(second)) {
    await writeFile(new URL(`${name}-repeat.png`, visualDirectory), second);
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

async function startDemo(options = []) {
  const child = spawn(executable, ["--demo", ...options], { stdio: ["ignore", "pipe", "ignore"] });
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
    throw new Error("could not initialize synthetic demo");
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

async function ready(page, launch) {
  await page.goto(launch, { waitUntil: "domcontentloaded" });
  await page.locator("#status").filter({ hasText: "Session connected" }).waitFor();
  const iframe = page.locator("iframe");
  check(await iframe.count() === 1, "one iframe");
  check(await iframe.getAttribute("sandbox") === "allow-scripts", "opaque sandbox");
  check(await page.evaluate(() => location.hash === ""), "launch fragment removed");
  const frame = page.frameLocator("iframe");
  await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
  check(await frame.locator("#comparison").textContent() === "demo-a", "comparison id");
  check(await frame.locator("#scopes").textContent() === "session:read, diff:read", "scopes");
  check(await frame.locator("#diff").textContent() === "Synthetic comparison A: added greeting", "synthetic text");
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

async function inspectDetails(frame, captureText, captureLink) {
  const selections = [];
  check(await frame.locator(".file-button").count() === 11, "changed files visible");
  check(await frame.locator("#selected-path").textContent() === "assets/icon.bin", "first sorted file selected");
  selections.push(await selectFile(frame,"src/greeting.ts"));
  check(await frame.locator(".hunk").count() === 2, "multiple computed hunks visible");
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
  check(await frame.locator(".notice h3").textContent() === "Diff unavailable", "unavailable file state");
  selections.push(await selectFile(frame,"src/empty.ts"));
  check(await frame.locator(".notice h3").textContent() === "Empty file", "empty file state");
  selections.push(await selectFile(frame,"assets/icon.bin"));
  check(await frame.locator(".notice h3").textContent() === "Binary file", "binary file state");
  return selections;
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
        check(operations.slice(3).every((item,i)=>item.call.op === "diff:detail" && item.call.resource === "demo-a" && item.call.generation === 1 && item.call.fileId === [initial,...selections][i]), "one generation-bound detail request per selection");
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
    } catch {
      // Browser exceptions can contain the single-use launch URL. Print only stage names.
      console.log("  FAIL " + name + " " + stage);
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
