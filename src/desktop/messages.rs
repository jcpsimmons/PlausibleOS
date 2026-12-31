//! Typed counterparts of USER's menu and nonclient message loops.
//! A mouse capture belongs to the original handle until up or cancel,
//! even if the pointer leaves the client or changes the active window.
use super::*;
use crate::sound::{self, Cue};
/// The Mac sends a key and optionally its printable counterpart. Swallow
/// only a matching accelerator, never a subsequent IME composition.
fn paired_char(key: Key, m: Mods) -> Option<char> {
    if m.shortcut() || m.alt {
        return None;
    }
    match key {
        Key::Char(ch) => Some(ch),
        Key::Space => Some(' '),
        _ => None,
    }
}
/// What is on screen, to tell what an input sounded like.
struct Sights {
    asking: Option<Cue>,
    ringing: bool,
    picking: bool,
    windows: usize,
    icons: usize,
    maxed: usize,
    menu: Option<(Option<usize>, i32)>,
    item: Option<usize>,
    game: bool,
    active: Option<Handle>,
}
impl Sights {
    /// One sound at most, for the largest change.
    fn since(self, old: Self, click: bool) -> Option<Cue> {
        if self.asking != old.asking {
            return if self.ringing {
                None
            } else {
                self.asking.or(Some(Cue::Press))
            };
        }
        Some(if self.windows != old.windows {
            if self.windows > old.windows {
                Cue::Open
            } else {
                Cue::Close
            }
        } else if self.icons != old.icons {
            if self.icons > old.icons {
                Cue::Minimize
            } else {
                Cue::Restore
            }
        } else if self.maxed != old.maxed {
            if self.maxed > old.maxed {
                Cue::Restore
            } else {
                Cue::Minimize
            }
        } else if self.picking != old.picking {
            if self.picking { Cue::Open } else { Cue::Press }
        } else if self.active != old.active {
            Cue::Switch
        } else if self.menu.is_some() && self.menu != old.menu {
            Cue::Menu
        } else if self.menu.is_some() && self.item != old.item {
            Cue::Tick
        } else if old.menu.is_some() && self.menu.is_none() {
            Cue::Select
        } else if click && !self.game && self.menu.is_none() {
            Cue::Tap
        } else {
            return None;
        })
    }
}
impl Desktop {
    pub fn event(&mut self, input: Input) -> Vec<HostAction> {
        let mut input = input;
        if crate::control::swap_mouse_buttons()
            && let Input::Down(_, _, b, _) | Input::Up(_, _, b, _) = &mut input
        {
            *b = match *b {
                Mouse::Left => Mouse::Right,
                Mouse::Right => Mouse::Left,
                Mouse::Middle => Mouse::Middle,
            };
        }
        if self.saver.is_some() {
            match input {
                Input::Tick(ms) => {
                    let old = self.now;
                    self.now = ms;
                    let dt = ms.saturating_sub(self.saver_tick).min(100);
                    self.saver_tick = ms;
                    if let Some(s) = &mut self.saver {
                        s.step(dt);
                    }
                    if old / 40 != ms / 40 {
                        self.host.push(HostAction::Redraw);
                    }
                    return std::mem::take(&mut self.host);
                }
                Input::Resize(w, h) => {
                    let (w, h) = (w.max(640), h.max(480));
                    self.resize(w, h);
                    if let Some(s) = &mut self.saver {
                        s.resize(w, h);
                    }
                    return std::mem::take(&mut self.host);
                }
                Input::Quit => {
                    self.saver = None;
                }
                Input::Move(x, y, _) => {
                    if (x - self.mouse.0).abs() + (y - self.mouse.1).abs() >= 4 {
                        self.saver = None;
                        self.mouse = (x, y);
                        self.last_activity = self.now;
                        self.host.push(HostAction::Redraw);
                    }
                    return std::mem::take(&mut self.host);
                }
                Input::Key(k, m) => {
                    self.saver = None;
                    self.ignore_char = paired_char(k, m);
                    self.last_activity = self.now;
                    self.host.push(HostAction::Redraw);
                    return std::mem::take(&mut self.host);
                }
                Input::Down(..) | Input::Text(..) | Input::Scroll(..) => {
                    self.saver = None;
                    self.last_activity = self.now;
                    self.host.push(HostAction::Redraw);
                    return std::mem::take(&mut self.host);
                }
                Input::KeyUp(..) | Input::Up(..) | Input::Blur => {
                    return std::mem::take(&mut self.host);
                }
                _ => {
                    self.saver = None;
                    self.last_activity = self.now;
                }
            }
        } else if matches!(
            input,
            Input::Key(..)
                | Input::Text(..)
                | Input::Down(..)
                | Input::Up(..)
                | Input::Scroll(..)
                | Input::Drop(..)
        ) || matches!(input, Input::Move(x, y, _) if (x, y) != self.mouse)
        {
            self.last_activity = self.now;
        }
        let click = matches!(input, Input::Down(..));
        let before = self.sights();
        self.route(input);
        if let Some(cue) = self.sights().since(before, click) {
            sound::play(cue);
        }
        std::mem::take(&mut self.host)
    }
    fn sights(&self) -> Sights {
        let active = self.active();
        Sights {
            asking: self.dialog.as_ref().map(Dialog::cue),
            // An alarm already rings the Mac's own bell.
            ringing: self.host.iter().any(|a| matches!(a, HostAction::Beep)),
            picking: self.file_dialog.is_some() || self.task_list.is_some(),
            windows: self.z.len(),
            icons: self
                .z
                .iter()
                .filter(|&&id| self.win(id).icon.is_some())
                .count(),
            maxed: self.z.iter().filter(|&&id| self.win(id).maxed).count(),
            menu: self.popup.as_ref().map(|p| (p.menu, p.r.x)),
            item: self.popup.as_ref().and_then(|p| p.selected),
            game: active.is_some_and(|id| matches!(self.win(id).kind, Kind::Game(_))),
            active,
        }
    }
    fn route(&mut self, input: Input) {
        match input {
            Input::KeyUp(key, m) => {
                if let Some(id) = self.active() {
                    let client = self.frame(id).client();
                    let action = self.win_mut(id).app.key_up(key, m, client.w, client.h);
                    self.handle_action(id, action, client, false);
                }
                return;
            }
            Input::Opened(path) => return self.picker_response(path, false),
            Input::Saved(path) => return self.picker_response(path, true),
            Input::Resize(w, h) => return self.resize(w.max(640), h.max(480)),
            Input::Tick(ms) => {
                let old = self.now;
                self.now = ms;
                let mut redraw = false;
                if self.task_list.is_some() {
                    self.task_input(&input);
                    redraw |= self.task_list.as_ref().is_some_and(|t| t.repeating())
                        && old / 50 != ms / 50
                }
                if self.file_dialog.is_some() {
                    self.dialog_input(&input);
                    redraw = old / 500 != ms / 500
                }
                for id in self.z.clone() {
                    if self.windows.get(id).is_none() {
                        continue;
                    }
                    let kind = self.win(id).kind;
                    // These can raise a message box, which must not replace
                    // a dialog that is waiting for an answer.
                    if matches!(
                        kind,
                        Kind::Calendar | Kind::Terminal | Kind::Shareware | Kind::App(_)
                    ) && (self.picker.is_some()
                        || self.dialog.is_some()
                        || self.task_list.is_some())
                    {
                        continue;
                    }
                    if self.win(id).icon.is_none()
                        || matches!(
                            self.win(id).kind,
                            Kind::Calendar
                                | Kind::MediaPlayer
                                | Kind::SoundRecorder
                                | Kind::Pi
                                | Kind::Browser
                                | Kind::Shareware
                                | Kind::Terminal
                        )
                    {
                        self.dispatch(id, Event::Tick(ms));
                        redraw |= match kind {
                            Kind::Pi | Kind::Browser => {
                                self.win(id).icon.is_none() && old / 200 != ms / 200
                            }
                            Kind::Clock | Kind::Calendar => old / 1000 != ms / 1000,
                            Kind::Files | Kind::MediaPlayer | Kind::SoundRecorder => {
                                old / 200 != ms / 200
                            }
                            Kind::App(_) | Kind::Manager | Kind::Terminal | Kind::Shareware
                                if self.win(id).app.needs_paint() =>
                            {
                                true
                            }
                            Kind::Game(_) if self.win(id).app.animating() => old / 40 != ms / 40,
                            _ => self.active() == Some(id) && old / 500 != ms / 500,
                        }
                    }
                }
                redraw |= self.poll_updates();
                if self.saver.is_none()
                    && self.dialog.is_none()
                    && self.file_dialog.is_none()
                    && self.tracker.is_none()
                    && self.picker.is_none()
                {
                    let (kind, delay) = crate::control::screen_saver();
                    if kind != crate::control::Saver::None
                        && ms.saturating_sub(self.last_activity) >= delay
                    {
                        let (w, h) = self.bounds();
                        self.saver = Some(saver::ScreenSaver::new(kind, w, h, saver::DEFAULT_SEED));
                        self.saver_tick = ms;
                        redraw = true;
                    }
                }
                if redraw {
                    self.host.push(HostAction::Redraw)
                }
                return;
            }
            Input::Move(x, y, _) | Input::Down(x, y, ..) | Input::Up(x, y, ..) => {
                self.mouse = (x, y)
            }
            Input::Blur => {
                self.ignore_char = None;
                self.task_list = None;
                if self.dialog.is_some() {
                    self.modal(&input)
                }
                if self.file_dialog.is_some() {
                    self.dialog_input(&input)
                }
                self.deactivate();
                self.last_click = None;
                return;
            }
            _ => {}
        }
        if let Some(ch) = self.ignore_char.take()
            && let Input::Text(s) = &input
            && s.chars()
                .map(|c| c.to_ascii_lowercase())
                .eq([ch.to_ascii_lowercase()])
        {
            return;
        }
        let paired = if let Input::Key(k, m) = input {
            paired_char(k, m)
        } else {
            None
        };
        if self.task_list.is_some() {
            self.ignore_char = paired;
            return self.task_input(&input);
        }
        if self.tracker.is_some() && !matches!(input, Input::Quit) {
            return self.track_input(&input);
        }
        if self.file_dialog.is_some() {
            self.dialog_input(&input);
            if self.file_dialog.is_none() {
                self.ignore_char = paired;
            }
            return;
        }
        if self.picker.is_some() {
            return;
        }
        if self.dialog.is_some() {
            self.ignore_char = paired;
            return self.modal(&input);
        }
        match input {
            Input::Quit => {
                self.deactivate();
                self.quit()
            }
            Input::About => self.about("Program Manager".into()),
            Input::CheckUpdates => self.check_updates(),
            Input::Drop(p) => self.open_path(p),
            Input::PasteBitmap(c) => {
                if let Some(id) = self.paste_to.take() {
                    self.dispatch(id, Event::PasteBitmap(c))
                }
            }
            Input::Paste(s) => {
                if let Some(id) = self.paste_to.take() {
                    self.dispatch(id, Event::Paste(s))
                }
            }
            Input::Text(s) => {
                if self.popup.is_none()
                    && let Some(id) = self.active()
                {
                    self.dispatch(id, Event::Text(s))
                }
            }
            Input::Key(key, m) => self.key(key, m),
            Input::Move(x, y, m) => self.motion(x, y, m),
            Input::Down(x, y, b, m) => self.down(x, y, b, m),
            Input::Up(x, y, b, m) => self.up(x, y, b, m),
            Input::Scroll(x, y, dx, dy, m) => {
                if let Some(id) = self.active()
                    && self.popup.is_none()
                {
                    let r = self.frame(id).client();
                    if r.contains(x, y) {
                        self.dispatch(id, Event::Scroll(x - r.x, y - r.y, dx, dy, m))
                    }
                }
            }
            _ => {}
        }
    }
    fn resize(&mut self, w: i32, h: i32) {
        self.deactivate();
        self.screen = Canvas::new(w, h);
        if let Some(d) = &mut self.dialog {
            d.recenter(w, h)
        }
        if let Some(t) = &mut self.task_list {
            t.recenter(w, h)
        }
        if self.file_dialog.is_some() {
            self.dialog_input(&Input::Resize(w, h))
        }
        for id in self.z.clone() {
            self.win_mut(id).clamp(w, h);
            if self.win(id).icon.is_some() {
                self.win_mut(id).icon = Some(self.park(id))
            }
        }
    }
    fn heading(&self, id: Handle, x: i32, y: i32) -> Option<usize> {
        let win = self.win(id);
        let r = win.bar(self.frame(id));
        if !r.contains(x, y) {
            return None;
        }
        let menus = win.app.menus();
        menu::headings(r, &menus, win.aligned())
            .iter()
            .position(|r| r.contains(x, y))
    }
    fn init_menu(&mut self, id: Handle) {
        if self.menu_focus.is_none() && self.win(id).kind == Kind::Paint {
            self.dispatch(id, Event::Command("menu_enter"));
        }
    }
    fn open_menu(&mut self, id: Handle, i: usize, key: bool) {
        self.init_menu(id);
        let win = self.win(id);
        let menus = win.app.menus();
        let Some((title, items)) = menus.get(i) else {
            return;
        };
        if !menu::enabled(title, items) {
            if key {
                self.clear_menu();
            }
            return;
        }
        let r = win.bar(self.frame(id));
        let mut bar = menu::headings(r, &menus, win.aligned())[i];
        bar.h += 1;
        let mut items = items.clone();
        if self.has_printer(id) {
            for item in &mut items {
                match item.command {
                    "print" => {
                        item.enabled = true;
                        item.command = "@print";
                    }
                    "printsetup" | "print_setup" => item.command = "@print_setup",
                    _ => {}
                }
            }
        }
        // HELP_INDEX, HELP_PARTIALKEY and HELP_HELPONHELP are common to
        // the Win16 programs, even where their local resource IDs differ.
        // Installed apps answer for their own Help menu.
        if !matches!(win.kind, Kind::Help | Kind::App(_)) && menu::plain(title) == "Help" {
            for item in &mut items {
                match item
                    .label
                    .split('\t')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "&contents" => item.command = "@help",
                    "&search for help on..." => item.command = "@search_help",
                    "&how to use help" => item.command = "@use_help",
                    _ => continue,
                }
                item.enabled = true;
            }
        }
        self.popup = Some(Popup::new(
            Some(i),
            bar,
            items,
            self.screen.w,
            self.screen.h,
            key,
        ));
        self.menu_focus = Some(Focus::Heading(i));
        self.capture = None;
    }
    // USER.RC Menu 1, with the current WS_MINIMIZE/WS_MAXIMIZE state.
    fn system_menu(&mut self, id: Handle, key: bool) {
        let f = self.frame(id);
        let icon = self.win(id).icon;
        let min = icon.is_some();
        let mut items = vec![
            Item::new("&Restore", "@restore").enabled(f.maxed || min),
            Item::new("&Move", "@move").enabled(!f.maxed || min),
            Item::new("&Size", "@size").enabled(!min && !f.maxed && f.thick),
            Item::new("Mi&nimize", "@min").enabled(f.show_min && !min),
            Item::new("Ma&ximize", "@max").enabled(f.show_max && (min || !f.maxed)),
            Item::sep(),
            Item::new("&Close\tAlt+F4", "@close"),
            Item::sep(),
            Item::new("S&witch To...\tCtrl+Esc", "@switch"),
        ];
        if self.win(id).kind == Kind::Clock {
            items.extend([
                Item::sep(),
                Item::new("Always on &Top", "clock_topmost")
                    .checked(self.win(id).app.always_on_top()),
            ]);
        }
        let mut popup = Popup::new(
            None,
            f.control(Hit::System),
            items,
            self.screen.w,
            self.screen.h,
            key,
        );
        if let Some(slot) = icon {
            popup.r.x = (slot.x + slot.w / 2 - 15).clamp(0, self.screen.w - popup.r.w);
            popup.r.y = if slot.y >= popup.r.h {
                slot.y - popup.r.h
            } else {
                (slot.y + 34).min(self.screen.h - popup.r.h)
            };
        }
        self.popup = Some(popup);
        self.menu_focus = Some(Focus::System);
        self.capture = None;
    }
    fn open_focus(&mut self, id: Handle) {
        match self.menu_focus {
            Some(Focus::System) => self.system_menu(id, true),
            Some(Focus::Child) => {
                self.clear_menu();
                self.dispatch(id, Event::Command("mdi_system"))
            }
            Some(Focus::Heading(i)) => self.open_menu(id, i, true),
            None => {}
        }
    }
    fn help(&mut self, caller: Handle, command: &'static str) {
        let kind = match self.win(caller).kind {
            Kind::Readme => Kind::Write,
            Kind::Clock | Kind::Prompt => Kind::Help,
            k => k,
        };
        self.clear_menu();
        // Native additions have their own instructions outside the WinHelp archive.
        if matches!(
            kind,
            Kind::Pi | Kind::Browser | Kind::Shareware | Kind::App(_)
        ) && command == "contents"
        {
            self.dispatch(caller, Event::Command("help"));
            return;
        }
        let target = if command == "use_help" {
            Kind::Help
        } else {
            kind
        };
        let existing = self
            .z
            .iter()
            .copied()
            .find(|&id| self.win(id).help_for == Some(target));
        let id = if let Some(id) = existing {
            self.activate(id);
            id
        } else {
            let id = self.launch_window(Kind::Help, Some(Box::new(crate::help::Help::new(target))));
            self.win_mut(id).help_for = Some(target);
            id
        };
        if command == "search" || existing.is_some() {
            self.dispatch(
                id,
                Event::Command(if command == "search" {
                    "search"
                } else {
                    "contents"
                }),
            );
        }
    }
    fn has_printer(&self, id: Handle) -> bool {
        self.printer
            && matches!(
                self.win(id).kind,
                Kind::Notepad | Kind::Paint | Kind::Write | Kind::Readme | Kind::Help
            )
    }

    fn print_document(&mut self, id: Handle) {
        match self
            .win(id)
            .app
            .print_job()
            .and_then(crate::printing::PrintJob::finish)
        {
            Ok(document) => self.host.push(HostAction::Print(document)),
            Err(e) => self.print_error(e),
        }
    }

    fn choose(&mut self, id: Handle) {
        if let Some(command) = self.popup.as_ref().and_then(Popup::command) {
            self.clear_menu();
            match command {
                "@min" => self.minimize(id),
                "@restore" if self.win(id).icon.is_some() => self.activate(id),
                "@restore" => self.zoom(id),
                "@max" => {
                    self.activate(id);
                    if !self.win(id).maxed {
                        self.zoom(id)
                    }
                }
                "@move" => self.track(id, Hit::Caption, None),
                "@size" => self.track(id, Hit::Size(0, 0), None),
                "@close" => self.close(id),
                "@switch" => self.show_tasks(None),
                "@print" => self.print_document(id),
                "@print_setup" => self.host.push(HostAction::PrintSetup),
                "@help" => self.help(id, "contents"),
                "@search_help" => self.help(id, "search"),
                "@use_help" => self.help(id, "use_help"),
                _ => self.dispatch(id, Event::Command(command)),
            }
        }
    }
    // MNKEY.C MenuKeyFilter and MKF_FindMenuChar. Suppress the paired
    // character only for keystrokes consumed by this modal menu loop.
    fn key(&mut self, k: Key, m: Mods) {
        if let Some(id) = self.active()
            && self.win(id).app.inactive_title()
        {
            self.dispatch(id, Event::Key(k, m));
            return;
        }
        if m.ctrl && k == Key::Escape {
            return self.show_tasks(None);
        }
        if (m.alt && !m.ctrl && k == Key::Tab) || (m.cmd && k == Key::Char('`')) {
            self.switch(m.shift);
            return;
        }
        if let Some(id) = self.selected_icon
            && k == Key::Enter
            && self.menu_focus.is_none()
        {
            self.activate(id);
            return;
        }
        let Some(id) = self.selected_icon.or_else(|| self.active()) else {
            if k == Key::Enter
                && let Some(id) = self.z.last()
            {
                self.activate(*id)
            }
            return;
        };
        if (m.alt && !m.ctrl && k == Key::F(4)) || (m.cmd && k == Key::Char('w')) {
            self.clear_menu();
            self.close(id);
            return;
        }
        if k == Key::F(1)
            && !m.shortcut()
            && self.win(id).kind != Kind::Help
            && self.win(id).icon.is_none()
        {
            return self.help(id, "contents");
        }
        if m.cmd && k == Key::Char('m') {
            self.minimize(id);
            return;
        }
        if m.alt && k == Key::Space {
            self.system_menu(id, true);
            return;
        }
        let icon = self.win(id).icon.is_some();
        let menus = if icon {
            vec![]
        } else {
            self.win(id).app.menus()
        };
        // Keep Win16 Ctrl+P (View Picture in Paintbrush) separate from
        // the Mac shortcut. Disabled File menus expose no print command.
        if m.cmd
            && !m.shift
            && !m.alt
            && !m.ctrl
            && k == Key::Char('p')
            && self.capture.is_none()
            && self.has_printer(id)
            && menus
                .iter()
                .flat_map(|(_, items)| items)
                .any(|i| i.command == "print")
        {
            self.clear_menu();
            return self.print_document(id);
        }
        if m.alt
            && !m.ctrl
            && let Key::Char(ch) = k
            && let Some(i) = menus
                .iter()
                .position(|(s, _)| menu::mnemonic(s) == Some(ch))
        {
            self.open_menu(id, i, true);
            return;
        }
        if k == Key::F(10) {
            if !icon {
                self.init_menu(id);
            }
            if self.menu_focus.is_some() {
                self.clear_menu()
            } else {
                self.menu_focus = Some(if menus.is_empty() {
                    Focus::System
                } else {
                    Focus::Heading(0)
                })
            }
            return;
        }
        if self.popup.is_some() || self.menu_focus.is_some() {
            self.ignore_char = paired_char(k, m);
            match k {
                Key::Escape => self.clear_menu(),
                Key::Left | Key::Right if !menus.is_empty() => {
                    let mut order = vec![Focus::System];
                    if matches!(self.win(id).kind, Kind::Manager | Kind::Files) {
                        order.push(Focus::Child)
                    }
                    for (i, (s, items)) in menus.iter().enumerate() {
                        if menu::enabled(s, items) {
                            order.push(Focus::Heading(i))
                        }
                    }
                    let current = order
                        .iter()
                        .position(|&v| Some(v) == self.menu_focus)
                        .unwrap_or(0);
                    let n = order.len();
                    self.menu_focus =
                        Some(order[(current + if k == Key::Right { 1 } else { n - 1 }) % n]);
                    if self.popup.take().is_some() {
                        self.open_focus(id)
                    }
                }
                Key::Up | Key::Down | Key::Enter => {
                    if self.popup.is_none() {
                        self.open_focus(id)
                    } else if k == Key::Enter {
                        self.choose(id)
                    } else if let Some(p) = self.popup.as_mut() {
                        p.navigate(if k == Key::Down { 1 } else { -1 })
                    }
                }
                Key::Char(ch) => {
                    if let Some(p) = &mut self.popup {
                        if let Some(i) = p
                            .items
                            .iter()
                            .position(|it| menu::mnemonic(it.label) == Some(ch))
                        {
                            p.selected = Some(i);
                            self.choose(id)
                        }
                    } else if let Some(i) = menus
                        .iter()
                        .position(|(s, _)| menu::mnemonic(s) == Some(ch))
                    {
                        self.open_menu(id, i, true)
                    }
                }
                _ => {}
            }
            return;
        }
        if k == Key::Escape {
            self.capture = None;
        }
        self.dispatch(id, Event::Key(k, m))
    }
    fn clicks(&mut self, id: Handle, b: Mouse, x: i32, y: i32) -> u8 {
        let mut count = 1;
        if let Some((old, btn, px, py, t, n)) = self.last_click
            && id == old
            && b == btn
            && x.abs_diff(px) < 4
            && y.abs_diff(py) < 4
            && self.now.saturating_sub(t) <= crate::control::double_click_ms()
        {
            count = if n >= 3 { 1 } else { n + 1 };
        }
        self.last_click = Some((id, b, x, y, self.now, count));
        count
    }
    fn down(&mut self, x: i32, y: i32, b: Mouse, m: Mods) {
        if let Some(p) = &mut self.popup
            && p.r.contains(x, y)
        {
            p.hover(x, y);
            return;
        }
        let old_popup = self.popup.is_some();
        self.clear_menu();
        if let Some(id) = self.active()
            && (self.win(id).app.inactive_title() || {
                let cl = self.frame(id).client();
                self.win(id).app.overlay_hit(x - cl.x, y - cl.y)
            })
        {
            return self.client_down(id, x, y, b, m);
        }
        let Some(id) = self.hit(x, y) else {
            self.selected_icon = None;
            if b == Mouse::Left {
                if let Some((px, py, then)) = self.background_click.take()
                    && px.abs_diff(x) < 4
                    && py.abs_diff(y) < 4
                    && self.now.saturating_sub(then) <= crate::control::double_click_ms()
                {
                    self.show_tasks(Some((x, y)))
                } else {
                    self.background_click = Some((x, y, self.now))
                }
            }
            return;
        };
        self.background_click = None;
        if let Some(slot) = self.win(id).icon {
            if self.clicks(id, b, x, y) == 2 {
                self.activate(id)
            } else {
                self.selected_icon = Some(id);
                self.capture = Some(Capture::Icon(id, slot, x, y))
            }
            return;
        }
        if self.active() != Some(id) || self.selected_icon.is_some() {
            self.activate(id)
        }
        let f = self.frame(id);
        let hit = f.hit(x, y);
        if old_popup && !matches!(hit, Hit::Menu | Hit::System) {
            return;
        }
        if b == Mouse::Right && hit == Hit::Caption {
            self.system_menu(id, false);
            return;
        }
        match hit {
            Hit::System if b == Mouse::Left => {
                if self.clicks(id, b, x, y) == 2 {
                    self.close(id)
                } else {
                    self.system_menu(id, false)
                }
            }
            Hit::Min | Hit::Max if b == Mouse::Left => {
                self.capture = Some(Capture::Button(id, hit))
            }
            Hit::Caption | Hit::Size(_, _) if b == Mouse::Left => {
                if hit == Hit::Caption && self.clicks(id, b, x, y) == 2 {
                    self.zoom(id)
                } else if !f.maxed {
                    self.track(id, hit, Some((x, y)))
                }
            }
            Hit::Menu if b == Mouse::Left => {
                if self.win(id).app.mdi_maximized() {
                    if x < f.menubar().x + 19 {
                        return self.dispatch(id, Event::Command("mdi_system"));
                    }
                    if x >= f.menubar().right() - 19 {
                        return self.dispatch(id, Event::Command("mdi_restore"));
                    }
                }
                if let Some(i) = self.heading(id, x, y) {
                    self.open_menu(id, i, false)
                }
            }
            Hit::Client => self.client_down(id, x, y, b, m),
            _ => {}
        }
    }
    fn client_down(&mut self, id: Handle, x: i32, y: i32, b: Mouse, m: Mods) {
        let n = self.clicks(id, b, x, y);
        let r = self.frame(id).client();
        self.capture = Some(Capture::Client(id));
        self.dispatch(id, Event::Down(x - r.x, y - r.y, b, m, n))
    }
    fn up(&mut self, x: i32, y: i32, b: Mouse, m: Mods) {
        if let Some(p) = &mut self.popup {
            if p.r.contains(x, y) {
                p.hover(x, y);
                if let Some(id) = self.selected_icon.or_else(|| self.active()) {
                    self.choose(id)
                }
            }
            return;
        }
        match self.capture.take() {
            Some(Capture::Icon(id, _, px, py)) if px.abs_diff(x) < 4 && py.abs_diff(y) < 4 => {
                self.system_menu(id, false)
            }
            Some(Capture::Button(id, hit)) if self.frame(id).hit(x, y) == hit => {
                if hit == Hit::Min {
                    self.minimize(id)
                } else {
                    self.zoom(id)
                }
            }
            Some(Capture::Client(id)) => {
                let r = self.frame(id).client();
                self.dispatch(id, Event::Up(x - r.x, y - r.y, b, m))
            }
            _ => {}
        }
    }
    fn motion(&mut self, x: i32, y: i32, m: Mods) {
        let (w, h) = self.bounds();
        if let Some(p) = &mut self.popup {
            p.hover(x, y);
            if self.selected_icon.is_none()
                && let Some(id) = self.active()
                && let Some(i) = self.heading(id, x, y)
                && self.menu_focus != Some(Focus::Heading(i))
            {
                self.open_menu(id, i, false)
            }
            return;
        }
        let id = match self.capture {
            Some(Capture::Icon(id, slot, px, py)) => {
                self.win_mut(id).icon = Some(Rect::new(
                    (slot.x + x - px).clamp(0, w - slot.w),
                    (slot.y + y - py).clamp(0, h - 72),
                    slot.w,
                    72,
                ));
                return;
            }
            Some(Capture::Button(..)) => return,
            Some(Capture::Client(id)) => Some(id),
            None => self.active(),
        };
        if let Some(id) = id {
            let r = self.frame(id).client();
            self.dispatch(id, Event::Move(x - r.x, y - r.y, m))
        }
    }
}
