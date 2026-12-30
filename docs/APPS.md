# Apps

PlausibleOS runs third-party apps from `.pos` packages. A package holds a manifest and one WebAssembly module. The desktop draws the frame, menus, dialogs and message boxes. The app draws its client area through the same GDI code as Notepad and Paintbrush.

An app starts with no access to files, the clipboard, the network or the clock. The manifest can request files, the clipboard and the clock. Nothing grants network access.

![Pixels, a sample app, beside its icon in the Applications group](screenshots/Apps.png)

- [Write your first app](#write-your-first-app)
- [Package](#package)
- [Manifest](#manifest)
- [Capabilities](#capabilities)
- [Module exports](#module-exports)
- [Events](#events)
- [Host functions](#host-functions)
- [Limits](#limits)
- [Rust functions](#rust-functions)
- [Reload](#reload)
- [Other languages](#other-languages)

## Write your first app

You need Rust and its WebAssembly target. All commands run from a clone of this repository.

```sh
rustup target add wasm32-unknown-unknown
mkdir -p myapp/src
```

`myapp/Cargo.toml` builds a WebAssembly module. The empty `[workspace]` keeps Cargo from looking for a parent project.

```toml
[package]
name = "myapp"
version = "1.0.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
plausible-app = { path = "../sdk/plausible-app" }

[profile.release]
opt-level = "s"
lto = true
panic = "abort"
strip = true

[workspace]
```

`myapp/src/lib.rs` is the app. It counts clicks.

```rust
use plausible_app::*;

#[derive(Default)]
struct Clicks {
    count: u32,
}

impl App for Clicks {
    fn draw(&self, g: &Painter, w: i32, h: i32) {
        g.fill(0, 0, w, h, GRAY);
        let text = format!("{} clicks", self.count);
        g.center(0, 0, w, h, &text, Font::System, BLACK);
    }

    fn event(&mut self, event: Event) {
        if let Event::Down(..) = event {
            self.count += 1;
            redraw();
        }
    }
}

app!(Clicks);
```

`myapp/manifest.json` names it and sizes its window.

```json
{
  "abi": 1,
  "id": "com.example.clicks",
  "name": "Clicks",
  "version": "1.0.0",
  "window": { "width": 200, "height": 80 }
}
```

Build the module, put it beside the manifest and pack the folder.

```sh
cargo build --release --target wasm32-unknown-unknown --manifest-path myapp/Cargo.toml
cp myapp/target/wasm32-unknown-unknown/release/myapp.wasm myapp/app.wasm
cargo run -- --app pack myapp clicks.pos
```

`snapshot` runs the app on an offscreen desktop and writes a PNG. It needs no window and installs nothing.

```sh
cargo run -- --app snapshot clicks.pos clicks.png
```

To install, drop `clicks.pos` on the desktop or open it in File Manager. The desktop shows the app's name, version, id, author, capabilities and file types, and installs it only if you answer Yes. If the id is already installed, it asks about replacing that app and names anything new. The app appears in the Applications group of Program Manager. File, Run accepts its id, `com.example.clicks`. Deleting its last icon uninstalls it.

Two complete samples are in [sdk/apps](../sdk/apps). [Hello](../sdk/apps/hello/src/lib.rs) has a menu, a button and a message box. [Pixels](../sdk/apps/pixels/src/lib.rs) adds documents, the clipboard, dragging and live reload. `scripts/build-apps.sh` rebuilds both and the packages the tests use.

## Package

A `.pos` file is a ZIP archive with these entries at its root. Any other entry makes the package invalid.

| Entry | Required | Contents |
| --- | --- | --- |
| `manifest.json` | yes | The manifest below, at most 16 KB |
| `app.wasm` | yes | One core WebAssembly module, at most 4 MB |
| `icon.png` | no | 32 by 32 pixels, at most 64 KB. Alpha below half is transparent |

The whole file is at most 8 MB. Installed packages live at `~/Library/Application Support/PlausibleOS/Apps/<id>.pos`, one file per app. [Linux, Windows and the browser tab](HOSTS.md#what-works-where) run the same packages and keep them in their own settings folder.

## Manifest

Unknown fields are errors.

| Field | Type | Rule |
| --- | --- | --- |
| `abi` | number | `1` |
| `id` | string | Two to six parts joined by dots, such as `com.example.clicks`. Each part starts with a lowercase letter and continues with lowercase letters, digits or hyphens. At most 64 bytes. The last part cannot be `exe`, `com`, `pif`, `bat`, `wri` or `pos` |
| `name` | string | 1 to 40 characters. Used for the icon, message boxes and default window title. The names of built-in programs and of the desktop itself, such as `Notepad` or `Program Manager`, are rejected. Case, spaces and punctuation do not count |
| `version` | string | Three numbers, such as `1.0.0` |
| `author` | string | Optional, at most 80 characters |
| `description` | string | Optional, at most 280 characters |
| `window` | object | `width` 64 to 1024 and `height` 32 to 768 are the client area. Optional `min_width` and `min_height`. `resizable` defaults to true |
| `capabilities` | array | Optional names from the next section |
| `extensions` | array | Optional, at most 8 file extensions without dots. Lowercase letters and digits, up to 8 each. Needs `files`. Double-clicking such a file opens the app. See [File types](#file-types) for the ones an app cannot have |

## Capabilities

A module that imports a function without requesting its capability does not install.

### File types

Built-in programs keep their file types. That covers pictures, sounds, the Windows document formats, programs, and plain text such as `txt`, `md`, `log`, `ini`, `csv`, `json` and source code. `TEXT_TYPES` in `src/desktop/documents.rs` has the full text list. An app may still list one of these, and its own Open dialog will show such files. Double-clicking one opens the built-in program.

Any other type belongs to the first installed app that claims it. A second app claiming the same type does not install until the first is removed.

| Name | What it allows |
| --- | --- |
| `files` | Ask the desktop to show Open or Save. The app receives the contents of the file the user picked and its name. It never sees a path and cannot open anything else |
| `clipboard` | Copy text and ask for a paste |
| `clock` | Read the local date and time |

Open, Save, New, copy and paste work only while the app handles a key, a click, typed text or a menu command. At other times the request returns 0. That includes New file, File opened, Save file, File saved and Paste, which the desktop sends in answer to an earlier request.

## Module exports

| Export | Type | Purpose |
| --- | --- | --- |
| `memory` | memory | The module's linear memory |
| `pos_init` | `()` | Runs once, before any event |
| `pos_event` | `(kind, a, b, c, d) -> i32` | One event. Return 0 |
| `pos_draw` | `(width, height)` | Paint the client area, which starts out white |

Every number is an i32. Strings are UTF-8, passed as a pointer and a byte length. Colors are `0xRRGGBB`.

The desktop keeps the last painted picture. It calls `pos_draw` after `redraw`, a size change, a focus change or a color scheme change. It does not call `pos_draw` when the window moves or is uncovered.

## Events

| Kind | Name | Arguments |
| --- | --- | --- |
| 1 | Mouse down | x, y, button, click count |
| 2 | Mouse up | x, y, button |
| 3 | Mouse move | x, y |
| 4 | Scroll | x, y, columns, lines. Positive lines scroll up |
| 5 | Key | key code |
| 6 | Text | byte count. Typed text is in `data_read` |
| 7 | Paste | byte count. Clipboard text is in `data_read` |
| 8 | Tick | milliseconds since the desktop started |
| 9 | Resize | width, height. Also sent before the first paint |
| 10 | Command | the menu item's id |
| 11 | Blur | the window lost focus |
| 12 | New file | start an empty document |
| 13 | File opened | byte count. Contents are in `data_read`. Return nonzero to refuse the file |
| 14 | Save file | answer with `file_write` before returning |
| 15 | File saved | the write succeeded |
| 16 | Suspend | a reload is coming. Answer with `state_save` |
| 17 | Restore | byte count. The old module's state is in `data_read` |

Buttons are 0 left, 1 right and 2 middle. While a button is down the window keeps receiving moves, including ones outside it.

A key code is the character's Unicode value. Backspace is 8, Tab 9, Enter 13, Escape 27, Space 32 and Delete 127. Left, Right, Up, Down, Home, End, Page Up, Page Down and Insert are `0x110001` to `0x110009`. F1 is `0x110101`. Typing sends both a key and a text event. Edit text from the text event, and treat keys as commands. Help, Contents and F1 both arrive as F1.

## Host functions

Import these from the module named `pos`. Functions that return a value return 1 for accepted and 0 for refused unless noted.

### Painting

These work only inside `pos_draw`. Coordinates are client pixels, and drawing is clipped to the window.

| Function | Notes |
| --- | --- |
| `fill(x, y, w, h, color)` | Solid rectangle |
| `frame(x, y, w, h, color)` | One-pixel outline |
| `line(x0, y0, x1, y1, color)` | Includes both ends |
| `pixel(x, y, color)` | |
| `ellipse(x, y, w, h, pen, brush)` | A negative pen or brush draws nothing. Sides are capped at 4096 |
| `polygon(points, count, color)` | Filled. `points` holds x and y pairs of i32, at most 256 pairs |
| `text(x, y, ptr, len, font, color)` | One line. `x`, `y` is the top left |
| `bevel(x, y, w, h, pressed)` | Raised or sunken 3-D edge |
| `button(x, y, w, h, ptr, len, flags)` | Push button. Flags: 1 pressed, 2 focused, 4 disabled. `&` underlines the next letter |
| `bitmap(x, y, w, h, pixels)` | One u32 per pixel, `0x00RRGGBB`. A nonzero top byte is transparent. At most 2048 by 2048 |
| `bitmap16(x, y, w, h, indices)` | One byte per pixel, an index into the VGA palette. 16 and up are transparent |
| `invert(x, y, w, h)` | Inverts what is already drawn |
| `clip_push(x, y, w, h)` | Narrows drawing to a rectangle. Nests 64 deep |
| `clip_pop()` | Undoes the last `clip_push` |

Fonts are 0 System, 1 Small, 2 Small Bold, 3 Sans 10, 4 Fixed, 5 Serif, 6 Serif 10, 7 Serif 12, 8 Courier, 9 Arial 21, 10 Arial 28 and 11 Times 29.

The palette, from index 0: `000000` `aa0055` `00aa55` `aaaa55` `0000aa` `aa55aa` `55aaaa` `868a8e` `c3c7cb` `ff0000` `00ff00` `ffff00` `0000ff` `ff00ff` `00ffff` `ffffff`.

The PlausibleOS Dark scheme recolors shapes and text drawn in black, white and the system grays. Bitmaps keep their own colors, so use them for pictures.

### State and measurement

| Function | Notes |
| --- | --- |
| `text_width(font, ptr, len) -> i32` | Pixels |
| `font_height(font) -> i32` | Pixels |
| `sys_color(index) -> i32` | A Control Panel color by its Windows 3.1 `COLOR_` index, 0 to 18 |
| `is_active() -> i32` | 1 while the window has focus |
| `mods() -> i32` | Bits for Shift 1, Ctrl 2, Alt 4 and Command 8, as of the last input event |
| `ticks() -> i32` | Milliseconds since the desktop started |
| `random() -> i32` | 0 to 2147483647. Not for secrets |
| `data_len() -> i32` | Bytes attached to the current event |
| `data_read(ptr, cap) -> i32` | Copies up to `cap` of them and returns the count |

### Window

| Function | Notes |
| --- | --- |
| `redraw()` | Ask for a call to `pos_draw`. Does nothing inside `pos_draw`. To animate, call it from a tick |
| `set_title(ptr, len)` | At most 80 characters. An empty title, or a name reserved for the desktop, shows the app's name |
| `set_cursor(cursor)` | 0 arrow, 1 text, 2 cross, 3 wait, 4 move, 5 to 8 resize, 9 fill, 10 pick, 11 hand |
| `set_timer(ms)` | Send ticks about this often. 50 is the fastest and 0 stops them |
| `menu_clear()` | Remove every menu |
| `menu_add(ptr, len) -> i32` | Start a menu. `&` marks its Alt key |
| `menu_item(id, ptr, len, flags) -> i32` | Add to the last menu. Ids are 1 to 65535. Flags: 1 disabled, 2 checked. An empty label is a separator. Text after a tab is a key hint and does not bind the key |
| `message(ptr, len) -> i32` | Message box captioned with the app's name. Shows the first 1000 characters. Line breaks are kept, and control and zero-width characters are dropped |
| `resize(w, h) -> i32` | Change the client size |
| `close() -> i32` | Close the window. Unsaved work still gets its prompt |
| `state_save(ptr, len) -> i32` | Hand state to the next module during a reload |
| `log(ptr, len)` | Keep a line for `apps::status`. The last 64 lines are kept |
| `fail(ptr, len)` | Stop the app and show this text |

Message boxes, dialogs and `close` wait until the current call returns. At most 16 can wait.

### Files

These need `files`.

| Function | Notes |
| --- | --- |
| `file_new() -> i32` | Offer to save, then send New file |
| `file_open() -> i32` | Offer to save, show Open, then send File opened |
| `file_save() -> i32` | Send Save file, or show Save As for an untitled document |
| `file_save_as() -> i32` | Show Save As |
| `file_write(ptr, len) -> i32` | The document's bytes, in answer to Save file |
| `file_name(ptr, cap) -> i32` | Copies the document's file name and returns its full length. 0 when untitled |
| `set_dirty(dirty)` | 1 makes the desktop ask before the document is closed. Opening and saving clear it |

### Clipboard

These need `clipboard`.

| Function | Notes |
| --- | --- |
| `clipboard_copy(ptr, len) -> i32` | Replace the clipboard with text |
| `clipboard_paste() -> i32` | Ask for the clipboard. The text arrives as a Paste event |

### Clock

This needs `clock`.

| Function | Notes |
| --- | --- |
| `local_time(ptr) -> i32` | Writes six i32 values: year, month, day, hour, minute, second |

## Limits

| Resource | Limit |
| --- | --- |
| Work per call into the app | 50 million units. An instruction costs about one. Painting costs more for larger areas |
| Memory | 16 MB |
| Nested calls | 10,000 deep, with 8 MiB of stack outside the app's own memory |
| Ticks and paints | The more work one takes, the longer until the next. A tick or paint that uses the full work allowance is followed by a pause of one second |
| A document, paste, copy or saved state | 4 MB |
| One string | 16384 bytes |
| Menus | 10, with 40 items each and 512 distinct labels over the app's life |
| Message boxes without user input in between | 3 |
| Installed apps | 50 |

An app that exceeds the work or memory limit, crashes or passes a bad pointer is stopped. The desktop shows a message box with the reason and the window stays open. Its unsaved work is gone. Everything else keeps running.

The nested call limits were 1,000 calls and 1,000,000 bytes before Pi could write apps. Its interpreter makes several calls for each one in a script. The larger stack grows only when an app uses it, and costs at most about 7 MB more for each app that is open.

A menu, copy or document that is too large is refused with 0 and the app carries on.

Launching an app that is already open brings its window forward. Opening a second document from File Manager starts a second window.

## Rust functions

These are in [`plausibleos::apps`](../src/apps.rs). Call all of them except the `Package` functions on the desktop's thread. Errors are sentences ready for a message box.

| Function | Result |
| --- | --- |
| `apps::install(bytes: &[u8]) -> Result<AppId, String>` | Validates a `.pos` file, then writes it. Fails if the id is already installed. On error the disk and catalog are unchanged |
| `apps::install_package(package: &Package) -> Result<AppId, String>` | The same for a parsed package |
| `apps::install_question(package: &Package) -> String` | The question to ask before any install, new or replacing. Shows name, version, id, author, every capability and every file type |
| `apps::check_file_types(package: &Package) -> Result<(), String>` | Fails if another installed app holds a file type this package claims. Every install function checks this too |
| `apps::replacement(package: &Package) -> Option<Replacement>` | What the user must agree to before this package replaces an installed app. `None` when the id is free |
| `apps::install_approved(package: &Package) -> Result<AppId, String>` | Installs, replacing any older copy. Needs the user's approval first |
| `apps::install_and_reload_approved(package: &Package) -> Result<(AppId, usize), String>` | Reloads open windows, then installs, replacing any older copy. If a window refuses the module, nothing is installed. Needs the user's approval first |
| `apps::uninstall(id: AppId) -> Result<(), String>` | Deletes the package. Open windows keep running |
| `apps::reload(id: AppId) -> Result<usize, String>` | Puts the installed module into the app's open windows. Returns how many |
| `apps::reload_package(package: &Package) -> Result<usize, String>` | The same for a package that need not be installed. Needs the user's approval first |
| `apps::list() -> Vec<Installed>` | Installed apps in id order, with `id` and `manifest` |
| `apps::find(text: &str) -> Option<AppId>` | By id or name, ignoring case |
| `apps::status(id: AppId) -> Status` | `windows`, the last `fault` and the `log` |
| `apps::refresh()` | Reads the Apps folder again |
| `Package::parse(bytes: &[u8]) -> Result<Package, String>` | Validates without installing. Works on any thread |
| `Package::from_parts(manifest: &[u8], wasm: &[u8], icon_png: Option<&[u8]>) -> Result<Package, String>` | Builds a package from loose files with the same checks |
| `Package::encode(&self) -> Result<Vec<u8>, String>` | The `.pos` bytes. Equal inputs give equal bytes |
| `Manifest::version_numbers(&self) -> Option<[u32; 3]>` | For comparing versions |
| `AppId::new(text: &str) -> Option<AppId>` | A checked id |

### Asking before an install

`install` and `install_package` do not ask. If the user has not already chosen this exact app, show `install_question` first, with No as the default. The desktop does this for a package that is dropped or opened.

### Replacing an installed app

A package's id is only a claim. A replacement takes over the old app's icon, and after a reload its state and open document. The caller must show the user what will change.

```rust
let package = Package::parse(&bytes)?;
match apps::replacement(&package) {
    None if ask(&apps::install_question(&package)) => apps::install_package(&package)?,
    Some(r) if ask(&r.question()) => apps::install_and_reload_approved(&package)?.0,
    _ => return Ok(()),
};
```

`Replacement` has `id`, `installed` and `offered` manifests, `added` capabilities, `added_extensions` and `windows`, the number open. `question()` turns them into text for a message box. Pass the same `Package` to the question and to the install, so that the user approves the bytes that get written.

The functions ending in `_approved` do not ask and do not check. Call them only after the user agrees to that package.

**Changed before the first release.** `install` and `install_package` used to replace an existing app without asking. They now return an error. `install_and_reload(bytes)` is gone, and `install_and_reload_approved(&package)` does its job.

### Launching

Launch an installed app with `Kind::App(id)`, which works anywhere a built-in `Kind` does. Program Manager notices catalog changes on its next tick and updates the Applications group. Nothing else needs a call.

Code already running inside an app's own event must return before reloading that app.

`Desktop::new` has no Apps folder, so `install` returns an error there. Tests use `Desktop::with_folder(w, h, folder)`. `Desktop::preview_app(package)` opens a package without installing it.

The interpreter is behind the default Cargo feature `apps`. A build with `--no-default-features` can still read, pack and install packages. It checks the manifest and icon but not the module, and opening an app reports that the build cannot run it.

From a terminal, `PlausibleOS --app` has `pack`, `check`, `snapshot`, `install`, `replace`, `remove` and `list`. `install` refuses an id that is already there and prints what `replace` would change. A running desktop does not see these changes until it restarts.

## Reload

A reload replaces the module and keeps the window, its position and its size.

1. The old module gets Suspend and may call `state_save`.
2. The new module runs `pos_init`. If state was saved, it gets Restore.
3. The new module gets Resize and paints once offscreen.
4. If all of that succeeds, the new module takes over. The document's path and unsaved mark carry over when state was saved.

If any step fails, the old module keeps running and the caller gets the reason. A module must therefore keep working after Suspend. With several windows open, each one reloads in turn and the first failure ends the run.

In Rust, implement `App::suspend` and `App::restore`. Check the state you receive, because it may come from an older version of your app.

## Other languages

Anything that compiles to a core WebAssembly module with these imports and exports works. WASI and other host interfaces are not offered, and a module that imports them does not install.

For C, [pos.h](../sdk/c/pos.h) declares every function and shows the build commands. [hello.c](../sdk/c/hello.c) is a complete module.

Hand-written WebAssembly text works too. The tests in [tests/apps.rs](../tests/apps.rs) build their hostile apps that way.
