const N = 10, MINES = 12, S = 24;
let cells = [];
let state = "play";

function newGame() {
  cells = Array.from({ length: N * N }, () => ({ mine: false, open: false, flag: false, count: 0 }));
  let placed = 0;
  while (placed < MINES) {
    const c = cells[random(N * N)];
    if (!c.mine) { c.mine = true; placed++; }
  }
  for (let y = 0; y < N; y++)
    for (let x = 0; x < N; x++)
      cells[y * N + x].count = around(x, y).filter(([a, b]) => cells[b * N + a].mine).length;
  state = "play";
}

function around(x, y) {
  const list = [];
  for (let dy = -1; dy <= 1; dy++) {
    for (let dx = -1; dx <= 1; dx++) {
      const a = x + dx, b = y + dy;
      if ((dx || dy) && a >= 0 && b >= 0 && a < N && b < N) list.push([a, b]);
    }
  }
  return list;
}

function open(x, y) {
  const c = cells[y * N + x];
  if (c.open || c.flag) return;
  c.open = true;
  if (c.mine) { state = "lost"; return; }
  if (c.count === 0) around(x, y).forEach(([a, b]) => open(a, b));
  if (cells.every(c => c.open || c.mine)) state = "won";
}

newGame();

function draw(w, h) {
  rect(0, 0, w, h, "silver");
  const colors = ["", "blue", "green", "red", "navy", "maroon", "teal", "black", "gray"];
  cells.forEach((c, i) => {
    const x = (i % N) * S, y = Math.floor(i / N) * S + 32;
    rect(x, y, S, S, c.open ? "white" : "silver");
    frame(x, y, S, S, "gray");
    if (c.open && c.mine) circle(x + S / 2, y + S / 2, 6, "black");
    else if (c.open && c.count) center(c.count, x, y, S, S, colors[c.count]);
    else if (c.flag) center("F", x, y, S, S, "red");
  });
  button(state === "play" ? "New" : state === "won" ? "You won" : "Boom", 80, 4, 80, 24, "new");
}

function onPress(id) { if (id === "new") newGame(); }
function onClick(x, y, b) {
  const cx = Math.floor(x / S), cy = Math.floor((y - 32) / S);
  if (state !== "play" || y < 32 || cx >= N || cy >= N) return;
  if (b === "right") cells[cy * N + cx].flag = !cells[cy * N + cx].flag;
  else open(cx, cy);
}
