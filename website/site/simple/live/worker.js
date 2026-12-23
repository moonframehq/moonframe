// Runs windows.txt (Simple's windows, Moonframe's components) in Sheprd's
// Luau VM, away from the page. A message goes in, the drawn tree comes back.
// The bytes are Sheprd's `Tag` format: a tag, then little-endian lengths.
import createLuau from "./luau.js";

const MEMORY = 16 * 1024 * 1024, INTERRUPTS = 4_000_000, MILLISECONDS = 1500;
const text = new TextEncoder(), words = new TextDecoder();

function encode(value) {
  const out = [];
  const sized = (tag, size) => out.push(tag, size & 255, size >> 8 & 255, size >> 16 & 255, size >>> 24);
  const string = value => { const bytes = text.encode(value); sized(4, bytes.length); for (const byte of bytes) out.push(byte); };
  (function write(value) {
    if (value === null || value === undefined) out.push(0);
    else if (typeof value === "boolean") out.push(value ? 2 : 1);
    else if (typeof value === "number") out.push(3, ...new Uint8Array(Float64Array.of(value).buffer));
    else if (typeof value === "string") string(value);
    else if (Array.isArray(value)) { sized(5, value.length); value.forEach(write); }
    else {
      const fields = Object.entries(value).filter(([, field]) => field !== undefined);
      sized(6, fields.length);
      // A key is a string without its tag.
      for (const [key, field] of fields) { const at = out.length; string(key); out.splice(at, 1); write(field); }
    }
  })(value);
  return Uint8Array.from(out);
}

function decode(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.length);
  let at = 0;
  const size = () => (at += 4, view.getUint32(at - 4, true));
  const string = () => { const length = size(); at += length; return words.decode(bytes.subarray(at - length, at)); };
  return (function read() {
    switch (bytes[at++]) {
      case 1: return false;
      case 2: return true;
      case 3: return at += 8, view.getFloat64(at - 8, true);
      case 4: return string();
      case 5: return Array.from({ length: size() }, read);
      case 6: { const map = {}; for (let left = size(); left > 0; left--) { const key = string(); map[key] = read(); } return map; }
      default: return null;
    }
  })();
}

/** A message is `{open: source, state}`, a window's file and what it kept, or
    `{send}`, one from its controls. A file that fails leaves the last window. */
export function start(vm, bundle) {
  let handle;
  const out = at => { const from = vm._component_out_ptr(at); return vm.HEAPU8.slice(from, from + vm._component_out_len(at)); };
  const call = (at, name, bytes) => {
    const from = vm._luau_alloc(bytes.length);
    vm.HEAPU8.set(bytes, from);
    const ran = vm[name](at, from, bytes.length);
    vm._luau_free(from);
    if (!ran) throw new Error(words.decode(out(at)));
  };
  const update = (at, message) => {
    call(at, "_component_update", encode(message));
    return JSON.parse(decode(out(at))[0].data.join(""));
  };
  return message => {
    if (message.open === undefined) return update(handle, message);
    const next = vm._component_create(MEMORY, INTERRUPTS, MILLISECONDS);
    try {
      call(next, "_component_load", text.encode(bundle.replace("--[[window]]", () => message.open)));
      const drawn = update(next, { open: true, state: message.state });
      if (handle) vm._component_destroy(handle);
      handle = next;
      return drawn;
    } catch (error) {
      vm._component_destroy(next);
      throw error;
    }
  };
}

if (globalThis.WorkerGlobalScope) {
  const ready = Promise.all([createLuau(), fetch(new URL("windows.txt", import.meta.url)).then(reply => {
    if (!reply.ok) throw new Error("windows.txt: " + reply.status);
    return reply.text();
  })]).then(([vm, bundle]) => start(vm, bundle));
  ready.then(() => postMessage({ ready: true }), error => postMessage({ error: error.message }));
  onmessage = async ({ data }) => {
    try { postMessage({ id: data.id, drawn: (await ready)(data.message) }); }
    catch (error) { postMessage({ id: data.id, error: error.message }); }
  };
}
