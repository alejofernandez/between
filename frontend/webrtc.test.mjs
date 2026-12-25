// The viewer removes WebRTC before anything else. SR-18, SR-33, T-09.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import vm from "node:vm";
import { build } from "esbuild";

const built = await build({ entryPoints: ["src/webrtc.ts"], bundle: true, write: false, platform: "neutral", format: "iife", globalName: "webrtcModule" });
const context = vm.createContext({});
vm.runInContext(built.outputFiles[0].text, context);
const { removeWebRtc } = context.webrtcModule;
const viewer = await readFile(new URL("../src/web/viewer.js", import.meta.url), "utf8");

test("removes every WebRTC global and nothing else", () => {
  const scope = { RTCPeerConnection: 1, webkitRTCPeerConnection: 1, mozRTCIceCandidate: 1, fetch: 1, myRTCPeerConnection: 1, WebRTC: 1 };
  Object.defineProperty(scope, "RTCDataChannel", { value: 1, configurable: true, enumerable: false });
  removeWebRtc(scope);
  assert.deepEqual(Object.getOwnPropertyNames(scope), ["fetch", "myRTCPeerConnection", "WebRTC"]);
});

test("fails when a WebRTC global stays", () => {
  const fixed = Object.defineProperty({}, "RTCPeerConnection", { value: 1, configurable: false });
  assert.throws(() => removeWebRtc(fixed));
  // Deleting the own property would only uncover this one.
  const inherited = Object.assign(Object.create({ RTCPeerConnection: 1 }), { RTCPeerConnection: 1 });
  assert.throws(() => removeWebRtc(inherited));
});

// Runs the embedded viewer until it first uses the page, which has no value here.
function startViewer(configurable) {
  const used = [];
  const scope = vm.createContext({ TextEncoder });
  vm.runInContext(`Object.defineProperty(globalThis, "RTCPeerConnection", { value: function () {}, configurable: ${configurable} });`, scope);
  for (const name of ["window", "document", "location", "parent", "MessageChannel", "setTimeout", "requestAnimationFrame"]) {
    Object.defineProperty(scope, name, { configurable: true, get() {
      used.push({ name, webrtc: vm.runInContext("typeof RTCPeerConnection", scope) });
    } });
  }
  let message;
  try { vm.runInContext(viewer, scope); } catch (error) { message = error.message; }
  return { used, message };
}

test("the embedded viewer removes WebRTC before it uses the page", () => {
  const { used } = startViewer(true);
  assert.ok(used.length > 0);
  assert.equal(used[0].webrtc, "undefined");
});

test("the embedded viewer stops before it uses the page when WebRTC stays", () => {
  const { used, message } = startViewer(false);
  assert.deepEqual(used, []);
  assert.equal(message, "WebRTC could not be removed");
});
