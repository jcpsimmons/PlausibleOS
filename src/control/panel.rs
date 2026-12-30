//! CORE/SHELL/CPL/CPL.C owns the settings menu and the list box, LB.C
//! provides owner-drawn cell layout and input. Static descriptors replace
//! AskModule / LoadLibrary. MAIN.CPL in the local stage was linked without
//! CONTROL.RES, so we bind the nine original CONTROL.RC resources directly.

use super::{
    color::ColorDialog,
    desktop::DesktopDialog,
    dialog::{Dialog, Modal},
    help_menu,
};
use crate::assets::Asset;
use crate::{
    api::*,
    gdi::*,
    icons::{Icon, decode},
    notepad::scroll::{Bar, Part},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Applet {
    Color,
    Fonts,
    Ports,
    Mouse,
    Desktop,
    Keyboard,
    Printers,
    International,
    Date,
    Enhanced,
    Drivers,
    Sound,
}

struct Descriptor {
    id: Applet,
    label: &'static str,
    name: &'static str,
    info: &'static str,
    icon: &'static Asset<Icon>,
}
macro_rules! entry {
    ($id:ident,$file:literal,$name:literal,$menu:literal,$info:literal) => {{
        static ICON: Asset<Icon> =
            Asset::new(|p| decode(p.bytes(concat!("control/", $file, ".ICO"))));
        Descriptor {
            id: Applet::$id,
            label: concat!($menu, "..."),
            name: $name,
            info: $info,
            icon: &ICON,
        }
    }};
}

// CONTROL/CPL.C applets[] with the non-network, separate-sound configuration.
// Strings and mnemonics from CONTROL.MSG, CPWIN386.RC, DRIVERS.RC and SND.RC.
// SetAppItems strips the accelerators for the caption, keeping them in Settings.
static APPLETS: &[Descriptor] = &[
    entry!(
        Color,
        "COLOR",
        "Color",
        "&Color",
        "Changes the Windows screen colors"
    ),
    entry!(
        Fonts,
        "FONT",
        "Fonts",
        "&Fonts",
        "Adds and removes fonts and sets TrueType options"
    ),
    entry!(
        Ports,
        "PORTS",
        "Ports",
        "P&orts",
        "Specifies communications settings for serial ports"
    ),
    entry!(
        Mouse,
        "MOUSE",
        "Mouse",
        "&Mouse",
        "Changes settings for your mouse"
    ),
    entry!(
        Desktop,
        "DESKTOP",
        "Desktop",
        "&Desktop",
        "Changes the look of your desktop"
    ),
    entry!(
        Keyboard,
        "KEYBD",
        "Keyboard",
        "&Keyboard",
        "Specifies the keyboard repeat rate and delay"
    ),
    entry!(
        Printers,
        "PRINTER",
        "Printers",
        "&Printers",
        "Installs and removes printers, and sets printing options"
    ),
    entry!(
        International,
        "INTL",
        "International",
        "&International",
        "Specifies international settings"
    ),
    entry!(
        Date,
        "DATE",
        "Date/Time",
        "Date/&Time",
        "Changes the date and time of your computer's clock"
    ),
    entry!(
        Enhanced,
        "CPWIN386",
        "386 Enhanced",
        "&386 Enhanced",
        "Optimizes Windows for 386 enhanced mode."
    ),
    entry!(
        Drivers,
        "DRIVERS",
        "Drivers",
        "D&rivers",
        "Installs, removes, and configures drivers"
    ),
    entry!(
        Sound,
        "SND",
        "Sound",
        "&Sound",
        "Assigns sounds to system events"
    ),
];

/// CPL.C GetNameExtent / LoadAndSizeApplets and ItemHeight. At VGA
/// the longest caption is 70 pixels, and the cells are 51 pixels tall.
static WIDTH: Asset<i32> = Asset::new(|_| {
    APPLETS
        .iter()
        .map(|a| Font::Normal.width(a.name))
        .max()
        .unwrap()
});
const ICON: i32 = 32;
const FONT: i32 = Font::Normal.height();
const HEIGHT: i32 = ICON + FONT + (FONT >> 1);
const STATUS: i32 = 22; // 10 pt MS Sans Serif (16 scan lines) with 3px margins

struct Grid {
    width: i32,
    height: i32,
    nx: i32,
    visible: i32,
    first: i32,
    scroll_max: i32,
}

impl Grid {
    // lbSize, lbCalcSizes. Recalculate after reserving the scroll bar.
    fn new(w: i32, h: i32, scroll: i32) -> Self {
        let height = (h - STATUS - 1).max(0);
        let visible = (height / HEIGHT).max(1);
        let layout = |width: i32| {
            let nx = (width / *WIDTH).max(1);
            let ny = (APPLETS.len() as i32 + nx - 1) / nx;
            (nx, (ny - visible).max(0))
        };
        let mut width = w;
        let (mut nx, mut scroll_max) = layout(width);
        if scroll_max > 0 {
            width = (w - 16).max(0);
            (nx, scroll_max) = layout(width);
        }
        Self {
            width,
            height,
            nx,
            visible,
            first: scroll.clamp(0, scroll_max),
            scroll_max,
        }
    }
    fn bar(&self) -> Option<Bar> {
        (self.scroll_max > 0).then_some(Bar {
            rect: Rect::new(self.width, -1, 17, self.height + 2),
            vertical: true,
            position: self.first as usize,
            max: self.scroll_max as usize,
        })
    }
    // lbItemRect / lbItemFromPoint. Reject the partial cell at the right.
    fn cell(&self, index: usize) -> Rect {
        let i = index as i32;
        Rect::new(
            (i % self.nx) * *WIDTH,
            (i / self.nx - self.first) * HEIGHT,
            *WIDTH,
            HEIGHT,
        )
    }
    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        if !Rect::new(0, 0, self.width.min(self.nx * *WIDTH), self.height).contains(x, y) {
            return None;
        }
        let index = (x / *WIDTH + (y / HEIGHT + self.first) * self.nx) as usize;
        (index < APPLETS.len()).then_some(index)
    }
    // lbShowItem scrolls just far enough to reveal the new selection.
    fn show(&self, index: usize) -> i32 {
        let row = index as i32 / self.nx;
        self.first
            .clamp(row - self.visible + 1, row)
            .clamp(0, self.scroll_max)
    }
}

#[derive(Default)]
pub struct Control {
    selection: usize,
    scroll: i32,
    capture: bool,
    thumb: Option<i32>,
    dialog: Option<Box<dyn Modal>>,
}

impl Control {
    // CPL.C ChngSelApp: cyclic scan of accelerator or first letter,
    // excluding the current item.
    fn chng_sel_app(&self, ch: char) -> Option<usize> {
        (1..APPLETS.len())
            .map(|d| (d + self.selection) % APPLETS.len())
            .find(|&i| {
                let a = &APPLETS[i];
                a.name
                    .chars()
                    .next()
                    .is_some_and(|v| v.eq_ignore_ascii_case(&ch))
                    || a.label
                        .split_once('&')
                        .and_then(|(_, s)| s.chars().next())
                        .is_some_and(|v| v.eq_ignore_ascii_case(&ch))
            })
    }

    fn activate(&mut self) -> Action {
        // CPL.C SendAppMsg(CPL_DBLCLK) / CONTROL/CPL.C RunApplet.
        // Device administration remains with macOS. Never load a 16-bit DLL
        // or write to real system drivers, printer queues or time settings.
        let applet = &APPLETS[self.selection];
        let text = match applet.id {
            Applet::Printers => return Action::Launch(Kind::Print),
            Applet::Date => return Action::Launch(Kind::Clock),
            Applet::Fonts => return Action::Launch(Kind::Charmap),
            Applet::Enhanced => {
                "PlausibleOS runs native ARM64 code.\n386 virtual devices and DOS sessions are unavailable."
            }
            Applet::Ports => "No serial ports are attached to this desktop.",
            Applet::Keyboard => {
                "macOS controls key repeat and delay.\nChange them in System Settings under Keyboard."
            }
            Applet::International => {
                "This desktop uses the English (United States) resources.\nThe Mac supplies the local time and keyboard layout."
            }
            Applet::Drivers => {
                "Display     Metal, 16-color VGA palette\nInput        macOS keyboard and mouse\nFiles         macOS file system"
            }
            id => {
                self.dialog = Some(if id == Applet::Color {
                    Box::new(ColorDialog::new())
                } else if id == Applet::Desktop {
                    Box::new(DesktopDialog::new())
                } else {
                    Box::new(Dialog::new(id, applet.name))
                });
                return Action::None;
            }
        };
        Action::Message(applet.name.to_owned(), text.into())
    }

    // CPL.C fnText WM_PAINT. Shadow along the left and top,
    // highlight on bottom and right. The inner text is clipped.
    fn status(&self, c: &mut Canvas, r: Rect) {
        let y = r.bottom() - STATUS;
        c.line(r.x, y - 1, r.right() - 1, y - 1, BLACK);
        c.fill(Rect::new(r.x, y, r.w, STATUS), GRAY);
        let rc = Rect::new(r.x + 9, y + 3, r.w - 18, STATUS - 6);
        c.line(rc.x - 1, rc.bottom(), rc.right(), rc.bottom(), WHITE);
        c.line(rc.right(), rc.y - 1, rc.right(), rc.bottom(), WHITE);
        c.line(rc.x - 1, rc.y - 1, rc.right() - 1, rc.y - 1, DARK);
        c.line(rc.x - 1, rc.y - 1, rc.x - 1, rc.bottom() - 1, DARK);
        c.push_clip(rc);
        c.text(
            rc.x + 2,
            rc.y,
            APPLETS[self.selection].info,
            Font::Sans10,
            BLACK,
        );
        c.pop_clip();
    }
}

impl App for Control {
    fn extensions(&self) -> Vec<&'static str> {
        vec!["bmp"]
    }
    fn import(&mut self, op: &str, path: &std::path::Path) -> Result<(), String> {
        if op == "wallpaper"
            && let Some(d) = &mut self.dialog
        {
            return d.import(path);
        }
        Err("Open the Desktop applet to set wallpaper.".into())
    }
    fn title(&self) -> String {
        "Control Panel".into()
    }
    fn inactive_title(&self) -> bool {
        self.dialog.is_some()
    }
    fn menus(&self) -> Vec<Menu> {
        let mut items: Vec<_> = APPLETS
            .iter()
            .map(|entry| Item::new(entry.label, entry.name))
            .collect();
        items.extend([Item::sep(), Item::new("E&xit", "exit")]);
        vec![("&Settings", items), help_menu("&About Control Panel...")]
    }

    fn draw(&self, c: &mut Canvas, r: Rect, _active: bool, _now: u64) {
        let grid = Grid::new(r.w, r.h, self.scroll);
        c.fill(r, WHITE);
        c.push_clip(Rect::new(r.x, r.y, grid.width, grid.height));
        // CPlWndProc WM_DRAWITEM only inverts the name of the selected item.
        for (i, entry) in APPLETS.iter().enumerate() {
            let cell = grid.cell(i).offset(r.x, r.y);
            let top = cell.y + (FONT >> 1);
            c.artwork(cell.x + (cell.w - ICON) / 2, top, ICON, ICON, &**entry.icon);
            let width = Font::Normal.width(entry.name);
            let name = Rect::new(cell.x + (cell.w - width) / 2, top + ICON, width, FONT);
            if self.selection == i {
                c.fill(name, NAVY);
            }
            c.text(
                name.x,
                name.y,
                entry.name,
                Font::Normal,
                if self.selection == i { WHITE } else { BLACK },
            );
        }
        c.pop_clip();
        if let Some(mut bar) = grid.bar() {
            bar.rect = bar.rect.offset(r.x, r.y);
            bar.draw(c, None);
        }
        self.status(c, r);
    }
    fn overlay(&self, c: &mut Canvas, r: Rect, _now: u64) {
        if let Some(d) = &self.dialog {
            d.draw(c, r);
        }
    }

    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        if let Some(d) = &mut self.dialog {
            let closed = d.event(e);
            let request = d.take_request();
            if closed {
                self.dialog = None;
            }
            return request;
        }
        let g = Grid::new(w, h, self.scroll);
        self.scroll = g.first;
        let select = match e {
            Event::Key(Key::Enter, _) => return self.activate(),
            Event::Command("about") => return Action::About,
            Event::Command("exit") => return Action::Close,
            Event::Command("help" | "search" | "usage") | Event::Key(Key::F(1), _) => {
                let a = &APPLETS[self.selection];
                return Action::Message(
                    "Control Panel Help".into(),
                    format!(
                        "{}\n{}\n\nDouble-click an icon or press Enter to open it.\nChanges apply only to PlausibleOS.",
                        a.name, a.info
                    ),
                );
            }
            Event::Command(name) => {
                if let Some(i) = APPLETS
                    .iter()
                    .position(|a| a.name.eq_ignore_ascii_case(name))
                {
                    self.selection = i;
                    self.scroll = g.show(i);
                    return self.activate();
                }
                None
            }
            Event::Key(key, _) => {
                let i = self.selection as i32;
                let n = match key {
                    Key::Home => 0,
                    Key::End => APPLETS.len() as i32 - 1,
                    Key::Left => i - 1,
                    Key::Right => i + 1,
                    Key::Up => i - g.nx,
                    Key::Down => i + g.nx,
                    _ => return Action::None,
                };
                (0..APPLETS.len() as i32).contains(&n).then_some(n as usize)
            }
            Event::Text(s) => s.chars().next().and_then(|ch| self.chng_sel_app(ch)),
            Event::Down(x, y, Mouse::Left, _, count) => {
                if let Some(bar) = g.bar().filter(|bar| bar.rect.contains(x, y)) {
                    match bar.hit(bar.along(x, y)) {
                        Part::Previous | Part::PageBack => self.scroll = (g.first - 1).max(0),
                        Part::Next | Part::PageForward => {
                            self.scroll = (g.first + 1).min(g.scroll_max)
                        }
                        Part::Thumb(offset) => self.thumb = Some(offset),
                    }
                    return Action::None;
                }
                if count >= 2
                    && let Some(i) = g.hit(x, y)
                {
                    self.selection = i;
                    self.capture = false;
                    return self.activate();
                }
                self.capture = true;
                g.hit(x, y)
            }
            Event::Move(x, y, _) if self.capture => g.hit(x, y),
            Event::Move(x, y, _) => {
                if let (Some(offset), Some(bar)) = (self.thumb, g.bar()) {
                    self.scroll = bar.drag(bar.along(x, y), offset) as i32;
                }
                None
            }
            Event::Up(..) | Event::Blur => {
                self.capture = false;
                self.thumb = None;
                None
            }
            Event::Scroll(_, _, _, dy, _) => {
                self.scroll = self.scroll.saturating_sub(dy).clamp(0, g.scroll_max);
                None
            }
            _ => None,
        };
        if let Some(i) = select {
            self.selection = i;
            self.scroll = g.show(i);
        }
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_owner_draw_grid_and_scroll_geometry() {
        let grid = Grid::new(422, 194, 0);
        assert_eq!((*WIDTH, HEIGHT, grid.nx, grid.visible), (70, 51, 6, 3));
        assert_eq!(grid.cell(9), Rect::new(210, 51, 70, 51));
        assert_eq!(grid.hit(245, 73), Some(9));
        assert_eq!(grid.hit(420, 21), None);
        assert_eq!(grid.hit(0, -1), None);
        let g = Grid::new(206, 130, 0);
        assert_eq!(g.show(11), 4);
        assert_eq!(Grid::new(206, 130, 4).hit(71, 55), Some(11));
    }

    #[test]
    fn applet_selection_and_keyboard_navigation() {
        let mut app = Control::default();
        assert_eq!(app.chng_sel_app('m'), Some(3));
        app.event(Event::Key(Key::Down, Mods::default()), 422, 194);
        assert_eq!(app.selection, 6);
        app.event(Event::Text("3".into()), 422, 194);
        assert_eq!(app.selection, 9);
        assert!(matches!(
            app.event(Event::Command("Date/Time"), 422, 194),
            Action::Launch(Kind::Clock)
        ));
        app.event(
            Event::Down(230, 20, Mouse::Left, Mods::default(), 2),
            422,
            194,
        );
        assert!(app.inactive_title());
        app.event(Event::Key(Key::Escape, Mods::default()), 422, 194);
        assert!(!app.inactive_title());
    }
}
