// The login a 4.x panel left in this browser, if there is one: a token, or an
// Ed25519 key that can sign but not be read. Used once, to move it over.

function record(mode, act) {
  return new Promise((resolve) => {
    const open = indexedDB.open("breeze-auth", 1);
    // Never there before: not an old panel's browser.
    open.onupgradeneeded = () => open.transaction.abort();
    open.onerror = () => resolve(null);
    open.onsuccess = () => {
      const db = open.result;
      try {
        const t = db.transaction("signer", mode);
        const got = act(t.objectStore("signer"));
        t.oncomplete = () => { db.close(); resolve(got.result ?? null); };
        t.onerror = t.onabort = () => { db.close(); resolve(null); };
      } catch { db.close(); resolve(null); }
    };
  });
}

export async function old_key_id() {
  const r = await record("readonly", (s) => s.get("device"));
  return r?.privateKey ? r.keyId : undefined;
}

export async function old_sign(text) {
  const r = await record("readonly", (s) => s.get("device"));
  const bytes = new TextEncoder().encode(text);
  return new Uint8Array(await crypto.subtle.sign({ name: "Ed25519" }, r.privateKey, bytes));
}

export async function old_forget() {
  await record("readwrite", (s) => s.delete("device"));
}
