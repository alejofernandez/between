// The page of a shared session, without a tunnel. US-070; SR-06, SR-07, SR-09, SR-16,
// SR-41, SR-42; TD-03 to TD-07.
//
// The browser uses a proxy of this file for everything. The proxy ends TLS for one
// synthetic address of trycloudflare.com and forwards to a test of the Rust crate that
// serves the real public session on 127.0.0.1. Any other address is refused, counted,
// and fails the suite, so nothing leaves this computer.
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import http from "node:http";
import https from "node:https";
import net from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { chromium, firefox, webkit } from "playwright";

const root = fileURLToPath(new URL("../../", import.meta.url));
const only = process.argv.find(value => value.startsWith("--engine="))?.slice("--engine=".length);
const host = "synthetic-demo.trycloudflare.com";
const origin = `https://${host}`;
const pause = milliseconds => new Promise(resolve => setTimeout(resolve, milliseconds));
const continuedLine = /^The visitor continued the session after a reload( \d+ times)?\.$/;

function check(condition, name) {
  if (!condition) throw new Error(name);
}

async function until(condition, name, limit = 8000) {
  for (const end = Date.now() + limit; Date.now() < end;) {
    if (await condition()) return;
    await pause(20);
  }
  throw new Error(name);
}

// ---- The address, the proxy and the server ----

/** `--lib` leaves target/debug/between alone, which the other suites use. */
function buildServer() {
  const output = execFileSync("cargo", ["test", "--offline", "--locked", "--lib", "--features", "tunnel", "--no-run", "--message-format=json"], {
    cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], maxBuffer: 1 << 28,
  });
  const built = output.split("\n").filter(Boolean).map(line => JSON.parse(line)).filter(item => item.executable && item.target?.name === "between");
  check(built.length === 1, "one test program");
  return built[0].executable;
}

/** A certificate for this run only. The browsers are told not to check it. */
function certificate() {
  const directory = mkdtempSync(join(tmpdir(), "between-us-070-"));
  try {
    const [key, cert] = [join(directory, "key"), join(directory, "cert")];
    execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", `/CN=${host}`, "-keyout", key, "-out", cert], { stdio: "ignore" });
    return { key: readFileSync(key), cert: readFileSync(cert) };
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

const listen = server => new Promise(resolve => server.listen(0, "127.0.0.1", () => resolve(server.address().port)));

/** One address at a time. `edge.server` is what it leads to now. */
async function startEdge() {
  const edge = { server: undefined, strays: [], cut: () => false, hold: undefined, limited: undefined };
  const secure = https.createServer(certificate(), async (request, response) => {
    response.on("error", () => {});
    const chunks = [];
    try {
      for await (const chunk of request) chunks.push(chunk);
    } catch {
      return; // The page went away while it asked.
    }
    const { server } = edge;
    if (!server || edge.cut(request.url)) return request.socket.destroy();
    // What Between answers above the limit for the files.
    if (edge.limited === request.url) return response.writeHead(429, { "Content-Type": "application/json", "Cache-Control": "no-store", "Retry-After": "1" }).end('{"error":"request rejected"}');
    server.requests.push(request.url);
    const forwarded = http.request({ port: server.port, host: "127.0.0.1", method: request.method, path: request.url, headers: request.headers }, async reply => {
      const parts = [];
      for await (const part of reply) parts.push(part);
      const body = Buffer.concat(parts);
      if (/\/(redeem|continue)$/.test(request.url) && reply.statusCode === 200) server.tokens.push(JSON.parse(body).token);
      // The backend is done. Only its answer waits.
      await edge.hold?.(request.url);
      response.writeHead(reply.statusCode, reply.headers).end(body);
    });
    forwarded.on("error", () => request.socket.destroy());
    forwarded.end(Buffer.concat(chunks));
  });
  const target = await listen(secure);
  const proxy = http.createServer((request, response) => { edge.strays.push(request.url); response.writeHead(502).end(); });
  proxy.on("connect", (request, socket, head) => {
    socket.on("error", () => {});
    if (request.url !== `${host}:443`) {
      edge.strays.push(request.url);
      socket.end("HTTP/1.1 502 Refused\r\n\r\n");
      return;
    }
    const inside = net.connect(target, "127.0.0.1", () => {
      socket.write("HTTP/1.1 200 Connected\r\n\r\n");
      inside.write(head);
      inside.pipe(socket).pipe(inside);
    });
    inside.on("error", () => socket.destroy());
    socket.on("close", () => inside.destroy());
  });
  edge.address = { server: `http://127.0.0.1:${await listen(proxy)}` };
  edge.close = () => { for (const server of [proxy, secure]) { server.close(); server.closeAllConnections(); } };
  return edge;
}

/** A shared session of the demo, as `--public` serves it. */
async function startServer(program) {
  const child = spawn(program, ["--ignored", "--exact", "--nocapture", "transport::tunnel::tests::browser::serves_a_shared_page_to_a_browser"], { stdio: ["pipe", "pipe", "pipe"] });
  const server = { requests: [], tokens: [], terminal: [] };
  const lines = [];
  createInterface({ input: child.stdout }).on("line", line => lines.push(line));
  createInterface({ input: child.stderr }).on("line", line => server.terminal.push(line));
  const exit = new Promise(resolve => child.once("exit", resolve));
  const value = pattern => lines.map(line => pattern.exec(line)?.[1]).find(Boolean);
  server.stop = async () => {
    child.stdin.end();
    const late = setTimeout(() => child.kill("SIGKILL"), 3000);
    await exit;
    clearTimeout(late);
  };
  server.command = async name => {
    const done = () => lines.filter(line => line === "done").length;
    const before = done();
    child.stdin.write(`${name}\n`);
    await until(() => done() > before, `command ${name}`);
  };
  /** What a request with this token gets, sent past the browser. */
  server.read = token => new Promise((resolve, reject) => {
    const request = http.request({ port: server.port, host: "127.0.0.1", method: "POST", path: "/api/rpc", headers: { Host: host, Origin: origin, "Content-Type": "application/json", Authorization: `Bearer ${token}` } }, reply => { reply.resume(); resolve(reply.statusCode); });
    request.on("error", reject);
    request.end(JSON.stringify({ v: 10, id: 1, op: "session:read", resource: null }));
  });
  try {
    await until(() => value(/^(https:.+)$/), "the server starts");
  } catch (error) {
    await server.stop();
    throw error;
  }
  server.port = Number(value(/^port (\d+)$/));
  server.link = value(/^(https:.+)$/);
  check(server.link.startsWith(`${origin}/#ticket=`), "launch contract");
  return server;
}

// ---- What a visitor sees ----

const said = (page, text) => page.locator("#status").filter({ hasText: text }).waitFor();

async function connected(page) {
  await said(page, "Session connected");
  await page.frameLocator("iframe").locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
  // The files near the visible part load by themselves after that. A test that ends
  // the session or the connection waits for them, so that its own request is the first.
  await viewerOf(page).waitForFunction(() => {
    const cards = [...document.querySelectorAll(".card")], panel = document.querySelector(".file-detail")?.getBoundingClientRect();
    return cards.length > 0 && cards.every((card, index) => !card.querySelector(".loading") || index > 2 && card.getBoundingClientRect().top >= panel.bottom + panel.height);
  });
}

async function open(page, server) {
  await page.goto(server.link, { waitUntil: "domcontentloaded" });
  await connected(page);
}

const visit = page => page.goto(`${origin}/`, { waitUntil: "domcontentloaded" });
const reload = page => page.reload({ waitUntil: "domcontentloaded" });
const readAgain = page => page.frameLocator("iframe").locator("#read").click({ noWaitAfter: true });
const viewerOf = page => page.frames().find(frame => frame !== page.mainFrame());

/** Everything that the browser stored for the address. Runs in the page. */
const stored = page => page.evaluate(async () => {
  const settled = request => new Promise((resolve, reject) => { request.onsuccess = () => resolve(request.result); request.onerror = () => reject(request.error); });
  const records = [];
  for (const { name } of await indexedDB.databases()) {
    const database = await settled(indexedDB.open(name));
    for (const store of database.objectStoreNames) {
      for (const value of await settled(database.transaction(store).objectStore(store).getAll())) {
        const exported = {};
        for (const format of ["pkcs8", "jwk", "raw"]) exported[format] = await crypto.subtle.exportKey(format, value.privateKey).then(() => "exported", error => error.name);
        records.push({ fields: Object.keys(value).sort().join(), type: value.privateKey.type, extractable: value.privateKey.extractable, usages: value.privateKey.usages.join(), publicKey: value.publicKey, exported });
      }
    }
    database.close();
  }
  return { records, other: localStorage.length + sessionStorage.length + document.cookie.length, state: JSON.stringify(history.state), address: location.href };
});

const keys = async page => (await stored(page)).records.length;

// ---- Scenarios. Each has its own session and browser context ----

const scenarios = {
  async "the key that the page stores"({ page, server }) {
    await open(page, server);
    const { records, ...rest } = await stored(page);
    check(records.length === 1, "one key");
    const [{ publicKey, exported, ...record }] = records;
    check(JSON.stringify(record) === JSON.stringify({ fields: "privateKey,publicKey", type: "private", extractable: false, usages: "sign" }), "a private key only for signatures");
    check(/^04[0-9a-f]{128}$/.test(publicKey), "public key");
    check(Object.values(exported).every(result => result !== "exported"), "the private key cannot be exported");
    check(rest.other === 0 && rest.state === "null" && rest.address === `${origin}/`, "nothing else is stored");
  },
  async "one reload and then several quick ones"({ page, server }) {
    await open(page, server);
    await viewerOf(page).evaluate(() => { document.querySelector(".file-detail").scrollTop = 100; });
    await reload(page);
    await connected(page);
    check(await viewerOf(page).evaluate(() => document.querySelector(".file-detail").scrollTop) === 0, "starts at the top");
    check(server.tokens.length === 2 && server.tokens[0] !== server.tokens[1], "a new token");
    check(await server.read(server.tokens[0]) === 403 && await server.read(server.tokens[1]) === 200, "only the new token works");
    await until(() => server.terminal.some(line => continuedLine.test(line)), "the terminal says it");
    check(server.terminal.includes("The link was opened. Nobody else can use it."), "the terminal said that the link was opened");
    for (const wait of [0, 0, 10, 30, 60, 100, 0, 0]) {
      // A reload that is replaced by the next one fails, which is the point.
      void reload(page).catch(() => {});
      await pause(wait);
    }
    await pause(100);
    await reload(page);
    await connected(page);
    await readAgain(page);
    await connected(page);
    check(await keys(page) === 1, "still one key");
    check(server.terminal.filter(line => continuedLine.test(line)).length === 1, "many reloads are not many lines");
  },
  async "reloads while the link is opened"({ page, server }) {
    // A page that is replaced before it redeemed loses the ticket, as before.
    await page.goto(server.link, { waitUntil: "domcontentloaded" });
    await until(() => server.tokens.length === 1, "redeemed");
    await reload(page);
    await connected(page);
  },
  async "a second tab"({ page, context, server }) {
    await open(page, server);
    const second = await context.newPage();
    await visit(second);
    await connected(second);
    await readAgain(page);
    await said(page, "Request denied or session expired");
    check(await page.locator("iframe").count() === 0, "the first tab stopped");
    await readAgain(second);
    await connected(second);
    check(await keys(second) === 1, "the first tab did not take the key along");
    await reload(page);
    await connected(page);
    await readAgain(second);
    await said(second, "Request denied or session expired");
    await second.close();
    await reload(page);
    await connected(page);
  },
  async "two tabs that reload together"({ page, context, server }) {
    await open(page, server);
    const second = await context.newPage();
    await Promise.all([reload(page), visit(second)]);
    // Both can continue, one after the other. At least one is connected, and the key stays.
    for (const tab of [page, second]) await tab.locator("#status").filter({ hasText: /Session connected|denied/ }).waitFor();
    check(await keys(page) === 1, "the key stays");
    await second.close();
    await reload(page);
    await connected(page);
  },
  async "the back button and a page that comes back as it was"({ page, server }) {
    await open(page, server);
    await page.goto("about:blank");
    await page.goBack({ waitUntil: "domcontentloaded" });
    await connected(page);
    // Playwright turns off the memory for complete pages, so its event is made here.
    const before = server.tokens.length;
    await page.evaluate(() => { dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true })); });
    await said(page, "Session closed");
    await page.evaluate(() => { dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true })); });
    await until(() => server.tokens.length === before + 1, "continued again");
    await connected(page);
  },
  async "a tab that was closed"({ page, context, server }) {
    await open(page, server);
    await page.close();
    const next = await context.newPage();
    await visit(next);
    await connected(next);
  },
  async "a reload during a request"({ page, server, edge }) {
    await open(page, server);
    let asked = false;
    edge.hold = path => { if (path === "/api/rpc" && !asked) { asked = true; return pause(1500); } };
    await readAgain(page);
    await until(() => asked, "a request is on its way");
    await reload(page);
    await connected(page);
    edge.hold = undefined;

    await server.command("busy");
    await reload(page);
    await said(page, "Waiting for an earlier request to end");
    const before = server.tokens.length;
    await pause(1500);
    check(server.tokens.length === before && await page.locator("iframe").count() === 0, "nothing changed meanwhile");
    await server.command("free");
    await connected(page);
  },
  async "no place for a request of the visitor"({ page, server }) {
    await server.command("full");
    await page.goto(server.link, { waitUntil: "domcontentloaded" });
    await said(page, "Between is busy. Trying again");
    check(server.tokens.length === 0, "the ticket was not used");
    await server.command("room");
    await connected(page);
    await server.command("full");
    const before = server.requests.length;
    await readAgain(page);
    await until(() => server.requests.length > before + 2, "asked again");
    await server.command("room");
    await connected(page);
    await server.command("full");
    await reload(page);
    await said(page, "Waiting for an earlier request to end");
    await server.command("room");
    await connected(page);
    // For too long.
    await server.command("full");
    await readAgain(page);
    await said(page, "Backend unavailable. Reload this page to try again.");
    await server.command("room");
    await reload(page);
    await connected(page);
  },
  async "a file of the page that is refused"({ page, server, edge }) {
    edge.limited = "/host.js";
    await page.goto(server.link, { waitUntil: "domcontentloaded" });
    await said(page, "If this does not change, reload the page.");
    check(server.tokens.length === 0, "the ticket was not used");
    edge.limited = undefined;
    await reload(page);
    await connected(page);
    for (const path of ["/viewer", "/viewer.js"]) {
      edge.limited = path;
      await reload(page);
      await said(page, "Viewer initialization timed out. Reload this page to try again.");
      edge.limited = undefined;
      await reload(page);
      await connected(page);
    }
    edge.limited = "/style.css";
    await reload(page);
    await connected(page);
  },
  async "a reload after the end"({ page, server }) {
    await open(page, server);
    await server.command("end");
    await reload(page);
    await said(page, "This session has ended. Ask for a new link.");
    check(await page.locator("iframe").count() === 0, "no viewer");
    check(await keys(page) === 0, "the key is deleted");
    await reload(page);
    await said(page, "Missing or invalid launch ticket");
  },
  async "a connection that fails"({ page, server, edge }) {
    await open(page, server);
    edge.cut = path => path.startsWith("/api/");
    await readAgain(page);
    await said(page, "Backend unavailable. Reload this page to try again.");
    await reload(page);
    await said(page, "The session could not be continued. Reload this page to try again.");
    edge.cut = () => false;
    await reload(page);
    await connected(page);
    // The answer with the new token is lost.
    let lost = 0;
    edge.hold = path => { if (path.endsWith("/continue") && !lost++) return new Promise(() => {}); };
    await reload(page);
    await until(() => lost === 1, "an answer is lost");
    await reload(page);
    await connected(page);
  },
  async "a viewer that breaks a rule"({ page, server }) {
    await open(page, server);
    await viewerOf(page).evaluate(() => { setTimeout(() => location.reload(), 0); });
    await said(page, "Viewer changed");
    await reload(page);
    await said(page, "Missing or invalid launch ticket");
    check(await keys(page) === 0, "the key is deleted");
  },
  async "a viewer that breaks a rule while the page reloads"({ page, server }) {
    await open(page, server);
    // This listener runs right after the one of the host, in the same task.
    await page.evaluate(() => { addEventListener("message", () => location.reload()); });
    const reloaded = page.waitForNavigation({ waitUntil: "domcontentloaded" });
    await viewerOf(page).evaluate(() => { parent.postMessage({ v: 1, kind: "ready", nonce: "x" }, "*"); });
    await reloaded;
    await said(page, "Missing or invalid launch ticket");
    check(await keys(page) === 0, "the key is deleted");
  },
  async "a viewer that looks for the key"({ page, server }) {
    await open(page, server);
    const received = [];
    await page.exposeFunction("received", text => { received.push(text); });
    const inside = await viewerOf(page).evaluate(async () => {
      const outcome = async action => { try { return await action(); } catch (error) { return error.name; } };
      const opened = scope => outcome(() => new Promise((resolve, reject) => {
        const request = scope.indexedDB.open("between");
        request.onsuccess = () => resolve([...request.result.objectStoreNames].join() || "empty");
        request.onerror = () => reject(request.error);
      }));
      return {
        origin: self.origin, own: await opened(self), host: await opened(parent),
        challenge: await outcome(() => fetch("/api/session/challenge", { method: "POST", mode: "no-cors", body: "{}" }).then(() => "sent")),
        proceed: await outcome(() => fetch("/api/session/continue", { method: "POST", mode: "no-cors", body: "{}" }).then(() => "sent")),
      };
    });
    check(inside.origin === "null", "opaque origin");
    check(inside.own !== "device-key" && inside.own !== "empty", "the viewer has no storage");
    check(inside.host === "SecurityError", "the viewer cannot use the storage of the host");
    check(inside.challenge === "TypeError" && inside.proceed === "TypeError", "the viewer cannot call the routes");
    check(!server.requests.some(path => /challenge|continue/.test(path)), "no such request arrived");
    // Every message that a viewer gets after a reload, and its document.
    await page.addInitScript(() => {
      if (parent === window) return;
      const note = value => { (self.noted ??= []).push(JSON.stringify(value)); };
      addEventListener("message", event => note(event.data), true);
      const { set } = Object.getOwnPropertyDescriptor(MessagePort.prototype, "onmessage");
      Object.defineProperty(MessagePort.prototype, "onmessage", { set(action) { set.call(this, event => { note(event.data); action.call(this, event); }); } });
    });
    const challenged = page.waitForResponse(response => response.url().endsWith("/challenge"));
    const signed = page.waitForRequest(request => request.url().endsWith("/continue"));
    await reload(page);
    const secrets = [(await (await challenged).json()).challenge, (await signed).postDataJSON().signature];
    await connected(page);
    secrets.push(...server.tokens, (await stored(page)).records[0].publicKey, server.link.split("=")[1]);
    const seen = await viewerOf(page).evaluate(() => [...self.noted, location.href, document.documentElement.outerHTML]);
    check(seen.length > 4, "the messages were seen");
    check(secrets.length === 6 && secrets.every(secret => /^[0-9a-f]{64,130}$/.test(secret) && !seen.some(text => text.includes(secret))), "no credential reaches the viewer");
  },
  async "the used link again in the same tab"({ page, server }) {
    await open(page, server);
    const [{ publicKey }] = (await stored(page)).records;
    // The address changes only behind the "#", so the browser does not load the page.
    await page.goto(server.link);
    await until(() => page.url() === `${origin}/`, "the ticket leaves the address");
    await readAgain(page);
    await connected(page);
    check(server.tokens.length === 1, "the page goes on as it was");
    await page.goto("about:blank");
    await open(page, server);
    check(server.tokens.length === 2, "continued");
    const { records } = await stored(page);
    check(records.length === 1 && records[0].publicKey === publicKey, "the same key");
    // From a page that has ended, but whose key is still there.
    await page.evaluate(() => { dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true })); });
    await said(page, "Session closed");
    await page.goto(server.link);
    await until(() => server.tokens.length === 3, "continued again");
    await connected(page);
  },
  async "the used link again in a second tab"({ page, context, server }) {
    await open(page, server);
    const second = await context.newPage();
    await open(second, server);
    await readAgain(page);
    await said(page, "Request denied or session expired");
    check(await keys(second) === 1, "the key stays");
    await page.close();
    await reload(second);
    await connected(second);
  },
  async "the used link again after the tab was closed"({ page, context, server }) {
    await open(page, server);
    await page.close();
    const next = await context.newPage();
    await open(next, server);
    await reload(next);
    await connected(next);
  },
  async "the used link after the end"({ page, server }) {
    await open(page, server);
    await page.goto("about:blank");
    await server.command("end");
    await page.goto(server.link, { waitUntil: "domcontentloaded" });
    await said(page, "This session has ended. Ask for a new link.");
    check(await keys(page) === 0 && await page.locator("iframe").count() === 0, "nothing is left");
  },
  async "the used link in another browser"({ page, context, server }) {
    await open(page, server);
    const other = await context.browser().newContext({ ignoreHTTPSErrors: true });
    try {
      const stranger = await other.newPage();
      await stranger.goto(server.link, { waitUntil: "domcontentloaded" });
      await said(stranger, "Launch ticket denied or expired");
      check(await keys(stranger) === 0 && await stranger.locator("iframe").count() === 0, "refused without a key");
      await reload(stranger);
      await said(stranger, "Missing or invalid launch ticket");
    } finally {
      await other.close();
    }
    await readAgain(page);
    await connected(page);
    check(server.tokens.length === 1, "the visitor was not disturbed");
  },
  async "the used link after a viewer broke a rule"({ page, context, server }) {
    await open(page, server);
    await viewerOf(page).evaluate(() => { setTimeout(() => location.reload(), 0); });
    await said(page, "Viewer changed");
    const second = await context.newPage();
    await second.goto(server.link, { waitUntil: "domcontentloaded" });
    await said(second, "Launch ticket denied or expired");
    await page.goto(server.link);
    await said(page, "Launch ticket denied or expired");
    check(server.tokens.length === 1 && await keys(page) === 0, "no way back");
  },
  async "a browser without storage"({ page, server }) {
    await page.addInitScript(() => { Object.defineProperty(self, "indexedDB", { get() { throw new DOMException("no storage", "SecurityError"); } }); });
    await open(page, server);
    await readAgain(page);
    await connected(page);
    await reload(page);
    await said(page, "Missing or invalid launch ticket");
    check(!server.requests.some(path => /challenge|continue/.test(path)), "nothing to continue with");
  },
  async "a browser whose storage does not answer"({ page, server }) {
    await page.addInitScript(() => { IDBFactory.prototype.open = () => ({}); });
    const start = Date.now();
    await open(page, server);
    check(Date.now() - start < 3900, "one limit of two seconds for all of it");
    await reload(page);
    await said(page, "Missing or invalid launch ticket");
  },
};

/** A real private window. The contexts of Playwright are only similar to one. */
const privateWindow = {
  chromium: { args: ["--incognito"] },
  firefox: { firefoxUserPrefs: { "browser.privatebrowsing.autostart": true } },
};

async function run(name, type, program, edge) {
  let failed = false;
  const attempt = async (title, newContext, scenario) => {
    let context, server;
    const violations = [];
    try {
      server = await startServer(program);
      Object.assign(edge, { server, cut: () => false, hold: undefined, limited: undefined });
      context = await newContext();
      const page = await context.newPage();
      page.setDefaultTimeout(10000);
      // Firefox also reports the icon that it looks for by itself.
      page.on("console", message => { if (/Content.Security.Policy/i.test(message.text()) && !message.text().includes("/favicon.ico")) violations.push(title); });
      await scenario({ page, context, server, edge });
      check(title === "a viewer that looks for the key" || violations.length === 0, "no violation of the policy");
      check(!server.terminal.some(line => /[0-9a-f]{64}/.test(line)), "no credential in the terminal");
      console.log(`  PASS ${title}`);
    } catch (error) {
      // Messages of a browser can contain the link. Print only lines of this file.
      const lines = [...String(error?.stack).matchAll(/\/shared\.mjs:(\d+):\d+\)?$/gm)].map(match => match[1]);
      console.log(`  FAIL ${name} ${title} (shared.mjs line ${lines.slice(0, 4).join(" < ") || "unknown"})`);
      failed = true;
    } finally {
      await context?.close().catch(() => {});
      await server?.stop();
      edge.server = undefined;
    }
  };
  const browser = await type.launch({ proxy: edge.address });
  console.log(`${name} ${browser.version()}`);
  try {
    for (const [title, scenario] of Object.entries(scenarios)) await attempt(title, () => browser.newContext({ ignoreHTTPSErrors: true }), scenario);
  } finally {
    await browser.close();
  }
  if (privateWindow[name]) {
    const directory = mkdtempSync(join(tmpdir(), "between-us-070-"));
    try {
      await attempt("a reload in a private window", () => type.launchPersistentContext(directory, { proxy: edge.address, ignoreHTTPSErrors: true, ...privateWindow[name] }), async ({ page, server }) => {
        await open(page, server);
        await reload(page);
        await connected(page);
      });
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  }
  if (edge.strays.length > 0) {
    console.log(`  FAIL ${name} asked for ${new Set(edge.strays).size} other addresses: ${[...new Set(edge.strays)].slice(0, 5).join(" ")}`);
    failed = true;
  } else console.log("  PASS nothing asked for another address");
  return !failed;
}

const engines = Object.entries({ chromium, firefox, webkit }).filter(([name]) => !only || name === only);
check(engines.length > 0, "unknown engine");
const program = buildServer();
for (const [name, type] of engines) {
  const edge = await startEdge();
  try {
    if (!await run(name, type, program, edge)) process.exitCode = 1;
  } finally {
    edge.close();
  }
}
