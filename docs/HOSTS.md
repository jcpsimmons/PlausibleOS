# Running outside the Mac app

PlausibleOS started as a Mac app. The desktop inside it draws into a Rust pixel buffer and asks its host for files, windows and sound. The Mac host uses AppKit and Metal. A browser tab, Linux and Windows have hosts of their own around the same desktop.

## Browser

```sh
rustup target add wasm32-unknown-unknown
scripts/build-web.sh
python3 -m http.server 8031 --directory dist/web
```

Open `http://localhost:8031`. The folder has four files: `index.html`, `pos.css`, `pos.js` and `plausibleos.wasm`. The build needs only cargo. The script runs `wasm-opt` if you have it and prints the raw, gzip and brotli sizes.

Add `?size=fill` for a desktop that fills the tab. `?reference` starts the stock VGA desktop with no saved profile, which is what the pixel test loads.

### Where files go

| Location | What happens in a tab |
|---|---|
| A: and C: | Saved in the browser's localStorage for this site. Most browsers allow about 5 MB. If storage is full or blocked, Save shows an error and the document stays unsaved. |
| Z: | Starts a browser download. |
| Upload button, or a dropped file | Copied into the tab until it closes. Save opens Save As, so you pick a place that lasts. |

Clearing site data deletes everything on A: and C:. Private windows usually delete it when they close. The tab warns you before it closes on an unsaved document.

You can open two tabs. Each one picks up files that the other saves. If a file changes in one tab while you edit it in the other, Save refuses to replace it and asks for a new name.

### API keys

Pi keeps provider names, addresses and model IDs with the other settings. It keeps API keys in memory and forgets them when the tab closes. A browser has no Keychain, and any script on the same site can read localStorage, so Pi tells you to enter the key again next time. Linux and Windows do the same for now.

### Sites and model servers

A web page can read another site only if that site sends a CORS header that allows it. Two programs run into this.

* Janus Navigator loads `win.pdl.wtf` because that server allows every origin. Most other sites refuse. Janus then shows its saved copy if it has one, or an error. **File > Open in New Tab** still works.
* Pi needs a provider that accepts requests from web pages. It refuses redirects, because a redirect could send your conversation to a different server. For a local Ollama server, add the page's address to `OLLAMA_ORIGINS`. Remote servers need HTTPS, as they do on the Mac.

The page has a content security policy. Scripts and styles load only from its own folder. Requests can go to HTTPS servers and to this machine.

### Other differences

* Print downloads a PDF. The browser's own print dialog can take it from there.
* Sounds play. Recording needs the Mac app.
* Command+W, Command+T, Command+R and Command+N stay with the browser. The Ctrl versions do too. Alt opens the Windows menus.
* Copied pictures stay inside the tab. Text uses the system clipboard, and a menu Paste may ask for permission.

## Linux and Windows

```sh
cargo run --release
```

The window uses winit and softbuffer. On Linux, winit loads the X11 or Wayland libraries at run time, and the file dialog uses the desktop portal. **Super+1** and **Super+2** switch desktop sizes. **F11** toggles full screen. Print saves a PDF in Downloads.

On Windows, Pi's file tools also refuse junctions, hard links, hidden files and short names such as `GIT~1`. That code compiles and has not run on Windows.

These builds have no sound, saved API keys or print queue viewer. The Linux test suite passes, and the Linux window opens and takes keyboard input under Xvfb on ARM64. Wayland, the clipboard and the file dialog still need a person at a real Linux desktop. Nobody has run the Windows build yet. It passes `cargo check` and Clippy for the MSVC target.

## How the boundary works

* [platform](../src/platform.rs) supplies files, clocks, workers, random numbers and the few labels that name the host. On macOS its file module is `std::fs`. In a browser it is an [in-memory disk](../src/platform/memory.rs) that reports each change to the page.
* [host](../src/host.rs) is the AppKit and Metal app. [host/portable.rs](../src/host/portable.rs) is the Linux and Windows app. [web.rs](../src/web.rs) and [pos.js](../web/pos.js) are the browser app.
* [layout.rs](../src/host/layout.rs) does integer scaling, black bars and hit testing for every host.
* [present.rs](../src/present.rs) scales pixels in software for Linux and Windows. Its tests use the same expectations as the Metal probe.
* [extended.rs](../src/gdi/extended.rs) has the glyphs that macOS draws with CoreText, such as the bullet in Program Manager's title bar. Characters outside Windows ANSI and the DOS code page show the font's default glyph.

The browser draws with a 2D canvas. At 640 x 480 the desktop is one 1.2 MB image. `putImageData` copies it and one unsmoothed `drawImage` scales it. wgpu would add a graphics stack and shader compiler to the download for the same pixels. Rust and JavaScript exchange numbers and byte ranges directly, so the build has no wasm-bindgen version to match.

## Test the browser build

```sh
scripts/build-web.sh && node scripts/test-web.mjs
```

This needs Node 22 or newer and a Chromium. It opens no window, installs no packages and blocks outside sites. It compares every canvas pixel with the original VGA capture and with a native snapshot, then repeats the comparison at 2x and 3x with black bars. It opens every program, then saves files with storage full, blocked and shared between two tabs. Pi talks to a local test server that also tries to redirect it. Set `CHROME` to choose a browser and `SAVE_WEB=dir` to keep the screenshots.
