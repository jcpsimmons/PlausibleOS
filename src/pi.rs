//! Pi for PlausibleOS. PI.C's conversation, tool queue and Stop semantics
//! use a cancellable worker in place of polling PINET.DLL from the UI.
mod backend;
mod settings;
mod storage;
mod tools;
mod view;

use crate::{api::*, gdi::*, notepad::dialogs::Field};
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
struct Request {
    id: String,
    tool: Tool,
}
pub struct Pi {
    live: bool,
    locked: bool,
    providers: Vec<Provider>,
    active: usize,
    settings: Option<Settings>,
    job: Option<Job>,
    folder: Option<PathBuf>,
    pending: VecDeque<Request>,
    rounds: usize,
    messages: Vec<Value>,
    start: usize,
    transcript: VecDeque<(Speaker, String)>,
    status: String,
    prompt: Field,
    now: u64,
    scroll: usize,
    drag: Option<i32>,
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
            rounds: 0,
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
        self.job.is_some() || !self.pending.is_empty()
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
        self.messages.clear();
        self.transcript.clear();
        self.start = 0;
        self.status = "Ready".into();
        self.say(Speaker::Pi, "New session. What are we building?");
    }
    fn fail(&mut self, msg: String) {
        self.job = None;
        self.pending.clear();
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
        }
        self.start = self.messages.len();
        self.messages.push(json!({"role":"user","content":text}));
        self.ask();
    }
    fn ask(&mut self) {
        self.rounds += 1;
        if self.rounds > 8 {
            self.fail("Stopped after eight requests.".into());
            return;
        }
        let p = self.providers[self.active].clone();
        let history = self.messages.clone();
        let tools = self.folder.is_some();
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
            for call in calls {
                let f = &call["function"];
                let id = call["id"].as_str().ok_or("Missing tool ID.")?.to_owned();
                let tool = Tool::parse(
                    f["name"].as_str().unwrap_or_default(),
                    f["arguments"].as_str().unwrap_or_default(),
                )?;
                self.pending.push_back(Request { id, tool });
            }
            self.status = "Waiting for permission".into();
            self.scroll = 0;
        } else {
            self.status = "Ready".into();
        }
        self.messages.push(msg);
        Ok(())
    }
    fn decide(&mut self, allow: bool) {
        let Some(req) = self.pending.pop_front() else {
            return;
        };
        let result = if allow {
            req.tool
                .run(self.folder.as_deref().unwrap())
                .unwrap_or_else(|e| format!("Error: {e}"))
        } else {
            "User denied this request.".into()
        };
        self.say(Speaker::Tool, &result);
        self.messages
            .push(json!({"role":"tool","tool_call_id":req.id,"content":result}));
        if self.pending.is_empty() {
            self.ask();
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

#[cfg(test)]
mod tests;
