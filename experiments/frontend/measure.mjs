// Normal synthetic rendering and interaction checks only. The browser
// navigation and transferable-port experiments from M0 are out of scope.
import { chromium, firefox, webkit } from "playwright";
import { createServer } from "node:http";
import { readFile, writeFile } from "node:fs/promises";
import assert from "node:assert/strict";

const candidates = ["vanilla", "preact", "lit"];
const smallPath = 'src/<b>literal</b>&"quotes".ts';
const literalText = '<em>literal markup</em> & "quotes"\r\n';
const largeRows = 4096;
const visibleLargeChanges = 2048;
const csp = "default-src 'none'; base-uri 'none'; form-action 'none'; object-src 'none'";
const assets = new Map(await Promise.all(candidates.map(async name => [name, await readFile(`dist/${name}.js`)])));
const css = await readFile("dist/style.css");
let origin;

const server = createServer((req, res) => {
  const path = req.url;
  const match = /^\/(host|viewer|bundle)\/(vanilla|preact|lit)(\.js)?$/.exec(path || "");
  const headers = { "cache-control": "no-store", "x-content-type-options": "nosniff" };
  if (req.method === "GET" && match) {
    const [, route, name, extension] = match;
    if (route === "host" && !extension) {
      res.writeHead(200, { ...headers, "content-type": "text/html; charset=utf-8", "content-security-policy": `${csp}; frame-src ${origin}/viewer/${name}; frame-ancestors 'none'` });
      res.end(`<!doctype html><meta charset="utf-8"><title>Synthetic frontend probe</title><iframe title="Diff viewer" width="1260" height="700" sandbox="allow-scripts" src="/viewer/${name}"></iframe>`);
      return;
    }
    if (route === "viewer" && !extension) {
      res.writeHead(200, { ...headers, "content-type": "text/html; charset=utf-8", "content-security-policy": `${csp}; script-src ${origin}/bundle/${name}.js; style-src ${origin}/style.css; frame-ancestors ${origin}` });
      res.end(`<!doctype html><html lang="en"><meta charset="utf-8"><title>Synthetic diff</title><link rel="stylesheet" href="/style.css"><div id="app"></div><script src="/bundle/${name}.js" defer></script></html>`);
      return;
    }
    if (route === "bundle" && extension) {
      res.writeHead(200, { ...headers, "content-type": "text/javascript" });
      res.end(assets.get(name));
      return;
    }
  }
  if (req.method === "GET" && path === "/style.css") {
    res.writeHead(200, { ...headers, "content-type": "text/css" });
    res.end(css);
    return;
  }
  res.writeHead(404, headers).end();
});

await new Promise((resolve, reject) => {
  server.once("error", reject);
  server.listen(0, "127.0.0.1", resolve);
});
origin = `http://127.0.0.1:${server.address().port}`;

const median = values => {
  const sorted = [...values].sort((a, b) => a - b);
  return Math.round(sorted[Math.floor(sorted.length / 2)] * 100) / 100;
};

// Measure until the expected DOM state is observed, then two animation frames.
// This is an update observation, not an isolated rendering microbenchmark.
async function transition(frame, selector, expectedRows, expectedPath) {
  return frame.evaluate(async ({ selector, expectedRows, expectedPath }) => {
    const start = performance.now();
    const button = document.querySelector(selector);
    if (!button) throw new Error("fixture action absent");
    const ready = () => document.querySelectorAll(".row").length === expectedRows &&
      document.querySelector(".selected-path")?.textContent === expectedPath;
    await new Promise((resolve, reject) => {
      const observer = new MutationObserver(check);
      const timer = setTimeout(() => { observer.disconnect(); reject(new Error("fixture update timed out")); }, 5000);
      function check() {
        if (ready()) { observer.disconnect(); clearTimeout(timer); resolve(); }
      }
      observer.observe(document.querySelector("#app"), { subtree: true, childList: true, characterData: true });
      button.click();
      check();
    });
    const domMs = performance.now() - start;
    await new Promise(requestAnimationFrame);
    await new Promise(requestAnimationFrame);
    return { domMs, framesMs: performance.now() - start };
  }, { selector, expectedRows, expectedPath });
}

async function run(browser, name) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 720 } });
  try {
    const page = await context.newPage();
    const errors = [];
    page.on("pageerror", () => errors.push("pageerror"));
    page.on("console", message => {
      if (/content security policy|violates.*policy|refused to (?:load|apply|execute)/i.test(message.text())) {
        errors.push("CSP diagnostic");
      }
    });
    await page.goto(`${origin}/host/${name}`);
    const viewer = page.frameLocator("iframe");
    await viewer.locator(".row").first().waitFor();
    const frame = page.frames().find(frame => frame.url() === `${origin}/viewer/${name}`);
    assert.ok(frame);
    assert.equal(await frame.evaluate(() => self.origin), "null");
    assert.equal(await viewer.locator(".layout").evaluate(node => getComputedStyle(node).display), "grid");
    assert.equal(await viewer.locator(".file").count(), 96);
    assert.equal(await viewer.locator(".row").count(), 32);
    assert.equal(await viewer.locator(".selected-path").textContent(), smallPath);
    assert.equal(await viewer.locator(".line-text").nth(2).textContent(), literalText);
    assert.equal(await viewer.locator(".selected-path b").count(), 0);
    assert.equal(await viewer.locator(".line-text em").count(), 0);
    assert.equal(await viewer.locator('[data-file="0"]').getAttribute("aria-pressed"), "true");
    await viewer.locator('[data-file="2"]').click();
    await viewer.locator(".binary").waitFor();
    assert.equal(await viewer.locator(".binary").textContent(), "Binary file");
    assert.equal(await viewer.locator(".row").count(), 0);
    assert.ok(await viewer.locator("#toggle-context").isDisabled());
    await viewer.locator('[data-file="1"]').press("Enter");
    await viewer.locator(".row").nth(largeRows - 1).waitFor({ state: "attached" });
    assert.equal(await viewer.locator(".row").count(), largeRows);
    assert.equal(await viewer.locator('[data-file="1"]').getAttribute("aria-pressed"), "true");
    await transition(frame, "#toggle-context", visibleLargeChanges, "src/large-fixture.ts");
    await transition(frame, "#toggle-context", largeRows, "src/large-fixture.ts");
    await transition(frame, '[data-file="0"]', 32, smallPath);

    const samples = { selectLarge: [], hideContext: [], showContext: [], selectSmall: [] };
    for (let i = 0; i < 6; i++) {
      const current = {
        selectLarge: await transition(frame, '[data-file="1"]', largeRows, "src/large-fixture.ts"),
        hideContext: await transition(frame, "#toggle-context", visibleLargeChanges, "src/large-fixture.ts"),
        showContext: await transition(frame, "#toggle-context", largeRows, "src/large-fixture.ts"),
        selectSmall: await transition(frame, '[data-file="0"]', 32, smallPath),
      };
      if (i > 0) for (const key of Object.keys(samples)) samples[key].push(current[key]);
    }
    assert.deepEqual(errors, []);
    return {
      checks: "passed", trials: 5,
      samples,
      medianMs: Object.fromEntries(Object.entries(samples).map(([name, values]) => [name, {
        dom: median(values.map(value => value.domMs)), frames: median(values.map(value => value.framesMs)),
      }])),
    };
  } finally { await context.close(); }
}

const evidence = { node: process.version, viewport: [1280, 720], browsers: {} };
try {
  for (const [engine, browserType] of Object.entries({ chromium, firefox, webkit })) {
    const browser = await browserType.launch({ headless: true });
    try {
      const result = { version: browser.version(), candidates: {} };
      evidence.browsers[engine] = result;
      for (const candidate of candidates) {
        result.candidates[candidate] = await run(browser, candidate);
        console.log(`${engine} ${candidate}: passed ${JSON.stringify(result.candidates[candidate].medianMs)}`);
      }
    } finally { await browser.close(); }
  }
  await writeFile("dist/browser-evidence.json", JSON.stringify(evidence, null, 2) + "\n");
} finally { await new Promise(resolve => server.close(resolve)); }
