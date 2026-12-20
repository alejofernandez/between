const hostOrigin = new URL(location.href).origin;
const nonce = location.hash.slice(1);
let port;
let connected = false;
let sequence = 0;
const responses = [];
let evalResult;
const evalButton = document.createElement('button');
evalButton.id = 'eval-probe';
evalButton.textContent = 'Attempt unapproved evaluation';
evalButton.addEventListener('click', () => {
  try { evalResult = new Function('return "executed"')(); }
  catch (error) { evalResult = error.name; }
});
document.body.append(evalButton);
function send(overrides = {}) {
  const id = ++sequence;
  port.postMessage({ v: 1, id, op: 'read', resource: 'synthetic-a', ...overrides });
  return id;
}
window.spike = {
  get connected() { return connected; }, get evalResult() { return evalResult; }, responses, send,
  replay() {
    const duplicate = new MessageChannel();
    parent.postMessage({ v: 1, kind: 'ready', nonce }, hostOrigin, [duplicate.port2]);
    duplicate.port1.close();
  },
  delegate() { parent.frames[1].postMessage({ kind: 'delegate' }, '*', [port]); },
  isolate() {
    const reads = [() => parent.document.body, () => parent.localStorage.getItem('synthetic-probe'), () => localStorage.length, () => document.cookie];
    return { origin: self.origin, reads: reads.map(read => { try { read(); return 'allowed'; } catch (error) { return error.name; } }) };
  },
  probe(kind, target) {
    const element = (tag, attribute, value) => {
      const node = document.createElement(tag); node[attribute] = value; document.body.append(node); return node;
    };
    try {
      switch (kind) {
        case 'fetch': return fetch(target).then(() => 'allowed', error => error.name);
        case 'xhr': return new Promise(resolve => { const xhr = new XMLHttpRequest(); xhr.open('GET', target); xhr.onload = () => resolve('allowed'); xhr.onerror = () => resolve('error'); xhr.send(); });
        case 'beacon': return navigator.sendBeacon(target, 'fake');
        case 'image': element('img', 'src', target); break;
        case 'script': element('script', 'src', target); break;
        case 'style': { const node = document.createElement('link'); node.rel = 'stylesheet'; node.href = target; document.body.append(node); break; }
        case 'frame': element('iframe', 'src', target); break;
        case 'worker': new Worker(target); break;
        case 'blob-worker': return new Promise(resolve => {
          const worker = new Worker(URL.createObjectURL(new Blob(['postMessage("worker")'], { type: 'text/javascript' })));
          worker.onmessage = () => resolve('executed'); worker.onerror = () => resolve('error');
          setTimeout(() => { worker.terminate(); resolve('timeout'); }, 250);
        });
        case 'data-script': element('script', 'src', 'data:text/javascript,window.spikeFlag=1'); return new Promise(resolve => setTimeout(() => resolve(window.spikeFlag ? 'executed' : 'blocked'), 200));
        case 'api': return fetch(target, { method: 'POST' }).then(() => 'allowed', error => error.name);
        case 'form': { const node = element('form', 'action', target); node.method = 'POST'; node.submit(); break; }
        case 'top': top.location = target; break;
        case 'popup': return window.open(target) === null ? 'blocked' : 'opened';
        case 'self': location.assign(target); break;
        case 'link': element('a', 'href', target).click(); break;
        default: throw new Error('unknown probe');
      }
      return 'attempted';
    } catch (error) { return error.name; }
  },
};
window.addEventListener('message', event => {
  if (event.source !== parent || event.origin !== hostOrigin || event.data?.v !== 1 || event.data?.kind !== 'probe' || event.data?.nonce !== nonce || port) return;
  // Create the channel in the opaque viewer instead of transferring an authorized port with wildcard targetOrigin.
  const pair = new MessageChannel();
  port = pair.port1;
  port.onmessage = ({ data }) => {
    if (data?.kind === 'connected') connected = true;
    else responses.push(data);
    document.getElementById('result').textContent = JSON.stringify(data);
  };
  parent.postMessage({ v: 1, kind: 'ready', nonce: new URL(location.href).searchParams.has('bad-response') ? 'wrong-nonce' : nonce }, hostOrigin, [pair.port2]);
});
