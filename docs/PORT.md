# How the port works

```text
Program Manager  ·  Paintbrush  ·  Notepad  ·  Calculator  ·  other apps
           ↕ typed commands, input, document actions and painting
USER   windows, menus, controls, mouse capture, dialogs, task list
GDI    VGA palette, raster operations, lines, regions, glyphs and icons
KERNEL typed handles, file transfers, temporary files and replacement
           ↕ a Rust event loop and a packed pixel surface
macOS  AppKit, Metal, pasteboard, filesystem, audio and printer queues
```

The implementation starts at the source procedures in [SOURCE-MAP.tsv](SOURCE-MAP.tsv). Each entry records the original path, raw file digest, definition line and function, the Rust equivalent, and the particular operation translated. The map also calls out native substitutions. There is no claim that every branch of a named procedure or every Windows service has been translated.

## Walk through one launch

1. AppKit and winit deliver the key, committed text or mouse input through [host](../src/host.rs). The same typed messages are usable without a visible window in integration tests.
2. [USER](../src/desktop/messages.rs) resolves the frontmost eligible window, active menu, capture or modal owner. Keyboard mnemonics consume the matching text event. Input inside a window becomes client-local. Click counts use the configurable double-click interval.
3. [Program Manager](../src/manager.rs) resolves the program item to a registered Rust application. Its groups have their own MDI stacking order. The StartUp path uses the same registry. A name such as CALC.EXE identifies an application in the table and is never passed to a shell.
4. [Window creation](../src/desktop/window.rs) applies the program's own dimensions and the original default-placement rules. [KERNEL](../src/kernel/handles.rs) supplies a generation-checked handle. Normal placement, maximization, minimization, topmost state and keyboard focus are distinct.
5. [GDI](../src/gdi.rs) clips the frame and client to integer rectangles. Right and bottom rectangle coordinates are exclusive. Font records carry Windows advances and glyph masks. The [pointer](../src/pointer.rs) keeps the original AND and XOR planes, including the I-beam's inversion of pixels under it.
6. [Metal](../src/host/gpu.rs) uploads the surface and optional cursor patch. The [shader](../src/host/present.metal) presents opaque BGRA pixels with nearest sampling. Integer scaling and letterboxing use the same [transform](../src/host/layout.rs) as hit testing. The GPU reads from three reusable slots with completion checks.

## Adding or extending an app

Most new apps should be [packages](APPS.md), which need no change to this repository. [The app host](../src/apps.rs) runs their WebAssembly behind the same App trait. To add a built-in program, implement [App](../src/api.rs) and add a Kind, icon, Program Manager entry and window factory. Games share one registry, described in [Games](GAMES.md). The app handles client events cooperatively. GDI receives absolute desktop coordinates with a clip already installed. A popup outside the client belongs in the overlay pass. Paint code must not initiate file operations or change the document.

Return an Action to request desktop services. Open, Save, Save As, New, Close and Quit pass through a [document continuation](../src/desktop/documents.rs). A cancellation or error stops that continuation. The in-app file chooser can hand its request to an asynchronous Mac panel. Stale responses are checked against live window handles. Saves check for a changed file and use a temporary file and replacement in the destination directory. These checks reduce accidental overwrites. They do not provide a distributed file lock.

Use the original source for behavior, resources for graphics, a behavioral test for the state transition and a reference capture for the final pixels. Keep adaptations explicit. For example, the [WinHelp scanner](../src/help/topics/rtf.rs) reads the supplied project files offline. At runtime [Help](../src/help.rs) follows resolved internal links and opens glossary entries from the included library. It has no macro interpreter.

## Asset packs

[assets.rs](../src/assets.rs) embeds one pack, [assets/pdl](../assets/pdl). A second pack is a folder with the same file names, chosen at launch by `--assets`, then `PLAUSIBLEOS_ASSETS`, then an `Assets` folder beside the settings. Files the folder leaves out come from the embedded pack. [check.rs](../src/assets/check.rs) reads every file before any is used, because the drawing code indexes these resources directly. Icons, bitmaps and glyph cells must keep their dimensions.

Callers hold an `Asset<T>`, which decodes once per pack. The pack is a thread setting, so parallel tests can use different ones. [tests/vga.rs](../tests/vga.rs) and the library tests select [assets/classic](../assets/classic), or the folder in `PLAUSIBLEOS_CLASSIC`. [tests/pdl.rs](../tests/pdl.rs) holds the shipped look. [tests/pack.rs](../tests/pack.rs) searches the executable for the originals.

Python scripts in [assets/pdl/source](../assets/pdl/source) draw the pack. After an edit, run the one you need, then `manifest.py` if you added or removed a file.

```sh
python3 assets/pdl/source/build.py     # icons, buttons, cursors, wallpaper
python3 assets/pdl/source/guide.py     # Help, from guide.txt
python3 assets/pdl/source/manifest.py
UPDATE_PDL=1 cargo test --test pdl     # new reference frames
```

`fonts.py` and `oem.py`, which packs the face Terminal uses during a call, need the upstream font releases in [SOURCES.txt](../assets/pdl/LICENSES/SOURCES.txt). Their output is checked in.

## Printing

The Mac session explicitly attaches a printer to USER. The driver-free VGA installation keeps its original menu behavior. When a printer is present USER handles Print and Print Setup independently. Command+P follows the Print path without changing the original Control shortcuts or bypassing a modal dialog.

The [print device](../src/printing.rs) adapts the PRNTCTL.C document and page boundaries to an in-memory PDF. Each app lays out the document independently from the screen. Notepad expands tabs and substitutes page fields. Write recomputes paragraph breaks and running heads. Paintbrush tiles the full bitmap. Help reflows the active topic and finds a break between display frames. Every successful page becomes a compressed RGB image. An error discards the entire job. The CLI uses the same application loaders, renderers and exclusive KERNEL file installation.

[PDFKit and AppKit](../src/host/print.rs) use the prepared PDF to present a print sheet. Page Setup gets a private copy of session settings. Cancel discards it. Success keeps the accepted copy until exit. Neither changes the Mac defaults. File-open and quit requests wait for the print sheet to close. Print Manager queries CUPS independently.

## Platform boundaries

The browser, Linux and Windows hosts replace the macOS row in the diagram above. [Running outside the Mac app](HOSTS.md) describes them.

* No guest CPU, protected-mode kernel, segmented address space, legacy executable loader or emulated hardware runs as part of the app.
* The original command prompt name opens a limited Rust command processor. The Terminal port replaces the serial driver with a [telnet and TLS connection](PDLNET.md) that runs off the desktop thread. Remote text can paint its window and raise a rate limited message box. It cannot reach files, the clipboard or programs. Recorder confines capture and playback to its own scratch area.
* Desktop settings are local to PlausibleOS. Bundled wallpaper choices persist. Imported pictures remain session-local. The regular Mac desktop stays unchanged.
* The Janus mark is the Plausible Deniability Labs mosaic in [assets/brand](../assets/brand/Janus.png). The macOS icon builder, VGA About dialog and default dark wallpaper all read this asset. The PDL asset pack is embedded, so a copied app bundle is self-contained.
