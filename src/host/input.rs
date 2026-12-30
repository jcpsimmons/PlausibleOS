//! Translate AppKit's events to the desktop API without sending command text.
use winit::{
    event::{Modifiers, MouseButton, MouseScrollDelta},
    keyboard::{Key as NativeKey, ModifiersKeyState, NamedKey},
};

use crate::api::{Input, Key, Mods, Mouse};

pub(super) fn modifiers(m: Modifiers) -> Mods {
    let state = m.state();
    // Left Option opens Win16 menus. Right Option still enters accented
    // characters and symbols on international Mac layouts.
    let alt = state.alt_key()
        && (m.ralt_state() != ModifiersKeyState::Pressed
            || m.lalt_state() == ModifiersKeyState::Pressed);
    Mods {
        shift: state.shift_key(),
        ctrl: state.control_key(),
        alt,
        cmd: state.super_key(),
    }
}

pub(super) fn button(button: MouseButton) -> Option<Mouse> {
    match button {
        MouseButton::Left => Some(Mouse::Left),
        MouseButton::Right => Some(Mouse::Right),
        MouseButton::Middle => Some(Mouse::Middle),
        _ => None,
    }
}

pub(super) fn key(k: &NativeKey) -> Option<Key> {
    use NamedKey as N;
    Some(match k {
        NativeKey::Character(text) => Key::Char(text.chars().next()?.to_ascii_lowercase()),
        NativeKey::Named(named) => match named {
            N::Enter => Key::Enter,
            N::Space => Key::Space,
            N::Escape => Key::Escape,
            N::Tab => Key::Tab,
            N::Backspace => Key::Backspace,
            N::Delete => Key::Delete,
            N::Insert => Key::Insert,
            N::ArrowLeft => Key::Left,
            N::ArrowRight => Key::Right,
            N::ArrowUp => Key::Up,
            N::ArrowDown => Key::Down,
            N::Home => Key::Home,
            N::End => Key::End,
            N::PageUp => Key::PageUp,
            N::PageDown => Key::PageDown,
            N::F1 => Key::F(1),
            N::F2 => Key::F(2),
            N::F3 => Key::F(3),
            N::F4 => Key::F(4),
            N::F5 => Key::F(5),
            N::F6 => Key::F(6),
            N::F7 => Key::F(7),
            N::F8 => Key::F(8),
            N::F9 => Key::F(9),
            N::F10 => Key::F(10),
            N::F11 => Key::F(11),
            N::F12 => Key::F(12),
            _ => return None,
        },
        _ => return None,
    })
}

/// Every mapped key reports its release. Games steer by what is held.
pub(super) fn release(k: &NativeKey, mods: Mods) -> Option<Input> {
    key(k).map(|k| Input::KeyUp(k, mods))
}

pub(super) fn keyboard(
    k: &NativeKey,
    text: Option<&str>,
    mods: Mods,
) -> impl Iterator<Item = Input> {
    let key = key(k).map(|k| {
        // AppKit's Cancel command. Keep Cmd+Shift+. available for toggling
        // hidden files in the Windows file dialog.
        if k == Key::Char('.') && mods.cmd && !mods.shift && !mods.ctrl && !mods.alt {
            Input::Key(Key::Escape, Mods::default())
        } else {
            Input::Key(k, mods)
        }
    });
    let printable = matches!(
        k,
        NativeKey::Character(_) | NativeKey::Named(NamedKey::Space)
    );
    let typed = text
        .filter(|s| {
            printable
                && !mods.shortcut()
                && !mods.alt
                && !s.is_empty()
                && !s.chars().any(char::is_control)
        })
        .map(|s| Input::Text(s.into()));
    key.into_iter().chain(typed)
}

/// A trackpad often sends tiny fractions of a line. Round only after the
/// accumulated motion crosses a whole line so gentle scrolling is usable.
#[derive(Default)]
pub(super) struct Wheel {
    x: f64,
    y: f64,
}

impl Wheel {
    pub fn scroll(&mut self, delta: MouseScrollDelta, scale: u32) -> (i32, i32) {
        let (dx, dy) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (x as f64, y as f64),
            MouseScrollDelta::PixelDelta(p) => {
                let unit = 18.0 * scale as f64;
                (p.x / unit, p.y / unit)
            }
        };
        self.x += dx;
        self.y += dy;
        let result = (self.x as i32, self.y as i32);
        self.x = self.x.fract();
        self.y = self.y.fract();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_and_control_keys_never_insert_text() {
        let key = NativeKey::Character("S".into());
        for mods in [
            Mods {
                cmd: true,
                ..Mods::default()
            },
            Mods {
                ctrl: true,
                ..Mods::default()
            },
            Mods {
                alt: true,
                ..Mods::default()
            },
        ] {
            let mut events = keyboard(&key, Some("S"), mods);
            assert!(matches!(events.next(), Some(Input::Key(Key::Char('s'), _))));
            assert!(events.next().is_none());
        }
        assert_eq!(
            keyboard(
                &NativeKey::Named(NamedKey::Enter),
                Some("\r"),
                Mods::default()
            )
            .count(),
            1
        );
    }

    #[test]
    fn every_mapped_key_reports_its_release() {
        for (native, expected) in [
            (NativeKey::Named(NamedKey::ArrowLeft), Key::Left),
            (NativeKey::Named(NamedKey::ArrowDown), Key::Down),
            (NativeKey::Named(NamedKey::Insert), Key::Insert),
            (NativeKey::Character("D".into()), Key::Char('d')),
        ] {
            assert!(matches!(
                release(&native, Mods::default()),
                Some(Input::KeyUp(k, _)) if k == expected
            ));
        }
        assert!(release(&NativeKey::Named(NamedKey::Shift), Mods::default()).is_none());
    }

    #[test]
    fn mac_cancel_keeps_hidden_files_shortcut_distinct() {
        let key = NativeKey::Character(".".into());
        for shift in [false, true] {
            let mods = Mods {
                cmd: true,
                shift,
                ..Mods::default()
            };
            let mut events = keyboard(&key, Some("."), mods);
            let expected = if shift { Key::Char('.') } else { Key::Escape };
            assert!(matches!(events.next(), Some(Input::Key(k,_)) if k==expected));
            assert!(events.next().is_none());
        }
    }

    #[test]
    fn function_keys_do_not_leak_appkit_private_use_characters() {
        for (key, raw) in [
            (NamedKey::F1, "\u{f704}"),
            (NamedKey::ArrowDown, "\u{f701}"),
            (NamedKey::Delete, "\u{f728}"),
        ] {
            let key = NativeKey::Named(key);
            let mut events = keyboard(&key, Some(raw), Mods::default());
            assert!(matches!(events.next(), Some(Input::Key(..))));
            assert!(events.next().is_none());
        }
    }

    #[test]
    fn typing_preserves_shift_space_and_unicode() {
        let mods = Mods {
            shift: true,
            ..Mods::default()
        };
        let letters = NativeKey::Character("Abc".into());
        let mut events = keyboard(&letters, Some("Abc"), mods);
        assert!(matches!(events.next(), Some(Input::Key(Key::Char('a'), _))));
        assert!(matches!(events.next(),Some(Input::Text(s)) if s=="Abc"));
        assert!(events.next().is_none());
        let space = NativeKey::Named(NamedKey::Space);
        assert!(matches!(keyboard(&space,Some(" "),mods).nth(1),Some(Input::Text(s)) if s==" "));
        assert!(matches!(keyboard(&letters,Some("Δ"),mods).nth(1),Some(Input::Text(s)) if s=="Δ"));
    }

    #[test]
    fn fractional_scroll_retains_the_remainder() {
        let mut wheel = Wheel::default();
        let d = MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(9.0, -18.0));
        assert_eq!(wheel.scroll(d, 2), (0, 0));
        assert_eq!(wheel.scroll(d, 2), (0, -1));
        assert_eq!(wheel.scroll(d, 2), (0, 0));
        assert_eq!(wheel.scroll(d, 2), (1, -1));
        assert_eq!(
            wheel.scroll(MouseScrollDelta::LineDelta(-2.0, 3.0), 2),
            (-2, 3)
        );
    }
}
