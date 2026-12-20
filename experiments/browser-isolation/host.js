(async () => {
  const token = (await (await fetch('/session', { method: 'POST' })).json()).token;
  localStorage.setItem('synthetic-probe', 'noncredential-host-data');
  const nonce = crypto.randomUUID(); // Document bootstrap marker; not a session token.
  const iframe = document.createElement('iframe');
  iframe.setAttribute('sandbox', 'allow-scripts');
  iframe.src = `/viewer${new URL(location.href).searchParams.has('bad-response') ? '?bad-response=1' : ''}#${nonce}`;
  let port;
  let state = 'loading';
  let generation = 0;
  const stats = { accepted: 0, rejected: 0, operations: 0, origin: null, revocations: 0 };
  const exactKeys = (value, keys) => value && typeof value === 'object' && Object.keys(value).sort().join(',') === keys.sort().join(',');
  function revoke() {
    if (port) port.close();
    port = undefined;
    state = 'revoked';
    stats.revocations++;
  }
  window.spike = { stats, get state() { return state; }, revoke };
  iframe.addEventListener('load', () => {
    if (++generation !== 1 || state !== 'loading') { revoke(); return; }
    state = 'awaiting';
    setTimeout(() => { if (state === 'awaiting') revoke(); }, 1500);
    // Opaque origin requires wildcard for this nonprivileged probe, never a port or credential.
    iframe.contentWindow.postMessage({ v: 1, kind: 'probe', nonce }, '*');
  });
  window.addEventListener('message', event => {
    if (event.source !== iframe.contentWindow || event.origin !== 'null') {
      stats.rejected++;
      event.ports.forEach(candidate => candidate.close());
      return;
    }
    if (state !== 'awaiting' || !exactKeys(event.data, ['v', 'kind', 'nonce']) || event.data.v !== 1 || event.data.kind !== 'ready' || event.data.nonce !== nonce || event.ports.length !== 1) {
      stats.rejected++;
      event.ports.forEach(candidate => candidate.close());
      revoke();
      return;
    }
    state = 'connected';
    stats.accepted++;
    stats.origin = event.origin;
    const channel = event.ports[0];
    port = channel;
    channel.onmessage = async ({ data }) => {
      if (state !== 'connected' || port !== channel) return;
      if (!exactKeys(data, ['v', 'id', 'op', 'resource']) || data.v !== 1 || !Number.isSafeInteger(data.id) || data.op !== 'read' || data.resource !== 'synthetic-a') {
        channel.postMessage({ id: data?.id ?? null, error: 'denied' });
        revoke();
        return;
      }
      const response = await fetch('/api', { method: 'POST', headers: { Authorization: `Bearer ${token}` } });
      const body = await response.json();
      if (state !== 'connected' || port !== channel) return;
      stats.operations++;
      channel.postMessage({ id: data.id, result: body });
    };
    channel.postMessage({ v: 1, kind: 'connected' });
    document.getElementById('status').textContent = 'connected';
  });
  document.body.append(iframe);
})();
