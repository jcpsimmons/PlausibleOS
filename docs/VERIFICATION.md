# Verifying the port

The checks answer three different questions. Can the referenced source definitions be located? Do the translated operations behave as expected? Does each tested screen produce exactly the same RGB values as the original?

## Local run

```sh
./scripts/verify.sh
```

This runs formatting, Clippy, Cargo tests, an optional source audit, the comparison report and a release build. It unpacks the resulting archive into a fresh directory, verifies the ad hoc signature and ARM64 architecture, compares the executable with the packaged binary, and runs both native probes. Finally it exports screenshots with the unpacked program and compares seven of them with the tested Rust renders. The package check also exports text and bitmap files as PDFs, rejects name collisions and validates the streams with qpdf when available. The ZIP digest is in `dist/SHA256SUMS`.

* To include the read-only check against a live Mac printer service, run `CHECK_CUPS=1 ./scripts/verify.sh`.
* To require a particular source archive, set `WIN31_ARCHIVE=/path/to/WIN31.7z`. If unset, the script checks the default path when available and reports a skip otherwise.
* For a release-mode test run, use `cargo test --locked --release --all-targets`. To exercise only the full-frame tests, use `cargo test --locked --test vga -- --nocapture`.
* Run `python3 scripts/compare.py` to regenerate the offline HTML. It checks the manifest, launches a fresh test process, verifies the output timestamps and embeds each input and output PNG. It rejects stale or missing outputs and never modifies a reference file.

## Source audit

```sh
python3 scripts/verify-source.py "$HOME/Downloads/Win31-source/WIN31.7z" --show-lines
```

Python 3 and bsdtar read original archive members without modifying the archive. The [mapping table](SOURCE-MAP.tsv) includes an SHA-256 digest for each original member. The verifier checks the original line and symbol and resolves the Rust definition in the current checkout. Mappings include direct procedure translations, parts of larger procedures and explicit Mac adaptations. Counts measure traceability only.

[Font notes](../assets/classic/tooling/FONTS.md) describe the offline strike export. To reproduce the original Help library from an extracted copy of the supplied tree, run the following from the project root.

```sh
mkdir -p target
rustc --edition=2024 src/help/topics/pack.rs -o target/pack-help
target/pack-help /path/to/WIN31/HELP target/topics.bin
cmp target/topics.bin assets/classic/help/topics.bin
```

## Program Manager group files

The [group loader](../src/manager/grp.rs) checks the signature, segment size and zero-sum checksum, then follows the occupied slots in reverse order. On the stock desktop the app reads four group files from the asset pack. The PDL and classic versions list the same programs at the same positions. The profile retains later edits separately. The two items without a native handler display an error when opened and cannot execute at startup. The app you run replaces those two with the [PlausibleOS games](GAMES.md).

To reproduce the classic group data from the reference build, point the import script at the directory containing MAIN.GRP, ACCESSOR.GRP, GAMES.GRP and STARTUP.GRP. It removes machine-specific entries, clears their unused storage and repositions the remaining entries at the reference VGA pitch. It leaves the input group files alone.

```sh
python3 scripts/import-groups.py /path/to/boot/WINDOWS target/groups
diff -r assets/classic/groups target/groups
```

## The PDL pack

The VGA comparisons select the classic folder. The app ships the PDL pack, which has its own frames in [tests/pdl](../tests/pdl). [The asset manifest](../assets/manifest.tsv) carries a digest of each original file. The tests require that the manifest and the embedded list agree, that no embedded file has an original digest, and that no sample from the originals appears in the built executable. Another test runs that executable with `--assets assets/classic` and compares its desktop with the VGA capture.

## Reference images

[The capture manifest](../tests/vga/captures.tsv) gives every original filename, SHA-256 digest, launch command and DOSBox-X autotype sequence. A dash means no autotype. Commas in that column represent waits. The tests run the corresponding operations directly against the Rust desktop. For example, an Accessories launch may invoke the application's registered Kind after activating the group. The separate [workflow tests](../tests/workflows.rs) drive keyboard, mouse, clipboard, file and unsaved-document paths.

The reference images came from a private local build of Windows 3.1 on 28 December 2026, Phoenix time. DOSBox-X runs the original Windows build for reference capture and [performance comparisons](../benchmarks/README.md). The virtual machine used a 486 configuration with 32 MB, DOS 5.0, svga_s3 and the Windows VGA driver. The lossless captures were decoded from ZMBV to RGB PNG at 640 × 480. No Windows binaries, DOSBox instance or original filesystem are needed to run the tests or the Mac application.

* The stock desktop uses the four original group files with later machine-specific Pi entries removed, six-column item spacing and Program Manager at (68,48) through (580,384), exclusive. The original desktop capture with its pointer is the source build's `shots/desk/last.png`. Most other frames use the original NOMOUSE driver. The original_capture column records the source filenames, including the mouse-enabled Control Panel, Calendar, Character Map and Clock sessions. Some dialogs force a pointer on screen. Those tests composite the actual cursor planes before comparison.
* The Calendar and Clock tests pin only the wall clock to the timestamp in each original image. Host time stays unchanged. A direct `WIN program` launch starts with Program Manager minimized and uses the second default window position. A launch from the explicitly placed Program Manager uses the first. Time-dependent tests specify an input tick for the recorded caret phase.
* The reference Control Panel used the build's CONTROL.RES linked into a temporary MAIN.CPL. The Pastel capture also loaded the schemes from the original installer CONTROL.SRC. Object Packager used the setup registry entries. Sound screens used the guest Sound Blaster driver with host audio disabled. The WAV tests generate the silent data locally. Calculator used the source build's WIN87EM.DLL.
* Frames named `printtty_*` used the source-built TTY.DRV with `Generic / Text Only,TTY,FILE:` as the guest printer. Only the menus were opened. The Rust session in this test attaches the Mac PDF printer. The test also covers the original no-printer menus separately. Help enables Print Topic in both configurations and its two original captures are identical.
* The Help references used the corresponding compiled projects. The Rust app uses the imported project text, bitmaps and resolved links. A glossary definition can open where the reference installation displayed a missing-topic error. That error screen is outside the exact set.

The main regression suite compares every pixel in each listed frame. No tolerance, scaling, edge trim or exclusion mask is used. Test-only PNGs stay outside the app. Component tests additionally check client regions, raster operations, document parsing and file round trips. The report covers selected reference states. Every comparison requires zero differing pixels. These include the four tiled groups, the two Games shortcuts and their individual Properties dialogs. The original five-column Accessories screenshot is compared after Arrange Icons. The default layout uses six columns. It does not count every screen explored during development, or imply that every control, timing, wallpaper, file listing or Help topic is identical.

## Printer checks

The tests decode the compressed pages and check image samples, edges, page counts and cross-reference offsets. They cover Notepad tab alignment, page fields and margins, Paintbrush tiling, Write page breaks and running heads, and Help topic layout across the bundled library. A separate workflow opens the File menu through USER, checks the Print Setup request, and compares File → Print with Command+P. The read-only Print Manager check only queries CUPS queues.

The hidden Mac probe prepares the edited Notepad document twice with PDFKit and confirms that each operation has a print panel, a Letter page and no leftover current operation. The bridge tests exercise cancellation and completion callbacks and check isolated copies of NSPrintInfo. They never present a live sheet or submit a physical print job. The tested page rasters are outputs from the translated applications. The VGA comparisons cover screen output only.

## Browser build

```sh
scripts/build-web.sh && node scripts/test-web.mjs
```

The test loads the web build in a headless Chromium and compares the canvas with the original VGA capture and with a native snapshot. Both comparisons allow zero differing pixels. [Running outside the Mac app](HOSTS.md#test-the-browser-build) lists the rest.

## Native probes

```sh
app=dist/PlausibleOS.app/Contents/MacOS/PlausibleOS
"$app" --metal-test
"$app" --host-test
"$app" --snapshot dark-desktop dist/PlausibleOS.png
"$app" --snapshot dark-wallpaper dist/Wallpaper.png
"$app" --snapshot dark-max dist/DarkManager.png
"$app" --snapshot dark-about dist/DarkAbout.png
"$app" --snapshot dark-browser dist/Navigator.png
"$app" --snapshot dark-pi dist/Pi.png
"$app" --snapshot dark-providers dist/Providers.png
"$app" --snapshot desktop dist/Desktop.png
"$app" --snapshot about dist/About.png
"$app" --snapshot janus dist/Janus.png
```

The Metal probe reads back real GPU output, including pointer composition, alpha, nearest sampling and letterbox pixels. The host probe presents to a hidden AppKit window, switches desktop modes through the menu delegate, routes input, cancels file requests, checks unsaved work and round-trips text and bitmaps on a private pasteboard. It avoids opening a real sheet, changing the user's clipboard or activating the app. The audio tests cover sample editing, WAV data and transport logic. They do not record a microphone, play through speakers or submit a print job.
