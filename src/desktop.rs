//! USER hosts all applications on one cooperative event thread. Handles in
//! the Z list are checked before dispatch so a modal completion cannot be
//! delivered to a new window which reused the same slot.
use crate::{
    api::*,
    chrome::{Frame, Hit},
    gdi::*,
    kernel::{Handle, HandleTable},
    menu::{self, Popup},
};
use std::path::{Path, PathBuf};
mod window;
use window::{Window, create_app};
mod messages;
mod tasklist;
mod tasks;
mod tracking;
use tracking::Track;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Heading(usize),
    System,
    Child,
}

mod dialogs;
mod documents;
mod saver;
mod updates;
use dialogs::Dialog;
pub use documents::export_pdf;
pub(crate) use documents::is_built_in_type;
use documents::{Continuation, Picker};

#[derive(Debug, Copy, Clone)]
enum Capture {
    Client(Handle),
    Button(Handle, Hit),
    Icon(Handle, Rect, i32, i32),
}
pub struct Desktop {
    profile: Option<PathBuf>,
    stack: i32,
    screen: Canvas,
    windows: HandleTable<Window>,
    z: Vec<Handle>,
    now: u64,
    last_click: Option<(Handle, Mouse, i32, i32, u64, u8)>,
    capture: Option<Capture>,
    mouse: (i32, i32),
    popup: Option<Popup>,
    menu_focus: Option<Focus>,
    tracker: Option<Track>,
    ignore_char: Option<char>,
    dialog: Option<Dialog>,
    file_dialog: Option<(crate::commdlg::FileDialog, HostAction)>,
    picker: Option<(Handle, Picker)>,
    host: Vec<HostAction>,
    printer: bool,
    paste_to: Option<Handle>,
    selected_icon: Option<Handle>,
    task_list: Option<tasklist::TaskList>,
    background_click: Option<(i32, i32, u64)>,
    updates: updates::Updates,
    last_activity: u64,
    saver: Option<saver::ScreenSaver>,
    saver_tick: u64,
}
impl Desktop {
    pub fn new(w: i32, h: i32) -> Self {
        Self::start(w, h, None)
    }
    /// The reference VGA installation has no printer driver. A live Mac
    /// session attaches the PDF printer even when no physical queue exists.
    pub fn attach_printer(&mut self) {
        self.printer = true;
    }

    pub fn asset_error(&mut self, error: String) {
        self.message(
            "Assets".into(),
            format!("The Assets folder was not used. {error}"),
        )
    }

    pub fn print_error(&mut self, error: String) {
        self.message("Print".into(), error)
    }

    pub fn with_profile(w: i32, h: i32) -> Self {
        let profile = crate::platform::settings().map(|dir| dir.join("PROGMAN.INI"));
        if let Some(p) = &profile {
            crate::control::load_settings(p.with_file_name("CONTROL.INI"));
        } else {
            crate::control::use_brand();
        }
        Self::start(w, h, profile)
    }
    /// The host calls this only on ordinary launches, after file-open
    /// arguments have been checked. Headless desktops have no profile.
    pub fn welcome(&mut self) {
        if let Some(dir) = self.profile.as_deref().and_then(Path::parent)
            && crate::platform::fs::create_dir_all(dir).is_ok()
            && crate::platform::fs::create_marker(&dir.join("browser-welcome.seen"))
        {
            self.launch(Kind::Browser);
        }
    }
    /// A headless desktop that keeps its Program Manager layout and installed
    /// apps under `folder`. Integration tests use this in place of the user's
    /// own profile. Colors are stock, as in `new`.
    pub fn with_folder(w: i32, h: i32, folder: &Path) -> Self {
        Self::start(w, h, Some(folder.join("PROGMAN.INI")))
    }
    fn start(w: i32, h: i32, profile: Option<PathBuf>) -> Self {
        let (w, h) = (w.max(640), h.max(480));
        if let Some(p) = &profile {
            crate::apps::attach(p.with_file_name("Apps"));
        }
        let mut windows = HandleTable::default();
        let manager = windows.insert(Window::new(
            Kind::Manager,
            create_app(Kind::Manager, profile.clone()),
            w,
            h,
        ));
        let mut d = Self {
            profile,
            stack: 0,
            screen: Canvas::new(w, h),
            windows,
            z: vec![manager],
            now: 0,
            last_click: None,
            capture: None,
            mouse: (320, 240),
            popup: None,
            menu_focus: None,
            tracker: None,
            ignore_char: None,
            dialog: None,
            file_dialog: None,
            picker: None,
            host: vec![],
            printer: false,
            paste_to: None,
            selected_icon: None,
            task_list: None,
            background_click: None,
            updates: Default::default(),
            last_activity: 0,
            saver: None,
            saver_tick: 0,
        };
        let window = d.win_mut(manager);
        if let Some((normal, maxed)) = window.app.placement() {
            window.normal = normal;
            window.maxed = maxed;
            window.clamp(w, h);
        }
        // PMINIT.C HandleStartupGroup, with WinExec replaced by creation
        // of a registered Rust application. No external commands are run.
        for (kind, minimized) in window.app.startup_items() {
            if kind == Kind::Manager {
                continue;
            }
            let id = d.launch_window(kind, None);
            if minimized {
                d.minimize(id)
            }
        }
        d
    }
    fn win(&self, id: Handle) -> &Window {
        self.windows.get(id).expect("live USER handle")
    }
    fn win_mut(&mut self, id: Handle) -> &mut Window {
        self.windows.get_mut(id).expect("live USER handle")
    }
    fn bounds(&self) -> (i32, i32) {
        (self.screen.w, self.screen.h)
    }
    fn frame(&self, id: Handle) -> Frame {
        self.win(id).frame(self.screen.w, self.screen.h)
    }
    fn active(&self) -> Option<Handle> {
        self.z
            .iter()
            .rev()
            .copied()
            .find(|&i| self.win(i).icon.is_none())
    }
    pub fn active_kind(&self) -> Option<Kind> {
        self.active().map(|id| self.win(id).kind)
    }
    pub fn active_client(&self) -> Option<Rect> {
        self.active().map(|id| self.frame(id).client())
    }
    pub fn active_title(&self) -> Option<String> {
        self.active().map(|id| self.win(id).app.title())
    }
    fn clear_menu(&mut self) {
        self.popup = None;
        self.menu_focus = None
    }
    fn deactivate(&mut self) {
        if let Some(i) = self.active() {
            self.dispatch(i, Event::Blur)
        }
        self.capture = None;
        self.tracker = None;
        self.selected_icon = None;
        self.clear_menu();
    }
    fn activate(&mut self, id: Handle) {
        if self.active() != Some(id) {
            self.deactivate()
        }
        self.z.retain(|&v| v != id);
        self.z.push(id);
        self.win_mut(id).icon = None;
        self.win_mut(id).app.set_iconic(false);
        self.selected_icon = None;
    }
    /// WIN <program> startup, where the shell occupies the first stack slot.
    pub fn standalone(kind: Kind) -> Self {
        let mut d = Self::new(640, 480);
        if kind != Kind::Manager {
            d.minimize(d.z[0]);
            d.stack = 1;
            d.launch(kind);
        }
        d
    }
    pub fn launch(&mut self, kind: Kind) {
        if self.task_list.is_some() || self.dialog.is_some() || self.picker.is_some() {
            return;
        }
        self.launch_window(kind, None);
    }
    fn launch_window(&mut self, kind: Kind, app: Option<Box<dyn App>>) -> Handle {
        if kind == Kind::Webring {
            let id = self.launch_window(Kind::Browser, app);
            self.dispatch(id, Event::Command("ring"));
            return id;
        }
        if app.is_none()
            && !matches!(
                kind,
                Kind::Notepad
                    | Kind::Paint
                    | Kind::Write
                    | Kind::Calendar
                    | Kind::Pif
                    | Kind::Cardfile
                    | Kind::Files
            )
            && let Some(id) = self.z.iter().copied().find(|&id| self.win(id).kind == kind)
        {
            self.activate(id);
            return id;
        }
        self.deactivate();
        let (w, h) = self.bounds();
        let mut win = Window::new(
            kind,
            app.unwrap_or_else(|| create_app(kind, self.profile.clone())),
            w,
            h,
        );
        window::set_tiled_rect(&mut win, &mut self.stack, w, h);
        if let Some((normal, maxed)) = win.app.placement() {
            win.normal = normal;
            win.maxed = maxed
        }
        if let Kind::Game(_) = kind {
            // Games place themselves on a VGA screen. Keep them centered.
            win.normal.x += (w - 640) / 2;
            win.normal.y += (h - 480) / 2;
        }
        win.clamp(w, h);
        let iconic = win.app.iconic();
        let id = self.windows.insert(win);
        self.z.push(id);
        if iconic {
            self.minimize(id)
        }
        id
    }
    #[cfg(all(test, feature = "apps"))]
    pub(crate) fn launch_app(&mut self, kind: Kind, app: Box<dyn App>) {
        self.launch_window(kind, Some(app));
    }
    #[cfg(all(test, feature = "apps"))]
    pub(crate) fn client_of(&self, kind: Kind) -> Option<Rect> {
        let id = self.z.iter().find(|&&id| self.win(id).kind == kind)?;
        Some(self.frame(*id).client())
    }
    /// Open a window next to its launcher. On a VGA desktop the launcher
    /// gives up width, below its usual minimum if it has to. A window that
    /// still does not fit goes in front, against the right edge.
    fn launch_beside(&mut self, id: Handle, kind: Kind) {
        const NARROW: i32 = 340;
        let (w, h) = self.bounds();
        let new = self.launch_window(kind, None);
        let side = self.win(new).normal;
        let first = self.win_mut(id);
        first.maxed = false;
        let room = w - side.w;
        first.min_size.0 = first.min_size.0.min(NARROW);
        first.normal.w = first.normal.w.min(room.max(NARROW));
        first.normal.x = first.normal.x.min((room - first.normal.w).max(0));
        first.clamp(w, h);
        let main = first.normal;
        let win = self.win_mut(new);
        win.normal.x = main.right().min(room.max(0));
        win.normal.y = main.y;
        win.clamp(w, h);
        if main.right() <= win.normal.x {
            self.activate(id);
        }
    }
    // DTPARK.C ParkIcon. Search the bottom row first, skipping slots
    // intersecting already parked icons, including ones moved by dragging.
    fn park(&self, id: Handle) -> Rect {
        let (w, h) = self.bounds();
        let spacing = crate::control::icon_spacing().clamp(36, w);
        let columns = (w / spacing).max(1);
        for i in 0..columns * (h / 72).max(1) {
            let r = Rect::new(
                i % columns * spacing,
                h - 72 * (1 + i / columns),
                spacing,
                72,
            );
            if self.z.iter().all(|&other| {
                other == id
                    || self
                        .win(other)
                        .icon
                        .is_none_or(|o| o.intersect(r).is_empty())
            }) {
                return r;
            }
        }
        Rect::new(0, h - 72, spacing, 72)
    }
    fn minimize(&mut self, id: Handle) {
        self.deactivate();
        self.win_mut(id).icon = Some(self.park(id));
        self.win_mut(id).app.set_iconic(true);
        self.z.retain(|&v| v != id);
        self.z.insert(0, id);
        if self.active().is_none() {
            self.selected_icon = self.z.last().copied()
        }
    }
    fn zoom(&mut self, id: Handle) {
        if self.frame(id).show_max {
            let window = self.win_mut(id);
            window.maxed = !window.maxed;
            window.app.save_placement(window.normal, window.maxed);
        }
    }
    fn switch(&mut self, backwards: bool) {
        if self.z.len() > 1 {
            if backwards {
                // Move the current task to the back. Activating the second
                // entry alone would bounce between just the last two tasks.
                self.deactivate();
                self.z.rotate_right(1);
                self.activate(*self.z.last().unwrap());
            } else {
                self.activate(self.z[0]);
            }
        } else if let Some(id) = self.z.last() {
            self.activate(*id)
        }
    }
    // SetWindowPos(HWND_TOPMOST) affects composition and hit testing,
    // while keyboard focus still belongs to the most recent activation.
    fn paint_order(&self) -> Vec<Handle> {
        let mut order = self.z.clone();
        order.sort_by_key(|&i| self.win(i).icon.is_none() && self.win(i).app.always_on_top());
        order
    }
    fn hit(&self, x: i32, y: i32) -> Option<Handle> {
        self.paint_order().into_iter().rev().find(|&i| {
            let win = self.win(i);
            win.icon.unwrap_or_else(|| self.frame(i).r).contains(x, y)
        })
    }
    pub fn cursor(&self, x: i32, y: i32) -> Cursor {
        if let Some(t) = self.tracker {
            return t.cursor();
        }
        if let Some((d, _)) = &self.file_dialog {
            return d.cursor(x, y);
        }
        if self.task_list.as_ref().is_some_and(|t| t.keyboard_move()) {
            return Cursor::Hidden;
        }
        if self.task_list.is_some() || self.dialog.is_some() || self.popup.is_some() {
            return Cursor::Arrow;
        }
        let Some(i) = self.hit(x, y) else {
            return Cursor::Arrow;
        };
        let win = self.win(i);
        if win.icon.is_some() {
            return Cursor::Arrow;
        }
        let frame = self.frame(i);
        let client = frame.client();
        match frame.hit(x, y) {
            Hit::Size(0, _) => Cursor::SizeNS,
            Hit::Size(_, 0) => Cursor::SizeWE,
            Hit::Size(a, b) if a == b => Cursor::SizeNWSE,
            Hit::Size(_, _) => Cursor::SizeNESW,
            Hit::Client => win.app.cursor(x - client.x, y - client.y),
            _ => Cursor::Arrow,
        }
    }
    pub fn render(&mut self) -> &Canvas {
        let top = self.active();
        let (w, h) = self.bounds();
        let order = self.paint_order();
        let c = &mut self.screen;
        c.theming = crate::control::brand_active();
        if crate::control::brand_wallpaper() {
            crate::brand::desktop(c, top.is_some());
        } else {
            crate::control::paint_desktop(c);
            c.preserve_rgb(Rect::new(0, 0, w, h));
        }
        for id in order {
            let win = self.windows.get(id).unwrap();
            if let Some(slot) = win.icon {
                win.draw_icon(c, slot, self.selected_icon == Some(id));
                continue;
            }
            let f = win.frame(w, h);
            if win.app.overlay_only() {
                win.app.overlay(c, f.client(), self.now);
                continue;
            }
            let active = Some(id) == top
                && self.dialog.is_none()
                && self.task_list.is_none()
                && self.picker.is_none()
                && !win.app.inactive_title();
            let pressed = if let Some(Capture::Button(i, b)) = self.capture
                && i == id
                && f.hit(self.mouse.0, self.mouse.1) == b
            {
                Some(b)
            } else {
                None
            };
            c.push_clip(f.r);
            f.draw(c, &win.app.title(), active, pressed);
            if f.menu {
                let selected = if active && let Some(Focus::Heading(i)) = self.menu_focus {
                    Some(i)
                } else {
                    None
                };
                menu::bar(c, win.bar(f), &win.app.menus(), win.aligned(), selected)
            }
            let client = f.client();
            c.push_clip(client);
            c.fill(client, WHITE);
            win.app.draw(c, client, active, self.now);
            c.pop_clip();
            c.pop_clip();
            win.app.overlay(c, client, self.now);
        }
        if self.menu_focus == Some(Focus::System)
            && self.selected_icon.is_none()
            && let Some(id) = top
        {
            let r = self
                .windows
                .get(id)
                .unwrap()
                .frame(w, h)
                .control(Hit::System);
            c.pat_blt(Rect::new(r.x, r.y, 18, 18), BLACK, Rop3::DSTINVERT);
        }
        if let Some(p) = &self.popup {
            p.draw(c)
        }
        if let Some(t) = &self.tracker {
            t.draw(c)
        }
        if let Some(t) = &self.task_list {
            t.draw(c)
        }
        if let Some(d) = &self.dialog {
            d.draw(c)
        }
        if let Some((d, _)) = &self.file_dialog {
            d.draw(c)
        }
        if c.theming {
            for color in &mut c.pixels {
                *color = crate::control::brand_color(*color);
            }
            c.theming = false;
        }
        if let Some(s) = &self.saver {
            s.draw(c);
        }
        c
    }
    fn dispatch(&mut self, id: Handle, event: Event) {
        if self.windows.get(id).is_none() {
            return;
        }
        let r = self.frame(id).client();
        let tick = matches!(event, Event::Tick(_));
        let action = self.win_mut(id).app.event(event, r.w, r.h);
        self.handle_action(id, action, r, tick)
    }
    fn handle_action(&mut self, id: Handle, action: Action, r: Rect, tick: bool) {
        match action {
            Action::None => {}
            Action::Launch(k) | Action::LaunchMinimized(k) => {
                let minimize = matches!(action, Action::LaunchMinimized(_));
                if !minimize && self.win(id).app.minimize_on_use() {
                    self.minimize(id)
                }
                let new_id = self.launch_window(k, None);
                if minimize {
                    self.minimize(new_id)
                }
            }
            Action::LaunchBeside(kind) => self.launch_beside(id, kind),
            Action::ResizeClient(width, height) => {
                let (w, h) = self.bounds();
                let win = self.win_mut(id);
                win.normal.w += width - r.w;
                win.normal.h += height - r.h;
                win.clamp(w, h);
            }
            Action::CopyBitmap(c) => self.host.push(HostAction::SetClipboardBitmap(c)),
            Action::PasteBitmap => {
                self.paste_to = Some(id);
                self.host.push(HostAction::GetClipboardBitmap)
            }
            Action::Paste => {
                self.paste_to = Some(id);
                self.host.push(HostAction::GetClipboard)
            }
            Action::Copy(text) => {
                crate::paint::clear_clipboard();
                self.host.push(HostAction::SetClipboard(text))
            }
            Action::About => self.about(self.win(id).app.title()),
            Action::CheckUpdates => self.check_updates(),
            Action::PreviewSaver(kind) => {
                if kind != crate::control::Saver::None {
                    let (w, h) = self.bounds();
                    self.saver = Some(saver::ScreenSaver::new(kind, w, h, saver::DEFAULT_SEED));
                    self.saver_tick = self.now;
                    self.host.push(HostAction::Redraw);
                }
            }
            Action::Message(title, text) => {
                if tick
                    && self.win(id).kind == Kind::Calendar
                    && self.win(id).app.audible()
                    && crate::control::sound_enabled()
                {
                    self.host.push(HostAction::Beep)
                }
                self.message(title, text)
            }
            Action::Close => self.close(id),
            Action::New => self.before(id, Continuation::New),
            Action::Open => self.before(id, Continuation::Open),
            Action::Save | Action::SaveAs => {
                self.save(id, matches!(action, Action::SaveAs), Continuation::Nothing)
            }
            Action::Browse(address) => {
                if !tick
                    && self.active() == Some(id)
                    && self.win(id).kind == Kind::Browser
                    && let Some(url) = crate::browser::external_url(&address)
                {
                    self.host.push(HostAction::Browse(url));
                }
            }
            Action::OpenFile(path) => self.open_path(path),
            Action::LaunchFile(kind, path) => self.open_with(path, Some(kind), false),
            Action::LaunchFileMinimized(kind, path) => self.open_with(path, Some(kind), true),
            Action::Export(op, name) => {
                self.picker = Some((id, Picker::Export(op)));
                self.ask_file(HostAction::Save(
                    name,
                    if op == "paint_palette" {
                        vec!["pal"]
                    } else {
                        vec![]
                    },
                ))
            }
            Action::Import(op) => self.choose_file(id, Picker::Import(op)),
        }
    }
}

#[cfg(test)]
mod tests;
