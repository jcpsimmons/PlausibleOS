//! macOS application entry point and reproducible, noninteractive diagnostics.
use plausibleos::{
    api::{Input, Key, Kind, Mods},
    desktop::Desktop,
};
use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "PlausibleOS for Apple Silicon

  PlausibleOS [FILE...]
  PlausibleOS --snapshot VIEW OUTPUT.png
  PlausibleOS --pdf INPUT OUTPUT.pdf
  PlausibleOS --app COMMAND (package tools, see --app help)
  PlausibleOS --metal-test
  PlausibleOS --host-test

Put --assets FOLDER first to use another asset pack, or set PLAUSIBLEOS_ASSETS.
Views: browser, webring, shareware, pi, providers, desktop, wallpaper, max, accessories, about, janus, help, notepad, write, paint, calc, scientific.
Prefix a view with dark- to preview PlausibleOS Dark.
Snapshots draw the live desktop without opening a window or reading saved settings.
PDF export accepts text, Write and Paintbrush files. Existing files are never replaced.";

fn snapshot(view: &str, path: &Path) -> Result<(), String> {
    let view = if let Some(name) = view.strip_prefix("dark-") {
        plausibleos::control::use_brand();
        name
    } else {
        view
    };
    let mut desktop = Desktop::new(640, 480);
    let (key, mods) = (
        Key::Char('w'),
        Mods {
            alt: true,
            ..Mods::default()
        },
    );
    match view {
        "about" => {
            desktop.event(Input::About);
        }
        "desktop" => {}
        "browser" => desktop.launch(Kind::Browser),
        "shareware" => desktop.launch(Kind::Shareware),
        "webring" => desktop.launch(Kind::Webring),
        "pi" | "providers" => {
            desktop.launch(Kind::Pi);
            if view == "providers" {
                desktop.event(Input::Key(Key::Char('m'), mods));
                desktop.event(Input::Key(Key::Char('e'), Mods::default()));
            }
        }
        "wallpaper" => {
            desktop.event(Input::Key(
                Key::Char('m'),
                Mods {
                    cmd: true,
                    ..Default::default()
                },
            ));
        }
        "max" => {
            let left = plausibleos::api::Mouse::Left;
            for _ in 0..2 {
                desktop.event(Input::Down(250, 60, left, Mods::default()));
                desktop.event(Input::Up(250, 60, left, Mods::default()));
            }
        }
        "janus" => {
            // Exercise the same Settings > Desktop > File selection that
            // a user makes. This desktop has no on-disk settings profile.
            desktop.launch(Kind::Control);
            desktop.event(Input::Key(Key::Char('s'), mods));
            desktop.event(Input::Key(Key::Char('d'), Mods::default()));
            desktop.event(Input::Key(Key::Char('f'), mods));
            desktop.event(Input::Text("J".into()));
            desktop.event(Input::Key(Key::Enter, Mods::default()));
            let command = Mods {
                cmd: true,
                ..Default::default()
            };
            desktop.event(Input::Key(Key::Char('w'), command));
            desktop.event(Input::Key(Key::Char('m'), command));
        }
        "help" => {
            desktop.event(Input::Key(Key::F(1), Mods::default()));
        }
        "accessories" | "calc" | "scientific" | "paint" | "notepad" | "write" => {
            desktop.event(Input::Key(key, mods));
            desktop.event(Input::Key(Key::Char('3'), Mods::default()));
            match view {
                "calc" | "scientific" => desktop.launch(Kind::Calc),
                "paint" => desktop.launch(Kind::Paint),
                "notepad" => desktop.launch(Kind::Notepad),
                "write" => desktop.launch(Kind::Write),
                _ => {}
            }
            if view == "scientific" {
                desktop.event(Input::Key(Key::Char('v'), mods));
                desktop.event(Input::Key(Key::Char('s'), Mods::default()));
            }
            desktop.event(Input::Move(320, 240, Mods::default()));
            // Reproduce the phase in the captured launch frames. Write
            // shows its caret immediately and Notepad was captured mid-blink.
            if view == "notepad" {
                desktop.event(Input::Tick(550));
            }
        }
        _ => return Err(USAGE.into()),
    }
    let c = desktop.render();
    let frame = image::RgbImage::from_fn(c.w as u32, c.h as u32, |x, y| {
        let [_, r, g, b] = c.pixels[(x + y * c.w as u32) as usize].to_be_bytes();
        image::Rgb([r, g, b])
    });
    frame
        .save_with_format(path, image::ImageFormat::Png)
        .map_err(|e| e.to_string())
}

fn run(mut args: Vec<OsString>) -> Result<(), String> {
    let mut folder = None;
    if args.first().is_some_and(|a| a == "--assets") {
        if args.len() < 2 {
            return Err(USAGE.into());
        }
        folder = Some(PathBuf::from(args.remove(1)));
        args.remove(0);
    }
    let command = args
        .first()
        .is_some_and(|a| a != "--" && a.to_string_lossy().starts_with("--"));
    let settings = env::var_os("HOME")
        .filter(|_| !command)
        .map(|h| PathBuf::from(h).join("Library/Application Support/PlausibleOS"));
    plausibleos::assets::launch(folder.as_deref(), settings.as_deref())?;
    match args.first().and_then(|a| a.to_str()) {
        Some("--help" | "-h") => {
            println!("{USAGE}");
            Ok(())
        }
        Some("--version" | "-V") => {
            println!("PlausibleOS {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("--pdf") if args.len() == 3 => {
            plausibleos::desktop::export_pdf(Path::new(&args[1]), Path::new(&args[2]))
        }
        Some("--snapshot") if args.len() == 3 => {
            snapshot(&args[1].to_string_lossy(), Path::new(&args[2]))
        }
        Some("--app") => plausibleos::apps::command_line(&args[1..]),
        #[cfg(target_os = "macos")]
        Some("--metal-test") if args.len() == 1 => plausibleos::host::metal_test(),
        #[cfg(target_os = "macos")]
        Some("--host-test") if args.len() == 1 => plausibleos::host::host_test(),
        Some(arg) if arg.starts_with('-') && arg != "--" && !arg.starts_with("-psn_") => {
            Err(USAGE.into())
        }
        _ => {
            #[cfg(target_os = "macos")]
            {
                let skip = usize::from(
                    args.first()
                        .is_some_and(|s| s == "--" || s.to_string_lossy().starts_with("-psn_")),
                );
                plausibleos::host::run(args.into_iter().skip(skip).map(PathBuf::from).collect())
            }
            #[cfg(not(target_os = "macos"))]
            {
                Err("The native application requires macOS and Metal.".into())
            }
        }
    }
}
fn main() -> ExitCode {
    match run(env::args_os().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("PlausibleOS: {error}");
            ExitCode::FAILURE
        }
    }
}
