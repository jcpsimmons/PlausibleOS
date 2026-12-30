// The page side of src/web.rs. Rust owns the desktop. This file forwards
// events, draws finished frames and supplies browser services.
const STORE = "PlausibleOS:";
const MAX_UPLOAD = 64 * 1024 * 1024;
const $ = (id) => document.getElementById(id);
const screen = $("screen"), input = $("input"), note = $("note");
const context = screen.getContext("2d", { alpha: false });
const surface = document.createElement("canvas");
const surfaceContext = surface.getContext("2d", { alpha: false });
const encoder = new TextEncoder(), decoder = new TextDecoder();
const options = new URLSearchParams(location.search);

let pos;
let stopped = false;
const bytes = (at, length) => new Uint8Array(pos.memory.buffer, at, length);
const text = (at, length) => decoder.decode(bytes(at, length));

/** Fill Rust's staging buffer and return the length of the first part. */
function stage(first, second = new Uint8Array()) {
  const head = typeof first === "string" ? encoder.encode(first) : first;
  const at = pos.pos_buffer(head.length + second.length);
  const target = bytes(at, head.length + second.length);
  target.set(head);
  target.set(second, head.length);
  return head.length;
}

function halt(message) {
  stopped = true;
  screen.style.cursor = "";
  screen.hidden = true;
  note.textContent = message;
}

// Clipboard. A paste event is the only source that needs no permission, so a
// keyboard paste waits for it. A menu paste has to ask the browser.
let copied = "", pasteKey = false;
const deliver = guard((value) => { stage(value); pos.pos_text(1); });
function paste() {
  if (pasteKey) return;
  const read = navigator.clipboard?.readText?.() ?? Promise.reject();
  read.then(deliver, () => deliver(copied));
}

// localStorage holds text. One character per byte keeps binary files exact.
// `known` is each value as this tab last saw it. A different stored value
// means another tab saved the file, and this one must not replace it.
const known = new Map();
const FULL = 1, BLOCKED = 2, CHANGED = 3;
function change(key, value) {
  try {
    if (localStorage.getItem(key) !== (known.get(key) ?? null)) return CHANGED;
  } catch { return BLOCKED; }
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch { return FULL; }
  if (value === null) known.delete(key);
  else known.set(key, value);
  return 0;
}
function store(path, length, data, size) {
  let value = "";
  const source = bytes(data, size);
  for (let i = 0; i < size; i += 8192)
    value += String.fromCharCode(...source.subarray(i, i + 8192));
  return change(STORE + text(path, length), value);
}
function load(key, value) {
  const name = key.slice(STORE.length);
  if (value === null) {
    known.delete(key);
    stage(name);
    pos.pos_forget();
  } else {
    known.set(key, value);
    pos.pos_restore(stage(name, Uint8Array.from(value, (c) => c.charCodeAt(0))));
  }
}
function restore() {
  try {
    for (const key of Object.keys(localStorage))
      if (key.startsWith(STORE)) load(key, localStorage.getItem(key));
  } catch { /* blocked: a save will say so */ }
}
/** Another tab saved or removed something. A null key is a full clear. */
function follow(event) {
  if (event.key === null) for (const key of [...known.keys()]) load(key, null);
  else if (event.key.startsWith(STORE)) load(event.key, event.newValue);
}

function download(name, length, data, size) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([bytes(data, size).slice()]));
  link.download = text(name, length);
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 60000);
}

async function send(file, dropped) {
  if (file.size > MAX_UPLOAD) return dropped || cancelled();
  const data = new Uint8Array(await file.arrayBuffer());
  guard(() => pos.pos_file(stage(file.name, data), dropped ? 1 : 0))();
}
const cancelled = guard(() => pos.pos_file_cancelled());
function pick(at, length) {
  const picker = document.createElement("input");
  picker.type = "file";
  picker.accept = text(at, length).split(",").filter(Boolean).map((e) => "." + e).join(",");
  picker.oncancel = cancelled;
  picker.onchange = () => picker.files[0] ? send(picker.files[0], false) : cancelled();
  picker.click();
}

const requests = new Map();
async function request(id, call) {
  const abort = new AbortController();
  requests.set(id, abort);
  let late = false;
  const timer = setTimeout(() => { late = true; abort.abort(); }, call.seconds * 1000);
  let meta, body = new Uint8Array();
  try {
    const reply = await fetch(call.url, {
      method: call.body == null ? "GET" : "POST",
      headers: call.headers, body: call.body ?? undefined,
      redirect: call.redirect, credentials: "omit", referrerPolicy: "no-referrer", signal: abort.signal,
    });
    const parts = [];
    let size = 0;
    for (const reader = reply.body?.getReader(); reader;) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.length;
      if (size > call.limit) { abort.abort(); throw "size"; }
      parts.push(value);
    }
    body = new Uint8Array(size);
    let at = 0;
    for (const part of parts) { body.set(part, at); at += part.length; }
    meta = { status: reply.status, url: reply.url, type: reply.headers.get("content-type") ?? "" };
  } catch (error) {
    meta = { error: late ? "timeout" : error === "size" ? "size" : "blocked" };
    body = new Uint8Array();
  }
  clearTimeout(timer);
  if (requests.delete(id)) guard(() => pos.pos_fetched(id, stage(JSON.stringify(meta), body)))();
}

const sounds = new Map();
let speaker;
function beep() {
  try {
    speaker ??= new AudioContext();
    const tone = speaker.createOscillator(), level = speaker.createGain();
    tone.type = "square";
    tone.frequency.value = 800;
    level.gain.value = 0.05;
    tone.connect(level).connect(speaker.destination);
    tone.start();
    tone.stop(speaker.currentTime + 0.12);
  } catch { /* no audio device */ }
}

const imports = {
  clock: () => Date.now(),
  timezone: () => -new Date().getTimezoneOffset(),
  entropy: () => crypto.getRandomValues(new Uint32Array(1))[0],
  beep,
  quit: () => halt("It's now safe to close this tab.\n\nReload to start PlausibleOS again."),
  fail: (at, length) => { console.error(text(at, length)); stopped = true; },
  copy: (at, length) => {
    copied = text(at, length);
    navigator.clipboard?.writeText(copied).catch(() => {});
  },
  paste,
  browse: (at, length) => { window.open(text(at, length), "_blank", "noopener,noreferrer"); },
  pick, store, download,
  forget: (at, length) => change(STORE + text(at, length), null),
  fetch: (id, at, length) => { request(id, JSON.parse(text(at, length))); },
  abort: (id) => { const r = requests.get(id); requests.delete(id); r?.abort(); },
  sound_open: (id, at, length) => {
    const url = URL.createObjectURL(new Blob([bytes(at, length).slice()], { type: "audio/wav" }));
    sounds.set(id, Object.assign(new Audio(url), { preload: "auto" }));
  },
  sound_play: (id) => { sounds.get(id)?.play().catch(() => {}); },
  sound_pause: (id) => { sounds.get(id)?.pause(); },
  sound_seek: (id, seconds) => { const s = sounds.get(id); if (s) s.currentTime = seconds; },
  sound_position: (id) => sounds.get(id)?.currentTime ?? 0,
  sound_playing: (id) => { const s = sounds.get(id); return +!!(s && !s.paused && !s.ended); },
  sound_close: (id) => {
    const s = sounds.get(id);
    sounds.delete(id);
    if (s) { s.pause(); URL.revokeObjectURL(s.src); }
  },
};

/** A Rust panic traps. Say so once and leave the saved files alone. */
function guard(run) {
  return (event) => {
    if (stopped) return;
    try { return run(event); } catch (error) {
      console.error(error);
      halt("PlausibleOS stopped unexpectedly.\n\nReload to start again. Saved files are kept.");
    }
  };
}

// The canvas has one backing pixel per physical screen pixel.
let density = 1;
function measure(entry) {
  density = window.devicePixelRatio || 1;
  const box = entry?.devicePixelContentBoxSize?.[0];
  const css = screen.getBoundingClientRect();
  // The exact box settles rounding. Device emulation can report it unscaled.
  const exact = (size, length) =>
    Math.abs(size - length * density) <= 1 ? size : Math.round(length * density);
  const width = exact(box?.inlineSize, css.width);
  const height = exact(box?.blockSize, css.height);
  if (screen.width !== width || screen.height !== height) {
    screen.width = width;
    screen.height = height;
  }
  return [Math.max(width, 1), Math.max(height, 1), density];
}

function draw() {
  const at = pos.pos_frame();
  if (!at) return;
  const [w, h, x, y, aw, ah] = [0, 1, 2, 3, 4, 5].map((i) => pos.pos_layout(i));
  if (surface.width !== w || surface.height !== h) { surface.width = w; surface.height = h; }
  surfaceContext.putImageData(
    new ImageData(new Uint8ClampedArray(pos.memory.buffer, at, w * h * 4), w, h), 0, 0);
  context.imageSmoothingEnabled = false; // nearest neighbor, reset by a resize
  context.fillStyle = "#000";
  context.fillRect(0, 0, screen.width, screen.height);
  context.drawImage(surface, x, y, aw, ah);
}

// Left Option and Alt open menus. Right Option and AltGr type characters.
let rightAlt = false;
const modifiers = (e) => {
  const alt = e.altKey && !rightAlt && !e.getModifierState?.("AltGraph");
  const ctrl = e.ctrlKey && !e.getModifierState?.("AltGraph");
  return (e.shiftKey ? 1 : 0) | (ctrl ? 2 : 0) | (alt ? 4 : 0) | (e.metaKey ? 8 : 0);
};
/** Keys the outer browser should keep. */
const reserved = (e) =>
  /^F1[12]$/.test(e.key) ||
  ((e.ctrlKey || e.metaKey) && (/^[rtwnq]$/i.test(e.key) || (e.shiftKey && /^[ijc]$/i.test(e.key))));

function listen() {
  const on = (target, name, run, settings) => target.addEventListener(name, guard(run), settings);
  const point = (kind) => (e) => {
    const box = screen.getBoundingClientRect();
    const x = (e.clientX - box.left) * screen.width / box.width;
    const y = (e.clientY - box.top) * screen.height / box.height;
    const own = pos.pos_pointer(kind, x, y, Math.max(e.button, 0), modifiers(e));
    screen.style.cursor = own ? "none" : "";
  };
  on(screen, "pointerdown", (e) => {
    e.preventDefault();
    if (e.isPrimary === false) return;
    if (e.pointerType !== "touch") { input.inputMode = "text"; input.focus({ preventScroll: true }); }
    try { screen.setPointerCapture(e.pointerId); } catch {}
    point(1)(e);
  });
  on(screen, "pointermove", (e) => {
    if (e.isPrimary !== false) point(0)(e);
  });
  for (const name of ["pointerup", "pointercancel"])
    on(screen, name, (e) => { if (e.isPrimary !== false) point(2)(e); });
  on(screen, "pointerleave", point(3));
  on(screen, "contextmenu", (e) => e.preventDefault());
  on(screen, "wheel", (e) => {
    e.preventDefault();
    const unit = e.deltaMode === 0 ? density : e.deltaMode === 2 ? 20 : 1;
    pos.pos_wheel(e.deltaX * unit, e.deltaY * unit, e.deltaMode === 0 ? 1 : 0, modifiers(e));
  }, { passive: false });

  const key = (down) => (e) => {
    if (e.key === "Alt") rightAlt = down && e.location === 2;
    if (e.isComposing || e.key === "Process" || e.key === "Dead" || reserved(e)) return;
    const isPaste = down && (e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "v";
    pasteKey = isPaste;
    const used = pos.pos_key(down ? 1 : 0, stage(e.key, encoder.encode(e.code)), modifiers(e));
    pasteKey = false;
    if (isPaste) return; // the paste event below carries the text
    if (used || e.key === "Alt") e.preventDefault();
  };
  on(window, "keydown", key(true));
  on(window, "keyup", key(false));
  on(window, "paste", (e) => {
    e.preventDefault();
    deliver(e.clipboardData?.getData("text/plain") || copied);
  });
  // Input methods and touch keyboards commit text here.
  const commit = (value) => {
    input.value = "";
    if (value) { stage(value); pos.pos_text(0); }
  };
  on(input, "beforeinput", (e) => {
    if (e.isComposing) return;
    const name = { deleteContentBackward: "Backspace", insertLineBreak: "Enter" }[e.inputType];
    e.preventDefault();
    if (name) pos.pos_key(1, stage(name), 0);
    else commit(e.data);
  });
  on(input, "compositionend", (e) => commit(e.data));
  $("keys").onclick = () => { input.inputMode = "text"; input.focus({ preventScroll: true }); };

  on(window, "blur", () => { rightAlt = false; pos.pos_blur(); });
  on(window, "dragover", (e) => e.preventDefault());
  on(window, "drop", (e) => {
    e.preventDefault();
    if (e.dataTransfer?.files[0]) send(e.dataTransfer.files[0], true);
  });
  window.addEventListener("beforeunload", (e) => {
    if (!stopped && pos.pos_unsaved()) e.preventDefault();
  });

  const resize = guard((entries) => { pos.pos_resize(...measure(entries?.[0])); draw(); });
  const observer = new ResizeObserver(resize);
  try { observer.observe(screen, { box: "device-pixel-content-box" }); }
  catch { observer.observe(screen); }
}

async function boot() {
  const source = fetch("plausibleos.wasm");
  const load = WebAssembly.instantiateStreaming(source, { pos: imports }).catch(async () =>
    // A plain file server may not send application/wasm.
    WebAssembly.instantiate(await (await fetch("plausibleos.wasm")).arrayBuffer(), { pos: imports }));
  pos = (await load).instance.exports;
  const reference = options.has("reference");
  if (!reference) {
    restore();
    window.addEventListener("storage", guard(follow));
  }
  pos.pos_boot(...measure(), reference ? 1 : 0, options.get("size") === "fill" ? 1 : 0);
  listen();
  note.textContent = "";
  input.focus({ preventScroll: true });
  const start = performance.now();
  setInterval(guard(() => pos.pos_tick(performance.now() - start)), 50);
  const frame = guard(() => { draw(); requestAnimationFrame(frame); });
  frame();
  document.documentElement.dataset.ready = "1";
}
boot().catch((error) => {
  console.error(error);
  halt("PlausibleOS could not start in this browser.");
});
