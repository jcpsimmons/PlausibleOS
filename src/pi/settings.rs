//! Pi's PI.RC EndpointDlg and PIEP.C NetDlg, extended to edit named providers.
//! Keep edits in the dialog until Save succeeds. A server change invalidates
//! both the previous credential and any model list obtained with it.
use super::{Provider, backend};
use crate::{
    api::{Action, Event, Key, Mouse},
    control::widgets::{DropList, DropResult, combo, combo_arrow},
    gdi::*,
    notepad::dialogs::{Field, LABEL, button, frame, label},
};
use std::cell::Cell;

const PRESETS: &[(&str, &str)] = &[
    ("OpenRouter", "https://openrouter.ai/api/v1"),
    ("OpenAI", "https://api.openai.com/v1"),
    ("Anthropic", "https://api.anthropic.com/v1"),
    ("Groq", "https://api.groq.com/openai/v1"),
    ("Mistral", "https://api.mistral.ai/v1"),
    ("DeepSeek", "https://api.deepseek.com/v1"),
    ("Ollama", "http://localhost:11434/v1"),
    ("LM Studio", "http://localhost:1234/v1"),
];

const NAME: usize = 0;
const URL: usize = 1;
const KEY: usize = 2;
const MODEL: usize = 3;
const LIST: usize = 4;
const SAVE: usize = 5;
const CANCEL: usize = 6;
const PROFILE: usize = 7;
const NEW: usize = 8;
const DELETE: usize = 9;
const RECT: [Rect; 10] = [
    Rect::new(105, 75, 396, 21),
    Rect::new(105, 106, 396, 21),
    Rect::new(105, 137, 396, 21),
    Rect::new(105, 168, 295, 21),
    Rect::new(411, 167, 90, 23),
    Rect::new(303, 258, 97, 23),
    Rect::new(411, 258, 90, 23),
    Rect::new(105, 36, 252, 21),
    Rect::new(368, 35, 61, 23),
    Rect::new(440, 35, 61, 23),
];
const EDIT: [(&str, usize); 4] = [
    ("Na&me:", 64),
    ("Base &URL:", 2048),
    ("API &key:", 8192),
    ("M&odel:", 512),
];
const BUTTONS: [(usize, &str); 5] = [
    (NEW, "&New"),
    (DELETE, "&Delete"),
    (LIST, "Get &List"),
    (SAVE, "&Save && Use"),
    (CANCEL, "Cancel"),
];
const PROMPT: Rect = Rect::new(88, 89, 344, 122);
const YES: Rect = Rect::new(171, 171, 84, 23);
const NO: Rect = Rect::new(265, 171, 84, 23);

pub(super) enum Outcome {
    None,
    Cancel,
    Save(Vec<Provider>, usize),
    List(Provider),
    Paste,
    Copy(String),
}

#[derive(Clone, Copy)]
enum Change {
    Switch(Option<usize>),
    Delete(usize),
}

pub(super) struct Settings {
    providers: Vec<Provider>,
    active: usize,
    selected: Option<usize>,
    fields: [Field; 4],
    models: Vec<String>,
    origin: Cell<Rect>,
    focus: usize,
    held: Option<usize>,
    popup: Option<DropList>,
    confirm: Option<Change>,
    yes: bool,
    loading: bool,
    status: String,
    time: u64,
}

impl Settings {
    pub(super) fn new(providers: &[Provider], active: usize) -> Self {
        let active = active.min(providers.len().saturating_sub(1));
        let mut s = Self {
            providers: providers.to_vec(),
            active,
            selected: None,
            fields: [
                Field::default(),
                Field::default(),
                Field::password(),
                Field::default(),
            ],
            models: Vec::new(),
            origin: Cell::new(Rect::new(0, 0, 520, 300)),
            focus: NAME,
            held: None,
            popup: None,
            confirm: None,
            yes: false,
            loading: false,
            status: String::new(),
            time: 0,
        };
        s.load((!providers.is_empty()).then_some(active));
        s
    }

    fn load(&mut self, index: Option<usize>) {
        self.selected = index;
        let p = index.map(|i| &self.providers[i]);
        for (i, field) in self.fields.iter_mut().enumerate() {
            field.set_text(p.map_or("", |p| [&p.name, &p.url, &p.key, &p.model][i]));
        }
        self.models.clear();
        self.status.clear();
        self.focus = if index.is_some() { PROFILE } else { NAME };
    }

    fn draft(&self) -> Provider {
        let text = |i: usize| self.fields[i].text().trim().to_owned();
        Provider {
            name: text(NAME),
            url: text(URL),
            key: text(KEY),
            model: text(MODEL),
        }
    }

    fn activate(&mut self, id: usize) -> Outcome {
        if !self.enabled(id) {
            return Outcome::None;
        }
        match id {
            NEW => self.switch(None),
            DELETE => {
                self.confirm = self.selected.map(Change::Delete);
                self.yes = false;
            }
            CANCEL => return Outcome::Cancel,
            LIST | SAVE => {
                let p = self.draft();
                if let Err(msg) = backend::validate(&p) {
                    self.error(msg);
                    self.focus = URL;
                } else if id == LIST {
                    self.status = "Getting the model list...".into();
                    self.models.clear();
                    self.loading = true;
                    self.focus = CANCEL;
                    return Outcome::List(p);
                } else if p.name.is_empty()
                    || self.providers.iter().enumerate().any(|(i, other)| {
                        Some(i) != self.selected
                            && other.name.trim().to_lowercase() == p.name.to_lowercase()
                    })
                {
                    self.error("Enter a unique provider name.".into());
                    self.focus = NAME;
                    self.fields[NAME].select_all();
                } else if p.model.is_empty() {
                    self.error("Type a model ID or choose Get List.".into());
                    self.focus = MODEL;
                } else {
                    let mut providers = self.providers.clone();
                    let index = self.selected.unwrap_or(providers.len());
                    if index == providers.len() {
                        providers.push(p);
                    } else {
                        providers[index] = p;
                    }
                    return Outcome::Save(providers, index);
                }
            }
            PROFILE | URL | MODEL => self.open_list(id),
            _ => {}
        }
        Outcome::None
    }

    fn switch(&mut self, index: Option<usize>) {
        if self.selected == index {
            return;
        }
        let p = self.draft();
        let dirty = match self.selected {
            Some(i) => self.providers[i] != p,
            None => p != Provider::default(),
        };
        if dirty {
            self.confirm = Some(Change::Switch(index));
            self.yes = false;
        } else {
            self.load(index);
        }
    }

    fn confirm_event(&mut self, e: Event, change: Change) -> Outcome {
        let r = self.origin.get();
        let accept = match e {
            Event::Key(Key::Escape, _) => false,
            Event::Key(Key::Tab | Key::Left | Key::Right, _) => {
                self.yes = !self.yes;
                return Outcome::None;
            }
            Event::Key(Key::Enter | Key::Space, _) => self.yes,
            Event::Down(x, y, Mouse::Left, ..) if YES.contains(x - r.x, y - r.y) => true,
            Event::Down(x, y, Mouse::Left, ..)
                if NO.contains(x - r.x, y - r.y)
                    || Rect::new(PROMPT.x + 6, PROMPT.y + 5, 18, 18).contains(x - r.x, y - r.y) =>
            {
                false
            }
            _ => return Outcome::None,
        };
        self.confirm = None;
        if accept {
            match change {
                Change::Switch(index) => self.load(index),
                Change::Delete(index) => {
                    let mut providers = self.providers.clone();
                    providers.remove(index);
                    let active = (self.active - usize::from(index < self.active))
                        .min(providers.len().saturating_sub(1));
                    return Outcome::Save(providers, active);
                }
            }
        }
        Outcome::None
    }

    fn open_list(&mut self, id: usize) {
        let (count, selected) = match id {
            PROFILE => (self.providers.len(), self.selected),
            URL => (
                PRESETS.len(),
                PRESETS
                    .iter()
                    .position(|item| item.1 == self.fields[URL].text()),
            ),
            MODEL => (
                self.models.len(),
                self.models
                    .iter()
                    .position(|m| m == self.fields[MODEL].text()),
            ),
            _ => return,
        };
        if count == 0 {
            return;
        }
        self.focus = id;
        self.popup = Some(DropList::new(
            RECT[id],
            count,
            selected,
            if id == MODEL { 7 } else { 10 },
        ));
    }

    fn select(&mut self, index: usize) {
        match self.focus {
            PROFILE => self.switch(Some(index)),
            URL => {
                let (name, url) = PRESETS[index];
                if self.fields[NAME].text().is_empty()
                    || PRESETS
                        .iter()
                        .any(|item| item.0 == self.fields[NAME].text())
                {
                    self.fields[NAME].set_text(name);
                }
                if self.fields[URL].text() != url {
                    self.fields[URL].set_text(url);
                    self.endpoint_changed();
                    self.fields[MODEL].set_text("");
                }
                self.focus = if url.starts_with("http://localhost:") {
                    MODEL
                } else {
                    KEY
                };
                self.fields[self.focus].select_all();
            }
            MODEL => {
                self.fields[MODEL].set_text(&self.models[index]);
                self.status.clear();
            }
            _ => {}
        }
    }

    fn endpoint_changed(&mut self) {
        self.models.clear();
        if !self.fields[KEY].text().is_empty() {
            self.status = "The address changed. Enter the API key for this server.".into();
        }
        // Clear undo history even if the user emptied the field first.
        self.fields[KEY].set_text("");
    }

    pub(super) fn result(&mut self, result: Result<Vec<String>, String>) {
        self.loading = false;
        self.focus = MODEL;
        match result {
            Ok(models) if !models.is_empty() => {
                self.models = models;
                self.status = format!(
                    "{} models. Choose a model or type its ID.",
                    self.models.len()
                );
                self.open_list(MODEL);
            }
            Ok(_) => self.error("No models listed. Type the model ID.".into()),
            Err(msg) => self.error(msg),
        }
    }
    pub(super) fn error(&mut self, msg: String) {
        self.loading = false;
        self.status = msg;
    }

    fn enabled(&self, id: usize) -> bool {
        if self.loading {
            return id == CANCEL;
        }
        match id {
            PROFILE => !self.providers.is_empty(),
            NEW | DELETE => self.selected.is_some(),
            _ => true,
        }
    }
    fn arrow(&self, id: usize) -> bool {
        id == URL || id == MODEL && !self.models.is_empty()
    }
    fn editor(&self, id: usize) -> Rect {
        let mut r = RECT[id];
        if self.arrow(id) {
            r.w -= 16;
        }
        let at = self.origin.get();
        r.offset(at.x, at.y)
    }

    pub(super) fn event(&mut self, e: Event) -> Outcome {
        if let Event::Tick(time) = e {
            self.time = time;
            return Outcome::None;
        }
        // The desktop routes all keyboard messages to the modal dialog.
        // A close shortcut dismisses only its topmost prompt or popup.
        let e = match e {
            Event::Key(Key::Char('w'), m) if m.cmd => Event::Key(Key::Escape, m),
            Event::Key(Key::F(4), m) if m.alt => Event::Key(Key::Escape, m),
            other => other,
        };
        if let Some(change) = self.confirm {
            return self.confirm_event(e, change);
        }
        let origin = self.origin.get();
        if let Some(popup) = &mut self.popup {
            match popup.event(&e, origin) {
                DropResult::Pending => {}
                DropResult::Cancel => self.popup = None,
                DropResult::Select(i) => {
                    self.popup = None;
                    self.select(i);
                }
            }
            return Outcome::None;
        }
        match e {
            Event::Key(Key::Escape, _) => return Outcome::Cancel,
            Event::Key(Key::Tab, m) => {
                let step = if m.shift { RECT.len() - 1 } else { 1 };
                loop {
                    self.focus = (self.focus + step) % RECT.len();
                    if self.enabled(self.focus) {
                        break;
                    }
                }
                if self.focus < EDIT.len() {
                    self.fields[self.focus].select_all();
                }
                return Outcome::None;
            }
            Event::Key(Key::Char(ch), m) if m.alt => {
                let id = match ch.to_ascii_lowercase() {
                    'p' => PROFILE,
                    'n' => NEW,
                    'd' => DELETE,
                    'm' => NAME,
                    'u' => URL,
                    'k' => KEY,
                    'o' => MODEL,
                    'l' => LIST,
                    's' => SAVE,
                    _ => return Outcome::None,
                };
                if self.enabled(id) {
                    self.focus = id;
                    if id < EDIT.len() {
                        self.fields[id].select_all();
                    } else {
                        return self.activate(id);
                    }
                }
                return Outcome::None;
            }
            Event::Key(Key::F(4) | Key::Up | Key::Down, _) if !self.loading => {
                self.open_list(self.focus);
                return Outcome::None;
            }
            Event::Key(Key::Enter, _) => {
                return self.activate(if self.focus < EDIT.len() || self.focus == PROFILE {
                    SAVE
                } else {
                    self.focus
                });
            }
            Event::Key(Key::Space, _) if self.focus >= EDIT.len() => {
                return self.activate(self.focus);
            }
            Event::Down(x, y, Mouse::Left, ..) => {
                let (x, y) = (x - origin.x, y - origin.y);
                if Rect::new(6, 5, 18, 18).contains(x, y) {
                    return Outcome::Cancel;
                }
                let Some(id) = RECT.iter().position(|r| r.contains(x, y)) else {
                    return Outcome::None;
                };
                if !self.enabled(id) {
                    return Outcome::None;
                }
                self.focus = id;
                if id == PROFILE || self.arrow(id) && x >= RECT[id].right() - 17 {
                    self.open_list(id);
                    return Outcome::None;
                }
                if id >= EDIT.len() {
                    self.held = Some(id);
                    return Outcome::None;
                }
            }
            Event::Up(x, y, Mouse::Left, _) => {
                if let Some(id) = self.held.take()
                    && RECT[id].contains(x - origin.x, y - origin.y)
                {
                    return self.activate(id);
                }
            }
            Event::Blur => self.held = None,
            _ => {}
        }
        if self.focus < EDIT.len() && !self.loading {
            let id = self.focus;
            let r = self.editor(id);
            let old = self.fields[id].text().to_owned();
            let action = self.fields[id].event(&e, r, EDIT[id].1, self.time);
            if old != self.fields[id].text() {
                self.status.clear();
                if id == URL {
                    self.endpoint_changed();
                }
                if id == KEY {
                    self.models.clear();
                }
            }
            return match action {
                Action::Paste => Outcome::Paste,
                Action::Copy(text) => Outcome::Copy(text),
                _ => Outcome::None,
            };
        }
        Outcome::None
    }

    pub(super) fn draw(&self, c: &mut Canvas, client: Rect) {
        let r = Rect::new((client.w - 520) / 2, (client.h - 300) / 2, 520, 300);
        self.origin.set(r);
        let r = r.offset(client.x, client.y);
        let at = |b: Rect| b.offset(r.x, r.y);
        let active = self.confirm.is_none();
        let focused = |id| active && self.focus == id && self.popup.is_none();
        frame(c, r, "Pi - Provider Settings", active);
        label(c, r.x + 19, r.y + 40, "&Provider:");
        combo(
            c,
            at(RECT[PROFILE]),
            self.selected
                .map_or("(New provider)", |i| &self.providers[i].name),
            focused(PROFILE),
            false,
        );
        c.line(r.x + 19, r.y + 65, r.x + 500, r.y + 65, DARK);
        for (i, (text, _)) in EDIT.iter().enumerate() {
            let b = at(RECT[i]);
            label(c, r.x + 19, b.y + 4, text);
            self.fields[i].draw(
                c,
                self.editor(i).offset(client.x, client.y),
                focused(i),
                self.time,
            );
            if self.arrow(i) {
                combo_arrow(c, Rect::new(b.right() - 17, b.y, 17, b.h));
            }
        }
        for (id, text) in BUTTONS {
            c.button_with(
                at(RECT[id]),
                text,
                ButtonStyle {
                    default: id == SAVE,
                    focused: focused(id),
                    pressed: self.held == Some(id),
                    disabled: !self.enabled(id),
                    ..ButtonStyle::default()
                },
            );
        }
        let hint = if self.status.is_empty() {
            &format!(
                "Choose a server from the Base URL list or enter an OpenAI-compatible address. Type a model ID or use Get List. {}",
                crate::platform::words::PI_KEYS
            )
        } else {
            &self.status
        };
        let info = at(Rect::new(19, 199, 482, 50));
        c.push_clip(info);
        let mut line = String::new();
        let mut y = info.y;
        for word in hint.split_whitespace() {
            if !line.is_empty()
                && LABEL.width(&line) + LABEL.width(word) + LABEL.advance(' ') > info.w
            {
                c.text(info.x, y, &line, LABEL, BLACK);
                line.clear();
                y += 15;
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        c.text(info.x, y, &line, LABEL, BLACK);
        c.pop_clip();
        if let Some(popup) = &self.popup {
            if self.focus == URL {
                let labels: Vec<_> = PRESETS
                    .iter()
                    .map(|(name, url)| format!("{name}    {url}"))
                    .collect();
                popup.draw(c, r, |i| &labels[i]);
            } else {
                popup.draw(c, r, |i| {
                    if self.focus == PROFILE {
                        &self.providers[i].name
                    } else {
                        &self.models[i]
                    }
                });
            }
        }
        if let Some(change) = self.confirm {
            let (title, desc, accept) = match change {
                Change::Delete(_) => (
                    "Delete Provider",
                    "Delete this provider and its saved API key?",
                    "Delete",
                ),
                Change::Switch(_) => (
                    "Unsaved Changes",
                    "Discard changes to this provider?",
                    "Discard",
                ),
            };
            frame(c, at(PROMPT), title, true);
            c.center(
                at(Rect::new(PROMPT.x + 10, PROMPT.y + 36, PROMPT.w - 20, 20)),
                desc,
                LABEL,
                BLACK,
            );
            button(c, at(YES), accept, self.yes, true, self.yes);
            button(c, at(NO), "Cancel", !self.yes, true, !self.yes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Mods;

    fn key(k: Key) -> Event {
        Event::Key(k, Mods::default())
    }
    fn alt(ch: char) -> Event {
        Event::Key(
            Key::Char(ch),
            Mods {
                alt: true,
                ..Mods::default()
            },
        )
    }
    fn shortcut(ch: char) -> Event {
        Event::Key(
            Key::Char(ch),
            Mods {
                cmd: true,
                ..Mods::default()
            },
        )
    }

    fn provider(name: &str) -> Provider {
        Provider {
            name: name.into(),
            url: "https://example.test/v1".into(),
            key: "example".into(),
            model: "test".into(),
        }
    }

    #[test]
    fn add_provider_from_preset_and_pick_a_model() {
        let mut s = Settings::new(&[provider("Main")], 0);
        let mut c = Canvas::new(640, 480);
        s.draw(&mut c, Rect::new(19, 30, 604, 369));
        let click = |s: &mut Settings, x: i32, y: i32| {
            let r = s.origin.get();
            s.event(Event::Down(
                r.x + x,
                r.y + y,
                Mouse::Left,
                Mods::default(),
                1,
            ));
            s.event(Event::Up(r.x + x, r.y + y, Mouse::Left, Mods::default()))
        };
        click(&mut s, 395, 47);
        assert!(s.fields[KEY].text().is_empty());
        click(&mut s, 494, 116);
        click(&mut s, 115, 130 + 6 * 13);
        assert_eq!(s.fields[NAME].text(), "Ollama");
        let Outcome::List(p) = click(&mut s, 459, 178) else {
            panic!()
        };
        assert_eq!(p.url, "http://localhost:11434/v1");
        assert!(p.key.is_empty());
        assert!(matches!(s.event(alt('s')), Outcome::None));
        s.result(Ok(vec!["a".into(), "b".into()]));
        s.event(key(Key::Down));
        s.event(key(Key::Enter));
        let Outcome::Save(saved, 1) = click(&mut s, 360, 269) else {
            panic!()
        };
        assert_eq!(saved[1].model, "b");
        assert!(saved[0] == provider("Main"));
    }

    #[test]
    fn keyboard_add_manual_model_and_cancel_changes() {
        let mut s = Settings::new(&[], 0);
        s.event(Event::Text("Test".into()));
        s.event(key(Key::Tab));
        s.event(Event::Text("http://example.test".into()));
        assert!(matches!(s.event(alt('l')), Outcome::None));
        assert!(!s.status.is_empty());
        s.event(shortcut('a'));
        s.event(Event::Text("https://example.test".into()));
        s.event(key(Key::Tab));
        assert!(matches!(s.event(shortcut('v')), Outcome::Paste));
        s.event(Event::Paste("example".into()));
        s.event(alt('l'));
        s.result(Err("No models".into()));
        s.event(Event::Text("my-model".into()));
        let Outcome::Save(saved, 0) = s.event(key(Key::Enter)) else {
            panic!()
        };
        assert_eq!(saved[0].model, "my-model");
        assert_eq!(saved[0].key, "example");
        let mut s = Settings::new(&saved, 0);
        s.event(alt('m'));
        s.event(Event::Text("Edited".into()));
        assert!(matches!(s.event(key(Key::Escape)), Outcome::Cancel));
        assert_eq!(s.providers[0].name, "Test");
    }

    #[test]
    fn secret_is_masked_not_copied_and_bound_to_the_address() {
        let render = |secret: &str| {
            let mut p = provider("Local");
            p.key = secret.into();
            let mut s = Settings::new(&[p], 0);
            let mut c = Canvas::new(640, 480);
            s.event(alt('k'));
            s.draw(&mut c, Rect::new(20, 30, 600, 390));
            assert!(matches!(s.event(shortcut('c')), Outcome::None));
            assert!(matches!(s.event(shortcut('x')), Outcome::None));
            s.event(alt('u'));
            s.event(Event::Text("https://different.test".into()));
            s.event(alt('k'));
            s.event(shortcut('z'));
            assert!(s.fields[KEY].text().is_empty());
            c.pixels
        };
        assert!(render("WWWWWW") == render("iiiiii"));
    }

    #[test]
    fn close_shortcuts_dismiss_the_topmost_dialog_only() {
        let mut s = Settings::new(&[provider("Default")], 0);
        s.event(alt('d'));
        assert!(matches!(s.event(shortcut('w')), Outcome::None));
        assert!(s.confirm.is_none());
        s.event(alt('p'));
        let close = Event::Key(
            Key::F(4),
            Mods {
                alt: true,
                ..Mods::default()
            },
        );
        assert!(matches!(s.event(close.clone()), Outcome::None));
        assert!(s.popup.is_none());
        assert!(matches!(s.event(close), Outcome::Cancel));
        assert!(matches!(s.event(shortcut('w')), Outcome::Cancel));
    }

    #[test]
    fn switching_requires_discard_and_delete_defaults_to_cancel() {
        let mut s = Settings::new(&[provider("A"), provider("B")], 1);
        s.event(alt('m'));
        s.event(Event::Text("a".into()));
        assert!(matches!(s.event(alt('s')), Outcome::None));
        assert!(!s.status.is_empty());
        s.event(alt('p'));
        s.event(key(Key::Home));
        s.event(key(Key::Enter));
        assert!(s.confirm.is_some());
        s.event(key(Key::Tab));
        s.event(key(Key::Enter));
        assert_eq!(s.selected, Some(0));
        assert!(matches!(s.event(key(Key::Enter)), Outcome::Save(_, 0)));
        s.event(alt('d'));
        assert!(matches!(s.event(key(Key::Enter)), Outcome::None));
        s.event(alt('d'));
        s.event(key(Key::Left));
        let Outcome::Save(items, 0) = s.event(key(Key::Enter)) else {
            panic!()
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "B");
    }
}
