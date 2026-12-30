//! Small AppKit bridge. No AppKit objects escape their main-thread callbacks.

use std::{
    ffi::{CStr, OsStr, c_char},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    ptr,
    sync::OnceLock,
};

use metal::MetalLayer;
use objc::{
    declare::MethodImplementation,
    msg_send,
    rc::StrongPtr,
    runtime::{Class, Object, Sel, YES, class_addMethod},
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::{event_loop::EventLoopProxy, window::Window};

use super::layout::Mode;

type Id = *mut Object;

// Resolve selectors using the public runtime API. objc 0.2's legacy
// selector macro uses a feature of its caller to detect old Clippy.
macro_rules! sel {
    ($name:ident) => { Sel::register(stringify!($name)) };
    ($($name:ident:)+) => { Sel::register(concat!($(stringify!($name),":"),+)) };
}

pub(super) use sel;

#[derive(Debug)]
pub(super) enum Native {
    Quit,
    About,
    CheckUpdates,
    Open(PathBuf),
    Mode(Mode),
    Larger,
    Smaller,
    Reset,
    Fullscreen,
    SheetReady,
    PrintDone,
}

static EVENTS: OnceLock<EventLoopProxy<Native>> = OnceLock::new();

pub(super) fn send(action: Native) -> bool {
    EVENTS
        .get()
        .is_some_and(|proxy| proxy.send_event(action).is_ok())
}

/// Retain the winit delegate and its event routing. Add only optional methods
/// which it doesn't implement so Finder opens and Dock Quit reach the same
/// unsaved-document checks as the corresponding actions inside the desktop.
pub(super) fn register(proxy: EventLoopProxy<Native>) -> Result<(), String> {
    EVENTS
        .set(proxy)
        .map_err(|_| "AppKit event loop already registered")?;
    // SAFETY: Called on the main thread immediately after winit installs its
    // delegate, before NSApplication starts. The signatures below match the
    // documented NSApplicationDelegate selectors and NSMenu target action.
    unsafe {
        let app: Id = msg_send![
            Class::get("NSApplication").expect("missing NSApplication"),
            sharedApplication
        ];
        let delegate: Id = msg_send![app, delegate];
        if delegate.is_null() || (*delegate).class().name() != "WinitApplicationDelegate" {
            return Err("Unexpected AppKit event delegate".into());
        }
        let class = (*delegate).class() as *const Class as *mut Class;
        let quit = should_terminate as extern "C" fn(&Object, Sel, Id) -> usize;
        let open = open_files as extern "C" fn(&Object, Sel, Id, Id);
        let menu = menu_action as extern "C" fn(&Object, Sel, Id);
        for (selector, imp, encoding) in [
            (sel!(applicationShouldTerminate:), quit.imp(), c"Q@:@"),
            (sel!(application:openFiles:), open.imp(), c"v@:@@"),
            (sel!(plausibleMenuAction:), menu.imp(), c"v@:@"),
        ] {
            if class_addMethod(class, selector, imp, encoding.as_ptr()) != YES {
                return Err(format!(
                    "Could not register AppKit selector {}",
                    selector.name()
                ));
            }
        }
        // AppKit caches which optional delegate selectors it can call.
        let _: () = msg_send![app, setDelegate:ptr::null_mut::<Object>()];
        let _: () = msg_send![app, setDelegate:delegate];
    }
    Ok(())
}

extern "C" fn should_terminate(_: &Object, _: Sel, _: Id) -> usize {
    // NSTerminateCancel until the desktop has accepted or cancelled all
    // prompts. On acceptance the winit loop exits normally through HostAction.
    if send(Native::Quit) { 0 } else { 1 }
}

extern "C" fn open_files(_: &Object, _: Sel, app: Id, paths: Id) {
    // SAFETY: NSApplication supplies an NSArray<NSString *> whose path bytes
    // are valid for this callback. Copy each path before enqueueing it.
    unsafe {
        let count: usize = msg_send![paths, count];
        let mut ok = true;
        for i in 0..count {
            let ns_path: Id = msg_send![paths,objectAtIndex:i];
            let bytes: *const c_char = msg_send![ns_path, fileSystemRepresentation];
            if bytes.is_null() {
                ok = false;
            } else {
                let path = OsStr::from_bytes(CStr::from_ptr(bytes).to_bytes());
                ok &= send(Native::Open(path.into()));
            }
        }
        let status: usize = if ok { 0 } else { 2 };
        let _: () = msg_send![app,replyToOpenOrPrint:status];
    }
}

const ABOUT: isize = 3110;
const VGA: isize = 3111;
const RESIZE: isize = 3112;
const LARGER: isize = 3113;
const SMALLER: isize = 3114;
const RESET: isize = 3115;
const FULL: isize = 3116;
const UPDATES: isize = 3117;

extern "C" fn menu_action(_: &Object, _: Sel, sender: Id) {
    // SAFETY: Only the NSMenuItems created below target this selector.
    let tag: isize = unsafe { msg_send![sender, tag] };
    let _ = send(match tag {
        ABOUT => Native::About,
        UPDATES => Native::CheckUpdates,
        VGA => Native::Mode(Mode::Vga),
        RESIZE => Native::Mode(Mode::Resizable),
        LARGER => Native::Larger,
        SMALLER => Native::Smaller,
        RESET => Native::Reset,
        FULL => Native::Fullscreen,
        _ => return,
    });
}

pub(super) fn string(value: &CStr) -> Id {
    // SAFETY: Input is a NUL-terminated UTF-8 title or identifier. The
    // NSString is autoreleased and copied by its containing menu/item.
    unsafe {
        msg_send![Class::get("NSString").expect("missing NSString"),stringWithUTF8String:value.as_ptr()]
    }
}

fn set_target(item: Id, delegate: Id, tag: isize) {
    // SAFETY: item and delegate come from NSApplication on its main thread.
    unsafe {
        let _: () = msg_send![item,setTag:tag];
        let _: () = msg_send![item,setTarget:delegate];
        let _: () = msg_send![item,setAction:sel!(plausibleMenuAction:)];
    }
}

pub(super) struct Menu(StrongPtr);

impl Menu {
    pub(super) fn install() -> Result<Self, String> {
        // SAFETY: winit constructs the default menubar before the resumed
        // callback. ARC ownership of new NSMenu is transferred to StrongPtr.
        unsafe {
            let app: Id = msg_send![
                Class::get("NSApplication").expect("missing NSApplication"),
                sharedApplication
            ];
            let delegate: Id = msg_send![app, delegate];
            let bar: Id = msg_send![app, mainMenu];
            if bar.is_null() {
                return Err("Missing AppKit menu bar".into());
            }
            let first: Id = msg_send![bar,itemAtIndex:0_isize];
            let app_menu: Id = msg_send![first, submenu];
            // winit uses the executable name for menu titles. Keep the same
            // brand when running from Cargo or from the assembled .app.
            let count: isize = msg_send![app_menu, numberOfItems];
            for index in 0..count {
                let item: Id = msg_send![app_menu, itemAtIndex:index];
                let action: Sel = msg_send![item, action];
                let label = if action == sel!(orderFrontStandardAboutPanel:) {
                    set_target(item, delegate, ABOUT);
                    c"About PlausibleOS"
                } else if action == sel!(hide:) {
                    c"Hide PlausibleOS"
                } else if action == sel!(terminate:) {
                    c"Quit PlausibleOS"
                } else {
                    continue;
                };
                let _: () = msg_send![item, setTitle:string(label)];
            }
            // Directly under About, where Mac apps keep it.
            let item: Id = msg_send![app_menu,insertItemWithTitle:string(c"Check for Updates…") action:sel!(plausibleMenuAction:) keyEquivalent:string(c"") atIndex:1_isize];
            set_target(item, delegate, UPDATES);
            let title = string(c"View");
            let parent: Id = msg_send![bar,addItemWithTitle:title action:ptr::null::<()>() keyEquivalent:string(c"")];
            let view: Id = msg_send![Class::get("NSMenu").expect("missing NSMenu"), alloc];
            let view: Id = msg_send![view,initWithTitle:title];
            let view = StrongPtr::new(view);
            let _: () = msg_send![parent,setSubmenu:*view];
            const CMD: usize = 1 << 20;
            const CTRL: usize = 1 << 18;
            for (label, key, tag, mask) in [
                (c"VGA Desktop (640 × 480)", c"1", VGA, CMD),
                (c"Resizable Desktop", c"2", RESIZE, CMD),
                (c"Zoom In", c"=", LARGER, CMD),
                (c"Zoom Out", c"-", SMALLER, CMD),
                (c"Reset Zoom", c"0", RESET, CMD),
                (c"Enter Full Screen", c"f", FULL, CMD | CTRL),
            ] {
                if tag == LARGER || tag == FULL {
                    let sep: Id = msg_send![
                        Class::get("NSMenuItem").expect("missing NSMenuItem"),
                        separatorItem
                    ];
                    let _: () = msg_send![*view,addItem:sep];
                }
                let item: Id = msg_send![*view,addItemWithTitle:string(label) action:sel!(plausibleMenuAction:) keyEquivalent:string(key)];
                set_target(item, delegate, tag);
                let _: () = msg_send![item,setKeyEquivalentModifierMask:mask];
            }
            let menu = Self(view);
            menu.update(Mode::Vga, false);
            Ok(menu)
        }
    }

    /// Send actions directly to this process's delegate. This does not open
    /// a menu, issue a system quit, synthesize input or contact another app.
    pub(super) fn probe(&self) -> Result<(), String> {
        // SAFETY: Registered selectors and argument types match register().
        unsafe {
            let app: Id = msg_send![
                Class::get("NSApplication").expect("missing NSApplication"),
                sharedApplication
            ];
            let delegate: Id = msg_send![app, delegate];
            let bar: Id = msg_send![app, mainMenu];
            let first: Id = msg_send![bar, itemAtIndex:0_isize];
            let app_menu: Id = msg_send![first, submenu];
            for title in [
                c"About PlausibleOS",
                c"Hide PlausibleOS",
                c"Quit PlausibleOS",
            ] {
                let item: Id = msg_send![app_menu, itemWithTitle:string(title)];
                if item.is_null() {
                    return Err(format!(
                        "Missing application menu item {}",
                        title.to_string_lossy()
                    ));
                }
            }
            for tag in [RESIZE, VGA] {
                let item: Id = msg_send![*self.0,itemWithTag:tag];
                if item.is_null() {
                    return Err("Missing desktop menu item".into());
                }
                let _: () = msg_send![delegate,plausibleMenuAction:item];
            }
            let result: usize = msg_send![delegate,applicationShouldTerminate:app];
            if result != 0 {
                return Err("AppKit quit bypassed desktop guard".into());
            }
        }
        Ok(())
    }

    pub(super) fn update(&self, mode: Mode, fullscreen: bool) {
        // SAFETY: StrongPtr keeps the menu with all of its items alive.
        unsafe {
            for (tag, active) in [(VGA, mode == Mode::Vga), (RESIZE, mode == Mode::Resizable)] {
                let item: Id = msg_send![*self.0,itemWithTag:tag];
                let _: () = msg_send![item,setState:isize::from(active)];
            }
            let full: Id = msg_send![*self.0,itemWithTag:FULL];
            let label = if fullscreen {
                c"Exit Full Screen"
            } else {
                c"Enter Full Screen"
            };
            let _: () = msg_send![full,setTitle:string(label)];
        }
    }
}

pub(super) fn attach_layer(window: &Window, layer: &mut MetalLayer) -> Result<(), String> {
    let handle = window.window_handle().map_err(|e| e.to_string())?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return Err("Expected an AppKit content view".into());
    };
    let view = handle.ns_view.as_ptr().cast::<Object>();
    // SAFETY: The winit handle borrows this live NSView on the main thread.
    // NSView retains CAMetalLayer, which Display also owns while presenting.
    unsafe {
        let _: () = msg_send![view,setWantsLayer:YES];
        let layer = (layer.as_mut() as *mut metal::MetalLayerRef).cast::<Object>();
        let _: () = msg_send![view,setLayer:layer];
    }
    Ok(())
}

pub(super) fn beep() {
    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        fn NSBeep();
    }
    // SAFETY: Delivered from the live main-thread event handler only.
    unsafe { NSBeep() }
}

// Only for an explicit handoff from Janus Navigator. First launch stays
// within the PlausibleOS desktop and never reaches NSWorkspace.
pub(super) fn browse(raw: &str) -> bool {
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return false;
    }
    let Ok(address) = std::ffi::CString::new(url.as_str()) else {
        return false;
    };
    // SAFETY: Main-thread callback. Both autoreleased objects live through
    // openURL: and the UTF-8 string is copied by NSString.
    unsafe {
        let link: Id = msg_send![Class::get("NSURL").unwrap(),URLWithString:string(&address)];
        if link.is_null() {
            return false;
        }
        let workspace: Id = msg_send![Class::get("NSWorkspace").unwrap(), sharedWorkspace];
        let ok: objc::runtime::BOOL = msg_send![workspace,openURL:link];
        ok == YES
    }
}
