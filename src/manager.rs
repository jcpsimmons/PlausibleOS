//! Program Manager. Translated from WIN31/CORE/SHELL/PROGMAN and USER/MDIWIN.C.
//! The Win16 group list becomes a Vec of groups in creation order plus a Z
//! order of indices. Only registered, in-process Rust applications can launch.
//! Command strings are never passed to a shell or to the macOS process loader.

use crate::control::system_color as sys;
use crate::{api::*, chrome, games::Game, gdi::*, icons};
use std::{path::PathBuf, sync::LazyLock};

mod apps;
mod dialog;
mod edit;
mod group;
mod grp;
use grp::Target;
pub(crate) use grp::valid as valid_group;
mod hotkey;
use hotkey::HotKey;
mod mdi;
mod run;
mod settings;
mod transfer;
use dialog::{Dialog, Form};
use group::{Bar, Caption, Group, INSET, STEP_X, STEP_Y, Shortcut};

#[derive(Clone, Copy)]
struct Program {
    kind: Kind,
    name: &'static str,
    command: &'static str,
}

const fn app(kind: Kind, name: &'static str, command: &'static str) -> Program {
    Program {
        kind,
        name,
        command,
    }
}

// The program items created during Setup. PMGSEG.C stores localized item
// names separately from commands, enabling renamed shortcuts.
const PROGRAMS: &[Program] = &[
    app(Kind::Files, "File Manager", "WINFILE.EXE"),
    app(Kind::Control, "Control Panel", "CONTROL.EXE"),
    app(Kind::Print, "Print Manager", "PRINTMAN.EXE"),
    app(Kind::Clipboard, "Clipboard Viewer", "CLIPBRD.EXE"),
    app(Kind::Prompt, "MS-DOS Prompt", "DOSPRMPT.PIF"),
    app(Kind::Setup, "Windows Setup", "SETUP.EXE"),
    app(Kind::Pif, "PIF Editor", "PIFEDIT.EXE"),
    app(Kind::Readme, "Read Me", "README.WRI"),
    app(Kind::Write, "Write", "WRITE.EXE"),
    app(Kind::Paint, "Paintbrush", "PBRUSH.EXE"),
    app(Kind::Terminal, "Terminal", "TERMINAL.EXE"),
    app(Kind::Recorder, "Recorder", "RECORDER.EXE"),
    app(Kind::Cardfile, "Cardfile", "CARDFILE.EXE"),
    app(Kind::Packager, "Object Packager", "PACKAGER.EXE"),
    app(Kind::MediaPlayer, "Media Player", "MPLAYER.EXE"),
    app(Kind::SoundRecorder, "Sound Recorder", "SOUNDREC.EXE"),
    app(Kind::Notepad, "Notepad", "NOTEPAD.EXE"),
    app(Kind::Calendar, "Calendar", "CALENDAR.EXE"),
    app(Kind::Calc, "Calculator", "CALC.EXE"),
    app(Kind::Clock, "Clock", "CLOCK.EXE"),
    app(Kind::Charmap, "Character Map", "CHARMAP.EXE"),
    app(Kind::Help, "Windows Help", "WINHELP.EXE"),
    app(Kind::Pi, "Pi", "PI.EXE"),
    app(Kind::Browser, "Janus Navigator", "JANUS.EXE"),
    app(Kind::Webring, "PDL Webring", "WEBRING.EXE"),
    app(Kind::Shareware, "Shareware", "SHAREWARE.EXE"),
];

// Every program item: the rows above, then the originals from their registry.
static ALL: LazyLock<Vec<Program>> = LazyLock::new(|| {
    let games = Game::ALL.iter().map(|&game| {
        let info = game.info();
        app(Kind::Game(game), info.name, info.command)
    });
    PROGRAMS.iter().copied().chain(games).collect()
});

fn programs() -> &'static [Program] {
    &ALL
}

/// Built-in programs only. An installed app has no entry in the table.
fn program(kind: Kind) -> &'static Program {
    programs()
        .iter()
        .find(|p| p.kind == kind)
        .expect("registered program item")
}

/// Names an installed app cannot use, so that its message boxes and windows
/// do not pass for the desktop's. Every program item, games included, is reserved.
/// Case, spaces, punctuation and invisible characters do not count.
pub(crate) fn reserved_name(name: &str) -> bool {
    const DESKTOP: &[&str] = &[
        "PlausibleOS",
        "Program Manager",
        "Task List",
        "Windows",
        "Exit Windows",
        "Exit PlausibleOS",
        "About PlausibleOS",
        "Install",
        "Software Update",
        "Net Send",
        "PDL Net",
    ];
    let plain = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let name = plain(name);
    programs()
        .iter()
        .map(|p| p.name)
        .chain(DESKTOP.iter().copied())
        .any(|s| plain(s) == name)
}

fn resolve(text: &str) -> Option<Kind> {
    let text = text.trim();
    let name = if let Some(quoted) = text.strip_prefix('"') {
        quoted.strip_suffix('"')?
    } else {
        text
    };
    if name.contains('"') {
        return None;
    }
    programs()
        .iter()
        .find(|p| {
            p.name.eq_ignore_ascii_case(name)
                || p.command.eq_ignore_ascii_case(name)
                || p.command
                    .split('.')
                    .next()
                    .is_some_and(|s| s.eq_ignore_ascii_case(name))
        })
        .map(|p| p.kind)
        .or_else(|| match name.to_ascii_lowercase().as_str() {
            "paint" | "mspaint" => Some(Kind::Paint),
            "cmd" | "command" | "command.com" => Some(Kind::Prompt),
            "clipbrd" | "clipboard" => Some(Kind::Clipboard),
            "files" => Some(Kind::Files),
            "browser" | "browser.exe" | "web browser" => Some(Kind::Browser),
            _ => crate::apps::find(name).map(Kind::App),
        })
}

#[derive(Clone, Copy)]
enum Drag {
    Frame {
        base: Rect,
        start: (i32, i32),
        edges: [bool; 4],
    },
    Thumb(Bar, i32),
    Icon {
        start: (i32, i32),
        at: (i32, i32),
        copy: bool,
    },
    Minimized(i32, i32),
}

pub struct Manager {
    groups: Vec<Group>,
    stack: Vec<usize>, // active group is last
    maximized: bool,
    auto_arrange: bool,
    min_on_run: bool,
    save_settings: bool,
    drag: Option<Drag>,
    dialog: Option<Dialog>,
    system_menu: Option<crate::menu::Popup>,
    keyboard_frame: Option<(Rect, bool)>,
    profile: Option<settings::Profile>,
    placement: Option<(Rect, bool)>,
    client_size: (i32, i32),
    /// Catalog generation shown here. None keeps a stock layout stock.
    apps_seen: Option<u64>,
    apps_changed: bool,
}

impl Default for Manager {
    fn default() -> Self {
        // PMINIT.C LoadAllGroups loads group IDs in reverse order. PMGSEG.C
        // LoadGroupWindow requests CW_USEDEFAULT for each MDI child.
        let groups = grp::stock_groups();
        Self {
            stack: (0..groups.len()).collect(),
            groups,
            maximized: false,
            auto_arrange: false,
            min_on_run: false,
            save_settings: true,
            drag: None,
            dialog: None,
            system_menu: None,
            keyboard_frame: None,
            profile: None,
            placement: None,
            client_size: (504, 290),
            apps_seen: None,
            apps_changed: false,
        }
    }
}

// WIN31/CORE/USER/MDIWIN.C GetCascadeWindowPos. FRAME + SIZE = 4+18 on VGA.
fn cascade(index: usize, w: i32, h: i32) -> Rect {
    const STEP: i32 = 22;
    let depth = h.max(0) / (3 * STEP);
    let offset = index as i32 % (depth + 1) * STEP;
    Rect::new(offset, offset, w - depth * STEP, h - depth * STEP)
}

fn fit(r: Rect, w: i32, h: i32) -> Rect {
    let rw = r.w.max(130).min(w.max(1));
    let rh = r.h.max(93).min(h.max(1));
    Rect::new(
        r.x.clamp(0, (w - rw).max(0)),
        r.y.clamp(0, (h - rh).max(0)),
        rw,
        rh,
    )
}

impl Manager {
    fn active(&self) -> usize {
        *self.stack.last().expect("a program group")
    }

    fn activate(&mut self, id: usize) {
        self.stack.retain(|&n| n != id);
        self.stack.push(id);
        self.drag = None;
        self.system_menu = None;
    }

    fn restore(&mut self, id: usize) {
        self.groups[id].minimized = false;
        self.activate(id);
    }

    fn minimize(&mut self, id: usize) {
        self.maximized = false;
        let mut slot = 0;
        while self
            .groups
            .iter()
            .any(|g| g.minimized && g.icon_slot == slot)
        {
            slot += 1;
        }
        self.groups[id].icon_slot = slot;
        self.groups[id].minimized = true;
        self.drag = None;
        self.system_menu = None;
        if let Some(next) = self
            .stack
            .iter()
            .rev()
            .copied()
            .find(|&n| !self.groups[n].minimized)
        {
            self.activate(next)
        }
    }

    fn window(&self, id: usize, w: i32, h: i32) -> Rect {
        let group = &self.groups[id];
        if group.minimized {
            let cols = (w / STEP_X).max(1);
            let slot = group.icon_slot as i32;
            return Rect::new(
                slot % cols * STEP_X,
                (h - (slot / cols + 1) * STEP_Y).max(0),
                STEP_X,
                STEP_Y,
            );
        }
        if self.maximized && self.active() == id {
            return Rect::new(-4, -23, w + 8, h + 27);
        }
        fit(group.frame.unwrap_or_else(|| cascade(id, w, h)), w, h)
    }

    /// Client-relative icon position, useful for input and pixel tests.
    pub fn icon_rect(&self, kind: Kind, w: i32, h: i32) -> Option<Rect> {
        self.stack.iter().rev().find_map(|&id| {
            let group = &self.groups[id];
            if group.minimized {
                return None;
            }
            let item = group
                .items
                .iter()
                .find(|t| t.target == Target::Native(kind))?;
            let (x, y) = group.view(self.window(id, w, h)).origin();
            Some(item.icon().offset(x, y).inset(INSET))
        })
    }

    fn arrange_groups(&mut self, tile: bool, w: i32, h: i32) {
        // USER/MDIWIN.C CascadeChildWindows and TileChildWindows.
        self.maximized = false;
        let mut minimized = 0;
        let mut open = Vec::new();
        for &id in &self.stack {
            if self.groups[id].minimized {
                self.groups[id].icon_slot = minimized;
                minimized += 1;
            } else {
                open.push(id)
            }
        }
        if open.is_empty() {
            return;
        }
        let height = if minimized > 0 { h - STEP_Y } else { h };
        if tile {
            let n = open.len();
            let rows = n.isqrt();
            let cols = n / rows;
            let extra = n % rows;
            let mut ids = open.iter().rev();
            for col in 0..cols {
                let count = rows + usize::from(cols - col <= extra);
                let dx = w / cols as i32;
                let dy = height / count as i32;
                for row in 0..count {
                    let Some(&id) = ids.next() else { break };
                    self.groups[id].frame =
                        Some(Rect::new(col as i32 * dx, row as i32 * dy, dx, dy));
                }
            }
        } else {
            for (i, &id) in open.iter().enumerate() {
                self.groups[id].frame = Some(cascade(i, w, height))
            }
        }
        if self.auto_arrange {
            self.arrange_all(w, h)
        }
    }

    fn arrange_all(&mut self, w: i32, h: i32) {
        for id in 0..self.groups.len() {
            if !self.groups[id].minimized {
                let r = self.window(id, w, h);
                self.groups[id].arrange(r);
            }
        }
    }

    fn child_frame(&self, id: usize, w: i32, h: i32) -> chrome::Frame {
        chrome::Frame {
            child: true,
            menu: false,
            maxed: self.mdi_maximized() && id == self.active(),
            ..chrome::Frame::standard(self.window(id, w, h))
        }
    }

    fn group_at(&self, x: i32, y: i32, w: i32, h: i32) -> Option<usize> {
        self.stack
            .iter()
            .rev()
            .copied()
            .find(|&id| self.window(id, w, h).contains(x, y))
    }

    fn open(&mut self, shift: bool) -> Action {
        let id = self.active();
        if self.groups[id].minimized {
            self.restore(id);
            Action::None
        } else {
            self.groups[id].items.first().map_or(Action::None, |item| {
                // PMCOMMAN.C ExecItem also treats Shift as Run Minimized.
                if shift {
                    item.target.execute(true)
                } else {
                    item.execute()
                }
            })
        }
    }

    fn has_item(&self) -> bool {
        let g = &self.groups[self.active()];
        !g.minimized && !g.items.is_empty()
    }

    fn cycle(&mut self, backward: bool) {
        let n = self.stack.len();
        if n < 2 {
            return;
        }
        if backward {
            self.stack.rotate_left(1)
        } else {
            self.stack.rotate_right(1)
        }
        self.drag = None;
    }

    // PMCOMMAN.C ProgmanCommandProc.
    fn command(&mut self, cmd: &str, w: i32, h: i32) -> Action {
        let id = self.active();
        let r = self.window(id, w, h);
        let group = &self.groups[id];
        self.system_menu = None;
        self.drag = None;
        let form = match cmd {
            "open" => return self.open(false),
            "mdi_restore" => {
                self.maximized = false;
                self.restore(id);
                None
            }
            "mdi_system" => {
                self.show_system(w, h, true);
                None
            }
            "mdi_max" => {
                self.maximized = true;
                self.restore(id);
                None
            }
            "mdi_min" => {
                self.minimize(id);
                None
            }
            "mdi_next" => {
                self.cycle(false);
                None
            }
            "mdi_move" | "mdi_size" => {
                self.keyboard_frame = Some((r, cmd == "mdi_size"));
                None
            }
            "exit" => return Action::Close,
            "new" => Some(Form::Chooser),
            "run" => Some(Form::Run),
            "props" => Some(if self.has_item() {
                Form::Item(false)
            } else {
                Form::Group(false)
            }),
            "delete" if self.has_item() || self.groups.len() > 1 => Some(Form::Delete),
            "move" | "copy" if self.has_item() && (cmd == "copy" || self.groups.len() > 1) => {
                Some(Form::Transfer(cmd == "copy"))
            }
            "more" => Some(Form::Windows),
            "auto" => {
                self.auto_arrange = !self.auto_arrange;
                if self.auto_arrange {
                    self.arrange_all(w, h)
                }
                None
            }
            "minrun" => {
                self.min_on_run = !self.min_on_run;
                None
            }
            "saveopts" => {
                self.save_settings = !self.save_settings;
                None
            }
            "cascade" | "tile" => {
                self.arrange_groups(cmd == "tile", w, h);
                None
            }
            "arrange" => {
                if group.minimized {
                    for (n, g) in self.groups.iter_mut().filter(|g| g.minimized).enumerate() {
                        g.icon_slot = n
                    }
                } else {
                    self.groups[id].arrange(r)
                }
                None
            }
            "help" => return help(),
            "search" => Some(Form::Search),
            "how" => return Action::Message("How to Use Help".into(), HOW_TO.into()),
            "tutorial" => return Action::Message("Windows Tutorial".into(), TUTORIAL.into()),
            "about" => return Action::About,
            "update" => return Action::CheckUpdates,
            other => {
                if let Some(index) = WINDOW_CMDS
                    .iter()
                    .position(|&s| s == other)
                    .filter(|&n| n < self.groups.len())
                {
                    self.restore(index);
                }
                None
            }
        };
        if let Some(form) = form {
            self.dialog = Some(Dialog::new(form, self))
        }
        Action::None
    }

    fn mouse_down(&mut self, x: i32, y: i32, mods: Mods, count: u8, w: i32, h: i32) -> Action {
        self.drag = None;
        let Some(id) = self.group_at(x, y, w, h) else {
            return Action::None;
        };
        let r = self.window(id, w, h);
        self.activate(id);
        if self.groups[id].minimized {
            if count >= 2 && mods.alt {
                return self.command("props", w, h);
            } else if count >= 2 {
                self.restore(id)
            } else {
                self.drag = Some(Drag::Minimized(x, y))
            }
            return Action::None;
        }
        if chrome::system(r).contains(x, y) {
            if count >= 2 {
                self.minimize(id)
            } else {
                self.show_system(w, h, false)
            }
        } else if chrome::minimize(r).contains(x, y) {
            self.minimize(id)
        } else if chrome::maximize(r).contains(x, y)
            || (chrome::caption(r).contains(x, y) && count >= 2)
        {
            self.maximized = !self.maximized;
            if self.auto_arrange {
                self.arrange_all(w, h)
            }
        } else if !chrome::client(r, false).contains(x, y) {
            if !self.maximized {
                let edges = match self.child_frame(id, w, h).hit(x, y) {
                    chrome::Hit::Size(dx, dy) => [dx < 0, dy < 0, dx > 0, dy > 0],
                    _ => [false; 4],
                };
                self.drag = Some(Drag::Frame {
                    base: r,
                    start: (x, y),
                    edges,
                });
            }
        } else {
            let g = &mut self.groups[id];
            let view = g.view(r);
            for axis in 0..2 {
                if let Some(bar) = view.bar(axis)
                    && bar.rect.contains(x, y)
                {
                    if let Some(pos) = bar.press(x, y) {
                        g.scroll[axis] = pos
                    } else {
                        self.drag = Some(Drag::Thumb(bar, bar.offset(x, y)))
                    }
                    return Action::None;
                }
            }
            if let Some(n) = g.hit(view, x, y) {
                g.select(n, r);
                if count >= 2 {
                    return if mods.alt {
                        self.command("props", w, h)
                    } else {
                        self.open(mods.shift)
                    };
                }
                self.drag = Some(Drag::Icon {
                    start: (x, y),
                    at: (x, y),
                    copy: mods.shortcut(),
                });
            } else if count >= 2 && mods.alt {
                self.dialog = Some(Dialog::new(Form::Item(true), self));
            }
        }
        Action::None
    }

    fn mouse_move(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let id = self.active();
        match self.drag {
            Some(Drag::Frame {
                base,
                start: (sx, sy),
                edges,
            }) => {
                let (dx, dy) = (x - sx, y - sy);
                let [l, t, r, b] = edges;
                let moved = if !(l || t || r || b) {
                    base.offset(dx, dy)
                } else {
                    let left = if l {
                        (base.x + dx).clamp(0, (base.right() - 130).max(0))
                    } else {
                        base.x
                    };
                    let top = if t {
                        (base.y + dy).clamp(0, (base.bottom() - 93).max(0))
                    } else {
                        base.y
                    };
                    Rect::new(
                        left,
                        top,
                        base.right() - left + if r { dx } else { 0 },
                        base.bottom() - top + if b { dy } else { 0 },
                    )
                };
                let frame = fit(moved, w, h);
                self.groups[id].frame = Some(frame);
                if self.auto_arrange && (l || t || r || b) {
                    self.groups[id].arrange(frame)
                }
            }
            Some(Drag::Thumb(bar, start)) => {
                self.groups[id].scroll[bar.axis] = bar.drag(bar.offset(x, y) - start)
            }
            Some(Drag::Icon { start, copy, .. }) => {
                self.drag = Some(Drag::Icon {
                    start,
                    at: (x, y),
                    copy,
                })
            }
            _ => {}
        }
    }

    fn mouse_up(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let id = self.active();
        match self.drag.take() {
            Some(Drag::Icon {
                start: (sx, sy),
                copy,
                ..
            }) if moved(sx, sy, x, y) => {
                let Some(to) = self.group_at(x, y, w, h) else {
                    return;
                };
                let frame = self.window(to, w, h);
                let dst = &self.groups[to];
                let view = dst.view(frame);
                // PMGROUP.C DropObject permits the exposed strip of a
                // cascaded group. Choose its next free cell if the mouse
                // is on the frame rather than over the actual icon grid.
                let at = if dst.minimized || !view.area.contains(x, y) {
                    if to == id {
                        return;
                    }
                    None
                } else {
                    let (ox, oy) = view.origin();
                    Some(((x - ox - 18).max(0), (y - oy - 18).max(0)))
                };
                if self.transfer(to, copy, at, w, h) && !self.groups[to].minimized {
                    self.activate(to);
                    self.groups[to].select(0, frame);
                }
            }
            Some(Drag::Minimized(sx, sy)) if moved(sx, sy, x, y) => {
                let cols = (w / STEP_X).max(1);
                let slot =
                    ((h - y).max(0) / STEP_Y * cols + (x / STEP_X).clamp(0, cols - 1)) as usize;
                let old = self.groups[id].icon_slot;
                if let Some(g) = self
                    .groups
                    .iter_mut()
                    .find(|g| g.minimized && g.icon_slot == slot)
                {
                    g.icon_slot = old
                }
                self.groups[id].icon_slot = slot;
            }
            _ => {}
        }
    }

    fn transfer(&mut self, to: usize, copy: bool, at: Option<(i32, i32)>, w: i32, h: i32) -> bool {
        let from = self.active();
        if !self.has_item() || (self.groups[to].items.len() >= 50 && (copy || from != to)) {
            return false;
        }
        let mut entry = if copy {
            self.groups[from].items[0].clone()
        } else {
            self.groups[from].items.remove(0)
        };
        // ComputeIconPosition uses the normal group width when minimized.
        let r = if self.groups[to].minimized {
            fit(
                self.groups[to].frame.unwrap_or_else(|| cascade(to, w, h)),
                w,
                h,
            )
        } else {
            self.window(to, w, h)
        };
        (entry.x, entry.y) = at.unwrap_or_else(|| self.groups[to].vacant(r));
        self.groups[to].items.insert(0, entry);
        if self.auto_arrange {
            self.arrange_all(w, h)
        }
        true
    }
}

fn sizing_cursor(x: i32, y: i32) -> Cursor {
    match (x, y) {
        (0, 0) => Cursor::Move,
        (0, _) => Cursor::SizeNS,
        (_, 0) => Cursor::SizeWE,
        _ if x == y => Cursor::SizeNWSE,
        _ => Cursor::SizeNESW,
    }
}

fn moved(x: i32, y: i32, u: i32, v: i32) -> bool {
    (x - u).abs() > 2 || (y - v).abs() > 2
}

const HOW_TO: &str =
    "Press F1 for instructions. Choose Search for Help on... to find a topic by name.";
const TUTORIAL: &str = concat!(
    "Click the Accessories title bar, then double-click Notepad. ",
    "Drag its title bar to move the window. ",
    "Choose File and Exit to return to Program Manager."
);

fn help() -> Action {
    Action::Message(
        "Program Manager Help".into(),
        concat!(
            "Double-click a group to restore it. Select a program and press Enter to run it. ",
            "Use Ctrl+F6 to switch groups. Choose File, Run to start a program by name."
        )
        .into(),
    )
}

const WINDOW_CMDS: &[&str] = &["group1", "group2", "group3", "group4"];
const WINDOW_NAMES: &[&str] = &["&1 StartUp", "&2 Games", "&3 Accessories", "&4 Main"];
// The update item is a PlausibleOS addition. The Windows Default theme keeps
// the original Help menu, which the reference captures compare.
fn help_menu() -> Vec<Item> {
    let mut items = vec![
        Item::new("&Contents", "help"),
        Item::new("&Search for Help on...", "search"),
        Item::sep(),
        Item::new("&How to Use Help", "how"),
        Item::new("&Windows Tutorial", "tutorial"),
        Item::sep(),
    ];
    if crate::control::brand_active() {
        items.push(Item::new("Check for &Updates...", "update"));
        items.push(Item::new("&About PlausibleOS...", "about"));
    } else {
        items.push(Item::new("&About Program Manager...", "about"));
    }
    items
}

impl App for Manager {
    fn title(&self) -> String {
        // USER/MDIWIN.C SetFrameTitle.
        let label = if crate::control::brand_active() {
            "PlausibleOS  •  Program Manager"
        } else {
            "Program Manager"
        };
        if self.mdi_maximized() {
            format!("{label} - [{}]", self.groups[self.active()].name)
        } else {
            label.into()
        }
    }
    fn placement(&self) -> Option<(Rect, bool)> {
        self.placement
    }

    fn save_placement(&mut self, r: Rect, maximized: bool) {
        if settings::valid_placement(r) {
            self.placement = Some((r, maximized))
        }
    }

    fn startup_items(&self) -> Vec<(Kind, bool)> {
        // PMINIT.C HandleStartupGroup / StartupCmp. Search child windows
        // from top to bottom, ignoring ASCII spaces and case in the title.
        let group = self
            .stack
            .iter()
            .rev()
            .map(|&id| &self.groups[id])
            .find(|g| {
                g.name
                    .bytes()
                    .filter(|&b| b != b' ')
                    .map(|b| b.to_ascii_uppercase())
                    .eq(b"STARTUP".iter().copied())
            });
        group.map_or_else(Vec::new, Group::startup_items)
    }

    fn mdi_maximized(&self) -> bool {
        self.maximized && !self.groups[self.active()].minimized
    }
    fn overlay(&self, c: &mut Canvas, r: Rect, _now: u64) {
        self.paint_merged_controls(c, r)
    }
    fn inactive_title(&self) -> bool {
        self.dialog.is_some()
    }
    fn minimize_on_use(&self) -> bool {
        self.min_on_run
    }
    fn needs_paint(&self) -> bool {
        self.apps_changed
    }
    fn menus(&self) -> Vec<Menu> {
        // PROGMAN.RC PROGMANMENU; WM_INITMENU enables commands according
        // to the type of object that has the focus.
        let t = self.has_item();
        let mut window = vec![
            Item::new("&Cascade\tShift+F5", "cascade"),
            Item::new("&Tile\tShift+F4", "tile"),
            Item::new("&Arrange Icons", "arrange"),
            Item::sep(),
        ];
        let mut other = false;
        for (i, g) in self.groups.iter().enumerate() {
            if let Some(label) = WINDOW_NAMES.get(i).filter(|s| s[3..] == g.name) {
                window.push(Item::new(label, WINDOW_CMDS[i]).checked(self.active() == i));
            } else {
                other = true
            }
        }
        if other {
            window.push(Item::new("&More Windows...", "more"))
        }
        vec![
            (
                "&File",
                vec![
                    Item::new("&New...", "new"),
                    Item::new("&Open\tEnter", "open")
                        .enabled(t || self.groups[self.active()].minimized),
                    Item::new("&Move...\tF7", "move").enabled(t && self.groups.len() > 1),
                    Item::new("&Copy...\tF8", "copy").enabled(t),
                    Item::new("&Delete\tDel", "delete").enabled(t || self.groups.len() > 1),
                    Item::new("&Properties...\tAlt+Enter", "props"),
                    Item::sep(),
                    Item::new("&Run...", "run"),
                    Item::sep(),
                    Item::new(
                        if crate::control::brand_active() {
                            "E&xit PlausibleOS..."
                        } else {
                            "E&xit Windows..."
                        },
                        "exit",
                    ),
                ],
            ),
            (
                "&Options",
                vec![
                    Item::new("&Auto Arrange", "auto").checked(self.auto_arrange),
                    Item::new("&Minimize on Use", "minrun").checked(self.min_on_run),
                    Item::new("&Save Settings on Exit", "saveopts").checked(self.save_settings),
                ],
            ),
            ("&Window", window),
            ("&Help", help_menu()),
        ]
    }

    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        c.push_clip(r);
        if crate::control::brand_wallpaper() {
            let bottom = self
                .stack
                .iter()
                .map(|&id| self.window(id, r.w, r.h).bottom())
                .max()
                .unwrap_or(0);
            crate::brand::workspace(c, r, r.h - bottom);
        } else {
            c.fill(r, sys(5));
        }
        let focused = active && self.dialog.is_none();
        let dragging = match self.drag {
            Some(Drag::Icon {
                start: (x, y),
                at: (u, v),
                copy,
            }) if moved(x, y, u, v) => Some((u, v, copy)),
            _ => None,
        };
        for &id in &self.stack {
            let group = &self.groups[id];
            let win = self.window(id, r.w, r.h).offset(r.x, r.y);
            let on_top = id == self.active();
            if group.minimized {
                let cx = win.x + STEP_X / 2 + INSET;
                icons::group(c, cx - 16, win.y + 2);
                Caption::new(&group.name, cx, win.y + 35).paint(c, 0, 0, focused && on_top);
            } else {
                group.paint(
                    c,
                    win,
                    focused && on_top,
                    self.maximized && on_top,
                    on_top && dragging.is_some_and(|(_, _, copy)| !copy),
                );
            }
        }
        if let Some((x, y, _)) = dragging
            && let Some(t) = self.groups[self.active()].items.first()
        {
            t.icon_target().draw(c, r.x + x - 16, r.y + y - 16);
        }
        self.paint_sysmenu(c, r);
        if let Some(d) = &self.dialog {
            d.paint(c, r, self, now)
        }
        c.pop_clip();
    }

    fn cursor(&self, x: i32, y: i32) -> Cursor {
        let (w, h) = self.client_size;
        if let Some(d) = &self.dialog {
            return d.cursor(x, y, w, h);
        }
        if self.system_menu.is_some() {
            return Cursor::Arrow;
        }
        if self.keyboard_frame.is_some() {
            return Cursor::Move;
        }
        if let Some(Drag::Frame {
            edges: [l, t, r, b],
            ..
        }) = self.drag
        {
            return sizing_cursor(i32::from(r) - i32::from(l), i32::from(b) - i32::from(t));
        }
        if let Some(id) = self.group_at(x, y, w, h)
            && !self.groups[id].minimized
            && let chrome::Hit::Size(dx, dy) = self.child_frame(id, w, h).hit(x, y)
        {
            return sizing_cursor(dx, dy);
        }
        Cursor::Arrow
    }

    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        self.client_size = (w, h);
        if let Some(mut d) = self.dialog.take() {
            let (result, keep) = d.handle(self, e, w, h);
            if keep {
                self.dialog = Some(d)
            }
            return result;
        }
        if self.system_menu.is_some() {
            return self.system_event(&e, w, h);
        }
        if self.drag.is_none() {
            // A change found on one tick is painted before the next.
            self.apps_changed = false;
            self.sync_apps();
        }
        if self.keyboard_frame.is_some() {
            self.keyboard_frame_event(&e, w, h);
            return Action::None;
        }
        let id = self.active();
        let win = self.window(id, w, h);
        // PMGROUP.C CheckHotKey searches every group, in Z order.
        if let Event::Key(k, m) = &e
            && let Some(hotkey) = HotKey::pressed(*k, *m)
        {
            for &gid in self.stack.iter().rev() {
                if let Some(t) = self.groups[gid]
                    .items
                    .iter()
                    .find(|t| t.hotkey == Some(hotkey))
                {
                    return t.execute();
                }
            }
        }
        match e {
            Event::Command(cmd) => return self.command(cmd, w, h),
            Event::Down(x, y, Mouse::Left, m, n) => return self.mouse_down(x, y, m, n, w, h),
            Event::Move(x, y, _) => self.mouse_move(x, y, w, h),
            Event::Up(x, y, Mouse::Left, _) => self.mouse_up(x, y, w, h),
            Event::Blur | Event::Key(Key::Escape, _) => self.drag = None,
            Event::Scroll(x, y, dx, dy, m) => {
                if let Some(which) = self.group_at(x, y, w, h) {
                    let v = self.groups[which].view(self.window(which, w, h));
                    let (dx, dy) = if m.shift || v.max[1] == 0 {
                        (dx + dy, 0)
                    } else {
                        (dx, dy)
                    };
                    for (axis, step) in [dx, dy].into_iter().enumerate() {
                        self.groups[which].scroll[axis] =
                            (v.pos[axis] - step * group::ICON).clamp(0, v.max[axis]);
                    }
                }
            }
            Event::Key(key, m) => match key {
                Key::Char('-') if m.alt => self.show_system(w, h, true),
                Key::Enter if m.alt => return self.command("props", w, h),
                Key::Enter => return self.open(m.shift),
                Key::F(1) => return help(),
                Key::F(4) if m.ctrl => self.minimize(id),
                Key::F(4) if m.shift => self.arrange_groups(true, w, h),
                Key::F(5) if m.shift => self.arrange_groups(false, w, h),
                Key::F(6) | Key::Tab => self.cycle(m.shift),
                Key::F(7) if self.groups.len() > 1 => return self.command("move", w, h),
                Key::F(8) => return self.command("copy", w, h),
                Key::Delete => return self.command("delete", w, h),
                Key::Char('r') if m.shortcut() => return self.command("run", w, h),
                Key::Left | Key::Up | Key::Right | Key::Down => self.groups[id].step(key, win),
                _ => {}
            },
            Event::Text(s) if !self.groups[id].minimized => {
                for ch in s.chars() {
                    self.groups[id].type_select(ch, win)
                }
            }
            _ => {}
        }
        Action::None
    }
}

#[cfg(test)]
mod tests;
