let port;
const responses = [];
window.spike = {
  responses,
  get ready() { return !!port; },
  send(id) { port.postMessage({ v: 1, id, op: 'read', resource: 'synthetic-a' }); },
  forge(nonce) {
    const pair = new MessageChannel();
    parent.postMessage({ v: 1, kind: 'ready', nonce }, new URL(location.href).origin, [pair.port2]);
    pair.port1.close();
  },
};
window.addEventListener('message', event => {
  if (event.data?.kind !== 'delegate' || event.ports.length !== 1) return;
  port = event.ports[0];
  port.onmessage = ({ data }) => responses.push(data);
});
