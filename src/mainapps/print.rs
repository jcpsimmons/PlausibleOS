//! WIN31/CORE/SHELL/PRINTMAN/SPOOLUSR.C MakeScreen, SetupSelection,
//! SpoolerPaint, ShowJobLine and SPWPROC.C queue refresh handling.
//! CUPS supplies a read-only snapshot in place of Win16 JCB handles.
use super::*;
use crate::assets::Asset;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use time::{OffsetDateTime, UtcOffset};

#[cfg(target_os = "macos")]
mod cups;

#[derive(Debug)]
struct Job {
    title: String,
    size: u32,
    created: i64,
    state: i32,
}
#[derive(Debug)]
struct Queue {
    name: String,
    state: &'static str,
    jobs: Vec<Job>,
}
#[derive(PartialEq, Eq, Debug)]
enum Row {
    Port(usize),
    Job(usize, usize),
    Blank,
}

fn make_screen(queues: &[Queue]) -> Vec<Row> {
    let mut rows = vec![];
    for (i, q) in queues.iter().enumerate() {
        if i > 0 {
            rows.push(Row::Blank)
        }
        rows.push(Row::Port(i));
        rows.extend((0..q.jobs.len()).map(|j| Row::Job(i, j)));
    }
    rows
}

pub struct Print {
    queues: Vec<Queue>,
    screen: Vec<Row>,
    selected: usize,
    first: usize,
    show_time: bool,
    show_size: bool,
    last_refresh: u64,
    pending: Option<Receiver<Result<Vec<Queue>, String>>>,
    error: Option<String>,
}
impl Default for Print {
    fn default() -> Self {
        Self {
            queues: vec![],
            screen: vec![],
            selected: 0,
            first: 0,
            show_time: true,
            show_size: true,
            last_refresh: 0,
            pending: None,
            error: None,
        }
    }
}
impl Print {
    fn refresh(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let (send, recv) = mpsc::channel();
        self.pending = Some(recv);
        let queued = std::thread::Builder::new()
            .name("PlausibleOS CUPS".into())
            .spawn(move || {
                #[cfg(target_os = "macos")]
                let snapshot = cups::queues();
                #[cfg(not(target_os = "macos"))]
                let snapshot = Err("The queue viewer requires macOS.".to_owned());
                let _ = send.send(snapshot);
            });
        if let Err(e) = queued {
            self.pending = None;
            self.error = Some(e.to_string())
        }
    }
    fn poll(&mut self, now: u64) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(queues)) => {
                    self.screen = make_screen(&queues);
                    self.queues = queues;
                    self.selected = self.selected.min(self.screen.len().saturating_sub(1));
                    if self.screen.get(self.selected) == Some(&Row::Blank) {
                        self.selected += 1
                    }
                    self.first = self.first.min(self.selected);
                    self.error = None;
                }
                Ok(Err(msg)) => self.error = Some(msg),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.error = Some("The printer service stopped responding.".into())
                }
            }
            self.pending = None;
            self.last_refresh = now.max(1)
        } else if self.last_refresh == 0 || now.saturating_sub(self.last_refresh) >= 15_000 {
            self.refresh();
        }
    }

    fn select(&mut self, row: usize, visible: usize) {
        if self.screen.is_empty() {
            return;
        }
        let mut i = row.min(self.screen.len() - 1);
        if self.screen[i] == Row::Blank {
            if i > self.selected { i += 1 } else { i -= 1 }
        }
        self.selected = i;
        self.first = self.first.min(i).max((i + 1).saturating_sub(visible));
    }

    fn details(&self) -> Action {
        let text = match self.screen.get(self.selected) {
            Some(Row::Port(i)) => {
                let q = &self.queues[*i];
                format!("{}\n{}\n{} active jobs", q.name, q.state, q.jobs.len())
            }
            Some(Row::Job(i, j)) => {
                let q = &self.queues[*i];
                let job = &q.jobs[*j];
                format!(
                    "{}\n{}\n{}K    {}",
                    q.name,
                    job.title,
                    job.size,
                    build_time(job.created)
                )
            }
            _ => self
                .error
                .clone()
                .unwrap_or_else(|| "There are no printers installed.".into()),
        };
        message("Print Manager", &text)
    }
}
fn build_time(sec: i64) -> String {
    let Ok(dt) = OffsetDateTime::from_unix_timestamp(sec) else {
        return String::new();
    };
    let dt = dt.to_offset(UtcOffset::local_offset_at(dt).unwrap_or(UtcOffset::UTC));
    format_time(dt)
}

// BuildTime and MESSAGES/USA/SPOOLER.RC, US default 12-hour clock and MDY.
fn format_time(dt: OffsetDateTime) -> String {
    let hour = match dt.hour() % 12 {
        0 => 12,
        n => n,
    };
    let suffix = if dt.hour() > 11 { "PM" } else { "AM" };
    format!(
        "{}:{:02} {} {}-{}-{}",
        hour,
        dt.minute(),
        suffix,
        dt.month() as u8,
        dt.day(),
        dt.year()
    )
}

// DrawBitmap. These two CORE/SHELL/PRINTMAN resources are 12x12, 1 bpp
// BITMAPCOREHEADER images. SRCCOPY expands zero bits to the DC text color.
static PRINTING: Asset<&'static [u8]> = Asset::new(|p| p.bytes("print/VGAPRTR.BMP"));
static PAUSED: Asset<&'static [u8]> = Asset::new(|p| p.bytes("print/VGAHAND.BMP"));
fn draw_bitmap(c: &mut Canvas, x: i32, y: i32, image: &[u8], ink: Color) {
    for row in 0..12 {
        let i = 32 + (11 - row) * 4;
        let bits = u16::from_be_bytes([image[i], image[i + 1]]);
        for column in 0..12 {
            if bits & (0x8000 >> column) == 0 {
                c.pixel(x + column, y + row as i32, ink)
            }
        }
    }
}

impl App for Print {
    fn title(&self) -> String {
        "Print Manager".into()
    }
    fn menus(&self) -> Vec<Menu> {
        vec![
            (
                "&View",
                vec![
                    Item::new("&Time/Date Sent", "time").checked(self.show_time),
                    Item::new("&Print File Size", "size").checked(self.show_size),
                    Item::sep(),
                    Item::new("&Refresh\tF5", "refresh"),
                    Item::sep(),
                    Item::new("&Selected Net Queue...", "queue").enabled(!self.screen.is_empty()),
                    Item::new("&Other Net Queue...", "other").enabled(false),
                    Item::sep(),
                    Item::new("E&xit", "exit"),
                ],
            ),
            (
                "&Options",
                vec![
                    Item::new("&Low Priority", "low").enabled(false),
                    Item::new("&Medium Priority", "medium").enabled(false),
                    Item::new("&High Priority", "high").enabled(false),
                    Item::sep(),
                    Item::new("&Printer Setup...", "setup"),
                ],
            ),
            help("&About Print Manager..."),
        ]
    }
    fn draw(&self, c: &mut Canvas, r: Rect, _active: bool, _now: u64) {
        c.fill(r, WHITE);
        for (i, title) in ["&Pause", "&Resume", "&Delete"].into_iter().enumerate() {
            c.button_with(
                Rect::new(r.x + i as i32 * 70, r.y, 70, 26),
                title,
                ButtonStyle {
                    font: Font::NormalBold,
                    disabled: true,
                    ..Default::default()
                },
            );
        }
        c.line(r.x + 212, r.y, r.x + 212, r.y + 26, BLACK);
        c.line(r.x, r.y + 27, r.right() - 1, r.y + 27, BLACK);
        if let Some(error) = &self.error {
            c.text(r.x + 4, r.y + 32, error, Font::System, BLACK);
            return;
        }
        let font = Font::Sans10;
        // SpoolerWndCreate derives every tab stop from GetTextExtent("CC").
        let dx = 2 * font.width("CC") / 3;
        let port = r.x + 2 * dx;
        let title = r.x + 4 * dx;
        let size = r.x + 30 * dx;
        let time = size + dx - if self.show_size { 0 } else { 4 * dx };
        let status = 3 + title - 2 * dx;
        for (n, row) in self.screen.iter().enumerate().skip(self.first) {
            let y = r.y + 29 + (n - self.first) as i32 * 16;
            if y >= r.bottom() {
                break;
            }
            let color = if n == self.selected {
                c.fill(Rect::new(r.x, y, r.w, 16), NAVY);
                WHITE
            } else {
                BLACK
            };
            match *row {
                Row::Blank => (),
                Row::Port(i) => {
                    let q = &self.queues[i];
                    match q.state {
                        "Paused" => draw_bitmap(c, r.x + 3, y, &PAUSED, color),
                        "Printing" => draw_bitmap(c, r.x + 3, y, &PRINTING, color),
                        _ => (),
                    }
                    c.text(
                        port,
                        y,
                        &format!("{} on CUPS [{}]", q.name, q.state),
                        font,
                        color,
                    )
                }
                Row::Job(i, j) => {
                    let job = &self.queues[i].jobs[j];
                    match job.state {
                        4 => draw_bitmap(c, status, y, &PAUSED, color),
                        5 => draw_bitmap(c, status, y, &PRINTING, color),
                        6 => c.text(status, y, "!", font, color),
                        _ => c.text(status, y, &(j + 1).to_string(), font, color),
                    }
                    let mut right = r.right();
                    if self.show_time {
                        c.text(time, y, &build_time(job.created), font, color);
                        right = time - dx;
                    }
                    if self.show_size {
                        let s = format!("{}K", job.size);
                        let left = size - font.width(&s);
                        c.text(left, y, &s, font, color);
                        right = left - dx;
                    }
                    c.push_clip(Rect::new(title, y, (right - title).max(0), font.height()));
                    c.text(title, y, &job.title, font, color);
                    c.pop_clip();
                }
            }
        }
    }
    fn event(&mut self, e: Event, _w: i32, h: i32) -> Action {
        let visible = ((h - 29) / 16).max(1) as usize;
        match e {
            Event::Tick(now) => self.poll(now),
            Event::Command("refresh") | Event::Key(Key::F(5), _) => self.refresh(),
            Event::Command("time") => self.show_time = !self.show_time,
            Event::Command("size") => self.show_size = !self.show_size,
            Event::Command("exit") => return Action::Close,
            Event::Command("queue") | Event::Key(Key::Enter, _) => return self.details(),
            Event::Command("setup") => {
                let mut text = String::from(
                    "Use System Settings > Printers & Scanners to configure Mac printers.\n",
                );
                if let Some(error) = &self.error {
                    text.push_str(error)
                } else if self.pending.is_some() {
                    text.push_str("Refreshing printer list...")
                } else if self.queues.is_empty() {
                    text.push_str("No printers installed.")
                } else {
                    for q in &self.queues {
                        text.push_str(&format!("\n{} [{}]", q.name, q.state))
                    }
                }
                return message("Printer Setup", &text);
            }
            Event::Command("about") => return Action::About,
            Event::Command("help") | Event::Key(Key::F(1), _) => {
                return message(
                    "Print Manager",
                    "F5 refreshes your macOS print queues. Double-click a job for details. Manage jobs in Print Center.",
                );
            }
            Event::Down(_, y, Mouse::Left, _, n) if y >= 29 => {
                let row = self.first + ((y - 29) / 16) as usize;
                if row < self.screen.len() && self.screen[row] != Row::Blank {
                    self.select(row, visible);
                    if n >= 2 {
                        return self.details();
                    }
                }
            }
            Event::Scroll(_, _, _, dy, _) => {
                self.first = self
                    .first
                    .saturating_add_signed(-(dy as isize))
                    .min(self.screen.len().saturating_sub(visible))
            }
            Event::Key(key, _) => {
                let target = match key {
                    Key::Up => self.selected.saturating_sub(1),
                    Key::Down => self.selected + 1,
                    Key::PageUp => self.selected.saturating_sub(visible),
                    Key::PageDown => self.selected + visible,
                    Key::Home => 0,
                    Key::End => self.screen.len(),
                    _ => return Action::None,
                };
                self.select(target, visible);
            }
            _ => (),
        }
        Action::None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn usa_build_time() {
        use time::macros::datetime;
        assert_eq!(
            format_time(datetime!(1992-4-6 0:05 UTC)),
            "12:05 AM 4-6-1992"
        );
        assert_eq!(
            format_time(datetime!(1992-4-6 12:59 UTC)),
            "12:59 PM 4-6-1992"
        );
        assert_eq!(
            format_time(datetime!(1992-4-6 13:07 UTC)),
            "1:07 PM 4-6-1992"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "explicitly exercises the Mac CUPS service"]
    fn native_read_only_queue_snapshot() {
        let mut app = Print::default();
        app.refresh();
        let snapshot = app
            .pending
            .take()
            .expect("CUPS worker")
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
            .unwrap();
        let rows = make_screen(&snapshot);
        assert_eq!(rows.is_empty(), snapshot.is_empty());
    }

    #[test]
    fn make_screen_groups_and_skips_blank_lines() {
        let mut app = Print::default();
        let job = Job {
            title: "Document".to_owned(),
            size: 17,
            created: 0,
            state: 3,
        };
        app.queues = vec![
            Queue {
                name: "A".into(),
                state: "Printing",
                jobs: vec![job],
            },
            Queue {
                name: "B".into(),
                state: "Idle",
                jobs: vec![],
            },
        ];
        app.screen = make_screen(&app.queues);
        assert_eq!(
            app.screen,
            [Row::Port(0), Row::Job(0, 0), Row::Blank, Row::Port(1)]
        );
        let mut c = Canvas::new(606, 340);
        let r = Rect::new(0, 0, 606, 340);
        app.draw(&mut c, r, true, 0);
        assert!(
            c.pixels[29 * 606..41 * 606]
                .chunks(606)
                .any(|row| row[3..15].contains(&WHITE))
        );
        app.select(2, 2);
        assert_eq!((app.selected, app.first), (3, 2));
        app.select(2, 2);
        assert_eq!((app.selected, app.first), (1, 1));
    }
}
