# PlausibleOS

<p align="center">
  <img src="docs/screenshots/RetailBox.png" alt="Mock PlausibleOS 3.1 retail box with a Best Buy sticker for $89.99" width="360"><br>
  <em>Security thru obscurity.</em><br>
  <a href="https://pos.pdl.wtf/">pos.pdl.wtf</a>
</p>

PlausibleOS runs the Windows 3.1 desktop and a set of its applications inside one native Apple Silicon Mac app. Program Manager, Notepad, Paintbrush and Calculator share a Rust window manager, rasterizer and document layer. macOS supplies the application window, Metal, input devices, files and the pasteboard.

The port translates selected C and assembly routines from the supplied source tree. The [source map](docs/SOURCE-MAP.tsv) identifies functions in both trees and describes what each translation covers. There is no DOS installation, x86 interpreter or Windows executable in the running application.

| Program Manager | Janus wallpaper |
|:---:|:---:|
| ![PlausibleOS Dark](docs/screenshots/PlausibleOS.png) | ![Janus with Program Manager minimized](docs/screenshots/Wallpaper.png) |
| [Maximized Program Manager](docs/screenshots/DarkManager.png) | [About PlausibleOS](docs/screenshots/DarkAbout.png) |

## Windows 3.1 has a coding agent now.

Open Pi in Program Manager, point it at a local model or a cloud provider, and give it a folder to work in. Pi asks before it reads, writes or edits a file.

Pi can also build small desktop apps. Ask for a dice roller, approve the script and the install, and it opens beside the chat. [Have Pi build an app](docs/PI-APPS.md) shows how.

| Pi | Provider settings |
|:---:|:---:|
| ![Pi chat](docs/screenshots/Pi.png) | ![Add a provider and choose a model](docs/screenshots/Providers.png) |

Open **Main → Pi → Providers** or run `PI` from Program Manager. Pick a preset or enter an OpenAI-compatible base URL. Add a key if the server needs one, then choose **Get List** or type the model ID and click **Save & Use**. For a local server, try Ollama at `http://localhost:11434/v1`. Remote servers require HTTPS.

Pi saves provider names, URLs and model IDs in `Pi.json` under the app settings folder. API keys go in macOS Keychain. **Enter** sends a prompt and **Esc** stops a request. Save the transcript before changing providers or workspaces. Either change starts a new chat.

Pi starts in chat mode. **Workspace** lets you choose a folder. Pi sends approved file results to your provider. The Mac port leaves out DOS commands, DLL reloads and the original bundled models.

## Janus Navigator

On first launch, Janus Navigator opens [win.pdl.wtf](https://win.pdl.wtf/) inside PlausibleOS. The original pages and GIFs also work offline. Reopen it from **Main → Janus Navigator** or run `JANUS`. For sites that need JavaScript, use the Mac browser command in the File menu.

![Janus Navigator showing the bundled homepage](docs/screenshots/Navigator.png)

Navigator is also the way into the PlausibleOS webring, a ring of hand-made pages with no JavaScript. Open **Main → PDL Webring** or use the **Ring** menu. **Hotlist** saves the addresses you want back. [How to make a page and join](docs/WEBRING.md).

## PDL Net

Terminal can call a bulletin board now. PDL Net is one you run yourself, with message boards, private mail, a wall and net send.

| Log in | Net send |
|:---:|:---:|
| ![PDL Net login screen in Terminal](docs/screenshots/PdlNetLogin.png) | ![A net send message box over Terminal](docs/screenshots/PdlNetSend.png) |

Start it with `cargo run --release -p pdlnet -- serve`, then open **Accessories → Terminal** and choose **Phone → Dial**. There is no public node yet. [The PDL Net guide](docs/PDLNET.md) covers other boards, running your own and what a remote board can and cannot do to your desktop.

## Three new games

The Games group now holds Janus Patience, a Klondike card game, Declassify, a mine-clearing puzzle on a censored page, and Plausible Ski, a downhill run through a data center's cold aisle with the Thermal Yeti on your tail. All three are PlausibleOS originals. [How to add a game](docs/GAMES.md).

| Janus Patience | Declassify | Plausible Ski |
|:---:|:---:|:---:|
| ![Janus Patience in the middle of a deal](docs/screenshots/games/patience-midgame.png) | ![Declassify with one cell sealed](docs/screenshots/games/declassify-marked.png) | ![The Thermal Yeti chasing Dario down the cold aisle](docs/screenshots/games/skifree-descent.png) |

## Try it

PlausibleOS needs an Apple Silicon Mac with macOS 12 or newer. Once the first release is published, download **PlausibleOS-arm64.dmg** from [the latest release](https://github.com/jcpsimmons/PlausibleOS/releases/latest), open it and drag the app to Applications. Homebrew users can run this instead, after the cask is in the tap.

```sh
brew install --cask jcpsimmons/tap/plausibleos
```

To update, choose **Help → Check for Updates** in Program Manager or **PlausibleOS → Check for Updates** in the Mac menu bar. The app only asks GitHub when you do. It installs a newer release after checking its signature.

### Build from source

You need the Apple command line tools and a recent Rust toolchain. Development and hardware verification used an M4 Max.

```sh
./scripts/build-app.sh
```

Double-click **dist/PlausibleOS.app** in Finder. The script also creates **dist/PlausibleOS-arm64.zip**. Both contain a locally signed build. The build embeds the PDL icons, fonts, cursors, Help and Janus artwork, and no Windows 3.1 art. The original source archive is optional for the audit. [Release notes for maintainers](docs/RELEASE.md) cover the signed DMG.

### Use it

* Double-click **Main** or **Accessories**. Choose **File → Run** and enter `NOTEPAD`, `PBRUSH`, `CALC`, `WRITE`, `WINFILE` or `WINHELP`. To open a document with a specific editor, try `NOTEPAD "~/Documents/My notes.txt"`. Run also supports the file dialog's A: (Documents), C: (Mac filesystem) and Z: (Downloads) aliases.
* Press **F1** for the current program's Help. In the viewer, **Tab** selects a link and **Return** follows it.
* Drag a document from Finder. The Windows file dialog also has a **Mac** button for the native picker. Saves write real files. Use **Save As** to keep the original.
* **PlausibleOS Dark** is the default for new profiles. Minimize Program Manager with Command+M to see the full Janus wallpaper. To restore the original colors, select **Control Panel → Settings → Color → Windows Default** and press **OK**.
* **Control Panel → Settings → Desktop** lets you override the background. For the monochrome Janus bitmap, focus **File** with left Option+F, type **J** and press **Return**. Set both wallpaper and pattern to **(None)** to use the theme background again.

| Keys | Action |
|---|---|
| Left Option + underlined letter, F10 | Enter a Windows menu. Right Option stays available for composition. |
| Control+Escape | Open Task List. Double-clicking empty desktop space also works. |
| Left Option+Tab, Command+backtick | Cycle windows. Hold Shift to reverse. |
| Command+M, Command+W, Command+Q | Minimize a window, close it, or quit the app. |
| Command+1, Command+2 | Switch between the 640 × 480 VGA desktop and a larger, resizable one, the default. |
| Command+plus, minus, zero | Zoom in, zoom out, or return to automatic zoom. The app remembers your choice. |
| Control+Command+F | Toggle full screen. |

Program Manager, Clock and Control Panel keep app-local settings under `~/Library/Application Support/PlausibleOS/`. A fresh profile starts at the larger resizable desktop (Command+1 switches back to the original VGA layout). Changing these controls leaves the Mac's wallpaper and system preferences alone.

## Run it in a browser

The same desktop also builds for a browser tab. It takes about 1.9 MB with brotli and needs no server code.

```sh
rustup target add wasm32-unknown-unknown
scripts/build-web.sh
python3 -m http.server 8031 --directory dist/web
```

Open `http://localhost:8031`. Files on A: and C: stay in that browser, and saving to Z: downloads them. API keys last until you close the tab. [Running outside the Mac app](docs/HOSTS.md) covers storage, CORS and the Linux and Windows builds, and lists what each one can do.

## Write an app

Apps from other people run in a sandbox. A `.pos` package holds a manifest and one WebAssembly module, which draws in a real window through the same GDI code as Notepad. It has no network access and sees only the files you open in it. Drop a package on the desktop and it asks before installing, with a list of what the app can use and which files it opens.

![Pixels, a sample app, running beside the Applications group](docs/screenshots/Apps.png)

[Write your first app](docs/APPS.md#write-your-first-app) takes under 30 lines of Rust. [The app reference](docs/APPS.md) lists the package format, every function and the limits.

Open **Main → Shareware** to browse and install apps other people made. [The catalog guide](docs/CATALOG.md) shows how to add yours by pull request.

## Print or save a PDF

In Notepad, Write, Paintbrush and Help, use **Command+P** or **File → Print** to open the Mac print panel. Choose **PDF → Save as PDF** to keep a copy. **File → Print Setup** opens Mac paper settings for this session. The document's own Page Setup controls margins. Paintbrush keeps **Control+P** for View Picture.

To export directly without a window, supply an existing text, WRI or Paintbrush document and a new output path.

```sh
dist/PlausibleOS.app/Contents/MacOS/PlausibleOS --pdf notes.txt notes.pdf
```

Pages use the app's 96 dpi bitmap fonts and graphics on US Letter paper. The PDF contains raster pages without a searchable text layer. The Mac panel can fit them to a different paper size. Paintbrush tiles the whole picture at 100%. Jobs are limited to 256 pages and 64 MiB. The command refuses to replace an existing file and never submits a print job.

## Bring your own Windows 3.1

PlausibleOS has its own face now. The icons, pointers, wallpaper, window buttons and Help were made for it at Plausible Deniability Labs. The fonts come from open bitmap and TrueType releases, and their licenses are in [assets/pdl/LICENSES](assets/pdl/LICENSES).

![Every PDL icon, large and at actual size](docs/identity/icons.png)

If you want the 1992 look back, point the app at a folder of the original files.

```sh
dist/PlausibleOS.app/Contents/MacOS/PlausibleOS --assets assets/classic
```

For the Finder, put the same folder at `~/Library/Application Support/PlausibleOS/Assets` and restart. The folder can hold one icon or all of it. Anything missing comes from the PDL pack, and a damaged file gets you a message with its name in it. [The manifest](assets/manifest.tsv) lists each file name, what loads it and where the replacement came from.

## What's implemented

| Area | Native behavior and boundaries |
|---|---|
| Desktop | Overlapping windows, MDI program groups, shortcuts, saved positions, StartUp, system menus, minimize, maximize, drag, resize, task switching and prompts for unsaved work. |
| Notepad and Write | Text editing, search, page setup and file interchange. [Write](src/write/README.md) has a ruler, character and paragraph formatting, headers, footers and monochrome pictures. OLE activation is unavailable. |
| Paintbrush | Drawing tools, selection, text, zoom, palettes, BMP, PNG, indexed PCX and monochrome MSP. JPEG import only. |
| Calculator and organizers | Standard and scientific calculation, Calendar, Cardfile, analog and digital Clock, Character Map. Legacy formats keep their Windows text and color limits. |
| Main | File Manager browses macOS directories and supports confirmed single-file operations. Clipboard Viewer exchanges text and bitmaps. Print Manager reads CUPS queues. Setup shows device information. PIF Editor reads and writes settings. |
| Media | Media Player and Sound Recorder use PCM WAV and native audio services. Sound Recorder requests microphone access when recording. |
| Other accessories | Terminal [calls bulletin boards](docs/PDLNET.md) over telnet and TLS, with ANSI color and code page 437. Recorder operates in its own scratch area. Object Packager handles data without activating it. The DOS prompt implements a read-only command subset. |
| Help | Search, topic links, glossary, history and bookmarks use Help written for this app, or the original projects in a classic folder. No Help macros run. |

This is a partial desktop and application port. Solitaire and Minesweeper are not ported. [Janus Patience, Declassify and Plausible Ski](docs/GAMES.md) take their places in the Games group. Original third-party EXEs, Win16 drivers, DOS programs and virtual devices require a separate compatible runtime. Program Manager launches the built-in Rust programs and installed [`.pos` apps](docs/APPS.md). Some app commands remain unavailable. The pixel comparison applies to the recorded states at their original size, palette and timing. Those tests use the classic folder. The PDL pack, Janus branding, Mac panels, live files, fonts without a matching strike and untested states can differ.

## Verify

[Apple Silicon benchmarks](benchmarks/README.md) compare GDI scrolling, Notepad and Paintbrush with the Windows 3.1 source build running in DOSBox-X on the same Mac.

```sh
./scripts/verify.sh
```

Open **dist/Compare.html** to compare original and Rust frames offline. The report embeds both images for each tested state. Choose **Tiled program groups** to inspect all four groups together. **1**, **2** and **3** select the original, Rust and difference mask. Use the arrow keys to move between captures and **/** to filter.

[Verification notes](docs/VERIFICATION.md) cover the original build, capture provenance, source audit and hardware checks. [Port architecture](docs/PORT.md) follows a request from AppKit through the translated subsystems to Metal.

## Get involved

You can fix something here in an evening. The [bounty board](docs/BOUNTIES.md) lists what each program is still missing, how big the job is and which file to open first. Start with the [good first ports](docs/BOUNTIES.md#good-first-ports). None of them need a copy of Windows.

[CONTRIBUTING.md](CONTRIBUTING.md) covers the build, the tests and what a pull request needs. If something looks wrong or an old file won't open, [send a bug report](https://github.com/jcpsimmons/PlausibleOS/issues/new/choose) with a screenshot.
