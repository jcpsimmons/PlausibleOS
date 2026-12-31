//! Pi for PlausibleOS. PI.C's conversation, tool queue and Stop semantics
//! use a cancellable worker in place of polling PINET.DLL from the UI.
mod apps;
mod backend;
mod build;
mod guide;
// Only the sandboxed interpreter uses all of it. The desktop parses.
#[allow(dead_code)]
mod script;
mod settings;
mod storage;
mod tools;
mod view;

use crate::{api::*, apps::AppId, gdi::*, notepad::dialogs::Field};
use apps::{AppTool, Outcome as AppOutcome, Step};
use serde_json::{Value, json};
use settings::{Outcome, Settings};
#[cfg(not(target_family = "wasm"))]
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::mpsc,
};
use tools::Tool;

#[derive(Clone, Default, PartialEq)]
struct Provider {
    name: String,
    url: String,
    key: String,
    model: String,
}

enum Reply {
    Models(Result<Vec<String>, String>),
    Chat(Result<Value, String>),
}

/// One request to a provider, with everything the worker needs.
enum Ask {
    Models(Provider),
    Chat(Provider, Vec<Value>, bool),
}

struct Job {
    #[cfg(not(target_family = "wasm"))]
    cancel: Arc<AtomicBool>,
    #[cfg(target_family = "wasm")]
    _fetch: Option<crate::web::Fetch>,
    rx: mpsc::Receiver<Reply>,
}
#[cfg(target_family = "wasm")]
impl Job {
    /// Dropping the fetch aborts it, as the flag does for a worker.
    fn ask(ask: Ask) -> Self {
        let (tx, rx) = mpsc::channel();
        let reply = tx.clone();
        let (started, failed): (_, fn(String) -> Reply) = match ask {
            Ask::Models(p) => (
                backend::start_models(&p, move |r| drop(tx.send(Reply::Models(r)))),
                |e| Reply::Models(Err(e)),
            ),
            Ask::Chat(p, history, tools) => (
                backend::start_chat(&p, &history, tools, move |r| drop(tx.send(Reply::Chat(r)))),
                |e| Reply::Chat(Err(e)),
            ),
        };
        let fetch = started.map_err(|e| drop(reply.send(failed(e)))).ok();
        Self { _fetch: fetch, rx }
    }
}
#[cfg(not(target_family = "wasm"))]
impl Job {
    fn ask(ask: Ask) -> Self {
        Self::start(move |flag| match ask {
            Ask::Models(p) => Reply::Models(backend::models(&p, flag)),
            Ask::Chat(p, history, tools) => Reply::Chat(backend::chat(&p, &history, tools, flag)),
        })
    }
    fn start(f: impl FnOnce(&AtomicBool) -> Reply + Send + 'static) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f(&flag));
        });
        Self { cancel, rx }
    }
}
#[cfg(not(target_family = "wasm"))]
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

#[derive(Clone, Copy)]
enum Speaker {
    Pi,
    User,
    Tool,
    Warning,
}
enum Call {
    File(Tool),
    App(AppTool),
    /// Arguments Pi has to correct. The user never sees these.
    Bad(String),
}
struct Request {
    id: String,
    call: Call,
    /// What the user is asked to allow, once the call is ready to run.
    preview: Option<String>,
}
/// An app that was just installed. Its result waits for the first paint.
struct Settling {
    id: String,
    app: AppId,
    how: String,
    since: u64,
}
/// Requests one message may cause. PI.C stops at eight. Building an app
/// takes a guide, a script or three and an install.
const FILE_ROUNDS: usize = 8;
const APP_ROUNDS: usize = 20;
/// Time a new window gets to paint before Pi hears how it went.
const SETTLE_MS: u64 = 400;

pub struct Pi {
    live: bool,
    locked: bool,
    providers: Vec<Provider>,
    active: usize,
    settings: Option<Settings>,
    job: Option<Job>,
    folder: Option<PathBuf>,
    pending: VecDeque<Request>,
    settling: Option<Settling>,
    /// Apps installed in this window, with the last fault Pi was told of.
    watched: Vec<(AppId, Option<String>)>,
    /// Faults since the last message, for the next one to carry.
    news: Vec<String>,
    guided: bool,
    /// The current reply has already had its unprompted test run.
    tested: bool,
    rounds: usize,
    allowed: usize,
    messages: Vec<Value>,
    start: usize,
    transcript: VecDeque<(Speaker, String)>,
    status: String,
    prompt: Field,
    now: u64,
    scroll: usize,
    drag: Option<i32>,
}
fn definitions() -> Value {
    let mut all = tools::definitions();
    all.as_array_mut().unwrap().extend(apps::definitions());
    all
}
impl Pi {
    pub fn new(live: bool) -> Self {
        let mut warning = None;
        let (providers, active) = if live {
            storage::load().unwrap_or_else(|e| {
                warning = Some(e);
                Default::default()
            })
        } else {
            Default::default()
        };
        let mut pi = Self {
            live,
            locked: warning.is_some(),
            providers,
            active,
            settings: None,
            job: None,
            folder: None,
            pending: VecDeque::new(),
            settling: None,
            watched: vec![],
            news: vec![],
            guided: false,
            tested: false,
            rounds: 0,
            allowed: FILE_ROUNDS,
            messages: vec![],
            start: 0,
            transcript: VecDeque::new(),
            status: "Ready".into(),
            prompt: Field::default(),
            now: 0,
            scroll: 0,
            drag: None,
        };
        pi.say(Speaker::Pi, "Hi, I'm Pi. What are we building?");
        if let Some(error) = warning {
            pi.fail(error);
        } else if pi.providers.is_empty() {
            pi.say(
                Speaker::Tool,
                "Choose Providers to add a server and pick a model.",
            );
        }
        if live && crate::platform::KEYS_LAST_ONE_SESSION {
            pi.say(
                Speaker::Tool,
                "API keys stay in memory here. Enter yours again next time.",
            );
        }
        pi
    }
    fn busy(&self) -> bool {
        self.job.is_some() || !self.pending.is_empty() || self.settling.is_some()
    }
    fn say(&mut self, who: Speaker, text: &str) {
        self.scroll = 0;
        self.transcript
            .push_back((who, text.chars().take(60000).collect()));
        while self.transcript.len() > 400
            || self.transcript.iter().map(|(_, s)| s.len()).sum::<usize>() > 256000
        {
            self.transcript.pop_front();
        }
    }
    fn transcript_text(&self) -> String {
        self.transcript
            .iter()
            .map(|(speaker, t)| {
                format!(
                    "{}: {t}",
                    match speaker {
                        Speaker::Pi => "Pi",
                        Speaker::User => "You",
                        Speaker::Tool => "Tool",
                        Speaker::Warning => "Notice",
                    }
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }
    fn reset(&mut self) {
        self.job = None;
        self.pending.clear();
        self.settling = None;
        self.news.clear();
        self.guided = false;
        self.messages.clear();
        self.transcript.clear();
        self.start = 0;
        self.status = "Ready".into();
        self.say(Speaker::Pi, "New session. What are we building?");
    }
    fn fail(&mut self, msg: String) {
        self.job = None;
        self.pending.clear();
        self.settling = None;
        if self.prompt.text().is_empty()
            && let Some(text) = self
                .messages
                .get(self.start)
                .and_then(|m| m["content"].as_str())
        {
            self.prompt.set_text(text);
        }
        self.messages.truncate(self.start);
        self.say(Speaker::Warning, &msg);
        self.status = msg;
    }
    fn send(&mut self) {
        if self.busy() {
            return;
        }
        if self.providers.is_empty() {
            self.configure();
            return;
        }
        let text = self.prompt.text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.prompt = Field::default();
        self.say(Speaker::User, &text);
        self.rounds = 0;
        self.allowed = FILE_ROUNDS;
        // PI.C CB_TRIM, retaining complete user turns including tool outputs.
        while !self.messages.is_empty() && serde_json::to_vec(&self.messages).unwrap().len() > 50000
        {
            let n = self
                .messages
                .iter()
                .enumerate()
                .skip(1)
                .find(|(_, m)| m["role"] == "user")
                .map_or(self.messages.len(), |(i, _)| i);
            self.messages.drain(..n);
            self.guided = false;
        }
        self.start = self.messages.len();
        let text = if self.news.is_empty() || self.folder.is_none() {
            text
        } else {
            format!("[{}] {text}", self.news.join(" "))
        };
        self.news.clear();
        self.messages.push(json!({"role":"user","content":text}));
        self.ask();
    }
    fn ask(&mut self) {
        self.rounds += 1;
        if self.rounds > self.allowed {
            self.fail(format!("Stopped after {} requests.", self.allowed));
            return;
        }
        let p = self.providers[self.active].clone();
        let mut history = self.messages.clone();
        let tools = self.folder.is_some();
        if tools && cfg!(feature = "apps") {
            history.insert(0, json!({"role":"system","content":guide::SYSTEM}));
        }
        self.status = "Thinking...".into();
        self.job = Some(Job::ask(Ask::Chat(p, history, tools)));
    }
    fn answer(&mut self, msg: Value) -> Result<(), String> {
        let text = msg["content"].as_str().unwrap_or_default();
        if !text.is_empty() {
            self.say(Speaker::Pi, text);
        }
        if let Some(calls) = msg["tool_calls"].as_array().filter(|v| !v.is_empty()) {
            if self.folder.is_none() || calls.len() > 8 {
                return Err("Unexpected tool request.".into());
            }
            self.tested = false;
            for call in calls {
                let f = &call["function"];
                let id = call["id"].as_str().ok_or("Missing tool ID.")?.to_owned();
                let name = f["name"].as_str().unwrap_or_default();
                let args = f["arguments"].as_str().unwrap_or_default();
                let call = match AppTool::parse(name, args) {
                    Some(Ok(t)) => Call::App(t),
                    Some(Err(e)) => Call::Bad(e),
                    None => Call::File(Tool::parse(name, args)?),
                };
                if !matches!(call, Call::File(_)) {
                    self.allowed = APP_ROUNDS;
                }
                self.pending.push_back(Request {
                    id,
                    call,
                    preview: None,
                });
            }
            self.messages.push(msg);
            self.scroll = 0;
            self.advance();
            return Ok(());
        } else {
            self.status = "Ready".into();
        }
        self.messages.push(msg);
        Ok(())
    }
    /// Work through the queue until something needs the user.
    fn advance(&mut self) {
        let root = self.folder.clone().unwrap_or_default();
        while let Some(req) = self.pending.front_mut() {
            let result = match &mut req.call {
                Call::File(tool) => {
                    req.preview = Some(tool.preview());
                    break;
                }
                Call::Bad(e) => Err(std::mem::take(e)),
                Call::App(tool) => {
                    self.guided |= tool.is_guide();
                    let step = if tool.is_run() && std::mem::replace(&mut self.tested, true) {
                        Step::Done(Err("Only one app_run per reply. Call it again.".into()))
                    } else {
                        tool.prepare(&root)
                    };
                    match step {
                        Step::Ask(preview) => {
                            req.preview = Some(preview);
                            break;
                        }
                        Step::Done(r) => r,
                    }
                }
            };
            let req = self.pending.pop_front().unwrap();
            let quiet = matches!(&req.call, Call::App(t) if t.is_guide());
            self.answer_tool(req.id, result, quiet);
        }
        if self.pending.is_empty() {
            self.ask();
        } else {
            self.status = "Waiting for permission".into();
            self.scroll = 0;
        }
    }
    fn answer_tool(&mut self, id: String, result: Result<String, String>, quiet: bool) {
        let result = result.unwrap_or_else(|e| format!("Error: {e}"));
        self.say(
            Speaker::Tool,
            if quiet {
                "Read the app guide."
            } else {
                &result
            },
        );
        self.messages
            .push(json!({"role":"tool","tool_call_id":id,"content":result}));
    }
    fn decide(&mut self, allow: bool) -> Action {
        let Some(req) = self.pending.pop_front() else {
            return Action::None;
        };
        let root = self.folder.clone().unwrap_or_default();
        let mut result = match req.call {
            _ if !allow => {
                let text = "User denied this request.";
                self.say(Speaker::Tool, text);
                self.messages
                    .push(json!({"role":"tool","tool_call_id":req.id,"content":text}));
                self.advance();
                return Action::None;
            }
            Call::File(tool) => tool.run(&root),
            Call::Bad(e) => Err(e),
            Call::App(tool) => match tool.run(&root) {
                AppOutcome::Text(r) => r,
                AppOutcome::Started(app, how) => {
                    self.status = "Starting the app".into();
                    self.watched.retain(|(a, _)| *a != app);
                    self.watched.push((app, None));
                    let open = crate::apps::status(app).windows > 0;
                    self.settling = Some(Settling {
                        id: req.id,
                        app,
                        how,
                        since: self.now,
                    });
                    return if open {
                        Action::None
                    } else {
                        Action::LaunchBeside(Kind::App(app))
                    };
                }
            },
        };
        // A model that skipped the guide gets it with its first mistake.
        if let Err(e) = &mut result
            && self.allowed == APP_ROUNDS
            && !self.guided
            && e.contains("app_write again")
        {
            self.guided = true;
            self.say(Speaker::Tool, &format!("Error: {e}"));
            let content = format!("Error: {e}\n\n{}", guide::GUIDE);
            self.messages
                .push(json!({"role":"tool","tool_call_id":req.id,"content":content}));
        } else {
            self.answer_tool(req.id, result, false);
        }
        self.advance();
        Action::None
    }
    /// Report a new app once it has painted, and notice later faults.
    fn watch(&mut self) {
        if let Some(s) = &self.settling {
            let status = crate::apps::status(s.app);
            let age = self.now.saturating_sub(s.since);
            if status.fault.is_none() && (age < SETTLE_MS || status.windows == 0 && age < 3000) {
                return;
            }
            let s = self.settling.take().unwrap();
            if let Some(w) = self.watched.iter_mut().find(|(a, _)| *a == s.app) {
                w.1 = status.fault;
            }
            self.answer_tool(s.id, Ok(apps::report(s.app, &s.how)), false);
            self.advance();
            return;
        }
        let mut stopped = vec![];
        for (app, told) in &mut self.watched {
            let fault = crate::apps::status(*app).fault;
            if fault != *told {
                if let Some(why) = &fault {
                    stopped.push((app.name(), why.clone()));
                }
                *told = fault;
            }
        }
        for (name, why) in stopped {
            self.say(
                Speaker::Warning,
                &format!("The app {name} stopped. {why}\nAsk Pi to fix it. Your next message tells Pi only which line stopped."),
            );
            self.news
                .push(format!("The app {name} stopped. {}", apps::stopped(&why)));
        }
    }
    fn poll(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        let result = job.rx.try_recv();
        if matches!(result, Err(mpsc::TryRecvError::Empty)) {
            return;
        }
        self.job = None;
        if let Some(settings) = self.settings.as_mut() {
            settings.result(match result {
                Ok(Reply::Models(r)) => r,
                _ => Err("Model lookup failed.".into()),
            });
        } else {
            let r = match result {
                Ok(Reply::Chat(r)) => r.and_then(|m| self.answer(m)),
                _ => Err("Connection interrupted.".into()),
            };
            if let Err(e) = r {
                self.fail(e);
            }
            // Quiet between tool calls, heard once Pi has finished or asks.
            if self.job.is_none() {
                crate::sound::play(crate::sound::Cue::Reply);
            }
        }
    }
    fn configure(&mut self) {
        if self.locked {
            self.say(
                Speaker::Warning,
                "Reopen Pi after restoring access to the provider settings.",
            );
            return;
        }
        self.settings = Some(Settings::new(&self.providers, self.active));
    }
    fn settings_event(&mut self, e: Event) -> Action {
        let e = match e {
            Event::Paste(t) => Event::Text(t),
            other => other,
        };
        let settings = self.settings.as_mut().unwrap();
        match settings.event(e) {
            Outcome::None => {}
            Outcome::Copy(t) => return Action::Copy(t),
            Outcome::Paste => return Action::Paste,
            Outcome::List(p) => self.job = Some(Job::ask(Ask::Models(p))),
            Outcome::Cancel => {
                self.job = None;
                self.settings = None;
            }
            Outcome::Save(list, index) => {
                if let Err(e) = list.iter().try_for_each(backend::validate).and_then(|_| {
                    if self.live {
                        storage::save(&list, index)
                    } else {
                        Ok(())
                    }
                }) {
                    settings.error(e);
                    return Action::None;
                }
                self.settings = None;
                self.job = None;
                // Never forward a previous provider's conversation to a new one.
                if self.providers.get(self.active) != list.get(index) {
                    self.reset();
                }
                self.providers = list;
                self.active = index;
            }
        }
        Action::None
    }
}

#[cfg(all(test, feature = "apps"))]
mod app_tests;
#[cfg(test)]
mod tests;
