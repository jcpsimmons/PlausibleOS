//! Integration check for the native host. This runs in a separate invocation
//! because winit permits only one main-thread event loop per process.
use std::time::{Duration, Instant};

use objc::rc::autoreleasepool;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, Ime, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{Key as NativeKey, ModifiersState},
    platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS},
    window::WindowId,
};

use super::{
    Session,
    appkit::{self, Native},
};
use crate::{
    api::{Cursor, HostAction, Input, Key, Kind, Mods},
    layout::{Mode, VGA},
};

pub fn host_test() -> Result<(), String> {
    let events = EventLoop::<Native>::with_user_event()
        .with_activation_policy(ActivationPolicy::Prohibited)
        .with_activate_ignoring_other_apps(false)
        .build()
        .map_err(|e| e.to_string())?;
    autoreleasepool(|| appkit::register(events.create_proxy()))?;
    let mut probe = Probe {
        session: None,
        step: 0,
        error: None,
        deadline: Instant::now() + Duration::from_secs(10),
    };
    events.run_app(&mut probe).map_err(|e| e.to_string())?;
    if let Some(error) = probe.error {
        return Err(error);
    }
    if probe.step != 3 {
        return Err("AppKit probe exited early".into());
    }
    println!(
        "Host OK: hidden AppKit window, Metal presentation, VGA restore, window drag, focus, Unicode editing, Open and Save As cancellation, PDFKit print preparation, guarded quit, private AppKit/Paintbrush/Clipboard Viewer exchange"
    );
    Ok(())
}

struct Probe {
    session: Option<Session>,
    step: u8,
    error: Option<String>,
    deadline: Instant,
}

fn verify_frame(session: &mut Session) -> Result<(), String> {
    if session.window.is_visible() != Some(false) || session.window.has_focus() {
        return Err("Host test needs an invisible, inactive window".into());
    }
    let layout = session.layout;
    let canvas = session.desktop.render();
    if (canvas.w, canvas.h) != (layout.desktop.width as i32, layout.desktop.height as i32) {
        return Err(format!(
            "Host and desktop dimensions diverged: {}×{} vs {:?}",
            canvas.w, canvas.h, layout.desktop
        ));
    }
    if !session.display.present(
        canvas,
        layout,
        Some((canvas.w / 2, canvas.h / 2, Cursor::Arrow)),
    )? {
        return Err("No drawable for hidden Metal layer".into());
    }
    session.display.wait()
}

/// Exercise both stages without ever forwarding an action to an OS panel.
/// Open starts from a clean document and Save As from the edited document.
fn verify_picker(session: &mut Session, save: bool) -> Result<(), String> {
    let key = Key::Char(if save { 's' } else { 'o' });
    let press = |shift| {
        Input::Key(
            key,
            Mods {
                cmd: true,
                shift,
                ..Mods::default()
            },
        )
    };
    let requests =
        |action: &HostAction| matches!(action, HostAction::Open(_) | HostAction::Save(..));
    let first = session.desktop.event(press(false));
    if !session.desktop.file_dialog_open() || first.iter().any(requests) {
        return Err("Expected the desktop file dialog before any native panel".into());
    }
    verify_frame(session)?;
    let second = session.desktop.event(press(true));
    let mut panels = second.iter().filter(|a| requests(a));
    let exts = match (panels.next(), save) {
        (Some(HostAction::Open(exts)), false) | (Some(HostAction::Save(_, exts)), true) => exts,
        _ => return Err("Desktop file dialog did not request the expected native panel".into()),
    };
    if panels.next().is_some() || session.desktop.file_dialog_open() || !exts.contains(&"txt") {
        return Err("Unexpected duplicate panel, modal or document type".into());
    }
    let cancel = if save {
        Input::Saved(None)
    } else {
        Input::Opened(None)
    };
    let after = session.desktop.event(cancel);
    if session.desktop.file_dialog_open() || after.iter().any(requests) {
        return Err("File dialog stayed open after cancellation".into());
    }
    verify_frame(session)
}

/// Exercise the in-process event path with a scratch document. No input is
/// posted to the OS and the clipboard action is inspected before dispatch.
fn verify_input(session: &mut Session, el: &ActiveEventLoop) -> Result<(), String> {
    // Use the second cascade position to leave enough room to move the
    // active editor left by a full VGA byte without hitting the screen edge.
    session.desktop.launch(Kind::Notepad);
    session.desktop.launch(Kind::Notepad);
    // Model a key chord interrupted by an AppKit sheet. Focus notifications
    // here are Rust values only. The actual NSWindow remains invisible.
    session.handle(el, WindowEvent::Focused(true))?;
    session.handle(
        el,
        WindowEvent::ModifiersChanged(ModifiersState::SUPER.into()),
    )?;
    session.handle(el, WindowEvent::Focused(false))?;
    session.handle(el, WindowEvent::Focused(false))?;
    session.handle(el, WindowEvent::Focused(true))?;
    if session.mods != Mods::default() {
        return Err("Stuck shortcut modifier after focus change".into());
    }
    let client = session
        .desktop
        .active_client()
        .ok_or("Missing Notepad window")?;
    let title = (
        client.x + client.w / 2,
        client.y - crate::chrome::MENU - crate::chrome::CAPTION / 2,
    );
    let layout = session.layout;
    let motion = |(x, y): (i32, i32)| WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(
            f64::from(layout.area.x + x as u32 * layout.scale) + 0.5,
            f64::from(layout.area.y + y as u32 * layout.scale) + 0.5,
        ),
    };
    let button = |state| WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state,
        button: MouseButton::Left,
    };
    let (dx, dy) = (-8, 9);
    session.handle(el, motion(title))?;
    session.handle(el, button(ElementState::Pressed))?;
    session.handle(el, motion((title.0 + dx, title.1 + dy)))?;
    session.handle(el, button(ElementState::Released))?;
    if session.desktop.active_client() != Some(client.offset(dx, dy)) {
        return Err("VGA drag did not preserve the requested pixel offset".into());
    }

    verify_picker(session, false)?;
    for event in super::input::keyboard(&NativeKey::Character("A".into()), Some("A"), session.mods)
    {
        session.dispatch(el, event);
    }
    // A printable key used to dismiss a modal must not also type into the
    // editor. A non-printable dismissal must leave the next IME commit alone.
    session.dispatch(el, Input::About);
    for event in super::input::keyboard(
        &NativeKey::Named(winit::keyboard::NamedKey::Space),
        Some(" "),
        Mods::default(),
    ) {
        session.dispatch(el, event);
    }
    session.dispatch(el, Input::About);
    session.dispatch(el, Input::Key(Key::Escape, Mods::default()));
    session.handle(el, WindowEvent::Ime(Ime::Commit("éπ".into())))?;
    let command = Mods {
        cmd: true,
        ..Mods::default()
    };
    session.dispatch(el, Input::Key(Key::Char('a'), command));
    let copy = session.desktop.event(Input::Key(Key::Char('c'), command));
    if !copy
        .iter()
        .any(|action| matches!(action,HostAction::SetClipboard(text) if text=="Aéπ"))
    {
        return Err("Native typing, IME or copy did not round-trip".into());
    }
    // Only inspect the operation. Diagnostics never start the modal sheet.
    let print = session.desktop.event(Input::Key(Key::Char('p'), command));
    let [HostAction::Print(document)] = print.as_slice() else {
        return Err("Command-P did not prepare one document".into());
    };
    if super::print::inspect(document)? != 1 || super::print::inspect(document)? != 1 {
        return Err("Expected one page of Notepad text".into());
    }
    verify_picker(session, true)?;
    if session
        .desktop
        .event(Input::Quit)
        .iter()
        .any(|a| matches!(a, HostAction::Quit))
    {
        return Err("Unsaved Notepad document bypassed the quit guard".into());
    }
    verify_frame(session)?;
    session.dispatch(el, Input::Key(Key::Escape, Mods::default()));
    session.dispatch(el, Input::Key(Key::Char('a'), command));
    let copy = session.desktop.event(Input::Key(Key::Char('c'), command));
    if !copy
        .iter()
        .any(|a| matches!(a,HostAction::SetClipboard(text) if text=="Aéπ"))
    {
        return Err("Cancelled Save As or Quit lost the document".into());
    }
    Ok(())
}

/// Use an actual, uniquely named NSPasteboard. Nothing here can read or
/// overwrite the user's general pasteboard, even if a check fails midway.
fn verify_clipboard(session: &mut Session, el: &ActiveEventLoop) -> Result<(), String> {
    if !session.probe || !matches!(session.clipboard, super::Clipboard::Private(_)) {
        return Err("Clipboard check requires an isolated test session".into());
    }
    let command = |key| {
        Input::Key(
            Key::Char(key),
            Mods {
                cmd: true,
                ..Mods::default()
            },
        )
    };
    // Notepad still has the original Unicode document selected.
    session.dispatch(el, command('c'));
    for prefer_bitmap in [false, true] {
        if !matches!(session.clipboard.paste(prefer_bitmap),Input::Paste(s) if s=="Aéπ") {
            return Err("Private pasteboard lost the Unicode text fallback".into());
        }
    }
    let mut sample = crate::gdi::Canvas::new(3, 2);
    sample
        .pixels
        .copy_from_slice(&[0xaa0022, 0x9911ff, 0xee3311, 0x405060, 0, 0xffffff]);
    session.clipboard.set_bitmap(&sample)?;
    session.clipboard.verify_bitmap(&sample)?;
    session.clipboard.appkit_round_trip()?;
    for kind in [Kind::Paint, Kind::Clipboard] {
        session.desktop.launch(kind);
        session.dispatch(el, command('v'));
        verify_frame(session)?;
        // Replace the source after pasting so a no-op Copy cannot pass the test.
        session.clipboard.set_text("sentinel".into())?;
        session.dispatch(el, command('c'));
        session
            .clipboard
            .verify_bitmap(&sample)
            .map_err(|err| format!("{kind:?}: {err}"))?;
    }
    session.clipboard.set_text("Aéπ".into())?;
    session.dispatch(el, Input::Key(Key::F(5), Mods::default()));
    session.clipboard.set_text("sentinel".into())?;
    session.dispatch(el, command('c'));
    if !matches!(session.clipboard.paste(false),Input::Paste(s) if s=="Aéπ") {
        return Err("Clipboard Viewer did not switch back to Unicode text".into());
    }
    Ok(())
}

impl ApplicationHandler<Native> for Probe {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.session.is_some() {
            return;
        }
        match Session::start(el, true).and_then(|mut session| {
            verify_frame(&mut session)?;
            session.menu.probe()?;
            Ok(session)
        }) {
            Ok(session) => self.session = Some(session),
            Err(error) => {
                self.error = Some(error);
                el.exit();
            }
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: Native) {
        let Some(session) = &mut self.session else {
            return;
        };
        match (self.step, event) {
            (0, Native::Mode(Mode::Resizable)) | (1, Native::Mode(Mode::Vga)) => {
                let mode = if self.step == 0 {
                    Mode::Resizable
                } else {
                    Mode::Vga
                };
                session.menu_action(el, Native::Mode(mode));
                if session.mode != mode || (mode == Mode::Vga && session.layout.desktop != VGA) {
                    self.error = Some("Failed to switch desktop modes".into());
                    el.exit();
                    return;
                }
                if let Err(error) = verify_frame(session) {
                    self.error = Some(error);
                    el.exit();
                    return;
                }
            }
            (2, Native::Quit) => {
                self.error = verify_input(session, el)
                    .and_then(|()| verify_clipboard(session, el))
                    .err();
                el.exit();
            }
            _ => {
                self.error = Some("Unexpected AppKit event sequence".into());
                el.exit();
                return;
            }
        }
        self.step += 1;
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if Instant::now() >= self.deadline {
            self.error = Some("AppKit probe timed out".into());
            el.exit();
        } else {
            el.set_control_flow(ControlFlow::WaitUntil(self.deadline));
        }
    }
}
