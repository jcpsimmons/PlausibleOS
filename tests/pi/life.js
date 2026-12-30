const SIZE = 28, CELL = 8;
let grid = [];
let running = true;
timer(200);
for (let y = 0; y < SIZE; y++) {
  grid[y] = [];
  for (let x = 0; x < SIZE; x++) grid[y][x] = random(3) === 0 ? 1 : 0;
}
function onTick() {
  if (!running) return;
  grid = grid.map((row, y) => row.map((cell, x) => {
    let n = 0;
    const up = grid[(y + SIZE - 1) % SIZE], down = grid[(y + 1) % SIZE];
    const l = (x + SIZE - 1) % SIZE, r = (x + 1) % SIZE;
    n = up[l] + up[x] + up[r] + row[l] + row[r] + down[l] + down[x] + down[r];
    return n === 3 || (cell && n === 2) ? 1 : 0;
  }));
}
function draw(w, h) {
  rect(0, 0, w, h, "white");
  for (let y = 0; y < SIZE; y++)
    for (let x = 0; x < SIZE; x++)
      if (grid[y][x]) rect(x * CELL, y * CELL, CELL - 1, CELL - 1, "navy");
  button(running ? "Pause" : "Run", 10, 230, 70, 24, "toggle");
}
function onPress() { running = !running; }
function onClick(x, y) {
  const cx = Math.floor(x / CELL), cy = Math.floor(y / CELL);
  if (grid[cy] !== undefined && cx < SIZE) grid[cy][cx] = 1 - grid[cy][cx];
}
