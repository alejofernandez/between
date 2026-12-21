// Actual compiled synthetic application. SR-05, SR-06, SR-09, SR-15–SR-24.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { chromium, firefox, webkit } from "playwright";

const executable = fileURLToPath(new URL("../../target/debug/between", import.meta.url));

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
  const isolated = await browser.newContext();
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
  return frame;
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
            operations.push({ path, fromHost: request.frame() === page.mainFrame() });
          }
        });
        await ready(page, demo.launch);
        check(operations.length === 3 && operations.every(item => item.fromHost), "host-only requests");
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
            operations.push(request.frame() === page.mainFrame());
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
        check(operations.length === 2 && operations.every(Boolean), "initial RPCs from host");
        await frame.locator("#read").click();
        await frame.locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
        check(operations.length === 4 && operations.every(Boolean), "repeated RPCs from host");
        check(await frame.locator("#diff").textContent() === "Synthetic comparison A: added greeting", "repeated synthetic text");
        console.log("  PASS " + stage);

        stage = "ordinary iframe reload revokes viewer";
        // Schedule an ordinary reload in the viewer itself. Assigning an
        // unchanged src is not a navigation in every engine.
        await child.evaluate(() => { setTimeout(() => location.reload(), 0); });
        await page.locator("#status").filter({ hasText: "Viewer changed" }).waitFor();
        check(await page.locator("iframe").count() === 0, "viewer removed after reload");
        check(operations.length === 4, "no new RPC after ordinary reload");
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
