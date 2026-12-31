use super::*;
#[test]
fn program_manager_group_and_clock_placement_survive_restart() {
    let folder = std::env::temp_dir().join(format!("plausible-restart-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let profile = folder.join("PROGMAN.INI");
    let start = || Desktop::start(640, 480, Some(profile.clone()));
    let (manager, clock);
    {
        let mut d = start();
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        let client = d.active_client().unwrap();
        d.event(Input::Down(
            client.x + 100,
            client.y + 101,
            Mouse::Left,
            ctrl,
        ));
        d.event(Input::Move(client.x + 160, client.y + 11, ctrl));
        d.event(Input::Up(client.x + 160, client.y + 11, Mouse::Left, ctrl));
        for app in [Kind::Manager, Kind::Clock] {
            d.launch(app);
            let c = d.active_client().unwrap();
            let p = (c.x + 99, c.y - 30);
            d.event(Input::Down(p.0, p.1, Mouse::Left, Mods::default()));
            d.event(Input::Move(p.0 + 16, p.1 + 18, Mods::default()));
            d.event(Input::Up(p.0 + 16, p.1 + 18, Mouse::Left, Mods::default()));
            assert_eq!(d.active_client().unwrap(), c.offset(16, 18));
        }
        clock = d.active_client();
        d.launch(Kind::Manager);
        manager = d.active_client();
    }
    {
        let mut d = start();
        assert_eq!(
            d.active_kind(),
            Some(Kind::Files),
            "StartUp group launches on next session"
        );
        d.launch(Kind::Manager);
        assert_eq!(d.active_client(), manager);
        d.launch(Kind::Clock);
        assert_eq!(d.active_client(), clock);
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn clock_topmost_is_independent_of_focus_and_iconic_state() {
    let mut d = Desktop::new(640, 480);
    let toggle = |d: &mut Desktop| {
        d.event(Input::Key(
            Key::Space,
            Mods {
                alt: true,
                ..Default::default()
            },
        ));
        d.event(Input::Key(Key::Char('t'), Mods::default()));
    };
    d.launch(Kind::Clock);
    let clock = d.active().unwrap();
    toggle(&mut d);
    assert!(d.win(clock).app.always_on_top());
    d.launch(Kind::Notepad);
    let note = d.active().unwrap();
    assert_eq!(d.hit(140, 100), Some(clock));
    d.event(Input::Text("test".into()));
    assert!(d.win(note).app.dirty());
    d.minimize(clock);
    assert_eq!(d.hit(140, 100), Some(note));
    d.activate(clock);
    d.activate(note);
    assert_eq!(d.hit(140, 100), Some(clock));
    d.activate(clock);
    toggle(&mut d);
    d.activate(note);
    assert_eq!(d.hit(140, 100), Some(note));
}

#[test]
fn minimized_icon_selection_opens_system_menu_and_drag_does_not() {
    let mut d = Desktop::standalone(Kind::Notepad);
    let note = d.active().unwrap();
    d.minimize(note);
    let r = d.win(note).icon.unwrap();
    let (x, y) = (r.x + r.w / 2, r.y + 15);
    let m = Mods::default();
    d.event(Input::Down(x, y, Mouse::Left, m));
    d.event(Input::Move(x + 12, y - 14, m));
    d.event(Input::Up(x + 12, y - 14, Mouse::Left, m));
    assert!(d.popup.is_none());
    assert_eq!(d.win(note).icon, Some(r.offset(12, -14)));
    d.event(Input::Down(x + 12, y - 14, Mouse::Left, m));
    d.event(Input::Up(x + 12, y - 14, Mouse::Left, m));
    assert_eq!(d.menu_focus, Some(Focus::System));
    d.event(Input::Key(Key::Char('r'), m));
    assert_eq!(d.active(), Some(note));
}

#[test]
fn pi_launches_from_main_and_uses_native_workspace_picker() {
    crate::control::use_brand();
    let mut desktop = Desktop::new(640, 480);
    let client = desktop.active_client().unwrap();
    let icon = crate::manager::Manager::native()
        .icon_rect(Kind::Pi, client.w, client.h)
        .unwrap();
    let (x, y) = (client.x + icon.x + 16, client.y + icon.y + 16);
    for _ in 0..2 {
        desktop.event(Input::Down(x, y, Mouse::Left, Mods::default()));
        desktop.event(Input::Up(x, y, Mouse::Left, Mods::default()));
    }
    assert_eq!(desktop.active_kind(), Some(Kind::Pi));
    let id = desktop.active().unwrap();
    let client = desktop.active_client().unwrap();
    assert!(client.w >= 530 && client.h >= 315);
    assert!(client.right() <= 640 && client.bottom() <= 480);
    let (w, h) = desktop.win(id).min_size;
    let min = crate::chrome::client(Rect::new(0, 0, w, h), true);
    assert!(min.w >= 530 && min.h >= 315);
    assert!(matches!(
        desktop.event(Input::Tick(200)).as_slice(),
        [HostAction::Redraw]
    ));
    let (x, y) = (client.right() - 60, client.y + 18);
    let actions = desktop.event(Input::Down(x, y, Mouse::Left, Mods::default()));
    assert!(matches!(actions.as_slice(), [HostAction::Folder]));
    assert!(!desktop.file_dialog_open());
    desktop.event(Input::Opened(None));
    assert!(desktop.picker.is_none());
    desktop.event(Input::Key(Key::F(1), Mods::default()));
    assert_eq!(desktop.active_kind(), Some(Kind::Pi));
    assert!(desktop.dialog.is_some());
}

#[test]
fn janus_launches_from_main_and_only_forwards_explicit_web_links() {
    crate::control::use_brand();
    let mut d = Desktop::new(640, 480);
    d.welcome();
    assert_eq!(d.active_kind(), Some(Kind::Manager));
    let client = d.active_client().unwrap();
    let icon = crate::manager::Manager::native()
        .icon_rect(Kind::Browser, client.w, client.h)
        .unwrap();
    let (x, y) = (client.x + icon.x + 16, client.y + icon.y + 16);
    for _ in 0..2 {
        d.event(Input::Down(x, y, Mouse::Left, Mods::default()));
        d.event(Input::Up(x, y, Mouse::Left, Mods::default()));
    }
    assert_eq!(d.active_kind(), Some(Kind::Browser));
    let id = d.active().unwrap();
    assert_eq!(d.win(id).normal, Rect::new(0, 0, 640, 480));
    let r = d.active_client().unwrap();
    let url = "https://win.pdl.wtf/";
    d.handle_action(id, Action::Browse("file:///tmp/a".into()), r, false);
    d.handle_action(id, Action::Browse(url.into()), r, true);
    assert!(d.host.is_empty());
    d.handle_action(id, Action::Browse(url.into()), r, false);
    assert!(matches!(d.host.as_slice(), [HostAction::Browse(text)] if text==url));
}

#[test]
fn welcome_runs_once_without_writing_program_manager_settings() {
    // Start an offline instance first, so welcome reactivates that window
    // without making the test depend on a website or a live profile.
    let mut desktop = Desktop::new(640, 480);
    desktop.launch(Kind::Browser);
    desktop.launch(Kind::Manager);
    let dir = std::env::temp_dir().join(format!(
        "plausible-welcome-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let profile = dir.join("PROGMAN.INI");
    desktop.profile = Some(profile.clone());
    desktop.welcome();
    assert_eq!(desktop.active_kind(), Some(Kind::Browser));
    desktop.launch(Kind::Manager);
    desktop.welcome();
    assert_eq!(desktop.active_kind(), Some(Kind::Manager));
    assert!(!profile.exists());
    std::fs::remove_file(dir.join("browser-welcome.seen")).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn the_desktop_is_heard_and_the_sound_switch_silences_it() {
    use crate::sound::{Cue, heard};
    let mods = Mods::default();
    let alt = Mods { alt: true, ..mods };
    let mut d = Desktop::new(1066, 800);
    heard();
    d.launch(Kind::Clock);
    d.event(Input::Tick(40));
    assert!(heard().is_empty());
    let mut hear = |input: Input| {
        d.event(input);
        heard()
    };
    assert_eq!(hear(Input::Key(Key::Char('s'), alt)), [Cue::Menu]);
    assert_eq!(hear(Input::Key(Key::Down, mods)), [Cue::Tick]);
    assert_eq!(hear(Input::Key(Key::Escape, mods)), [Cue::Select]);
    let cmd = Mods { cmd: true, ..mods };
    assert_eq!(hear(Input::Key(Key::Char('m'), cmd)), [Cue::Minimize]);
    assert_eq!(hear(Input::About), [Cue::Notice]);
    assert_eq!(hear(Input::Key(Key::Enter, mods)), [Cue::Press]);
    assert_eq!(hear(Input::Tick(80)), []);
    // Toggle Control Panel -> Settings -> Sound off, then confirm silence.
    d.launch(Kind::Control);
    d.event(Input::Key(Key::Char('s'), alt));
    d.event(Input::Key(Key::Char('s'), mods));
    d.event(Input::Key(Key::Space, mods));
    d.event(Input::Key(Key::Enter, mods));
    assert!(!crate::control::sound_enabled());
    heard();
    d.event(Input::About);
    assert_eq!(heard(), []);
    d.event(Input::Key(Key::Enter, mods));
    assert_eq!(heard(), []);
    // Restore default on this thread.
    d.event(Input::Key(Key::Char('s'), alt));
    d.event(Input::Key(Key::Char('s'), mods));
    d.event(Input::Key(Key::Space, mods));
    d.event(Input::Key(Key::Enter, mods));
    assert!(crate::control::sound_enabled());
}

#[test]
fn help_menus_open_the_right_book_and_prompt_stays_separate() {
    let mods = Mods::default();
    let alt = Mods { alt: true, ..mods };
    for kind in [
        Kind::Calendar,
        Kind::Cardfile,
        Kind::Terminal,
        Kind::Recorder,
        Kind::Packager,
        Kind::Files,
        Kind::Print,
    ] {
        for (shortcut, expected) in [('c', kind), ('s', kind), ('h', Kind::Help)] {
            let mut d = Desktop::new(640, 480);
            d.launch(kind);
            d.event(Input::Key(Key::Char('h'), alt));
            d.event(Input::Key(Key::Char(shortcut), mods));
            let help_id = d.active().unwrap();
            assert_eq!(d.win(help_id).kind, Kind::Help, "{kind:?} {shortcut}");
            assert_eq!(
                d.win(help_id).help_for,
                Some(expected),
                "{kind:?} {shortcut}"
            );
        }
    }
    // MS-DOS Prompt keeps its own short Help menu.
    let mut d = Desktop::new(640, 480);
    d.launch(Kind::Prompt);
    let id = d.active().unwrap();
    let help_items: Vec<&str> = d
        .win(id)
        .app
        .menus()
        .into_iter()
        .find(|(t, _)| menu::plain(t) == "Help")
        .unwrap()
        .1
        .into_iter()
        .map(|it| it.label)
        .collect();
    assert_eq!(help_items, ["&Contents", "", "&About MS-DOS Prompt..."]);
}

#[test]
fn a_game_opens_in_the_middle_of_a_large_desktop() {
    let mut d = Desktop::new(1066, 800);
    d.launch(Kind::Game(crate::games::Game::Ski));
    let r = d.active_client().unwrap();
    assert!((r.x + r.w / 2 - 533).abs() < 8, "{r:?}");
    assert!((r.y + r.h / 2 - 400).abs() < 40, "{r:?}");
}

#[test]
fn screen_saver_starts_after_delay_and_swallows_waking_input() {
    let mods = Mods::default();
    let alt = Mods { alt: true, ..mods };
    let mut d = Desktop::new(640, 480);
    // Open Control Panel -> Settings -> Desktop -> choose Starfield, 1 min delay, OK.
    d.launch(Kind::Control);
    d.event(Input::Key(Key::Char('s'), alt));
    d.event(Input::Key(Key::Char('d'), mods));
    d.event(Input::Key(Key::Char('a'), alt));
    d.event(Input::Key(Key::Down, mods));
    d.event(Input::Key(Key::Char('d'), alt));
    d.event(Input::Key(Key::Backspace, mods));
    d.event(Input::Text("1".into()));
    d.event(Input::Key(Key::Enter, mods));
    assert_eq!(
        crate::control::screen_saver(),
        (crate::control::Saver::Starfield, 60_000)
    );

    // Open Notepad to confirm waking keystroke never reaches it.
    d.launch(Kind::Notepad);
    let np = d.active().unwrap();
    assert!(!d.win(np).app.dirty());
    d.event(Input::Tick(1_000));
    assert!(d.saver.is_none());
    d.event(Input::Tick(61_000));
    assert!(d.saver.is_some());

    // Pressing 'a' wakes the desktop and is swallowed by the saver.
    d.event(Input::Key(Key::Char('a'), mods));
    assert!(d.saver.is_none());
    d.event(Input::Text("a".into()));
    assert!(!d.win(np).app.dirty());

    // Deterministic frames from the same seed.
    d.event(Input::Tick(122_000));
    assert!(d.saver.is_some());
    let first = d.render().pixels.clone();
    d.event(Input::Key(Key::Escape, mods));
    assert!(d.saver.is_none());
    d.event(Input::Tick(200_000));
    assert!(d.saver.is_some());
    let second = d.render().pixels.clone();
    assert_eq!(first, second);
    // Restore default on this thread.
    d.event(Input::Key(Key::Escape, mods));
}
