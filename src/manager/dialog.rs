//! PROGMAN.DLG and PMDLGS.C. Resource coordinates are converted from
//! 7x13 dialog base units. Run and Browse resolve only registered Rust apps.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Form {
    Chooser,
    Run,
    Item(bool),
    Group(bool),
    Delete,
    Transfer(bool),
    Windows,
    Search,
}

use super::edit::Edit;
const F: Font = Font::NormalBold;

pub(super) struct Dialog {
    form: Form,
    targets: Option<transfer::Destinations>,
    question: String,
    edits: [Edit; 4],
    icon_kind: Option<Kind>,
    icon_picker: bool,
    hotkey: Option<HotKey>,
    focus: usize,
    check: bool,
    selected: usize,
    picker: bool,
    pressed: Option<usize>,
    dragging: bool,
}

impl Dialog {
    pub fn new(form: Form, manager: &Manager) -> Self {
        let group = &manager.groups[manager.active()];
        let mut d = Self {
            form,
            targets: None,
            question: String::new(),
            edits: Default::default(),
            icon_kind: None,
            icon_picker: false,
            hotkey: None,
            focus: 0,
            check: false,
            selected: 0,
            picker: false,
            pressed: None,
            dragging: false,
        };
        d.edits[0].limit = match form {
            Form::Group(_) => 30,
            Form::Item(_) => 40,
            _ => 128,
        };
        match form {
            Form::Chooser => d.check = !group.minimized,
            Form::Delete => {
                let (object, name) = if manager.has_item() {
                    ("item", &group.items[0].name)
                } else {
                    ("group", &group.name)
                };
                d.question = if manager.last_shortcut().is_some() {
                    format!(
                        "Are you sure you want to delete '{name}'? This removes the app from this Mac."
                    )
                } else {
                    format!("Are you sure you want to delete the {object} '{name}'?")
                };
            }
            Form::Group(false) => {
                d.edits[0].set(&group.name);
                d.edits[1].set(&group.file)
            }
            Form::Item(false) => {
                if let Some(t) = group.items.first() {
                    d.edits[0].set(&t.name);
                    d.edits[1].set(t.target.command());
                    d.check = t.minimized;
                    d.icon_kind = t.icon_kind;
                    d.hotkey = t.hotkey;
                    d.edits[2].set(&t.working_dir);
                }
            }
            Form::Transfer(copy) => d.targets = Some(transfer::Destinations::new(manager, copy)),
            Form::Windows => d.selected = manager.active(),
            _ => {}
        }
        if matches!(form, Form::Item(_)) {
            d.update_hotkey()
        }
        d
    }
    fn update_hotkey(&mut self) {
        let title = self.hotkey.map_or_else(|| "None".into(), HotKey::title);
        self.edits[3].set(&title);
    }
    fn choose_program(&mut self, icon_only: bool) {
        self.icon_picker = icon_only;
        self.selected = 0;
        self.picker = true;
    }
    fn title(&self) -> &'static str {
        if self.picker {
            return if self.icon_picker {
                "Change Icon"
            } else {
                "Browse"
            };
        }
        match self.form {
            Form::Run => "Run",
            Form::Chooser => "New Program Object",
            Form::Item(_) => "Program Item Properties",
            Form::Group(_) => "Program Group Properties",
            Form::Transfer(true) => "Copy Program Item:",
            Form::Transfer(false) => "Move Program Item",
            Form::Delete => "Delete",
            Form::Windows => "More Windows",
            Form::Search => "Search for Help on...",
        }
    }
    // USER/WINMSG.C SoftModalMessageBox, MB_UpdateDlgHdr. VGA uses 18-pixel
    // button spacing and a 32-pixel icon. Keep the modal inside the Mac client.
    fn question_lines(&self, w: i32) -> Vec<String> {
        let max = (w - 94).clamp(60, 312);
        let mut lines = vec![String::new()];
        for word in self.question.split_inclusive(' ') {
            let mut line = lines.last_mut().unwrap();
            if !line.is_empty() && Font::System.width(line) + Font::System.width(word) > max {
                lines.push(String::new());
                line = lines.last_mut().unwrap()
            }
            for ch in word.chars() {
                if Font::System.width(line) + Font::System.advance(ch) > max {
                    lines.push(String::new());
                    line = lines.last_mut().unwrap()
                }
                line.push(ch)
            }
        }
        lines
    }
    fn rect(&self, w: i32, h: i32) -> Rect {
        if self.form == Form::Delete {
            let lines = self.question_lines(w);
            let text = lines
                .iter()
                .map(|s| Font::System.width(s))
                .max()
                .unwrap_or(0);
            let rw = (((text.max(134) + 1) & !1) + 94).min(w);
            let rh = (105 + (16 * lines.len() as i32).max(32)).min(h);
            return Rect::new(
                ((w - rw) / 2 - 1).max(0),
                ((h - rh) / 2 + 6).min(h - rh),
                rw,
                rh,
            );
        }
        let (rw, rh) = if self.picker || matches!(self.form, Form::Windows) {
            (378, 209)
        } else {
            match self.form {
                Form::Transfer(_) => (360, 133),
                Form::Run => (378, 161),
                Form::Chooser => (294, 131),
                Form::Item(_) => (449, 187),
                Form::Group(_) => (406, 131),
                Form::Search => (372, 115),
                _ => (390, 116),
            }
        };
        let (rw, rh) = (rw.min(w), rh.min(h));
        let dy = if matches!(self.form, Form::Group(_)) {
            10
        } else {
            9
        };
        Rect::new(32.min(w - rw), dy.min(h - rh), rw, rh)
    }
    fn buttons(&self, r: Rect) -> [Rect; 5] {
        if self.form == Form::Delete {
            let x = r.x + (r.w - 134) / 2 + 1;
            return std::array::from_fn(|i| Rect::new(x + i as i32 * 76, r.bottom() - 43, 58, 28));
        }
        let (x, width, y) = match self.form {
            Form::Item(_) if !self.picker => (r.right() - 110, 96, [34, 61, 94, 149, 122]),
            Form::Transfer(_) => (r.right() - 85, 70, [34, 61, 0, 96, 0]),
            Form::Chooser => (r.right() - 88, 70, [34, 61, 0, 94, 0]),
            Form::Group(_) => (r.right() - 86, 70, [34, 61, 0, 94, 0]),
            _ => (r.right() - 84, 70, [34, 61, 89, 123, 0]),
        };
        y.map(|dy| Rect::new(x, r.y + dy, width, 23))
    }
    fn visible(&self, i: usize) -> bool {
        i < 2
            || (!self.picker
                && match self.form {
                    Form::Chooser | Form::Group(_) | Form::Transfer(_) => i == 3,
                    Form::Run => i < 4,
                    Form::Item(_) => true,
                    _ => false,
                })
    }
    fn fields(&self) -> usize {
        if self.picker {
            return 0;
        }
        match self.form {
            Form::Run | Form::Search => 1,
            Form::Group(_) => 2,
            Form::Item(_) => 4,
            _ => 0,
        }
    }
    fn field(&self, r: Rect, i: usize) -> Rect {
        match self.form {
            Form::Group(_) => Rect::new(r.x + 100, r.y + [35, 60][i], r.w - 198, 20),
            Form::Item(_) => Rect::new(r.x + 140, r.y + [34, 57, 79, 104][i], r.w - 265, 20),
            _ => Rect::new(r.x + 10, r.y + 61, 235.min(r.w - 104), 20),
        }
    }
    pub(super) fn cursor(&self, x: i32, y: i32, w: i32, h: i32) -> Cursor {
        let r = self.rect(w, h);
        if (0..self.fields()).any(|i| self.field(r, i).contains(x, y)) {
            Cursor::Text
        } else {
            Cursor::Arrow
        }
    }
    fn check_rect(&self, r: Rect) -> Rect {
        if self.form == Form::Run {
            Rect::new(r.x + 10, r.y + 95, 140, 14)
        } else {
            Rect::new(r.x + 140, r.y + 133, 140, 14)
        }
    }
    fn list(&self) -> bool {
        self.picker || matches!(self.form, Form::Windows | Form::Transfer(_))
    }
    fn list_len(&self, manager: &Manager) -> usize {
        if self.picker {
            PROGRAMS.len()
        } else if let Some(t) = &self.targets {
            t.len()
        } else {
            manager.groups.len()
        }
    }
    fn can_ok(&self) -> bool {
        self.list()
            || match self.form {
                Form::Item(_) => !self.edits[1].text.trim().is_empty(),
                Form::Group(_) => self.edits[..2].iter().any(|e| !e.text.trim().is_empty()),
                _ => self.fields() == 0 || !self.edits[0].text.trim().is_empty(),
            }
    }
    fn first_row(&self) -> usize {
        (self.selected / 10) * 10
    }
    fn row(&self, r: Rect, i: usize) -> Rect {
        Rect::new(r.x + 11, r.y + 44 + i as i32 * 15, r.w - 110, 15)
    }

    pub fn paint(&self, c: &mut Canvas, client: Rect, manager: &Manager, now: u64) {
        let r = self.rect(client.w, client.h).offset(client.x, client.y);
        c.fill(r, NAVY);
        c.frame(r, BLACK);
        let inside = Rect::new(r.x + 5, r.y + 4, r.w - 10, r.h - 9);
        c.fill(inside, WHITE);
        let frame = chrome::Frame {
            thick: false,
            show_min: false,
            show_max: false,
            menu: false,
            ..chrome::Frame::standard(inside)
        };
        frame.draw(c, self.title(), true, None);
        c.frame(inside, WHITE);
        if self.targets.is_none() {
            c.push_clip(r.inset(5))
        }
        for (i, b) in self.buttons(r).into_iter().enumerate() {
            if self.form == Form::Delete && i < 2 {
                c.button_with(
                    b,
                    ["&Yes", "&No"][i],
                    ButtonStyle {
                        font: Font::System,
                        pressed: self.pressed == Some(i),
                        focused: self.focus == i,
                        default: self.focus == i,
                        ..Default::default()
                    },
                )
            } else if self.visible(i) {
                c.button_with(
                    b,
                    ["OK", "Cancel", "&Browse...", "&Help", "Change &Icon..."][i],
                    ButtonStyle {
                        pressed: self.pressed == Some(i),
                        disabled: (i == 0 || i == 4) && !self.can_ok(),
                        default: i == 0 && self.can_ok(),
                        ..Default::default()
                    },
                );
            }
        }
        let x = r.x + 10;
        if let (Some(t), Form::Transfer(copy)) = (&self.targets, self.form) {
            t.paint(c, r, manager, copy, self.selected)
        } else if self.list() {
            c.text(
                x,
                r.y + 28,
                if self.picker {
                    "Program:"
                } else if self.form == Form::Windows {
                    "Window:"
                } else {
                    "To Group:"
                },
                F,
                BLACK,
            );
            c.frame(Rect::new(x, r.y + 43, r.w - 108, 152), BLACK);
            for n in 0..10 {
                let i = self.first_row() + n;
                if i >= self.list_len(manager) {
                    break;
                }
                let s = if self.picker {
                    PROGRAMS[i].name
                } else {
                    &manager.groups[i].name
                };
                let row = self.row(r, n);
                if self.selected == i {
                    c.fill(row, NAVY)
                }
                c.text(
                    row.x + 3,
                    row.y + 1,
                    s,
                    F,
                    if self.selected == i { WHITE } else { BLACK },
                );
            }
            if self.list_len(manager) > 10 {
                for (i, label) in ["Page Up", "Page Down"].iter().enumerate() {
                    c.button_with(
                        Rect::new(r.right() - 84, r.y + 97 + i as i32 * 27, 70, 23),
                        label,
                        ButtonStyle {
                            disabled: if i == 0 {
                                self.first_row() == 0
                            } else {
                                self.first_row() + 10 >= self.list_len(manager)
                            },
                            ..Default::default()
                        },
                    );
                }
            }
            if self.icon_picker {
                icons::draw(c, r.right() - 65, r.y + 157, PROGRAMS[self.selected].kind)
            }
        } else {
            match self.form {
                Form::Chooser => {
                    c.frame(Rect::new(r.x + 21, r.y + 40, 166, 61), BLACK);
                    c.fill(Rect::new(r.x + 28, r.y + 36, 30, 13), WHITE);
                    c.text(r.x + 30, r.y + 37, "New", F, BLACK);
                    for (n, label) in ["Program &Group", "Program &Item"].iter().enumerate() {
                        let y = r.y + 53 + n as i32 * 21;
                        let on = self.check == (n == 1);
                        radio(c, r.x + 33, y, on);
                        c.label(r.x + 51, y + 1, label, F, BLACK);
                        if on {
                            c.focus_rect_from(
                                Rect::new(r.x + 49, y, F.width(&crate::menu::plain(label)) + 4, 16),
                                r.x + 33,
                                y - 1,
                            )
                        }
                    }
                }
                Form::Delete => {
                    static BANG: std::sync::LazyLock<icons::Icon> =
                        std::sync::LazyLock::new(|| {
                            icons::decode(include_bytes!("../../assets/vga/BANG.ICO"))
                        });
                    c.blit(r.x + 23, r.y + 40, 32, 32, &*BANG);
                    let lines = self.question_lines(client.w);
                    let dy = if lines.len() == 1 { 8 } else { 0 };
                    for (i, line) in lines.iter().enumerate() {
                        c.text(
                            r.x + 73,
                            r.y + 40 + dy + i as i32 * 16,
                            line,
                            Font::System,
                            BLACK,
                        );
                    }
                }
                _ => {
                    for i in 0..self.fields() {
                        let field = self.field(r, i);
                        let (lx, ly, label) = match self.form {
                            Form::Group(_) => (
                                r.x + 14,
                                r.y + [39, 63][i],
                                ["&Description:", "&Group File:"][i],
                            ),
                            Form::Item(_) => (
                                r.x + 14,
                                r.y + [40, 61, 83, 105][i],
                                [
                                    "&Description:",
                                    "&Command Line:",
                                    "&Working Directory:",
                                    "&Shortcut Key:",
                                ][i],
                            ),
                            Form::Search => (x, field.y - 17, "&Topic:"),
                            _ => (x, field.y - 17, "&Command Line:"),
                        };
                        c.label(lx, ly, label, F, BLACK);
                        if i == 3 {
                            // HOTKEY.C PaintHotKey uses SM_CXBORDER and SM_CYBORDER instead of edit margins.
                            c.frame(field, BLACK);
                            c.text(field.x + 2, field.y + 2, &self.edits[i].text, F, BLACK);
                            if self.focus == i && (now / 500).is_multiple_of(2) {
                                let x = field.x + 2 + F.width(&self.edits[i].text);
                                c.fill(Rect::new(x, field.y + 2, 1, F.height()), BLACK);
                            }
                        } else {
                            self.edits[i].paint(c, field, self.focus == i, now);
                        }
                    }
                    if matches!(self.form, Form::Item(_))
                        && let Some(k) = self
                            .icon_kind
                            .map(Target::Native)
                            .or_else(|| Target::parse(&self.edits[1].text))
                    {
                        k.draw(c, r.x + 47, r.y + 130);
                    }
                    if matches!(self.form, Form::Run | Form::Item(_)) {
                        let check = self.check_rect(r);
                        c.frame(Rect::new(check.x, check.y, 13, 13), BLACK);
                        if self.check {
                            c.line(check.x + 2, check.y + 2, check.x + 10, check.y + 10, BLACK);
                            c.line(check.x + 10, check.y + 2, check.x + 2, check.y + 10, BLACK);
                        }
                        c.label(
                            check.x + 18,
                            check.y + 1,
                            if self.form == Form::Run {
                                "Run &Minimized"
                            } else {
                                "&Run Minimized"
                            },
                            F,
                            BLACK,
                        );
                    }
                }
            }
        }
        if self.targets.is_none() {
            c.pop_clip()
        }
    }

    // PMDLGS.C RunDlgProc / EnableOKButton. Successful execution dismisses
    // the dialog; invalid commands retain the command line for correction.
    fn accept(&mut self, m: &mut Manager, w: i32, h: i32) -> (Action, bool) {
        if !self.can_ok() {
            return (Action::None, true);
        }
        if self.picker {
            self.picker = false;
            let p = &PROGRAMS[self.selected];
            if self.icon_picker {
                self.icon_kind = Some(p.kind);
                self.icon_picker = false;
                return (Action::None, true);
            }
            self.focus = usize::from(matches!(self.form, Form::Item(_)));
            self.edits[self.focus].set(p.command);
            if self.focus == 1 && self.edits[0].text.is_empty() {
                self.edits[0].set(p.name)
            }
            return (Action::None, true);
        }
        let id = m.active();
        let win = m.window(id, w, h);
        let name = self.edits[0].text.trim();
        let invalid = || {
            let message = "Cannot find file. Check the command line or choose Browse to select an installed program.";
            (
                Action::Message("Cannot Run Program".into(), message.into()),
                true,
            )
        };
        match self.form {
            Form::Run => {
                return run::command(name, self.check)
                    .map_or_else(invalid, |action| (action, false));
            }
            Form::Chooser => {
                *self = Self::new(
                    if self.check {
                        Form::Item(true)
                    } else {
                        Form::Group(true)
                    },
                    m,
                );
                return (Action::None, true);
            }
            Form::Item(new) => {
                let Some(target) = Target::parse(&self.edits[1].text) else {
                    return invalid();
                };
                if let Some(key) = self.hotkey
                    && m.groups.iter().enumerate().any(|(a, g)| {
                        g.items
                            .iter()
                            .enumerate()
                            .any(|(b, t)| t.hotkey == Some(key) && (new || a != id || b != 0))
                    })
                {
                    return (
                        Action::Message(
                            "Program Manager".into(),
                            "This shortcut key is already in use.".into(),
                        ),
                        true,
                    );
                }
                let g = &mut m.groups[id];
                if new && g.items.len() >= 50 {
                    return (
                        Action::Message("Program Manager".into(), "This group is full.".into()),
                        true,
                    );
                }
                if new {
                    let (x, y) = g.vacant(win);
                    let mut t = Shortcut::new(target);
                    t.x = x;
                    t.y = y;
                    g.items.insert(0, t);
                }
                if let Some(t) = g.items.first_mut() {
                    t.target = target;
                    t.name = if name.is_empty() {
                        target.name().into()
                    } else {
                        name.into()
                    };
                    t.minimized = self.check;
                    t.icon_kind = self.icon_kind;
                    t.working_dir = self.edits[2].text.trim().into();
                    t.hotkey = self.hotkey;
                }
                m.restore(id);
                if m.auto_arrange {
                    m.arrange_all(w, h)
                }
                let frame = m.window(id, w, h);
                m.groups[id].select(0, frame);
            }
            Form::Group(new) => {
                let file = self.edits[1].text.trim();
                let name = if name.is_empty() { file } else { name };
                if m.groups
                    .iter()
                    .enumerate()
                    .any(|(i, g)| (new || i != id) && g.name.eq_ignore_ascii_case(name))
                {
                    return (
                        Action::Message(
                            "Program Manager".into(),
                            "A group with this name already exists.".into(),
                        ),
                        true,
                    );
                }
                if new {
                    if m.groups.len() >= 40 {
                        return (
                            Action::Message(
                                "Program Manager".into(),
                                "This program group limit has been reached.".into(),
                            ),
                            true,
                        );
                    }
                    m.groups.push(Group::new(name));
                    m.activate(m.groups.len() - 1);
                } else {
                    m.groups[id].name = name.into()
                }
                let index = m.active();
                m.groups[index].file = file.into();
            }
            Form::Transfer(copy) => {
                let t = self.targets.as_mut().expect("Move/Copy destinations");
                if t.close() {
                    return (Action::None, true);
                }
                let dst = t.id(self.selected);
                if !copy && dst == id {
                    return (
                        Action::Message(
                            "Move Program Item".into(),
                            "Choose a different group.".into(),
                        ),
                        true,
                    );
                }
                if m.groups[dst].items.len() >= 50 {
                    return (
                        Action::Message("Program Manager".into(), "This group is full.".into()),
                        true,
                    );
                }
                m.transfer(dst, copy, None, w, h);
            }
            Form::Windows => m.restore(self.selected),
            Form::Delete => {
                if let Some(app) = m.last_shortcut()
                    && crate::apps::find(app.as_str()).is_some()
                {
                    // The catalog change removes the shortcut.
                    if let Err(e) = crate::apps::uninstall(app) {
                        return (Action::Message("Delete".into(), e), false);
                    }
                    m.sync_apps();
                } else if m.has_item() {
                    m.groups[id].items.remove(0);
                    if m.auto_arrange {
                        m.groups[id].arrange(win)
                    }
                } else if m.groups.len() > 1 {
                    m.remove_group(id);
                }
            }
            Form::Search => {
                let q = name.to_ascii_lowercase();
                let text = if let Some(p) = PROGRAMS
                    .iter()
                    .find(|p| p.name.to_ascii_lowercase().contains(&q))
                {
                    format!(
                        "Choose File, Run and type {} to open {}.",
                        p.command, p.name
                    )
                } else if q.contains("group") {
                    "Choose File, New, Program Group. You can drag items from one group to another. Hold Ctrl to copy.".into()
                } else if q.contains("arrange") {
                    "Choose Window, Arrange Icons to align programs in the active group.".into()
                } else {
                    "Search for a program name, group or arrange.".into()
                };
                return (Action::Message("Program Manager Help".into(), text), false);
            }
        }
        (Action::None, false)
    }

    fn cancel(&mut self) -> (Action, bool) {
        if let Some(t) = &mut self.targets
            && t.cancel(&mut self.selected)
        {
            return (Action::None, true);
        }
        let browsing = self.picker;
        self.picker = false;
        (Action::None, browsing)
    }

    fn set_focus(&mut self, index: usize) {
        self.focus = index;
        if index < self.fields() && index < 3 {
            self.edits[index].select_all()
        }
    }

    pub fn handle(&mut self, m: &mut Manager, e: Event, w: i32, h: i32) -> (Action, bool) {
        let r = self.rect(w, h);
        let count = self.list_len(m);
        let mut action = Action::None;
        match e {
            Event::Key(Key::Escape, _) | Event::Key(Key::F(4), Mods { alt: true, .. }) => {
                return self.cancel();
            }
            Event::Key(Key::Char('h'), mods) if mods.alt && self.visible(3) => action = help(),
            Event::Key(Key::Tab | Key::Left | Key::Right, _) if self.form == Form::Delete => {
                self.focus = 1 - self.focus
            }
            Event::Key(Key::Enter | Key::Space, _)
                if self.form == Form::Delete && self.focus == 1 =>
            {
                return self.cancel();
            }
            Event::Key(Key::Char('y') | Key::Space, _) if self.form == Form::Delete => {
                return self.accept(m, w, h);
            }
            Event::Key(Key::Char('n'), _) if self.form == Form::Delete => return self.cancel(),
            Event::Key(Key::Enter, _) => return self.accept(m, w, h),
            Event::Key(Key::F(1), _) => action = help(),
            Event::Key(Key::Up | Key::Down, Mods { alt: true, .. }) | Event::Key(Key::F(4), _)
                if self.targets.is_some() =>
            {
                if let Some(t) = &mut self.targets {
                    t.toggle(self.selected)
                }
            }
            Event::Key(k, _) if self.list() => {
                self.selected = match k {
                    Key::Down | Key::Right => (self.selected + 1) % count,
                    Key::Up | Key::Left => (self.selected + count - 1) % count,
                    Key::PageDown => (self.selected + 10).min(count - 1),
                    Key::PageUp => self.selected.saturating_sub(10),
                    Key::Home => 0,
                    Key::End => count - 1,
                    _ => self.selected,
                }
            }
            Event::Key(Key::Char('b'), mods) if mods.alt && self.visible(2) => {
                self.choose_program(false)
            }
            Event::Key(Key::Char(ch), mods) if mods.alt && !mods.ctrl && !mods.shift => {
                match (self.form, ch) {
                    (Form::Run, 'm') | (Form::Item(_), 'r') => {
                        self.focus = self.fields();
                        self.check = !self.check
                    }
                    (Form::Run, 'c')
                    | (Form::Item(_) | Form::Group(_), 'd')
                    | (Form::Search, 't') => self.set_focus(0),
                    (Form::Item(_), 'c') | (Form::Group(_), 'g') => self.set_focus(1),
                    (Form::Item(_), 'w') => self.set_focus(2),
                    (Form::Item(_), 's') => self.set_focus(3),
                    (Form::Item(_), 'i') if self.can_ok() => self.choose_program(true),
                    (Form::Chooser, 'i' | 'g') => self.check = ch == 'i',
                    _ => {}
                }
            }
            Event::Key(Key::Tab, mods) if self.fields() > 0 => {
                let fields = self.fields() + usize::from(self.visible(2));
                self.set_focus((self.focus + if mods.shift { fields - 1 } else { 1 }) % fields)
            }
            Event::Key(Key::Space, _) if self.focus == self.fields() && self.visible(2) => {
                self.check = !self.check
            }
            Event::Key(Key::Space | Key::Tab | Key::Up | Key::Down, _)
                if self.form == Form::Chooser =>
            {
                self.check = !self.check
            }
            Event::Key(k, mods) if self.fields() == 4 && self.focus == 3 => {
                HotKey::edit(&mut self.hotkey, k, mods);
                self.update_hotkey()
            }
            Event::Text(_) | Event::Paste(_) if self.fields() == 4 && self.focus == 3 => {}
            Event::Key(k, mods) if self.focus < self.fields() => {
                action = self.edits[self.focus].key(k, mods)
            }
            Event::Text(text) | Event::Paste(text) if self.focus < self.fields() => {
                self.edits[self.focus].insert(&text)
            }
            Event::Text(text) if self.list() => {
                let q = text.to_ascii_lowercase();
                if let Some(i) = (1..=count).map(|i| (self.selected + i) % count).find(|&i| {
                    let name = if self.picker {
                        PROGRAMS[i].name
                    } else {
                        let id = self.targets.as_ref().map_or(i, |t| t.id(i));
                        &m.groups[id].name
                    };
                    name.to_ascii_lowercase().starts_with(&q)
                }) {
                    self.selected = i;
                }
            }
            Event::Scroll(_, _, _, dy, _) if self.list() => {
                self.selected = (self.selected as i32 - dy).clamp(0, count as i32 - 1) as usize
            }
            Event::Move(x, _, _) if self.dragging && self.focus < self.fields() => {
                let field = self.field(r, self.focus);
                self.edits[self.focus].point(field, x, true, false)
            }
            Event::Down(x, y, Mouse::Left, mods, n) => {
                self.dragging = false;
                if Rect::new(r.x + 5, r.y + 5, 19, 19).contains(x, y) && n >= 2 {
                    return self.cancel();
                }
                self.pressed = self
                    .buttons(r)
                    .iter()
                    .enumerate()
                    .find(|(i, b)| self.visible(*i) && b.contains(x, y))
                    .map(|(i, _)| i);
                if self.form == Form::Delete
                    && let Some(index) = self.pressed
                {
                    self.focus = index
                }
                if let Some(t) = &mut self.targets {
                    if t.click(r, x, y, &mut self.selected) {
                        self.pressed = None
                    }
                } else if self.list() {
                    if Rect::new(r.right() - 84, r.y + 97, 70, 23).contains(x, y)
                        && self.first_row() > 0
                    {
                        self.selected -= 10
                    }
                    if Rect::new(r.right() - 84, r.y + 124, 70, 23).contains(x, y)
                        && self.first_row() + 10 < count
                    {
                        self.selected = (self.selected + 10).min(count - 1)
                    }
                    for i in 0..10 {
                        let choice = self.first_row() + i;
                        if choice < count && self.row(r, i).contains(x, y) {
                            self.selected = choice;
                            if n >= 2 {
                                return self.accept(m, w, h);
                            }
                            break;
                        }
                    }
                } else if self.form == Form::Chooser {
                    for i in 0..2 {
                        if Rect::new(r.x + 33, r.y + 50 + i * 21, 144, 20).contains(x, y) {
                            self.check = i != 0
                        }
                    }
                } else if self.visible(2) && self.check_rect(r).contains(x, y) {
                    self.focus = self.fields();
                    self.check = !self.check
                } else {
                    for i in 0..self.fields() {
                        if self.field(r, i).contains(x, y) {
                            self.focus = i;
                            if i < 3 {
                                let field = self.field(r, i);
                                self.edits[i].point(field, x, mods.shift, n >= 2);
                                self.dragging = n == 1;
                            }
                        }
                    }
                }
            }
            Event::Up(x, y, Mouse::Left, _) => {
                self.dragging = false;
                if let Some(i) = self.pressed.take()
                    && self.buttons(r)[i].contains(x, y)
                {
                    match i {
                        0 => return self.accept(m, w, h),
                        1 => return self.cancel(),
                        2 => self.choose_program(false),
                        4 if self.can_ok() => self.choose_program(true),
                        _ => action = help(),
                    }
                }
            }
            Event::Blur => {
                self.pressed = None;
                self.dragging = false
            }
            _ => {}
        }
        if let Some(t) = &mut self.targets {
            t.navigate(self.selected)
        }
        (action, true)
    }
}

// OEM VGA radio-button profile, centered on the 13-pixel Helv line.
fn radio(c: &mut Canvas, x: i32, y: i32, on: bool) {
    for (dy, mask) in [
        0x0e0, 0x318, 0x404, 0x802, 0x802, 0x1001, 0x1001, 0x1001, 0x802, 0x802, 0x404, 0x318,
        0x0e0,
    ]
    .into_iter()
    .enumerate()
    {
        for dx in 0..13 {
            let d = (dx - 6) * (dx - 6) + (dy as i32 - 6) * (dy as i32 - 6);
            if mask & (1 << dx) != 0 || (on && d <= 10) {
                c.pixel(x + dx, y + dy as i32, BLACK);
            }
        }
    }
}
