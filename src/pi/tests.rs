use super::*;
use backend::tests::{serve, server};
use std::time::{Duration, Instant};

fn dispatch(pi: &mut Pi, e: Event) {
    pi.event(e, 600, 360);
}
fn key(k: Key) -> Event {
    Event::Key(k, Mods::default())
}
/// With apps, a system prompt comes first and there are six more tools.
const APPS: bool = cfg!(feature = "apps");

fn wait(pi: &mut Pi) {
    let start = Instant::now();
    while pi.job.is_some() {
        assert!(start.elapsed() < Duration::from_secs(6));
        std::thread::sleep(Duration::from_millis(10));
        dispatch(pi, Event::Tick(20));
    }
}

#[test]
fn configure_list_send_and_approve_a_file() {
    let (p, listener) = server();
    let root = std::env::temp_dir().join(format!(
        "pi-test-{}-{}",
        std::process::id(),
        listener.local_addr().unwrap().port()
    ));
    std::fs::create_dir(&root).unwrap();
    let file = root.join("hello.txt");
    let worker = std::thread::spawn(move || {
        let (headers, _) = serve(&listener, "200 OK", r#"{"data":[{"id":"unit/model"}]}"#);
        assert!(headers.contains("Bearer unit-test-token"));
        let call = json!({"id":"1","type":"function","function":{"name":"write","arguments":json!({"path":"hello.txt","content":"Hello, Pi!"}).to_string()}});
        let (_, body) = serve(
            &listener,
            "200 OK",
            &json!({"choices":[{"message":{"tool_calls":[call]}}]}).to_string(),
        );
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["model"], "unit/model");
        assert_eq!(
            body["messages"][usize::from(APPS)]["content"],
            "Write hello"
        );
        assert_eq!(
            body["messages"][0]["role"],
            if APPS { "system" } else { "user" }
        );
        assert_eq!(
            body["tools"].as_array().unwrap().len(),
            if APPS { 9 } else { 3 }
        );
        let (_, body) = serve(
            &listener,
            "200 OK",
            r#"{"choices":[{"message":{"content":"Saved."}}]}"#,
        );
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["messages"][2 + usize::from(APPS)]["tool_call_id"], "1");
    });
    let mut pi = Pi::new(false);
    dispatch(&mut pi, Event::Command("providers"));
    for value in [&p.name, &p.url, &p.key] {
        dispatch(&mut pi, Event::Paste(value.clone()));
        dispatch(&mut pi, key(Key::Tab));
    }
    dispatch(
        &mut pi,
        Event::Key(
            Key::Char('l'),
            Mods {
                alt: true,
                ..Default::default()
            },
        ),
    );
    wait(&mut pi);
    dispatch(&mut pi, key(Key::Enter));
    dispatch(&mut pi, key(Key::Enter));
    assert!(pi.providers.first() == Some(&p));
    pi.import("pi_workspace", &root).unwrap();
    dispatch(&mut pi, Event::Text("Write hello".into()));
    dispatch(&mut pi, key(Key::Enter));
    wait(&mut pi);
    assert_eq!(pi.pending.len(), 1);
    assert!(!file.exists());
    dispatch(
        &mut pi,
        Event::Down(540, 280, Mouse::Left, Mods::default(), 1),
    );
    assert!(!file.exists());
    dispatch(
        &mut pi,
        Event::Down(465, 310, Mouse::Left, Mods::default(), 1),
    );
    wait(&mut pi);
    worker.join().unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Hello, Pi!");
    assert!(pi.transcript_text().ends_with("Saved."));
    assert!(!pi.transcript_text().contains(&p.key));
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn stop_rolls_back_the_turn_and_ignores_late_replies() {
    let mut pi = Pi::new(false);
    pi.messages.push(json!({"role":"user","content":"draft"}));
    let (tx, rx) = mpsc::channel();
    pi.job = Some(Job::start(move |cancel| {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !cancel.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        tx.send(cancel.load(Ordering::Acquire)).unwrap();
        Reply::Chat(Ok(json!({"role":"assistant","content":"late reply"})))
    }));
    dispatch(&mut pi, key(Key::Escape));
    assert!(rx.recv_timeout(Duration::from_secs(3)).unwrap());
    dispatch(&mut pi, Event::Tick(600));
    assert!(!pi.busy());
    assert!(pi.messages.is_empty());
    assert_eq!(pi.prompt.text(), "draft");
    assert!(!pi.transcript_text().contains("late reply"));
}
