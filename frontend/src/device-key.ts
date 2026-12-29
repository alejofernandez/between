// The device key of a shared page (ADR 0039). A page that came through the tunnel
// signs with it after a reload. Scripts can use the private key but not read it. A
// local page never calls anything here.

export interface DeviceKey {
  /** Changes each time a page starts to use the key. */
  id: IDBValidKey;
  readonly privateKey: CryptoKey;
  /** The uncompressed point, as 130 hexadecimal digits. */
  readonly publicKey: string;
}

const algorithm = { name: "ECDSA", namedCurve: "P-256" };
// The backend builds the same text from its own origin.
const label = "between continue-session v1";
const storeName = "device-key";
// The link must open soon, also in a browser whose storage does not answer.
const limitMs = 2000;

let database: IDBDatabase | undefined;

function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open("between", 1);
    request.onupgradeneeded = () => request.result.createObjectStore(storeName, { autoIncrement: true });
    request.onerror = request.onblocked = () => reject(new Error("storage unavailable"));
    request.onsuccess = () => {
      const opened = database = request.result;
      // Do not stand in the way when the browser deletes the data.
      opened.onversionchange = () => opened.close();
      resolve(opened);
    };
  });
}

// With an open database, the transaction starts and is committed before this
// returns, so that it survives the end of the page.
async function change<T>(mode: IDBTransactionMode, action: (store: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  let transaction: IDBTransaction;
  try {
    transaction = (database ?? await open()).transaction(storeName, mode);
  } catch {
    // A browser can close the database of a page in the background.
    transaction = (await open()).transaction(storeName, mode);
  }
  return new Promise((resolve, reject) => {
    transaction.onerror = transaction.onabort = () => reject(new Error("storage failed"));
    const request = action(transaction.objectStore(storeName));
    transaction.oncomplete = () => resolve(request.result);
    transaction.commit();
  });
}

function within<T>(promise: Promise<T>): Promise<T> {
  let timer: number;
  const limit = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error("storage timed out")), limitMs);
  });
  return Promise.race([promise, limit]).finally(() => clearTimeout(timer));
}

const hex = (bytes: ArrayBuffer) => Array.from(new Uint8Array(bytes), byte => byte.toString(16).padStart(2, "0")).join("");

const store = ({ privateKey, publicKey }: Omit<DeviceKey, "id">) => change("readwrite", keys => {
  keys.clear();
  return keys.add({ privateKey, publicKey });
});

async function load(): Promise<DeviceKey | undefined> {
  const cursor = await change("readonly", keys => keys.openCursor());
  const { privateKey, publicKey } = cursor?.value ?? {};
  if (!cursor || !(privateKey instanceof CryptoKey) || privateKey.extractable || !/^04[0-9a-f]{128}$/.test(publicKey)) return undefined;
  return { id: cursor.primaryKey, privateKey, publicKey };
}

/**
 * The key for a page with a ticket: the stored one, else a new one that replaces
 * whatever is stored. One limit counts for both. Without a key, a reload ends the
 * session.
 */
export async function obtainKey(): Promise<{ key?: DeviceKey, stored: boolean }> {
  let late = false;
  let creating = false;
  async function create(): Promise<DeviceKey> {
    const [pair] = await Promise.all([
      crypto.subtle.generateKey(algorithm, false, ["sign", "verify"]),
      change("readwrite", keys => keys.clear()),
    ]);
    const publicKey = hex(await crypto.subtle.exportKey("raw", pair.publicKey));
    if (late) throw new Error("too late");
    const key = { privateKey: pair.privateKey, publicKey };
    return { ...key, id: await store(key) };
  }
  async function obtain() {
    const key = await load().catch(() => undefined);
    if (late) throw new Error("too late");
    if (key) return { key, stored: true };
    creating = true;
    return { key: await create(), stored: false };
  }
  try {
    return await within(obtain());
  } catch {
    // This comes after everything that was started, so no new key stays stored.
    // A stored key that was only slow to load can still be used after a reload.
    late = true;
    if (creating) void deleteKeys();
    return { stored: false };
  }
}

/** The stored key, if there is a usable one. */
export async function loadKey(): Promise<DeviceKey | undefined> {
  try {
    return await within(load());
  } catch {
    return undefined;
  }
}

/**
 * Make the stored key the one of this page, after the session continued here. A
 * page that had it before can then not delete it when its token is refused.
 */
export async function claimKey(key: DeviceKey): Promise<void> {
  try {
    await within(store(key).then(id => { key.id = id; }));
  } catch {
    // It is still stored as it was, or the browser lost it.
  }
}

/** Delete `key`, unless another page of this browser uses it now. */
export const deleteKey = (key: DeviceKey) => change("readwrite", keys => keys.delete(key.id)).catch(() => {});

/** Delete every key. */
export const deleteKeys = () => change("readwrite", keys => keys.clear()).catch(() => {});

/** Sign what lets this page continue its session, and nothing else. */
export async function signChallenge(key: DeviceKey, challenge: string): Promise<string> {
  const text = [label, location.origin, challenge].join("\n");
  return hex(await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, key.privateKey, new TextEncoder().encode(text)));
}
