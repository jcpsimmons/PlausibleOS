//! Everything the board remembers, in one SQLite file.
//!
//! Text is cleaned again as it is read, so a hand-edited or restored database
//! still cannot send escape sequences to a caller.
use crate::text::clean;
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

pub const SUBJECT: usize = 56;
pub const BODY: usize = 6000;
pub const BODY_LINES: usize = 100;
pub const WALL: usize = 60;
const MAILBOX: i64 = 100;
const THREAD_POSTS: i64 = 500;
const BOARD_THREADS: i64 = 5000;
const WALL_LINES: i64 = 100;
const LOG_LINES: i64 = 2000;
/// Bytes of posts and mail one account may add in a day.
pub const DAILY: usize = 256 * 1024;
/// What a row costs beyond its text.
const ROW: usize = 200;
/// The whole database, in SQLite's 4 KB pages: 512 MB. Callers stop at nine
/// tenths of it, so bans and the log still work on a full board.
const PAGES: i64 = 128 * 1024;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS users(
  id INTEGER PRIMARY KEY, handle TEXT NOT NULL UNIQUE COLLATE NOCASE,
  hash TEXT NOT NULL, created INTEGER NOT NULL, last INTEGER NOT NULL DEFAULT 0,
  calls INTEGER NOT NULL DEFAULT 0, sysop INTEGER NOT NULL DEFAULT 0,
  banned INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS boards(
  id INTEGER PRIMARY KEY, name TEXT NOT NULL, about TEXT NOT NULL,
  closed INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS threads(
  id INTEGER PRIMARY KEY, board INTEGER NOT NULL REFERENCES boards ON DELETE CASCADE,
  subject TEXT NOT NULL, author INTEGER NOT NULL REFERENCES users,
  updated INTEGER NOT NULL, locked INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS thread_order ON threads(board, updated DESC);
CREATE TABLE IF NOT EXISTS posts(
  id INTEGER PRIMARY KEY, thread INTEGER NOT NULL REFERENCES threads ON DELETE CASCADE,
  author INTEGER NOT NULL REFERENCES users, created INTEGER NOT NULL, body TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS post_order ON posts(thread, id);
CREATE TABLE IF NOT EXISTS mail(
  id INTEGER PRIMARY KEY, sender INTEGER NOT NULL REFERENCES users,
  owner INTEGER NOT NULL REFERENCES users, created INTEGER NOT NULL,
  subject TEXT NOT NULL, body TEXT NOT NULL, seen INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS mail_owner ON mail(owner, id);
CREATE TABLE IF NOT EXISTS wall(
  id INTEGER PRIMARY KEY, author INTEGER NOT NULL REFERENCES users,
  created INTEGER NOT NULL, text TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS written(
  user INTEGER PRIMARY KEY REFERENCES users, day INTEGER NOT NULL, bytes INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS blocked(address TEXT PRIMARY KEY, created INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS log(
  id INTEGER PRIMARY KEY, created INTEGER NOT NULL, actor TEXT NOT NULL, text TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS settings(name TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS door_scores(
  id INTEGER PRIMARY KEY, game TEXT NOT NULL,
  user INTEGER NOT NULL REFERENCES users,
  score INTEGER NOT NULL, turns INTEGER NOT NULL, created INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS door_top ON door_scores(game, score DESC, id ASC);
";

/// A refusal is shown to the caller. A fault is logged by the server.
#[derive(Debug)]
pub enum Error {
    Refused(&'static str),
    Fault(String),
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::Fault(e.to_string())
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Refused(s) => f.write_str(s),
            Self::Fault(s) => f.write_str(s),
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug)]
pub struct User {
    pub id: i64,
    pub handle: String,
    pub hash: String,
    pub last: i64,
    pub calls: i64,
    pub sysop: bool,
    pub banned: bool,
}
#[derive(Debug)]
pub struct Board {
    pub id: i64,
    pub name: String,
    pub about: String,
    pub closed: bool,
    pub threads: i64,
    pub updated: i64,
}
#[derive(Debug)]
pub struct Thread {
    pub id: i64,
    pub board: i64,
    pub subject: String,
    pub author: String,
    pub updated: i64,
    pub locked: bool,
    pub posts: i64,
}
#[derive(Debug)]
pub struct Post {
    pub id: i64,
    pub author: String,
    pub created: i64,
    pub body: String,
}
#[derive(Debug)]
pub struct Mail {
    pub id: i64,
    pub from: String,
    pub created: i64,
    pub subject: String,
    pub seen: bool,
}
/// A dated line: wall entries and the sysop log.
#[derive(Debug)]
pub struct Entry {
    pub who: String,
    pub created: i64,
    pub text: String,
}
/// One finished door game run.
#[derive(Debug)]
pub struct DoorScore {
    pub handle: String,
    pub score: i64,
    pub turns: i64,
    pub created: i64,
}

fn line(r: &Row, i: usize) -> rusqlite::Result<String> {
    Ok(clean(&r.get::<_, String>(i)?, 200))
}
/// Takes a while on a long message. Never call it with the database locked.
fn body(text: &str) -> String {
    let lines: Vec<_> = text
        .split('\n')
        .take(BODY_LINES)
        .map(|l| clean(l, BODY))
        .collect();
    lines.join("\n")
}

/// Refuse when the database is nearly full.
fn room(db: &Connection, pages: i64) -> Result<()> {
    let pragma = |name| db.pragma_query_value(None, name, |r| r.get::<_, i64>(0));
    if pragma("page_count")? - pragma("freelist_count")? >= pages / 10 * 9 {
        return Err(Error::Refused("The board is out of space. Tell the sysop."));
    }
    Ok(())
}
/// Count text against today's allowance, inside the caller's transaction.
fn charge(db: &Connection, pages: i64, user: i64, bytes: usize) -> Result<()> {
    room(db, pages)?;
    let (today, bytes) = (now() / 86_400, (bytes + ROW) as i64);
    let used: i64 = db
        .query_row(
            "SELECT bytes FROM written WHERE user = ?1 AND day = ?2",
            [user, today],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0);
    if used + bytes > DAILY as i64 {
        return Err(Error::Refused(
            "That is all you can write today. Come back tomorrow.",
        ));
    }
    db.execute(
        "INSERT OR REPLACE INTO written(user, day, bytes) VALUES(?1, ?2, ?3)",
        [user, today, used + bytes],
    )?;
    Ok(())
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub struct Store {
    db: Mutex<Connection>,
    pages: i64,
}
impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::prepare(Connection::open(path)?, PAGES)
    }
    pub fn memory() -> Result<Self> {
        Self::prepare(Connection::open_in_memory()?, PAGES)
    }
    fn prepare(db: Connection, pages: i64) -> Result<Self> {
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        db.pragma_update(None, "trusted_schema", false)?;
        db.pragma_update(None, "max_page_count", pages)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.execute_batch(SCHEMA)?;
        let boards: i64 = db.query_row("SELECT count(*) FROM boards", [], |r| r.get(0))?;
        if boards == 0 {
            for (name, about) in [
                ("Lobby", "Say hello. Talk about anything."),
                ("PlausibleOS", "Using it, breaking it, fixing it."),
                ("Workbench", "What are you building?"),
                ("Suggestions", "What PDL Net should do next."),
            ] {
                db.execute(
                    "INSERT INTO boards(name, about) VALUES(?1, ?2)",
                    [name, about],
                )?;
            }
        }
        Ok(Self {
            db: Mutex::new(db),
            pages,
        })
    }
    fn db(&self) -> MutexGuard<'_, Connection> {
        // A panic elsewhere cannot leave a half-applied statement in SQLite.
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn user_where(&self, clause: &str, value: &dyn rusqlite::ToSql) -> Result<Option<User>> {
        let sql = format!(
            "SELECT id, handle, hash, last, calls, sysop, banned FROM users WHERE {clause}"
        );
        Ok(self
            .db()
            .query_row(&sql, [value], |r| {
                Ok(User {
                    id: r.get(0)?,
                    handle: line(r, 1)?,
                    hash: r.get(2)?,
                    last: r.get(3)?,
                    calls: r.get(4)?,
                    sysop: r.get(5)?,
                    banned: r.get(6)?,
                })
            })
            .optional()?)
    }
    pub fn user(&self, handle: &str) -> Result<Option<User>> {
        self.user_where("handle = ?1", &handle)
    }
    pub fn user_id(&self, id: i64) -> Result<Option<User>> {
        self.user_where("id = ?1", &id)
    }
    pub fn add_user(&self, handle: &str, hash: &str) -> Result<i64> {
        let db = self.db();
        room(&db, self.pages)?;
        let added = db.execute(
            "INSERT OR IGNORE INTO users(handle, hash, created) VALUES(?1, ?2, ?3)",
            params![handle, hash, now()],
        )?;
        if added == 0 {
            return Err(Error::Refused("That handle is taken."));
        }
        Ok(db.last_insert_rowid())
    }
    pub fn called(&self, user: i64) -> Result<()> {
        self.db().execute(
            "UPDATE users SET last = ?2, calls = calls + 1 WHERE id = ?1",
            [user, now()],
        )?;
        Ok(())
    }
    pub fn set_hash(&self, user: i64, hash: &str) -> Result<()> {
        self.db().execute(
            "UPDATE users SET hash = ?2 WHERE id = ?1",
            params![user, hash],
        )?;
        Ok(())
    }
    pub fn set_sysop(&self, user: i64, on: bool) -> Result<()> {
        self.db().execute(
            "UPDATE users SET sysop = ?2 WHERE id = ?1",
            params![user, on],
        )?;
        Ok(())
    }
    pub fn set_banned(&self, user: i64, on: bool) -> Result<()> {
        self.db().execute(
            "UPDATE users SET banned = ?2 WHERE id = ?1",
            params![user, on],
        )?;
        Ok(())
    }

    pub fn boards(&self) -> Result<Vec<Board>> {
        let db = self.db();
        let mut q = db.prepare(
            "SELECT b.id, b.name, b.about, b.closed, count(t.id), coalesce(max(t.updated), 0)
             FROM boards b LEFT JOIN threads t ON t.board = b.id GROUP BY b.id ORDER BY b.id",
        )?;
        let rows = q.query_map([], |r| {
            Ok(Board {
                id: r.get(0)?,
                name: line(r, 1)?,
                about: line(r, 2)?,
                closed: r.get(3)?,
                threads: r.get(4)?,
                updated: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn add_board(&self, name: &str, about: &str) -> Result<()> {
        let db = self.db();
        let boards: i64 = db.query_row("SELECT count(*) FROM boards", [], |r| r.get(0))?;
        if boards >= 15 {
            return Err(Error::Refused("Fifteen boards is the limit."));
        }
        db.execute(
            "INSERT INTO boards(name, about) VALUES(?1, ?2)",
            [clean(name, 24), clean(about, 48)],
        )?;
        Ok(())
    }
    pub fn toggle_board(&self, id: i64) -> Result<()> {
        self.db()
            .execute("UPDATE boards SET closed = NOT closed WHERE id = ?1", [id])?;
        Ok(())
    }

    fn thread_row(r: &Row) -> rusqlite::Result<Thread> {
        Ok(Thread {
            id: r.get(0)?,
            board: r.get(1)?,
            subject: line(r, 2)?,
            author: line(r, 3)?,
            updated: r.get(4)?,
            locked: r.get(5)?,
            posts: r.get(6)?,
        })
    }
    const THREAD: &str = "SELECT t.id, t.board, t.subject, u.handle, t.updated, t.locked,
        (SELECT count(*) FROM posts p WHERE p.thread = t.id)
        FROM threads t JOIN users u ON u.id = t.author";
    pub fn threads(&self, board: i64, skip: usize, count: usize) -> Result<Vec<Thread>> {
        let db = self.db();
        let mut q = db.prepare(&format!(
            "{} WHERE t.board = ?1 ORDER BY t.updated DESC, t.id DESC LIMIT ?2 OFFSET ?3",
            Self::THREAD
        ))?;
        let rows = q.query_map(params![board, count as i64, skip as i64], Self::thread_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn thread(&self, id: i64) -> Result<Option<Thread>> {
        Ok(self
            .db()
            .query_row(
                &format!("{} WHERE t.id = ?1", Self::THREAD),
                [id],
                Self::thread_row,
            )
            .optional()?)
    }
    pub fn start_thread(
        &self,
        board: i64,
        author: &User,
        subject: &str,
        text: &str,
    ) -> Result<i64> {
        let subject = clean(subject, SUBJECT);
        if subject.is_empty() || text.trim().is_empty() {
            return Err(Error::Refused("Nothing to post."));
        }
        let mut db = self.db();
        let tx = db.transaction()?;
        let closed: Option<bool> = tx
            .query_row("SELECT closed FROM boards WHERE id = ?1", [board], |r| {
                r.get(0)
            })
            .optional()?;
        match closed {
            None => return Err(Error::Refused("That board is gone.")),
            Some(true) if !author.sysop => {
                return Err(Error::Refused("Only the sysop posts to this board."));
            }
            _ => {}
        }
        let count: i64 = tx.query_row(
            "SELECT count(*) FROM threads WHERE board = ?1",
            [board],
            |r| r.get(0),
        )?;
        if count >= BOARD_THREADS {
            return Err(Error::Refused("This board is full. Tell the sysop."));
        }
        charge(&tx, self.pages, author.id, subject.len() + text.len())?;
        tx.execute(
            "INSERT INTO threads(board, subject, author, updated) VALUES(?1, ?2, ?3, ?4)",
            params![board, subject, author.id, now()],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO posts(thread, author, created, body) VALUES(?1, ?2, ?3, ?4)",
            params![id, author.id, now(), text],
        )?;
        tx.commit()?;
        Ok(id)
    }
    pub fn reply(&self, thread: i64, author: &User, text: &str) -> Result<()> {
        if text.trim().is_empty() {
            return Err(Error::Refused("Nothing to post."));
        }
        let mut db = self.db();
        let tx = db.transaction()?;
        let state: Option<(bool, i64)> = tx
            .query_row(
                "SELECT locked, (SELECT count(*) FROM posts WHERE thread = ?1)
                 FROM threads WHERE id = ?1",
                [thread],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match state {
            None => return Err(Error::Refused("That thread is gone.")),
            Some((true, _)) if !author.sysop => {
                return Err(Error::Refused("This thread is locked."));
            }
            Some((_, n)) if n >= THREAD_POSTS => {
                return Err(Error::Refused("This thread is full. Start a new one."));
            }
            _ => {}
        }
        charge(&tx, self.pages, author.id, text.len())?;
        tx.execute(
            "INSERT INTO posts(thread, author, created, body) VALUES(?1, ?2, ?3, ?4)",
            params![thread, author.id, now(), text],
        )?;
        tx.execute(
            "UPDATE threads SET updated = ?2 WHERE id = ?1",
            [thread, now()],
        )?;
        tx.commit()?;
        Ok(())
    }
    /// Part of a thread. Everybody shares the lock, so it covers the query and
    /// nothing else.
    pub fn posts(&self, thread: i64, skip: usize, count: usize) -> Result<Vec<Post>> {
        self.posts_with(thread, skip, count, body)
    }
    fn posts_with(
        &self,
        thread: i64,
        skip: usize,
        count: usize,
        mut clean: impl FnMut(&str) -> String,
    ) -> Result<Vec<Post>> {
        let mut posts = self.raw_posts(thread, skip, count)?;
        for p in &mut posts {
            p.body = clean(&p.body)
        }
        Ok(posts)
    }
    fn raw_posts(&self, thread: i64, skip: usize, count: usize) -> Result<Vec<Post>> {
        let db = self.db();
        let mut q = db.prepare(
            "SELECT p.id, u.handle, p.created, p.body FROM posts p
             JOIN users u ON u.id = p.author WHERE p.thread = ?1 ORDER BY p.id
             LIMIT ?2 OFFSET ?3",
        )?;
        let rows = q.query_map([thread, count as i64, skip as i64], |r| {
            Ok(Post {
                id: r.get(0)?,
                author: line(r, 1)?,
                created: r.get(2)?,
                body: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    /// Remove a post. The thread goes with its last post. Returns true when
    /// the whole thread is gone.
    pub fn delete_post(&self, id: i64, by: &User) -> Result<bool> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let found: Option<(i64, i64)> = tx
            .query_row(
                "SELECT thread, author FROM posts WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((thread, author)) = found else {
            return Err(Error::Refused("That post is gone."));
        };
        if author != by.id && !by.sysop {
            return Err(Error::Refused("You can only delete your own posts."));
        }
        tx.execute("DELETE FROM posts WHERE id = ?1", [id])?;
        let left: i64 = tx.query_row(
            "SELECT count(*) FROM posts WHERE thread = ?1",
            [thread],
            |r| r.get(0),
        )?;
        if left == 0 {
            tx.execute("DELETE FROM threads WHERE id = ?1", [thread])?;
        }
        tx.commit()?;
        Ok(left == 0)
    }
    pub fn delete_thread(&self, id: i64) -> Result<()> {
        self.db()
            .execute("DELETE FROM threads WHERE id = ?1", [id])?;
        Ok(())
    }
    pub fn toggle_lock(&self, thread: i64) -> Result<()> {
        self.db().execute(
            "UPDATE threads SET locked = NOT locked WHERE id = ?1",
            [thread],
        )?;
        Ok(())
    }

    pub fn send_mail(&self, from: i64, to: i64, subject: &str, text: &str) -> Result<()> {
        let subject = clean(subject, SUBJECT);
        if text.trim().is_empty() {
            return Err(Error::Refused("Nothing to send."));
        }
        let mut db = self.db();
        let tx = db.transaction()?;
        let held: i64 = tx.query_row("SELECT count(*) FROM mail WHERE owner = ?1", [to], |r| {
            r.get(0)
        })?;
        if held >= MAILBOX {
            return Err(Error::Refused("That mailbox is full."));
        }
        let subject = if subject.is_empty() {
            "(no subject)".into()
        } else {
            subject
        };
        charge(&tx, self.pages, from, subject.len() + text.len())?;
        tx.execute(
            "INSERT INTO mail(sender, owner, created, subject, body) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![from, to, now(), subject, text],
        )?;
        tx.commit()?;
        Ok(())
    }
    /// The mailbox without its letters.
    pub fn mail(&self, owner: i64) -> Result<Vec<Mail>> {
        let db = self.db();
        let mut q = db.prepare(
            "SELECT m.id, u.handle, m.created, m.subject, m.seen FROM mail m
             JOIN users u ON u.id = m.sender WHERE m.owner = ?1 ORDER BY m.id DESC",
        )?;
        let rows = q.query_map([owner], |r| {
            Ok(Mail {
                id: r.get(0)?,
                from: line(r, 1)?,
                created: r.get(2)?,
                subject: line(r, 3)?,
                seen: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn letter(&self, owner: i64, id: i64) -> Result<Option<String>> {
        self.letter_with(owner, id, body)
    }
    fn letter_with(
        &self,
        owner: i64,
        id: i64,
        clean: impl FnOnce(&str) -> String,
    ) -> Result<Option<String>> {
        let text: Option<String> = self
            .db()
            .query_row(
                "SELECT body FROM mail WHERE id = ?1 AND owner = ?2",
                [id, owner],
                |r| r.get(0),
            )
            .optional()?;
        Ok(text.map(|t| clean(&t)))
    }
    pub fn new_mail(&self, owner: i64) -> Result<i64> {
        Ok(self.db().query_row(
            "SELECT count(*) FROM mail WHERE owner = ?1 AND NOT seen",
            [owner],
            |r| r.get(0),
        )?)
    }
    /// The owner is part of both statements, so a guessed number is useless.
    pub fn mail_seen(&self, owner: i64, id: i64) -> Result<()> {
        self.db().execute(
            "UPDATE mail SET seen = 1 WHERE id = ?1 AND owner = ?2",
            [id, owner],
        )?;
        Ok(())
    }
    pub fn delete_mail(&self, owner: i64, id: i64) -> Result<()> {
        self.db()
            .execute("DELETE FROM mail WHERE id = ?1 AND owner = ?2", [id, owner])?;
        Ok(())
    }

    fn entries(&self, sql: &str, count: usize) -> Result<Vec<Entry>> {
        let db = self.db();
        let mut q = db.prepare(sql)?;
        let rows = q.query_map([count as i64], |r| {
            Ok(Entry {
                who: line(r, 0)?,
                created: r.get(1)?,
                text: line(r, 2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn wall(&self, count: usize) -> Result<Vec<Entry>> {
        self.entries(
            "SELECT u.handle, w.created, w.text FROM wall w JOIN users u ON u.id = w.author
             ORDER BY w.id DESC LIMIT ?1",
            count,
        )
    }
    pub fn write_wall(&self, author: i64, text: &str) -> Result<()> {
        let text = clean(text, WALL);
        if text.is_empty() {
            return Err(Error::Refused("Nothing to write."));
        }
        let db = self.db();
        db.execute(
            "INSERT INTO wall(author, created, text) VALUES(?1, ?2, ?3)",
            params![author, now(), text],
        )?;
        db.execute(
            "DELETE FROM wall WHERE id <= (SELECT max(id) FROM wall) - ?1",
            [WALL_LINES],
        )?;
        Ok(())
    }
    pub fn clear_wall(&self) -> Result<()> {
        self.db().execute("DELETE FROM wall", [])?;
        Ok(())
    }

    pub fn note(&self, actor: &str, text: &str) -> Result<()> {
        let db = self.db();
        db.execute(
            "INSERT INTO log(created, actor, text) VALUES(?1, ?2, ?3)",
            params![now(), clean(actor, 40), clean(text, 120)],
        )?;
        db.execute(
            "DELETE FROM log WHERE id <= (SELECT max(id) FROM log) - ?1",
            [LOG_LINES],
        )?;
        Ok(())
    }
    pub fn log(&self, count: usize) -> Result<Vec<Entry>> {
        self.entries(
            "SELECT actor, created, text FROM log ORDER BY id DESC LIMIT ?1",
            count,
        )
    }

    pub fn blocked(&self, address: &str) -> Result<bool> {
        Ok(self.db().query_row(
            "SELECT EXISTS(SELECT 1 FROM blocked WHERE address = ?1)",
            [address],
            |r| r.get(0),
        )?)
    }
    pub fn block(&self, address: &str) -> Result<()> {
        self.db().execute(
            "INSERT OR IGNORE INTO blocked(address, created) VALUES(?1, ?2)",
            params![address, now()],
        )?;
        Ok(())
    }
    pub fn unblock(&self, address: &str) -> Result<bool> {
        Ok(self
            .db()
            .execute("DELETE FROM blocked WHERE address = ?1", [address])?
            > 0)
    }
    pub fn blocks(&self) -> Result<Vec<String>> {
        let db = self.db();
        let mut q = db.prepare("SELECT address FROM blocked ORDER BY created DESC LIMIT 50")?;
        let rows = q.query_map([], |r| line(r, 0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn signups_open(&self) -> Result<bool> {
        let value: Option<String> = self
            .db()
            .query_row(
                "SELECT value FROM settings WHERE name = 'signups'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(value.as_deref() != Some("closed"))
    }
    pub fn open_signups(&self, on: bool) -> Result<()> {
        self.db().execute(
            "INSERT OR REPLACE INTO settings(name, value) VALUES('signups', ?1)",
            [if on { "open" } else { "closed" }],
        )?;
        Ok(())
    }

    pub fn record_score(&self, game: &str, user: i64, score: i64, turns: i64) -> Result<()> {
        let game = clean(game, 32);
        let db = self.db();
        charge(&db, self.pages, user, ROW)?;
        db.execute(
            "INSERT INTO door_scores(game, user, score, turns, created) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![game, user, score, turns, now()],
        )?;
        db.execute(
            "DELETE FROM door_scores WHERE game = ?1 AND id NOT IN (
                SELECT id FROM door_scores WHERE game = ?1 ORDER BY score DESC, id ASC LIMIT 500
            )",
            [game],
        )?;
        Ok(())
    }

    pub fn top_scores(&self, game: &str, limit: usize) -> Result<Vec<DoorScore>> {
        let game = clean(game, 32);
        let db = self.db();
        let mut q = db.prepare(
            "SELECT u.handle, s.score, s.turns, s.created
             FROM door_scores s JOIN users u ON u.id = s.user
             WHERE s.game = ?1 ORDER BY s.score DESC, s.id ASC LIMIT ?2",
        )?;
        let rows = q.query_map(params![game, limit as i64], |r| {
            Ok(DoorScore {
                handle: line(r, 0)?,
                score: r.get(1)?,
                turns: r.get(2)?,
                created: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Store, User, User) {
        let s = Store::memory().unwrap();
        for name in ["ann", "bob"] {
            s.add_user(name, "x").unwrap();
        }
        let (a, b) = (
            s.user("ANN").unwrap().unwrap(),
            s.user("bob").unwrap().unwrap(),
        );
        (s, a, b)
    }

    #[test]
    fn permissions_hold_in_the_store() {
        let (s, ann, bob) = pair();
        assert!(matches!(s.add_user("Ann", "y"), Err(Error::Refused(_))));
        let t = s.start_thread(1, &ann, "Hi", "first").unwrap();
        s.reply(t, &bob, "second").unwrap();
        let posts = s.posts(t, 0, 10).unwrap();
        assert!(s.delete_post(posts[0].id, &bob).is_err());
        s.toggle_lock(t).unwrap();
        assert!(s.reply(t, &bob, "third").is_err());
        assert!(!s.delete_post(posts[0].id, &ann).unwrap());
        assert!(s.delete_post(posts[1].id, &bob).unwrap());
        assert!(s.thread(t).unwrap().is_none());
        s.toggle_board(1).unwrap();
        assert!(s.start_thread(1, &ann, "Hi", "x").is_err());

        s.send_mail(ann.id, bob.id, "s", "b").unwrap();
        let id = s.mail(bob.id).unwrap()[0].id;
        assert!(s.letter(ann.id, id).unwrap().is_none());
        assert_eq!(s.letter(bob.id, id).unwrap().unwrap(), "b");
        s.delete_mail(ann.id, id).unwrap();
        assert_eq!(s.new_mail(bob.id).unwrap(), 1);
        s.mail_seen(bob.id, id).unwrap();
        assert_eq!(s.new_mail(bob.id).unwrap(), 0);
        for _ in 1..MAILBOX {
            s.send_mail(ann.id, bob.id, "s", "b").unwrap();
        }
        assert!(s.send_mail(ann.id, bob.id, "s", "b").is_err());
    }

    #[test]
    fn a_full_thread_does_not_hold_the_database() {
        let (s, _, _) = pair();
        let text = "█".repeat(BODY);
        let mut thread = 0;
        for i in 0..50 {
            let id = s.add_user(&format!("u{i}"), "x").unwrap();
            let u = s.user_id(id).unwrap().unwrap();
            for _ in 0..10 {
                match thread {
                    0 => thread = s.start_thread(1, &u, "Long", &text).unwrap(),
                    t => s.reply(t, &u, &text).unwrap(),
                }
            }
        }
        assert_eq!(s.thread(thread).unwrap().unwrap().posts, THREAD_POSTS);
        let page = s.posts(thread, 490, 20).unwrap();
        assert_eq!((page.len(), page[9].body.chars().count()), (10, BODY));

        // The slow part runs once per post on the page, and somebody else can
        // use the database every time.
        let mut cleaned = 0;
        let page = s
            .posts_with(thread, 480, 10, |text| {
                cleaned += 1;
                assert!(s.db.try_lock().is_ok(), "locked while cleaning");
                assert!(!s.blocked("10.0.0.1").unwrap());
                body(text)
            })
            .unwrap();
        assert_eq!((page.len(), cleaned), (10, 10));

        s.send_mail(1, 2, "Long", &text).unwrap();
        let letter = s.mail(2).unwrap()[0].id;
        let read = s.letter_with(2, letter, |text| {
            assert!(s.db.try_lock().is_ok(), "locked while cleaning");
            body(text)
        });
        assert_eq!(read.unwrap().unwrap().chars().count(), BODY);
    }

    #[test]
    fn writing_has_a_daily_and_a_total_limit() {
        let (s, ann, bob) = pair();
        let text = "x".repeat(BODY);
        let t = s.start_thread(1, &ann, "Hi", "x").unwrap();
        let refused = loop {
            match s.reply(t, &ann, &text) {
                Ok(()) => {}
                Err(e) => break e,
            }
        };
        assert!(refused.to_string().contains("today"), "{refused}");
        let count = s.thread(t).unwrap().unwrap().posts as usize;
        assert!(count * BODY <= DAILY && count > 30);
        // Mail draws on the same allowance, and other accounts have their own.
        assert!(s.send_mail(ann.id, bob.id, "s", &text).is_err());
        s.reply(t, &bob, &text).unwrap();
        s.db()
            .execute("UPDATE written SET day = day - 1", [])
            .unwrap();
        s.reply(t, &ann, &text).unwrap();

        let s = Store::prepare(Connection::open_in_memory().unwrap(), 60).unwrap();
        let ann = s.add_user("ann", "x").unwrap();
        let ann = s.user_id(ann).unwrap().unwrap();
        let t = s.start_thread(1, &ann, "Hi", "x").unwrap();
        let refused = loop {
            match s.reply(t, &ann, &text) {
                Ok(()) => {}
                Err(e) => break e,
            }
        };
        assert!(refused.to_string().contains("out of space"), "{refused}");
        assert!(s.add_user("late", "x").is_err());
        // The sysop can still act, and deleting makes room.
        s.note("boss", "cleaning up").unwrap();
        s.set_banned(ann.id, true).unwrap();
        s.delete_thread(t).unwrap();
        s.start_thread(1, &ann, "Hi", &text).unwrap();
    }

    #[test]
    fn an_edited_database_still_reads_clean() {
        let (s, ann, _) = pair();
        let t = s.start_thread(1, &ann, "Hi", "text").unwrap();
        s.db()
            .execute_batch(
                "UPDATE posts SET body = 'a' || char(27) || '[2J' || char(10) || char(155) || 'b';
                 UPDATE threads SET subject = char(27) || ']0;x' || char(7);",
            )
            .unwrap();
        assert_eq!(s.posts(t, 0, 1).unwrap()[0].body, "a[2J\nb");
        assert_eq!(s.thread(t).unwrap().unwrap().subject, "]0;x");
    }
}
