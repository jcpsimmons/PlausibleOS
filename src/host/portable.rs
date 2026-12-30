//! Linux and Windows host. winit supplies the window and input, softbuffer
//! takes the finished frame, and the shared layout keeps hit testing on the
//! same pixel grid as macOS. The desktop itself is unchanged.
mod input;

use std::{
    collections::VecDeque,
    num::NonZeroU32,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    rc::Rc,
    time::{Duration, Instant},
};

use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, Ime, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{Key as NativeKey, NamedKey},
    platform::modifier_supplement::KeyEventExtModifierSupplement,
    window::{Fullscreen, Window, WindowId},
};

use crate::{
    api::{HostAction, Input, Mods},
    desktop::Desktop,
    gdi::Canvas,
    layout::{Layout, Mode, VGA, View, default_window, vga_window},
    paint::clipboard_size_supported,
    present,
    printing::PrintDocument,
};

pub fn run(files: Vec<PathBuf>) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    let mut host = Host {
        files,
        session: None,
        error: None,
    };
    event_loop.run_app(&mut host).map_err(|e| e.to_string())?;
    host.error.map_or(Ok(()), Err)
}

struct Host {
    files: Vec<PathBuf>,
    session: Option<Session>,
    error: Option<String>,
}

impl ApplicationHandler for Host {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.session.is_some() {
            return;
        }
        match Session::start(el) {
            Ok(mut session) => {
                if self.files.is_empty() {
                    session.desktop.welcome();
                }
                for path in self.files.drain(..) {
                    session.dispatch(el, Input::Drop(path));
                }
                if let Some(error) = crate::assets::take_problem() {
                    session.desktop.asset_error(error);
                }
                self.session = Some(session);
            }
            Err(error) => {
                self.error = Some(error);
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Some(session) = &mut self.session
            && session.window.id() == id
            && let Err(error) = session.handle(el, event)
        {
            self.error = Some(error);
            el.exit();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let Some(session) = &mut self.session else {
            return;
        };
        let now = Instant::now();
        if now >= session.tick_at {
            let ms = now.duration_since(session.start).as_millis() as u64;
            session.dispatch(el, Input::Tick(ms));
            session.tick_at = now + Duration::from_millis(if session.occluded { 500 } else { 50 });
        }
        el.set_control_flow(ControlFlow::WaitUntil(session.tick_at));
    }
}

type Surface = softbuffer::Surface<Rc<Window>, Rc<Window>>;

struct Session {
    desktop: Desktop,
    window: Rc<Window>,
    surface: Surface,
    scratch: Vec<u32>,
    // Wayland and X11 may have no clipboard service. Copy still works
    // between applications inside the desktop through `copied`.
    clipboard: Option<arboard::Clipboard>,
    copied: String,
    layout: Layout,
    mode: Mode,
    zoom: Option<u32>,
    pointer: PhysicalPosition<f64>,
    inside: bool,
    cursor_visible: bool,
    focused: bool,
    mods: Mods,
    wheel: input::Wheel,
    start: Instant,
    tick_at: Instant,
    occluded: bool,
}

impl Session {
    fn start(el: &ActiveEventLoop) -> Result<Self, String> {
        let size = el
            .primary_monitor()
            .map(|m| default_window(m.size(), m.scale_factor()))
            .unwrap_or(vga_window(2));
        let window = el
            .create_window(
                Window::default_attributes()
                    .with_title("PlausibleOS")
                    .with_inner_size(size)
                    .with_min_inner_size(VGA),
            )
            .map(Rc::new)
            .map_err(|e| e.to_string())?;
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let surface = Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        let view = View::load();
        let layout = Layout::new(
            window.inner_size(),
            view.mode,
            window.scale_factor(),
            view.zoom,
        );
        let mut desktop =
            Desktop::with_profile(layout.desktop.width as i32, layout.desktop.height as i32);
        desktop.attach_printer();
        window.set_ime_allowed(true);
        window.request_redraw();
        let now = Instant::now();
        Ok(Self {
            desktop,
            window,
            surface,
            scratch: vec![],
            clipboard: arboard::Clipboard::new().ok(),
            copied: String::new(),
            layout,
            mode: view.mode,
            zoom: view.zoom,
            pointer: PhysicalPosition::new(-1., -1.),
            inside: false,
            cursor_visible: true,
            focused: false,
            mods: Mods::default(),
            wheel: input::Wheel::default(),
            start: now,
            tick_at: now,
            occluded: false,
        })
    }

    fn dispatch(&mut self, el: &ActiveEventLoop, event: Input) {
        let mut changed = !matches!(event, Input::Tick(_));
        let mut queue = VecDeque::from(self.desktop.event(event));
        while let Some(action) = queue.pop_front() {
            let response = match action {
                HostAction::Quit => {
                    el.exit();
                    return;
                }
                HostAction::Redraw => {
                    changed = true;
                    continue;
                }
                // winit has no system beep. The message box still appears.
                HostAction::Beep => continue,
                HostAction::SetClipboard(text) => {
                    if let Some(clipboard) = &mut self.clipboard {
                        let _ = clipboard.set_text(text.clone());
                    }
                    self.copied = text;
                    continue;
                }
                HostAction::SetClipboardBitmap(image) => {
                    if let Some(clipboard) = &mut self.clipboard {
                        let _ = clipboard.set_image(to_image(&image));
                    }
                    continue;
                }
                HostAction::GetClipboard => self.paste(false),
                HostAction::GetClipboardBitmap => self.paste(true),
                HostAction::Print(document) => {
                    let text = save_pdf(&document, &crate::platform::home().join("Downloads"))
                        .map(|path| format!("Saved a PDF.\n{}", path.display()))
                        .unwrap_or_else(|e| e);
                    self.desktop.print_error(text);
                    changed = true;
                    continue;
                }
                HostAction::PrintSetup => {
                    self.desktop
                        .print_error("Printing saves a Letter PDF in Downloads.".into());
                    changed = true;
                    continue;
                }
                HostAction::Browse(url) => {
                    browse(&url);
                    continue;
                }
                HostAction::Folder => {
                    self.show_cursor(true);
                    let dialog = rfd::FileDialog::new().set_parent(&*self.window);
                    Input::Opened(dialog.set_title("Choose Pi workspace").pick_folder())
                }
                HostAction::Open(extensions) => {
                    self.show_cursor(true);
                    let mut dialog = rfd::FileDialog::new().set_parent(&*self.window);
                    if !extensions.is_empty() {
                        dialog = dialog.add_filter("Supported files", &extensions);
                    }
                    Input::Opened(dialog.pick_file())
                }
                HostAction::Save(name, extensions) => {
                    self.show_cursor(true);
                    let mut dialog = rfd::FileDialog::new()
                        .set_parent(&*self.window)
                        .set_file_name(name);
                    for ext in extensions {
                        dialog = dialog.add_filter(ext.to_ascii_uppercase(), &[ext]);
                    }
                    Input::Saved(dialog.save_file())
                }
            };
            changed = true;
            queue.extend(self.desktop.event(response));
        }
        if changed && !self.occluded {
            self.window.request_redraw();
        }
    }

    fn paste(&mut self, prefer_bitmap: bool) -> Input {
        if let Some(clipboard) = &mut self.clipboard {
            if prefer_bitmap
                && let Some(image) = clipboard.get_image().ok().and_then(|i| from_image(&i))
            {
                return Input::PasteBitmap(image);
            }
            if let Ok(text) = clipboard.get_text() {
                return Input::Paste(text);
            }
        }
        Input::Paste(self.copied.clone())
    }

    fn resize(&mut self, el: &ActiveEventLoop) {
        let size = self.window.inner_size();
        let next = Layout::new(size, self.mode, self.window.scale_factor(), self.zoom);
        let changed = next.desktop != self.layout.desktop;
        self.layout = next;
        if changed {
            let (w, h) = (next.desktop.width as i32, next.desktop.height as i32);
            self.dispatch(el, Input::Resize(w, h));
        }
        self.window.request_redraw();
    }

    fn show_cursor(&mut self, visible: bool) {
        if self.cursor_visible != visible {
            self.window.set_cursor_visible(visible);
            self.cursor_visible = visible;
        }
    }

    fn draw(&mut self, x: i32, y: i32) -> Result<(), String> {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        let pointer = (self.inside && self.focused && self.layout.contains(x, y))
            .then(|| (x, y, self.desktop.cursor(x, y)));
        self.surface.resize(w, h).map_err(|e| e.to_string())?;
        let mut buffer = self.surface.buffer_mut().map_err(|e| e.to_string())?;
        present::nearest(
            self.desktop.render(),
            &self.layout,
            pointer,
            &mut self.scratch,
            &mut buffer,
            (size.width, size.height),
        );
        self.window.pre_present_notify();
        buffer.present().map_err(|e| e.to_string())?;
        self.show_cursor(pointer.is_none());
        Ok(())
    }

    /// The Mac menu's view commands. The Super key stands in for Command.
    fn view_command(&mut self, el: &ActiveEventLoop, key: &NativeKey) -> bool {
        if *key == NativeKey::Named(NamedKey::F11) {
            let enter = self.window.fullscreen().is_none();
            self.window
                .set_fullscreen(enter.then_some(Fullscreen::Borderless(None)));
            return true;
        }
        let NativeKey::Character(text) = key else {
            return false;
        };
        if !self.mods.cmd {
            return false;
        }
        match text.as_str() {
            "1" => (self.mode, self.zoom) = (Mode::Vga, None),
            "2" => (self.mode, self.zoom) = (Mode::Resizable, None),
            "0" => self.zoom = None,
            "=" | "+" => self.zoom = Some((self.layout.scale + 1).min(12)),
            "-" => self.zoom = Some(self.layout.scale.saturating_sub(1).max(1)),
            _ => return false,
        }
        self.resize(el);
        let (mode, zoom) = (self.mode, self.zoom);
        View { mode, zoom }.save();
        true
    }

    fn handle(&mut self, el: &ActiveEventLoop, event: WindowEvent) -> Result<(), String> {
        let (x, y) = self.layout.point(self.pointer);
        let mods = self.mods;
        match event {
            WindowEvent::CloseRequested => self.dispatch(el, Input::Quit),
            WindowEvent::DroppedFile(path) => self.dispatch(el, Input::Drop(path)),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.resize(el),
            WindowEvent::Focused(focused) if self.focused != focused => {
                self.focused = focused;
                if focused {
                    self.window.request_redraw();
                } else {
                    self.show_cursor(true);
                    self.mods = Mods::default();
                    self.wheel = input::Wheel::default();
                    self.dispatch(el, Input::Blur);
                }
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                if !occluded {
                    self.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => return self.draw(x, y),
            WindowEvent::CursorLeft { .. } => {
                self.inside = false;
                self.window.request_redraw();
            }
            WindowEvent::ModifiersChanged(state) => self.mods = input::modifiers(state),
            WindowEvent::CursorMoved { position, .. } => {
                let entered = !std::mem::replace(&mut self.inside, true);
                self.pointer = position;
                let next = self.layout.point(position);
                if next != (x, y) || entered {
                    self.dispatch(el, Input::Move(next.0, next.1, mods));
                }
            }
            WindowEvent::MouseInput { button, state, .. } => {
                if let Some(button) = input::button(button) {
                    if state == ElementState::Released {
                        self.dispatch(el, Input::Up(x, y, button, mods));
                    } else if self.layout.contains(x, y) {
                        let line = PhysicalSize::new(1, 16 * self.layout.scale);
                        self.window.set_ime_cursor_area(self.pointer, line);
                        self.dispatch(el, Input::Down(x, y, button, mods));
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.layout.contains(x, y) => {
                let (dx, dy) = self.wheel.scroll(delta, self.layout.scale);
                if dx != 0 || dy != 0 {
                    self.dispatch(el, Input::Scroll(x, y, dx, dy, mods));
                }
            }
            WindowEvent::Ime(Ime::Commit(text)) if !text.is_empty() => {
                self.dispatch(el, Input::Text(text))
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => {
                if !event.state.is_pressed() {
                    // A modifier may have changed since the key went down.
                    if let Some(input) = input::release(&event.key_without_modifiers(), mods) {
                        self.dispatch(el, input);
                    }
                    return Ok(());
                }
                let key = if mods.shortcut() || mods.alt {
                    event.key_without_modifiers()
                } else {
                    event.logical_key.clone()
                };
                if !self.view_command(el, &key) {
                    for event in input::keyboard(&key, event.text.as_deref(), mods) {
                        self.dispatch(el, event);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn to_image(c: &Canvas) -> arboard::ImageData<'static> {
    let bytes: Vec<u8> = c
        .pixels
        .iter()
        .flat_map(|p| {
            let [_, r, g, b] = p.to_be_bytes();
            [r, g, b, 255]
        })
        .collect();
    arboard::ImageData {
        width: c.w as usize,
        height: c.h as usize,
        bytes: bytes.into(),
    }
}

fn from_image(image: &arboard::ImageData) -> Option<Canvas> {
    let (w, h) = (
        i32::try_from(image.width).ok()?,
        i32::try_from(image.height).ok()?,
    );
    if !clipboard_size_supported(w, h) || image.bytes.len() != image.width * image.height * 4 {
        return None;
    }
    let mut c = Canvas::new(w, h);
    for (out, pixel) in c.pixels.iter_mut().zip(image.bytes.chunks_exact(4)) {
        let matte = |v: u8| 255 - ((255 - u32::from(v)) * u32::from(pixel[3]) + 127) / 255;
        *out = matte(pixel[0]) << 16 | matte(pixel[1]) << 8 | matte(pixel[2]);
    }
    Some(c)
}

/// There is no print sheet here. Keep the finished PDF under a fresh name.
fn save_pdf(document: &PrintDocument, folder: &Path) -> Result<PathBuf, String> {
    let stem: String = document
        .title
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .take(64)
        .collect();
    let mut last = String::new();
    for n in 1..100 {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let path = folder.join(format!("{stem}{suffix}.pdf"));
        match crate::kernel::create_file(&path, &document.pdf) {
            Ok(()) => return Ok(path),
            Err(e) if path.exists() => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// USER only passes on HTTP and HTTPS links that the person chose.
fn browse(url: &str) {
    let mut command = if cfg!(windows) {
        let mut c = Command::new("rundll32.exe");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        Command::new("xdg-open")
    };
    let child = command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        std::thread::spawn(move || child.wait());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_images_round_trip_on_white_paper() {
        let mut c = Canvas::new(3, 2);
        c.pixels
            .copy_from_slice(&[0, 1, 0xff0000, 0xff00, 0xff, 0xffffff]);
        assert_eq!(from_image(&to_image(&c)).unwrap().pixels, c.pixels);
        let clear = arboard::ImageData {
            width: 1,
            height: 1,
            bytes: vec![0, 0, 0, 0].into(),
        };
        assert_eq!(from_image(&clear).unwrap().pixels, [0xffffff]);
    }

    #[test]
    fn printed_pages_get_fresh_names() {
        let dir = std::env::temp_dir().join(format!("plausible-print-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let doc = PrintDocument {
            title: "../My notes".into(),
            pdf: b"%PDF".to_vec(),
        };
        let first = save_pdf(&doc, &dir).unwrap();
        let second = save_pdf(&doc, &dir).unwrap();
        assert_eq!(first, dir.join("___My_notes.pdf"));
        assert_eq!(second, dir.join("___My_notes-2.pdf"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
