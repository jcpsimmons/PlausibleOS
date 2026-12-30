//! Draw a 16 by 16 picture in the VGA palette. Shows documents, the
//! clipboard, menus with check marks, dragging and live reload.
use plausible_app::*;

const N: i32 = 16;
const CELL: i32 = 12;
const LEFT: i32 = 12;
const TOP: i32 = 12;
const SWATCH: i32 = 24;
const PALETTE_X: i32 = LEFT + N * CELL + 16;

const NEW: i32 = 1;
const OPEN: i32 = 2;
const SAVE: i32 = 3;
const SAVE_AS: i32 = 4;
const EXIT: i32 = 5;
const COPY: i32 = 6;
const PASTE: i32 = 7;
const GRID: i32 = 8;
const CLEAR: i32 = 9;

struct Pixels {
    cells: [u8; 256],
    ink: [u8; 2], // left and right mouse buttons
    grid: bool,
    drawing: Option<usize>,
}

impl Default for Pixels {
    fn default() -> Self {
        Self {
            cells: [15; 256],
            ink: [0, 15],
            grid: true,
            drawing: None,
        }
    }
}

impl Pixels {
    fn build_menus(&self) {
        menus(|m| {
            m.menu("&File")
                .item(NEW, "&New\tCtrl+N")
                .item(OPEN, "&Open...\tCtrl+O")
                .item(SAVE, "&Save\tCtrl+S")
                .item(SAVE_AS, "Save &As...")
                .separator()
                .item(EXIT, "E&xit");
            m.menu("&Edit")
                .item(COPY, "&Copy\tCtrl+C")
                .item(PASTE, "&Paste\tCtrl+V")
                .separator()
                .item(CLEAR, "C&lear");
            m.menu("&View").item_with(GRID, "&Grid", true, self.grid);
        });
    }

    fn retitle(&self) {
        let name = files::name();
        let name = if name.is_empty() { "(Untitled)" } else { &name };
        set_title(&format!("Pixels - {name}"));
    }

    fn put(&mut self, x: i32, y: i32) {
        let (cx, cy) = ((x - LEFT).div_euclid(CELL), (y - TOP).div_euclid(CELL));
        let Some(button) = self.drawing else { return };
        if (0..N).contains(&cx) && (0..N).contains(&cy) {
            let cell = &mut self.cells[(cy * N + cx) as usize];
            if *cell != self.ink[button] {
                *cell = self.ink[button];
                files::set_dirty(true);
                redraw();
            }
        }
    }

    /// The picture with every cell drawn `scale` pixels wide.
    fn enlarge(&self, scale: i32) -> Vec<u8> {
        let side = N * scale;
        (0..side * side)
            .map(|i| self.cells[(i / side / scale * N + i % side / scale) as usize])
            .collect()
    }

    /// Sixteen lines of sixteen hex digits, one per palette index.
    fn encode(&self) -> String {
        let mut s = String::new();
        for row in self.cells.chunks(N as usize) {
            s.extend(row.iter().map(|&c| char::from_digit(c.into(), 16).unwrap()));
            s.push('\n');
        }
        s
    }

    fn decode(text: &str) -> Option<[u8; 256]> {
        let digits: Option<Vec<u8>> = text
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| c.to_digit(16).map(|d| d as u8))
            .collect();
        digits?.try_into().ok()
    }

    fn command(&mut self, id: i32) {
        match id {
            NEW => _ = files::new(),
            OPEN => _ = files::open(),
            SAVE => _ = files::save(),
            SAVE_AS => _ = files::save_as(),
            EXIT => _ = close(),
            COPY => _ = clipboard::copy(&self.encode()),
            PASTE => _ = clipboard::paste(),
            CLEAR => {
                self.cells = [self.ink[1]; 256];
                files::set_dirty(true);
            }
            GRID => {
                self.grid = !self.grid;
                self.build_menus();
            }
            _ => {}
        }
        redraw();
    }
}

impl App for Pixels {
    fn start(&mut self) {
        self.build_menus();
        self.retitle();
        set_cursor(Pointer::Cross);
    }

    fn draw(&self, g: &Painter, w: i32, h: i32) {
        g.fill(0, 0, w, h, GRAY);
        let side = N * CELL;
        g.bevel(LEFT - 3, TOP - 3, side + 6, side + 6, true);
        // Bitmaps keep their colors when the desktop uses the dark scheme.
        g.bitmap16(LEFT, TOP, side, side, &self.enlarge(CELL));
        if self.grid {
            for i in 1..N {
                let at = i * CELL;
                g.line(LEFT + at, TOP, LEFT + at, TOP + side - 1, DARK);
                g.line(LEFT, TOP + at, LEFT + side - 1, TOP + at, DARK);
            }
        }
        for i in 0..16 {
            let (x, y) = (PALETTE_X + i % 2 * SWATCH, TOP + i / 2 * SWATCH);
            let color = [i as u8; (SWATCH * SWATCH) as usize];
            g.bitmap16(x, y, SWATCH - 2, SWATCH - 2, &color);
            let picked = self.ink[0] == i as u8;
            g.bevel(x, y, SWATCH - 2, SWATCH - 2, picked);
        }
        // The picture at its real size, and at twice that.
        let x = PALETTE_X + 2 * SWATCH + 16;
        g.text(x, TOP, "Preview", Font::Small, BLACK);
        g.bitmap16(x, TOP + 18, N, N, &self.cells);
        g.bitmap16(x, TOP + 44, 2 * N, 2 * N, &self.enlarge(2));
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Down(x, y, button, _) => {
                let button = usize::from(button != Button::Left);
                let (sx, sy) = (
                    (x - PALETTE_X).div_euclid(SWATCH),
                    (y - TOP).div_euclid(SWATCH),
                );
                if (0..2).contains(&sx) && (0..8).contains(&sy) {
                    self.ink[button] = (sy * 2 + sx) as u8;
                    redraw();
                } else {
                    self.drawing = Some(button);
                    self.put(x, y);
                }
            }
            Event::Move(x, y) => self.put(x, y),
            Event::Up(..) | Event::Blur => self.drawing = None,
            Event::Key(Key::Char(c)) if mods().ctrl || mods().cmd => match c {
                'n' => self.command(NEW),
                'o' => self.command(OPEN),
                's' => self.command(SAVE),
                'c' => self.command(COPY),
                'v' => self.command(PASTE),
                _ => {}
            },
            Event::Command(id) => self.command(id),
            Event::Paste(text) => match Self::decode(&text) {
                Some(cells) => {
                    self.cells = cells;
                    files::set_dirty(true);
                    redraw();
                }
                None => _ = message("The clipboard does not hold a Pixels picture."),
            },
            Event::FileNew => {
                self.cells = [15; 256];
                self.retitle();
                redraw();
            }
            Event::FileSaved => self.retitle(),
            _ => {}
        }
    }

    fn open(&mut self, _name: &str, bytes: &[u8]) -> bool {
        let Some(cells) = str::from_utf8(bytes).ok().and_then(Self::decode) else {
            return false;
        };
        self.cells = cells;
        self.retitle();
        redraw();
        true
    }

    fn save(&self) -> Option<Vec<u8>> {
        Some(self.encode().into_bytes())
    }

    fn suspend(&self) -> Vec<u8> {
        self.encode().into_bytes()
    }

    fn restore(&mut self, state: &[u8]) {
        if let Some(cells) = str::from_utf8(state).ok().and_then(Self::decode) {
            self.cells = cells;
        }
        self.retitle();
    }
}

app!(Pixels);
