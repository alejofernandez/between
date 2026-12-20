import http from 'node:http';
import { randomBytes } from 'node:crypto';
import { readFile } from 'node:fs/promises';

const assets = new Map(await Promise.all(['host.js', 'viewer.js', 'relay.js'].map(async name => [name, await readFile(new URL(name, import.meta.url))])));
const token = randomBytes(32).toString('hex'); // Synthetic fixture credential, never persisted.

const listen = handler => new Promise((resolve, reject) => {
  const server = http.createServer(handler);
  server.once('error', reject);
  server.listen(0, '127.0.0.1', () => resolve(server));
});

export async function makeFixture({ weakViewer = false, restrictFramePath = false } = {}) {
  const receipts = [];
  const sink = await listen((request, response) => {
    receipts.push(`sink ${request.url}`);
    response.writeHead(200, { 'Content-Type': 'text/plain', 'Cache-Control': 'no-store' }).end('controlled sink');
  });
  const sinkOrigin = `http://127.0.0.1:${sink.address().port}`;
  const app = await listen(async (request, response) => {
    const origin = `http://127.0.0.1:${app.address().port}`;
    const url = new URL(request.url, origin);
    const send = (status, type, body, extra = {}) => response.writeHead(status, {
      'Content-Type': type, 'Cache-Control': 'no-store', 'X-Content-Type-Options': 'nosniff', 'Referrer-Policy': 'no-referrer', ...extra,
    }).end(body);
    receipts.push(`app ${url.pathname}${url.search}`); // No credential-bearing query/fragment in fixture.
    if (request.headers.host !== new URL(origin).host) return send(403, 'text/plain', 'host denied');
    if (url.pathname === '/host') {
      const policy = `default-src 'none'; script-src ${origin}/host.js; connect-src ${origin}; frame-src ${origin}${restrictFramePath ? '/viewer' : ''}; frame-ancestors 'none'; base-uri 'none'; form-action 'none'; object-src 'none'`;
      return send(200, 'text/html', '<!doctype html><meta charset=utf-8><title>Spike host</title><p id="status">initializing</p><script src="/host.js"></script>', { 'Content-Security-Policy': policy, 'Cross-Origin-Opener-Policy': 'same-origin' });
    }
    if (url.pathname === '/viewer' || url.pathname === '/relay') {
      const name = url.pathname.slice(1);
      const policy = `default-src 'none'; script-src ${origin}/${name}.js; ${weakViewer ? `connect-src ${origin} ${sinkOrigin}; ` : ''}frame-ancestors ${origin}; base-uri 'none'; form-action 'none'; object-src 'none'`;
      return send(200, 'text/html', `<!doctype html><meta charset=utf-8><title>Spike ${name}</title><p id="result">ready</p><script src="/${name}.js"></script>`, { 'Content-Security-Policy': policy });
    }
    if (url.pathname === '/slow' || url.pathname === '/probe') {
      if (url.pathname === '/slow') await new Promise(resolve => setTimeout(resolve, 600));
      return send(200, 'text/html', '<!doctype html><title>Controlled navigation target</title>', { 'Content-Security-Policy': "default-src 'none'; frame-ancestors 'self'" });
    }
    if (assets.has(url.pathname.slice(1))) return send(200, 'text/javascript', assets.get(url.pathname.slice(1)));
    if (url.pathname === '/session' || url.pathname === '/api') {
      // Fixture handshake only. No production ticket-redemption implementation.
      if (request.method !== 'POST' || request.headers.origin !== origin) return send(403, 'text/plain', 'request denied');
      if (url.pathname === '/session') return send(200, 'application/json', JSON.stringify({ token }));
      if (request.headers.authorization !== `Bearer ${token}`) return send(403, 'text/plain', 'credential denied');
      return send(200, 'application/json', JSON.stringify({ comparison: 'synthetic-a' }));
    }
    return send(404, 'text/plain', 'not found');
  });
  const origin = `http://127.0.0.1:${app.address().port}`;
  return { origin, sinkOrigin, receipts, close: async () => {
    await Promise.all([app, sink].map(server => new Promise(resolve => server.close(resolve))));
  } };
}
