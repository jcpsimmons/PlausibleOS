//! What Pi is told about building apps. Local models have little context,
//! so the standing prompt is a paragraph and the reference arrives only
//! when Pi asks for it, or with its first failed build.

pub(super) const SYSTEM: &str = "You are Pi, a coding agent inside PlausibleOS, a Windows 3.1 style desktop. Use the read, write and edit tools for files in the user's folder.

You can also make desktop apps. To make one: 1. Call app_guide once. 2. Call app_write with the complete script. It checks and test-runs the app and returns any error with its line number. 3. If there is an error, fix the script and call app_write again. 4. Call app_run to install the app and open its window. 5. Tell the user in one or two sentences what it does.
To change an app, read apps/NAME/app.js if you no longer have it, call app_write with the new complete script, then app_run. The open window updates in place. If the user says an app stopped, call app_status to see why. The user must allow that.";

pub(super) const GUIDE: &str = r##"An app is one script in a small part of JavaScript. There is no web page, canvas object, class, this, import or setInterval.

A complete app:
let count = 0;
function draw(w, h) {
  rect(0, 0, w, h, "silver");
  center("Count: " + count, 0, 10, w, 40, "navy", 21);
  button("Add", 20, 60, 80, 28);
  button("Reset", 110, 60, 80, 28);
}
function onPress(id) {
  if (id === "Add") count++;
  if (id === "Reset") count = 0;
}

You write these functions. Only draw is required.
draw(w, h)  Paint the whole window. Runs again after every event below. Start with a full rect.
onPress(id)  A button or menu item was clicked.
onClick(x, y, button)  Mouse down anywhere else. button is "left" or "right".
onDrag(x, y)  onRelease(x, y)  onMove(x, y)
onKey(key)  "a", " ", "Enter", "Backspace", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Escape"
onTick(ms)  Runs on a timer. Call timer(50) to timer(1000) at the top of the script to set the speed.

Drawing, only inside draw:
rect(x, y, w, h, color)  frame(x, y, w, h, color)  line(x1, y1, x2, y2, color)
circle(x, y, radius, color)  ring(x, y, radius, color)  ellipse(x, y, w, h, color)
polygon([x1, y1, x2, y2, x3, y3], color)
text(string, x, y, color, size)  center(string, x, y, w, h, color, size)
center puts the string in the middle of the box x, y, w, h. For a title: center("Hi", 0, 8, w, 24, "black", 21)
button(label, x, y, w, h, id)  Give an id when labels repeat. Make buttons at least 24 high.
Sizes are 12, 16, 21 or 28. x, y is the top left, except circle and ring, where it is the center.
Colors are names such as "black", "white", "silver", "red", "navy", or "#ff8800".

Anywhere:
random(n)  whole number from 0 to n - 1, so a die is 1 + random(6)
WIDTH, HEIGHT  window size
textWidth(string, size)  now() in milliseconds  log(value)
clock()  {year, month, day, hour, minute, second}

Outside draw:
timer(ms)  title(string)  message(string) shows a box, 1000 characters at most  close()
menu("Game", ["New", "Quit"])  each item calls onPress with its name

These work: let, const, functions, arrows, if, for, for...of, while, switch, ? :, template strings, lists with push, pop, splice, slice, map, filter, find, some, every, sort, join, includes and indexOf, objects, Array(n).fill(0), Array.from, Math, String, Number, parseInt.

Rules: Keep state in let variables at the top. Never draw in an event function, only change state. Never write a loop that waits. For motion, change state in onTick. One event may take about 100,000 small steps, so keep grids under 30 by 30. Keep the window at most 280 wide and 340 high so it fits beside this chat. The title cannot be the name of a program that comes with the desktop, such as Clock or Minesweeper. Use another, such as My Clock. Send the whole script, not a part."##;
