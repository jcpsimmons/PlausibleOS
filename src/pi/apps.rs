//! Pi's app tools. Source lives in the workspace, under apps/NAME. The
//! build and its test run happen before the user is asked to install
//! anything, so a prompt always offers an app that works.
use super::{
    build::{self, Settings},
    guide,
    tools::{TextFile, function, text},
};
use crate::{
    apps::{self, AppId, Package},
    platform::fs,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

const CB_SCRIPT: usize = super::script::SCRIPT_LIMIT;

pub(super) fn definitions() -> Vec<Value> {
    if !cfg!(feature = "apps") {
        return vec![];
    }
    let name = json!({"type":"string","description":"Short app name in lowercase, such as click-counter."});
    let one = |tool, desc| function(tool, desc, json!({"name":name}), &["name"]);
    vec![
        function(
            "app_guide",
            "How to write an app script. Call this once before app_write.",
            json!({}),
            &[],
        ),
        function(
            "app_write",
            "Save an app's complete script, check it and test-run it. Returns errors with line numbers. Installs nothing.",
            json!({
                "name":name,
                "code":{"type":"string","description":"The whole script."},
                "title":{"type":"string","description":"Window title."},
                "width":{"type":"integer","description":"Window width, 100 to 280."},
                "height":{"type":"integer","description":"Window height, 60 to 340."},
                "icon":{"type":"array","items":{"type":"string"},"description":"Optional. 16 strings of 16 letters: k black, w white, s silver, d gray, r red, g green, b blue, n navy, y yellow, o orange, p pink, c cyan, t teal, m maroon, . clear."}
            }),
            &["name", "code"],
        ),
        one(
            "app_run",
            "Install the app and open its window, or update the window if it is open.",
        ),
        one(
            "app_status",
            "Why an app you made stopped, if it did, and what it logged.",
        ),
        function("app_list", "List the installed apps.", json!({}), &[]),
        one("app_remove", "Uninstall an app you made. Keeps its script."),
    ]
}

/// Models send numbers as strings often enough to accept both.
fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<i32>, D::Error> {
    let v = Value::deserialize(d)?;
    let n = v
        .as_f64()
        .or_else(|| v.as_str()?.trim().trim_end_matches("px").parse().ok());
    Ok(n.map(|n| n as i32))
}
fn rows<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(a) => a
            .iter()
            .filter_map(|v| v.as_str().map(Into::into))
            .collect(),
        Value::String(s) => s.lines().map(|l| l.trim().into()).collect(),
        _ => vec![],
    })
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Args {
    name: String,
    code: Option<String>,
    title: Option<String>,
    #[serde(deserialize_with = "lenient")]
    width: Option<i32>,
    #[serde(deserialize_with = "lenient")]
    height: Option<i32>,
    #[serde(deserialize_with = "rows")]
    icon: Vec<String>,
}

enum Action {
    Guide,
    Write(Box<Args>),
    /// Holds the tested package once it is ready for approval.
    Run(Option<Box<Ready>>),
    /// Holds the exact text the user is asked to let out.
    Status(Option<String>),
    List,
    Remove,
}
struct Ready {
    package: Package,
    builds: u32,
    /// What the desktop said this package replaces. If that changes while
    /// the prompt is up, the approval no longer covers it.
    replaces: Option<String>,
}
fn replaces(package: &Package) -> Option<String> {
    apps::replacement(package).map(|r| r.question())
}
pub(super) struct AppTool {
    /// The folder under apps/ and the last part of the id.
    name: String,
    action: Action,
}

/// What happens when a tool reaches the front of the queue.
pub(super) enum Step {
    /// Show this and wait for the user.
    Ask(String),
    /// Nothing to approve.
    Done(Result<String, String>),
}
pub(super) enum Outcome {
    Text(Result<String, String>),
    /// Installed. Report once the window has settled.
    Started(AppId, String),
}

fn slug(name: &str) -> Result<String, String> {
    let mut s = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.is_empty() && !s.ends_with('-') {
            s.push('-');
        }
    }
    let s = s.trim_end_matches('-');
    if s.len() > 40 || AppId::new(&format!("pi.{s}")).is_none() {
        return Err(
            "name must be 1 to 40 lowercase letters, digits or hyphens and start with a letter."
                .into(),
        );
    }
    Ok(s.into())
}

/// Some models wrap code in a Markdown fence even inside an argument.
fn unfence(code: &str) -> &str {
    let t = code.trim();
    t.strip_prefix("```")
        .and_then(|s| s.strip_suffix("```"))
        .and_then(|s| s.split_once('\n'))
        .map_or(code, |(_, body)| body)
}

/// Apps Pi built, kept beside the Apps folder and out of Pi's reach.
#[derive(Default, Serialize, Deserialize)]
struct Ledger(BTreeMap<String, Record>);
#[derive(Serialize, Deserialize)]
struct Record {
    workspace: String,
    builds: u32,
    /// Hash of the package Pi installed. If someone puts another package
    /// under the same id, it stops being Pi's.
    package: u64,
}
enum Owner {
    Nobody,
    Here,
    Elsewhere(String),
    Stranger,
}

impl Ledger {
    fn path() -> Result<std::path::PathBuf, String> {
        apps::root()
            .map(|r| r.with_file_name("PiApps.json"))
            .ok_or_else(|| "This session has no Apps folder.".into())
    }
    fn load() -> Result<Self, String> {
        let path = Self::path()?;
        if fs::symlink_metadata(&path).is_err() {
            return Ok(Self::default());
        }
        let bytes = crate::kernel::read_file(&path, 1 << 20)?;
        serde_json::from_slice(&bytes).map_err(|_| "Pi's list of apps is damaged.".into())
    }
    fn save(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        crate::kernel::write_file(&Self::path()?, &bytes)
    }
    fn builds(&self, id: AppId) -> u32 {
        self.0.get(id.as_str()).map_or(0, |r| r.builds)
    }
    fn owner(&self, id: AppId, root: &Path) -> Owner {
        if !apps::list().iter().any(|a| a.id == id) {
            return Owner::Nobody;
        }
        let installed = apps::root()
            .map(|r| r.join(format!("{id}.pos")))
            .and_then(|p| crate::kernel::read_file(&p, apps::PACKAGE_LIMIT).ok())
            .map(|b| super::script::hash(0, &b));
        match self.0.get(id.as_str()) {
            Some(r) if Some(r.package) == installed => {
                if Path::new(&r.workspace) == root {
                    Owner::Here
                } else {
                    Owner::Elsewhere(r.workspace.clone())
                }
            }
            _ => Owner::Stranger,
        }
    }
}

fn load(root: &Path, name: &str) -> Result<(Settings, String), String> {
    let missing = |_| format!("There is no app in apps/{name}. Call app_write first.");
    let settings = TextFile::open(root, &format!("apps/{name}/app.json"), 60_000, false)
        .map_err(missing)?
        .data;
    let source = TextFile::open(root, &format!("apps/{name}/app.js"), 60_000, false)
        .map_err(missing)?
        .data;
    let settings =
        serde_json::from_str(&settings).map_err(|e| format!("apps/{name}/app.json: {e}"))?;
    Ok((settings, source))
}

/// Build and rehearse. Errors here are what Pi reads and fixes.
fn build(id: AppId, settings: &Settings, source: &str, builds: u32) -> Result<Package, String> {
    let package = build::package(id.as_str(), settings, source, builds)
        .map_err(|e| format!("The app does not build. {e}{}", quote(source, &e)))?;
    apps::rehearse(&package)
        .map_err(|e| format!("The app stopped in its test run. {e}{}", quote(source, &e)))?;
    Ok(package)
}

/// The line an error names, so Pi does not have to count.
fn quote(source: &str, error: &str) -> String {
    let line = error
        .split("Line ")
        .nth(1)
        .and_then(|s| s.split(':').next()?.parse::<usize>().ok())
        .and_then(|n| source.lines().nth(n.checked_sub(1)?));
    match line.map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => format!("\nThe line is: {}", l.chars().take(200).collect::<String>()),
        None => String::new(),
    }
}

/// Create apps/NAME without following a link out of the workspace.
fn make_folder(root: &Path, name: &str) -> Result<(), String> {
    let mut path = root.to_owned();
    for part in ["apps", name] {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err(format!("{} is not a folder.", path.display())),
            Err(_) => fs::create_dir(&path).map_err(|e| format!("{}\n{e}", path.display()))?,
        }
    }
    Ok(())
}

/// What an app says about itself. Its script writes the log and picks some of
/// the words in an error, and both can repeat what the user typed into it, so
/// this text leaves only after the user has read it.
fn status(id: AppId) -> String {
    let s = apps::status(id);
    let mut out = match (&s.fault, s.windows) {
        (Some(why), _) => format!("Stopped. {why}"),
        (None, 0) => "Installed. Its window is closed.".into(),
        (None, _) => "Running with no errors.".into(),
    };
    let skip = s.log.len().saturating_sub(20);
    if !s.log.is_empty() {
        out.push_str("\nLog:");
        for line in s.log.iter().skip(skip) {
            out.push('\n');
            out.extend(line.chars().take(160));
        }
    }
    out
}

impl AppTool {
    /// None for a name that is not an app tool.
    pub(super) fn parse(tool: &str, args: &str) -> Option<Result<Self, String>> {
        if !cfg!(feature = "apps") {
            return None;
        }
        tool.strip_prefix("app_")
            .map(|verb| Self::parse_verb(verb, args))
    }
    fn parse_verb(verb: &str, args: &str) -> Result<Self, String> {
        if args.len() > 6 * CB_SCRIPT + 16_384 {
            return Err("The script is too long.".into());
        }
        let args: Args = serde_json::from_str(args).map_err(|e| format!("Bad arguments: {e}"))?;
        let given = args.name.clone();
        let action = match verb {
            "guide" => Action::Guide,
            "list" => Action::List,
            "write" => {
                let code = args.code.as_deref().map(unfence).unwrap_or_default();
                if code.trim().is_empty() {
                    return Err("code is missing. Send the whole script.".into());
                }
                if code.len() > CB_SCRIPT || !text(code) {
                    return Err(format!("code must be text of at most {CB_SCRIPT} bytes."));
                }
                Action::Write(Box::new(Args {
                    code: Some(code.into()),
                    ..args
                }))
            }
            "run" | "reload" | "install" | "launch" => Action::Run(None),
            "status" => Action::Status(None),
            "remove" => Action::Remove,
            _ => {
                return Err("There is no such tool. Use app_guide, app_write, app_run, app_status, app_list or app_remove.".into());
            }
        };
        let name = match &action {
            Action::Guide | Action::List => String::new(),
            _ => slug(&given)?,
        };
        Ok(Self { name, action })
    }

    fn id(&self) -> AppId {
        AppId::new(&format!("pi.{}", self.name)).expect("checked in parse")
    }
    pub(super) fn is_guide(&self) -> bool {
        matches!(self.action, Action::Guide)
    }

    /// The new settings, filling gaps from the version on disk.
    fn settings(&self, args: &Args, root: &Path) -> Settings {
        let old = load(root, &self.name).ok().map(|(s, _)| s);
        let mut title = self.name.replace('-', " ");
        title[..1].make_ascii_uppercase();
        let mut s = old.unwrap_or(Settings {
            title,
            width: 240,
            height: 180,
            icon: vec![],
        });
        if let Some(t) = args
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            s.title = t.into();
        }
        s.width = args.width.unwrap_or(s.width);
        s.height = args.height.unwrap_or(s.height);
        if !args.icon.is_empty() {
            s.icon = args.icon.iter().take(32).cloned().collect();
        }
        s
    }

    /// Preparing this one runs the app before the user has said anything.
    pub(super) fn is_run(&self) -> bool {
        matches!(self.action, Action::Run(_))
    }

    /// Everything that can fail without the user is settled here.
    pub(super) fn prepare(&mut self, root: &Path) -> Step {
        match self.check(root) {
            Ok(step) => step,
            Err(e) => Step::Done(Err(e)),
        }
    }
    fn check(&mut self, root: &Path) -> Result<Step, String> {
        let name = &self.name;
        if let Action::Guide = self.action {
            return Ok(Step::Done(Ok(guide::GUIDE.into())));
        }
        if let Action::Write(args) = &self.action {
            let s = self.settings(args, root);
            let code = args.code.as_deref().unwrap_or_default();
            return Ok(Step::Ask(format!(
                "Save apps/{name}/app.js and apps/{name}/app.json, then test the app offscreen.\nTitle: {}\nWindow: {} by {}\n{} bytes\n{code}",
                s.title,
                s.width,
                s.height,
                code.len()
            )));
        }
        if let Action::List = self.action {
            return Ok(Step::Ask(
                "Send the names and ids of the installed apps to the provider.".into(),
            ));
        }
        let id = self.id();
        let ledger = Ledger::load()?;
        let owner = ledger.owner(id, root);
        let stranger = || format!("The app {id} was not made by Pi, so Pi cannot change it.");
        match self.action {
            Action::Status(_) => match owner {
                Owner::Here => {
                    let s = apps::status(id);
                    let text = status(id);
                    if s.fault.is_none() && s.log.is_empty() {
                        return Ok(Step::Done(Ok(text)));
                    }
                    let question = format!(
                        "Send this from {id} to the provider. It can include what you typed into the app.\n\n{text}"
                    );
                    self.action = Action::Status(Some(text));
                    Ok(Step::Ask(question))
                }
                Owner::Nobody => Err(format!("{name} is not installed. Call app_run first.")),
                _ => Err(stranger()),
            },
            Action::Remove => match owner {
                Owner::Here => Ok(Step::Ask(format!(
                    "Uninstall the app {id}, which Pi made.\nIts script stays in apps/{name}. An open window stays until you close it."
                ))),
                Owner::Nobody => Err(format!("{name} is not installed.")),
                Owner::Elsewhere(w) => Err(format!(
                    "Pi made {id} in another workspace, {w}. It can only be removed from there."
                )),
                Owner::Stranger => Err(stranger()),
            },
            _ => {
                if matches!(owner, Owner::Stranger) {
                    return Err(format!("{} Use another name.", stranger()));
                }
                let (settings, source) = load(root, name)?;
                let builds = ledger.builds(id);
                let package = build(id, &settings, &source, builds)?;
                let mut s = String::new();
                if let Owner::Elsewhere(w) = &owner {
                    s = format!("Pi made the installed app in another workspace, {w}.\n");
                }
                s += &apps::install_question(&package);
                s += "\n\nIt passed its test run. It cannot reach your files, the clipboard or the network. Pi asks before it reads the app's log or errors.";
                self.action = Action::Run(Some(Box::new(Ready {
                    replaces: replaces(&package),
                    package,
                    builds,
                })));
                Ok(Step::Ask(s))
            }
        }
    }

    /// The user said yes to what `prepare` showed.
    pub(super) fn run(self, root: &Path) -> Outcome {
        match self.perform(root) {
            Ok(o) => o,
            Err(e) => Outcome::Text(Err(e)),
        }
    }
    fn perform(self, root: &Path) -> Result<Outcome, String> {
        let done = |s: String| Ok(Outcome::Text(Ok(s)));
        let name = &self.name;
        match &self.action {
            Action::Write(args) => {
                let settings = self.settings(args, root);
                let code = args.code.as_deref().unwrap_or_default();
                make_folder(root, name)?;
                let json = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
                for (file, data) in [("app.js", code), ("app.json", &json)] {
                    TextFile::open(root, &format!("apps/{name}/{file}"), 60_000, true)?
                        .save(data)?;
                }
                build(self.id(), &settings, code, 0).map_err(|e| {
                    format!("Saved apps/{name}/app.js, but it needs a fix. {e}\nFix the script and call app_write again.")
                })?;
                done(format!(
                    "Saved apps/{name}/app.js. It builds and passed its test run. Call app_run with name {name} to install and open it."
                ))
            }
            Action::Run(Some(ready)) => {
                let package = &ready.package;
                let id = self.id();
                let mut ledger = Ledger::load()?;
                if replaces(package) != ready.replaces
                    || matches!(ledger.owner(id, root), Owner::Stranger)
                {
                    return Err(format!("{id} changed. Call app_run again."));
                }
                // The record goes first. An app without one would look like
                // someone else's, and Pi could never update or remove it.
                let record = Record {
                    workspace: root.to_string_lossy().into_owned(),
                    builds: ready.builds + 1,
                    package: super::script::hash(0, &package.encode()?),
                };
                let before = ledger.0.insert(id.to_string(), record);
                ledger.save()?;
                let windows = match apps::install_and_reload_approved(package) {
                    Ok((_, windows)) => windows,
                    Err(e) => {
                        match before {
                            Some(r) => ledger.0.insert(id.to_string(), r),
                            None => ledger.0.remove(id.as_str()),
                        };
                        return Err(match ledger.save() {
                            Ok(()) => e,
                            Err(also) => format!("{e}\n{also}"),
                        });
                    }
                };
                Ok(Outcome::Started(
                    id,
                    if windows > 0 {
                        "Updated the open window.".into()
                    } else {
                        "Installed. Its window opened.".into()
                    },
                ))
            }
            Action::Remove => {
                let id = self.id();
                let mut ledger = Ledger::load()?;
                // Something may have replaced it while the prompt was up.
                if !matches!(ledger.owner(id, root), Owner::Here) {
                    return Err(format!("{id} changed. Nothing was removed."));
                }
                apps::uninstall(id)?;
                ledger.0.remove(id.as_str());
                ledger.save()?;
                done(format!(
                    "Removed {name}. Its script is still in apps/{name}."
                ))
            }
            Action::List => {
                let ledger = Ledger::load()?;
                let mut out = String::new();
                for a in apps::list() {
                    let mine = match ledger.owner(a.id, root) {
                        Owner::Here => "made by Pi here",
                        Owner::Elsewhere(_) => "made by Pi in another workspace",
                        _ => "not made by Pi",
                    };
                    out.push_str(&format!("{} ({}), {mine}\n", a.manifest.name, a.id));
                }
                done(if out.is_empty() {
                    "No apps are installed.".into()
                } else {
                    out
                })
            }
            Action::Status(Some(text)) => done(text.clone()),
            Action::Guide | Action::Status(None) | Action::Run(None) => {
                Err("This tool was not prepared.".into())
            }
        }
    }
}

/// The report after an install, once the window has painted. Nobody is asked
/// before it goes out. An update hands over what the old version knew, so
/// even the first error can hold something the user typed.
pub(super) fn report(id: AppId, how: &str) -> String {
    match apps::status(id) {
        s if s.fault.is_some() => format!("{how} {}", stopped(&s.fault.unwrap())),
        s if s.windows == 0 => format!("{how} Its window is closed."),
        _ => format!("{how} Running with no errors."),
    }
}

/// All that Pi may hear of a fault without the user's say: that it happened,
/// and on which line.
pub(super) fn stopped(why: &str) -> String {
    let line = why
        .strip_prefix("Line ")
        .and_then(|s| s.split(':').next()?.parse::<u32>().ok());
    let place = line.map_or(String::new(), |n| format!(" at line {n}"));
    format!("It stopped{place}. Call app_status to ask the user for the reason.")
}
