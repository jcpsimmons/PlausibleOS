# Have Pi build an app

Pi can write a small desktop app, install it and update its window while you watch. It works offline with a local model. You don't need a compiler.

![Pi beside the counter it just built](screenshots/PiApp.png)

It works the same in the Linux and Windows builds. In a [browser tab](HOSTS.md#what-works-where) the workspace is always drive A:.

## Try it

1. Open **Main → Pi**. Choose a provider and a model. The model must support tool calls.
2. Click **Workspace** and pick a folder. Pi has no tools until you do.
3. Ask for something small, such as `Make a dice roller`.
4. Pi shows you the script before it saves anything. Click **Allow**.
5. Pi asks again before it installs the app. Click **Allow** and the app opens beside the chat.
6. Ask for a change, such as `Make the dice red`. After you approve the new script and the update, the open window changes in place. The app starts over with fresh variables.

The script is in your workspace at `apps/NAME/app.js`. The title, window size and icon are in `app.json` next to it. You can edit both files yourself and ask Pi to run the app again.

## What Pi asks for

| Tool | What it does | Asks first |
| --- | --- | --- |
| `app_guide` | Gives the model the script reference | No |
| `app_write` | Saves the script and settings, checks them and runs the app offscreen | Yes |
| `app_run` | Installs or updates the app and opens its window | Yes |
| `app_status` | Sends why an app Pi made stopped, and the last 20 lines of its log | Yes, unless it runs with no errors and an empty log |
| `app_list` | Sends the names of your installed apps to the provider | Yes |
| `app_remove` | Uninstalls an app Pi made. The script stays in your workspace | Yes |

The install prompt shows the app's id, its version and what it can access. An update names the old title and the new one. By then the app has passed its test run. If the build fails, the error goes back to Pi and you see no prompt.

![Pi asks before it installs the counter](screenshots/PiAppInstall.png)

Pi can only update apps it made. It keeps a list of them in `PiApps.json` beside the Apps folder, with the workspace and a hash of each package. If you install something else under the same id, Pi leaves it alone. An app Pi made in another workspace can be replaced after a prompt that says so. Pi can't remove it from here.

## What the app can do

Every app is an ordinary [`.pos` package](APPS.md) and runs in the same sandbox as any other. It has no access to your files, the clipboard or the network. If the script calls `clock()`, the package requests the clock and the prompt says so. Pi can't request anything else.

An app can log what you type into it, and an error message can quote it. So `app_status` shows you the exact text before it goes to the provider. Without asking, Pi learns only that an app stopped and on which line.

Scripts use a small part of JavaScript with functions for drawing, buttons, menus, keys and timers. The model reads the full list with `app_guide`, and the same text is in [`src/pi/guide.rs`](../src/pi/guide.rs). There are no classes, `async`, regular expressions or imports.

## When something breaks

The checker names the line and suggests a fix:

```
The app does not build. Line 10: `cuont` is not defined. Did you mean `count`?
The line is: if (id === "Add") cuont++;
```

A script that builds then gets a test run with no window. PlausibleOS paints it, runs its timer, clicks every 20 pixels and presses a few keys. In a large window it clicks 320 spread out points. A slow app gets a shorter run. Errors from that go back to Pi with the line number too.

An app can still fail later, and an endless loop is the usual reason. The desktop stops the app and Pi's chat shows why. Your next message tells the model which line stopped. Say `fix it` and Pi asks to read the rest of the error.

![The desktop stopped a looping app and Pi has the line number](screenshots/PiAppStopped.png)

## How it works

PlausibleOS ships an interpreter that is already compiled to WebAssembly. To build an app, the desktop parses the script, copies that module and writes the script into a space reserved inside it. The result is a normal package, and the interpreter runs inside the sandbox with the script.

There are two copies of the interpreter in `assets/pi`. One can read the clock and one can't. An app gets the second unless its script calls `clock()`.

After you change anything in `src/pi/script` or `sdk/apps/script`, rebuild both copies with `scripts/build-apps.sh`. That needs the `wasm32-unknown-unknown` Rust target. A test fails if the copies don't match the source.

## Limits

- A script can be 32 KB. It keeps nothing after its window closes.
- One event can do about 100,000 small steps. Tic-tac-toe, Snake and Minesweeper fit. A 100 by 100 Game of Life doesn't.
- Pi can install one app per reply.
- Pi stops after 20 requests for one message when it works on an app.
- The test run only finds errors. It can't tell whether an app does what you asked, so try it. This matters most with small models. A 4B model wrote a tic-tac-toe that ran without an error and had no board.
