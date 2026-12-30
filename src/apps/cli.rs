//! `PlausibleOS --app`, the headless tools for people who write apps.
use super::*;
use std::ffi::OsString;

pub const USAGE: &str = "PlausibleOS --app COMMAND

  pack DIR OUTPUT.pos          build a package from manifest.json, app.wasm and icon.png
  check FILE.pos               validate a package without installing it
  snapshot FILE.pos OUT.png    draw the app's window without opening one
  install FILE.pos             install a new app for this user
  replace FILE.pos             install over a copy that is already there
  remove ID                    uninstall
  list                         show installed apps

Restart PlausibleOS after install, replace or remove. Dropping a .pos file on a
running desktop installs it immediately.";

fn read(path: &Path) -> Result<Package, String> {
    Package::parse(&crate::kernel::read_file(path, PACKAGE_LIMIT)?)
}

fn attach_home() -> Result<(), String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set.")?;
    attach(PathBuf::from(home).join("Library/Application Support/PlausibleOS/Apps"));
    Ok(())
}

/// Bounded read of one source file. Unlike an installed package, a source
/// directory may contain symlinks, so this uses the ordinary file calls.
fn source(path: PathBuf, limit: usize) -> Result<Vec<u8>, String> {
    let error = |e: std::io::Error| format!("{}\n{e}", path.display());
    if std::fs::metadata(&path).map_err(error)?.len() > limit as u64 {
        return Err(format!("{} exceeds {limit} bytes.", path.display()));
    }
    std::fs::read(&path).map_err(error)
}

pub fn command_line(args: &[OsString]) -> Result<(), String> {
    let text: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
    let words: Vec<&str> = text.iter().map(AsRef::as_ref).collect();
    let path = |i: usize| Path::new(&args[i]);
    match words[..] {
        ["pack", _, _] => {
            let dir = path(1);
            let png = dir.join("icon.png");
            let icon = png.exists().then(|| source(png, ICON_LIMIT)).transpose()?;
            let package = Package::from_parts(
                &source(dir.join("manifest.json"), MANIFEST_LIMIT)?,
                &source(dir.join("app.wasm"), MODULE_LIMIT)?,
                icon.as_deref(),
            )?;
            crate::kernel::write_file(path(2), &package.encode()?)
        }
        ["check", _] => {
            let m = read(path(1))?.manifest;
            println!("{} {} ({}) is valid.", m.name, m.version, m.id);
            Ok(())
        }
        ["snapshot", _, _] => {
            let mut desktop = crate::desktop::Desktop::new(640, 480);
            desktop.preview_app(read(path(1))?)?;
            let c = desktop.render();
            image::RgbImage::from_fn(c.w as u32, c.h as u32, |x, y| {
                let [_, r, g, b] = c.pixels[(x + y * c.w as u32) as usize].to_be_bytes();
                image::Rgb([r, g, b])
            })
            .save_with_format(path(2), image::ImageFormat::Png)
            .map_err(|e| e.to_string())
        }
        ["install", _] => {
            attach_home()?;
            let package = read(path(1))?;
            if let Some(r) = replacement(&package) {
                return Err(format!(
                    "{}\n\nTo do that, use --app replace.",
                    r.question()
                ));
            }
            println!("Installed {}.", install_package(&package)?);
            Ok(())
        }
        ["replace", _] => {
            attach_home()?;
            println!("Installed {}.", install_approved(&read(path(1))?)?);
            Ok(())
        }
        ["remove", id] => {
            attach_home()?;
            uninstall(find(id).ok_or("No installed app has that id.")?)
        }
        ["list"] => {
            attach_home()?;
            for app in list() {
                println!(
                    "{}\t{}\t{}",
                    app.id, app.manifest.version, app.manifest.name
                );
            }
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}
