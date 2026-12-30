//! Native Apple Silicon host. The desktop owns the Win16 behavior. This module
//! translates platform input, presents a pixel buffer, and mediates Mac services.
mod appkit;
mod clipboard;
mod gpu;
mod input;
mod print;
mod probe;
mod sheet;

use std::{
    collections::VecDeque,
    path::PathBuf,
    time::{Duration, Instant},
};

use clipboard::Clipboard;
use objc::rc::autoreleasepool;
use sheet::Sheet;
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, Ime, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::Key as NativeKey,
    platform::{
        macos::{EventLoopBuilderExtMacOS, OptionAsAlt, WindowAttributesExtMacOS},
        modifier_supplement::KeyEventExtModifierSupplement,
    },
    window::{Fullscreen, Window, WindowId},
};

use crate::layout::{Layout, Mode, VGA, View, default_window, vga_window};
use crate::{
    api::{HostAction, Input, Mods},
    desktop::Desktop,
};
use appkit::{Menu, Native};

pub use gpu::metal_test;
pub use probe::host_test;

pub fn run(files: Vec<PathBuf>) -> Result<(), String> {
    let event_loop = EventLoop::<Native>::with_user_event()
        .with_activate_ignoring_other_apps(false)
        .build()
        .map_err(|e| e.to_string())?;
    autoreleasepool(|| appkit::register(event_loop.create_proxy()))?;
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

impl ApplicationHandler<Native> for Host {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.session.is_some() {
            return;
        }
        match Session::start(el, false) {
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

    fn user_event(&mut self, el: &ActiveEventLoop, event: Native) {
        if let Some(session) = &mut self.session {
            session.menu_action(el, event);
        } else if let Native::Open(path) = event {
            self.files.push(path);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(session) = &mut self.session else {
            return;
        };
        if session.window.id() != id {
            return;
        }
        if let Err(error) = session.handle(el, event) {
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

struct Session {
    desktop: Desktop,
    clipboard: Clipboard,
    probe: bool,
    display: gpu::Display,
    menu: Menu,
    window: Window,
    layout: Layout,
    mode: Mode,
    zoom: Option<u32>,
    pointer: PhysicalPosition<f64>,
    inside: bool,
    native_cursor_visible: bool,
    focused: bool,
    mods: Mods,
    wheel: input::Wheel,
    start: Instant,
    tick_at: Instant,
    occluded: bool,
    sheet: Option<Sheet>,
    printing: bool,
    after_print: VecDeque<Native>,
}

impl Session {
    fn start(el: &ActiveEventLoop, probe: bool) -> Result<Self, String> {
        let size = if probe {
            PhysicalSize::new(1600, 1200)
        } else {
            el.primary_monitor()
                .map(|m| default_window(m.size(), m.scale_factor()))
                .unwrap_or(vga_window(2))
        };
        let window = el
            .create_window(
                Window::default_attributes()
                    .with_title("PlausibleOS")
                    .with_visible(!probe)
                    .with_active(!probe)
                    .with_inner_size(size)
                    .with_min_inner_size(VGA)
                    .with_option_as_alt(OptionAsAlt::OnlyLeft),
            )
            .map_err(|e| e.to_string())?;
        let display = gpu::Display::new(&window)?;
        let menu = Menu::install()?;
        let view = if probe {
            View {
                mode: Mode::Vga,
                zoom: None,
            }
        } else {
            View::load()
        };
        menu.update(view.mode, false);
        let layout = Layout::new(
            window.inner_size(),
            view.mode,
            window.scale_factor(),
            view.zoom,
        );
        let create = if probe {
            Desktop::new
        } else {
            Desktop::with_profile
        };
        let mut desktop = create(layout.desktop.width as i32, layout.desktop.height as i32);
        desktop.attach_printer();
        if !probe {
            desktop.attach_updates(std::sync::Arc::new(crate::update::GitHub));
            crate::sound::attach();
            crate::sound::play(crate::sound::Cue::Startup);
        }
        window.set_ime_allowed(true);
        window.request_redraw();
        let now = Instant::now();
        Ok(Self {
            desktop,
            clipboard: Clipboard::new(probe)?,
            probe,
            display,
            menu,
            window,
            layout,
            mode: view.mode,
            zoom: view.zoom,
            pointer: PhysicalPosition::new(-1., -1.),
            inside: false,
            native_cursor_visible: true,
            focused: false,
            mods: Mods::default(),
            wheel: input::Wheel::default(),
            start: now,
            tick_at: now,
            occluded: false,
            sheet: None,
            printing: false,
            after_print: VecDeque::new(),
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
                HostAction::Beep => {
                    if !self.probe && !cfg!(test) {
                        appkit::beep();
                    }
                    continue;
                }
                HostAction::SetClipboard(text) => {
                    if let Err(e) = self.clipboard.set_text(text) {
                        eprintln!("Clipboard write failed: {e}");
                    }
                    continue;
                }
                HostAction::SetClipboardBitmap(image) => {
                    if let Err(e) = self.clipboard.set_bitmap(&image) {
                        eprintln!("Clipboard bitmap write failed: {e}");
                    }
                    continue;
                }
                HostAction::GetClipboard => self.clipboard.paste(false),
                HostAction::GetClipboardBitmap => self.clipboard.paste(true),
                // Diagnostics never open system panels or play sounds.
                HostAction::Print(_) | HostAction::PrintSetup => {
                    if !self.probe && self.sheet.is_none() && !self.printing {
                        self.native_cursor(true);
                        let result = if let HostAction::Print(doc) = action {
                            print::show(&self.window, &doc)
                        } else {
                            print::setup(&self.window)
                        };
                        match result {
                            Ok(()) => self.printing = true,
                            Err(error) => self.desktop.print_error(error),
                        }
                    }
                    continue;
                }
                HostAction::Browse(url) => {
                    if !self.probe && !appkit::browse(&url) {
                        appkit::beep();
                    }
                    continue;
                }
                HostAction::Open(_) | HostAction::Folder if self.probe => Input::Opened(None),
                HostAction::Save(..) if self.probe => Input::Saved(None),
                HostAction::Folder => {
                    self.native_cursor(true);
                    self.sheet = Some(Sheet::folder(&self.window));
                    self.poll_sheet(el);
                    continue;
                }
                HostAction::Open(extensions) => {
                    self.native_cursor(true);
                    self.sheet = Some(Sheet::open(&self.window, &extensions));
                    self.poll_sheet(el);
                    continue;
                }
                HostAction::Save(name, extensions) => {
                    self.native_cursor(true);
                    self.sheet = Some(Sheet::save(&self.window, name, extensions));
                    self.poll_sheet(el);
                    continue;
                }
            };
            changed = true;
            queue.extend(self.desktop.event(response));
        }
        if changed && !self.occluded {
            self.window.request_redraw();
        }
    }

    fn resize(&mut self, el: &ActiveEventLoop, size: PhysicalSize<u32>) {
        let dpi = self.window.scale_factor();
        self.display.resize(size, dpi);
        self.menu
            .update(self.mode, self.window.fullscreen().is_some());
        let next = Layout::new(size, self.mode, dpi, self.zoom);
        let changed = next.desktop != self.layout.desktop;
        self.layout = next;
        if changed {
            self.dispatch(
                el,
                Input::Resize(next.desktop.width as i32, next.desktop.height as i32),
            );
        }
        self.window.request_redraw();
    }

    fn poll_sheet(&mut self, el: &ActiveEventLoop) {
        if let Some(sheet) = &mut self.sheet
            && let std::task::Poll::Ready(event) = sheet.poll()
        {
            self.sheet = None;
            self.dispatch(el, event);
        }
    }

    fn menu_action(&mut self, el: &ActiveEventLoop, event: Native) {
        match event {
            Native::PrintDone => {
                self.printing = false;
                self.mods = Mods::default();
                self.window.request_redraw();
                while let Some(event) = self.after_print.pop_front() {
                    self.menu_action(el, event);
                }
            }
            Native::Quit | Native::Open(_) if self.printing => self.after_print.push_back(event),
            _ if self.printing => {}
            Native::SheetReady => self.poll_sheet(el),
            Native::About => self.dispatch(el, Input::About),
            Native::CheckUpdates => self.dispatch(el, Input::CheckUpdates),
            Native::Open(path) => self.dispatch(el, Input::Drop(path)),
            Native::Quit => self.dispatch(el, Input::Quit),
            Native::Mode(mode) => {
                self.mode = mode;
                self.zoom = None;
                self.resize(el, self.window.inner_size());
                self.save_view();
            }
            Native::Fullscreen => {
                let enter = self.window.fullscreen().is_none();
                self.window
                    .set_fullscreen(enter.then_some(Fullscreen::Borderless(None)));
                self.menu.update(self.mode, enter);
            }
            Native::Reset | Native::Larger | Native::Smaller => {
                self.zoom = match event {
                    Native::Larger => Some((self.layout.scale + 1).min(12)),
                    Native::Smaller => Some(self.layout.scale.saturating_sub(1).max(1)),
                    _ => None,
                };
                let mut size = self.window.inner_size();
                if self.window.fullscreen().is_none() && !self.window.is_maximized() {
                    let desired = self.zoom.map(vga_window).or_else(|| {
                        (self.mode == Mode::Vga)
                            .then(|| {
                                self.window
                                    .current_monitor()
                                    .map(|m| default_window(m.size(), m.scale_factor()))
                            })
                            .flatten()
                    });
                    if let Some(desired) = desired {
                        let fits = self.window.current_monitor().is_none_or(|m| {
                            let monitor = m.size();
                            desired.width <= monitor.width
                                && desired.height + (32.0 * m.scale_factor()) as u32
                                    <= monitor.height
                        });
                        if fits
                            && (self.mode == Mode::Vga
                                || desired.width > size.width
                                || desired.height > size.height)
                        {
                            let new_size = if self.mode == Mode::Vga {
                                desired
                            } else {
                                PhysicalSize::new(
                                    desired.width.max(size.width),
                                    desired.height.max(size.height),
                                )
                            };
                            size = self.window.request_inner_size(new_size).unwrap_or(size);
                        }
                    }
                }
                self.resize(el, size);
                self.save_view();
            }
        }
    }

    fn save_view(&self) {
        if !self.probe {
            let (mode, zoom) = (self.mode, self.zoom);
            View { mode, zoom }.save();
        }
    }

    fn native_cursor(&mut self, visible: bool) {
        if self.native_cursor_visible != visible {
            self.window.set_cursor_visible(visible);
            self.native_cursor_visible = visible;
        }
    }

    fn handle(&mut self, el: &ActiveEventLoop, event: WindowEvent) -> Result<(), String> {
        let (x, y) = self.layout.point(self.pointer);
        let mods = self.mods;
        match event {
            WindowEvent::CloseRequested => self.menu_action(el, Native::Quit),
            WindowEvent::DroppedFile(path) => self.menu_action(el, Native::Open(path)),
            WindowEvent::Resized(size) => self.resize(el, size),
            WindowEvent::ScaleFactorChanged { .. } => self.resize(el, self.window.inner_size()),
            // winit starts by sending Focused(false) before the initial key
            // event. AppKit may also repeat focus notifications for sheets.
            WindowEvent::Focused(focused) if self.focused != focused => {
                self.focused = focused;
                if focused {
                    self.window.request_redraw();
                } else {
                    self.native_cursor(true);
                    self.mods = Mods::default();
                    self.wheel = input::Wheel::default();
                    self.dispatch(el, Input::Blur);
                }
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                if occluded {
                    self.native_cursor(true);
                } else {
                    self.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested if !self.occluded => {
                let pointer = (self.sheet.is_none()
                    && !self.printing
                    && self.inside
                    && self.layout.contains(x, y)
                    && self.focused)
                    .then(|| (x, y, self.desktop.cursor(x, y)));
                self.window.pre_present_notify();
                let shown = self
                    .display
                    .present(self.desktop.render(), self.layout, pointer)?;
                self.native_cursor(!shown || pointer.is_none());
            }
            WindowEvent::CursorLeft { .. } => {
                self.inside = false;
                self.native_cursor(true);
                self.window.request_redraw();
            }
            _ if self.printing => {}
            WindowEvent::ModifiersChanged(state) => self.mods = input::modifiers(state),
            WindowEvent::CursorMoved { position, .. } => {
                let was_inside = self.inside;
                self.inside = true;
                self.pointer = position;
                let next = self.layout.point(position);
                if next != (x, y) || !was_inside {
                    self.dispatch(el, Input::Move(next.0, next.1, mods));
                }
            }
            WindowEvent::MouseInput { button, state, .. } => {
                if let Some(button) = input::button(button) {
                    if state == ElementState::Released {
                        // Forward releases outside the VGA area so captured
                        // windows, paint strokes and selections always finish.
                        self.dispatch(el, Input::Up(x, y, button, mods));
                    } else if self.layout.contains(x, y) {
                        self.window.set_ime_cursor_area(
                            self.pointer,
                            PhysicalSize::new(1, 16 * self.layout.scale),
                        );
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
            } if !event.state.is_pressed() => {
                // A modifier may have changed since the key went down.
                if let Some(input) = input::release(&event.key_without_modifiers(), mods) {
                    self.dispatch(el, input);
                }
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if event.state.is_pressed() => {
                let key = if mods.shortcut() || mods.alt {
                    event.key_without_modifiers()
                } else {
                    event.logical_key.clone()
                };
                // Cmd-plus is the shifted variant of the menu's Cmd-=.
                if mods.cmd && matches!(&key,NativeKey::Character(s) if s=="+"||s=="=") {
                    self.menu_action(el, Native::Larger);
                } else {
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
