//! Runs the script that Pi's builder writes into `SLOT`. Everything the
//! script can reach goes through `Window`, on the same imports any other
//! app has. A mistake in the script ends in `fail`, so the desktop reports
//! it with the line number.
#[path = "../../../../src/pi/script/mod.rs"]
#[allow(dead_code)]
mod script;

mod alloc;

use plausible_app::raw;
use script::{
    SCRIPT_LIMIT, SLOT_HEADER, SLOT_MAGIC, VERSION,
    run::{Machine, Screen},
};
use std::cell::RefCell;

const SLOT_SIZE: usize = SLOT_HEADER + SCRIPT_LIMIT;
/// Magic, version, script length, script. The builder finds the magic in
/// the finished module and fills in the rest.
static SLOT: [u8; SLOT_SIZE] = {
    let mut slot = [0; SLOT_SIZE];
    let mut i = 0;
    while i < 16 {
        slot[i] = SLOT_MAGIC[i];
        i += 1;
    }
    let version = VERSION.to_le_bytes();
    while i < 24 {
        slot[i] = version[i - 16];
        i += 1;
    }
    // Keeps the linker from trimming the empty tail out of the data.
    slot[SLOT_SIZE - 1] = b' ';
    slot
};

fn source() -> String {
    // The compiler knows SLOT as it was built. Read what is there now.
    let read = |i: usize| unsafe { (&raw const SLOT).cast::<u8>().add(i).read_volatile() };
    let len = u32::from_le_bytes([read(24), read(25), read(26), read(27)]) as usize;
    let bytes: Vec<u8> = (0..len.min(SCRIPT_LIMIT))
        .map(|i| read(SLOT_HEADER + i))
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

struct Window;
impl Screen for Window {
    fn rect(&mut self, [x, y, w, h]: [i32; 4], color: i32) {
        unsafe { raw::fill(x, y, w, h, color) }
    }
    fn frame(&mut self, [x, y, w, h]: [i32; 4], color: i32) {
        unsafe { raw::frame(x, y, w, h, color) }
    }
    fn line(&mut self, [a, b, c, d]: [i32; 4], color: i32) {
        unsafe { raw::line(a, b, c, d, color) }
    }
    fn ellipse(&mut self, [x, y, w, h]: [i32; 4], color: i32, filled: bool) {
        unsafe { raw::ellipse(x, y, w, h, color, if filled { color } else { -1 }) }
    }
    fn polygon(&mut self, points: &[i32], color: i32) {
        unsafe { raw::polygon(points.as_ptr(), points.len() as i32 / 2, color) }
    }
    fn text(&mut self, x: i32, y: i32, s: &str, font: i32, color: i32) {
        unsafe { raw::text(x, y, s.as_ptr(), s.len() as i32, font, color) }
    }
    fn text_size(&mut self, s: &str, font: i32) -> (i32, i32) {
        unsafe {
            (
                raw::text_width(font, s.as_ptr(), s.len() as i32),
                raw::font_height(font),
            )
        }
    }
    fn button(&mut self, [x, y, w, h]: [i32; 4], label: &str, pressed: bool) {
        unsafe {
            raw::button(
                x,
                y,
                w,
                h,
                label.as_ptr(),
                label.len() as i32,
                pressed.into(),
            )
        }
    }
    fn title(&mut self, s: &str) {
        unsafe { raw::set_title(s.as_ptr(), s.len() as i32) }
    }
    fn message(&mut self, s: &str) {
        unsafe { raw::message(s.as_ptr(), s.len() as i32) };
    }
    fn timer(&mut self, ms: i32) {
        unsafe { raw::set_timer(ms) }
    }
    fn menus(&mut self, menus: &[(String, Vec<String>)]) {
        unsafe { raw::menu_clear() };
        let mut id = 0;
        for (name, items) in menus {
            unsafe { raw::menu_add(name.as_ptr(), name.len() as i32) };
            for item in items {
                id += 1;
                unsafe { raw::menu_item(id, item.as_ptr(), item.len() as i32, 0) };
            }
        }
    }
    fn close(&mut self) {
        unsafe { raw::close() };
    }
    fn log(&mut self, s: &str) {
        unsafe { raw::log(s.as_ptr(), s.len() as i32) }
    }
    fn random(&mut self) -> i32 {
        unsafe { raw::random() }
    }
    fn now(&mut self) -> i32 {
        unsafe { raw::ticks() }
    }
    fn clock(&mut self) -> [i32; 6] {
        #[allow(unused_mut)]
        let mut t = [0; 6];
        #[cfg(feature = "clock")]
        unsafe {
            raw::local_time(t.as_mut_ptr())
        };
        t
    }
}

thread_local! {
    static APP: RefCell<Option<Machine<Window>>> = const { RefCell::new(None) };
}

fn fail(s: &str) {
    unsafe { raw::fail(s.as_ptr(), s.len() as i32) }
}
/// Run one event and stop the app if the script made a mistake.
fn with<T: Default>(f: impl FnOnce(&mut Machine<Window>) -> Result<T, Box<script::Fault>>) -> T {
    APP.with_borrow_mut(|app| match app.as_mut().map(f) {
        Some(Err(e)) => {
            fail(&e.to_string());
            T::default()
        }
        Some(Ok(v)) => v,
        None => T::default(),
    })
}

/// The key names a web page would use.
fn key_name(code: i32) -> Option<String> {
    Some(
        match code {
            8 => "Backspace",
            9 => "Tab",
            13 => "Enter",
            27 => "Escape",
            127 => "Delete",
            0x110001 => "ArrowLeft",
            0x110002 => "ArrowRight",
            0x110003 => "ArrowUp",
            0x110004 => "ArrowDown",
            0x110005 => "Home",
            0x110006 => "End",
            0x110007 => "PageUp",
            0x110008 => "PageDown",
            0x110009 => "Insert",
            0x110101..=0x11010c => return Some(format!("F{}", code - 0x110100)),
            // Characters and the space bar arrive as text, with their case.
            _ => return None,
        }
        .into(),
    )
}

#[unsafe(no_mangle)]
extern "C" fn pos_init() {
    std::panic::set_hook(Box::new(|info| fail(&info.to_string())));
    let program = match script::compile(&source()) {
        Ok(p) => p,
        Err(e) => return fail(&e.to_string()),
    };
    APP.set(Some(Machine::new(program, Window)));
    with(Machine::start);
}

#[unsafe(no_mangle)]
extern "C" fn pos_event(kind: i32, a: i32, b: i32, c: i32, _d: i32) -> i32 {
    let changed = match kind {
        1 => with(|m| m.mouse_down(a, b, c).map(|()| true)),
        2 => with(|m| m.mouse_up(a, b).map(|()| true)),
        3 => with(|m| m.mouse_move(a, b)),
        5 => match key_name(a) {
            Some(name) => with(|m| m.key(&name).map(|()| true)),
            None => false,
        },
        6 => {
            let mut bytes = vec![0; unsafe { raw::data_len() }.max(0) as usize];
            unsafe { raw::data_read(bytes.as_mut_ptr(), bytes.len() as i32) };
            for ch in String::from_utf8_lossy(&bytes)
                .chars()
                .filter(|c| !c.is_control())
            {
                with(|m| m.key(ch.encode_utf8(&mut [0; 4])));
            }
            true
        }
        8 => with(|m| m.tick(a).map(|()| true)),
        9 => with(|m| {
            m.resize(a, b);
            Ok(false)
        }),
        10 => with(|m| m.command(a).map(|()| true)),
        _ => false,
    };
    if changed {
        unsafe { raw::redraw() }
    }
    0
}

#[unsafe(no_mangle)]
extern "C" fn pos_draw(w: i32, h: i32) {
    with(|m| m.draw(w, h))
}
