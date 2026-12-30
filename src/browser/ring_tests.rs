//! Webring, Hotlist, form and picture tests. Everything here runs offline or
//! against a server on this machine.
use super::{ring::Step, *};
use std::io::{BufRead, BufReader, Write};

const W: i32 = 632;
const H: i32 = 434;

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}
fn click(b: &mut Browser, x: i32, y: i32) -> Action {
    let a = b.event(Event::Down(x, y, Mouse::Left, Mods::default(), 1), W, H);
    b.event(Event::Up(x, y, Mouse::Left, Mods::default()), W, H);
    a
}
/// Scroll until a link accepted by `want` is on screen, then click it.
fn click_link(b: &mut Browser, want: impl Fn(&Url) -> bool) -> Action {
    b.bar(W, H);
    let target = b.layout.borrow().1.height;
    for top in (0..target).step_by(200) {
        b.scroll = top as usize;
        let bar = b.bar(W, H);
        let found = (42..H - 30)
            .flat_map(|y| (2..W - 20).step_by(3).map(move |x| (x, y)))
            .find(|&(x, y)| b.link(x, y, bar).is_some_and(|u| want(&u)));
        if let Some((x, y)) = found {
            return click(b, x, y);
        }
    }
    panic!("link not found on {}", b.url());
}
fn loaded(at: &str, html: &str) -> Result<Box<Loaded>, String> {
    Ok(Box::new(Loaded {
        url: url(at),
        html: html.into(),
        document: parse::document(html, None),
        public: true,
    }))
}
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("plausible-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn documented_tag_table_matches_the_parser() {
    let doc = include_str!("../../docs/WEBRING.md");
    assert!(
        doc.contains(&ring::tag_table()),
        "paste the output of: cargo run --locked --example webring -- tags"
    );
}

#[test]
fn every_bundled_page_and_the_ring_page_parse() {
    let pages = [
        "INDEX.HTM",
        "BASED.HTM",
        "GITHUB.HTM",
        "HOME.HTM",
        "LINKEDIN.HTM",
        "MESHMOG.HTM",
        "NEWS.HTM",
        "PANEMOG.HTM",
        "PATREON.HTM",
        "PDL.HTM",
        "RING.HTM",
        "SHOWREEL.HTM",
        "SKRRT.HTM",
        "X.HTM",
        "YT.HTM",
    ];
    let count = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/browser"))
        .unwrap()
        .filter(|f| {
            let name = f.as_ref().unwrap().file_name();
            name.to_string_lossy().ends_with(".HTM")
        })
        .count();
    assert_eq!(count, pages.len(), "list every bundled page here");
    for name in pages {
        let at = home().join(name).unwrap();
        let html = assets::local(&at).unwrap_or_else(|| panic!("{name} is not bundled"));
        for width in [450, 614] {
            let page = Page::parse(&at, html, width);
            assert!(!page.title.is_empty() && !page.is_blank(), "{name}");
            assert!(!page.truncated && page.height > 80, "{name}");
        }
    }
}

#[test]
fn committed_ring_page_matches_the_registry() {
    let sites = ring::bundled();
    let committed = assets::local(&url(ring::DIRECTORY)).unwrap();
    assert_eq!(
        committed,
        ring::render(&sites),
        "run: cargo run --locked --example webring -- generate"
    );
    let read = ring::members(&parse::document(committed, None).html);
    let pairs = |s: &[ring::Site]| {
        s.iter()
            .map(|s| (s.id.clone(), s.title.clone(), s.url.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(pairs(&read), pairs(&sites));
}

#[test]
fn every_listed_site_passes_the_ring_rules_offline() {
    let picture = |u: &Url| ring::saved_picture(u).map(<[u8]>::to_vec);
    for site in ring::bundled() {
        let at = url(&site.url);
        let html = ring::saved_page(&at).expect("saved copy");
        let report = ring::validate(&at, html, &picture);
        assert!(report.passed(), "{}: {:?}", site.id, report.errors);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        if let Some(button) = &site.button {
            ring::check_button(&picture(&at.join(button).unwrap()).unwrap()).unwrap();
        }
    }
    let directory = url(ring::DIRECTORY);
    let html = assets::local(&directory).unwrap();
    assert!(ring::validate(&directory, html, &picture).passed());
}

#[test]
fn validator_accepts_the_good_fixture_and_names_each_fault() {
    let at = url("https://example.org/");
    let button = assets::picture_bytes(&home().join("JANUSNOW.GIF").unwrap()).unwrap();
    let picture = |u: &Url| u.path().ends_with("button.gif").then(|| button.to_vec());
    let check = |html: &str| ring::validate(&at, html, &picture);
    let good = check(include_str!("../../webring/fixtures/good.htm"));
    assert!(good.passed() && good.warnings.is_empty(), "{good:?}");

    let has = |r: &ring::Report, text: &str| r.errors.iter().any(|e| e.contains(text));
    let script = check(include_str!("../../webring/fixtures/needs-script.htm"));
    for text in ["<script>", "<iframe>", "onload", "javascript:"] {
        assert!(has(&script, text), "{text}: {:?}", script.errors);
    }
    let bare = check(include_str!("../../webring/fixtures/bare.htm"));
    for text in ["<title>", "alt text", "method=get", "ring directory"] {
        assert!(has(&bare, text), "{text}: {:?}", bare.errors);
    }
    assert!(bare.warnings.iter().any(|w| w.contains("<marquee>")));

    let big = format!("{}{}", "x".repeat(ring::HTML_LIMIT), "y");
    assert!(has(&check(&big), "limit"));
    let deep = format!("<title>t</title>{}deep", "<div>".repeat(80));
    assert!(has(&check(&deep), "cuts it off"));
    let fat = |_: &Url| Some(vec![0; ring::IMAGE_LIMIT + 1]);
    let page = include_str!("../../webring/fixtures/good.htm");
    assert!(has(&ring::validate(&at, page, &fat), "Picture over"));
    let junk = |_: &Url| Some(b"not a picture".to_vec());
    assert!(has(&ring::validate(&at, page, &junk), "Not a readable"));
    assert!(ring::check_button(button).is_ok());
    let small = assets::picture_bytes(&home().join("I_X.GIF").unwrap()).unwrap();
    assert!(ring::check_button(small).is_err());
}

#[test]
fn registry_rejects_bad_entries() {
    let entry = |id: &str, link: &str| {
        format!(r#"{{"id":"{id}","title":"T","url":"{link}","owner":"O","description":"D"}}"#)
    };
    let list = |entries: &[String]| format!("[{}]", entries.join(","));
    let ok = entry("a", "https://a.example/");
    assert!(ring::parse_registry(&list(std::slice::from_ref(&ok))).is_ok());
    for bad in [
        vec![],
        vec![entry("A b", "https://a.example/")],
        vec![entry("a", "http://a.example/")],
        vec![entry("a", "https://a.example/?x=1")],
        vec![entry("a", "https://user@a.example/")],
        vec![ok.clone(), entry("a", "https://b.example/")],
        vec![ok.clone(), entry("b", "https://a.example/")],
    ] {
        assert!(ring::parse_registry(&list(&bad)).is_err(), "{bad:?}");
    }
    assert!(ring::parse_registry(&list(&[ok.replace("\"T\"", "\"\"")])).is_err());
}

#[test]
fn ring_order_wraps_and_random_always_moves() {
    let sites = ring::bundled();
    let at = |i: usize| url(&sites[i].url);
    let last = sites.len() - 1;
    let step = |from: &Url, s, seed| ring::step(&sites, from, None, s, seed).unwrap();
    assert_eq!(step(&home(), Step::Next, 0), at(1), "/ is the card");
    assert_eq!(step(&at(0), Step::Previous, 0), at(last));
    assert_eq!(step(&at(last), Step::Next, 0), at(0));
    let outside = url("https://example.org/");
    assert_eq!(step(&outside, Step::Next, 0), at(0));
    assert_eq!(step(&outside, Step::Previous, 0), at(last));
    for seed in 0..40 {
        assert_ne!(step(&at(2), Step::Random, seed), at(2));
    }
    let named = ring::step(&sites, &outside, Some("home"), Step::Next, 0).unwrap();
    assert_eq!(named, at(2));
}

#[test]
fn ring_menu_and_page_links_walk_the_ring_with_history() {
    let mut b = Browser::new(false);
    let sites = ring::bundled();
    b.command("ring");
    assert_eq!(b.url().as_str(), ring::DIRECTORY);
    b.bar(W, H);
    assert_eq!(b.title(), "Janus Navigator - PlausibleOS webring");
    b.command("ring_next");
    assert_eq!(b.url().as_str(), sites[0].url);
    b.command("ring_next");
    assert_eq!(b.url().as_str(), sites[1].url);
    b.command("ring_prev");
    assert_eq!(b.url().as_str(), sites[0].url);
    b.command("ring_random");
    assert_ne!(b.url().as_str(), sites[0].url);
    b.command("back");
    assert_eq!(b.url().as_str(), sites[0].url);
    b.command("back");
    assert_eq!(b.url().as_str(), sites[1].url);
    b.command("forward");
    assert_eq!(b.url().as_str(), sites[0].url);
    // A page's own "next" link lands on the neighbour, not on a query URL.
    b.command("ring");
    click_link(&mut b, |u| u.as_str() == sites[0].url);
    assert_eq!(b.url().as_str(), sites[0].url);
    click_link(&mut b, |u| u.query() == Some("go=next&from=card"));
    assert_eq!(b.url().as_str(), sites[1].url);
    click_link(&mut b, |u| u.query() == Some("go=prev&from=home"));
    assert_eq!(b.url().as_str(), sites[0].url);
    assert!(b.history.iter().all(|u| u.query().is_none()));
}

#[test]
fn links_stay_in_navigator_for_the_ring_and_other_sites() {
    let mut b = Browser::new(false);
    // The card still hands a modern site to the Mac browser.
    let modern = url("https://drjoshcsimmons.com/");
    assert!(matches!(b.follow(modern), Action::Browse(_)));
    assert_eq!(b.url(), &home());
    // A member on another host opens here.
    b.ring[1].url = "https://member.example/".into();
    assert!(matches!(
        b.follow(url("https://member.example/")),
        Action::None
    ));
    assert_eq!(b.url().host_str(), Some("member.example"));
    // And pages out there can link onward to each other.
    assert!(matches!(
        b.follow(url("https://friend.example/a.htm")),
        Action::None
    ));
    assert_eq!(b.url().host_str(), Some("friend.example"));
    // A page led there, so it must resolve to a public host. Typing it lifts that.
    assert!(b.from_public.contains(b.url()));
    let friend = b.url().clone();
    b.go(friend.as_str());
    assert!(!b.from_public.contains(&friend));
    assert!(matches!(
        b.follow(url("http://plain.example/")),
        Action::Browse(_)
    ));
    for local in [
        "http://localhost:8094/sign?a=1",
        "http://127.0.0.1/",
        "https://192.168.1.1/",
        "https://[fd00::1]/",
        "https://printer.local/",
    ] {
        b.hover = local.into();
        b.follow(url(local));
        assert_eq!(b.url().host_str(), Some("friend.example"));
        assert!(b.status.contains("your network") && b.hover.is_empty());
    }
    b.command("back");
    assert_eq!(b.url().host_str(), Some("member.example"));
}

#[test]
fn hotlist_is_saved_listed_and_removable_only_from_its_page() {
    let dir = scratch("hotlist");
    let profile = dir.join("PROGMAN.INI");
    let mut b = Browser::with_settings(false, &profile);
    b.bar(W, H);
    b.command("hot_add");
    assert_eq!(b.status, "Added to the Hotlist.");
    b.command("hot_add");
    assert_eq!(b.status, "Already on the Hotlist.");
    b.command("ring");
    b.bar(W, H);
    b.command("hot_add");
    let saved = std::fs::read_to_string(dir.join("HOTLIST.TXT")).unwrap();
    assert_eq!(
        saved,
        "https://win.pdl.wtf/\tDr. Josh C. Simmons\nhttps://win.pdl.wtf/RING.HTM\tPlausibleOS webring\n"
    );
    drop(b);

    let mut b = Browser::with_settings(false, &profile);
    b.command("hot_show");
    assert_eq!(b.url().as_str(), hotlist::PAGE);
    click_link(&mut b, |u| u.as_str() == ring::DIRECTORY);
    assert_eq!(b.url().as_str(), ring::DIRECTORY);
    // Another page cannot delete an entry by linking to the remove address.
    b.follow(url("https://win.pdl.wtf/HOTLIST.HTM?remove=0"));
    assert_eq!(b.hotlist.entries.len(), 2);
    b.command("hot_show");
    click_link(&mut b, |u| u.query() == Some("remove=0"));
    assert_eq!(b.hotlist.entries.len(), 1);
    let saved = std::fs::read_to_string(dir.join("HOTLIST.TXT")).unwrap();
    assert!(saved.starts_with(ring::DIRECTORY) && saved.lines().count() == 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_downloaded_ring_list_is_used_and_kept() {
    let dir = scratch("ring-cache");
    let profile = dir.join("PROGMAN.INI");
    let mut sites = ring::bundled();
    sites.truncate(2);
    sites[1].url = "https://member.example/".into();
    let html = ring::render(&sites);
    let mut b = Browser::with_settings(false, &profile);
    b.command("ring");
    b.arrived(loaded(ring::DIRECTORY, &html));
    b.command("ring_prev");
    assert_eq!(b.url().as_str(), "https://member.example/");
    // Only the real directory address can replace the list.
    let all = ring::render(&ring::bundled());
    b.arrived(loaded("https://member.example/", &all));
    assert_eq!(b.ring.len(), 2);
    // A 404 page or an empty list changes nothing.
    let empty = "<title>Not found</title>";
    b.refresh_ring(empty, &parse::document(empty, None));
    assert_eq!(b.ring.len(), 2);
    let again = Browser::with_settings(false, &profile);
    assert_eq!(again.ring.len(), 2);
    assert_eq!(again.ring_html.as_deref(), Some(html.as_str()));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn preformatted_text_keeps_lines_and_forms_encode_what_was_typed() {
    let at = url("https://example.org/dir/page.htm");
    let flat = Page::parse(&at, "<title>t</title><p>one\ntwo\nthree", 600);
    let pre = Page::parse(&at, "<title>t</title><pre>one\ntwo\n\nthree</pre>", 600);
    assert!(pre.height >= flat.height + 3 * Font::Fixed.height() - 8);

    let form = "<form action=sign><input name=name><input type=hidden name=k value=v>\
                <textarea name=m>hi</textarea><input type=submit name=go value=Sign>\
                <input type=submit name=other value=No></form>";
    let page = Page::parse(&at, form, 600);
    let mut values: Vec<Field> = page.inputs.iter().map(|_| Field::default()).collect();
    values[0].set_text("A & B");
    values[2].set_text("<x> é");
    assert_eq!(
        page.submission(3, &values).unwrap().as_str(),
        "https://example.org/dir/sign?name=A+%26+B&k=v&m=%3Cx%3E+%C3%A9&go=Sign"
    );
    let post = Page::parse(&at, "<form method=post><input name=a></form>", 600);
    assert!(post.inputs.is_empty());
}

/// Wait for the page and its pictures from a server on this machine.
fn settle(b: &mut Browser) {
    for now in 0..600 {
        b.event(Event::Tick(now), W, H);
        if b.job.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("still loading {}", b.url());
}
fn online() -> Browser {
    let mut b = Browser::new(false);
    b.live = true;
    b
}

#[test]
fn downloaded_pages_show_their_pictures() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = url(&format!("http://{}/", listener.local_addr().unwrap()));
    let gif = assets::picture_bytes(&home().join("JANUSNOW.GIF").unwrap()).unwrap();
    let server = std::thread::spawn(move || {
        let html =
            b"<title>Pictures</title><img src=b.gif alt=button><img src=missing.gif alt=gone>";
        for (kind, status, body) in [
            ("text/html", "200 OK", &html[..]),
            ("image/gif", "200 OK", gif),
            ("text/plain", "404 Not Found", b"no".as_slice()),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            while line != "\r\n" {
                line.clear();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            }
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(body).unwrap();
        }
    });
    let mut b = online();
    b.go(base.as_str());
    settle(&mut b);
    server.join().unwrap();
    assert_eq!(b.status, "Done");
    let picture = &b.images[base.join("b.gif").unwrap().as_str()];
    assert_eq!((picture.w, picture.h), (88, 31));
    assert_eq!(b.images.len(), 1);
}

#[test]
fn signing_the_guestbook_from_navigator() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = url(&format!("http://{}/", listener.local_addr().unwrap()));
    let book = guestbook::Book::new(guestbook::Config::default()).unwrap();
    std::thread::spawn(move || guestbook::serve(listener, book));
    let mut b = online();
    b.go(base.as_str());
    settle(&mut b);
    let bar = b.bar(W, H);
    assert!(b.layout.borrow().1.title == "Guestbook");
    b.event(Event::Tick(0), W, H);
    let (x, y) = (42..H - 30)
        .flat_map(|y| (2..W - 20).step_by(3).map(move |x| (x, y)))
        .find(|&(x, y)| b.control(x, y, bar).is_some())
        .expect("name box");
    click(&mut b, x, y);
    assert_eq!(b.input, Some(0));
    assert_eq!(b.cursor(x, y), Cursor::Text);
    b.event(Event::Text("Ada".into()), W, H);
    b.event(Event::Key(Key::Tab, Mods::default()), W, H);
    b.event(Event::Text("<script>hi</script>".into()), W, H);
    // Backspace edits the box and does not go back a page.
    b.event(Event::Key(Key::Backspace, Mods::default()), W, H);
    b.event(Event::Text(">".into()), W, H);
    // Ctrl+L moves typing to the address bar, then a click moves it back.
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    b.event(Event::Key(Key::Char('l'), ctrl), W, H);
    assert!(b.focused && b.input.is_none());
    let (x, y) = (y + 30..H - 30)
        .flat_map(|y| (2..W - 20).step_by(3).map(move |x| (x, y)))
        .find(|&(x, y)| b.control(x, y, bar).is_some_and(|c| c.0 == 1))
        .expect("message box");
    click(&mut b, x, y);
    b.event(Event::Key(Key::End, Mods::default()), W, H);
    b.event(Event::Key(Key::Enter, Mods::default()), W, H);
    settle(&mut b);
    assert_eq!(b.url(), &base, "{}", b.status);
    assert!(
        b.html
            .contains("<B>Ada</B><BR>&lt;script&gt;hi&lt;/script&gt;")
    );
    let mut canvas = Canvas::new(W, H);
    b.draw(&mut canvas, Rect::new(0, 0, W, H), true, 0);
}
