const CELL = 12;
const COLS = 20;
const ROWS = 20;
let snake, dir, next, food, score, over;

function reset() {
  snake = [{ x: 10, y: 10 }, { x: 9, y: 10 }, { x: 8, y: 10 }];
  dir = { x: 1, y: 0 };
  next = dir;
  score = 0;
  over = false;
  placeFood();
}

function placeFood() {
  do {
    food = { x: random(COLS), y: random(ROWS) };
  } while (snake.some(s => s.x === food.x && s.y === food.y));
}

menu("Game", ["New", "Quit"]);
timer(150);
reset();

function draw(w, h) {
  rect(0, 0, w, h, "black");
  for (const [i, s] of snake.entries()) {
    rect(s.x * CELL, s.y * CELL, CELL - 1, CELL - 1, i === 0 ? "yellow" : "lime");
  }
  circle(food.x * CELL + CELL / 2, food.y * CELL + CELL / 2, CELL / 2 - 1, "red");
  text(`Score: ${score}`, 4, ROWS * CELL + 4, "white", 16);
  if (over) center("Game over. Press Enter.", 0, 0, w, h, "white", 16);
}

function onKey(key) {
  const turns = {
    ArrowUp: { x: 0, y: -1 },
    ArrowDown: { x: 0, y: 1 },
    ArrowLeft: { x: -1, y: 0 },
    ArrowRight: { x: 1, y: 0 },
  };
  const t = turns[key];
  if (t && (t.x !== -dir.x || t.y !== -dir.y)) next = t;
  if (key === "Enter" && over) reset();
}

function onPress(id) {
  if (id === "New") reset();
  if (id === "Quit") close();
}

function onTick() {
  if (over) return;
  dir = next;
  const head = { x: snake[0].x + dir.x, y: snake[0].y + dir.y };
  const hit = snake.some(s => s.x === head.x && s.y === head.y);
  if (head.x < 0 || head.x >= COLS || head.y < 0 || head.y >= ROWS || hit) {
    over = true;
    return;
  }
  snake.unshift(head);
  if (head.x === food.x && head.y === food.y) {
    score += 10;
    placeFood();
  } else {
    snake.pop();
  }
}
