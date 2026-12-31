//! What a caller sees. Screens fit 79 columns and page to the caller's height.
use crate::{
    Online, Shared,
    conn::{Conn, End, Key, Notice},
    limit::Origin,
    store::{self, BODY, BODY_LINES, Error, SUBJECT, Store, User, WALL},
    text::{Charset, clean, valid_handle, wrap},
};
use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{SaltString, rand_core::OsRng},
};
use std::{
    fmt::Write,
    sync::{LazyLock, mpsc::SyncSender},
    time::Instant,
};
use time::{OffsetDateTime, macros::format_description};

const JANUS: &str = include_str!("art/janus.ans");
const WIDTH: usize = 78;
const PAGE: usize = 14;
const POSTS: usize = 10;
const PASSWORD_MIN: usize = 8;
const PASSWORD_MAX: usize = 64;

// The dark scheme in the sixteen colors every client has.
const MINT: &str = "\x1b[1;36m";
const TEAL: &str = "\x1b[0;36m";
const DIM: &str = "\x1b[1;30m";
const LIGHT: &str = "\x1b[1;37m";
const GOLD: &str = "\x1b[1;33m";
const RED: &str = "\x1b[1;31m";
const OFF: &str = "\x1b[0m";

type Step<T = ()> = Result<T, End>;

pub fn hash(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}
fn matches(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| {
        Argon2::default()
            .verify_password(password.as_bytes(), &h)
            .is_ok()
    })
}
/// Checked for unknown handles so that they take as long as known ones.
static DECOY: LazyLock<String> = LazyLock::new(|| hash("decoy").unwrap_or_default());

pub fn check_password(handle: &str, password: &str) -> Result<(), &'static str> {
    if password.chars().count() < PASSWORD_MIN {
        return Err("Use at least 8 characters.");
    }
    if password.eq_ignore_ascii_case(handle) {
        return Err("Your password cannot be your handle.");
    }
    Ok(())
}

fn date(at: i64) -> String {
    let format = format_description!("[year]-[month]-[day] [hour]:[minute]");
    OffsetDateTime::from_unix_timestamp(at)
        .ok()
        .filter(|_| at > 0)
        .and_then(|t| t.format(format).ok())
        .unwrap_or_else(|| "never".into())
}
fn fit(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
}

struct Session<'a> {
    shared: &'a Shared,
    c: &'a mut Conn,
    address: &'a str,
    user: User,
}

pub fn run(
    shared: &Shared,
    c: &mut Conn,
    from: &Origin,
    private: bool,
    id: u64,
    notices: SyncSender<Notice>,
) -> End {
    c.deadline = Some(Instant::now() + shared.limits.login);
    let user = match welcome(shared, c, from, private) {
        Ok(user) => user,
        Err(end) => return end,
    };
    c.deadline = None;
    let entry = Online {
        handle: user.handle.clone(),
        since: store::now(),
        address: from.address.clone(),
        notices,
        session: id,
    };
    if let Some(old) = shared.online().insert(user.id, entry) {
        let _ = old
            .notices
            .try_send(Notice::Dismiss("You logged in from somewhere else."));
    }
    // A ban between the password check and this point must still count.
    let mut session = Session {
        shared,
        c,
        address: &from.address,
        user,
    };
    match session.refresh().and_then(|_| {
        let _ = shared.store.called(session.user.id);
        session.main()
    }) {
        Ok(()) => End::Goodbye,
        Err(end) => end,
    }
}

fn splash(c: &mut Conn, callers: usize) {
    let side = [
        String::new(),
        String::new(),
        format!("{MINT}█▀▀▄ █▀▀▄ █      █▄  █ █▀▀▀ ▀▀█▀▀"),
        format!("{MINT}█▄▄▀ █  █ █      █ ▀▄█ █▀▀    █"),
        format!("{TEAL}█    █▄▄▀ █▄▄▄   █   █ █▄▄▄   █"),
        String::new(),
        format!("{LIGHT}The PlausibleOS bulletin board"),
        format!("{TEAL}Plausible Deniability Labs"),
        String::new(),
        format!("{DIM}Security thru obscurity."),
        String::new(),
        String::new(),
        format!("{OFF}Type your handle to log in."),
        format!("{OFF}Type {GOLD}NEW{OFF} for an account."),
        String::new(),
        format!(
            "{DIM}{callers} {} on the line",
            if callers == 1 { "caller" } else { "callers" }
        ),
    ];
    let mut page = String::from("\x1b[0m\x1b[2J\x1b[H");
    for (i, art) in JANUS.lines().enumerate() {
        let text = side.get(i).map_or("", String::as_str);
        let _ = write!(page, " {art}   {text}{OFF}\r\n");
    }
    c.put(&page)
}

fn welcome(shared: &Shared, c: &mut Conn, from: &Origin, private: bool) -> Step<User> {
    c.settle()?;
    splash(c, shared.lines().total());
    if !private {
        c.put(&format!(
            "{GOLD} This line is not encrypted. Use a password you use nowhere else.{OFF}\r\n"
        ))
    }
    for _ in 0..4 {
        let handle = c.line(&format!("{MINT} Handle:{OFF} "), 16, false)?;
        let handle = handle.trim();
        if handle.eq_ignore_ascii_case("new") {
            if let Some(user) = signup(shared, c, from)? {
                return Ok(user);
            }
            continue;
        }
        if handle.is_empty() {
            continue;
        }
        let password = c.line(&format!("{MINT} Password:{OFF} "), PASSWORD_MAX, true)?;
        c.flush()?;
        let key = handle.to_ascii_lowercase();
        // Count the guess first. Parallel attempts cannot slip past the limit.
        if !shared.rate.guesses.take(from) || !shared.rate.account_guesses.take(&key) {
            c.put(&format!(
                "{RED} Too many attempts. Wait a while and call back.{OFF}\r\n"
            ));
            return Err(End::Goodbye);
        }
        let Ok(found) = shared.store.user(handle) else {
            return Err(End::Dismissed("The board has a problem. Try again later."));
        };
        let hash = found.as_ref().map_or(DECOY.as_str(), |u| &u.hash);
        let right = shared.gate.run(|| matches(&password, hash));
        match found {
            Some(user) if right => {
                if user.banned {
                    return Err(End::Dismissed("This account is banned."));
                }
                return Ok(user);
            }
            _ => c.put(&format!(
                "{RED} That handle and password do not match.{OFF}\r\n"
            )),
        }
    }
    Err(End::Goodbye)
}

fn signup(shared: &Shared, c: &mut Conn, from: &Origin) -> Step<Option<User>> {
    if !shared.store.signups_open().unwrap_or(false) {
        c.put(&format!("{RED} New accounts are closed for now.{OFF}\r\n"));
        return Ok(None);
    }
    let say = |c: &mut Conn, text: &str| c.put(&format!("{RED} {text}{OFF}\r\n"));
    let handle = loop {
        let handle = c.line(&format!("{MINT} Pick a handle:{OFF} "), 16, false)?;
        let handle = handle.trim().to_owned();
        if handle.is_empty() {
            return Ok(None);
        }
        if !shared.rate.probes.take(from) {
            say(c, "Too many tries. Wait a while and call back.");
            return Err(End::Goodbye);
        }
        match valid_handle(&handle) {
            Err(why) => say(c, why),
            Ok(()) if shared.store.user(&handle).ok().flatten().is_some() => {
                say(c, "That handle is taken.")
            }
            Ok(()) => break handle,
        }
    };
    let password = loop {
        let one = c.line(&format!("{MINT} Password:{OFF} "), PASSWORD_MAX, true)?;
        if one.is_empty() {
            return Ok(None);
        }
        if let Err(why) = check_password(&handle, &one) {
            say(c, why);
            continue;
        }
        let two = c.line(&format!("{MINT} Again:{OFF} "), PASSWORD_MAX, true)?;
        if one == two {
            break one;
        }
        say(c, "Those do not match.");
    };
    if !shared.rate.signups.take(from) {
        say(c, "Too many new accounts from your address. Try later.");
        return Ok(None);
    }
    c.flush()?;
    let made = shared
        .gate
        .run(|| hash(&password))
        .map_err(Error::Fault)
        .and_then(|h| shared.store.add_user(&handle, &h))
        .and_then(|id| shared.store.user_id(id));
    match made {
        Ok(user) => Ok(user),
        Err(Error::Refused(why)) => {
            say(c, why);
            Ok(None)
        }
        Err(Error::Fault(e)) => {
            eprintln!("signup: {e}");
            Err(End::Dismissed("The board has a problem. Try again later."))
        }
    }
}

impl Session<'_> {
    fn store(&self) -> &Store {
        &self.shared.store
    }
    /// Read the account again before anything that depends on its rights.
    fn refresh(&mut self) -> Step {
        match self.shared.store.user_id(self.user.id) {
            Ok(Some(user)) if !user.banned => {
                self.user = user;
                Ok(())
            }
            Ok(_) => Err(End::Dismissed("This account is banned.")),
            Err(e) => self.fault(e),
        }
    }
    fn fault<T>(&self, e: Error) -> Step<T> {
        eprintln!("store: {e}");
        Err(End::Dismissed("The board has a problem. Try again later."))
    }
    /// Show a refusal, or end the call on a real failure.
    fn tried<T>(&mut self, result: store::Result<T>) -> Step<Option<T>> {
        match result {
            Ok(v) => Ok(Some(v)),
            Err(Error::Refused(why)) => {
                self.warn(why);
                Ok(None)
            }
            Err(e) => self.fault(e),
        }
    }
    fn must<T>(&self, result: store::Result<T>) -> Step<T> {
        result.or_else(|e| self.fault(e))
    }
    fn warn(&mut self, text: &str) {
        self.c.put(&format!("{RED} {text}{OFF}\r\n"))
    }
    fn say(&mut self, text: &str) {
        self.c.put(&format!("{TEAL} {text}{OFF}\r\n"))
    }
    /// Count one screen that reads the boards or the mail.
    fn look(&mut self) -> Step<bool> {
        if self.shared.rate.views.take(&self.user.id.to_string()) {
            return Ok(true);
        }
        self.warn("You are reading too fast. Wait a minute.");
        self.pause()?;
        Ok(false)
    }
    fn log(&self, text: &str) {
        if let Err(e) = self.store().note(&self.user.handle, text) {
            eprintln!("log: {e}")
        }
    }
    fn title(&mut self, name: &str) {
        let name = fit(name, 44);
        let gap = WIDTH.saturating_sub(12 + name.chars().count() + self.user.handle.len());
        self.c.put(&format!(
            "{OFF}\x1b[2J\x1b[H {MINT}PDL NET {DIM}· {LIGHT}{name}{}{TEAL}{}{OFF}\r\n {DIM}{}{OFF}\r\n",
            " ".repeat(gap),
            self.user.handle,
            "─".repeat(WIDTH - 1),
        ))
    }
    fn pause(&mut self) -> Step {
        self.c
            .ask_key(&format!("{DIM} Press Enter to go on.{OFF} "))?;
        Ok(())
    }
    fn ask(&mut self, prompt: &str, limit: usize) -> Step<String> {
        let line = self
            .c
            .line(&format!("{MINT} {prompt}{OFF} "), limit, false)?;
        Ok(line.trim().to_owned())
    }
    fn sure(&mut self, question: &str) -> Step<bool> {
        let key = self.c.ask_key(&format!("{GOLD} {question} [y/N]{OFF} "))?;
        self.c.put("\r\n");
        Ok(matches!(key, Key::Char('y' | 'Y')))
    }
    /// Print finished lines a page at a time. False when the caller stops.
    fn page(&mut self, lines: &[String], used: usize) -> Step<bool> {
        let rows = self.c.rows;
        let mut left = rows.saturating_sub(used + 2).max(4);
        for (i, line) in lines.iter().enumerate() {
            if left == 0 && i < lines.len() {
                let key = self
                    .c
                    .ask_key(&format!("{DIM} -- more -- Enter goes on, Q stops{OFF} "))?;
                self.c.put("\r\x1b[K");
                if matches!(key, Key::Char('q' | 'Q')) {
                    return Ok(false);
                }
                left = rows - 2;
            }
            self.c.put(line);
            self.c.put("\x1b[0m\r\n");
            left -= 1;
        }
        Ok(true)
    }
    /// Another caller's message. The bar at the left marks every line of it,
    /// so a message cannot pass itself off as a prompt from the board.
    fn quoted(body: &str) -> Vec<String> {
        body.split('\n')
            .flat_map(|line| wrap(line, WIDTH - 4))
            .map(|line| format!(" {DIM}│{OFF} {line}"))
            .collect()
    }

    fn main(&mut self) -> Step {
        loop {
            self.refresh()?;
            let mail = self.must(self.store().new_mail(self.user.id))?;
            let online = self.shared.online().len();
            let wall = self.must(self.store().wall(4))?;
            self.title("Main menu");
            let mut page = String::from("\r\n");
            let mut row = |key: char, name: &str, note: String| {
                let _ = write!(
                    page,
                    "   {DIM}[{GOLD}{key}{DIM}] {LIGHT}{name:<18}{TEAL}{note}{OFF}\r\n"
                );
            };
            row('B', "Message boards", "Read and post".into());
            row(
                'M',
                "Mail",
                match mail {
                    0 => "Nothing new".into(),
                    n => format!("{n} new"),
                },
            );
            row('W', "Who is online", format!("{online} here now"));
            row('O', "One line wall", "Leave a line for everybody".into());
            row('N', "Net send", "Message somebody who is online".into());
            row('D', "Door games", "Play Cold Aisle Run".into());
            row('A', "Your account", "Password, text, do not disturb".into());
            if self.user.sysop {
                row('S', "Sysop", "Bans, boards and the log".into())
            }
            row('G', "Goodbye", "Hang up".into());
            page += "\r\n";
            for e in &wall {
                let _ = write!(page, "   {TEAL}{:>16}{DIM} │{OFF} {}\r\n", e.who, e.text);
            }
            page += "\r\n";
            self.c.put(&page);
            let key = self.c.ask_key(&format!("{MINT} Your choice:{OFF} "))?;
            self.c.put("\r\n");
            let Key::Char(key) = key else { continue };
            match key.to_ascii_lowercase() {
                'b' => self.boards()?,
                'm' => self.mail()?,
                'w' => self.who()?,
                'o' => self.wall()?,
                'n' => self.send()?,
                'd' => self.doors()?,
                'a' => self.account()?,
                's' if self.user.sysop => self.sysop()?,
                'g' => return Ok(()),
                _ => {}
            }
        }
    }

    fn doors(&mut self) -> Step {
        loop {
            self.refresh()?;
            self.title("Door games");
            let mut page = String::from("\r\n");
            page += &format!(
                "   {DIM}[{GOLD}P{DIM}] {LIGHT}{:<20}{TEAL}Play Cold Aisle Run{OFF}\r\n",
                "Cold Aisle Run"
            );
            page += &format!(
                "   {DIM}[{GOLD}H{DIM}] {LIGHT}{:<20}{TEAL}Top ten runs{OFF}\r\n",
                "High scores"
            );
            page += &format!(
                "   {DIM}[{GOLD}Q{DIM}] {LIGHT}{:<20}{TEAL}Back to main menu{OFF}\r\n\r\n",
                "Return"
            );
            self.c.put(&page);
            let key = self.c.ask_key(&format!("{MINT} Your choice:{OFF} "))?;
            self.c.put("\r\n");
            let Key::Char(ch) = key else { continue };
            match ch.to_ascii_lowercase() {
                'p' => {
                    if !self.shared.rate.doors.take(&self.user.id.to_string()) {
                        self.warn("Too many runs right now. Wait a while.");
                        self.pause()?;
                        continue;
                    }
                    crate::door::play(self.shared, self.c, &self.user)?;
                }
                'h' => crate::door::high_scores(self.shared, self.c, &self.user)?,
                'q' => return Ok(()),
                _ => {}
            }
        }
    }

    fn boards(&mut self) -> Step {
        while self.look()? {
            let boards = self.must(self.store().boards())?;
            self.title("Message boards");
            let mut page = String::from("\r\n");
            for (i, b) in boards.iter().enumerate() {
                let fresh = if b.updated > self.user.last { '*' } else { ' ' };
                let about = if b.closed {
                    "Announcements only"
                } else {
                    &b.about
                };
                let _ = write!(
                    page,
                    " {GOLD}{:>3}{RED} {fresh} {LIGHT}{:<20}{TEAL}{:>5}  {OFF}{}\r\n",
                    i + 1,
                    fit(&b.name, 20),
                    b.threads,
                    fit(about, 44)
                );
            }
            let _ = write!(page, "\r\n{DIM} * New since your last call{OFF}\r\n\r\n");
            self.c.put(&page);
            let n = self.ask("Board number, or Enter to go back:", 3)?;
            if n.is_empty() {
                return Ok(());
            }
            if let Some(b) = n
                .parse::<usize>()
                .ok()
                .and_then(|n| boards.get(n.checked_sub(1)?))
            {
                self.board(b.id, &b.name)?
            }
        }
        Ok(())
    }

    fn board(&mut self, id: i64, name: &str) -> Step {
        let mut skip = 0;
        while self.look()? {
            let threads = self.must(self.store().threads(id, skip, PAGE + 1))?;
            self.title(name);
            let mut page = String::new();
            for (i, t) in threads.iter().take(PAGE).enumerate() {
                let mark = match (t.locked, t.updated > self.user.last) {
                    (true, _) => 'L',
                    (_, true) => '*',
                    _ => ' ',
                };
                let _ = write!(
                    page,
                    " {GOLD}{:>3}{RED} {mark} {LIGHT}{:<40}{TEAL}{:<16}{:>4}  {DIM}{}{OFF}\r\n",
                    i + 1,
                    fit(&t.subject, 39),
                    t.author,
                    t.posts,
                    &date(t.updated)[..10.min(date(t.updated).len())]
                );
            }
            if threads.is_empty() {
                let _ = write!(
                    page,
                    "\r\n{TEAL}   Nothing here yet. Start something.{OFF}\r\n"
                );
            }
            page += "\r\n";
            self.c.put(&page);
            let more = threads.len() > PAGE;
            let prompt = if more {
                "Number to read, N new thread, M more, Enter back:"
            } else {
                "Number to read, N new thread, Enter back:"
            };
            match self.ask(prompt, 4)?.to_ascii_lowercase().as_str() {
                "" => return Ok(()),
                "n" => {
                    if let Some(thread) = self.new_thread(id)? {
                        self.thread(thread)?
                    }
                }
                "m" if more => skip += PAGE,
                n => {
                    if let Some(t) = n
                        .parse::<usize>()
                        .ok()
                        .and_then(|n| threads[..threads.len().min(PAGE)].get(n.checked_sub(1)?))
                    {
                        self.thread(t.id)?
                    }
                }
            }
        }
        Ok(())
    }

    /// Text a caller writes. None when they change their mind.
    fn compose(&mut self) -> Step<Option<String>> {
        self.say("Write below. A period alone on a line sends it, /A gives up.");
        let mut lines: Vec<String> = vec![];
        let mut start = String::new();
        let mut size = 0;
        loop {
            let prompt = format!("{DIM}{:>3}│{OFF} ", lines.len() + 1);
            let (line, next) =
                self.c
                    .wrapped_line(&prompt, std::mem::take(&mut start), WIDTH - 5)?;
            if next.is_none() {
                match line.trim() {
                    "." => break,
                    s if s.eq_ignore_ascii_case("/a") => {
                        self.say("Nothing sent.");
                        return Ok(None);
                    }
                    _ => {}
                }
            }
            let line = clean(&line, WIDTH);
            size += line.chars().count() + 1;
            if size > BODY || lines.len() >= BODY_LINES {
                self.warn("That is the longest message PDL Net takes. The last line was left off.");
                break;
            }
            lines.push(line);
            start = next.unwrap_or_default();
        }
        let text = lines.join("\n").trim_matches('\n').to_owned();
        if text.trim().is_empty() {
            self.say("Nothing sent.");
            return Ok(None);
        }
        Ok(Some(text))
    }

    fn new_thread(&mut self, board: i64) -> Step<Option<i64>> {
        let subject = self.ask("Subject:", SUBJECT)?;
        if subject.is_empty() {
            return Ok(None);
        }
        let Some(text) = self.compose()? else {
            return Ok(None);
        };
        self.refresh()?;
        if !self.shared.rate.posts.take(&self.user.id.to_string()) {
            self.warn("You are posting too fast. Take a break and try again.");
            self.pause()?;
            return Ok(None);
        }
        let made = self
            .store()
            .start_thread(board, &self.user, &subject, &text);
        let made = self.tried(made)?;
        if made.is_none() {
            self.pause()?
        }
        Ok(made)
    }

    fn thread(&mut self, id: i64) -> Step {
        let mut skip = 0;
        while self.look()? {
            self.refresh()?;
            let Some(t) = self.must(self.store().thread(id))? else {
                return Ok(());
            };
            let total = t.posts as usize;
            if skip >= total {
                skip = total.saturating_sub(1) / POSTS * POSTS
            }
            let posts = self.must(self.store().posts(id, skip, POSTS))?;
            let more = skip + POSTS < total;
            self.title(&t.subject);
            let mut lines = vec![];
            for (i, p) in posts.iter().enumerate() {
                lines.push(format!(
                    " {GOLD}#{} {LIGHT}{} {DIM}{}",
                    skip + i + 1,
                    p.author,
                    date(p.created)
                ));
                lines.extend(Self::quoted(&p.body));
                lines.push(String::new());
            }
            self.page(&lines, 2)?;
            let mut prompt = String::from(if t.locked && !self.user.sysop {
                "Locked. X deletes a post of yours,"
            } else {
                "R reply, X delete a post,"
            });
            if more {
                prompt += " M more,"
            }
            if skip > 0 {
                prompt += " P earlier,"
            }
            if self.user.sysop {
                prompt += if t.locked { " L unlock," } else { " L lock," };
                prompt += " K delete thread,"
            }
            prompt += " Enter back:";
            match self.ask(&prompt, 3)?.to_ascii_lowercase().as_str() {
                "" => return Ok(()),
                "m" if more => skip += POSTS,
                "p" => skip = skip.saturating_sub(POSTS),
                "r" => {
                    let Some(text) = self.compose()? else {
                        continue;
                    };
                    self.refresh()?;
                    if !self.shared.rate.posts.take(&self.user.id.to_string()) {
                        self.warn("You are posting too fast. Take a break and try again.");
                        self.pause()?;
                        continue;
                    }
                    let done = self.store().reply(id, &self.user, &text);
                    if self.tried(done)?.is_none() {
                        self.pause()?
                    } else {
                        // Show the page the reply is on.
                        skip = total / POSTS * POSTS
                    }
                }
                "x" => {
                    let n = self.ask("Which number?", 4)?;
                    let post = n
                        .trim_start_matches('#')
                        .parse::<usize>()
                        .ok()
                        .and_then(|n| posts.get(n.checked_sub(skip + 1)?));
                    if let Some(p) = post
                        && self.sure("Delete it for good?")?
                    {
                        self.refresh()?;
                        let done = self.store().delete_post(p.id, &self.user);
                        match self.tried(done)? {
                            Some(gone) => {
                                if p.author != self.user.handle {
                                    self.log(&format!(
                                        "deleted a post by {} in {}",
                                        p.author, t.subject
                                    ))
                                }
                                if gone {
                                    return Ok(());
                                }
                            }
                            None => self.pause()?,
                        }
                    }
                }
                "l" if self.user.sysop => {
                    self.refresh()?;
                    if self.user.sysop {
                        self.must(self.store().toggle_lock(id))?;
                        self.log(&format!("switched the lock on {}", t.subject))
                    }
                }
                "k" if self.user.sysop && self.sure("Delete the whole thread?")? => {
                    self.refresh()?;
                    if self.user.sysop {
                        self.must(self.store().delete_thread(id))?;
                        self.log(&format!("deleted the thread {}", t.subject));
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn mail(&mut self) -> Step {
        let mut skip = 0;
        while self.look()? {
            let mail = self.must(self.store().mail(self.user.id))?;
            if skip >= mail.len() {
                skip = 0
            }
            self.title("Your mail");
            let mut page = String::new();
            for (i, m) in mail.iter().enumerate().skip(skip).take(PAGE) {
                let _ = write!(
                    page,
                    " {GOLD}{:>3}{RED} {} {TEAL}{:<16} {LIGHT}{:<38} {DIM}{}{OFF}\r\n",
                    i + 1,
                    if m.seen { ' ' } else { '*' },
                    m.from,
                    fit(&m.subject, 37),
                    date(m.created)
                );
            }
            if mail.is_empty() {
                let _ = write!(page, "\r\n{TEAL}   Your mailbox is empty.{OFF}\r\n");
            }
            page += "\r\n";
            self.c.put(&page);
            match self
                .ask("Number to read, N new, M more, Enter back:", 4)?
                .to_ascii_lowercase()
                .as_str()
            {
                "" => return Ok(()),
                "n" => {
                    let to = self.ask("To:", 16)?;
                    if !to.is_empty() {
                        self.write_mail(&to, None)?
                    }
                }
                "m" => skip += PAGE,
                n => {
                    let found = n
                        .parse::<usize>()
                        .ok()
                        .and_then(|n| mail.get(n.checked_sub(1)?));
                    if let Some(m) = found {
                        self.read_mail(m)?
                    }
                }
            }
        }
        Ok(())
    }
    fn read_mail(&mut self, m: &store::Mail) -> Step {
        let Some(body) = self.must(self.store().letter(self.user.id, m.id))? else {
            return Ok(());
        };
        self.must(self.store().mail_seen(self.user.id, m.id))?;
        self.title(&m.subject);
        let mut lines = vec![format!(
            " {TEAL}From {LIGHT}{} {DIM}{}",
            m.from,
            date(m.created)
        )];
        lines.extend(Self::quoted(&body));
        lines.push(String::new());
        self.page(&lines, 2)?;
        match self
            .ask("R reply, D delete, Enter back:", 2)?
            .to_ascii_lowercase()
            .as_str()
        {
            "r" => {
                let subject = if m.subject.starts_with("Re: ") {
                    m.subject.clone()
                } else {
                    format!("Re: {}", m.subject)
                };
                self.write_mail(&m.from, Some(fit(&subject, SUBJECT)))?
            }
            "d" => self.must(self.store().delete_mail(self.user.id, m.id))?,
            _ => {}
        }
        Ok(())
    }
    fn write_mail(&mut self, to: &str, subject: Option<String>) -> Step {
        let Some(to) = self.must(self.store().user(to))? else {
            self.warn("Nobody here has that handle.");
            return self.pause();
        };
        let subject = match subject {
            Some(s) => s,
            None => self.ask("Subject:", SUBJECT)?,
        };
        let Some(text) = self.compose()? else {
            return Ok(());
        };
        self.refresh()?;
        if !self.shared.rate.mail.take(&self.user.id.to_string()) {
            self.warn("You are sending mail too fast. Try again later.");
            return self.pause();
        }
        let sent = self.store().send_mail(self.user.id, to.id, &subject, &text);
        if self.tried(sent)?.is_some() {
            self.say(&format!("Sent to {}.", to.handle))
        }
        self.pause()
    }

    fn who(&mut self) -> Step {
        let mut list: Vec<_> = self
            .shared
            .online()
            .values()
            .map(|o| (o.since, o.handle.clone(), o.address.clone()))
            .collect();
        list.sort();
        self.title("Who is online");
        let lines: Vec<_> = list
            .into_iter()
            .map(|(since, handle, address)| {
                let place = if self.user.sysop {
                    address
                } else {
                    String::new()
                };
                format!(
                    "   {LIGHT}{handle:<18}{TEAL}since {} UTC  {DIM}{place}",
                    date(since)
                )
            })
            .collect();
        self.page(&lines, 2)?;
        self.c.put("\r\n");
        self.pause()
    }

    fn wall(&mut self) -> Step {
        let entries = self.must(self.store().wall(self.c.rows.clamp(16, 40) - 6))?;
        self.title("One line wall");
        let mut page = String::new();
        for e in entries.iter().rev() {
            let _ = write!(page, " {TEAL}{:>16}{DIM} │{OFF} {}\r\n", e.who, e.text);
        }
        page += "\r\n";
        self.c.put(&page);
        let text = self.ask("Your line, or Enter:", WALL - 6)?;
        if text.is_empty() {
            return Ok(());
        }
        self.refresh()?;
        if !self.shared.rate.wall.take(&self.user.id.to_string()) {
            self.warn("Leave some wall for the others. Try again in a few minutes.");
            return self.pause();
        }
        let done = self.store().write_wall(self.user.id, &text);
        self.tried(done)?;
        Ok(())
    }

    fn send(&mut self) -> Step {
        self.title("Net send");
        let to = self.ask("To:", 16)?;
        if to.is_empty() {
            return Ok(());
        }
        let text = clean(&self.ask("Message:", 66)?, 200);
        if text.is_empty() {
            return Ok(());
        }
        self.refresh()?;
        if !self.shared.rate.pages.take(&self.user.id.to_string()) {
            self.warn("Slow down. Try again in a minute.");
            return self.pause();
        }
        let notice = Notice::Page {
            from: self.user.handle.clone(),
            text,
        };
        let sent = self
            .shared
            .online()
            .values()
            .find(|o| o.handle.eq_ignore_ascii_case(&to))
            .map(|o| o.notices.try_send(notice).is_ok());
        match sent {
            Some(true) => self.say("Sent. It will not show if they asked not to be disturbed."),
            Some(false) => self.warn("Their line is busy. Try mail."),
            None => self.warn("They are not online. Try mail."),
        }
        self.pause()
    }

    fn account(&mut self) -> Step {
        loop {
            self.title("Your account");
            let quiet = if self.c.quiet { "on" } else { "off" };
            let page = format!(
                "\r\n   {TEAL}Handle   {LIGHT}{}\r\n   {TEAL}Calls    {LIGHT}{}\r\n\r\n   \
                 {DIM}[{GOLD}P{DIM}] {LIGHT}Change password\r\n   \
                 {DIM}[{GOLD}T{DIM}] {LIGHT}Text       {TEAL}{}\r\n   \
                 {DIM}[{GOLD}D{DIM}] {LIGHT}Do not disturb  {TEAL}{quiet}{OFF}\r\n\r\n",
                self.user.handle,
                self.user.calls,
                self.c.charset.label(),
            );
            self.c.put(&page);
            let key = self
                .c
                .ask_key(&format!("{MINT} Your choice, or Enter:{OFF} "))?;
            self.c.put("\r\n");
            match key {
                Key::Enter => return Ok(()),
                Key::Char('d' | 'D') => self.c.quiet = !self.c.quiet,
                Key::Char('t' | 'T') => {
                    self.c.charset = match self.c.charset {
                        Charset::Cp437 => Charset::Utf8,
                        Charset::Utf8 => Charset::Ascii,
                        Charset::Ascii => Charset::Cp437,
                    }
                }
                Key::Char('p' | 'P') => self.new_password()?,
                _ => {}
            }
        }
    }
    fn new_password(&mut self) -> Step {
        let secret = |s: &mut Self, prompt: &str| {
            let line =
                s.c.line(&format!("{MINT} {prompt}{OFF} "), PASSWORD_MAX, true);
            s.c.flush()?;
            line
        };
        let old = secret(self, "Current password:")?;
        self.refresh()?;
        let key = self.user.handle.to_ascii_lowercase();
        if !self.shared.rate.account_guesses.take(&key)
            || !self.shared.gate.run(|| matches(&old, &self.user.hash))
        {
            self.warn("That is not it.");
            return self.pause();
        }
        let new = secret(self, "New password:")?;
        if let Err(why) = check_password(&self.user.handle, &new) {
            self.warn(why);
            return self.pause();
        }
        if secret(self, "Again:")? != new {
            self.warn("Those do not match.");
            return self.pause();
        }
        let hash = self
            .shared
            .gate
            .run(|| hash(&new))
            .map_err(Error::Fault)
            .and_then(|h| self.store().set_hash(self.user.id, &h));
        self.must(hash)?;
        self.say("Password changed.");
        self.pause()
    }

    fn sysop(&mut self) -> Step {
        loop {
            self.refresh()?;
            if !self.user.sysop {
                return Ok(());
            }
            let open = self.must(self.store().signups_open())?;
            self.title("Sysop");
            let mut page = String::from("\r\n");
            for (key, name) in [
                ('B', "Ban or unban an account"),
                ('K', "Disconnect somebody"),
                ('I', "Block or unblock an address"),
                ('N', "New board"),
                ('R', "Switch a board to announcements only, or back"),
                ('W', "Clear the wall"),
                (
                    'C',
                    if open {
                        "Close new accounts"
                    } else {
                        "Open new accounts"
                    },
                ),
                ('L', "Read the log"),
            ] {
                let _ = write!(page, "   {DIM}[{GOLD}{key}{DIM}] {LIGHT}{name}{OFF}\r\n");
            }
            page += "\r\n";
            self.c.put(&page);
            let key = self
                .c
                .ask_key(&format!("{MINT} Your choice, or Enter:{OFF} "))?;
            self.c.put("\r\n");
            let key = match key {
                Key::Enter => return Ok(()),
                Key::Char(c) => c.to_ascii_lowercase(),
                _ => continue,
            };
            // Rights can change while a menu waits.
            self.refresh()?;
            if !self.user.sysop {
                return Ok(());
            }
            self.sysop_action(key, open)?
        }
    }
    fn sysop_action(&mut self, key: char, open: bool) -> Step {
        match key {
            'b' | 'k' => {
                let name = self.ask("Handle:", 16)?;
                if name.is_empty() {
                    return Ok(());
                }
                let Some(user) = self.must(self.store().user(&name))? else {
                    self.warn("Nobody here has that handle.");
                    return self.pause();
                };
                if user.id == self.user.id {
                    self.warn("Not yourself.");
                    return self.pause();
                }
                if key == 'k' {
                    if self.shared.dismiss(user.id, "The sysop disconnected you.") {
                        self.log(&format!("disconnected {}", user.handle));
                        self.say("Done.")
                    } else {
                        self.warn("They are not online.")
                    }
                    return self.pause();
                }
                let ban = !user.banned;
                let verb = if ban { "Ban" } else { "Unban" };
                if self.sure(&format!("{verb} {}?", user.handle))? {
                    self.must(self.store().set_banned(user.id, ban))?;
                    if ban {
                        self.shared.dismiss(user.id, "This account is banned.");
                    }
                    self.log(&format!(
                        "{} {}",
                        if ban { "banned" } else { "unbanned" },
                        user.handle
                    ));
                    self.say("Done.");
                    return self.pause();
                }
            }
            'i' => {
                let list = self.must(self.store().blocks())?;
                if !list.is_empty() {
                    self.say(&format!("Blocked: {}", fit(&list.join(", "), 600)))
                }
                self.say("Who is online shows addresses. IPv6 is blocked by /64.");
                let typed = self.ask("Address:", 45)?;
                let address = match typed.trim_end_matches("/64").parse() {
                    Ok(ip) => crate::limit::address_key(ip),
                    Err(_) if typed.is_empty() => return Ok(()),
                    Err(_) => {
                        self.warn("That is not an address.");
                        return self.pause();
                    }
                };
                if address == self.address {
                    self.warn("That is your own address.");
                    return self.pause();
                }
                if self.must(self.store().unblock(&address))? {
                    self.log(&format!("unblocked {address}"));
                    self.say("Unblocked.")
                } else {
                    self.must(self.store().block(&address))?;
                    for o in self.shared.online().values() {
                        if o.address == address {
                            let _ = o
                                .notices
                                .try_send(Notice::Dismiss("The sysop disconnected you."));
                        }
                    }
                    self.log(&format!("blocked {address}"));
                    self.say("Blocked.")
                }
                return self.pause();
            }
            'n' => {
                let name = self.ask("Name:", 20)?;
                if name.is_empty() {
                    return Ok(());
                }
                let about = self.ask("What is it for?", 44)?;
                let done = self.store().add_board(&name, &about);
                if self.tried(done)?.is_some() {
                    self.log(&format!("added the board {name}"));
                    self.say("Done.")
                }
                return self.pause();
            }
            'r' => {
                let boards = self.must(self.store().boards())?;
                for (i, b) in boards.iter().enumerate() {
                    let state = if b.closed {
                        "announcements only"
                    } else {
                        "open"
                    };
                    self.say(&format!("{:>3} {:<20} {state}", i + 1, b.name))
                }
                let n = self.ask("Board number:", 3)?;
                if let Some(b) = n
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| boards.get(n.checked_sub(1)?))
                {
                    self.must(self.store().toggle_board(b.id))?;
                    self.log(&format!("switched posting on {}", b.name))
                }
            }
            'w' if self.sure("Clear the whole wall?")? => {
                self.must(self.store().clear_wall())?;
                self.log("cleared the wall")
            }
            'c' => {
                self.must(self.store().open_signups(!open))?;
                self.log(if open {
                    "closed new accounts"
                } else {
                    "opened new accounts"
                })
            }
            'l' => {
                let log = self.must(self.store().log(200))?;
                let lines: Vec<_> = log
                    .iter()
                    .map(|e| {
                        format!(
                            " {DIM}{} {TEAL}{:<16} {OFF}{}",
                            date(e.created),
                            e.who,
                            fit(&e.text, 42)
                        )
                    })
                    .collect();
                self.title("Sysop log");
                self.page(&lines, 2)?;
                return self.pause();
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_are_salted_argon2id() {
        let (a, b) = (
            hash("correct horse").unwrap(),
            hash("correct horse").unwrap(),
        );
        assert!(a.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
        assert_ne!(a, b);
        assert!(matches("correct horse", &a) && !matches("wrong horse", &a));
        assert!(!matches("", ""));
        assert!(matches("decoy", &DECOY));
        assert!(check_password("longhandle", "LongHandle").is_err());
        assert!(check_password("ann", "short").is_err());
    }
    #[test]
    fn dates() {
        assert_eq!(date(0), "never");
        assert_eq!(date(1_767_139_200), "2025-12-31 00:00");
    }
}
