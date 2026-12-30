//! Everything a guest can reach. The interpreter hands each host call to
//! `Io::call` with the guest's memory as a plain byte slice, so this file is
//! the whole boundary. It performs no file, network or clipboard access: it
//! queues typed Actions for USER, exactly as a built-in app returns them.
use super::{Capability, Manifest, abi::Op, intern};
use crate::{api::*, gdi::*};
use std::collections::{HashSet, VecDeque};

/// Largest document, clipboard text or saved state exchanged with a guest.
pub const DATA_LIMIT: usize = 4 * 1024 * 1024;
const TEXT_LIMIT: usize = 16 * 1024;
/// Characters shown in one message box.
const MESSAGE_LIMIT: usize = 1000;
const QUEUE_LIMIT: usize = 16;
const CLIP_LIMIT: usize = 64;
const LOG_LINES: usize = 64;
const MENUS: usize = 10;
const MENU_ITEMS: usize = 40;
const LABELS: usize = 512;
/// Message boxes an app may open in a row without the user touching it.
const UNPROMPTED: u8 = 3;

pub(super) struct Io {
    pub manifest: std::rc::Rc<Manifest>,
    pub title: Option<String>,
    pub cursor: Cursor,
    pub menus: Vec<Menu>,
    pub timer: u64,
    pub now: u64,
    pub active: bool,
    pub redraw: bool,
    pub mods: Mods,
    /// The current event came from a key, a click or a menu command.
    pub gesture: bool,
    /// Text or bytes belonging to the current event.
    pub data: Vec<u8>,
    pub actions: VecDeque<Action>,
    pub dirty: bool,
    pub file_name: String,
    pub written: Option<Vec<u8>>,
    pub state: Vec<u8>,
    pub log: VecDeque<String>,
    /// Present only while the guest is painting.
    pub canvas: Option<Canvas>,
    clips: usize,
    labels: HashSet<&'static str>,
    pub unprompted: u8,
    random: u64,
}

fn range(memory: &[u8], ptr: i32, len: i32) -> Result<std::ops::Range<usize>, String> {
    let start = ptr as u32 as usize;
    let end = start + len as u32 as usize;
    if end > memory.len() {
        return Err("It passed a pointer outside its own memory.".into());
    }
    Ok(start..end)
}

fn text(memory: &[u8], ptr: i32, len: i32) -> Result<String, String> {
    let bytes = &memory[range(memory, ptr, len)?];
    if bytes.len() > TEXT_LIMIT {
        return Err(format!(
            "It passed a string longer than {TEXT_LIMIT} bytes."
        ));
    }
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

/// Text for a message box. USER measures and wraps it outside any fuel
/// limit, so it is short and has no characters of zero width.
pub(super) fn message_text(s: &str) -> String {
    s.chars()
        .filter(|&c| c == '\n' || (!c.is_control() && Font::System.advance(c) > 0))
        .take(MESSAGE_LIMIT)
        .collect()
}

fn one_line(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

fn font(index: i32) -> Font {
    match index {
        1 => Font::Normal,
        2 => Font::NormalBold,
        3 => Font::Sans10,
        4 => Font::Fixed,
        5 => Font::Serif,
        6 => Font::Serif10,
        7 => Font::Serif12,
        8 => Font::Courier,
        9 => Font::Arial21,
        10 => Font::Arial28,
        11 => Font::Times29,
        _ => Font::System,
    }
}

fn cursor(index: i32) -> Cursor {
    match index {
        1 => Cursor::Text,
        2 => Cursor::Cross,
        3 => Cursor::Wait,
        4 => Cursor::Move,
        5 => Cursor::SizeNS,
        6 => Cursor::SizeWE,
        7 => Cursor::SizeNWSE,
        8 => Cursor::SizeNESW,
        9 => Cursor::Fill,
        10 => Cursor::Pick,
        11 => Cursor::Hand,
        _ => Cursor::Arrow,
    }
}

fn rgb(color: i32) -> Color {
    color as u32 & 0xffffff
}

/// Win16 device coordinates. Keeps every GDI sum far from overflow.
fn coord(v: i32) -> i32 {
    v.clamp(-32768, 32767)
}
fn rect(a: &[i32]) -> Rect {
    Rect::new(
        coord(a[0]),
        coord(a[1]),
        a[2].clamp(0, 32767),
        a[3].clamp(0, 32767),
    )
}

/// Characters outside the bitmap strikes go through CoreText the first time.
fn text_cost(s: &str) -> u64 {
    s.chars()
        .map(|c| if c.is_ascii() { 40 } else { 2000 })
        .sum()
}

impl Io {
    pub fn new(manifest: std::rc::Rc<Manifest>) -> Self {
        use std::hash::{BuildHasher, RandomState};
        Self {
            manifest,
            title: None,
            cursor: Cursor::Arrow,
            menus: Vec::new(),
            timer: 0,
            now: 0,
            active: false,
            redraw: true,
            mods: Mods::default(),
            gesture: false,
            data: Vec::new(),
            actions: VecDeque::new(),
            dirty: false,
            file_name: String::new(),
            written: None,
            state: Vec::new(),
            log: VecDeque::new(),
            canvas: None,
            clips: 0,
            labels: HashSet::new(),
            unprompted: 0,
            random: RandomState::new().hash_one(0u8) | 1,
        }
    }

    pub fn begin_paint(&mut self, canvas: Canvas) {
        self.clips = 0;
        self.redraw = false;
        self.canvas = Some(canvas);
    }
    pub fn end_paint(&mut self) -> Option<Canvas> {
        let mut c = self.canvas.take()?;
        for _ in 0..self.clips {
            c.pop_clip();
        }
        Some(c)
    }

    pub fn note(&mut self, line: &str) {
        if self.log.len() == LOG_LINES {
            self.log.pop_front();
        }
        self.log.push_back(one_line(line, 512));
    }

    fn label(&mut self, s: &str) -> Option<&'static str> {
        // Menu labels are 'static in the built-in contract. Interning keeps
        // that cheap, and the cap stops a guest from growing the table.
        let s = s
            .chars()
            .filter(|&c| c == '\t' || !c.is_control())
            .take(64)
            .collect::<String>();
        if self.labels.len() >= LABELS && !self.labels.contains(s.as_str()) {
            return None;
        }
        let s = intern(&s);
        self.labels.insert(s);
        Some(s)
    }

    /// Queue a request to USER. Painting cannot start one.
    fn request(&mut self, action: Action) -> i32 {
        if self.canvas.is_some() || self.actions.len() >= QUEUE_LIMIT {
            return 0;
        }
        self.actions.push_back(action);
        1
    }
    /// Requests that open a dialog or touch the clipboard need a user action.
    fn prompted(&mut self, action: Action) -> i32 {
        if self.gesture {
            self.request(action)
        } else {
            0
        }
    }

    /// Run one host function. Returns its result and its cost in fuel. The
    /// amount of work in one call is bounded, so charging afterwards is safe.
    pub fn call(&mut self, op: Op, a: &[i32], memory: &mut [u8]) -> Result<(i32, u64), String> {
        if let Some(cost) = self.paint(op, a, memory)? {
            return Ok((0, cost));
        }
        let mut cost = 50;
        // Strings are filtered and copied a character at a time.
        if matches!(op, Op::SetTitle | Op::MenuAdd | Op::Message | Op::Log) {
            cost += a[1].max(0) as u64;
        } else if op == Op::MenuItem {
            cost += a[2].max(0) as u64;
        }
        let result = match op {
            Op::TextWidth => {
                let s = text(memory, a[1], a[2])?;
                cost += text_cost(&s);
                font(a[0]).width(&s)
            }
            Op::FontHeight => font(a[0]).height(),
            Op::SysColor => crate::control::system_color(a[0].clamp(0, 18) as usize) as i32,
            Op::IsActive => self.active.into(),
            Op::Mods => {
                let m = self.mods;
                i32::from(m.shift)
                    | i32::from(m.ctrl) << 1
                    | i32::from(m.alt) << 2
                    | i32::from(m.cmd) << 3
            }
            Op::Ticks => (self.now & 0x7fff_ffff) as i32,
            Op::Random => {
                // xorshift64*. Good enough for games, never for secrets.
                self.random ^= self.random >> 12;
                self.random ^= self.random << 25;
                self.random ^= self.random >> 27;
                (self.random.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as i32
            }
            Op::DataLen => self.data.len() as i32,
            Op::DataRead => {
                let n = self.data.len().min(a[1].max(0) as usize);
                let r = range(memory, a[0], n as i32)?;
                memory[r].copy_from_slice(&self.data[..n]);
                cost += n as u64 / 8;
                n as i32
            }
            Op::Redraw => {
                // A paint cannot ask for the next one. Animation uses ticks.
                self.redraw |= self.canvas.is_none();
                0
            }
            Op::SetTitle => {
                let s = one_line(&text(memory, a[0], a[1])?, 80);
                // A blank or reserved title falls back to the app's own name.
                self.title =
                    (!s.trim().is_empty() && !crate::manager::reserved_name(&s)).then_some(s);
                0
            }
            Op::SetCursor => {
                self.cursor = cursor(a[0]);
                0
            }
            Op::SetTimer => {
                self.timer = if a[0] <= 0 { 0 } else { a[0].max(50) as u64 };
                0
            }
            Op::MenuClear => {
                self.menus.clear();
                0
            }
            Op::MenuAdd => {
                let s = text(memory, a[0], a[1])?;
                match self.label(&s).filter(|_| self.menus.len() < MENUS) {
                    Some(s) if !s.is_empty() => {
                        self.menus.push((s, Vec::new()));
                        1
                    }
                    _ => 0,
                }
            }
            Op::MenuItem => {
                let s = text(memory, a[1], a[2])?;
                let item = if s.is_empty() {
                    Some(Item::sep())
                } else if (1..=0xffff).contains(&a[0]) {
                    self.label(&s).map(|label| {
                        Item::new(label, intern(&format!("#{}", a[0])))
                            .enabled(a[3] & 1 == 0)
                            .checked(a[3] & 2 != 0)
                    })
                } else {
                    None
                };
                match (item, self.menus.last_mut()) {
                    (Some(item), Some((_, items))) if items.len() < MENU_ITEMS => {
                        items.push(item);
                        1
                    }
                    _ => 0,
                }
            }
            Op::Message => {
                let s = text(memory, a[0], a[1])?;
                if self.canvas.is_some() {
                    0
                } else {
                    if !self.gesture {
                        self.unprompted += 1;
                        if self.unprompted > UNPROMPTED {
                            return Err("It kept opening message boxes on its own.".into());
                        }
                    }
                    // The caption is always the manifest name, so an app
                    // cannot pose as the desktop or as another program.
                    let title = self.manifest.name.clone();
                    self.request(Action::Message(title, message_text(&s)))
                }
            }
            Op::Resize => self.request(Action::ResizeClient(
                a[0].clamp(1, 8192),
                a[1].clamp(1, 8192),
            )),
            Op::Close => self.request(Action::Close),
            Op::StateSave => {
                let r = range(memory, a[0], a[1])?;
                if r.len() > DATA_LIMIT {
                    0
                } else {
                    cost += r.len() as u64 / 8;
                    self.state = memory[r].to_vec();
                    1
                }
            }
            Op::Log => {
                let s = text(memory, a[0], a[1])?;
                self.note(&s);
                0
            }
            Op::Fail => {
                let s = text(memory, a[0], a[1])?;
                return Err(s);
            }
            Op::FileNew => self.prompted(Action::New),
            Op::FileOpen => self.prompted(Action::Open),
            Op::FileSave => self.prompted(Action::Save),
            Op::FileSaveAs => self.prompted(Action::SaveAs),
            Op::FileWrite => {
                let r = range(memory, a[0], a[1])?;
                if r.len() > DATA_LIMIT {
                    0
                } else {
                    cost += r.len() as u64 / 8;
                    self.written = Some(memory[r].to_vec());
                    1
                }
            }
            Op::FileName => {
                let n = self.file_name.len().min(a[1].max(0) as usize);
                let r = range(memory, a[0], n as i32)?;
                memory[r].copy_from_slice(&self.file_name.as_bytes()[..n]);
                self.file_name.len() as i32
            }
            Op::SetDirty => {
                self.dirty = a[0] != 0;
                0
            }
            Op::ClipboardCopy => {
                let r = range(memory, a[0], a[1])?;
                if r.len() > DATA_LIMIT {
                    0
                } else {
                    cost += r.len() as u64 / 8;
                    let s = String::from_utf8_lossy(&memory[r]).into_owned();
                    self.prompted(Action::Copy(s))
                }
            }
            Op::ClipboardPaste => self.prompted(Action::Paste),
            Op::LocalTime => {
                let r = range(memory, a[0], 24)?;
                let t = time::OffsetDateTime::now_local()
                    .unwrap_or_else(|_| time::OffsetDateTime::now_utc());
                let fields = [
                    t.year(),
                    u8::from(t.month()).into(),
                    t.day().into(),
                    t.hour().into(),
                    t.minute().into(),
                    t.second().into(),
                ];
                for (d, v) in memory[r].chunks_exact_mut(4).zip(fields) {
                    d.copy_from_slice(&v.to_le_bytes());
                }
                1
            }
            _ => unreachable!("painting is handled above"),
        };
        Ok((result, cost))
    }

    /// Run a painting function and return its cost. None means the operation
    /// is not one. Costs approximate the pixels touched.
    fn paint(&mut self, op: Op, a: &[i32], memory: &[u8]) -> Result<Option<u64>, String> {
        if !matches!(
            op,
            Op::Fill
                | Op::Frame
                | Op::Line
                | Op::Pixel
                | Op::Ellipse
                | Op::Polygon
                | Op::Text
                | Op::Bevel
                | Op::Button
                | Op::Bitmap
                | Op::Bitmap16
                | Op::Invert
                | Op::ClipPush
                | Op::ClipPop
        ) {
            return Ok(None);
        }
        let Some(c) = &mut self.canvas else {
            return Err("It called a painting function outside pos_draw.".into());
        };
        let area = c.pixels.len() as u64;
        let edge = (c.w + c.h) as u64;
        let mut cost = 200;
        match op {
            Op::Fill => {
                let r = rect(a);
                cost += (r.w as u64 * r.h as u64).min(area) / 8;
                c.fill(r, rgb(a[4]))
            }
            Op::Frame => {
                cost += edge;
                c.frame(rect(a), rgb(a[4]))
            }
            Op::Line => {
                cost += 2000;
                c.line(
                    coord(a[0]),
                    coord(a[1]),
                    coord(a[2]),
                    coord(a[3]),
                    rgb(a[4]),
                )
            }
            Op::Pixel => c.pixel(a[0], a[1], rgb(a[2])),
            Op::Ellipse => {
                cost += 40_000 + area / 8;
                let mut r = rect(a);
                r.w = r.w.min(4096);
                r.h = r.h.min(4096);
                c.ellipse(
                    r,
                    (a[4] >= 0).then(|| (rgb(a[4]), 1)),
                    (a[5] >= 0).then(|| rgb(a[5])),
                )
            }
            Op::Polygon => {
                if !(0..=256).contains(&a[1]) {
                    return Err("It drew a polygon with more than 256 points.".into());
                }
                cost += area / 8 + a[1] as u64 * 2000;
                let bytes = &memory[range(memory, a[0], a[1] * 8)?];
                let value = |b: &[u8]| coord(i32::from_le_bytes(b.try_into().unwrap()));
                let points: Vec<_> = bytes
                    .chunks_exact(8)
                    .map(|p| (value(&p[..4]), value(&p[4..])))
                    .collect();
                c.fill_polygon(&points, rgb(a[2]));
            }
            Op::Text => {
                let s = text(memory, a[2], a[3])?;
                cost += text_cost(&s);
                c.text(coord(a[0]), coord(a[1]), &s, font(a[4]), rgb(a[5]));
            }
            Op::Bevel => {
                cost += 6 * edge;
                c.bevel(rect(a), a[4] != 0)
            }
            Op::Button => {
                let s = text(memory, a[4], a[5])?;
                cost += text_cost(&s) + area / 8;
                c.button_with(
                    rect(a),
                    &s,
                    ButtonStyle {
                        pressed: a[6] & 1 != 0,
                        focused: a[6] & 2 != 0,
                        default: a[6] & 2 != 0,
                        disabled: a[6] & 4 != 0,
                        ..ButtonStyle::default()
                    },
                );
            }
            Op::Bitmap | Op::Bitmap16 => {
                let (w, h) = (a[2], a[3]);
                if !(0..=2048).contains(&w) || !(0..=2048).contains(&h) {
                    return Err("It drew a bitmap larger than 2048 by 2048.".into());
                }
                cost += w as u64 * h as u64;
                let size = if op == Op::Bitmap { 4 } else { 1 };
                let bytes = &memory[range(memory, a[4], w * h * size)?];
                let pixels: Vec<Color> = if op == Op::Bitmap {
                    bytes
                        .chunks_exact(4)
                        .map(|p| u32::from_le_bytes(p.try_into().unwrap()))
                        .map(|p| if p >> 24 != 0 { TRANSPARENT } else { p })
                        .collect()
                } else {
                    bytes
                        .iter()
                        .map(|&i| *PALETTE.get(i as usize).unwrap_or(&TRANSPARENT))
                        .collect()
                };
                // Pictures keep their own colors under PlausibleOS Dark.
                c.artwork(coord(a[0]), coord(a[1]), w, h, &pixels);
            }
            Op::Invert => {
                cost += area;
                c.invert(rect(a))
            }
            Op::ClipPush => {
                if self.clips == CLIP_LIMIT {
                    return Err(format!("It nested more than {CLIP_LIMIT} clip rectangles."));
                }
                self.clips += 1;
                c.push_clip(rect(a));
            }
            Op::ClipPop => {
                if self.clips == 0 {
                    return Err("It called clip_pop without clip_push.".into());
                }
                self.clips -= 1;
                c.pop_clip();
            }
            _ => unreachable!(),
        }
        Ok(Some(cost))
    }

    pub fn has(&self, c: Capability) -> bool {
        self.manifest.has(c)
    }
}
