// The page of a shared session, without a tunnel. US-061, US-070, US-074; SR-05 to
// SR-07, SR-09, SR-16, SR-41 to SR-49; TD-03 to TD-07, TR-02, TR-05, TR-07, TR-11.
//
// The browser uses a proxy of this file for everything. The proxy ends TLS for one
// synthetic address of trycloudflare.com and forwards to a test of the Rust crate that
// serves the real public session on 127.0.0.1. Any other address is refused, counted,
// and fails the suite, so nothing leaves this computer.
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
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
const onlyScenario = process.argv.find(value => value.startsWith("--only="))?.slice("--only=".length);
const visual = process.argv.includes("--visual");
const host = "synthetic-demo.trycloudflare.com";
const origin = `https://${host}`;
const pause = milliseconds => new Promise(resolve => setTimeout(resolve, milliseconds));
const codeLine = /^The visitor must type this code: ([0-9]{6})$/;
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
  const edge = { server: undefined, strays: [], cut: () => false, hold: undefined, limited: undefined, foreign: undefined };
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
    // An answer that is not from Between, which sees nothing of the request.
    if (edge.foreign && request.url === "/api/review") return response.writeHead(edge.foreign.status, { "Content-Type": "text/html" }).end(edge.foreign.body);
    server.requests.push(request.url);
    const sent = Buffer.concat(chunks);
    if (server.code && sent.includes(server.code)) server.carried.push(request.url);
    const forwarded = http.request({ port: server.port, host: "127.0.0.1", method: request.method, path: request.url, headers: request.headers }, async reply => {
      const parts = [];
      for await (const part of reply) parts.push(part);
      const body = Buffer.concat(parts);
      if (/\/(redeem|continue)$/.test(request.url) && reply.statusCode === 200) server.tokens.push(...[JSON.parse(body).token].filter(Boolean));
      if (server.code && request.url.startsWith("/api/") && body.includes(server.code)) server.carried.push(`reply of ${request.url}`);
      // The backend is done. Only its answer waits.
      await edge.hold?.(request.url);
      response.writeHead(reply.statusCode, reply.headers).end(body);
    });
    forwarded.on("error", () => request.socket.destroy());
    forwarded.end(sent);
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

const programs = { read: "serves_a_shared_page_to_a_browser", confirm: "serves_a_page_that_asks_for_a_code", review: "serves_a_review_to_a_browser" };

/** A shared session of the demo, as `--public` serves it, or with `--confirm` too, or
 * one of a synthetic repository with `--review`. */
async function startServer(program, kind) {
  const child = spawn(program, ["--ignored", "--exact", "--nocapture", `transport::tunnel::tests::browser::${programs[kind]}`], { stdio: ["pipe", "pipe", "pipe"] });
  const server = { requests: [], tokens: [], terminal: [], carried: [] };
  const lines = [];
  createInterface({ input: child.stdout }).on("line", line => lines.push(line));
  createInterface({ input: child.stderr }).on("line", line => server.terminal.push(line));
  const exit = new Promise(resolve => child.once("exit", resolve));
  const value = (pattern, from = lines) => from.map(line => pattern.exec(line)?.[1]).find(Boolean);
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
  server.ask = (token, path, body) => new Promise((resolve, reject) => {
    const request = http.request({ port: server.port, host: "127.0.0.1", method: "POST", path, headers: { Host: host, Origin: origin, "Content-Type": "application/json", Authorization: `Bearer ${token}` } }, reply => { reply.resume(); resolve(reply.statusCode); });
    request.on("error", reject);
    request.end(JSON.stringify(body));
  });
  server.read = token => server.ask(token, "/api/rpc", { v: 11, id: 1, op: "session:read", resource: null });
  server.report = () => lines.slice(lines.indexOf("# Review feedback")).join("\n");
  server.reports = () => lines.filter(line => line === "# Review feedback").length;
  const from = kind === "review" ? server.terminal : lines;
  try {
    await until(() => value(/^(https:.+)$/, from), "the server starts");
  } catch (error) {
    await server.stop();
    throw error;
  }
  server.port = Number(value(/^port (\d+)$/));
  server.link = value(/^(https:.+)$/, from);
  if (kind === "review") {
    check(value(/^(https:.+)$/) === undefined, "the link of a review is not on standard output");
    server.terminal.splice(server.terminal.indexOf(server.link), 1);
  }
  check(server.link.startsWith(`${origin}/#ticket=`), "launch contract");
  if (kind === "confirm") {
    await until(() => server.terminal.some(line => codeLine.test(line)), "the terminal shows the code");
    server.code = server.terminal.map(line => codeLine.exec(line)?.[1]).find(Boolean);
    server.wrong = server.code === "000000" ? "111111" : "000000";
  }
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

// ---- US-061: the same with `--confirm` ----

const note = (page, text) => page.locator("#code-note").filter({ hasText: text }).waitFor();
const openAgain = "Open the link again to type the code. If that does not work, ask for a new link.";

/** Open the link up to the question for the code. */
async function ask(page, server, left = 5) {
  await page.goto(server.link, { waitUntil: "domcontentloaded" });
  await note(page, `${left} attempt`);
  check(page.url() === `${origin}/`, "the ticket leaves the address");
  check(await page.locator("iframe").count() === 0, "no viewer before the code");
}

async function type(page, text) {
  await page.locator("#code").fill(text);
  await page.locator("#code-button").click();
}

const confirmed = {
  async "the code, a wrong one before it, and a reload after it"({ page, server }) {
    await ask(page, server);
    check(await page.title() === "Between" && !/synthetic comparison/i.test(await page.content()), "nothing of the comparison");
    check(await page.locator("#code").evaluate(field => field === document.activeElement && field.form === null), "the field has the focus and no form");
    await type(page, server.wrong);
    await note(page, "This code is wrong. 4 attempts left.");
    check(await page.locator("#code").inputValue() === "", "the field is empty again");
    await type(page, "12 34");
    await note(page, "Type the 6 digits of the code. 4 attempts left.");
    check(server.tokens.length === 0 && !server.requests.includes("/viewer"), "nothing was opened");
    check(!server.terminal.some(line => line.startsWith("The link was opened")), "the terminal does not say that it was opened");
    await page.locator("#code").fill(`${server.code.slice(0, 3)} ${server.code.slice(3)}`);
    await page.locator("#code").press("Enter");
    await connected(page);
    check(await page.locator("#confirm").isHidden() && await page.locator("#code").inputValue() === "", "the question is gone");
    await until(() => server.terminal.includes("The link was opened. Nobody else can use it."), "the terminal says it");
    const { records, other, state } = await stored(page);
    check(records.length === 1 && other === 0 && state === "null", "only the key is stored");
    const seen = [await page.content(), await viewerOf(page).evaluate(() => document.documentElement.outerHTML)];
    check(!seen.some(text => text.includes(server.code)), "the code is in no document");
    await reload(page);
    await connected(page);
    // The used link in the same browser.
    await page.goto("about:blank");
    await open(page, server);
    check(await page.locator("#confirm").isHidden(), "not asked again");
  },
  async "a reload before the code"({ page, server }) {
    await ask(page, server);
    await type(page, server.wrong);
    await note(page, "4 attempts left.");
    await page.locator("#code").fill("123");
    await reload(page);
    await said(page, openAgain);
    await reload(page);
    await said(page, openAgain);
    await ask(page, server, 4);
    check(await page.locator("#code").inputValue() === "", "nothing is filled in");
    await type(page, server.code);
    await connected(page);
    await reload(page);
    await connected(page);
  },
  async "the link again in the tab that waits"({ page, server }) {
    await ask(page, server);
    const before = server.requests.length;
    await page.goto(server.link);
    await until(() => page.url() === `${origin}/`, "the ticket leaves the address");
    check(server.requests.length === before, "the page goes on as it was");
    await type(page, server.code);
    await connected(page);
  },
  async "a page that waits and comes back as it was"({ page, server }) {
    await ask(page, server);
    await page.locator("#code").fill("123");
    await page.evaluate(() => { dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true })); });
    await said(page, "Session closed");
    check(await page.locator("#confirm").isHidden() && await page.locator("#code").inputValue() === "", "nothing is left in the field");
    await page.evaluate(() => { dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true })); });
    await said(page, openAgain);
    await page.goto("about:blank");
    await ask(page, server);
  },
  async "another browser while the first one waits"({ page, context, server }) {
    await ask(page, server);
    const other = await context.browser().newContext({ ignoreHTTPSErrors: true });
    try {
      const second = await other.newPage();
      await ask(second, server);
      await type(second, server.code);
      await connected(second);
      await type(page, server.code);
      await said(page, "This session has ended. Ask for a new link.");
      check(await page.locator("iframe").count() === 0 && await keys(page) === 0, "refused without a key");
      await readAgain(second);
      await connected(second);
      check(server.tokens.length === 1, "one token");
    } finally {
      await other.close();
    }
  },
  async "another tab while the first one waits"({ page, context, server }) {
    await ask(page, server);
    const second = await context.newPage();
    await ask(second, server);
    await type(second, server.code);
    await connected(second);
    await type(page, server.code);
    await connected(page);
    await readAgain(second);
    await said(second, "Request denied or session expired");
    await reload(page);
    await connected(page);
  },
  async "five wrong codes of two browsers"({ page, context, server }) {
    await ask(page, server);
    for (const left of [4, 3]) {
      await type(page, server.wrong);
      await note(page, `This code is wrong. ${left} attempts left.`);
    }
    const other = await context.browser().newContext({ ignoreHTTPSErrors: true });
    try {
      const second = await other.newPage();
      await ask(second, server, 3);
      await type(second, server.wrong);
      await note(second, "2 attempts left.");
      await type(second, server.wrong);
      await note(second, "1 attempt left.");
      await type(second, server.wrong);
      await said(second, "Too many wrong codes. This session has ended. Ask for a new link.");
      check(await second.locator("#confirm").isHidden() && await keys(second) === 0, "nothing is left");
    } finally {
      await other.close();
    }
    await until(() => server.terminal.includes("Between: too many wrong codes"), "the terminal says why");
    await type(page, server.code);
    await said(page, "This session has ended. Ask for a new link.");
    check(server.tokens.length === 0, "no token");
  },
  async "the end while the page waits"({ page, server }) {
    await ask(page, server);
    await server.command("end");
    await type(page, server.code);
    await said(page, "This session has ended. Ask for a new link.");
  },
  async "an answer to the code that is lost"({ page, server, edge }) {
    await ask(page, server);
    // The code arrives, and the connection ends before the answer.
    let sent = 0;
    edge.hold = path => { if (path.endsWith("/redeem")) { sent++; return new Promise(() => {}); } };
    await type(page, server.code);
    await until(() => sent === 1, "the code arrived");
    await said(page, "Session initialization failed. Reload this page to try again.");
    check(sent === 1, "it is not sent again");
    edge.hold = undefined;
    await reload(page);
    await connected(page);
  },
  async "a code that never arrives, and no place for it"({ page, server, edge }) {
    await ask(page, server);
    edge.cut = path => path.endsWith("/redeem");
    await type(page, server.wrong);
    await said(page, "Session initialization failed. Reload this page to try again.");
    edge.cut = () => false;
    await reload(page);
    await said(page, openAgain);
    await ask(page, server);
    await server.command("full");
    await type(page, server.wrong);
    await said(page, "Between is busy. Trying again");
    await server.command("room");
    await note(page, "This code is wrong. 4 attempts left.");
    await type(page, server.code);
    await connected(page);
  },
  async "a phone, a double click and a keyboard"({ page, server }) {
    await page.setViewportSize({ width: 375, height: 667 });
    await ask(page, server);
    const layout = await page.evaluate(() => {
      const box = id => document.getElementById(id).getBoundingClientRect();
      return { wide: document.documentElement.scrollWidth, boxes: ["confirm", "code", "code-button", "code-note"].map(box).map(({ left, right, top, bottom }) => ({ left, right, top, bottom })), font: parseFloat(getComputedStyle(document.getElementById("code")).fontSize) };
    });
    check(layout.wide <= 375 && layout.boxes.every(box => box.left >= 0 && box.right <= 375 && box.top >= 0 && box.bottom <= 667), "all of it is visible");
    // Safari on a phone enlarges the page for a smaller font.
    check(layout.font >= 16 && layout.boxes[1].bottom - layout.boxes[1].top >= 40 && layout.boxes[2].bottom - layout.boxes[2].top >= 40, "large enough for a finger");
    check(await page.getByRole("textbox", { name: "Code" }).count() === 1, "the field has a name");
    check(await page.getByRole("alert").textContent() === "5 attempts left.", "the note is announced");
    await page.locator("#code").fill(server.wrong);
    await page.locator("#code-button").dblclick();
    await note(page, "This code is wrong. 4 attempts left.");
    check(await page.locator("#code").evaluate(field => field === document.activeElement), "the focus is back");
    await page.keyboard.type(server.code);
    await page.keyboard.press("Enter");
    await connected(page);
  },
  async "a code without storage"({ page, server }) {
    await page.addInitScript(() => { Object.defineProperty(self, "indexedDB", { get() { throw new DOMException("no storage", "SecurityError"); } }); });
    await ask(page, server);
    await type(page, server.code);
    await connected(page);
    await reload(page);
    await said(page, "Missing or invalid launch ticket");
  },
};

/** A real private window. The contexts of Playwright are only similar to one. */
const privateWindow = {
  chromium: { args: ["--incognito"] },
  firefox: { firefoxUserPrefs: { "browser.privatebrowsing.autostart": true } },
};

// ---- US-074: a review through the shared page ----

const inside = page => page.frameLocator("iframe");
const cardOf = (page, path) => inside(page).locator(`.card[aria-label="${path}"]`);
const lineOf = (page, path, line) => cardOf(page, path).locator(".new-number > .line-button").getByText(String(line), { exact: true }).first();
const press = (page, name) => page.getByRole("button", { name, exact: true }).click();
const field = page => page.locator("#comment-text");
const noteIs = (page, text) => page.locator("#review-note").getByText(text, { exact: true }).waitFor();
const ended = (page, title) => page.locator("#ended-title").getByText(title, { exact: true }).waitFor();
const entry = page => page.evaluate(() => sessionStorage.getItem("between-review"));
const asksBeforeReload = page => page.evaluate(() => !dispatchEvent(new Event("beforeunload", { cancelable: true })));

async function write(page, line, text, path = "cart.ts") {
  await lineOf(page, path, line).click();
  await field(page).fill(text);
}
async function comment(page, line, text, path) {
  await write(page, line, text, path);
  await press(page, "Save comment");
  await page.locator("#comment-panel").waitFor({ state: "hidden" });
}
async function sendAll(page) {
  await press(page, "Send feedback…");
  await press(page, "Send");
}
async function nothingLeft(page) {
  const { records, other } = await stored(page);
  check(records.length === 0 && other === 0, "nothing is left in the browser");
}
async function printedOnce(server, texts) {
  await until(() => server.terminal.includes("Between: Feedback"), "the command has feedback");
  await until(() => texts.every(text => server.report().includes(`> ${text}`)), "every text is in the report");
  check(server.reports() === 1, "one report");
}
async function shot(page, engine, name) {
  if (!visual || engine !== "chromium") return;
  const directory = join(root, "test-results/us-074");
  mkdirSync(directory, { recursive: true });
  await page.screenshot({ path: join(directory, `${name}.png`), animations: "disabled", caret: "hide" });
}

const reviewed = {
  async "reloads with comments, and one that is being written"({ page, server, engine }) {
    await open(page, server);
    check(server.terminal.includes("Whoever opens the link can also send text to this command, once."), "the terminal says what the visitor can do");
    check(await inside(page).locator("#refresh").count() === 0, "no refresh");
    await comment(page, 41, "First words");
    await inside(page).locator(".file-list").getByText("zone.ts").first().click();
    await write(page, 2, "Half a sent", "zone.ts");
    check(!await asksBeforeReload(page), "a reload loses nothing");
    check((await page.locator("#comment-code").textContent()).trim() === "2  two", "the code of the line");
    await reload(page);
    await connected(page);
    await field(page).waitFor();
    check(await field(page).inputValue() === "Half a sent", "the text that was being written");
    check(await page.locator("#comment-place").textContent() === "zone.ts, new line 2", "its place, with the name of the file");
    check((await page.locator("#comment-code").textContent()).startsWith("These lines are not loaded yet."), "without its code");
    await cardOf(page, "cart.ts").locator(".new-number.commented").getByText("41", { exact: true }).waitFor();
    await shot(page, engine, "restored-1280");
    await page.setViewportSize({ width: 390, height: 740 });
    await shot(page, engine, "restored-390");
    await page.setViewportSize({ width: 1280, height: 720 });
    // The list is closed now, because the panel leaves little room.
    await cardOf(page, "zone.ts").scrollIntoViewIfNeeded();
    await page.locator("#comment-code").filter({ hasText: /^2 {2}two$/ }).waitFor();
    check(await field(page).inputValue() === "Half a sent", "the text stays");
    await field(page).fill("Half a sentence");
    await press(page, "Save comment");
    await noteIs(page, "2 comments, not sent");
    // Again, and now a comment is edited and all are sent without the code of one.
    await reload(page);
    await connected(page);
    await noteIs(page, "2 comments, not sent");
    await press(page, "Send feedback…");
    const places = await page.locator("#send-list .comment-place").allTextContents();
    check(places.join() === "cart.ts, new line 41,zone.ts, new line 2", "both are listed");
    await press(page, "Edit the comment on zone.ts, new line 2");
    await field(page).fill("A sentence");
    await press(page, "Save comment");
    await page.locator("#general-text").fill("In general");
    await reload(page);
    await connected(page);
    await press(page, "Send feedback…");
    check(await page.locator("#general-text").inputValue() === "In general", "the general text");
    await press(page, "Send");
    await ended(page, "Feedback sent");
    await shot(page, engine, "sent-1280");
    await printedOnce(server, ["First words", "A sentence", "In general"]);
    check(server.report().includes("## `zone.ts`, new line 2") && !server.report().includes("Half"), "the right places and the last text");
    check(server.requests.filter(path => path === "/api/review").length === 1, "one request");
    await nothingLeft(page);
    await reload(page);
    await said(page, "Missing or invalid launch ticket");
    check(await page.locator("#ended-panel").isHidden(), "nothing comes back");
  },
  async "reading the session again in the same page"({ page, server }) {
    await open(page, server);
    await comment(page, 41, "Only one");
    for (let time = 0; time < 2; time++) {
      await readAgain(page);
      await connected(page);
    }
    await noteIs(page, "1 comment, not sent");
    await cardOf(page, "cart.ts").locator(".new-number.commented").first().waitFor();
    await sendAll(page);
    await ended(page, "Feedback sent");
    await printedOnce(server, ["Only one"]);
  },
  async "a wrong entry in the storage"({ page, server }) {
    await open(page, server);
    await comment(page, 41, "Real");
    const good = JSON.parse(await entry(page));
    const place = { fileId: "f1", side: "new", first: 41, last: 41 };
    // The first is the positive control.
    for (const [right, change] of [[true, { general: "Changed" }], [false, { more: 1 }], [false, { comparison: "another" }], [false, { comments: [{ ...place, fileId: "f99", text: "x" }] }], [false, { draft: { ...place, text: "x", index: 7 } }]]) {
      // After the page stored its own, so that this is what the next one finds.
      await page.evaluate(text => { addEventListener("pagehide", () => sessionStorage.setItem("between-review", text)); }, JSON.stringify({ ...good, ...change }));
      await reload(page);
      await connected(page);
      await noteIs(page, right ? "1 comment, not sent" : "Press a line number to comment on it.");
      check((await entry(page) !== null) === right, "a wrong entry is deleted");
    }
    await comment(page, 42, "After it");
    await sendAll(page);
    await ended(page, "Feedback sent");
    await printedOnce(server, ["After it"]);
    check(!server.report().includes("Real"), "nothing of the wrong entries");
  },
  async "a storage that is blocked"({ page, server }) {
    await page.addInitScript(() => { Object.defineProperty(self, "sessionStorage", { get() { throw new DOMException("no storage", "SecurityError"); } }); });
    await open(page, server);
    check(!await asksBeforeReload(page), "nothing to lose yet");
    await comment(page, 41, "In memory");
    check(await asksBeforeReload(page), "the page warns");
    await sendAll(page);
    await ended(page, "Feedback sent");
    await printedOnce(server, ["In memory"]);
  },
  async "a storage that becomes full"({ page, server }) {
    await open(page, server);
    await comment(page, 41, "Fits");
    check(await entry(page) !== null && !await asksBeforeReload(page), "stored");
    await page.evaluate(() => {
      // Browsers count this limit in different ways, so fill it in smaller steps.
      for (let size = 1 << 20, part = 0; size >= 1; size >>= 1) {
        try { while (part < 200) { sessionStorage.setItem(`other${part}`, "x".repeat(size)); part++; } } catch { /* A smaller part can fit. */ }
      }
    });
    await write(page, 42, "x".repeat(3000));
    check(await entry(page) === null, "no old state is left");
    check(await asksBeforeReload(page), "the page warns");
    await press(page, "Save comment");
    await noteIs(page, "2 comments, not sent");
    await page.evaluate(() => { for (const name of Object.keys(sessionStorage)) if (name.startsWith("other")) sessionStorage.removeItem(name); });
    await comment(page, 43, "Fits again");
    check(await entry(page) !== null && !await asksBeforeReload(page), "stored again");
    await sendAll(page);
    await ended(page, "Feedback sent");
    await printedOnce(server, ["Fits", "Fits again"]);
    await nothingLeft(page);
  },
  async "a reload while the feedback is sent"({ page, server, edge, engine }) {
    await open(page, server);
    await comment(page, 41, "On its way");
    edge.hold = path => path === "/api/review" ? new Promise(() => {}) : undefined;
    await sendAll(page);
    await printedOnce(server, ["On its way"]);
    check(JSON.parse(await entry(page)).began === true, "it is stored that sending began");
    await reload(page);
    await said(page, "This session has ended. Ask for a new link.");
    await ended(page, "It is not known whether the feedback arrived");
    check(await page.locator("#ended-text").inputValue() === "File 1, new line 41\nOn its way", "the text to copy");
    await shot(page, engine, "unknown-1280");
    await page.setViewportSize({ width: 390, height: 740 });
    await shot(page, engine, "unknown-390");
    await nothingLeft(page);
    check(server.reports() === 1, "still one report");
  },
  async "a denial after a reload without a request"({ page, server }) {
    await open(page, server);
    await comment(page, 41, "Never sent");
    await server.command("end");
    await reload(page);
    await ended(page, "The feedback was not sent");
    check((await page.locator("#ended-text").inputValue()).endsWith("Never sent"), "the text to copy");
    await nothingLeft(page);
    check(server.reports() === 0, "no report");
  },
  async "answers that are not from Between"({ page, server, edge }) {
    await open(page, server);
    await comment(page, 41, "Once");
    await press(page, "Send feedback…");
    const says = text => page.locator("#send-note").filter({ hasText: text }).waitFor();
    // The positive control: the same status from Between itself.
    await server.command("full");
    await press(page, "Send");
    await says("nothing was sent");
    await server.command("room");
    for (const [status, body] of [[503, "<html>busy</html>"], [400, "bad request"], [413, "{}"], [403, "<html>denied</html>"], [408, '{"error":"request rejected"}'], [502, ""], [200, "<html></html>"]]) {
      edge.foreign = { status, body };
      await press(page, "Send");
      await says("There was no clear answer, so it is not known whether the feedback arrived.");
      check(await page.locator("iframe").count() === 1, "the page goes on");
    }
    edge.foreign = undefined;
    check(server.reports() === 0, "Between saw none of them");
    await press(page, "Send");
    await ended(page, "Feedback sent");
    await printedOnce(server, ["Once"]);
  },
  async "a second tab and an earlier token"({ page, context, server }) {
    await open(page, server);
    await comment(page, 41, "From the first tab");
    const second = await context.newPage();
    second.setDefaultTimeout(10000);
    await visit(second);
    await connected(second);
    await noteIs(second, "Press a line number to comment on it.");
    const body = { v: 11, resource: JSON.parse(await entry(page)).comparison, generation: 1, comments: [], general: "Past the browser" };
    check(await server.ask(server.tokens[0], "/api/review", body) === 403, "the earlier token is refused");
    // The positive control: with the current one, only the body is wrong.
    check(await server.ask(server.tokens[1], "/api/review", {}) === 400, "the current token is not");
    await sendAll(page);
    await ended(page, "The feedback was not sent");
    check((await page.locator("#ended-text").inputValue()) === "cart.ts, new line 41\nFrom the first tab", "the text to copy");
    check(await entry(page) === null && await keys(second) === 1, "the comments are gone, and the key of the other tab stays");
    await comment(second, 42, "From the second tab");
    await reload(second);
    await connected(second);
    await sendAll(second);
    await ended(second, "Feedback sent");
    await printedOnce(server, ["From the second tab"]);
    check(!/first tab|Past the browser/.test(server.report()), "nothing of the first");
    await nothingLeft(second);
  },
  async "a connection that fails while a person writes"({ page, server, edge }) {
    await open(page, server);
    await write(page, 41, "Written in a tunnel of a train");
    edge.cut = path => path.startsWith("/api/");
    await readAgain(page);
    await said(page, "Reload this page to try again.");
    await ended(page, "Your comments are kept in this tab");
    await reload(page);
    await said(page, "The session could not be continued. Reload this page to try again.");
    await ended(page, "Your comments are kept in this tab");
    edge.cut = () => false;
    await reload(page);
    await connected(page);
    check(await field(page).inputValue() === "Written in a tunnel of a train", "it is back");
    await press(page, "Save comment");
    await sendAll(page);
    await ended(page, "Feedback sent");
    await printedOnce(server, ["Written in a tunnel of a train"]);
  },
  async "a phone, also with a keyboard on the screen"({ page, server, engine }) {
    await page.setViewportSize({ width: 390, height: 740 });
    await open(page, server);
    const list = inside(page).locator(".list-button");
    if (await list.getAttribute("aria-expanded") === "true") await list.click();
    await cardOf(page, "cart.ts").scrollIntoViewIfNeeded();
    await write(page, 41, "From a phone");
    await shot(page, engine, "comment-390");
    const reachable = async (panel, ids) => {
      for (const id of ids) {
        await page.locator(`#${id}`).scrollIntoViewIfNeeded();
        const seen = await page.evaluate(([panel, id]) => {
          const box = document.getElementById(id).getBoundingClientRect(), around = document.getElementById(panel).getBoundingClientRect();
          return box.top >= Math.max(0, around.top) - 1 && box.bottom <= Math.min(innerHeight, around.bottom) + 1 && document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2)?.id === id && document.documentElement.scrollWidth <= innerWidth;
        }, [panel, id]);
        check(seen, `${id} can be reached`);
      }
    };
    await page.setViewportSize({ width: 390, height: 400 });
    await reachable("comment-panel", ["comment-save", "comment-cancel", "comment-text"]);
    await shot(page, engine, "comment-390x400");
    // A tap leaves the state of a pointer above the button, which stays readable.
    await page.locator("#comment-save").hover();
    check(await page.locator("#comment-save").evaluate(button => getComputedStyle(button).backgroundColor) === "rgb(5, 80, 174)", "white words on a dark button");
    await press(page, "Save comment");
    await press(page, "Send feedback…");
    await reachable("send-panel", ["general-text", "send-back", "send-button"]);
    await shot(page, engine, "send-390x400");
    await page.setViewportSize({ width: 390, height: 740 });
    await shot(page, engine, "send-390");
    await press(page, "Send");
    await ended(page, "Feedback sent");
    await shot(page, engine, "sent-390");
    await printedOnce(server, ["From a phone"]);
  },
};

async function run(name, type, program, edge) {
  let failed = false;
  const attempt = async (title, newContext, scenario, kind = "read") => {
    if (onlyScenario && !title.includes(onlyScenario)) return;
    let context, server;
    const violations = [];
    try {
      server = await startServer(program, kind);
      Object.assign(edge, { server, cut: () => false, hold: undefined, limited: undefined, foreign: undefined });
      context = await newContext();
      const page = await context.newPage();
      page.setDefaultTimeout(10000);
      // Firefox also reports the icon that it looks for by itself.
      page.on("console", message => { if (/Content.Security.Policy/i.test(message.text()) && !message.text().includes("/favicon.ico")) violations.push(title); });
      await scenario({ page, context, server, edge, engine: name });
      check(title === "a viewer that looks for the key" || violations.length === 0, "no violation of the policy");
      check(!server.terminal.some(line => /[0-9a-f]{64}/.test(line)), "no credential in the terminal");
      if (kind === "confirm") {
        check(server.terminal.filter(line => line.includes(server.code)).length === 1, "the terminal shows the code once");
        check(server.carried.every(path => path === "/api/session/redeem"), "only the redemption has the code");
      }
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
    for (const [title, scenario] of Object.entries(confirmed)) await attempt(title, () => browser.newContext({ ignoreHTTPSErrors: true }), scenario, "confirm");
    for (const [title, scenario] of Object.entries(reviewed)) await attempt(title, () => browser.newContext({ ignoreHTTPSErrors: true }), scenario, "review");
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
