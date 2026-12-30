//! APPS/SETUP/WIN/WSMAINT.C wsMaintainDlg and WSSET.C GetDriverName.
//! Only the post-installation maintenance window applies to a Mac bundle.
//! The boot names are the original VGA profile's compatibility aliases.
//! Options can expose the corresponding host devices without installing drivers.
use super::*;
use crate::platform::words;

#[derive(Default)]
pub struct Setup {
    native: bool,
    keyboard: Option<String>,
}

// TextInputSources.h. Read the selected keyboard layout name on demand,
// without requesting input monitoring or installing an event tap.
#[cfg(target_os = "macos")]
fn keyboard_layout() -> Option<String> {
    use core_foundation::{
        base::{CFType, CFTypeRef, TCFType},
        string::{CFString, CFStringRef},
    };
    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn TISCopyCurrentKeyboardInputSource() -> CFTypeRef;
        fn TISGetInputSourceProperty(source: CFTypeRef, key: CFStringRef) -> CFTypeRef;
        static kTISPropertyLocalizedName: CFStringRef;
    }
    // SAFETY: TIS calls run on AppKit's main thread. The Copy result
    // is owned. The localized-name property is a borrowed CFString.
    unsafe {
        if libc::pthread_main_np() == 0 {
            return None;
        }
        let source = TISCopyCurrentKeyboardInputSource();
        if source.is_null() {
            return None;
        }
        let source = CFType::wrap_under_create_rule(source);
        let name = TISGetInputSourceProperty(source.as_CFTypeRef(), kTISPropertyLocalizedName);
        if name.is_null() {
            return None;
        }
        Some(CFString::wrap_under_get_rule(name.cast()).to_string())
    }
}
#[cfg(not(target_os = "macos"))]
fn keyboard_layout() -> Option<String> {
    None
}

impl Setup {
    fn device(&self, i: usize, w: i32, h: i32) -> String {
        let description = DRIVERS[i].name(self.native);
        if !self.native {
            return description.into();
        }
        match i {
            0 => format!("{} / {w} x {h} desktop", words::DISPLAY),
            1 => self
                .keyboard
                .as_ref()
                .map(|s| format!("{} / {s}", words::SYSTEM))
                .unwrap_or_else(|| description.into()),
            2 => {
                let handed = if crate::control::swap_mouse_buttons() {
                    "left"
                } else {
                    "right"
                };
                let ms = crate::control::double_click_ms();
                format!("{} / {handed}-handed / {ms} ms", words::SYSTEM)
            }
            _ => description.into(),
        }
    }
}

struct Driver {
    label: &'static str,
    key: &'static str,
    boot: &'static str,
    description: &'static str,
}
impl Driver {
    fn name(&self, native: bool) -> &'static str {
        // GetDriverName prefers a description to the boot filename. A
        // missing key and an explicitly empty boot value differ in WIN.INI.
        if native && !self.description.is_empty() {
            self.description
        } else if self.boot.is_empty() && self.key != "network.drv" {
            self.key
        } else {
            self.boot
        }
    }
}
const DRIVERS: [Driver; 4] = [
    Driver {
        label: "Display:",
        key: "display.drv",
        boot: "vga.drv",
        description: words::DISPLAY_DRIVER,
    },
    Driver {
        label: "Keyboard:",
        key: "keyboard.typ",
        boot: "",
        description: words::KEYBOARD_DRIVER,
    },
    Driver {
        label: "Mouse:",
        key: "mouse.drv",
        boot: "mouse.drv",
        description: words::MOUSE_DRIVER,
    },
    Driver {
        label: "Network:",
        key: "network.drv",
        boot: "",
        description: "No Win16 network driver",
    },
];
impl App for Setup {
    fn title(&self) -> String {
        "Windows Setup".into()
    }
    fn menus(&self) -> Vec<Menu> {
        vec![
            (
                "&Options",
                vec![
                    Item::new("&Change System Settings...", "change").enabled(false),
                    Item::new("&Set Up Applications...", "install").enabled(false),
                    Item::new("&Add/Remove Windows Components...", "remove").enabled(false),
                    Item::sep(),
                    Item::new("Show &Native Devices", "native").checked(self.native),
                    Item::new("E&xit", "exit"),
                ],
            ),
            (
                "&Help",
                vec![
                    Item::new("&Contents", "help"),
                    Item::new("&Search for Help On...", "search").enabled(false),
                    Item::new("&How to Use Help", "usehelp"),
                    Item::sep(),
                    Item::new("&About Setup...", "about"),
                ],
            ),
        ]
    }
    fn draw(&self, c: &mut Canvas, r: Rect, _active: bool, _now: u64) {
        c.fill(r, WHITE);
        // DLG_MAINTAIN in MESSAGES/USA/WS.RC. Coordinates are in HELV 8
        // dialog units. The 13-pixel strike uses seven horizontal base units.
        for (i, d) in DRIVERS.iter().enumerate() {
            let y = r.y + ((4 + 10 * i as i32) * 13 + 4) / 8;
            let text = self.device(i, c.w, c.h);
            for (x, text) in [(10, d.label), (65, text.as_str())] {
                c.text(r.x + (x * 7 + 2) / 4, y, text, Font::NormalBold, BLACK)
            }
        }
    }
    fn event(&mut self, e: Event, _w: i32, _h: i32) -> Action {
        match e {
            Event::Command("native") | Event::Down(_, _, Mouse::Left, _, 2) => {
                self.native = !self.native;
                if self.native {
                    self.keyboard = keyboard_layout()
                }
            }
            Event::Key(Key::F(5), _) if self.native => self.keyboard = keyboard_layout(),
            Event::Command("exit") => return Action::Close,
            Event::Command("about") => return Action::About,
            Event::Command("usehelp") => {
                return message(
                    "Windows Setup Help",
                    "Press F1 for information about this window. Press Return to close the help message.",
                );
            }
            Event::Command("help") | Event::Key(Key::F(1), _) => {
                return message(
                    "Windows Setup",
                    "These are the Windows 3.1 VGA device names. Choose Options > Show Native Devices or double-click the list to see how PlausibleOS handles each device. F5 refreshes the keyboard layout. The mouse settings come from Control Panel. This window cannot change macOS drivers.",
                );
            }
            _ => (),
        }
        Action::None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maintain_dialog_switches_back_to_original_boot_names() {
        let mut s = Setup::default();
        assert_eq!(
            DRIVERS.each_ref().map(|d| d.name(s.native)),
            ["vga.drv", "keyboard.typ", "mouse.drv", ""]
        );
        s.event(Event::Command("native"), 385, 74);
        let (display, system) = (words::DISPLAY, words::SYSTEM);
        assert_eq!(
            s.device(0, 640, 480),
            format!("{display} / 640 x 480 desktop")
        );
        assert_eq!(
            s.device(0, 1024, 768),
            format!("{display} / 1024 x 768 desktop")
        );
        s.keyboard = Some("U.S.".into());
        assert_eq!(s.device(1, 640, 480), format!("{system} / U.S."));
        assert!(s.device(2, 640, 480).contains(" ms"));
        s.event(
            Event::Down(30, 11, Mouse::Left, Mods::default(), 2),
            385,
            74,
        );
        assert!(!s.native);
    }
}
