//! FILEOPEN.C::FileOpenCmd. Keyboard, listbox/combo selection, single
//! versus double clicks, and the modal overwrite question.
use super::*;
use crate::api::Mods;
use view::{alert_buttons, controls};

impl FileDialog {
    pub fn cursor(&self, x: i32, y: i32) -> Cursor {
        let (w, h) = self.screen.get();
        let r = self.rect(w, h);
        if self.alert.is_none() && self.popup.is_none() && controls(Name).contains(x - r.x, y - r.y)
        {
            Cursor::Text
        } else {
            Cursor::Arrow
        }
    }

    fn set_focus(&mut self, control: Control) {
        self.focus = control;
        self.search.clear();
        match control {
            Name => {
                self.name.select_all();
            }
            Files if !self.listing.files.is_empty() => {
                self.select(Files, self.chosen_file.unwrap_or(0))
            }
            Folders if !self.listing.folders.is_empty() => self.select(
                Folders,
                self.chosen_dir
                    .unwrap_or(self.listing.depth.saturating_sub(1)),
            ),
            _ => {}
        }
    }
    fn field(&mut self, e: Event) -> Response {
        let changed = matches!(
            e,
            Event::Text(_)
                | Event::Paste(_)
                | Event::Key(Key::Delete | Key::Backspace, _)
                | Event::Key(
                    Key::Char('x' | 'z'),
                    Mods { ctrl: true, .. } | Mods { cmd: true, .. }
                )
        );
        if changed {
            self.chosen_file = None;
            self.chosen_dir = None;
        }
        match self.name.event(&e, controls(Name), 1024, self.now) {
            Action::Copy(s) => Response::Copy(s),
            Action::Paste => Response::Paste,
            _ => Response::Pending,
        }
    }
    fn move_list(&mut self, control: Control, key: Key) {
        let (current, count, page) = if control == Folders {
            (self.chosen_dir, self.listing.folders.len(), 7)
        } else {
            (self.chosen_file, self.listing.files.len(), 8)
        };
        if count == 0 {
            return;
        }
        let i = if let Some(i) = current {
            next_row(i, count, page, key)
        } else {
            0
        };
        self.select(control, i);
    }
    fn type_ahead(&mut self, s: &str) {
        if self.now.saturating_sub(self.last_search) > 900 {
            self.search.clear()
        }
        self.last_search = self.now;
        self.search.extend(s.to_lowercase().chars().take(256));
        let prefix = &self.search;
        let pos = if self.focus == Folders {
            self.listing.folders.iter().position(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with(prefix))
            })
        } else {
            self.listing
                .files
                .iter()
                .position(|p| p.to_lowercase().starts_with(prefix))
        };
        if let Some(i) = pos {
            self.select(self.focus, i);
        }
    }
    fn key(&mut self, key: Key, m: Mods) -> Response {
        self.skip_text = false;
        if key == Key::Escape {
            return Response::Cancel;
        }
        if m.cmd && m.shift {
            if matches!(
                (key, self.save),
                (Key::Char('o'), false) | (Key::Char('s'), true)
            ) {
                return Response::Native;
            }
            if key == Key::Char('.') {
                self.hidden = !self.hidden;
                self.refresh(self.dir.clone(), self.filter.clone());
                return Response::Pending;
            }
        }
        if m.alt
            && let Key::Char(ch) = key
        {
            match ch {
                'n' => self.set_focus(Name),
                'd' => self.set_focus(Folders),
                't' => self.set_focus(Type),
                'v' => self.set_focus(Drives),
                _ if mnemonic(self.native_label()) == Some(ch) => return Response::Native,
                _ => {}
            }
            return Response::Pending;
        }
        match key {
            Key::Tab => {
                let index = ORDER.iter().position(|c| *c == self.focus).unwrap();
                let next = (index + if m.shift { ORDER.len() - 1 } else { 1 }) % ORDER.len();
                self.set_focus(ORDER[next]);
            }
            Key::Enter => return self.activate(self.focus),
            Key::Space if matches!(self.focus, OkButton | Cancel | Native | Type | Drives) => {
                self.skip_text = true;
                return self.activate(self.focus);
            }
            Key::F(5) => {
                self.refresh(self.dir.clone(), self.filter.clone());
            }
            Key::F(4) if matches!(self.focus, Type | Drives) => return self.activate(self.focus),
            Key::Up if m.cmd => {
                if let Some(parent) = self.dir.parent() {
                    self.change_dir(parent.to_path_buf());
                }
            }
            Key::Backspace if self.focus == Folders => {
                if let Some(parent) = self.dir.parent() {
                    self.change_dir(parent.to_path_buf());
                }
            }
            Key::Up | Key::Down | Key::Home | Key::End | Key::PageUp | Key::PageDown
                if matches!(self.focus, Files | Folders) =>
            {
                self.move_list(self.focus, key);
            }
            Key::Up | Key::Down if self.focus == Name => self.move_list(Files, key),
            Key::Up | Key::Down if matches!(self.focus, Type | Drives) => {
                return self.activate(self.focus);
            }
            _ if self.focus == Name => return self.field(Event::Key(key, m)),
            _ => {}
        }
        Response::Pending
    }
    fn scroll(&mut self, control: Control, delta: i32) {
        let bar = self.bar(control);
        let first = bar
            .position
            .saturating_add_signed(delta as isize)
            .min(bar.max);
        if control == Folders {
            self.first_dir = first;
        } else {
            self.first_file = first;
        }
    }
    fn down(&mut self, x: i32, y: i32, m: Mods) -> Response {
        self.capture = None;
        if Rect::new(25, 5, 441, 19).contains(x, y) {
            self.capture = Some(Capture::Title(x, y));
            return Response::Pending;
        }
        for control in ORDER {
            let r = controls(control);
            if !r.contains(x, y) {
                continue;
            }
            self.focus = control;
            self.search.clear();
            match control {
                Name => {
                    self.capture = Some(Capture::Field);
                    let count = if self.double_click(Name, 0) { 2 } else { 1 };
                    return self.field(Event::Down(x, y, Mouse::Left, m, count));
                }
                Folders | Files => {
                    let bar = self.bar(control);
                    if bar.rect.contains(x, y) {
                        if bar.max > 0 {
                            let page = if control == Folders { 6 } else { 7 };
                            match bar.hit(bar.along(x, y)) {
                                Part::Thumb(n) => self.capture = Some(Capture::Thumb(control, n)),
                                Part::Next => self.scroll(control, 1),
                                Part::Previous => self.scroll(control, -1),
                                Part::PageBack => self.scroll(control, -page),
                                Part::PageForward => self.scroll(control, page),
                            }
                        }
                    } else {
                        let (height, first, len) = if control == Folders {
                            (16, self.first_dir, self.listing.folders.len())
                        } else {
                            (13, self.first_file, self.listing.files.len())
                        };
                        let i = (y - r.y - 1).max(0) as usize / height + first;
                        if i < len {
                            self.select(control, i);
                            if self.double_click(control, i) {
                                return self.activate(control);
                            }
                        }
                    }
                }
                Type | Drives => return self.activate(control),
                _ => self.capture = Some(Capture::Button(control)),
            }
            break;
        }
        Response::Pending
    }
    fn double_click(&mut self, c: Control, i: usize) -> bool {
        if self.last_click.is_some_and(|(which, row, then)| {
            which == c
                && i == row
                && self.now.saturating_sub(then) <= crate::control::double_click_ms()
        }) {
            self.last_click = None;
            true
        } else {
            self.last_click = Some((c, i, self.now));
            false
        }
    }

    fn combo_input(&mut self, e: &Input, r: Rect, control: Control, mut index: usize) -> Response {
        let count = self.combo_len(control);
        let (area, first) = self.popup_rect(r, control, index);
        match *e {
            Input::Key(Key::Escape, _) => {
                self.popup = None;
                return Response::Pending;
            }
            Input::Key(Key::Enter | Key::Space | Key::F(4), _) => {
                self.skip_text = matches!(e, Input::Key(Key::Space, _));
                self.combo(control, index);
                return Response::Pending;
            }
            Input::Key(key, _) => index = next_row(index, count, 7, key),
            Input::Scroll(_, _, _, dy, _) => {
                index = index
                    .saturating_add_signed(dy.saturating_neg() as isize)
                    .min(count - 1)
            }
            Input::Down(x, y, Mouse::Left, _) => {
                self.popup = None;
                if area.inset(1).contains(x, y) {
                    let choice = first + (y - area.y - 1) as usize / 16;
                    if choice < count {
                        self.combo(control, choice);
                    }
                }
                return Response::Pending;
            }
            _ => {}
        }
        self.popup = Some((control, index));
        Response::Pending
    }

    fn alert_input(&mut self, e: &Input, w: i32, h: i32) -> Response {
        let overwrite = matches!(self.alert, Some(Alert::Overwrite { .. }));
        let (ok, no) = alert_buttons(w, h, overwrite);
        match *e {
            Input::Key(Key::Escape | Key::Char('n'), _) => {
                self.skip_text = matches!(e, Input::Key(Key::Char('n'), _));
                return self.confirm(false);
            }
            Input::Key(Key::Char('y'), _) if overwrite => {
                self.skip_text = true;
                return self.confirm(true);
            }
            Input::Key(Key::Tab | Key::Left | Key::Right, _) => {
                if let Some(Alert::Overwrite { yes, .. }) = &mut self.alert {
                    *yes = !*yes;
                }
            }
            Input::Key(Key::Enter | Key::Space, _) => {
                self.skip_text = matches!(e, Input::Key(Key::Space, _));
                return self.confirm(matches!(
                    self.alert,
                    Some(Alert::Overwrite { yes: true, .. })
                ));
            }
            Input::Down(x, y, Mouse::Left, _) => {
                if ok.contains(x, y) {
                    return self.confirm(true);
                }
                if overwrite && no.contains(x, y) {
                    return self.confirm(false);
                }
            }
            _ => {}
        }
        Response::Pending
    }

    /// The desktop forwards absolute input, including Tick for double
    /// clicks and Input::Paste after a Response::Paste request.
    pub fn input(&mut self, e: &Input, w: i32, h: i32) -> Response {
        self.screen.set((w, h));
        if let Input::Tick(now) = e {
            self.now = *now;
            return Response::Pending;
        }
        if matches!(e, Input::Quit) {
            return Response::Cancel;
        }
        // Close only the topmost popup, warning or dialog.
        let e = match e {
            Input::Key(Key::F(4), Mods { alt: true, .. })
            | Input::Key(Key::Char('w'), Mods { cmd: true, .. }) => {
                &Input::Key(Key::Escape, Mods::default())
            }
            e => e,
        };
        if matches!(e, Input::Blur) {
            self.capture = None;
            self.last_click = None;
            self.popup = None;
            self.field(Event::Blur);
            return Response::Pending;
        }
        if matches!(e, Input::Text(_)) && std::mem::take(&mut self.skip_text) {
            return Response::Pending;
        }
        let r = self.rect(w, h);
        if self.alert.is_some() {
            return self.alert_input(e, w, h);
        }
        if let Some((which, index)) = self.popup {
            return self.combo_input(e, r, which, index);
        }
        match *e {
            Input::Key(key, m) => return self.key(key, m),
            Input::Text(ref s) if self.focus == Name => return self.field(Event::Text(s.clone())),
            Input::Paste(ref s) if self.focus == Name => {
                return self.field(Event::Paste(s.clone()));
            }
            Input::Text(ref s) if matches!(self.focus, Files | Folders) => self.type_ahead(s),
            Input::Down(x, y, Mouse::Left, m) => return self.down(x - r.x, y - r.y, m),
            Input::Up(x, y, Mouse::Left, m) => match self.capture.take() {
                Some(Capture::Button(control)) if controls(control).contains(x - r.x, y - r.y) => {
                    if control == OkButton
                        && self.chosen_dir.is_some()
                        && self.chosen_file.is_none()
                    {
                        return self.activate(Folders);
                    }
                    return self.activate(control);
                }
                Some(Capture::Field) => {
                    return self.field(Event::Up(x - r.x, y - r.y, Mouse::Left, m));
                }
                _ => {}
            },
            Input::Move(x, y, m) => match self.capture {
                Some(Capture::Field) => return self.field(Event::Move(x - r.x, y - r.y, m)),
                Some(Capture::Title(ox, oy)) => self.position = Some((x - ox, y - oy)),
                Some(Capture::Thumb(control, offset)) => {
                    let bar = self.bar(control);
                    let first = bar.drag(bar.along(x - r.x, y - r.y), offset);
                    if control == Folders {
                        self.first_dir = first;
                    } else {
                        self.first_file = first;
                    }
                }
                _ => {}
            },
            Input::Scroll(x, y, _, dy, _) => {
                for control in [Files, Folders] {
                    if controls(control).contains(x - r.x, y - r.y) {
                        self.scroll(control, dy.saturating_neg());
                    }
                }
            }
            Input::Drop(ref path) => {
                if crate::platform::fs::is_dir(path) {
                    self.change_dir(path.to_path_buf());
                } else if let Some(s) = path.to_str() {
                    self.name.set_text(s);
                    self.focus = Name;
                }
            }
            _ => {}
        }
        Response::Pending
    }
}

fn mnemonic(label: &str) -> Option<char> {
    let (_, rest) = label.split_once('&')?;
    rest.chars().next().map(|c| c.to_ascii_lowercase())
}

fn next_row(i: usize, count: usize, page: usize, key: Key) -> usize {
    let last = count.saturating_sub(1);
    match key {
        Key::Up => i.saturating_sub(1),
        Key::Down => (i + 1).min(last),
        Key::Home => 0,
        Key::End => last,
        Key::PageUp => i.saturating_sub(page),
        Key::PageDown => (i + page).min(last),
        _ => i,
    }
}
