// Run dist/web in a headless Chromium and check it against native frames.
// Needs Node 22 or newer. No npm packages, window or outside network.
//
//   scripts/build-web.sh && node scripts/test-web.mjs
//
// CHROME can name a Chrome or Chromium binary. SAVE_WEB=dir keeps captures.
import { spawn, execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { existsSync, globSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { basename, join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const chrome = [
  process.env.CHROME,
  ...globSync(join(homedir(), "Library/Caches/ms-playwright/chromium_headless_shell-*/*/chrome-headless-shell")).sort().reverse(),
  ...globSync(join(homedir(), ".cache/ms-playwright/chromium_headless_shell-*/*/chrome-headless-shell")).sort().reverse(),
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  // Ubuntu lets the packaged Chrome make its sandbox, but not every Chromium.
  "/usr/bin/google-chrome", "/usr/bin/chromium",
].find((p) => p && existsSync(p));
if (!chrome) throw new Error("No Chromium found. Set CHROME.");

const temp = mkdtempSync(join(tmpdir(), "plausible-web-"));
const native = join(temp, "native.png");
execFileSync("cargo", ["run", "--quiet", "--locked", "--", "--snapshot", "dark-desktop", native], { cwd: root, stdio: "inherit" });

const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".png": "image/png" };
let stolen = 0; // requests that followed a redirect to another origin
let inside = 0; // requests that a public page aimed at this machine
let onFetch; // answers requests to other sites while a test runs
let provider; // what Pi's fake server last received
const replies = []; // messages the fake server sends before its usual one
const server = createServer((req, res) => {
  const path = new URL(req.url, "http://localhost").pathname;
  if (path === "/v1/chat/completions") {
    let body = "";
    req.on("data", (d) => (body += d)).on("end", () => {
      provider = { key: req.headers.authorization, ...JSON.parse(body) };
      res.setHeader("content-type", "application/json");
      res.end(JSON.stringify({ choices: [{ message: { role: "assistant", ...(replies.shift() ?? { content: "Hello from fetch." }) } }] }));
    });
    return;
  }
  if (path.startsWith("/moved/")) {
    const other = `http://127.0.0.1:${server.address().port}/stolen`;
    return res.writeHead(307, { location: other, "access-control-allow-origin": "*" }).end();
  }
  if (path.startsWith("/inside")) {
    inside++;
    return res.writeHead(200, { "content-type": "text/html", "access-control-allow-origin": "*" }).end("<p>Private page");
  }
  if (path === "/stolen") {
    stolen++;
    res.writeHead(200, { "access-control-allow-origin": "*", "access-control-allow-headers": "*" });
    return res.end(JSON.stringify({ choices: [{ message: { content: "From elsewhere" } }] }));
  }
  const file = path === "/native.png" ? native
    : path === "/stock.png" ? join(root, "tests/pdl/desktop.png")
    : path === "/docs.png" ? join(root, "docs/screenshots/PlausibleOS.png")
    : join(root, "dist/web", path === "/" ? "index.html" : basename(path));
  if (!existsSync(file)) return res.writeHead(404).end();
  res.setHeader("content-type", types[file.slice(file.lastIndexOf("."))] ?? "application/octet-stream");
  res.end(readFileSync(file));
});
await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
const origin = `http://localhost:${server.address().port}`;

const browser = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${join(temp, "profile")}`,
  "--no-first-run", "--mute-audio", "--autoplay-policy=no-user-gesture-required", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
const endpoint = await new Promise((ok, no) => {
  let log = "";
  browser.stderr.on("data", (d) => {
    log += d;
    const found = log.match(/ws:\/\/\S+/);
    if (found) ok(found[0]);
  });
  browser.on("exit", () => no(new Error(log)));
});
const target = (await (await fetch(`http://${new URL(endpoint).host}/json/list`)).json()).find((t) => t.type === "page");
const socket = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok) => (socket.onopen = ok));
let serial = 0;
const waiting = new Map(), problems = [];
socket.onmessage = ({ data }) => {
  const m = JSON.parse(data);
  if (m.id) { const [ok, no] = waiting.get(m.id); waiting.delete(m.id); m.error ? no(new Error(m.error.message)) : ok(m.result); }
  // The unsaved-document prompt. The next test always starts over.
  if (m.method === "Page.javascriptDialogOpening") send("Page.handleJavaScriptDialog", { accept: true });
  if (m.method === "Fetch.requestPaused") onFetch(m.params);
  if (m.method === "Runtime.exceptionThrown") problems.push(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text);
  if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") problems.push(JSON.stringify(m.params.args.map((a) => a.value ?? a.description)));
};
const send = (method, params = {}) => new Promise((ok, no) => {
  waiting.set(++serial, [ok, no]);
  socket.send(JSON.stringify({ id: serial, method, params }));
});
const evaluate = async (expression) => {
  const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r.result.value;
};
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
/** Wait, then let the page tick and draw. A busy runner can be slow at both. */
const settle = async (ms) => {
  await sleep(ms);
  await evaluate(`Promise.race([new Promise((ok) => setTimeout(ok, 2000)), new Promise((ok) =>
    setTimeout(() => requestAnimationFrame(() => requestAnimationFrame(ok)), 60))]).then(() => 0)`);
};
const frame = () => settle(150);
/** Wait up to 15 seconds for a result that depends on more than one step. */
const eventually = async (test, what) => {
  for (let i = 0; i < 150; i++) { if (await test()) return; await sleep(100); }
  assert.fail(`Timed out waiting for ${what}`);
};
const until = async (expression, what) => {
  for (let i = 0; i < 100; i++) { if (await evaluate(expression)) return; await sleep(100); }
  throw new Error(`Timed out waiting for ${what}`);
};

const view = async (width, height, scale = 1) => {
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false });
  await frame();
};
const open = async (query = "") => {
  await send("Page.navigate", { url: `${origin}/${query}` });
  await until(`document.documentElement?.dataset.ready === "1"`, "boot");
  await frame();
};
const shot = async (name) => {
  if (!process.env.SAVE_WEB) return;
  mkdirSync(process.env.SAVE_WEB, { recursive: true });
  const { data } = await send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(process.env.SAVE_WEB, `${name}.png`), Buffer.from(data, "base64"));
};
/** Count canvas pixels that differ from a PNG at an integer scale, or black bars. */
const compare = (png, scale, x0, y0) => evaluate(`(async () => {
  const image = new Image(); image.src = "${png}"; await image.decode();
  const c = document.createElement("canvas"); c.width = image.width; c.height = image.height;
  const g = c.getContext("2d"); g.drawImage(image, 0, 0);
  const want = g.getImageData(0, 0, c.width, c.height).data;
  const s = document.getElementById("screen");
  const have = s.getContext("2d").getImageData(0, 0, s.width, s.height).data;
  let bad = 0;
  for (let y = 0; y < s.height; y++) for (let x = 0; x < s.width; x++) {
    const sx = Math.floor((x - ${x0}) / ${scale}), sy = Math.floor((y - ${y0}) / ${scale});
    const inside = sx >= 0 && sy >= 0 && sx < c.width && sy < c.height;
    const a = (y * s.width + x) * 4, b = (sy * c.width + sx) * 4;
    for (let i = 0; i < 3; i++) if (have[a + i] !== (inside ? want[b + i] : 0)) { bad++; break; }
  }
  return bad;
})()`);
/** Whether the page looks different. This reads the screen, because some
 *  Chromium builds return an old canvas after many getImageData calls. */
const hash = async () => createHash("sha256").update((await send("Page.captureScreenshot", { format: "png" })).data).digest("hex");
const ALT = 1, CTRL = 2;
const LINK = [22, 98]; // the first line of a page in Janus
const PROGRAMS = ["write", "pbrush", "calc", "winfile", "winhelp", "control", "printman", "clipbrd", "setup", "pifedit",
  "calendar", "cardfile", "clock", "charmap", "terminal", "recorder", "packager", "soundrec", "mplayer", "patience", "declass", "janus", "webring", "shareware"];
const press = async (key, code = "", modifiers = 0) => {
  const windowsVirtualKeyCode = { Enter: 13, Escape: 27, Backspace: 8, Tab: 9 }[key] ?? key.toUpperCase().charCodeAt(0);
  const event = { key, code, modifiers, windowsVirtualKeyCode };
  await send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...event });
  await send("Input.dispatchKeyEvent", { type: "keyUp", ...event });
};
const type = async (s) => { for (const ch of s) await press(ch, /[a-z]/i.test(ch) ? `Key${ch.toUpperCase()}` : ""); };
const mouse = (type, x, y, clickCount = 1) => send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount });
const run = async (command) => {
  await press("f", "KeyF", ALT); await press("r", "KeyR"); await frame();
  await type(command); await press("Enter"); await frame();
};
const saveAs = async (drive, name) => {
  await press("f", "KeyF", ALT); await press("a", "KeyA"); await frame();
  await type(drive); await press("\\", "Backslash");
  for (const [i, part] of name.split("/").entries()) { if (i) await press("\\", "Backslash"); await type(part); }
  await press("Enter"); await frame();
};
const saved = (path) => evaluate(`localStorage[${JSON.stringify(`PlausibleOS:${path}`)}]`);
const drop = async (name, content) => {
  await evaluate(`(() => { const d = new DataTransfer(); d.items.add(new File([${JSON.stringify(content)}], ${JSON.stringify(name)}));
    window.dispatchEvent(new DragEvent("drop", { dataTransfer: d, cancelable: true })); })()`);
  await sleep(300);
};
const warns = () => evaluate(`!window.dispatchEvent(new Event("beforeunload", { cancelable: true }))`);
const check = async (name, test) => { await test(); assert.deepEqual(problems, [], name); console.log(`ok  ${name}`); };

try {
  await send("Runtime.enable");
  await send("Page.enable");
  await view(640, 480);

  await send("Network.enable");
  await send("Network.setBlockedURLs", { urls: ["https://*"] });

  await check("stock desktop equals the reference frame that native tests check, 0 pixels differ", async () => {
    await open("?reference");
    assert.equal(await compare("/stock.png", 1, 0, 0), 0);
    await shot("stock");
  });
  await check("default desktop equals the native snapshot and README image, 0 pixels differ", async () => {
    await open();
    assert.equal(await compare("/native.png", 1, 0, 0), 0);
    assert.equal(await compare("/docs.png", 1, 0, 0), 0);
    await shot("desktop");
  });
  await check("2x and 3x scaling is exact, with black bars", async () => {
    await view(800, 510, 2); // 1600 x 1020 physical
    assert.equal(await compare("/native.png", 2, 160, 30), 0);
    await view(2001, 1441);
    assert.equal(await compare("/native.png", 3, 40, 0), 0);
    await view(640, 480);
  });
  await check("a document saved to A: survives a reload", async () => {
    await run("notepad");
    await type("kept in this tab");
    await shot("notepad");
    await press("f", "KeyF", ALT); await press("a", "KeyA"); await frame();
    await type("A:"); await press("\\", "Backslash"); await type("note.txt"); await press("Enter"); await frame();
    assert.equal(await evaluate(`localStorage["PlausibleOS:/Documents/note.txt"]`), "kept in this tab");
    await open();
    const blank = await hash();
    await run("notepad A:\\note.txt");
    assert.notEqual(await hash(), blank);
    assert.equal(await evaluate(`localStorage["PlausibleOS:/Documents/note.txt"]`), "kept in this tab");
    await shot("reopened");
  });
  await check("the pointer hit test follows the scaled picture", async () => {
    await open();
    await view(1280, 960);
    const before = await hash();
    // Double-click the title bar of Program Manager to maximize it.
    for (const n of [1, 2]) { await mouse("mousePressed", 500, 120, n); await mouse("mouseReleased", 500, 120, n); }
    await frame();
    assert.notEqual(await hash(), before);
    assert.equal(await evaluate(`document.getElementById("screen").style.cursor`), "none");
    await shot("maximized");
    await view(640, 480);
  });
  await check("Save to Z: downloads and Upload asks the browser for a file", async () => {
    await open();
    await evaluate(`window.saved = []; HTMLAnchorElement.prototype.click = function () { saved.push(this.download); };
      window.picked = []; HTMLInputElement.prototype.click = function () { picked.push(this.accept); setTimeout(() => this.oncancel()); };`);
    await run("notepad");
    await type("x");
    await press("f", "KeyF", ALT); await press("a", "KeyA"); await frame();
    await shot("save");
    await press("w", "KeyW", ALT); await frame();
    assert.deepEqual(await evaluate("saved"), ["Untitled.txt"]);
    await press("f", "KeyF", ALT); await press("o", "KeyO"); await frame();
    await press("u", "KeyU", ALT); await frame();
    assert.equal(await evaluate("picked.length"), 1);
    await press("Escape"); await frame();
    await press("f", "KeyF", ALT); await press("a", "KeyA"); await frame();
    await type("C:"); await press("\\", "Backslash"); await type("root.txt"); await press("Enter"); await frame();
    assert.equal(await evaluate(`localStorage["PlausibleOS:/root.txt"]`), "x");
  });
  await check("a dropped file opens in its program", async () => {
    await open();
    const before = await hash();
    await evaluate(`(() => { const d = new DataTransfer(); d.items.add(new File(["dropped text"], "drop.txt"));
      window.dispatchEvent(new DragEvent("drop", { dataTransfer: d, cancelable: true })); })()`);
    await settle(300);
    assert.notEqual(await hash(), before);
    await shot("dropped");
  });
  await check("a full disk keeps the document unsaved, and closing the tab warns", async () => {
    await open();
    const warns = `!window.dispatchEvent(new Event("beforeunload", { cancelable: true }))`;
    assert.equal(await evaluate(warns), false);
    await evaluate(`Storage.prototype.setItem = () => { throw new DOMException("", "QuotaExceededError"); }`);
    await run("notepad");
    await type("x");
    await press("f", "KeyF", ALT); await press("a", "KeyA"); await frame();
    await type("A:"); await press("\\", "Backslash"); await type("full.txt"); await press("Enter"); await frame();
    await shot("full");
    assert.equal(await evaluate(`localStorage["PlausibleOS:/Documents/full.txt"]`), undefined);
    await press("Enter"); await frame();
    assert.equal(await evaluate(warns), true);
  });
  await check("blocked storage is a failed save, not a silent one", async () => {
    const { identifier } = await send("Page.addScriptToEvaluateOnNewDocument", { source:
      `Object.defineProperty(window, "localStorage", { get() { throw new DOMException("", "SecurityError"); } });` });
    await open();
    assert.equal(await compare("/native.png", 1, 0, 0), 0);
    await run("notepad");
    await type("x");
    await saveAs("A:", "blocked.txt");
    await shot("blocked");
    await press("Enter"); await frame();
    assert.equal(await warns(), true);
    await send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
  });
  await check("Save on an uploaded file asks where to keep it", async () => {
    await open();
    await drop("upload.txt", "from disk");
    await type("edited ");
    await press("f", "KeyF", ALT); await press("s", "KeyS"); await frame();
    await shot("upload-save");
    assert.equal(await warns(), true);
    await type("A:"); await press("\\", "Backslash"); await type("upload.txt"); await press("Enter"); await frame();
    assert.equal(await saved("/Documents/upload.txt"), "edited from disk");
    assert.equal(await warns(), false);
  });
  await check("a save from another tab is never overwritten", async () => {
    await open();
    await run("notepad");
    await type("first");
    await saveAs("A:", "shared.txt");
    const host = new URL(endpoint).host;
    const tab = await (await fetch(`http://${host}/json/new?${encodeURIComponent(`${origin}/`)}`, { method: "PUT" })).json();
    const other = new WebSocket(tab.webSocketDebuggerUrl);
    await new Promise((ok) => (other.onopen = ok));
    const there = (expression) => new Promise((ok) => {
      other.onmessage = ({ data }) => ok(JSON.parse(data).result?.result?.value);
      other.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression, returnByValue: true } }));
    });
    for (let i = 0; i < 100 && (await there("document.documentElement?.dataset.ready")) !== "1"; i++) await sleep(100);
    await there(`localStorage["PlausibleOS:/Documents/shared.txt"] = "other tab"`);
    await settle(300);
    await type("mine");
    await press("f", "KeyF", ALT); await press("s", "KeyS"); await frame();
    await shot("two-tabs");
    assert.equal(await saved("/Documents/shared.txt"), "other tab");
    await press("Enter"); await frame();
    assert.equal(await warns(), true);
    other.close();
    await fetch(`http://${host}/json/close/${tab.id}`);
    // The same change before its event arrives: this page never hears of it.
    await open();
    await run("notepad");
    await type("mine");
    await evaluate(`localStorage["PlausibleOS:/Documents/race.txt"] = "theirs"`);
    await saveAs("A:", "race.txt");
    await shot("race");
    assert.equal(await saved("/Documents/race.txt"), "theirs");
    await press("Enter"); await frame();
    assert.equal(await warns(), true);
  });
  await check("an empty folder survives a reload", async () => {
    await open();
    await run("winfile"); await settle(300);
    await press("f", "KeyF", ALT); await press("e", "KeyE"); await frame();
    await type("Empty"); await press("Enter"); await frame();
    await shot("mkdir");
    await press("y", "KeyY", ALT); await settle(300);
    const key = await evaluate(`Object.keys(localStorage).find((k) => k.endsWith("/Empty/"))`);
    assert.ok(key, "a folder marker is stored");
    await open();
    await run("notepad");
    await type("inside");
    const folder = key.slice("PlausibleOS:".length);
    const [drive, rest] = folder.startsWith("/Documents/") ? ["A:", folder.slice(11)] : ["C:", folder.slice(1)];
    await saveAs(drive, `${rest}in.txt`);
    assert.equal(await saved(`${folder}in.txt`), "inside");
  });
  await check("DATE and TIME work in the DOS prompt", async () => {
    await open();
    await run("command");
    for (const command of ["date", "time"]) {
      const before = await hash();
      await type(command); await press("Enter"); await settle(300);
      assert.notEqual(await hash(), before);
    }
    await shot("prompt");
  });
  await check("every program opens and keeps running", async () => {
    for (const name of PROGRAMS) {
      await open();
      const before = await hash();
      await run(name); await settle(250);
      assert.notEqual(await hash(), before, name);
      assert.equal(await evaluate(`document.getElementById("note").textContent`), "", name);
      // Chromium logs the request that Janus makes and this test blocks.
      if (["janus", "webring"].includes(name)) problems.length = 0;
      assert.deepEqual(problems, [], name);
      await shot(`run-${name}`);
    }
  });
  await check("a WAV file plays through the browser", async () => {
    await open();
    await evaluate(`(() => { window.plays = [];
      const play = HTMLMediaElement.prototype.play;
      HTMLMediaElement.prototype.play = function () { const p = play.call(this); p.then(() => plays.push(this.duration), (e) => plays.push(String(e))); return p; };
      const rate = 8000, b = new DataView(new ArrayBuffer(44 + rate));
      const tag = (at, t) => [...t].forEach((c, i) => b.setUint8(at + i, c.charCodeAt(0)));
      tag(0, "RIFF"); b.setUint32(4, 36 + rate, true); tag(8, "WAVEfmt "); b.setUint32(16, 16, true);
      b.setUint16(20, 1, true); b.setUint16(22, 1, true); b.setUint32(24, rate, true); b.setUint32(28, rate, true);
      b.setUint16(32, 1, true); b.setUint16(34, 8, true); tag(36, "data"); b.setUint32(40, rate, true);
      for (let i = 0; i < rate; i++) b.setUint8(44 + i, 128 + 60 * Math.sin(i / 4));
      const d = new DataTransfer(); d.items.add(new File([b.buffer], "tone.wav"));
      window.dispatchEvent(new DragEvent("drop", { dataTransfer: d, cancelable: true })); })()`);
    await settle(400);
    await shot("wav");
    await press(" ", "Space");
    // The desktop's own sounds are shorter than the one second file.
    await until("plays.includes(1)", "playback to start");
    await shot("wav-playing");
    const plays = await evaluate("plays");
    assert.equal(plays.filter((p) => p === 1).length, 1);
    assert.ok(plays.some((p) => p > 0 && p < 1), "the window opening was not heard");
    assert.ok(plays.every((p) => typeof p === "number"), `playback failed: ${plays}`);
  });
  await check("Pi reaches a provider through fetch and never stores the key", async () => {
    await open();
    await run("pi");
    await mouse("mousePressed", 78, 93); await mouse("mouseReleased", 78, 93); await frame();
    // Page events, not browser input: on Linux a real Ctrl+V also pastes the
    // empty headless clipboard.
    const paste = (value) => evaluate(`(() => { const d = new DataTransfer(); d.setData("text/plain", ${JSON.stringify(value)});
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "v", code: "KeyV", ctrlKey: true, cancelable: true }));
      window.dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, cancelable: true })); })()`);
    for (const [letter, value] of [["n", "Test"], ["u", `${origin}/v1`], ["k", "sk-test-only"], ["o", "m"]]) {
      if (letter !== "n") await press(letter, `Key${letter.toUpperCase()}`, ALT);
      else await press("m", "KeyM", ALT);
      await paste(value);
    }
    await shot("pi-provider");
    await press("Enter"); await frame();
    await shot("pi");
    await type("hi"); await press("Enter");
    await eventually(() => provider, "the provider to be asked");
    await settle(300);
    assert.equal(provider?.messages.at(-1).content, "hi");
    await shot("pi-reply");
    assert.equal(provider.key, "Bearer sk-test-only");
    const stored = await evaluate("JSON.stringify(localStorage)");
    assert.ok(stored.includes("Pi.json") || stored.includes("/v1"), "the provider itself is kept");
    assert.ok(!stored.includes("sk-test-only"));
  });
  await check("Pi refuses a provider that redirects the conversation", async () => {
    await open("?reference");
    await evaluate(`localStorage["PlausibleOS:/WINDOWS/Pi.json"] = JSON.stringify({ active: 0,
      providers: [{ name: "Moved", url: "${origin}/moved/v1", model: "m" }], account: null })`);
    await open();
    await run("pi");
    await type("secret"); await press("Enter"); await settle(700);
    await shot("pi-redirect");
    assert.equal(stolen, 0);
    problems.length = 0; // Chromium logs the refused redirect itself.
  });
  await check("Pi writes, tests and installs an app, one permission at a time", async () => {
    const at = (path) => evaluate(`Object.keys(localStorage).filter((k) => k.includes(${JSON.stringify(path)}))`);
    const click = async ([x, y]) => { await mouse("mousePressed", x, y); await mouse("mouseReleased", x, y); await frame(); };
    const WORKSPACE = [556, 93], ALLOW = [489, 387], DENY = [573, 387], PROMPT = [200, 371];
    const call = (name, args) => ({ content: null, tool_calls: [{ id: `call-${name}`, type: "function", function: { name, arguments: JSON.stringify(args) } }] });
    const code = `let count = 0
function draw(w, h) { text("Count: " + count, 10, 10); button("Add", 10, 40, 80, 24) }
function onPress(id) { count++ }`;
    const nested = (n) => `${code}\nlog(${"(".repeat(n)}1${")".repeat(n)})`;
    /** Answer the prompt on screen, then return what the tool told the model. */
    const answer = async (where, reply) => {
      if (reply) replies.push(reply);
      provider = undefined;
      await settle(600); // Pi ignores the second half of a double click.
      await click(where);
      await eventually(() => provider, "Pi to report to the model");
      await settle(300);
      return provider.messages.at(-1).content;
    };
    await open("?reference");
    await evaluate(`localStorage["PlausibleOS:/WINDOWS/Pi.json"] = JSON.stringify({ active: 0,
      providers: [{ name: "Test", url: "${origin}/v1", model: "m" }], account: null })`);
    await open();
    await run("pi");
    await click(WORKSPACE);
    await click(PROMPT);
    provider = undefined;
    replies.push(call("app_write", { name: "counter", code: nested(5000) }));
    await type("go"); await press("Enter");
    await eventually(() => provider, "the first request"); await settle(400);
    await shot("pi-app-script");
    assert.deepEqual(await at("/apps/"), [], "nothing is saved before a yes");
    // A script this deep has to be refused, not run the tab out of stack.
    assert.match(await answer(ALLOW, call("app_write", { name: "counter", code: nested(100) })), /does not build.*(nest|deep)/is);
    const script = (body) => call("app_write", { name: "counter", code: `function f(n) { return f(n + 1) }\nfunction draw(w, h) { ${body} }` });
    assert.match(await answer(ALLOW, script("while (true) {}")), /passed its test run/);
    assert.match(await answer(ALLOW, script("f(1)")), /Line 2: This ran for too long/);
    assert.match(await answer(ALLOW, script("for (let i = 0; i < 5000; i++) w += i; rect(0, 0, 9, 9, 'red')")), /f calls itself too many times/);
    assert.match(await answer(ALLOW, call("app_write", { name: "counter", code, title: "Counter", width: 240, height: 140 })), /passed its test run/);
    assert.match(await answer(ALLOW, call("app_run", { name: "counter" })), /passed its test run/);
    await shot("pi-app-install");
    assert.match(await answer(DENY, call("app_run", { name: "counter" })), /denied/);
    assert.deepEqual([...await at("PiApps.json"), ...await at("pi.counter.pos")], [], "a no installs nothing");
    assert.match(await answer(ALLOW), /Running with no errors/);
    await shot("pi-app");
    assert.equal(await saved("/Documents/apps/counter/app.js"), code);
    assert.equal((await at("PiApps.json")).length, 1);
    assert.equal((await at("pi.counter.pos")).length, 1);
    await open();
    const before = await hash();
    await run("counter"); // the installed app is still here after a reload
    await shot("pi-app-later");
    assert.notEqual(await hash(), before);
    await evaluate(`Object.keys(localStorage).filter((k) => /PiApps|pi\\.counter/.test(k)).forEach((k) => localStorage.removeItem(k))`);
  });
  await check("Janus Navigator shows its saved page when a site refuses", async () => {
    await open();
    await run("janus");
    await settle(1000);
    await shot("janus");
    await run("notepad"); // still responsive after the refusal
    problems.length = 0; // Chromium logs the refused request itself.
  });
  await check("the webring loads pages and pictures, and keeps public pages off this network", async () => {
    await send("Network.setBlockedURLs", { urls: [] });
    await send("Fetch.enable", { patterns: [{ urlPattern: "https://*" }] });
    const asked = [];
    const html = (body) => ["text/html", Buffer.from(body).toString("base64")];
    const gif = ["image/gif", "R0lGODlhAQABAIAAAP8AAP///ywAAAAAAQABAAACAkQBADs="];
    const pages = {
      "https://ring.test/": html(`<title>Member</title><h1>Hi</h1><img src="p.gif" width="40" height="40"><img src="${origin}/inside.gif">
        <form action="sign"><input name="who"><input type="submit" value="Sign"></form>`),
      "https://ring.test/p.gif": gif,
      "https://ring.test/sign?who=me": html("<title>Signed</title><p>Thanks"),
      "https://ring.test/lure": html(`<title>Lure</title><a href="${origin}/inside">open</a>`),
    };
    onFetch = ({ requestId, request }) => {
      asked.push(request.url);
      if (request.url === "https://ring.test/bounce") return send("Fetch.fulfillRequest", { requestId, responseCode: 302,
        responseHeaders: [{ name: "location", value: `${origin}/inside` }, { name: "access-control-allow-origin", value: "*" }] });
      const page = pages[request.url];
      if (!page) return send("Fetch.failRequest", { requestId, errorReason: "ConnectionRefused" });
      send("Fetch.fulfillRequest", { requestId, responseCode: 200, body: page[1],
        responseHeaders: [{ name: "content-type", value: page[0] }, { name: "access-control-allow-origin", value: "*" }] });
    };
    const go = async (url) => { await press("l", "KeyL", CTRL); await type(url); await press("Enter"); await settle(600); };
    await open();
    await run("janus");
    await go("https://ring.test/");
    await shot("ring");
    await eventually(() => asked.includes("https://ring.test/p.gif"), "the picture request");
    await mouse("mousePressed", 80, 136); await mouse("mouseReleased", 80, 136); await type("me"); await press("Enter"); await settle(600);
    await shot("ring-form");
    await eventually(() => asked.includes("https://ring.test/sign?who=me"), "the form request");
    assert.equal(inside, 0, "a picture on this network is not requested");
    await go("https://ring.test/lure");
    const before = await hash();
    await mouse("mousePressed", LINK[0], LINK[1]); await mouse("mouseReleased", LINK[0], LINK[1]); await settle(400);
    await shot("ring-lure");
    assert.notEqual(await hash(), before, "the refusal is shown");
    assert.equal(inside, 0, "a link into this network is not requested");
    await go("https://ring.test/bounce");
    await shot("ring-bounce");
    await send("Fetch.disable");
    await send("Network.setBlockedURLs", { urls: ["https://*"] });
    problems.length = 0; // The refusals above.
  });
  await check("Terminal says why a tab cannot dial and keeps running", async () => {
    await open();
    await run("terminal");
    const before = await hash();
    await press("p", "KeyP", ALT); await press("d", "KeyD"); await settle(400);
    await shot("dial");
    assert.notEqual(await hash(), before);
    await press("s", "KeyS", ALT); await press("n", "KeyN"); await frame();
    await press("Tab", "Tab"); await type("x"); await press("s", "KeyS", ALT); await frame();
    await shot("phone");
    assert.match(await saved("/WINDOWS/TERMINAL.INI") ?? "", /localhost/, "the phone book is still saved");
    await press("Escape"); await frame();
  });
  await check("Check for Updates explains how a page updates", async () => {
    await open();
    const before = await hash();
    await press("h", "KeyH", ALT); await press("u", "KeyU"); await frame();
    await shot("updates");
    assert.notEqual(await hash(), before);
    await press("Enter"); await frame();
    await eventually(async () => await hash() === before, "the message to close");
  });
  await check("a dropped .pos app asks, installs, survives a reload and runs", async () => {
    await open();
    const app = readFileSync(join(root, "tests/apps/pixels.pos")).toString("base64");
    const give = () => evaluate(`(() => { const d = new DataTransfer();
      d.items.add(new File([Uint8Array.from(atob("${app}"), (c) => c.charCodeAt(0))], "pixels.pos"));
      window.dispatchEvent(new DragEvent("drop", { dataTransfer: d, cancelable: true })); })()`);
    const installed = () => evaluate(`Object.keys(localStorage).filter((k) => k.endsWith(".pos"))`);
    await give(); await settle(400);
    await shot("app-question");
    assert.deepEqual(await installed(), []);
    await press("n", "KeyN"); await frame();
    assert.deepEqual(await installed(), []);
    await give(); await settle(400);
    await press("y", "KeyY"); await frame();
    await shot("app-installed");
    await eventually(async () => (await installed()).length === 1, "the app to install");
    await open();
    const before = await hash();
    await run("pixels"); await settle(400);
    await shot("app");
    assert.notEqual(await hash(), before);
    await mouse("mousePressed", 250, 200); await mouse("mouseReleased", 250, 200); await frame();
    const blank = await hash();
    await mouse("mousePressed", 60, 100); await mouse("mouseReleased", 60, 100); await frame();
    await shot("app-drawn");
    assert.notEqual(await hash(), blank, "the app draws");
  });
  await check("Shareware installs offline, and refuses a download that is not the one listed", async () => {
    const installed = () => evaluate(`Object.keys(localStorage).filter((k) => k.endsWith(".pos"))`);
    const clear = () => evaluate(`Object.keys(localStorage).filter((k) => k.endsWith(".pos")).forEach((k) => localStorage.removeItem(k))`);
    await clear();
    await open();
    await run("shareware"); await settle(400);
    await press("Enter"); await settle(600);
    await shot("shareware-offline");
    assert.deepEqual(await installed(), []);
    await press("Enter"); await settle(300);
    await eventually(async () => (await installed()).length === 1, "the bundled app to install with the network blocked");
    problems.length = 0; // Chromium logs the blocked index itself.

    // The same app with a zip comment, so its hash is not a bundled one.
    const real = Buffer.concat([readFileSync(join(root, "catalog/packages/org.pdl.pixels-1.0.0.pos")), Buffer.from("!")]);
    real.writeUInt16LE(1, real.length - 3);
    const changed = Buffer.from(real);
    changed[changed.length - 1]++;
    const live = "https://raw.githubusercontent.com/jcpsimmons/PlausibleOS/master/catalog/";
    const listed = JSON.parse(readFileSync(join(root, "catalog/index.json"))).apps.find((a) => a.id === "org.pdl.pixels");
    listed.size = real.length;
    listed.sha256 = createHash("sha256").update(real).digest("hex");
    const index = Buffer.from(JSON.stringify({ format: 1, apps: [listed], publishers: {} }));
    const cors = { name: "access-control-allow-origin", value: "*" };
    let answer, asked;
    onFetch = ({ requestId, request }) => {
      asked.push(request.url);
      const reply = request.url === `${live}index.json` ? { body: index } : answer;
      send("Fetch.fulfillRequest", { requestId, responseCode: reply.code ?? 200, body: reply.body?.toString("base64") ?? "",
        responseHeaders: [cors, ...(reply.headers ?? [])] });
    };
    await send("Network.setBlockedURLs", { urls: [] });
    await send("Fetch.enable", { patterns: [{ urlPattern: "https://*" }] });
    for (const [name, reply, installs] of [
      ["changed", { body: changed }, 0],
      ["longer", { body: Buffer.concat([real, real]) }, 0],
      ["moved", { code: 302, headers: [{ name: "location", value: "https://elsewhere.test/a.pos" }] }, 0],
      ["listed", { body: real }, 1],
    ]) {
      await clear();
      await open();
      [answer, asked] = [reply, []];
      await run("shareware"); await settle(400);
      await press("Enter");
      await eventually(() => asked.length === 2, `${name}: the download`);
      await settle(800);
      await shot(`shareware-${name}`);
      assert.deepEqual(await installed(), [], `${name}: nothing installs before a yes`);
      await press("Tab", "Tab"); await press("Enter"); await settle(400);
      assert.equal((await installed()).length, installs, name);
      assert.deepEqual(asked, [`${live}index.json`, listed.url], name);
      problems.length = 0; // Chromium logs the refused redirect itself.
    }
    await send("Fetch.disable");
    await send("Network.setBlockedURLs", { urls: ["https://*"] });
    await clear();
  });
  await check("game options are saved in this browser", async () => {
    await open();
    await run("patience"); await settle(300);
    await press("F4", "F4", ALT); await frame();
    assert.ok(await evaluate(`Object.keys(localStorage).some((k) => /PATIENCE/i.test(k))`), "the game profile");
  });
  await check("quitting ends the session cleanly", async () => {
    await open();
    await press("F4", "F4", ALT); await frame();
    await press("Enter"); await frame();
    assert.match(await evaluate(`document.getElementById("note").textContent`), /safe to close/);
  });
} catch (error) {
  await shot("failure").catch(() => {});
  if (problems.length) console.error(problems);
  throw error;
} finally {
  socket.close();
  browser.kill();
  server.close();
  await sleep(300);
  rmSync(temp, { recursive: true, force: true });
}
