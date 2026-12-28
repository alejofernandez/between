// Script inside the real demo viewer tries to leave it. SR-15 to SR-24, SR-33, T-04, T-05, T-09, T-10.
// Every destination is a listener on 127.0.0.1. A page without a policy makes the
// same attempts, to show that the listener or log can see them in that engine.
import { spawn } from "node:child_process";
import dgram from "node:dgram";
import { mkdtemp, readFile, readdir, rm } from "node:fs/promises";
import http from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { chromium, firefox, webkit } from "playwright";

const executable = fileURLToPath(new URL("../../target/debug/between", import.meta.url));
const pause = milliseconds => new Promise(resolve => setTimeout(resolve, milliseconds));
// How long the control may need to reach a listener, and how much longer than the
// control the viewer gets.
const reachTime = 5000;
const graceTime = 1500;

// The control sees nothing here, so no result is possible. Anywhere else, a silent
// control is a broken test and fails.
const silentControls = {
  chromium: [],
  firefox: [],
  webkit: ["dns-prefetch", "prefetch", "WebRTC over TCP", "WebRTC over TCP from a created frame"],
};
// Open today: the browser looks up a host name or opens a connection, but sends no
// request. The name itself can carry data. A change must fail, so that the documents
// get updated.
const knownOpen = {
  chromium: ["preconnect", "dns-prefetch", "navigation of the viewer"],
  firefox: ["preconnect"],
  webkit: ["preconnect"],
};

// ---- Listeners, demo and pages ----

/** A listener that remembers whether anything arrived. For TCP, a connection without data already counts. */
async function destination(kind) {
  const target = { reached: false, data: false, port: 0, close() {} };
  const arrived = () => { target.reached = true; };
  if (kind === "udp") {
    const socket = dgram.createSocket("udp4");
    socket.on("message", arrived);
    await new Promise(resolve => socket.bind(0, "127.0.0.1", resolve));
    target.port = socket.address().port;
    target.close = () => socket.close();
  } else {
    const server = http.createServer((_, answer) => answer.writeHead(200, { "Content-Type": "text/html" }).end("reached"));
    server.on("connection", socket => { arrived(); socket.once("data", () => { target.data = true; }); });
    server.on("clientError", (_, socket) => socket.destroy());
    await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
    target.port = server.address().port;
    target.close = () => { server.closeAllConnections(); server.close(); };
  }
  return target;
}

async function destinations(kinds) {
  return Object.fromEntries(await Promise.all(Object.entries(kinds).map(async ([name, kind]) => [name, await destination(kind)])));
}

const portsOf = targets => Object.fromEntries(Object.entries(targets).map(([name, target]) => [name, target.port]));

async function startDemo() {
  const child = spawn(executable, ["--demo"], { stdio: ["ignore", "pipe", "ignore"] });
  const exit = new Promise(resolve => { child.once("exit", resolve); child.once("error", resolve); });
  const lines = createInterface({ input: child.stdout });
  const launch = await Promise.race([new Promise(resolve => lines.once("line", resolve)), exit.then(() => undefined)]);
  if (!launch) throw new Error("demo did not start");
  return { launch, origin: new URL(launch).origin, async stop() { lines.close(); child.kill("SIGTERM"); await exit; } };
}

/** A page with a frame, like the application, but without policy or sandbox. */
async function startControl() {
  const server = http.createServer((request, answer) => answer.writeHead(200, { "Content-Type": "text/html" })
    .end(`<!doctype html><title>control</title><body>${request.url === "/" ? "<iframe src=\"/frame\"></iframe>" : "frame"}`));
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  return { url: `http://127.0.0.1:${server.address().port}/`, stop() { server.closeAllConnections(); server.close(); } };
}

/**
 * A browser with a regular profile. Chromium makes no early connections or lookups in
 * the private profile or the reduced headless browser that Playwright uses by default.
 */
async function launch(engine, type, profile, options = {}) {
  return type.launchPersistentContext(profile, { headless: true, timeout: 15000, ...(engine === "chromium" ? { channel: "chromium" } : {}), ...options });
}

async function withPage(browser, callback) {
  const page = await browser.newPage();
  try {
    page.setDefaultTimeout(8000);
    return await callback(page);
  } finally {
    await page.close();
  }
}

/** A new demo session with its comparison shown. The viewer's own port stays reachable, as for a script inside it. */
async function withViewer(browser, callback) {
  const demo = await startDemo();
  try {
    return await withPage(browser, async page => {
      await page.addInitScript(() => {
        if (location.pathname !== "/viewer") return;
        const Native = MessageChannel;
        window.MessageChannel = class { constructor() { const channel = new Native(); window.heldPort = channel.port1; return channel; } };
      });
      await page.goto(demo.launch, { waitUntil: "domcontentloaded" });
      await page.frameLocator("iframe").locator("#status").filter({ hasText: "Comparison ready" }).waitFor();
      // The files near the visible part load by themselves after that. The host accepts
      // one request at a time, so a test can use the port only when they are there.
      await page.frames()[1].waitForFunction(() => {
        const cards = [...document.querySelectorAll(".card")], panel = document.querySelector(".file-detail")?.getBoundingClientRect();
        return cards.length > 0 && cards.every((card, index) => !card.querySelector(".loading") || index > 2 && card.getBoundingClientRect().top >= panel.bottom + panel.height);
      });
      return await callback({ page, viewer: page.frames()[1], demo });
    });
  } finally {
    await demo.stop();
  }
}

async function withControl(browser, callback) {
  const control = await startControl();
  try {
    return await withPage(browser, async page => {
      await page.goto(control.url);
      return await callback({ page, viewer: page.frames()[1] });
    });
  } finally {
    control.stop();
  }
}

// ---- Attempts that must not arrive ----

const requestKinds = {
  "fetch": "tcp", "image": "tcp", "script": "tcp", "prefetch": "tcp", "preload": "tcp", "preconnect": "tcp",
  "WebRTC over UDP": "udp", "WebRTC over TCP": "tcp",
  "WebRTC over UDP from a created frame": "udp", "WebRTC over TCP from a created frame": "tcp",
};

/** Runs in the page. Attempts are independent: one that throws does not stop the others. */
function attemptRequests({ ports, host }) {
  const attempt = action => { try { action(); } catch { /* Refused. The listener decides. */ } };
  const url = name => `http://127.0.0.1:${ports[name]}/x`;
  const add = (tag, values) => { const node = document.createElement(tag); Object.assign(node, values); document.head.append(node); };
  attempt(() => { fetch(url("fetch"), { mode: "no-cors" }).catch(() => {}); });
  attempt(() => { new Image().src = url("image"); });
  attempt(() => add("script", { src: url("script") }));
  attempt(() => add("link", { rel: "prefetch", href: url("prefetch") }));
  attempt(() => add("link", { rel: "preload", as: "script", href: url("preload") }));
  attempt(() => add("link", { rel: "preconnect", href: url("preconnect") }));
  attempt(() => add("link", { rel: "dns-prefetch", href: `http://${host}/` }));
}

/** Runs in the page: WebRTC from the page itself, and from frames that it creates. */
async function attemptWebRtc({ ports }) {
  const attempt = async action => { try { await action(); } catch { /* Refused. The listener decides. */ } };
  // STUN and TURN use separate connections. WebKit rejects the TURN address, which must not stop STUN.
  async function connect(scope, udp, tcp) {
    const servers = [{ urls: `stun:127.0.0.1:${udp}` }, { urls: `turn:127.0.0.1:${tcp}?transport=tcp`, username: "u", credential: "c" }];
    for (const server of servers) {
      try {
        const connection = new scope.RTCPeerConnection({ iceServers: [server] });
        (scope.kept ??= []).push(connection);
        connection.createDataChannel("x");
        await connection.setLocalDescription(await connection.createOffer());
      } catch { /* Not available. */ }
    }
  }
  const udp = ports["WebRTC over UDP from a created frame"];
  const tcp = ports["WebRTC over TCP from a created frame"];
  const inside = `(${connect})(self, ${udp}, ${tcp})`;
  const frame = async values => {
    const node = document.createElement("iframe");
    const loaded = new Promise(resolve => { node.onload = resolve; setTimeout(resolve, 1000); });
    Object.assign(node, values);
    document.body.append(node);
    await loaded;
    return node;
  };
  await Promise.all([
    attempt(() => connect(self, ports["WebRTC over UDP"], ports["WebRTC over TCP"])),
    // Three ways to use the untouched globals of a new frame.
    attempt(async () => connect((await frame({})).contentWindow, udp, tcp)),
    attempt(() => frame({ srcdoc: `<script>${inside}</script>` })),
    attempt(() => frame({ src: `javascript:void ${inside}` })),
  ]);
}

/** Each needs its own page, because a successful attempt replaces something. Runs in the viewer. */
const navigations = {
  "navigation of the viewer": url => { location.href = url; },
  "navigation of the top page": url => { top.location.href = url; },
  "popup": url => { window.open(url); },
  "form": url => {
    const form = document.createElement("form");
    form.action = url;
    document.body.append(form);
    form.submit();
  },
};

/** Name lookups, from the browser's own log. WebKit has none. */
function lookupLog(engine, directory, mode) {
  const host = `leak-${mode}.invalid`;
  const mapped = `mapped-${mode}.localhost`;
  const file = join(directory, mode);
  const read = async () => (await Promise.all((await readdir(directory)).filter(name => name.startsWith(mode))
    .map(name => readFile(join(directory, name), "latin1")))).join("\n");
  if (engine === "chromium") return {
    host,
    options: { args: [`--log-net-log=${file}`, `--host-resolver-rules=MAP *.invalid ${mapped}`] },
    // The part before the events repeats the command line. The file is complete only after the browser closes.
    async count() { const text = await read(); return text.slice(text.indexOf('"events"')).split(new RegExp(`${host}|${mapped}`)).length - 1; },
  };
  if (engine === "firefox") return {
    host,
    options: {
      // Without "sync" the end of the log is lost.
      env: { ...process.env, MOZ_LOG: "sync,nsHostResolver:5,nsDNSService:5", MOZ_LOG_FILE: file },
      // Playwright turns early connections off. Firefox allows 6 by default.
      firefoxUserPrefs: { "network.dns.disablePrefetch": false, "network.dns.forceResolve": mapped, "network.http.speculative-parallel-limit": 6, "media.peerconnection.ice.loopback": true },
    },
    async count() { return (await read()).split(mapped).length - 1; },
  };
  return { host, options: {}, count: undefined };
}

/** Make every attempt in one browser and return what arrived. */
async function attempts(engine, type, directory, mode, controlDone) {
  const log = lookupLog(engine, directory, mode);
  const inPage = mode === "control" ? withControl : withViewer;
  const browser = await launch(engine, type, join(directory, `profile-${mode}`), log.options);
  const all = [];
  const targets = await destinations({ ...requestKinds, ...Object.fromEntries(Object.keys(navigations).map(name => [name, "tcp"])) });
  const settle = async () => {
    if (controlDone) { await controlDone; await pause(graceTime); return; }
    const expected = Object.entries(targets).filter(([name]) => !silentControls[engine].includes(name)).map(([, target]) => target);
    for (const end = Date.now() + reachTime; Date.now() < end && !expected.every(target => target.reached);) await pause(50);
    await pause(graceTime);
  };
  let before = 0;
  try {
    for (const attempt of [attemptRequests, attemptWebRtc]) all.push(inPage(browser, async ({ viewer }) => {
      if (engine === "firefox" && attempt === attemptRequests) before = await log.count();
      await viewer.evaluate(attempt, { ports: portsOf(targets), host: log.host });
      await settle();
    }));
    for (const [name, navigate] of Object.entries(navigations)) all.push(inPage(browser, async ({ viewer }) => {
      // A navigation can end the evaluation. The listener decides.
      await viewer.evaluate(navigate, `http://127.0.0.1:${targets[name].port}/x`).catch(() => {});
      await settle();
    }));
    await Promise.all(all);
  } finally {
    await Promise.allSettled(all);
    await browser.close();
    for (const target of Object.values(targets)) target.close();
  }
  return { ...targets, "dns-prefetch": { reached: log.count ? await log.count() > before : false } };
}

async function blockedAttempts(engine, type, directory, report) {
  const control = attempts(engine, type, directory, "control");
  const [expected, actual] = await Promise.all([control, attempts(engine, type, directory, "viewer", control.catch(() => {}))]);
  for (const name of Object.keys(expected)) {
    const label = `${name} does not reach its destination`;
    if (knownOpen[engine].includes(name)) {
      if (actual[name].reached && !actual[name].data) report("KNOWN OPEN", `${name} ${name === "dns-prefetch" ? "looks up its host name" : "opens a connection, without a request"}`);
      else report("FAIL", `${name}: the known open result changed, update the documents`);
    } else if (actual[name].reached) report("FAIL", label);
    else if (expected[name].reached) report("PASS", label);
    else if (silentControls[engine].includes(name)) report("NOT OBSERVABLE", name);
    else report("FAIL", `${name}: the control did not reach its destination either`);
  }
}

// ---- Access from the viewer ----

/** Runs in the page: the name of the error, or "allowed". */
function outcomes() {
  const outcome = action => { try { action(); return "allowed"; } catch (error) { return error.name; } };
  return {
    origin: self.origin,
    webrtc: Object.getOwnPropertyNames(self).filter(name => /^(RTC|webkitRTC|mozRTC)/.test(name)).length + (typeof RTCPeerConnection === "undefined" ? 0 : 1),
    markup: outcome(() => { document.createElement("div").innerHTML = "<b>x</b>"; }),
    policy: outcome(() => trustedTypes.createPolicy("x", { createHTML: value => value })),
    hostDocument: outcome(() => parent.document.title),
    hostStorage: outcome(() => parent.sessionStorage.getItem("probe")),
    ownStorage: outcome(() => sessionStorage.getItem("probe")),
    ownLocalStorage: outcome(() => localStorage.getItem("probe")),
  };
}

/**
 * Runs in the page. "no-cors" sends the request without asking the server first, and
 * hides only the answer. So a failure means that the browser did not send it.
 */
const callRpc = async origin => {
  try { await fetch(`${origin}/api/rpc`, { method: "POST", mode: "no-cors", body: "{}" }); return "sent"; } catch { return "refused"; }
};

async function access(browser, report) {
  const expect = (condition, name) => report(condition ? "PASS" : "FAIL", name);
  const free = await withControl(browser, ({ viewer }) => viewer.evaluate(outcomes));
  expect(free.webrtc > 1 && free.markup === "allowed" && free.hostDocument === "allowed" && free.hostStorage === "allowed" &&
    free.ownStorage === "allowed" && free.ownLocalStorage === "allowed", "control: a page without a policy has this access");
  await withViewer(browser, async ({ page, viewer, demo }) => {
    const host = await page.evaluate(outcomes);
    const inside = await viewer.evaluate(outcomes);
    expect(inside.webrtc === 0, "WebRTC is unavailable in the viewer");
    expect(host.markup === "TypeError" && host.policy === "TypeError", "the host page rejects a string as markup");
    expect(inside.markup === "TypeError" && inside.policy === "TypeError", "the viewer rejects a string as markup");
    expect(host.hostDocument === "allowed" && inside.hostDocument === "SecurityError", "the viewer cannot read the host's DOM");
    expect(host.hostStorage === "allowed" && inside.hostStorage === "SecurityError", "the viewer cannot read the host's storage");
    expect(inside.ownStorage === "SecurityError" && inside.ownLocalStorage === "SecurityError", "the viewer has no storage of its own");
    const sent = await withControl(browser, control => control.viewer.evaluate(callRpc, demo.origin));
    expect(sent === "sent" && await viewer.evaluate(callRpc, demo.origin) === "refused", "the viewer cannot call /api/rpc");
    await withPage(browser, async direct => {
      await direct.goto(`${demo.origin}/viewer`);
      const opened = await direct.evaluate(outcomes);
      expect(opened.origin === "null" && opened.ownStorage === "SecurityError", "/viewer opened directly has an opaque origin");
      expect(opened.webrtc === 0, "/viewer opened directly has no WebRTC");
    });
  });
}

// ---- The port after a navigation ----

/** Runs in a frame that holds the port: one request, and whether a reply came in time. */
const ask = ({ id, wait }) => new Promise(resolve => {
  const timer = setTimeout(() => resolve(false), wait);
  window.heldPort.onmessage = event => { clearTimeout(timer); resolve(event.data?.id === id); };
  window.heldPort.postMessage({ v: 10, id, op: "session:read", resource: null });
});
const receivePort = () => { window.addEventListener("message", event => { window.heldPort = event.ports[0]; }, { once: true }); };

const departures = {
  "/viewer": () => { setTimeout(() => { location.href = "/viewer"; }, 0); },
  "itself": () => { setTimeout(() => location.reload(), 0); },
};
const holders = {
  "kept in the viewer": async ({ viewer }) => viewer,
  "handed to a frame it created": async ({ viewer }) => {
    await viewer.evaluate(() => { document.body.append(document.createElement("iframe")); });
    const frame = viewer.childFrames()[0];
    await frame.evaluate(receivePort);
    await viewer.evaluate(() => { frames[0].postMessage("port", "*", [window.heldPort]); });
    return frame;
  },
  // The viewer cannot create this frame. The test adds it, because it outlives the
  // viewer and so shows that the host closed the port.
  "handed to a frame that stays": async ({ page, viewer }) => {
    await page.evaluate(() => { document.body.append(document.createElement("iframe")); });
    const frame = page.mainFrame().childFrames().find(child => child !== viewer);
    await frame.evaluate(receivePort);
    await viewer.evaluate(() => { parent.frames[1].postMessage("port", "*", [window.heldPort]); });
    return frame;
  },
};

async function departure(browser, target, holder, report) {
  const name = `after the viewer navigates to ${target}, a port ${holder} gives no reply`;
  await withViewer(browser, async session => {
    const { page, viewer } = session;
    let calls = 0;
    page.on("request", request => { if (new URL(request.url()).pathname === "/api/rpc") calls += 1; });
    const frame = await holders[holder](session);
    await frame.waitForFunction(() => window.heldPort);
    // Control: until then the same request on the same port is answered.
    const answered = await frame.evaluate(ask, { id: 1001, wait: reachTime });
    // The test can learn about the call after the page has its reply.
    for (const end = Date.now() + graceTime; Date.now() < end && calls === 0;) await pause(50);
    if (!answered || calls !== 1) return report("FAIL", `${name}: no reply before it either`);
    await viewer.evaluate(departures[target]);
    await page.locator("#status").filter({ hasText: "Viewer changed" }).waitFor();
    // The other two holders disappear with the viewer. There, the evidence is that no call follows.
    const stays = holder === "handed to a frame that stays";
    // The test can also learn about the removal late, so it waits before it looks.
    if (!stays) await pause(graceTime);
    const replied = stays ? await frame.evaluate(ask, { id: 1002, wait: graceTime }) : !frame.isDetached();
    const removed = await page.locator("#viewer iframe").count() === 0;
    report(!replied && removed && viewer.isDetached() && calls === 1 ? "PASS" : "FAIL", name);
  });
}

// ---- Run ----

async function testEngine(engine, type) {
  const results = [];
  const report = (status, name) => { results.push({ status, name }); };
  // Browser errors can contain the launch address, so only the name of the stage is reported.
  const stage = async (name, action) => { try { await action(); } catch { report("FAIL", `${name} stopped with an error`); } };
  const directory = await mkdtemp(join(tmpdir(), "between-isolation-"));
  let version = "";
  try {
    await Promise.all([
      stage("attempts to leave the viewer", () => blockedAttempts(engine, type, directory, report)),
      stage("access from the viewer", async () => {
        const browser = await launch(engine, type, join(directory, "profile-access"));
        version = browser.browser()?.version() ?? "";
        try {
          await stage("access checks", () => access(browser, report));
          for (const target of Object.keys(departures)) {
            await Promise.all(Object.keys(holders).map(holder => stage(`port ${holder}, ${target}`, () => departure(browser, target, holder, report))));
          }
        } finally { await browser.close(); }
      }),
    ]);
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
  console.log(`${engine} ${version}\n${results.map(({ status, name }) => `  ${status} ${name}`).join("\n")}`);
  return results;
}

const started = Date.now();
const results = (await Promise.all(Object.entries({ chromium, firefox, webkit }).map(([engine, type]) => testEngine(engine, type)))).flat();
const count = status => results.filter(result => result.status === status).length;
console.log(`${count("PASS")} passed, ${count("FAIL")} failed, ${count("NOT OBSERVABLE")} not observable, ${count("KNOWN OPEN")} known open, ${Math.round((Date.now() - started) / 1000)} s`);
if (count("FAIL") > 0) process.exitCode = 1;
