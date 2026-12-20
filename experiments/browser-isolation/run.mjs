import assert from 'node:assert/strict';
import http from 'node:http';
import { setTimeout as sleep } from 'node:timers/promises';
import { writeFile } from 'node:fs/promises';
import { makeFixture } from './fixture.mjs';

const pw = await import(process.env.PLAYWRIGHT_MODULE ?? 'playwright');
const matrix = [];
const engines = process.argv.slice(2).length ? process.argv.slice(2) : ['chromium', 'firefox', 'webkit'];

async function setup(browser, { weakViewer = false, restrictFramePath = false, badResponse = false } = {}) {
  const fixture = await makeFixture({ weakViewer, restrictFramePath });
  const context = await browser.newContext({ serviceWorkers: 'block' });
  const external = [];
  await context.route('**/*', route => {
    const url = new URL(route.request().url());
    if (![fixture.origin, fixture.sinkOrigin].includes(url.origin)) { external.push(url.origin); return route.abort(); }
    return route.continue();
  });
  const page = await context.newPage();
  const cleanup = async () => { await context.close(); await fixture.close(); };
  try {
    await page.goto(`${fixture.origin}/host${badResponse ? '?bad-response=1' : ''}`);
    await page.waitForFunction(expected => window.spike?.state === expected, badResponse ? 'revoked' : 'connected', { timeout: 5000 });
    const frame = page.frames().find(item => item.url().startsWith(`${fixture.origin}/viewer`));
    assert.ok(frame);
    if (!badResponse) await frame.waitForFunction(() => window.spike?.connected);
    return { ...fixture, frame, page, context, external, cleanup };
  } catch (error) { await cleanup(); throw error; }
}
async function sibling({ page, origin }) {
  await page.evaluate(() => {
    const sibling = document.createElement('iframe'); sibling.setAttribute('sandbox', 'allow-scripts'); sibling.src = '/relay'; document.body.append(sibling);
  });
  await page.locator('iframe').nth(1).waitFor();
  const frame = page.frames().find(item => item.url() === `${origin}/relay`);
  // Frame navigation is asynchronous; use a locator handle if still blank.
  const result = frame ?? await (await page.locator('iframe').nth(1).elementHandle()).contentFrame();
  await result.waitForFunction(() => !!window.spike?.forge);
  return result;
}
function rawStatus(origin, headers) {
  return new Promise((resolve, reject) => {
    const request = http.request(`${origin}/session`, { method: 'POST', headers }, response => { response.resume(); response.on('end', () => resolve(response.statusCode)); });
    request.on('error', reject); request.end();
  });
}
const tests = {
  async 'positive channel, opaque origin and DOM/storage isolation'({ page, frame, receipts }) {
    const observation = await frame.evaluate(() => spike.isolate());
    assert.equal(observation.origin, 'null');
    assert.deepEqual(observation.reads, Array(4).fill('SecurityError'));
    const id = await frame.evaluate(() => spike.send());
    await frame.waitForFunction(id => spike.responses.some(item => item.id === id), id);
    assert.deepEqual(await frame.evaluate(() => spike.responses[0]), { id, result: { comparison: 'synthetic-a' } });
    const stats = await page.evaluate(() => spike.stats);
    assert.equal(stats.origin, 'null'); assert.equal(stats.operations, 1);
    assert.equal(receipts.filter(x => x === 'app /api').length, 1);
    return observation;
  },
  async 'wrong resource denied and channel revoked'({ frame, page }) {
    const id = await frame.evaluate(() => spike.send({ resource: 'synthetic-b' }));
    await page.waitForFunction(() => spike.state === 'revoked');
    await frame.waitForFunction(id => spike.responses.some(item => item.id === id && item.error === 'denied'), id);
    assert.equal(await page.evaluate(() => spike.stats.operations), 0);
  },
  async 'malformed schema denied'({ frame, page }) {
    await frame.evaluate(() => spike.send({ unexpected: 'field' }));
    await page.waitForFunction(() => spike.state === 'revoked');
    assert.equal(await page.evaluate(() => spike.stats.operations), 0);
  },
  async 'unknown method denied'({ frame, page }) {
    await frame.evaluate(() => spike.send({ op: 'execute' }));
    await page.waitForFunction(() => spike.state === 'revoked');
    assert.equal(await page.evaluate(() => spike.stats.operations), 0);
  },
  async 'unrelated opaque iframe forged bootstrap rejected' (fixture) {
    const relay = await sibling(fixture);
    const nonce = await fixture.page.locator('iframe').first().evaluate(frame => new URL(frame.src).hash.slice(1));
    await relay.evaluate(nonce => spike.forge(nonce), nonce);
    await fixture.page.waitForFunction(() => spike.stats.rejected === 1);
    assert.equal(await fixture.page.evaluate(() => spike.stats.accepted), 1);
    assert.equal(await fixture.page.evaluate(() => spike.state), 'connected');
  },
  async 'repeated bootstrap from viewer invalidates channel'({ frame, page }) {
    await frame.evaluate(() => spike.replay());
    await page.waitForFunction(() => spike.state === 'revoked');
    assert.equal(await page.evaluate(() => spike.stats.accepted), 1);
  },
  async 'explicit revocation prevents subsequent operations'({ page, frame }) {
    await page.evaluate(() => spike.revoke());
    await frame.evaluate(() => spike.send());
    await sleep(250);
    assert.equal(await page.evaluate(() => spike.stats.operations), 0);
  },
  async 'port transfer grants relay same authorized operations; revocation blocks it'(fixture) {
    const relay = await sibling(fixture);
    await fixture.frame.evaluate(() => spike.delegate());
    await relay.waitForFunction(() => spike.ready);
    await relay.evaluate(() => spike.send(1));
    await relay.waitForFunction(() => spike.responses.some(item => item.id === 1));
    assert.equal(await relay.evaluate(() => spike.responses[0].result.comparison), 'synthetic-a');
    await fixture.page.evaluate(() => spike.revoke());
    await relay.evaluate(() => spike.send(2));
    await sleep(250);
    assert.equal(await fixture.page.evaluate(() => spike.stats.operations), 1);
    return { delegatedAuthorizedData: true, subsequentAfterRevoke: false };
  },
  async 'navigation revokes on load; delegated channel during load gap'(fixture) {
    const relay = await sibling(fixture);
    await fixture.frame.evaluate(() => spike.delegate());
    await relay.waitForFunction(() => spike.ready);
    await fixture.frame.evaluate(origin => spike.probe('self', `${origin}/slow?nav-gap`), fixture.origin);
    // The local server receives the navigation before sending the delayed response.
    for (let i = 0; i < 50 && !fixture.receipts.includes('app /slow?nav-gap'); i++) await sleep(10);
    const started = fixture.receipts.includes('app /slow?nav-gap');
    await relay.evaluate(() => spike.send(3));
    await sleep(150);
    const beforeLoad = await fixture.page.evaluate(() => spike.stats.operations);
    await fixture.page.waitForFunction(() => spike.state === 'revoked', { timeout: 5000 });
    await relay.evaluate(() => spike.send(4));
    await sleep(250);
    assert.equal(await fixture.page.evaluate(() => spike.stats.operations), beforeLoad);
    return { navigationReceived: started, operationsBeforeLoadRevocation: beforeLoad };
  },
  async 'replace iframe removes access after explicit revoke'({ page, frame }) {
    await page.evaluate(() => { spike.revoke(); document.querySelector('iframe').replaceWith(document.createElement('iframe')); });
    assert.equal(await page.evaluate(() => spike.state), 'revoked');
    return { oldFrameDetached: frame.isDetached() };
  },
  async 'HTTP host and origin guards'({ origin, page }) {
    // Node fetch normalizes Host; raw http.request allows a real forged Host header.
    assert.equal(await rawStatus(origin, { Host: 'wrong.invalid', Origin: origin }), 403);
    assert.equal(await rawStatus(origin, { Origin: 'null' }), 403);
    assert.equal(await page.evaluate(() => spike.state), 'connected');
  },
  async 'viewer direct API attempt'({ origin, frame, receipts }) {
    const before = receipts.filter(item => item === 'app /api').length;
    await frame.evaluate(url => spike.probe('api', url), `${origin}/api`);
    assert.equal(receipts.filter(item => item === 'app /api').length, before);
  },
  async 'allowlisted script URL leaks query to local listener'({ origin, frame, receipts }) {
    await frame.evaluate(url => spike.probe('script', url), `${origin}/viewer.js?synthetic-script-query`);
    await sleep(350);
    return { received: receipts.includes('app /viewer.js?synthetic-script-query') };
  },
};

for (const kind of ['fetch', 'xhr', 'beacon', 'image', 'script', 'style', 'frame', 'worker', 'blob-worker', 'data-script', 'eval', 'form', 'top', 'popup', 'self', 'link']) {
  for (const destination of ['app', 'sink']) {
    // Blob URLs are independent of destination.
    if (['blob-worker', 'data-script', 'eval'].includes(kind) && destination === 'sink') continue;
    tests[`CSP ${kind} -> ${destination}`] = async fixture => {
      const { frame, origin, sinkOrigin, receipts, page, context } = fixture;
      const target = `${destination === 'app' ? origin : sinkOrigin}/probe?${kind}`;
      let outcome;
      try {
        // CDP Runtime.evaluate can bypass CSP's unsafe-eval restriction; drive a real input event instead.
        if (kind === 'eval') {
          await frame.locator('#eval-probe').click();
          await frame.waitForFunction(() => !!spike.evalResult);
          outcome = await frame.evaluate(() => spike.evalResult);
        } else outcome = await frame.evaluate(({ kind, target }) => spike.probe(kind, target), { kind, target });
      }
      catch (error) { outcome = error.name; }
      await sleep(350);
      const received = receipts.includes(`${destination} /probe?${kind}`);
      const navigated = page.url() !== `${origin}/host` || frame.url() !== `${origin}/viewer` && !frame.url().startsWith(`${origin}/viewer#`);
      if (!['self', 'link'].includes(kind)) assert.equal(received, false, `${kind} request reached ${destination}`);
      if (kind === 'top') assert.equal(page.url(), `${origin}/host`);
      if (kind === 'popup') assert.equal(context.pages().length, 1);
      if (['blob-worker', 'data-script', 'eval'].includes(kind)) assert.notEqual(outcome, 'executed');
      return { outcome, received, navigated };
    };
  }
}

for (const engine of engines) {
  const browser = await pw[engine].launch({ headless: true });
  const results = [];
  try {
    for (const [name, test] of Object.entries(tests)) {
      let fixture;
      try {
        fixture = await setup(browser);
        const detail = await test(fixture);
        assert.deepEqual(fixture.external, [], 'external fixture requests attempted');
        results.push({ name, status: 'pass', detail });
      } catch (error) { results.push({ name, status: 'fail', error: error.message }); }
      finally { if (fixture) await fixture.cleanup(); }
      console.log(`${engine}: ${results.at(-1).status} ${name} ${JSON.stringify(results.at(-1).detail ?? results.at(-1).error ?? '')}`);
    }
    // Red-control proves a genuinely weakened viewer can send to the observer despite CORS denying a response.
    const weak = await setup(browser, { weakViewer: true });
    try {
      await weak.frame.evaluate(origin => spike.probe('fetch', `${origin}/probe?weak`), weak.sinkOrigin);
      assert.ok(weak.receipts.includes('sink /probe?weak'), 'weak control did not reach observer');
      results.push({ name: 'red control: loosen connect-src', status: 'pass', detail: 'request received by controlled sink' });
    } catch (error) { results.push({ name: 'red control: loosen connect-src', status: 'fail', error: error.message }); }
    finally { await weak.cleanup(); }
    const rejected = await setup(browser, { badResponse: true });
    try { assert.equal(await rejected.page.evaluate(() => spike.stats.accepted), 0); results.push({ name: 'wrong nonce from expected viewer denied', status: 'pass' }); }
    catch (error) { results.push({ name: 'wrong nonce from expected viewer denied', status: 'fail', error: error.message }); }
    finally { await rejected.cleanup(); }
    for (const suffix of ['/probe?strict-path', '/viewer?strict-query', '/viewer.js?strict-script']) {
      const strict = await setup(browser, { restrictFramePath: true });
      try {
        await strict.frame.evaluate(url => spike.probe('self', url), strict.origin + suffix);
        await sleep(350);
        results.push({ name: `strict frame-src navigation ${suffix}`, status: 'pass', detail: { received: strict.receipts.includes(`app ${suffix}`) } });
      } catch (error) { results.push({ name: `strict frame-src navigation ${suffix}`, status: 'fail', error: error.message }); }
      finally { await strict.cleanup(); }
    }
  } finally { matrix.push({ engine, version: browser.version(), results }); await browser.close(); }
}
const result = { platform: process.platform, arch: process.arch, node: process.version, playwright: '1.62.1', matrix };
await writeFile(new URL('results.local.json', import.meta.url), JSON.stringify(result, null, 2));
console.log(JSON.stringify(matrix.map(({ engine, version, results }) => ({ engine, version, pass: results.filter(r => r.status === 'pass').length, fail: results.filter(r => r.status === 'fail').length }))));
if (matrix.some(item => item.results.some(result => result.status === 'fail'))) process.exitCode = 1;
