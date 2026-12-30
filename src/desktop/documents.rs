//! Document lifecycle across modal native panels. An accepted save resumes
//! exactly one continuation. Cancel or I/O error never discards a document.
use super::*;
#[derive(Clone, Copy, Debug)]
pub(super) enum Continuation {
    Nothing,
    New,
    Open,
    Close,
    Quit,
}
#[derive(Clone, Copy, Debug)]
pub(super) enum Picker {
    Save(Continuation),
    Open,
    Import(&'static str),
    Export(&'static str),
}
/// Text formats Notepad has always opened by default. Each is listed so that
/// an installed app cannot claim it. Any other type still falls to Notepad
/// when no app holds it.
const TEXT_TYPES: &[&str] = &[
    "", "txt", "text", "md", "log", "ini", "inf", "cfg", "conf", "csv", "tsv", "json", "toml",
    "yaml", "yml", "xml", "html", "htm", "css", "js", "ts", "rs", "c", "h", "cpp", "hpp", "m",
    "py", "rb", "go", "sh", "bat", "cmd", "sql", "asm", "rc", "def", "ans", "pal", "me",
];

/// The program that owns a file type, if it is built in. Err explains a type
/// that never opens.
fn built_in(ext: &str) -> Option<Result<Kind, String>> {
    Some(match ext {
        "bmp" | "png" | "jpg" | "jpeg" | "pcx" | "msp" => Ok(Kind::Paint),
        "cal" => Ok(Kind::Calendar),
        "crd" => Ok(Kind::Cardfile),
        "clp" => Ok(Kind::Clipboard),
        "wri" => Ok(Kind::Write),
        "pif" => Ok(Kind::Pif),
        "rec" => Ok(Kind::Recorder),
        "pkg" => Ok(Kind::Packager),
        "wav" => Ok(Kind::SoundRecorder),
        "exe" | "com" | "dll" | "sys" | "drv" | "vxd" | "386" => {
            Err("PlausibleOS opens native Rust programs only. This file requires an x86 Windows or DOS runtime.".into())
        }
        _ if TEXT_TYPES.contains(&ext) => Ok(Kind::Notepad),
        _ => return None,
    })
}

/// True for a file type no installed app can take.
pub fn is_built_in_type(ext: &str) -> bool {
    ext == "pos" || built_in(ext).is_some()
}

pub fn association(path: &Path) -> Result<Kind, String> {
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    built_in(&ext)
        .unwrap_or_else(|| Ok(crate::apps::for_extension(&ext).map_or(Kind::Notepad, Kind::App)))
}
/// Offline counterpart of File > Print. Only the regular document loader
/// runs. No profile, recent-document list, window or print service is used.
pub fn export_pdf(input: &Path, output: &Path) -> Result<(), String> {
    if !output
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
    {
        return Err("Choose a .pdf output name.".into());
    }
    let kind = association(input)?;
    if !matches!(kind, Kind::Notepad | Kind::Paint | Kind::Write)
        || input
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
    {
        return Err("Choose a Notepad, Paintbrush or Write document.".into());
    }
    if !crate::platform::fs::symlink_metadata(input)
        .map_err(|e| e.to_string())?
        .is_file()
    {
        return Err("Please select a regular file.".into());
    }
    let mut app = create_app(kind, None);
    app.load(input)?;
    let document = app.print_job()?.finish()?;
    crate::kernel::create_file(output, &document.pdf)
}

impl Desktop {
    /// A package dropped on the desktop or opened in File Manager.
    fn install_app(&mut self, path: &Path) {
        use crate::apps;
        let package = crate::kernel::read_file(path, apps::PACKAGE_LIMIT)
            .and_then(|bytes| apps::Package::parse(&bytes));
        // Refuse what cannot be installed before asking about it.
        match package.and_then(|p| apps::check_file_types(&p).map(|()| p)) {
            Ok(p) => self.ask_install(apps::install_question(&p), p),
            Err(e) => self.installed(Err(e)),
        }
    }
    /// The user answered Yes to `ask_install`.
    pub(super) fn install_answered(&mut self, package: &crate::apps::Package) {
        let result = crate::apps::install_and_reload_approved(package);
        self.installed(result.map(|(id, _)| id))
    }
    fn installed(&mut self, result: Result<crate::apps::AppId, String>) {
        let text = match result {
            Ok(id) => format!(
                "{} is installed. Open it from the Applications group in Program Manager.",
                id.name()
            ),
            Err(e) => format!("This package was not installed.\n\n{e}"),
        };
        self.message("Install".into(), text)
    }
    /// Open a window for a package without installing it.
    pub fn preview_app(&mut self, package: crate::apps::Package) -> Result<(), String> {
        let id = package.id();
        let app = crate::apps::preview(package);
        if let Some(why) = crate::apps::status(id).fault {
            return Err(why);
        }
        self.launch_window(Kind::App(id), Some(app));
        Ok(())
    }
    /// Open Shareware on a registry and fetcher the caller chooses.
    pub fn open_shareware(&mut self, source: crate::shareware::Source) {
        let app = Box::new(crate::shareware::Shareware::new(source));
        self.launch_window(Kind::Shareware, Some(app));
    }
    pub(super) fn open_path(&mut self, path: PathBuf) {
        self.open_with(path, None, false);
    }
    pub(super) fn open_with(&mut self, path: PathBuf, preferred: Option<Kind>, minimized: bool) {
        if preferred.is_none() && crate::apps::is_package(&path) {
            return self.install_app(&path);
        }
        // Apply the same file-class and directory-entry checks whether the
        // caller named the program explicitly or relied on an association.
        let result = association(&path).and_then(|associated| {
            let kind = preferred.unwrap_or(associated);
            let mut app = create_app(kind, self.profile.clone());
            let metadata =
                crate::platform::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if !metadata.is_file() {
                return Err("Please select a regular file.".into());
            }
            app.load(&path)?;
            if let Some(id) = self.active()
                && !minimized
                && (self.win(id).kind == Kind::Files
                    || (preferred.is_some() && self.win(id).kind == Kind::Manager))
                && self.win(id).app.minimize_on_use()
            {
                self.minimize(id)
            }
            let id = self.launch_window(kind, Some(app));
            if minimized {
                self.minimize(id);
            }
            Ok(())
        });
        if let Err(e) = result {
            self.message("Open".into(), e)
        }
    }
    pub(super) fn close(&mut self, id: Handle) {
        if self.win(id).kind == Kind::Manager {
            self.capture = None;
            self.clear_menu();
            self.dialog = Some(Dialog::end_session(self.bounds()))
        } else {
            self.before(id, Continuation::Close)
        }
    }
    pub(super) fn quit(&mut self) {
        // Do not remove any window while the user can still cancel exit.

        self.continue_quit(None);
    }
    fn continue_quit(&mut self, after: Option<Handle>) {
        let end = after
            .and_then(|prev| self.z.iter().position(|&id| id == prev))
            .unwrap_or(self.z.len());
        let next = self.z[..end]
            .iter()
            .rev()
            .copied()
            .find(|&id| self.win(id).app.dirty());
        if let Some(id) = next {
            self.before(id, Continuation::Quit)
        } else {
            self.host.push(HostAction::Quit);
        }
    }
    /// True while any window holds edits that a browser tab would discard.
    pub fn unsaved(&self) -> bool {
        self.z.iter().any(|&id| self.win(id).app.dirty())
    }
    pub(super) fn before(&mut self, id: Handle, next: Continuation) {
        if self.win(id).app.dirty() {
            self.dialog = Some(Dialog::question(id, self.win(id), next, self.bounds()));
        } else {
            self.resume(id, next)
        }
    }
    pub(super) fn resume(&mut self, id: Handle, next: Continuation) {
        match next {
            Continuation::Nothing => {}
            Continuation::New => {
                let win = self.win_mut(id);
                win.app.new_document();
                win.mark_revision()
            }
            Continuation::Close => {
                self.capture = None;
                self.clear_menu();
                self.last_click = None;
                self.z.retain(|&x| x != id);
                self.windows.remove(id);
                if self.selected_icon == Some(id) {
                    self.selected_icon = None
                }
            }
            Continuation::Quit => self.continue_quit(Some(id)),
            Continuation::Open => self.choose_file(id, Picker::Open),
        }
    }
    pub fn file_dialog_open(&self) -> bool {
        self.file_dialog.is_some()
    }
    pub(super) fn ask_file(&mut self, action: HostAction) {
        let (name, ext) = match &action {
            HostAction::Open(ext) => (None, ext),
            HostAction::Save(name, ext) => (Some(name.clone()), ext),
            _ => unreachable!(),
        };
        self.capture = None;
        let name = if let Some((id, Picker::Save(_))) = self.picker
            && self.win(id).kind == Kind::Notepad
            && self.win(id).app.path().is_none()
        {
            Some("*.txt".into())
        } else {
            name
        };
        let mut dlg = crate::commdlg::FileDialog::new(name, ext.clone());
        dlg.input(&Input::Tick(self.now), self.screen.w, self.screen.h);
        self.file_dialog = Some((dlg, action));
    }
    pub(super) fn dialog_input(&mut self, e: &Input) {
        use crate::commdlg::Response;
        let Some((d, action)) = &mut self.file_dialog else {
            return;
        };
        let is_save = matches!(action, HostAction::Save(..));
        match d.input(e, self.screen.w, self.screen.h) {
            Response::Pending => {}
            Response::Path(path) => self.picker_response(Some(path), is_save),
            Response::Cancel => self.picker_response(None, is_save),
            Response::Copy(s) => {
                crate::paint::clear_clipboard();
                self.host.push(HostAction::SetClipboard(s))
            }
            Response::Paste => self.host.push(HostAction::GetClipboard),
            Response::Native => {
                let (_, action) = self.file_dialog.take().unwrap();
                self.host.push(action)
            }
        }
    }
    pub(super) fn choose_file(&mut self, id: Handle, picker: Picker) {
        self.picker = Some((id, picker));
        if matches!(picker, Picker::Import("pi_workspace")) {
            // The Win16 file dialog accepts files only. Route the native
            // directory chooser through the same pending import handle.
            self.capture = None;
            self.host.push(HostAction::Folder);
            return;
        }
        let ext = if matches!(picker, Picker::Import("paint_palette")) {
            vec!["pal"]
        } else {
            self.win(id).app.extensions()
        };
        self.ask_file(HostAction::Open(ext));
    }
    pub(super) fn save(&mut self, id: Handle, save_as: bool, next: Continuation) {
        if !save_as
            && let Some(p) = self.win(id).app.path().map(Path::to_path_buf)
            && !crate::platform::session_only(&p)
        {
            // A second window or another Mac app may have saved the
            // same name while we were editing. Require explicit Save As.
            if let Some(old) = &self.win(id).revision
                && crate::platform::fs::symlink_metadata(&p)
                    .and_then(|current| crate::kernel::unchanged(old, &current))
                    .is_err()
            {
                return self.message("Save".into(),"This file changed or moved since you opened it. Your edits are still here. Use Save As to save a copy.".into());
            }
            self.write(id, p, next);
            return;
        }
        self.picker = Some((id, Picker::Save(next)));
        let app = &self.win(id).app;
        self.ask_file(HostAction::Save(app.filename(), app.save_extensions()));
    }
    fn write(&mut self, id: Handle, path: PathBuf, next: Continuation) {
        match self.win_mut(id).app.save(&path) {
            Ok(()) => {
                self.win_mut(id).mark_revision();
                self.resume(id, next)
            }
            Err(e) => self.message("Save".into(), e),
        }
    }
    pub(super) fn picker_response(&mut self, path: Option<PathBuf>, is_save: bool) {
        let Some((id, picker)) = self.picker else {
            return;
        };
        if is_save != matches!(picker, Picker::Save(_) | Picker::Export(_)) {
            return;
        }
        self.picker = None;
        self.file_dialog = None;
        let Some(path) = path else { return };
        if self.windows.get(id).is_none() {
            return;
        }
        let result = match picker {
            Picker::Open => self.win_mut(id).app.load(&path),
            Picker::Export(op) => self.win(id).app.export(op, &path),
            Picker::Import(op) => self.win_mut(id).app.import(op, &path),
            Picker::Save(next) => {
                self.write(id, path, next);
                return;
            }
        };
        match result {
            Ok(()) if matches!(picker, Picker::Open) => self.win_mut(id).mark_revision(),
            Err(e) => self.message(if is_save { "Save" } else { "Open" }.into(), e),
            _ => {}
        }
    }
}
