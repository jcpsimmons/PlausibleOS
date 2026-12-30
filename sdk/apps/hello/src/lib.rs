//! The smallest useful window: a menu, a button and a counter.
use plausible_app::*;

const ABOUT: i32 = 1;
const EXIT: i32 = 2;
const BUTTON: [i32; 4] = [20, 64, 90, 26];

#[derive(Default)]
struct Hello {
    clicks: u32,
    pressed: bool,
}

fn over_button(x: i32, y: i32) -> bool {
    let [bx, by, w, h] = BUTTON;
    (bx..bx + w).contains(&x) && (by..by + h).contains(&y)
}

impl App for Hello {
    fn start(&mut self) {
        menus(|m| {
            m.menu("&File").item(EXIT, "E&xit");
            m.menu("&Help").item(ABOUT, "&About Hello...");
        });
    }

    fn draw(&self, g: &Painter, w: i32, h: i32) {
        g.fill(0, 0, w, h, GRAY);
        g.text(20, 16, "Hello from a sandbox.", Font::System, BLACK);
        let s = format!("You pressed the button {} times.", self.clicks);
        g.text(20, 38, &s, Font::Small, BLACK);
        let [x, y, bw, bh] = BUTTON;
        g.button(x, y, bw, bh, "&Press me", self.pressed);
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Down(x, y, Button::Left, _) => self.pressed = over_button(x, y),
            Event::Up(x, y, Button::Left) => {
                self.clicks += u32::from(self.pressed && over_button(x, y));
                self.pressed = false;
            }
            Event::Key(Key::Char('p') | Key::Space) => self.clicks += 1,
            Event::Command(ABOUT) => {
                message("Hello is a PlausibleOS app in about 50 lines of Rust.");
            }
            Event::Command(EXIT) => {
                close();
            }
            _ => return,
        }
        redraw();
    }
}

app!(Hello);
