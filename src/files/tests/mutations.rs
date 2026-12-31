//! All source, destination, link and race participants are temporary,
//! isolated artifacts. Drive aliases are rooted in Scratch, never $HOME.
use super::*;
use std::os::unix::fs::symlink;

fn choose(f: &mut Files, name: &str) {
    if f.focus != Focus::Directory {
        command(f, "dir");
    }
    key(f, Key::Home);
    text(f, name);
    assert_eq!(f.operation_source(), Some(name));
}

fn review(f: &mut Files, cmd: &'static str, to: &str) {
    let action = match cmd {
        "copy" => key(f, Key::F(8)),
        "move" => key(f, Key::F(7)),
        _ => command(f, cmd),
    };
    assert!(matches!(action, Action::None), "{action:?}");
    assert!(f.inactive_title());
    text(f, to);
    let action = key(f, Key::Enter);
    assert!(matches!(action, Action::None), "{action:?}");
    assert!(f.inactive_title());
}

fn finish(f: &mut Files) -> Action {
    let start = Instant::now();
    loop {
        let action = f.event(Event::Tick(300), CLIENT.w, CLIENT.h);
        if f.operation.is_none() {
            if f.pending.is_some() {
                ready(f);
            }
            return action;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "file operation did not return"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn yes(f: &mut Files) {
    key(f, Key::Char('y'));
    let action = finish(f);
    assert!(matches!(action, Action::None), "{action:?}");
}

#[test]
fn confirmed_create_copy_rename_move_refresh_real_directory() {
    let dir = Scratch::new();
    let src = dir.0.join("source.txt");
    let contents = (0..250_000).map(|i| (i % 241) as u8).collect::<Vec<_>>();
    write(&src, &contents).unwrap();
    let mut f = dir.files();

    review(&mut f, "mkdir", r"destination\inside");
    assert!(!dir.0.join("destination").exists());
    yes(&mut f);
    let inside = dir.0.join("destination/inside");
    assert!(inside.is_dir());

    choose(&mut f, "source.txt");
    review(&mut f, "copy", "copy 1.txt");
    let copy = dir.0.join("copy 1.txt");
    assert!(!copy.exists());
    yes(&mut f);
    assert_eq!(f.selected_path(), Some(copy.clone()));
    assert_eq!(fs::read(&copy).unwrap(), contents);

    review(&mut f, "rename", r#""renamed file.txt""#);
    let renamed = dir.0.join("renamed file.txt");
    assert!(copy.is_file());
    yes(&mut f);
    assert_eq!(f.selected_path(), Some(renamed.clone()));
    assert!(!copy.exists());
    assert_eq!(fs::read(&renamed).unwrap(), contents);

    review(&mut f, "move", r"destination\inside");
    yes(&mut f);
    assert!(!renamed.exists());
    assert_eq!(fs::read(inside.join("renamed file.txt")).unwrap(), contents);
    assert_eq!(fs::read(src).unwrap(), contents);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}

#[test]
fn cancel_no_paste_and_clipboard_cannot_commit_file_changes() {
    let dir = Scratch::new();
    write(dir.0.join("one.txt"), b"original").unwrap();
    let mut f = dir.files();
    choose(&mut f, "one.txt");
    let to = dir.0.join("two.txt");
    for op in ["mkdir", "move", "rename", "copy"] {
        command(&mut f, op);
        f.event(Event::Paste("two.txt".into()), CLIENT.w, CLIENT.h);
        key(&mut f, Key::Enter);
        assert!(!to.exists());
        // The default confirmation button is No. Enter returns to editing.
        key(&mut f, Key::Enter);
        assert!(f.inactive_title());
        assert!(!to.exists());
        key(&mut f, Key::Escape);
        assert!(!f.inactive_title());
        review(&mut f, op, "two.txt");
        key(&mut f, Key::Escape);
        assert!(!f.inactive_title());
        assert!(!to.exists());
    }
    key(&mut f, Key::F(8));
    modified_key(
        &mut f,
        Key::Char('c'),
        Mods {
            alt: true,
            ..Default::default()
        },
    );
    assert!(
        matches!(key(&mut f,Key::Enter),Action::Copy(path) if std::path::Path::new(&path)==dir.0.join("one.txt"))
    );
    assert!(!f.inactive_title());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    assert_eq!(fs::read(dir.0.join("one.txt")).unwrap(), b"original");
}

#[test]
fn conflicting_names_created_during_confirmation_are_preserved() {
    for op in ["mkdir", "move", "rename", "copy"] {
        let dir = Scratch::new();
        write(dir.0.join("one.txt"), b"original").unwrap();
        let mut f = dir.files();
        choose(&mut f, "one.txt");
        review(&mut f, op, "two.txt");
        write(dir.0.join("two.txt"), b"newcomer").unwrap();
        key(&mut f, Key::Char('y'));
        assert!(matches!(finish(&mut f), Action::Message(_, _)), "{op}");
        assert_eq!(fs::read(dir.0.join("two.txt")).unwrap(), b"newcomer");
        assert_eq!(fs::read(dir.0.join("one.txt")).unwrap(), b"original");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }
}

#[test]
fn replacement_sources_and_parent_directories_are_rejected() {
    for replace_parent in [false, true] {
        let dir = Scratch::new();
        write(dir.0.join("one.txt"), b"original").unwrap();
        create_dir(dir.0.join("target")).unwrap();
        let mut f = dir.files();
        choose(&mut f, "one.txt");
        review(&mut f, "move", "target/moved.txt");
        if replace_parent {
            fs::rename(dir.0.join("target"), dir.0.join("other")).unwrap();
            create_dir(dir.0.join("target")).unwrap();
        } else {
            fs::rename(dir.0.join("one.txt"), dir.0.join("other.txt")).unwrap();
            write(dir.0.join("one.txt"), b"replacement").unwrap();
        }
        key(&mut f, Key::Char('y'));
        assert!(matches!(finish(&mut f), Action::Message(_, _)));
        assert!(dir.0.join("one.txt").is_file());
        assert!(!dir.0.join("target/moved.txt").exists());
        assert!(!dir.0.join("other/moved.txt").exists());
    }
}

#[test]
fn symlinks_multiple_files_and_nonlocal_rename_fail_closed() {
    let dir = Scratch::new();
    create_dir(dir.0.join("child")).unwrap();
    write(dir.0.join("one.txt"), b"original").unwrap();
    write(dir.0.join("two.txt"), b"other").unwrap();
    symlink("one.txt", dir.0.join("link.txt")).unwrap();
    symlink("child", dir.0.join("alias")).unwrap();
    let mut f = dir.files();
    command(&mut f, "select_all");
    assert!(matches!(command(&mut f, "move"), Action::Message(_, _)));
    assert!(!f.inactive_title());
    choose(&mut f, "one.txt");
    for (op, to) in [
        ("copy", "link.txt"),
        ("copy", "alias/cloned"),
        ("move", "alias"),
        ("rename", "child/moved"),
        ("mkdir", "alias/nested"),
        ("mkdir", "child"),
        ("rename", "two.txt"),
        ("copy", "bad*.txt"),
    ] {
        command(&mut f, op);
        text(&mut f, to);
        assert!(
            matches!(key(&mut f, Key::Enter), Action::Message(_, _)),
            "{op}, {to}"
        );
        key(&mut f, Key::Escape);
        assert!(!f.inactive_title());
    }
    assert_eq!(fs::read_dir(dir.0.join("child")).unwrap().count(), 0);
    key(&mut f, Key::Home);
    text(&mut f, "link.txt");
    assert!(matches!(command(&mut f, "copy"), Action::Message(_, _)));
    assert_eq!(fs::read(dir.0.join("one.txt")).unwrap(), b"original");
    assert_eq!(fs::read(dir.0.join("two.txt")).unwrap(), b"other");
}

#[test]
fn dos_drive_alias_and_explicit_mouse_confirmation() {
    let dir = Scratch::new();
    create_dir(dir.0.join("Downloads")).unwrap();
    create_dir(dir.0.join("Documents")).unwrap();
    write(dir.0.join("first.bmp"), [1, 2, 3]).unwrap();
    let mut f = dir.files();
    choose(&mut f, "first.bmp");
    command(&mut f, "copy");
    text(&mut f, r"Z:\");
    // OK must receive down and up before confirmation appears.
    let m = Mods::default();
    click(&mut f, 420, 115, 1);
    f.event(Event::Up(420, 115, Mouse::Left, m), CLIENT.w, CLIENT.h);
    let dest = dir.0.join("Downloads/first.bmp");
    assert!(!dest.exists());
    let mut c = Canvas::new(640, 480);
    f.overlay(&mut c, Rect::new(4, 42, 632, 434), 0);
    // The short source and destination paths each occupy at most two lines.
    let yes_y = f.operation.as_ref().unwrap().confirm_yes_for_test().y + 5;
    click(&mut f, 170, yes_y, 1);
    assert!(!dest.exists());
    f.event(Event::Up(170, yes_y, Mouse::Left, m), CLIENT.w, CLIENT.h);
    assert!(matches!(finish(&mut f), Action::None));
    assert_eq!(fs::read(&dest).unwrap(), [1, 2, 3]);
    review(&mut f, "mkdir", r"A:\Work Files");
    yes(&mut f);
    assert!(dir.0.join("Documents/Work Files").is_dir());
}

#[test]
fn copy_preserves_contents_time_and_readonly_without_executable_bits() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Scratch::new();
    let name = r#"file ^ "quoted", here.txt"#;
    let src = dir.0.join(name);
    write(&src, b"input").unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o555)).unwrap();
    let original = fs::metadata(&src).unwrap();
    let mut f = dir.files();
    choose(&mut f, name);
    review(&mut f, "copy", "private.txt");
    yes(&mut f);
    let dest = dir.0.join("private.txt");
    let copy = fs::metadata(&dest).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), b"input");
    assert_eq!(copy.modified().unwrap(), original.modified().unwrap());
    assert_eq!(copy.permissions().mode() & 0o7777, 0o400);
    assert_eq!(
        fs::metadata(&src).unwrap().permissions().mode() & 0o7777,
        0o555
    );
}

#[test]
fn replace_source_with_link_while_prompt_is_open() {
    let dir = Scratch::new();
    let source = dir.0.join("source.txt");
    let saved = dir.0.join("saved.txt");
    let dest = dir.0.join("result.txt");
    write(&source, b"original").unwrap();
    let mut f = dir.files();
    choose(&mut f, "source.txt");
    review(&mut f, "copy", "result.txt");
    fs::rename(&source, &saved).unwrap();
    symlink("saved.txt", &source).unwrap();
    key(&mut f, Key::Char('y'));
    assert!(matches!(finish(&mut f), Action::Message(_, _)));
    assert_eq!(fs::read(saved).unwrap(), b"original");
    assert!(source.is_symlink());
    assert!(!dest.exists());
}

struct TrashGuard;
impl Drop for TrashGuard {
    fn drop(&mut self) {
        operations::set_trash_for_test(None);
    }
}

#[test]
fn delete_cancels_refuses_changed_file_and_keeps_file_on_trash_failure() {
    let dir = Scratch::new();
    let target = dir.0.join("trash-me.txt");
    write(&target, b"keep").unwrap();
    let mut f = dir.files();
    choose(&mut f, "trash-me.txt");

    // 1. Cancel / No leaves file intact.
    command(&mut f, "delete");
    key(&mut f, Key::Enter); // Opens Confirm (default focus is No).
    assert!(f.inactive_title());
    key(&mut f, Key::Enter); // Chooses No.
    assert!(target.is_file());
    key(&mut f, Key::Escape);
    assert!(!f.inactive_title());
    assert_eq!(fs::read(&target).unwrap(), b"keep");

    // 2. Modified/replaced file between opening Confirm and Yes is refused.
    command(&mut f, "delete");
    key(&mut f, Key::Enter);
    fs::rename(&target, dir.0.join("saved.txt")).unwrap();
    write(&target, b"replaced").unwrap();
    key(&mut f, Key::Char('y'));
    let msg = finish(&mut f);
    assert!(matches!(msg, Action::Message(_, s) if s.contains("changed")));
    assert_eq!(fs::read(&target).unwrap(), b"replaced");
    fs::remove_file(dir.0.join("saved.txt")).unwrap();

    // 3. Simulated Trash failure leaves the file where it was (no permanent delete).
    let _guard = TrashGuard;
    operations::set_trash_for_test(Some(|_| Err(std::io::Error::other("trash unavailable"))));
    choose(&mut f, "trash-me.txt");
    command(&mut f, "delete");
    key(&mut f, Key::Enter);
    key(&mut f, Key::Char('y'));
    let msg = finish(&mut f);
    assert!(matches!(msg, Action::Message(_, s) if s.contains("trash unavailable")));
    assert_eq!(fs::read(&target).unwrap(), b"replaced");

    // 4. Confirmed delete succeeds via the Trash hook and removes source file.
    operations::set_trash_for_test(Some(|path| {
        let bin = path.parent().unwrap().join(".fake-trash");
        fs::create_dir_all(&bin)?;
        fs::rename(path, bin.join(path.file_name().unwrap()))
    }));
    choose(&mut f, "trash-me.txt");
    command(&mut f, "delete");
    key(&mut f, Key::Enter);
    key(&mut f, Key::Char('y'));
    assert!(matches!(finish(&mut f), Action::None));
    assert!(!target.exists());
    assert_eq!(
        fs::read(dir.0.join(".fake-trash/trash-me.txt")).unwrap(),
        b"replaced"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_trash_reports_missing_file_error_via_nsfilemanager() {
    let missing = Scratch::new().0.join("does-not-exist.txt");
    assert!(crate::platform::fs::trash(&missing).is_err());
}
