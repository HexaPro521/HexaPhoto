// Page side of HexaPhoto: file pickers, downloads, preferences and crash recovery.
import init, { start, deliver } from './hexaphoto_web.js';

const OPEN = 0, RECOVER = 3;
const bytesOf = async blob => new Uint8Array(await blob.arrayBuffer());
const session = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
let modified = false;

// Unsaved work lives in IndexedDB under "<session>:<document>".
const db = new Promise((ok, fail) => {
  const r = indexedDB.open('hexaphoto', 1);
  r.onupgradeneeded = () => r.result.createObjectStore('recovery');
  r.onsuccess = () => ok(r.result);
  r.onerror = () => fail(r.error);
});
db.catch(() => {});
async function store(mode, f) {
  const t = (await db).transaction('recovery', mode), r = f(t.objectStore('recovery'));
  return new Promise((ok, fail) => { t.oncomplete = () => ok(r?.result); t.onerror = t.onabort = () => fail(t.error); });
}
let recovered = []; // old records, kept until this session has stored its own copy
const quiet = p => p.catch(e => console.warn('Recovery storage:', e));

globalThis.hexa = {
  pick(kind, accept) {
    const i = Object.assign(document.createElement('input'), { type: 'file', multiple: kind === OPEN });
    // Phones hide project files when a list is given, so filter only on computers.
    if (!matchMedia('(pointer: coarse)').matches) i.accept = accept;
    i.style.display = 'none';
    document.body.append(i);
    i.oncancel = () => i.remove();
    i.onchange = async () => { for (const f of i.files) deliver(kind, f.name, await bytesOf(f)); i.remove(); };
    i.click();
  },
  save(name, type, bytes) {
    const a = Object.assign(document.createElement('a'), { download: name, href: URL.createObjectURL(new Blob([bytes], { type })) });
    document.body.append(a); a.click(); a.remove();
    setTimeout(() => URL.revokeObjectURL(a.href), 60000);
  },
  title(t, m) { document.title = t; modified = m; },
  autosave(key, bytes) {
    const id = `${session}:${key}`;
    quiet(store('readwrite', s => bytes ? s.put(bytes, id) : s.delete(id)).then(() => {
      const old = recovered; recovered = [];
      return old.length ? store('readwrite', s => { old.forEach(k => s.delete(k)); }) : null;
    }));
  },
  loadPrefs() {
    try { const s = localStorage.getItem('hexaphoto-prefs'); return s ? Uint8Array.from(atob(s), c => c.charCodeAt(0)) : undefined; } catch { return undefined; }
  },
  storePrefs(b) { try { localStorage.setItem('hexaphoto-prefs', btoa(String.fromCharCode(...b))); } catch { /* storage may be off */ } },
};

addEventListener('beforeunload', e => { if (modified) e.preventDefault(); });
for (const n of ['dragover', 'drop']) addEventListener(n, async e => {
  if (!e.dataTransfer?.types.includes('Files')) return;
  e.preventDefault(); e.stopImmediatePropagation();
  if (n === 'drop') for (const f of [...e.dataTransfer.files]) deliver(OPEN, f.name, await bytesOf(f));
}, true);

// Reopens work left by a tab that is no longer running.
async function recover() {
  const live = new Set((await navigator.locks.query()).held.map(l => l.name));
  const keys = await store('readonly', s => s.getAllKeys());
  for (const k of keys) {
    const owner = k.split(':')[0];
    if (owner === session || recovered.includes(k) || live.has(`hexaphoto-${owner}`)) continue;
    const b = await store('readonly', s => s.get(k));
    if (b) { deliver(RECOVER, 'Recovered image.hexa', b); recovered.push(k); }
  }
}

const $ = id => document.getElementById(id);
async function main() {
  const r = await fetch('hexaphoto_web_bg.wasm');
  if (!r.ok) throw new Error(`the program file could not be downloaded (${r.status})`);
  const total = r.headers.get('Content-Encoding') ? 0 : +r.headers.get('Content-Length');
  let got = 0;
  const count = new TransformStream({ transform(c, out) { got += c.length; if (total) $('bar').value = got / total; out.enqueue(c); } });
  const wasm = await new Response(r.body.pipeThrough(count)).arrayBuffer();
  await init({ module_or_path: wasm });
  await start($('app'));
  $('load').remove();
  $('app').focus();
  if (navigator.locks) {
    navigator.locks.request(`hexaphoto-${session}`, () => new Promise(() => {}));
    await quiet(recover());
    // A tab that was just reloaded can hold its lock a moment longer.
    setTimeout(() => quiet(recover()), 4000);
  }
}
main().catch(e => {
  console.error(e);
  $('bar').remove();
  $('msg').textContent = `HexaPhoto could not start: ${e?.message ?? e}. It needs a current browser with WebGL 2.`;
});
