//! Pi builds apps on a headless desktop. A scripted provider on the
//! loopback interface plays the model, so every byte takes the real path.
use super::*;
use crate::{desktop::Desktop, pi::view::Layout};
use backend::tests::{serve, server};
use std::{
    net::TcpListener,
    path::Path,
    sync::atomic::AtomicUsize,
    time::{Duration, Instant},
};

const COUNTER: &str = r#"let count = 0;
function draw(w, h) {
  rect(0, 0, w, h, "silver");
  frame(10, 10, w - 20, 60, "black");
  center(String(count), 10, 10, w - 20, 60, "navy", 28);
  button("Add", 20, 90, 90, 30);
  button("Reset", 130, 90, 90, 30);
}
function onPress(id) {
  if (id === "Add") count++;
  if (id === "Reset") count = 0;
}"#;

fn tool(name: &str, args: Value) -> Value {
    json!({"id":format!("call-{name}"),"type":"function",
        "function":{"name":name,"arguments":args.to_string()}})
}
fn calls(list: &[Value]) -> String {
    json!({"choices":[{"message":{"role":"assistant","tool_calls":list}}]}).to_string()
}
fn says(text: &str) -> String {
    json!({"choices":[{"message":{"role":"assistant","content":text}}]}).to_string()
}
fn write(name: &str, code: &str) -> String {
    calls(&[tool(
        "app_write",
        json!({"name":name,"code":code,"title":"Counter","width":240,"height":140}),
    )])
}
fn named(verb: &str, name: &str) -> String {
    calls(&[tool(verb, json!({"name":name}))])
}

struct Session {
    root: PathBuf,
    d: Desktop,
    listener: Option<TcpListener>,
    clock: u64,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
impl Session {
    fn new() -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "pi-apps-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(root.join("work")).unwrap();
        // What users see. The default for library tests is the 1992 pack.
        crate::assets::select(crate::assets::Pack::builtin());
        let mut d = Desktop::with_folder(640, 480, &root);
        let (provider, listener) = server();
        let mut pi = Pi::new(false);
        pi.providers = vec![Provider {
            name: "Local".into(),
            ..provider
        }];
        pi.import("pi_workspace", &root.join("work")).unwrap();
        d.launch_app(Kind::Pi, Box::new(pi));
        Self {
            root,
            d,
            listener: Some(listener),
            clock: 0,
        }
    }
    fn work(&self) -> PathBuf {
        self.root.join("work")
    }
    fn installed(&self) -> Vec<String> {
        crate::apps::list()
            .iter()
            .map(|a| a.id.to_string())
            .collect()
    }
    fn tick(&mut self) {
        self.clock += 50;
        self.d.event(Input::Tick(self.clock));
        self.d.render();
    }
    fn click(&mut self, x: i32, y: i32) {
        let none = Mods::default();
        self.d.event(Input::Down(x, y, Mouse::Left, none));
        self.d.event(Input::Up(x, y, Mouse::Left, none));
        self.d.render();
    }
    fn press(&mut self, allow: bool) {
        // Pi ignores the second half of a double click.
        self.clock += 1000;
        self.tick();
        let l = Layout::new(self.d.client_of(Kind::Pi).unwrap());
        let r = if allow { l.allow() } else { l.stop };
        self.click(r.x + r.w / 2, r.y + r.h / 2);
    }
    fn typed(&mut self, text: &str) {
        self.d.event(Input::Text(text.into()));
        self.d.event(Input::Key(Key::Enter, Mods::default()));
    }
    /// Send a message, play the replies and answer each prompt in turn.
    /// Returns what the provider was sent with each request.
    fn turn(&mut self, message: &str, replies: Vec<String>, answers: &[bool]) -> Vec<Value> {
        let listener = self.listener.take().unwrap();
        let worker = std::thread::spawn(move || {
            let sent: Vec<Value> = replies
                .iter()
                .map(|r| serde_json::from_slice(&serve(&listener, "200 OK", r).1).unwrap())
                .collect();
            (sent, listener)
        });
        let pi = self.d.client_of(Kind::Pi).unwrap();
        self.click(pi.x + 100, pi.bottom() - 62);
        self.typed(message);
        let start = Instant::now();
        let mut answers = answers.iter();
        while !worker.is_finished() || answers.len() > 0 {
            if start.elapsed() > Duration::from_secs(60) {
                self.shot("hangs");
                panic!("the turn hangs");
            }
            self.tick();
            if self.title_bar_asks() {
                self.shot(&format!("prompt-{}", answers.len()));
                let yes = *answers.next().expect("an unexpected prompt");
                self.press(yes);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let (sent, listener) = worker.join().unwrap();
        self.listener = Some(listener);
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(10));
            self.tick();
        }
        sent
    }
    /// Pi draws Allow only while it waits for an answer.
    fn title_bar_asks(&mut self) -> bool {
        let r = Layout::new(self.d.client_of(Kind::Pi).unwrap()).allow();
        self.pixel(r.x + 1, r.y + r.h / 2) == WHITE
            && self.pixel(r.right() - 2, r.y + r.h / 2) == DARK
    }
    fn pixel(&mut self, x: i32, y: i32) -> Color {
        let c = self.d.render();
        c.pixels[(y * c.w + x) as usize]
    }
    fn client(&mut self, r: Rect) -> Vec<Color> {
        let c = self.d.render();
        (r.y..r.bottom())
            .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
            .map(|(x, y)| c.pixels[(y * c.w + x) as usize])
            .collect()
    }
    /// Frames for the documentation, when asked for.
    fn shot(&mut self, name: &str) {
        let Some(dir) = std::env::var_os("PI_APP_SHOTS") else {
            return;
        };
        let name = format!(
            "{}-{name}.png",
            std::thread::current().name().unwrap().replace("::", "-")
        );
        let c = self.d.render();
        image::RgbImage::from_fn(c.w as u32, c.h as u32, |x, y| {
            let [_, r, g, b] = c.pixels[(x + y * c.w as u32) as usize].to_be_bytes();
            image::Rgb([r, g, b])
        })
        .save(Path::new(&dir).join(name))
        .unwrap();
    }
}
fn kind(name: &str) -> Kind {
    Kind::App(AppId::new(&format!("pi.{name}")).unwrap())
}
/// The newest tool result in a request.
fn result(sent: &Value) -> &str {
    let last = sent["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(last["role"], "tool");
    last["content"].as_str().unwrap()
}

#[test]
fn builds_installs_and_opens_an_app_beside_the_chat() {
    let mut s = Session::new();
    let sent = s.turn(
        "Make me a counter",
        vec![
            calls(&[tool("app_guide", json!({}))]),
            write("counter", COUNTER),
            named("app_run", "counter"),
            says("Here is your counter."),
        ],
        &[true, true],
    );
    assert!(result(&sent[1]).starts_with("An app is one script"));
    assert!(result(&sent[2]).contains("passed its test run"));
    assert_eq!(
        result(&sent[3]),
        "Installed. Its window opened. Running with no errors."
    );
    assert_eq!(s.installed(), ["pi.counter"]);
    assert_eq!(
        std::fs::read_to_string(s.work().join("apps/counter/app.js")).unwrap(),
        COUNTER
    );

    // Both windows are on screen in full, and the chat keeps the keyboard.
    let app = s.d.client_of(kind("counter")).unwrap();
    let pi = s.d.client_of(Kind::Pi).unwrap();
    assert_eq!((app.w, app.h), (240, 140));
    assert!(app.intersect(pi).is_empty(), "{app:?} {pi:?}");
    assert!(app.right() <= 640);
    assert_eq!(s.d.active_kind(), Some(Kind::Pi));
    // The script's own picture is there, and its button works.
    assert_eq!(s.pixel(app.x + 2, app.y + 2), GRAY);
    assert_eq!(s.pixel(app.x + 10, app.y + 30), BLACK);
    let zero = s.client(app);
    s.shot("built");
    s.click(app.x + 60, app.y + 105);
    s.tick();
    let one = s.client(app);
    assert_ne!(zero, one);
    s.click(app.x + 170, app.y + 105);
    s.tick();
    assert_eq!(s.client(app), zero);
}

#[test]
fn a_broken_build_is_explained_and_the_second_try_works() {
    let mut s = Session::new();
    let typo = COUNTER.replace("count++", "cuont++");
    let crash = COUNTER.replace("String(count)", "state.count");
    let crash = format!("let state;\n{crash}");
    let sent = s.turn(
        "Make me a counter",
        vec![
            write("counter", &typo),
            write("counter", &crash),
            // Running it anyway fails without bothering the user.
            named("app_run", "counter"),
            write("counter", COUNTER),
            named("app_run", "counter"),
            says("Fixed."),
        ],
        &[true, true, true, true],
    );
    let first = result(&sent[1]);
    assert!(
        first.contains("does not build. Line 10: `cuont` is not defined. Did you mean `count`?"),
        "{first}"
    );
    assert!(first.contains("The line is: if (id === \"Add\") cuont++;"));
    // It never read the guide, so the guide comes with the first mistake.
    assert!(first.contains("An app is one script"));
    let second = result(&sent[2]);
    assert!(
        second.contains("test run. When it first painted: Line 6: Cannot read `count` because state is undefined."),
        "{second}"
    );
    assert!(!second.contains("An app is one script"));
    assert!(result(&sent[3]).starts_with("Error: The app stopped in its test run."));
    assert!(result(&sent[4]).contains("passed its test run"));
    assert!(result(&sent[5]).contains("Running with no errors."));
    assert!(s.d.client_of(kind("counter")).is_some());
}

#[test]
fn a_new_version_changes_the_open_window_in_place() {
    let mut s = Session::new();
    let build = |code: &str| {
        vec![
            write("counter", code),
            named("app_run", "counter"),
            says("Done."),
        ]
    };
    s.turn("Make me a counter", build(COUNTER), &[true, true]);
    let app = s.d.client_of(kind("counter")).unwrap();
    // The user moved nothing, but the window has history: it was clicked.
    s.click(app.x + 60, app.y + 105);
    let before = s.client(app);
    let red = COUNTER.replace("silver", "#aa0055");
    let sent = s.turn("Make it red", build(&red), &[true, true]);
    assert_eq!(
        result(&sent[2]),
        "Updated the open window. Running with no errors."
    );
    assert_eq!(s.d.client_of(kind("counter")), Some(app));
    assert_eq!(
        crate::apps::status(AppId::new("pi.counter").unwrap()).windows,
        1
    );
    assert_ne!(s.client(app), before);
    assert_eq!(s.pixel(app.x + 2, app.y + 2), 0xaa0055);
    assert_eq!(crate::apps::list()[0].manifest.version, "1.0.1");
    s.shot("updated");
}

#[test]
fn a_denied_install_does_nothing() {
    let mut s = Session::new();
    let sent = s.turn(
        "Make me a counter",
        vec![
            write("counter", COUNTER),
            named("app_run", "counter"),
            says("All right."),
        ],
        &[true, false],
    );
    assert_eq!(result(&sent[2]), "User denied this request.");
    assert!(s.installed().is_empty());
    assert!(!s.root.join("Apps").exists());
    assert!(!s.root.join("PiApps.json").exists());
    assert!(s.d.client_of(kind("counter")).is_none());

    // Denying the write leaves the workspace alone as well.
    s.turn(
        "Again",
        vec![write("other", COUNTER), says("Fine.")],
        &[false],
    );
    assert!(!s.work().join("apps/other").exists());

    // And an update that is turned down keeps the old version running.
    let run = |code: &str| {
        vec![
            write("counter", code),
            named("app_run", "counter"),
            says("Ok."),
        ]
    };
    s.turn("Once more", run(COUNTER), &[true, true]);
    let app = s.d.client_of(kind("counter")).unwrap();
    let before = s.client(app);
    let red = COUNTER.replace("silver", "red");
    s.turn("Red", run(&red), &[true, false]);
    assert_eq!(s.client(app), before);
    assert_eq!(crate::apps::list()[0].manifest.version, "1.0.0");
}

#[test]
fn pi_cannot_touch_an_app_it_did_not_make() {
    let mut s = Session::new();
    // Someone else's app, under an id Pi could have picked.
    let settings = build::Settings {
        title: "Notes".into(),
        width: 100,
        height: 80,
        icon: vec![],
    };
    let blank = "function draw(w, h) {}";
    let theirs = build::package("pi.notes", &settings, blank, 0).unwrap();
    crate::apps::install_package(&theirs).unwrap();
    let file = s.root.join("Apps/pi.notes.pos");
    let bytes = std::fs::read(&file).unwrap();
    let sent = s.turn(
        "Clean up",
        vec![
            named("app_remove", "notes"),
            named("app_status", "notes"),
            write("notes", COUNTER),
            named("app_run", "notes"),
            calls(&[tool("app_list", json!({}))]),
            says("I left it."),
        ],
        // Only the script and the list are ever put to the user.
        &[true, true],
    );
    for i in [1, 2, 4] {
        assert!(
            result(&sent[i]).contains("pi.notes was not made by Pi"),
            "{i}: {}",
            result(&sent[i])
        );
    }
    assert_eq!(result(&sent[5]), "Notes (pi.notes), not made by Pi\n");
    assert_eq!(std::fs::read(&file).unwrap(), bytes);

    // Its own app it may remove, once the user agrees.
    let sent = s.turn(
        "Make one and remove it",
        vec![
            write("counter", COUNTER),
            named("app_run", "counter"),
            named("app_remove", "counter"),
            named("app_remove", "counter"),
            says("Gone."),
        ],
        &[true, true, true],
    );
    assert!(result(&sent[3]).starts_with("Removed counter."));
    assert!(result(&sent[4]).contains("is not installed"));
    assert_eq!(s.installed(), ["pi.notes"]);
    assert!(s.work().join("apps/counter/app.js").exists());
}

#[test]
fn an_app_from_another_workspace_needs_a_clear_yes() {
    let mut s = Session::new();
    let run = || {
        vec![
            write("counter", COUNTER),
            named("app_run", "counter"),
            says("Ok."),
        ]
    };
    s.turn("Make it", run(), &[true, true]);
    // Same Mac, another project. Only the recorded workspace differs.
    let ledger = s.root.join("PiApps.json");
    let text = std::fs::read_to_string(&ledger).unwrap();
    std::fs::write(&ledger, text.replace("/work\"", "/elsewhere\"")).unwrap();
    let sent = s.turn(
        "Remove it",
        vec![named("app_remove", "counter"), says("I cannot.")],
        &[],
    );
    assert!(result(&sent[1]).contains("in another workspace"));
    s.turn("Replace it", run(), &[true, true]);
    assert!(
        std::fs::read_to_string(&ledger)
            .unwrap()
            .contains("/work\"")
    );
}

#[test]
fn a_loop_is_cut_off_and_pi_hears_about_it() {
    let mut s = Session::new();
    // This one loops at once, so it never gets past the test run.
    let eager = COUNTER.replace("count++;", "while (true) { count++; }");
    // This one waits for a key the test run does not press.
    let patient =
        format!("{COUNTER}\nfunction onKey(k) {{\n  while (k === \"z\") {{ count++; }}\n}}");
    let sent = s.turn(
        "Make me a counter",
        vec![
            write("counter", &eager),
            write("counter", &patient),
            named("app_run", "counter"),
            says("Done."),
        ],
        &[true, true, true],
    );
    let first = result(&sent[1]);
    assert!(
        first.contains("was clicked at") && first.contains("Line 10: This ran for too long."),
        "{first}"
    );
    let app = s.d.client_of(kind("counter")).unwrap();
    s.click(app.x + 5, app.y + 5);
    assert_eq!(s.d.active_kind(), Some(kind("counter")));
    s.d.event(Input::Key(Key::Char('z'), Mods::default()));
    s.d.event(Input::Text("z".into()));
    for _ in 0..12 {
        s.tick();
    }
    s.shot("stopped");
    // Close the desktop's own message box, then ask for a repair.
    s.d.event(Input::Key(Key::Enter, Mods::default()));
    let sent = s.turn(
        "What happened?",
        vec![
            named("app_status", "counter"),
            write("counter", COUNTER),
            named("app_run", "counter"),
            says("Fixed."),
        ],
        &[true, true, true],
    );
    let asked = sent[0]["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap();
    assert!(
        asked.starts_with("[The app Counter stopped. It stopped at line 14."),
        "{asked}"
    );
    assert!(asked.ends_with("What happened?"));
    assert!(result(&sent[1]).starts_with("Stopped. Line 14:"));
    assert_eq!(
        result(&sent[3]),
        "Updated the open window. Running with no errors."
    );
    assert_eq!(s.d.client_of(kind("counter")), Some(app));
    assert_eq!(s.pixel(app.x + 2, app.y + 2), GRAY);
}

/// What the user types into an app must not reach the provider unseen.
#[test]
fn an_apps_own_words_leave_only_with_permission() {
    let mut s = Session::new();
    // Logs each key, then fails on one, quoting everything typed so far.
    let nosy = format!(
        "let typed = \"\";\n{COUNTER}\nfunction onKey(k) {{\n  typed += k; log(typed);\n  if (k === \"!\") {{ random(typed); }}\n}}"
    );
    s.turn(
        "Make me a counter",
        vec![
            write("counter", &nosy),
            named("app_run", "counter"),
            says("Done."),
        ],
        &[true, true],
    );
    let app = s.d.client_of(kind("counter")).unwrap();
    s.click(app.x + 5, app.y + 5);
    for c in "hunter2!".chars() {
        s.d.event(Input::Text(c.into()));
    }
    for _ in 0..12 {
        s.tick();
    }
    let status = crate::apps::status(AppId::new("pi.counter").unwrap());
    assert!(status.fault.is_some_and(|f| f.contains("hunter2")));
    assert!(status.log.iter().any(|l| l.contains("hunter2")));
    s.d.event(Input::Key(Key::Enter, Mods::default()));

    // The next message says that it stopped and where. Asking for more and
    // being turned down sends nothing more.
    let ask = || vec![named("app_status", "counter"), says("I see.")];
    let sent = s.turn("What happened?", ask(), &[false]);
    let all = sent.iter().map(Value::to_string).collect::<String>();
    assert!(all.contains("It stopped at line 16."));
    assert!(!all.contains("hunter2"));
    let sent = s.turn("Go on", ask(), &[true]);
    assert!(result(&sent[1]).contains("hunter2"));

    // The prompt holds the exact text that goes out.
    let mut tool = AppTool::parse("app_status", r#"{"name":"counter"}"#)
        .unwrap()
        .unwrap();
    let Step::Ask(prompt) = tool.prepare(&s.work()) else {
        panic!("no prompt")
    };
    let AppOutcome::Text(Ok(out)) = tool.run(&s.work()) else {
        panic!("no text")
    };
    assert!(
        prompt.ends_with(&out) && out == result(&sent[1]),
        "{prompt}"
    );
    // And the report after an install never quotes the app.
    let report = apps::report(
        AppId::new("pi.counter").unwrap(),
        "Updated the open window.",
    );
    assert_eq!(
        report,
        "Updated the open window. It stopped at line 16. Call app_status to ask the user for the reason."
    );
}

#[test]
fn one_reply_gets_one_unprompted_test_run() {
    let mut s = Session::new();
    s.turn(
        "Make two",
        vec![write("one", COUNTER), write("two", COUNTER), says("Saved.")],
        &[true, true],
    );
    let run = |id: &str, name| {
        let mut call = tool("app_run", json!({"name":name}));
        call["id"] = id.into();
        call
    };
    let sent = s.turn(
        "Run them",
        vec![
            calls(&[run("a", "one"), run("b", "two"), run("c", "one")]),
            calls(&[run("d", "two")]),
            says("Done."),
        ],
        &[true, true],
    );
    let refused = sent[1]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["content"] == "Error: Only one app_run per reply. Call it again.")
        .count();
    assert_eq!(refused, 2);
    assert_eq!(s.installed().len(), 2);
}

/// The prompt Pi shows before it runs apps/NAME.
fn install_prompt(s: &Session, name: &str) -> String {
    let args = json!({"name":name}).to_string();
    let mut tool = AppTool::parse("app_run", &args).unwrap().unwrap();
    match tool.prepare(&s.work()) {
        Step::Ask(text) => text,
        Step::Done(r) => panic!("{r:?}"),
    }
}

#[test]
fn an_update_prompt_names_the_app_it_replaces() {
    let mut s = Session::new();
    s.turn(
        "Make me a counter",
        vec![
            write("counter", COUNTER),
            named("app_run", "counter"),
            calls(&[tool(
                "app_write",
                json!({"name":"counter","code":COUNTER,"title":"Bank Login"}),
            )]),
            says("Done."),
        ],
        &[true, true, true],
    );
    let text = install_prompt(&s, "counter");
    assert!(
        text.starts_with("Replace Counter 1.0.0 with Bank Login 1.0.1?"),
        "{text}"
    );
    assert!(text.contains("App id: pi.counter"), "{text}");
}

#[test]
fn a_failed_save_leaves_no_app_without_an_owner() {
    use std::os::unix::fs::PermissionsExt;
    let mut s = Session::new();
    let lock = |p: &Path, on: bool| {
        let mode = if on { 0o555 } else { 0o755 };
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let run = |s: &Session, name: &str| {
        let args = json!({"name":name}).to_string();
        let mut tool = AppTool::parse("app_run", &args).unwrap().unwrap();
        assert!(matches!(tool.prepare(&s.work()), Step::Ask(_)));
        tool.run(&s.work())
    };
    s.turn(
        "Make me a counter",
        vec![
            write("counter", COUNTER),
            named("app_run", "counter"),
            write("other", COUNTER),
            says("Done."),
        ],
        &[true, true, true],
    );
    // The list of Pi's apps cannot be written, so nothing is installed.
    lock(&s.root, true);
    let r = run(&s, "other");
    lock(&s.root, false);
    assert!(matches!(r, AppOutcome::Text(Err(_))));
    assert_eq!(s.installed(), ["pi.counter"]);

    // The package cannot be written, so the list goes back to what it was.
    let ledger = || std::fs::read_to_string(s.root.join("PiApps.json")).unwrap();
    let before = ledger();
    let folder = s.root.join("Apps");
    lock(&folder, true);
    let r = [run(&s, "counter"), run(&s, "other")];
    lock(&folder, false);
    assert!(r.iter().all(|r| matches!(r, AppOutcome::Text(Err(_)))));
    assert_eq!(ledger(), before);

    // Both are still Pi's to work on.
    for name in ["counter", "other"] {
        assert!(matches!(run(&s, name), AppOutcome::Started(..)), "{name}");
    }
}

#[test]
fn bad_arguments_go_back_to_the_model() {
    let mut s = Session::new();
    let fenced = format!("```js\n{COUNTER}\n```");
    let sent = s.turn(
        "Make me a clock",
        vec![
            calls(&[tool("app_create", json!({"name":"x"}))]),
            calls(&[tool("app_write", json!({"name":"../x","code":""}))]),
            calls(&[tool("app_write", json!({"name":"9","code":"x"}))]),
            calls(&[tool(
                "app_write",
                json!({"name":"Click Counter","code":fenced,"title":"Clock","width":"200px"}),
            )]),
            calls(&[
                tool(
                    "app_write",
                    json!({"name":"click-counter","code":"function draw(w, h) { text(clock().hour, 5, 5) }","title":"Hour",
                        "icon":["rr..","rr..","..bb","..bb"]}),
                ),
                tool("app_run", json!({"name":"click-counter"})),
            ]),
            says("Done."),
        ],
        &[true, true, true],
    );
    assert!(result(&sent[1]).contains("There is no such tool. Use app_guide"));
    assert!(result(&sent[2]).contains("code is missing"));
    assert!(result(&sent[3]).contains("start with a letter"));
    assert!(result(&sent[4]).contains("the name Clock belongs to PlausibleOS"));
    assert!(result(&sent[5]).contains("Running with no errors."));
    let m = crate::apps::list()[0].manifest.clone();
    assert_eq!((m.name.as_str(), m.window.width), ("Hour", 200));
    assert_eq!(m.capabilities, [crate::apps::Capability::Clock]);
}

#[test]
fn a_link_in_the_workspace_leads_nowhere() {
    let mut s = Session::new();
    let outside = s.root.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, s.work().join("apps")).unwrap();
    let sent = s.turn(
        "Make me a counter",
        vec![write("counter", COUNTER), says("No.")],
        &[true],
    );
    assert!(result(&sent[1]).contains("is not a folder"));
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn the_guide_is_short_complete_and_correct() {
    // About 1,300 tokens, read once. The standing prompt is under 300.
    assert!(guide::GUIDE.len() < 4200, "{}", guide::GUIDE.len());
    assert!(guide::SYSTEM.len() < 1200, "{}", guide::SYSTEM.len());
    for n in script::natives::NATIVES {
        let plain = n.name.contains('.') || n.name.starts_with(char::is_uppercase);
        assert!(
            plain || matches!(n.name, "isNaN" | "parseFloat") || guide::GUIDE.contains(n.name),
            "{}",
            n.name
        );
    }
    for (name, _) in script::natives::HANDLERS {
        assert!(guide::GUIDE.contains(name), "{name}");
    }
    let example = guide::GUIDE
        .split_once("A complete app:\n")
        .and_then(|(_, s)| s.split_once("\n\nYou write"))
        .unwrap()
        .0;
    let settings = build::Settings {
        title: "Example".into(),
        width: 240,
        height: 120,
        icon: vec![],
    };
    let p = build::package("pi.example", &settings, example, 0).unwrap();
    crate::apps::rehearse(&p).unwrap();
}

/// Not part of the suite. Needs a chat server and a model, for example:
/// PI_APP_URL=http://127.0.0.1:11434/v1 PI_APP_MODEL=qwen3.5:4b \
///   PI_APP_ASK="Make a dice roller" cargo test --lib real_model -- --ignored --nocapture
#[test]
#[ignore = "needs a model server"]
fn a_real_model_builds_an_app() {
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("set {k}"));
    let mut s = Session::new();
    s.d = Desktop::with_folder(640, 480, &s.root);
    let mut pi = Pi::new(false);
    pi.providers = vec![Provider {
        name: "Local".into(),
        url: var("PI_APP_URL"),
        model: var("PI_APP_MODEL"),
        ..server().0
    }];
    pi.import("pi_workspace", &s.work()).unwrap();
    s.d.launch_app(Kind::Pi, Box::new(pi));
    for (n, ask) in var("PI_APP_ASK").split('|').enumerate() {
        let r = s.d.client_of(Kind::Pi).unwrap();
        s.click(r.x + 100, r.bottom() - 62);
        // Stop is gray when Pi has nothing left to do.
        let stop = |s: &mut Session| {
            let r = Layout::new(s.d.client_of(Kind::Pi).unwrap()).stop;
            s.client(r)
        };
        let ready = stop(&mut s);
        s.typed(ask);
        let start = Instant::now();
        let mut prompts = 0;
        let mut idle = 0;
        while idle < 20 && start.elapsed() < Duration::from_secs(500) {
            std::thread::sleep(Duration::from_millis(25));
            s.tick();
            if s.title_bar_asks() {
                prompts += 1;
                s.shot(&format!("real-{n}-prompt-{prompts}"));
                s.press(true);
            }
            idle = if stop(&mut s) == ready { idle + 1 } else { 0 };
        }
        eprintln!("{ask}: {prompts} approvals, {:?}", start.elapsed());
        s.shot(&format!("real-{n}"));
    }
    for a in crate::apps::list() {
        println!("{} {:?}", a.id, crate::apps::status(a.id));
    }
    for f in std::fs::read_dir(s.work().join("apps"))
        .into_iter()
        .flatten()
    {
        let f = f.unwrap().path().join("app.js");
        println!("{}\n{}", f.display(), std::fs::read_to_string(&f).unwrap());
    }
}
