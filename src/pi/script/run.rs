//! The interpreter. The shipped guest is the only place it runs a script,
//! inside the app sandbox. The tests also drive it natively.
//!
//! A script sees a mistake where web JavaScript would carry on with NaN:
//! arithmetic on undefined, a missing argument and an unknown color all stop
//! the app with a line number, because Pi can fix what it can read.
use super::{
    Fault,
    ast::*,
    fault,
    natives::{N, NATIVES},
};
use std::{cell::RefCell, cmp::Ordering, rc::Rc};

type Res<T> = Result<T, Box<Fault>>;

/// Work one event may do, counted in expressions. Calls and painting count
/// for more, in proportion to the fuel they burn. The sandbox has its own
/// limit and cuts off anything that gets past this one. Stopping here first
/// gives Pi the line of the loop instead of a bare timeout.
pub const STEPS: u32 = 110_000;
/// Nested calls into script functions.
const CALLS: usize = 400;
const LIST_LIMIT: usize = 200_000;
const TEXT_LIMIT: usize = 16_000;

/// The window, as the script's drawing functions see it. Fonts are the
/// indices in docs/APPS.md.
pub trait Screen {
    fn rect(&mut self, r: [i32; 4], color: i32);
    fn frame(&mut self, r: [i32; 4], color: i32);
    fn line(&mut self, r: [i32; 4], color: i32);
    /// Filled, or an outline.
    fn ellipse(&mut self, r: [i32; 4], color: i32, filled: bool);
    fn polygon(&mut self, points: &[i32], color: i32);
    fn text(&mut self, x: i32, y: i32, s: &str, font: i32, color: i32);
    fn text_size(&mut self, s: &str, font: i32) -> (i32, i32);
    fn button(&mut self, r: [i32; 4], label: &str, pressed: bool);
    fn title(&mut self, s: &str);
    fn message(&mut self, s: &str);
    fn timer(&mut self, ms: i32);
    fn menus(&mut self, menus: &[(String, Vec<String>)]);
    fn close(&mut self);
    fn log(&mut self, s: &str);
    fn random(&mut self) -> i32;
    fn now(&mut self) -> i32;
    fn clock(&mut self) -> [i32; 6];
}

type Object = Vec<(Rc<str>, Value)>;
#[derive(Clone)]
pub enum Value {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    Str(Rc<str>),
    List(Rc<RefCell<Vec<Value>>>),
    Object(Rc<RefCell<Object>>),
    Fun(Rc<Closure>),
    Native(usize),
}
use Value::*;

pub struct Env {
    vars: RefCell<Vec<Value>>,
    up: Option<Rc<Env>>,
}
pub struct Closure {
    func: Rc<Func>,
    env: Rc<Env>,
}

enum Flow {
    Next,
    Break,
    Continue,
    Return(Value),
}

fn list(items: Vec<Value>) -> Value {
    List(Rc::new(RefCell::new(items)))
}
fn string(s: impl AsRef<str>) -> Value {
    Str(s.as_ref().into())
}
fn number(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else if n == 0.0 {
        "0".into()
    } else {
        n.to_string()
    }
}
fn int32(n: f64) -> i32 {
    if n.is_finite() {
        (n.trunc() % 4_294_967_296.0) as i64 as i32
    } else {
        0
    }
}
fn parse_number(s: &str) -> f64 {
    let s = s.trim();
    if s.is_empty() {
        return 0.0;
    }
    if let Some(hex) = s.strip_prefix("0x") {
        return u64::from_str_radix(hex, 16).map_or(f64::NAN, |v| v as f64);
    }
    if s.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.')) {
        s.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}
fn chars(s: &str) -> Vec<Value> {
    s.chars()
        .map(|c| string(c.encode_utf8(&mut [0; 4])))
        .collect()
}

impl Value {
    /// A clone kept out of line, to keep its callers short.
    #[inline(never)]
    fn copy(&self) -> Value {
        self.clone()
    }
    fn truthy(&self) -> bool {
        match self {
            Undefined | Null => false,
            Bool(b) => *b,
            Num(n) => *n != 0.0 && !n.is_nan(),
            Str(s) => !s.is_empty(),
            _ => true,
        }
    }
    fn kind(&self) -> &'static str {
        match self {
            Undefined => "undefined",
            Null => "null",
            Bool(_) => "a boolean",
            Num(_) => "a number",
            Str(_) => "a string",
            List(_) => "a list",
            Object(_) => "an object",
            Fun(_) | Native(_) => "a function",
        }
    }
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Undefined | Null, Undefined | Null) => true,
            (Bool(a), Bool(b)) => a == b,
            (Num(a), Num(b)) => a == b,
            (Str(a), Str(b)) => a == b,
            (List(a), List(b)) => Rc::ptr_eq(a, b),
            (Object(a), Object(b)) => Rc::ptr_eq(a, b),
            (Fun(a), Fun(b)) => Rc::ptr_eq(a, b),
            (Native(a), Native(b)) => a == b,
            _ => false,
        }
    }
    /// As text. Lists and objects show their contents, to a small depth.
    fn show(&self, out: &mut String, depth: usize) {
        if out.len() > TEXT_LIMIT {
            return;
        }
        match self {
            Undefined => out.push_str("undefined"),
            Null => out.push_str("null"),
            Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Num(n) => out.push_str(&number(*n)),
            Str(s) => out.push_str(s),
            Fun(f) => {
                out.push_str("function ");
                out.push_str(&f.func.name);
            }
            Native(i) => {
                out.push_str("function ");
                out.push_str(NATIVES[*i].name);
            }
            List(_) | Object(_) if depth > 3 => out.push_str("..."),
            List(l) => {
                for (i, v) in l.borrow().iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    v.show(out, depth + 1);
                }
            }
            Object(o) => {
                out.push('{');
                for (i, (k, v)) in o.borrow().iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(k);
                    out.push_str(": ");
                    v.show(out, depth + 1);
                }
                out.push('}');
            }
        }
    }
    fn text(&self) -> Rc<str> {
        if let Str(s) = self {
            return s.clone();
        }
        let mut s = String::new();
        self.show(&mut s, 0);
        s.into()
    }
}

/// How to name an expression in a message.
#[inline(never)]
fn describe(e: &Expr) -> String {
    match &e.ex {
        Ex::Local(_, _, n) | Ex::Global(_, n) => n.to_string(),
        Ex::Native(i) => NATIVES[*i].name.into(),
        Ex::Member(a, k, _) => format!("{}.{k}", describe(a)),
        Ex::Index(a, i, _) => format!("{}[{}]", describe(a), describe(i)),
        Ex::Num(n) => number(*n),
        Ex::Str(s) => format!("{s:?}"),
        Ex::Call(f, ..) => format!("{}(...)", describe(f)),
        _ => "...".into(),
    }
}

const COLORS: &[(&str, i32)] = &[
    ("black", 0),
    ("white", 0xffffff),
    ("silver", 0xc3c7cb),
    ("gray", 0x868a8e),
    ("grey", 0x868a8e),
    ("lightgray", 0xdfdfdf),
    ("lightgrey", 0xdfdfdf),
    ("darkgray", 0x555555),
    ("darkgrey", 0x555555),
    ("red", 0xff0000),
    ("green", 0x00aa00),
    ("lime", 0x00ff00),
    ("blue", 0x0000ff),
    ("navy", 0x0000aa),
    ("yellow", 0xffff00),
    ("orange", 0xffa500),
    ("purple", 0x800080),
    ("magenta", 0xff00ff),
    ("pink", 0xffc0cb),
    ("cyan", 0x00ffff),
    ("teal", 0x55aaaa),
    ("brown", 0xa52a2a),
    ("maroon", 0x800000),
    ("olive", 0xaaaa55),
    ("gold", 0xffd700),
    ("skyblue", 0x87ceeb),
    ("lightblue", 0xadd8e6),
    ("lightgreen", 0x90ee90),
    ("darkgreen", 0x006400),
    ("darkblue", 0x00008b),
    ("darkred", 0x8b0000),
    ("indigo", 0x4b0082),
    ("violet", 0xee82ee),
];
fn color(s: &str) -> Option<i32> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(hex) = s.strip_prefix('#') {
        let v = i32::from_str_radix(hex, 16).ok()?;
        return match hex.len() {
            6 => Some(v),
            3 => Some((v >> 8) * 0x110000 + (v >> 4 & 15) * 0x1100 + (v & 15) * 0x11),
            _ => None,
        };
    }
    if let Some(inner) = s.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let v: Vec<i32> = inner
            .split(',')
            .map(|p| p.trim().parse::<f64>().map(|n| n.clamp(0.0, 255.0) as i32))
            .collect::<Result<_, _>>()
            .ok()?;
        return (v.len() == 3).then(|| v[0] << 16 | v[1] << 8 | v[2]);
    }
    COLORS.iter().find(|(n, _)| *n == s).map(|(_, c)| *c)
}

/// Arguments of one native call, checked with messages that name them.
struct Args<'a> {
    index: usize,
    values: &'a [Value],
    line: u32,
}
impl Args<'_> {
    fn bad<T>(&self, i: usize, want: &str) -> Res<T> {
        let n = &NATIVES[self.index];
        let name = n.params.split(", ").nth(i).unwrap_or("argument");
        let got = match self.values.get(i) {
            None => "missing".to_owned(),
            Some(Num(v)) => number(*v),
            Some(Str(s)) => format!("{s:?}"),
            Some(v) => v.kind().to_owned(),
        };
        fault(
            self.line,
            format!(
                "{}({}): {} must be {want}, but it is {got}.",
                n.name,
                n.params,
                name.trim_end_matches('?')
            ),
        )
    }
    fn has(&self, i: usize) -> bool {
        !matches!(self.values.get(i), None | Some(Undefined))
    }
    fn num(&self, i: usize) -> Res<f64> {
        match self.values.get(i) {
            Some(Num(n)) if !n.is_nan() => Ok(*n),
            Some(Str(s)) if !s.is_empty() && !parse_number(s).is_nan() => Ok(parse_number(s)),
            Some(Bool(b)) => Ok(f64::from(u8::from(*b))),
            _ => self.bad(i, "a number"),
        }
    }
    fn int(&self, i: usize) -> Res<i32> {
        Ok(self.num(i)?.floor().clamp(-32768.0, 32767.0) as i32)
    }
    fn rect(&self, i: usize) -> Res<[i32; 4]> {
        Ok([
            self.int(i)?,
            self.int(i + 1)?,
            self.int(i + 2)?,
            self.int(i + 3)?,
        ])
    }
    fn text(&self, i: usize) -> Rc<str> {
        self.values.get(i).map_or_else(|| "".into(), Value::text)
    }
    fn color(&self, i: usize) -> Res<i32> {
        match self.values.get(i) {
            Some(Num(n)) if !n.is_nan() => Ok(*n as i32 & 0xffffff),
            Some(Str(s)) => match color(s) {
                Some(c) => Ok(c),
                None => self.bad(i, "a color such as \"red\", \"silver\" or \"#ff8800\""),
            },
            _ => self.bad(i, "a color"),
        }
    }
    fn font(&self, i: usize) -> Res<i32> {
        let size = if self.has(i) { self.num(i)? } else { 16.0 };
        Ok(match size {
            ..14.0 => 1,
            ..19.0 => 0,
            ..25.0 => 9,
            _ => 10,
        })
    }
    fn items(&self, i: usize) -> Res<Vec<Value>> {
        match self.values.get(i) {
            Some(List(l)) => Ok(l.borrow().clone()),
            _ => self.bad(i, "a list"),
        }
    }
}

struct Hot {
    rect: [i32; 4],
    id: Value,
}

pub struct Machine<S> {
    pub screen: S,
    program: Rc<Program>,
    globals: Vec<Value>,
    root: Rc<Env>,
    steps: u32,
    calls: usize,
    painting: bool,
    size: (i32, i32),
    hot: Vec<Hot>,
    /// Rectangle and id of the button being held down.
    held: Option<([i32; 4], Value)>,
    down: bool,
    timer: Option<i32>,
    menus: Vec<(String, Vec<String>)>,
}

impl<S: Screen> Machine<S> {
    pub fn new(program: Program, screen: S) -> Self {
        Self {
            screen,
            globals: vec![Undefined; program.globals],
            program: Rc::new(program),
            root: Rc::new(Env {
                vars: RefCell::default(),
                up: None,
            }),
            steps: 0,
            calls: 0,
            painting: false,
            size: (0, 0),
            hot: vec![],
            held: None,
            down: false,
            timer: None,
            menus: vec![],
        }
    }

    // Events.

    /// Run the top level of the script.
    pub fn start(&mut self) -> Res<()> {
        self.steps = 0;
        let program = self.program.clone();
        let root = self.root.clone();
        for s in &program.body {
            self.exec(s, &root)?;
        }
        if self.timer.is_none() && self.handles("onTick") {
            self.screen.timer(100);
        }
        Ok(())
    }
    pub fn handles(&self, name: &str) -> bool {
        self.program.handlers.iter().any(|(n, _)| *n == name)
    }
    fn send(&mut self, name: &str, args: Vec<Value>) -> Res<()> {
        self.steps = 0;
        self.calls = 0;
        let slot = self.program.handlers.iter().find(|(n, _)| *n == name);
        let Some(&(_, slot)) = slot else {
            return Ok(());
        };
        let f = self.globals[slot].clone();
        self.call(&f, args, 1, name)?;
        Ok(())
    }
    pub fn resize(&mut self, w: i32, h: i32) {
        self.size = (w, h);
    }
    pub fn draw(&mut self, w: i32, h: i32) -> Res<()> {
        self.size = (w, h);
        self.hot.clear();
        self.painting = true;
        let r = self.send("draw", vec![Num(w.into()), Num(h.into())]);
        self.painting = false;
        r
    }
    fn point(x: i32, y: i32) -> Vec<Value> {
        vec![Num(x.into()), Num(y.into())]
    }
    pub fn mouse_down(&mut self, x: i32, y: i32, button: i32) -> Res<()> {
        self.down = true;
        self.held = None;
        if button == 0
            && let Some(hot) = self.hot.iter().rev().find(|h| inside(h.rect, x, y))
        {
            self.held = Some((hot.rect, hot.id.clone()));
            return Ok(());
        }
        let mut args = Self::point(x, y);
        args.push(string(
            ["left", "right", "middle"][button.clamp(0, 2) as usize],
        ));
        self.send("onClick", args)
    }
    pub fn mouse_up(&mut self, x: i32, y: i32) -> Res<()> {
        self.down = false;
        match self.held.take() {
            Some((r, id)) if inside(r, x, y) => self.send("onPress", vec![id]),
            Some(_) => Ok(()),
            None => self.send("onRelease", Self::point(x, y)),
        }
    }
    /// Returns true when a handler ran.
    pub fn mouse_move(&mut self, x: i32, y: i32) -> Res<bool> {
        let mut ran = false;
        if self.down && self.held.is_none() && self.handles("onDrag") {
            self.send("onDrag", Self::point(x, y))?;
            ran = true;
        }
        if self.handles("onMove") {
            self.send("onMove", Self::point(x, y))?;
            ran = true;
        }
        Ok(ran)
    }
    pub fn key(&mut self, name: &str) -> Res<()> {
        self.send("onKey", vec![string(name)])
    }
    pub fn tick(&mut self, ms: i32) -> Res<()> {
        self.send("onTick", vec![Num(ms.into())])
    }
    /// A menu item, numbered from 1 across all menus.
    pub fn command(&mut self, id: i32) -> Res<()> {
        let item = self
            .menus
            .iter()
            .flat_map(|(_, items)| items)
            .nth(id as usize - 1)
            .cloned();
        match item {
            Some(item) => self.send("onPress", vec![string(item)]),
            None => Ok(()),
        }
    }

    // Statements.

    fn check(&mut self, line: u32) -> Res<()> {
        self.steps += 1;
        if self.steps > STEPS {
            return Self::tired(line);
        }
        Ok(())
    }
    #[inline(never)]
    fn tired(line: u32) -> Res<()> {
        fault(
            line,
            "This ran for too long. A loop never ends, or one event does too much work.",
        )
    }

    fn block(&mut self, body: &[Stmt], env: &Rc<Env>) -> Res<Flow> {
        for s in body {
            match self.exec(s, env)? {
                Flow::Next => {}
                other => return Ok(other),
            }
        }
        Ok(Flow::Next)
    }

    fn store(&mut self, place: Place, v: Value, env: &Rc<Env>) {
        match place {
            Place::Global(slot) => self.globals[slot] = v,
            Place::Local(slot) => env.vars.borrow_mut()[slot] = v,
            Place::Unset => {}
        }
    }
    #[inline(never)]
    fn bind(&mut self, p: &Pattern, v: Value, env: &Rc<Env>, line: u32) -> Res<()> {
        match p {
            Pattern::Name(var) => self.store(var.place, v, env),
            Pattern::List(vars) => {
                let items = match &v {
                    List(l) => l.borrow().clone(),
                    other => {
                        return fault(line, format!("Cannot unpack {} as a list.", other.kind()));
                    }
                };
                for (i, var) in vars.iter().enumerate() {
                    if let Some(var) = var {
                        let v = items.get(i).cloned().unwrap_or(Undefined);
                        self.store(var.place, v, env);
                    }
                }
            }
            Pattern::Object(vars) => {
                for (key, var) in vars {
                    let v = self.get(&v, key, line, "this value")?;
                    self.store(var.place, v, env);
                }
            }
        }
        Ok(())
    }

    /// Run a loop body once. True means leave the loop with this flow.
    fn once(&mut self, body: &Stmt, env: &Rc<Env>) -> Res<Option<Flow>> {
        self.check(body.line)?;
        Ok(match self.exec(body, env)? {
            Flow::Next | Flow::Continue => None,
            Flow::Break => Some(Flow::Next),
            r @ Flow::Return(_) => Some(r),
        })
    }
    #[inline(never)]
    fn fresh(&self, f: &Fresh, env: &Rc<Env>) -> Rc<Env> {
        if !f.on {
            return env.clone();
        }
        let mut vars = vec![Undefined; f.size];
        for (from, to) in &f.copies {
            vars[*to] = match from {
                Place::Global(i) => self.globals[*i].clone(),
                Place::Local(i) => env.vars.borrow()[*i].clone(),
                Place::Unset => Undefined,
            };
        }
        Rc::new(Env {
            vars: RefCell::new(vars),
            up: Some(env.clone()),
        })
    }
    #[inline(never)]
    fn round(&mut self, body: &Stmt, f: &Fresh, env: &Rc<Env>) -> Res<Option<Flow>> {
        if !f.on {
            return self.once(body, env);
        }
        self.round_fresh(body, f, env)
    }
    #[inline(never)]
    fn round_fresh(&mut self, body: &Stmt, f: &Fresh, env: &Rc<Env>) -> Res<Option<Flow>> {
        let inner = self.fresh(f, env);
        let r = self.once(body, &inner)?;
        for (from, to) in &f.copies {
            let v = inner.vars.borrow()[*to].clone();
            self.store(*from, v, env);
        }
        Ok(r)
    }

    fn exec(&mut self, s: &Stmt, env: &Rc<Env>) -> Res<Flow> {
        match &s.st {
            St::Expr(e) => {
                self.eval(e, env)?;
            }
            St::If(..) => return self.branch(s, env),
            St::Block(body) => return self.block(body, env),
            St::Return(e) => {
                return Ok(Flow::Return(match e {
                    Some(e) => self.eval(e, env)?,
                    None => Undefined,
                }));
            }
            St::Break => return Ok(Flow::Break),
            St::Continue => return Ok(Flow::Continue),
            St::Let(..) | St::Fun(..) => return self.define(s, env),
            St::ForEach(..) | St::Switch(..) => return self.pick(s, env),
            _ => return self.repeat(s, env),
        }
        Ok(Flow::Next)
    }
    #[inline(never)]
    fn branch(&mut self, s: &Stmt, env: &Rc<Env>) -> Res<Flow> {
        if let St::If(cond, yes, no) = &s.st {
            if self.eval(cond, env)?.truthy() {
                return self.exec(yes, env);
            } else if let Some(no) = no {
                return self.exec(no, env);
            }
        }
        Ok(Flow::Next)
    }
    #[inline(never)]
    fn define(&mut self, s: &Stmt, env: &Rc<Env>) -> Res<Flow> {
        match &s.st {
            St::Let(_, items) => {
                for (p, e) in items {
                    let v = match e {
                        Some(e) => self.eval(e, env)?,
                        None => Undefined,
                    };
                    self.bind(p, v, env, s.line)?;
                }
            }
            St::Fun(v, f) => {
                let f = Fun(Rc::new(Closure {
                    func: f.clone(),
                    env: env.clone(),
                }));
                self.store(v.place, f, env);
            }
            _ => {}
        }
        Ok(Flow::Next)
    }
    #[inline(never)]
    fn repeat(&mut self, s: &Stmt, env: &Rc<Env>) -> Res<Flow> {
        match &s.st {
            St::While(cond, body, f) => {
                while self.eval(cond, env)?.truthy() {
                    if let Some(flow) = self.round(body, f, env)? {
                        return Ok(flow);
                    }
                }
            }
            St::DoWhile(body, cond, f) => loop {
                if let Some(flow) = self.round(body, f, env)? {
                    return Ok(flow);
                }
                if !self.eval(cond, env)?.truthy() {
                    break;
                }
            },
            St::For {
                init,
                cond,
                step,
                body,
                fresh,
            } => {
                if let Some(init) = init {
                    self.exec(init, env)?;
                }
                loop {
                    if let Some(cond) = cond
                        && !self.eval(cond, env)?.truthy()
                    {
                        break;
                    }
                    if let Some(flow) = self.round(body, fresh, env)? {
                        return Ok(flow);
                    }
                    for e in step {
                        self.eval(e, env)?;
                    }
                }
            }
            _ => {}
        }
        Ok(Flow::Next)
    }
    #[inline(never)]
    fn pick(&mut self, s: &Stmt, env: &Rc<Env>) -> Res<Flow> {
        match &s.st {
            St::ForEach(p, keys, e, body, f) => {
                let v = self.eval(e, env)?;
                let items = match (&v, keys) {
                    (List(l), false) => l.borrow().clone(),
                    (Str(s), false) => chars(s),
                    (List(l), true) => (0..l.borrow().len())
                        .map(|i| string(i.to_string()))
                        .collect(),
                    (Object(o), true) => o.borrow().iter().map(|(k, _)| Str(k.clone())).collect(),
                    _ => {
                        return fault(
                            s.line,
                            format!(
                                "for ... of needs a list, but {} is {}.",
                                describe(e),
                                v.kind()
                            ),
                        );
                    }
                };
                for item in items {
                    let inner = self.fresh(f, env);
                    self.bind(p, item, &inner, s.line)?;
                    if let Some(flow) = self.once(body, &inner)? {
                        return Ok(flow);
                    }
                }
            }
            St::Switch(e, cases) => {
                let v = self.eval(e, env)?;
                let mut start = None;
                for (i, (test, _)) in cases.iter().enumerate() {
                    if let Some(test) = test
                        && self.eval(test, env)?.same(&v)
                    {
                        start = Some(i);
                        break;
                    }
                }
                let start = start.or_else(|| cases.iter().position(|(t, _)| t.is_none()));
                for (_, body) in cases.iter().skip(start.unwrap_or(cases.len())) {
                    match self.block(body, env)? {
                        Flow::Next => {}
                        Flow::Break => break,
                        other => return Ok(other),
                    }
                }
            }
            _ => {}
        }
        Ok(Flow::Next)
    }

    // Expressions.

    fn climb(env: &Rc<Env>, n: usize) -> &Rc<Env> {
        let mut env = env;
        for _ in 0..n {
            env = env.up.as_ref().unwrap();
        }
        env
    }

    fn num(&self, v: &Value, e: &Expr) -> Res<f64> {
        Ok(match v {
            Num(n) => *n,
            Bool(b) => f64::from(u8::from(*b)),
            Null => 0.0,
            Str(s) => parse_number(s),
            other => {
                return fault(
                    e.line,
                    format!(
                        "Arithmetic needs numbers, but {} is {}.",
                        describe(e),
                        other.kind()
                    ),
                );
            }
        })
    }

    #[inline(never)]
    fn binary(&self, op: Op, a: &Expr, b: &Expr, x: &Value, y: &Value) -> Res<Value> {
        if let (Num(x), Num(y)) = (x, y) {
            return Ok(Self::arithmetic(op, *x, *y));
        }
        Ok(match op {
            Op::Eq => Bool(x.same(y)),
            Op::Ne => Bool(!x.same(y)),
            Op::Add if matches!(x, Str(_) | List(_)) || matches!(y, Str(_) | List(_)) => {
                let (x, y) = (x.text(), y.text());
                if x.len() + y.len() > 1 << 20 {
                    return fault(a.line, "This string grew past one megabyte.");
                }
                let mut s = String::with_capacity(x.len() + y.len());
                s.push_str(&x);
                s.push_str(&y);
                Str(s.into())
            }
            Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                let order = match (x, y) {
                    (Str(x), Str(y)) => Some(x.cmp(y)),
                    (Undefined | List(_) | Object(_), _) | (_, Undefined | List(_) | Object(_)) => {
                        None
                    }
                    _ => self.num(x, a)?.partial_cmp(&self.num(y, b)?),
                };
                Bool(order.is_some_and(|o| match op {
                    Op::Lt => o == Ordering::Less,
                    Op::Le => o != Ordering::Greater,
                    Op::Gt => o == Ordering::Greater,
                    _ => o != Ordering::Less,
                }))
            }
            Op::In => match y {
                Object(o) => {
                    let k = x.text();
                    Bool(o.borrow().iter().any(|(n, _)| *n == k))
                }
                _ => {
                    return fault(
                        b.line,
                        format!(
                            "`in` needs an object after it, but {} is {}.",
                            describe(b),
                            y.kind()
                        ),
                    );
                }
            },
            _ => Self::arithmetic(op, self.num(x, a)?, self.num(y, b)?),
        })
    }
    #[inline(never)]
    fn arithmetic(op: Op, x: f64, y: f64) -> Value {
        match op {
            Op::Add => Num(x + y),
            Op::Sub => Num(x - y),
            Op::Mul => Num(x * y),
            Op::Div => Num(x / y),
            Op::Lt => Bool(x < y),
            Op::Le => Bool(x <= y),
            Op::Gt => Bool(x > y),
            Op::Ge => Bool(x >= y),
            Op::Eq => Bool(x == y),
            Op::Ne => Bool(x != y),
            Op::In => Bool(false),
            _ => Self::bits(op, x, y),
        }
    }
    #[inline(never)]
    fn bits(op: Op, x: f64, y: f64) -> Value {
        if op == Op::Rem {
            // The usual case, wrapping a small whole number.
            let whole = |n: f64| (0.0..1e9).contains(&n) && n == f64::from(n as u32);
            return Num(if whole(x) && whole(y) && y > 0.0 {
                f64::from(x as u32 % y as u32)
            } else {
                x % y
            });
        }
        if op == Op::Pow {
            return Num(x.powf(y));
        }
        let (x, y) = (int32(x), int32(y));
        Num(match op {
            Op::BitAnd => x & y,
            Op::BitOr => x | y,
            Op::BitXor => x ^ y,
            Op::Shl => x.wrapping_shl(y as u32),
            Op::Shr => x.wrapping_shr(y as u32),
            _ => return Num((x as u32).wrapping_shr(y as u32).into()),
        }
        .into())
    }

    #[inline(never)]
    fn get(&self, v: &Value, key: &str, line: u32, name: &str) -> Res<Value> {
        Ok(match v {
            Object(o) => o
                .borrow()
                .iter()
                .find(|(k, _)| &**k == key)
                .map_or(Undefined, |(_, v)| v.clone()),
            List(l) if key == "length" => Num(l.borrow().len() as f64),
            Str(s) if key == "length" => Num(s.chars().count() as f64),
            Undefined | Null => {
                return fault(
                    line,
                    format!("Cannot read `{key}` because {name} is {}.", v.kind()),
                );
            }
            _ => Undefined,
        })
    }
    #[inline(never)]
    fn index(&self, v: &Value, i: &Value, line: u32, name: &str) -> Res<Value> {
        match (v, i) {
            (List(l), Num(n)) => Ok(position(*n)
                .and_then(|i| l.borrow().get(i).cloned())
                .unwrap_or(Undefined)),
            (Str(s), Num(n)) => Ok(position(*n)
                .and_then(|i| s.chars().nth(i))
                .map_or(Undefined, |c| string(c.encode_utf8(&mut [0; 4])))),
            (List(l), Str(s)) if &**s != "length" => Ok(s
                .parse()
                .ok()
                .and_then(|i: usize| l.borrow().get(i).cloned())
                .unwrap_or(Undefined)),
            _ => self.get(v, &i.text(), line, name),
        }
    }

    #[inline(never)]
    fn assign(&mut self, target: &Expr, v: Value, env: &Rc<Env>) -> Res<()> {
        match &target.ex {
            Ex::Local(n, slot, _) => Self::climb(env, *n).vars.borrow_mut()[*slot] = v,
            Ex::Global(slot, _) => self.globals[*slot] = v,
            Ex::Member(o, k, _) => {
                let to = self.eval(o, env)?;
                self.put(&to, Str(k.clone()), v, target.line, o)?;
            }
            Ex::Index(o, i, _) => {
                let to = self.eval(o, env)?;
                let i = self.eval(i, env)?;
                self.put(&to, i, v, target.line, o)?;
            }
            _ => {}
        }
        Ok(())
    }
    #[inline(never)]
    fn put(&mut self, to: &Value, key: Value, v: Value, line: u32, name: &Expr) -> Res<()> {
        match (to, &key) {
            (Object(o), _) => {
                let key = key.text();
                let mut o = o.borrow_mut();
                self.steps += 4 + o.len() as u32 / 8;
                match o.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, slot)) => *slot = v,
                    None => o.push((key, v)),
                }
            }
            (List(l), Num(n)) => {
                let mut l = l.borrow_mut();
                match position(*n) {
                    Some(i) if i < LIST_LIMIT => {
                        if i >= l.len() {
                            l.resize(i + 1, Undefined);
                        }
                        l[i] = v;
                    }
                    _ => {
                        return fault(
                            line,
                            format!(
                                "{}[{}] is not a position in a list.",
                                describe(name),
                                number(*n)
                            ),
                        );
                    }
                }
            }
            (List(l), Str(s)) if &**s == "length" => {
                let n = self.num(&v, name)?;
                l.borrow_mut().truncate(position(n).unwrap_or(0));
            }
            _ => {
                return fault(
                    line,
                    format!(
                        "Cannot set `{}` because {} is {}.",
                        key.text(),
                        describe(name),
                        to.kind()
                    ),
                );
            }
        }
        Ok(())
    }

    // The sandbox charges every call for the whole frame of the function, so
    // one function with all the cases makes even `1` expensive. The common
    // cases stay here and the rest are split by the room they need.
    fn eval(&mut self, e: &Expr, env: &Rc<Env>) -> Res<Value> {
        self.check(e.line)?;
        match &e.ex {
            Ex::Num(n) => Ok(Num(*n)),
            Ex::Local(..) | Ex::Global(..) => Ok(self.load(e, env)),
            Ex::Binary(..) => self.operate(e, env),
            Ex::Logic(..) | Ex::Cond(..) | Ex::Unary(..) => self.decide(e, env),
            Ex::Assign(target, v) => self.set(target, v, env),
            Ex::Update(target, change, prefix) => self.update(target, *change, *prefix, env),
            Ex::AssignOp(..) | Ex::AssignLogic(..) | Ex::Delete(_) => self.change(e, env),
            Ex::Member(..) | Ex::Index(..) => self.look(e, env),
            Ex::Call(..) => self.invoke(e, env),
            _ => self.build(e, env),
        }
    }
    #[inline(never)]
    fn load(&self, e: &Expr, env: &Rc<Env>) -> Value {
        match &e.ex {
            Ex::Local(n, slot, _) => Self::climb(env, *n).vars.borrow()[*slot].copy(),
            Ex::Global(slot, _) => self.globals[*slot].copy(),
            _ => Undefined,
        }
    }
    #[inline(never)]
    fn set(&mut self, target: &Expr, v: &Expr, env: &Rc<Env>) -> Res<Value> {
        let v = self.eval(v, env)?;
        self.assign(target, v.copy(), env)?;
        Ok(v)
    }
    #[inline(never)]
    fn update(&mut self, target: &Expr, by: f64, first: bool, env: &Rc<Env>) -> Res<Value> {
        let old = match self.eval(target, env)? {
            Num(n) => n,
            other => self.num(&other, target)?,
        };
        self.assign(target, Num(old + by), env)?;
        Ok(Num(if first { old + by } else { old }))
    }
    #[inline(never)]
    fn operate(&mut self, e: &Expr, env: &Rc<Env>) -> Res<Value> {
        Ok(match &e.ex {
            Ex::Binary(op, a, b) => {
                let x = self.eval(a, env)?;
                let y = self.eval(b, env)?;
                if let (Num(x), Num(y)) = (&x, &y) {
                    return Ok(Self::arithmetic(*op, *x, *y));
                }
                self.steps += 30;
                self.binary(*op, a, b, &x, &y)?
            }
            _ => Undefined,
        })
    }
    #[inline(never)]
    fn decide(&mut self, e: &Expr, env: &Rc<Env>) -> Res<Value> {
        Ok(match &e.ex {
            Ex::Logic(logic, a, b) => {
                let v = self.eval(a, env)?;
                if short(*logic, &v) {
                    v
                } else {
                    self.eval(b, env)?
                }
            }
            Ex::Cond(c, a, b) => {
                let which = if self.eval(c, env)?.truthy() { a } else { b };
                self.eval(which, env)?
            }
            Ex::Unary(op, a) => {
                let v = self.eval(a, env)?;
                match op {
                    Unary::Not => Bool(!v.truthy()),
                    Unary::Neg => Num(-self.num(&v, a)?),
                    Unary::Plus => Num(self.num(&v, a)?),
                    Unary::BitNot => Num((!int32(self.num(&v, a)?)).into()),
                    Unary::TypeOf => string(match v {
                        Undefined => "undefined",
                        Bool(_) => "boolean",
                        Num(_) => "number",
                        Str(_) => "string",
                        Fun(_) | Native(_) => "function",
                        _ => "object",
                    }),
                }
            }
            _ => Undefined,
        })
    }
    #[inline(never)]
    fn change(&mut self, e: &Expr, env: &Rc<Env>) -> Res<Value> {
        Ok(match &e.ex {
            Ex::AssignOp(op, target, v) => {
                let old = self.eval(target, env)?;
                let new = self.eval(v, env)?;
                self.steps += 10;
                let v = self.binary(*op, target, v, &old, &new)?;
                self.assign(target, v.clone(), env)?;
                v
            }
            Ex::AssignLogic(logic, target, v) => {
                let old = self.eval(target, env)?;
                if short(*logic, &old) {
                    old
                } else {
                    let v = self.eval(v, env)?;
                    self.assign(target, v.clone(), env)?;
                    v
                }
            }
            Ex::Delete(target) => {
                let (o, key) = match &target.ex {
                    Ex::Member(o, k, _) => (self.eval(o, env)?, Str(k.clone())),
                    Ex::Index(o, i, _) => (self.eval(o, env)?, self.eval(i, env)?),
                    _ => return Ok(Bool(false)),
                };
                if let Object(o) = &o {
                    let key = key.text();
                    o.borrow_mut().retain(|(k, _)| *k != key);
                }
                Bool(true)
            }
            _ => Undefined,
        })
    }
    #[inline(never)]
    fn look(&mut self, e: &Expr, env: &Rc<Env>) -> Res<Value> {
        Ok(match &e.ex {
            Ex::Member(o, k, optional) => {
                let v = self.eval(o, env)?;
                if *optional && matches!(v, Undefined | Null) {
                    return Ok(Undefined);
                }
                match &v {
                    Undefined | Null => self.get(&v, k, e.line, &describe(o))?,
                    _ => self.get(&v, k, e.line, "")?,
                }
            }
            Ex::Index(o, i, optional) => {
                let v = self.eval(o, env)?;
                if *optional && matches!(v, Undefined | Null) {
                    return Ok(Undefined);
                }
                let i = self.eval(i, env)?;
                if let (List(l), Num(n)) = (&v, &i)
                    && *n >= 0.0
                    && let Some(v) = l.borrow().get(*n as usize)
                    && *n == (*n as usize) as f64
                {
                    return Ok(v.copy());
                }
                match &v {
                    Undefined | Null => self.index(&v, &i, e.line, &describe(o))?,
                    _ => self.index(&v, &i, e.line, "")?,
                }
            }
            _ => Undefined,
        })
    }
    #[inline(never)]
    fn build(&mut self, e: &Expr, env: &Rc<Env>) -> Res<Value> {
        self.steps += 3;
        Ok(match &e.ex {
            Ex::Str(s) => Str(s.clone()),
            Ex::Bool(b) => Bool(*b),
            Ex::Null => Null,
            Ex::Undefined | Ex::Name(_) => Undefined,
            Ex::Native(i) => match NATIVES[*i].id {
                N::Width => Num(self.size.0.into()),
                N::Height => Num(self.size.1.into()),
                _ => Native(*i),
            },
            Ex::Template(parts) => {
                let mut s = String::new();
                for p in parts {
                    self.steps += 40;
                    self.eval(p, env)?.show(&mut s, 0);
                }
                Str(s.into())
            }
            Ex::List(items) => list(self.items(items, env)?),
            Ex::Object(items) => {
                let mut o: Object = Vec::with_capacity(items.len());
                let mut set = |k: Rc<str>, v| match o.iter_mut().find(|(n, _)| *n == k) {
                    Some((_, slot)) => *slot = v,
                    None => o.push((k, v)),
                };
                for (k, v) in items {
                    match k {
                        Some(k) => {
                            let k = self.eval(k, env)?.text();
                            set(k, self.eval(v, env)?);
                        }
                        None => {
                            if let Object(from) = self.eval(v, env)? {
                                for (k, v) in from.borrow().iter() {
                                    set(k.clone(), v.clone());
                                }
                            }
                        }
                    }
                }
                Object(Rc::new(RefCell::new(o)))
            }
            Ex::Fun(f) => Fun(Rc::new(Closure {
                func: f.clone(),
                env: env.clone(),
            })),
            _ => Undefined,
        })
    }
    #[inline(never)]
    fn invoke(&mut self, e: &Expr, env: &Rc<Env>) -> Res<Value> {
        Ok(match &e.ex {
            Ex::Call(f, args, optional) => {
                if let Ex::Member(o, name, soft) = &f.ex {
                    let to = self.eval(o, env)?;
                    if (*soft || *optional) && matches!(to, Undefined | Null) {
                        return Ok(Undefined);
                    }
                    if let Object(_) = &to {
                        let own = self.get(&to, name, e.line, "")?;
                        if matches!(own, Undefined) && *optional {
                            return Ok(Undefined);
                        }
                        let args = self.items(args, env)?;
                        let name = self.callee(&own, f);
                        return self.call(&own, args, e.line, &name);
                    }
                    let args = self.items(args, env)?;
                    return self.method(&to, name, args, e.line, o);
                }
                let v = self.eval(f, env)?;
                if *optional && matches!(v, Undefined | Null) {
                    return Ok(Undefined);
                }
                let args = self.items(args, env)?;
                let name = self.callee(&v, f);
                self.call(&v, args, e.line, &name)?
            }
            _ => Undefined,
        })
    }
    /// The name of a function for messages, worked out only when needed.
    fn callee(&self, f: &Value, e: &Expr) -> String {
        if matches!(f, Fun(_) | Native(_)) && self.calls < CALLS {
            return String::new();
        }
        describe(e)
    }

    #[inline(never)]
    fn items(&mut self, items: &[Item], env: &Rc<Env>) -> Res<Vec<Value>> {
        let mut out = Vec::with_capacity(items.len());
        for (spread, e) in items {
            let v = self.eval(e, env)?;
            if !spread {
                out.push(v);
                continue;
            }
            match &v {
                List(l) => out.extend(l.borrow().iter().cloned()),
                Str(s) => out.extend(chars(s)),
                _ => {
                    return fault(
                        e.line,
                        format!("... needs a list, but {} is {}.", describe(e), v.kind()),
                    );
                }
            }
        }
        Ok(out)
    }

    #[inline(never)]
    pub fn call(&mut self, f: &Value, mut args: Vec<Value>, line: u32, name: &str) -> Res<Value> {
        let f = match f {
            Fun(f) => f.clone(),
            Native(i) => return self.native(*i, &args, line),
            other => {
                return fault(
                    line,
                    format!(
                        "Cannot call {name}(...) because {name} is {}.",
                        other.kind()
                    ),
                );
            }
        };
        // Models like to call draw at the end of an event. The window repaints
        // after every event, so there is nothing left to do.
        if !self.painting && f.func.name == "draw" {
            return Ok(Undefined);
        }
        self.steps += 10;
        self.check(line)?;
        if self.calls >= CALLS {
            return fault(
                line,
                format!("{name} calls itself too many times. Use a loop."),
            );
        }
        self.calls += 1;
        let func = &f.func;
        let count = func.params.len();
        let extra = if args.len() > count {
            args.split_off(count)
        } else {
            vec![]
        };
        args.resize(func.size.max(count), Undefined);
        if func.rest.is_some() {
            args[count] = list(extra);
        }
        let env = Rc::new(Env {
            vars: RefCell::new(args),
            up: Some(f.env.clone()),
        });
        if !func.plain {
            self.unpack(func, &env, line)?;
        }
        let flow = self.block(&func.body, &env)?;
        self.calls -= 1;
        if Rc::strong_count(&env) > 1 {
            Self::release(&env);
        }
        Ok(match flow {
            Flow::Return(v) => v,
            _ => Undefined,
        })
    }

    /// Fill in defaults and take apart `{x, y}` and `[a, b]` parameters.
    #[inline(never)]
    fn unpack(&mut self, func: &Func, env: &Rc<Env>, line: u32) -> Res<()> {
        for (i, (p, default)) in func.params.iter().enumerate() {
            if let Some(e) = default
                && matches!(env.vars.borrow()[i], Undefined)
            {
                let v = self.eval(e, env)?;
                env.vars.borrow_mut()[i] = v;
            }
            if !matches!(p, Pattern::Name(_)) {
                let v = env.vars.borrow()[i].clone();
                self.bind(p, v, env, line)?;
            }
        }
        Ok(())
    }
    /// A function kept in its own environment is a cycle. When nothing else
    /// holds either one, clear it so long games do not leak.
    #[inline(never)]
    fn release(env: &Rc<Env>) {
        let own = env
            .vars
            .borrow()
            .iter()
            .filter(|v| matches!(v, Fun(f) if Rc::strong_count(f) == 1 && Rc::ptr_eq(&f.env, env)))
            .count();
        if Rc::strong_count(env) == own + 1 {
            let vars = std::mem::take(&mut *env.vars.borrow_mut());
            drop(vars);
        }
    }

    // Methods of lists, strings and numbers.

    #[inline(never)]
    fn method(
        &mut self,
        to: &Value,
        name: &str,
        args: Vec<Value>,
        line: u32,
        target: &Expr,
    ) -> Res<Value> {
        self.steps += 16;
        let r = match to {
            List(l) if name == "push" => self.push(l, args, line).map(Some)?,
            List(l) => self.list_method(l, name, &args, line)?,
            Str(s) => self.string_method(s, name, &args, line)?,
            Num(n) => match name {
                "toFixed" => {
                    let digits = args.first().map_or(Ok(0.0), |v| self.num(v, target))?;
                    Some(string(format!("{n:.*}", digits.clamp(0.0, 20.0) as usize)))
                }
                "toString" => Some(match args.first() {
                    Some(Num(radix)) if *radix != 10.0 => {
                        let radix = (*radix as u32).clamp(2, 36);
                        let mut v = n.abs() as u64;
                        let mut s = vec![];
                        loop {
                            s.push(char::from_digit((v % u64::from(radix)) as u32, radix).unwrap());
                            v /= u64::from(radix);
                            if v == 0 {
                                break;
                            }
                        }
                        if *n < 0.0 {
                            s.push('-');
                        }
                        string(s.iter().rev().collect::<String>())
                    }
                    _ => string(number(*n)),
                }),
                "toLocaleString" => Some(string(number(*n))),
                _ => None,
            },
            Undefined | Null => {
                return fault(
                    line,
                    format!(
                        "Cannot call {name}() because {} is {}.",
                        describe(target),
                        to.kind()
                    ),
                );
            }
            _ if name == "toString" => Some(Str(to.text())),
            _ => None,
        };
        match r {
            Some(v) => Ok(v),
            None => fault(line, format!("{} has no function {name}().", to.kind())),
        }
    }

    #[inline(never)]
    fn push(&mut self, l: &Rc<RefCell<Vec<Value>>>, args: Vec<Value>, line: u32) -> Res<Value> {
        let len = l.borrow().len() + args.len();
        self.steps = self.steps.saturating_add(args.len() as u32 / 8);
        if len > LIST_LIMIT {
            return fault(line, format!("This list grew past {LIST_LIMIT} items."));
        }
        l.borrow_mut().extend(args);
        Ok(Num(len as f64))
    }
    fn whole(&self, args: &[Value], i: usize, default: i64) -> i64 {
        match args.get(i) {
            Some(Num(n)) if n.is_nan() => 0,
            Some(Num(n)) => *n as i64,
            _ => default,
        }
    }

    #[inline(never)]
    fn list_method(
        &mut self,
        l: &Rc<RefCell<Vec<Value>>>,
        name: &str,
        args: &[Value],
        line: u32,
    ) -> Res<Option<Value>> {
        let first = || args.first().cloned().unwrap_or(Undefined);
        let len = l.borrow().len();
        // Copying and scanning a list costs in proportion to its length.
        self.steps = self.steps.saturating_add(len as u32 / 8);
        self.check(line)?;
        // The callback forms work on a copy, so the callback may change the
        // list it is walking.
        macro_rules! each {
            (|$v:ident, $i:ident, $r:ident| $body:expr) => {{
                let items = l.borrow().clone();
                for ($i, $v) in items.into_iter().enumerate() {
                    let $r = self.call(
                        &first(),
                        vec![$v.clone(), Num($i as f64)],
                        line,
                        "this function",
                    )?;
                    $body
                }
            }};
        }
        let at = |i: i64| if i < 0 { (len as i64 + i).max(0) } else { i.min(len as i64) } as usize;
        Ok(Some(match name {
            "pop" => l.borrow_mut().pop().unwrap_or(Undefined),
            "shift" if len == 0 => Undefined,
            "shift" => l.borrow_mut().remove(0),
            "unshift" => {
                if len + args.len() > LIST_LIMIT {
                    return fault(line, format!("This list grew past {LIST_LIMIT} items."));
                }
                l.borrow_mut().splice(0..0, args.iter().cloned());
                Num((len + args.len()) as f64)
            }
            "splice" => {
                let from = at(self.whole(args, 0, 0));
                let n = self
                    .whole(args, 1, len as i64)
                    .clamp(0, (len - from) as i64) as usize;
                let new = args.get(2..).unwrap_or_default().iter().cloned();
                list(l.borrow_mut().splice(from..from + n, new).collect())
            }
            "entries" => list(
                (l.borrow().iter().enumerate())
                    .map(|(i, v)| list(vec![Num(i as f64), v.clone()]))
                    .collect(),
            ),
            "slice" => {
                let from = at(self.whole(args, 0, 0));
                let to = at(self.whole(args, 1, len as i64));
                list(l.borrow()[from..to.max(from)].to_vec())
            }
            "concat" => {
                let mut out = l.borrow().clone();
                for a in args {
                    match a {
                        List(o) => out.extend(o.borrow().iter().cloned()),
                        v => out.push(v.clone()),
                    }
                }
                if out.len() > LIST_LIMIT {
                    return fault(line, format!("This list grew past {LIST_LIMIT} items."));
                }
                list(out)
            }
            "join" => {
                let by = args.first().map_or_else(|| ",".into(), Value::text);
                let mut s = String::new();
                for (i, v) in l.borrow().iter().enumerate() {
                    if i > 0 {
                        s.push_str(&by);
                    }
                    if !matches!(v, Undefined | Null) {
                        v.show(&mut s, 0);
                    }
                }
                Str(s.into())
            }
            "reverse" => {
                l.borrow_mut().reverse();
                List(l.clone())
            }
            "indexOf" => {
                let v = first();
                Num(l
                    .borrow()
                    .iter()
                    .position(|x| x.same(&v))
                    .map_or(-1.0, |i| i as f64))
            }
            "includes" => {
                let v = first();
                Bool(l.borrow().iter().any(|x| x.same(&v)))
            }
            "at" => {
                let i = self.whole(args, 0, 0);
                let i = if i < 0 { len as i64 + i } else { i };
                usize::try_from(i)
                    .ok()
                    .and_then(|i| l.borrow().get(i).cloned())
                    .unwrap_or(Undefined)
            }
            "fill" => {
                let from = at(self.whole(args, 1, 0));
                let to = at(self.whole(args, 2, len as i64));
                l.borrow_mut()[from..to.max(from)].fill(first());
                List(l.clone())
            }
            "keys" => list((0..len).map(|i| Num(i as f64)).collect()),
            "flat" => {
                let mut out = vec![];
                for v in l.borrow().iter() {
                    match v {
                        List(o) => out.extend(o.borrow().iter().cloned()),
                        v => out.push(v.clone()),
                    }
                }
                list(out)
            }
            "forEach" => {
                each!(|v, i, r| drop(r));
                Undefined
            }
            "map" => {
                let mut out = Vec::with_capacity(len);
                each!(|v, i, r| out.push(r));
                list(out)
            }
            "flatMap" => {
                let mut out = vec![];
                each!(|v, i, r| match r {
                    List(o) => out.extend(o.borrow().iter().cloned()),
                    v => out.push(v),
                });
                list(out)
            }
            "filter" => {
                let mut out = vec![];
                each!(|v, i, r| if r.truthy() {
                    out.push(v)
                });
                list(out)
            }
            "find" => {
                each!(|v, i, r| if r.truthy() {
                    return Ok(Some(v));
                });
                Undefined
            }
            "findIndex" => {
                each!(|v, i, r| if r.truthy() {
                    return Ok(Some(Num(i as f64)));
                });
                Num(-1.0)
            }
            "some" => {
                each!(|v, i, r| if r.truthy() {
                    return Ok(Some(Bool(true)));
                });
                Bool(false)
            }
            "every" => {
                each!(|v, i, r| if !r.truthy() {
                    return Ok(Some(Bool(false)));
                });
                Bool(true)
            }
            "reduce" => {
                let mut items = l.borrow().clone().into_iter().enumerate();
                let mut acc = match args.get(1) {
                    Some(v) => v.clone(),
                    None => match items.next() {
                        Some((_, v)) => v,
                        None => {
                            return fault(line, "reduce() on an empty list needs a start value.");
                        }
                    },
                };
                for (i, v) in items {
                    acc =
                        self.call(&first(), vec![acc, v, Num(i as f64)], line, "this function")?;
                }
                acc
            }
            "sort" => {
                let items = l.borrow().clone();
                let sorted = self.sort(items, args.first(), line)?;
                *l.borrow_mut() = sorted;
                List(l.clone())
            }
            _ => return Ok(None),
        }))
    }

    /// Merge sort. A script's comparison may fail or contradict itself.
    #[inline(never)]
    fn sort(&mut self, mut items: Vec<Value>, f: Option<&Value>, line: u32) -> Res<Vec<Value>> {
        self.steps += 60;
        if items.len() < 2 {
            return Ok(items);
        }
        let right = items.split_off(items.len() / 2);
        let mut a = self.sort(items, f, line)?.into_iter().peekable();
        let mut b = self.sort(right, f, line)?.into_iter().peekable();
        let mut out = Vec::with_capacity(a.len() + b.len());
        while let (Some(x), Some(y)) = (a.peek(), b.peek()) {
            let swap = match f {
                Some(f) => {
                    let args = vec![x.clone(), y.clone()];
                    matches!(self.call(f, args, line, "this function")?, Num(n) if n > 0.0)
                }
                None => {
                    self.check(line)?;
                    x.text() > y.text()
                }
            };
            out.extend(if swap { b.next() } else { a.next() });
        }
        out.extend(a);
        out.extend(b);
        Ok(out)
    }

    #[inline(never)]
    fn string_method(
        &mut self,
        s: &Rc<str>,
        name: &str,
        args: &[Value],
        line: u32,
    ) -> Res<Option<Value>> {
        self.steps = self.steps.saturating_add(s.len() as u32 / 16);
        self.check(line)?;
        let arg = |i: usize| args.get(i).map_or_else(|| "".into(), Value::text);
        let len = s.chars().count();
        let at = |i: i64, back: bool| {
            if i < 0 {
                if back {
                    (len as i64 + i).max(0) as usize
                } else {
                    0
                }
            } else {
                (i as usize).min(len)
            }
        };
        let cut = |a: usize, b: usize| {
            string(
                s.chars()
                    .skip(a)
                    .take(b.saturating_sub(a))
                    .collect::<String>(),
            )
        };
        let pad = |start: bool| {
            let want = self.whole(args, 0, 0).clamp(0, 10_000) as usize;
            let by = if args.len() > 1 { arg(1) } else { " ".into() };
            let fill: String = by
                .chars()
                .cycle()
                .take(if by.is_empty() {
                    0
                } else {
                    want.saturating_sub(len)
                })
                .collect();
            string(if start {
                format!("{fill}{s}")
            } else {
                format!("{s}{fill}")
            })
        };
        Ok(Some(match name {
            "toString" => Str(s.clone()),
            "toUpperCase" => string(s.to_uppercase()),
            "toLowerCase" => string(s.to_lowercase()),
            "trim" => string(s.trim()),
            "charAt" => cut(
                at(self.whole(args, 0, 0), false),
                at(self.whole(args, 0, 0), false) + 1,
            ),
            "at" => {
                let i = at(self.whole(args, 0, 0), true);
                if i < len { cut(i, i + 1) } else { Undefined }
            }
            "charCodeAt" => position(self.whole(args, 0, 0) as f64)
                .and_then(|i| s.chars().nth(i))
                .map_or(Num(f64::NAN), |c| Num(f64::from(c as u32))),
            "slice" => cut(
                at(self.whole(args, 0, 0), true),
                at(self.whole(args, 1, len as i64), true),
            ),
            "substring" => {
                let a = at(self.whole(args, 0, 0), false);
                let b = at(self.whole(args, 1, len as i64), false);
                cut(a.min(b), a.max(b))
            }
            "indexOf" => Num(s
                .find(&*arg(0))
                .map_or(-1.0, |i| s[..i].chars().count() as f64)),
            "includes" => Bool(s.contains(&*arg(0))),
            "startsWith" => Bool(s.starts_with(&*arg(0))),
            "endsWith" => Bool(s.ends_with(&*arg(0))),
            "split" => list(match args.first() {
                None | Some(Undefined) => vec![Str(s.clone())],
                Some(by) if by.text().is_empty() => chars(s),
                Some(by) => s.split(&*by.text()).map(string).collect(),
            }),
            "replace" => string(s.replacen(&*arg(0), &arg(1), 1)),
            "replaceAll" => string(s.replace(&*arg(0), &arg(1))),
            "repeat" => {
                let n = self.whole(args, 0, 0).max(0) as usize;
                if n.saturating_mul(s.len()) > 1 << 20 {
                    return fault(line, "This string grew past one megabyte.");
                }
                string(s.repeat(n))
            }
            "padStart" => pad(true),
            "padEnd" => pad(false),
            _ => return Ok(None),
        }))
    }

    // Native functions.

    #[inline(never)]
    fn native(&mut self, index: usize, values: &[Value], line: u32) -> Res<Value> {
        let a = Args {
            index,
            values,
            line,
        };
        let id = NATIVES[index].id;
        self.steps += 10;
        let paints = matches!(
            id,
            N::Rect
                | N::Frame
                | N::Line
                | N::Circle
                | N::Ring
                | N::Ellipse
                | N::Polygon
                | N::Text
                | N::Center
                | N::Button
        );
        if paints {
            if !self.painting {
                return fault(
                    line,
                    format!(
                        "{}() only works while draw(w, h) runs. Save what changed in a variable and paint it in draw.",
                        NATIVES[index].name
                    ),
                );
            }
            // Painting costs the sandbox far more than an addition does.
            self.steps += 24;
        } else if self.painting && matches!(id, N::Message | N::Menu | N::Close | N::Timer) {
            return fault(
                line,
                format!("{}() does not work inside draw.", NATIVES[index].name),
            );
        }
        if paints {
            self.paint(id, &a)
        } else if NATIVES[index].name.starts_with("Math.") || id == N::Random {
            self.maths(id, &a)
        } else {
            self.service(id, &a)
        }
    }
    #[inline(never)]
    fn paint(&mut self, id: N, a: &Args) -> Res<Value> {
        let values = a.values;
        Ok(match id {
            N::Rect => {
                self.screen.rect(a.rect(0)?, a.color(4)?);
                Undefined
            }
            N::Frame => {
                self.screen.frame(a.rect(0)?, a.color(4)?);
                Undefined
            }
            N::Line => {
                self.screen.line(a.rect(0)?, a.color(4)?);
                Undefined
            }
            N::Circle | N::Ring => {
                let (x, y, r) = (a.num(0)?, a.num(1)?, a.num(2)?.max(0.0));
                let f = |v: f64| v.floor().clamp(-32768.0, 32767.0) as i32;
                let side = f(r * 2.0);
                self.screen.ellipse(
                    [f(x - r), f(y - r), side, side],
                    a.color(3)?,
                    id == N::Circle,
                );
                Undefined
            }
            N::Ellipse => {
                self.screen.ellipse(a.rect(0)?, a.color(4)?, true);
                Undefined
            }
            N::Polygon => {
                let mut points = vec![];
                for v in a.items(0)? {
                    match v {
                        Num(n) => points.push(n as i32),
                        // [[x, y], ...] works as well as [x, y, ...].
                        List(p) => {
                            for v in p.borrow().iter() {
                                if let Num(n) = v {
                                    points.push(*n as i32);
                                }
                            }
                        }
                        _ => return a.bad(0, "a list of numbers"),
                    }
                }
                points.truncate(512);
                self.screen
                    .polygon(&points[..points.len() / 2 * 2], a.color(1)?);
                Undefined
            }
            N::Text => {
                // Canvas code puts the string first and so does this, but a
                // swapped call is easy to recognize and hard to debug.
                let (s, x, y) = match values {
                    [Num(x), Num(y), s @ Str(_), ..] => (s.text(), *x as i32, *y as i32),
                    _ => (a.text(0), a.int(1)?, a.int(2)?),
                };
                let color = if a.has(3) { a.color(3)? } else { 0 };
                let font = a.font(4)?;
                for (i, part) in s.split('\n').take(64).enumerate() {
                    let step = if i > 0 {
                        self.screen.text_size("X", font).1 * i as i32
                    } else {
                        0
                    };
                    self.screen.text(x, y + step, clip(part), font, color);
                }
                Undefined
            }
            N::Center => {
                let s = a.text(0);
                let [x, y, w, h] = a.rect(1)?;
                let color = if a.has(5) { a.color(5)? } else { 0 };
                let font = a.font(6)?;
                let lines: Vec<_> = s.split('\n').take(64).collect();
                let step = self.screen.text_size("X", font).1;
                let top = y + (h - step * lines.len() as i32) / 2;
                for (i, part) in lines.iter().enumerate() {
                    let part = clip(part);
                    let tw = self.screen.text_size(part, font).0;
                    self.screen
                        .text(x + (w - tw) / 2, top + step * i as i32, part, font, color);
                }
                Undefined
            }
            N::Button => {
                let label = a.text(0);
                let rect = a.rect(1)?;
                let id = if a.has(5) {
                    values[5].clone()
                } else {
                    Str(label.clone())
                };
                let pressed = self
                    .held
                    .as_ref()
                    .is_some_and(|(r, held)| *r == rect && held.same(&id));
                self.screen
                    .button(rect, &clip(&label).replace('&', "&&"), pressed);
                self.hot.push(Hot { rect, id });
                Undefined
            }
            _ => Undefined,
        })
    }
    #[inline(never)]
    fn maths(&mut self, id: N, a: &Args) -> Res<Value> {
        let values = a.values;
        let math = |f: fn(f64) -> f64| {
            Ok(Num(match a.values.first() {
                Some(Num(n)) => f(*n),
                _ => f(a.num(0)?),
            }))
        };
        Ok(match id {
            N::Random => {
                let n = if a.has(0) { a.num(0)?.floor() } else { 1.0 };
                let r = f64::from(self.screen.random());
                Num(if n >= 1.0 { r % n } else { 0.0 })
            }
            N::MathRandom => Num(f64::from(self.screen.random()) / 2_147_483_648.0),
            N::Floor => return math(f64::floor),
            N::Ceil => return math(f64::ceil),
            N::Round => return math(|n| (n + 0.5).floor()),
            N::Trunc => return math(f64::trunc),
            N::Abs => return math(f64::abs),
            N::Sign => return math(|n| if n == 0.0 { 0.0 } else { n.signum() }),
            N::Sqrt => return math(f64::sqrt),
            N::Sin => return math(f64::sin),
            N::Cos => return math(f64::cos),
            N::Tan => return math(f64::tan),
            N::Atan => return math(f64::atan),
            N::Log10 => return math(f64::log10),
            N::LogE => return math(f64::ln),
            N::Exp => return math(f64::exp),
            N::Atan2 => Num(a.num(0)?.atan2(a.num(1)?)),
            N::Hypot => Num(a.num(0)?.hypot(a.num(1)?)),
            N::Pow => Num(a.num(0)?.powf(a.num(1)?)),
            N::Min | N::Max => {
                let mut best = if id == N::Min {
                    f64::INFINITY
                } else {
                    f64::NEG_INFINITY
                };
                for (i, v) in values.iter().enumerate() {
                    let n = match v {
                        Num(n) => *n,
                        _ => a.num(i)?,
                    };
                    best = if id == N::Min {
                        best.min(n)
                    } else {
                        best.max(n)
                    };
                }
                Num(best)
            }
            _ => Undefined,
        })
    }
    #[inline(never)]
    fn service(&mut self, id: N, a: &Args) -> Res<Value> {
        let values = a.values;
        let line = a.line;
        self.steps += 30;
        Ok(match id {
            N::TextWidth => {
                let font = a.font(1)?;
                Num(self.screen.text_size(clip(&a.text(0)), font).0.into())
            }
            N::Title => {
                self.screen.title(&a.text(0));
                Undefined
            }
            N::Message => {
                self.screen.message(clip(&a.text(0)));
                Undefined
            }
            N::Timer => {
                let ms = a.num(0)?.clamp(0.0, 3_600_000.0) as i32;
                self.timer = Some(ms);
                self.screen.timer(ms);
                Undefined
            }
            N::Menu => {
                let name = a.text(0).to_string();
                let items: Vec<_> = a.items(1)?.iter().map(|v| v.text().to_string()).collect();
                match self.menus.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, old)) => *old = items,
                    None => self.menus.push((name, items)),
                }
                self.screen.menus(&self.menus);
                Undefined
            }
            N::Close => {
                self.screen.close();
                Undefined
            }
            N::Log => {
                let mut s = String::new();
                for (i, v) in values.iter().enumerate() {
                    if i > 0 {
                        s.push(' ');
                    }
                    v.show(&mut s, 0);
                }
                self.screen.log(clip(&s));
                Undefined
            }
            N::Now => Num(self.screen.now().into()),
            N::Clock => {
                let t = self.screen.clock();
                let names = ["year", "month", "day", "hour", "minute", "second"];
                Object(Rc::new(RefCell::new(
                    names
                        .iter()
                        .zip(t)
                        .map(|(n, v)| ((*n).into(), Num(v.into())))
                        .collect(),
                )))
            }
            N::Width => Num(self.size.0.into()),
            N::Height => Num(self.size.1.into()),
            N::String => Str(a.text(0)),
            N::Number => Num(match values.first() {
                Some(Num(n)) => *n,
                Some(Str(s)) => parse_number(s),
                Some(Bool(b)) => f64::from(u8::from(*b)),
                Some(Null) => 0.0,
                _ => f64::NAN,
            }),
            N::ParseInt => {
                let s = a.text(0);
                let radix = if a.has(1) {
                    a.int(1)?.clamp(2, 36) as u32
                } else {
                    10
                };
                let s = s.trim();
                let (sign, digits) = match s.strip_prefix('-') {
                    Some(rest) => (-1.0, rest),
                    None => (1.0, s),
                };
                let n = digits
                    .find(|c: char| !c.is_digit(radix))
                    .unwrap_or(digits.len());
                Num(i64::from_str_radix(&digits[..n], radix).map_or(f64::NAN, |v| sign * v as f64))
            }
            N::NanTest => Bool(match values.first() {
                Some(Num(n)) => n.is_nan(),
                Some(Str(s)) => parse_number(s).is_nan(),
                Some(Bool(_) | Null) => false,
                _ => true,
            }),
            N::IsInteger => Bool(matches!(values.first(), Some(Num(n)) if n.fract() == 0.0)),
            N::Array => match values {
                [Num(n)] => list(vec![Undefined; self.length(*n, line)?]),
                _ => list(values.to_vec()),
            },
            N::ArrayFrom => {
                let items = match values.first() {
                    Some(List(l)) => l.borrow().clone(),
                    Some(Str(s)) => chars(s),
                    Some(o @ Object(_)) => {
                        let n = match self.get(o, "length", line, "")? {
                            Num(n) => n,
                            _ => return a.bad(0, "a list or {length: n}"),
                        };
                        vec![Undefined; self.length(n, line)?]
                    }
                    _ => return a.bad(0, "a list or {length: n}"),
                };
                match values.get(1) {
                    None | Some(Undefined) => list(items),
                    Some(f) => {
                        let mut out = Vec::with_capacity(items.len());
                        for (i, v) in items.into_iter().enumerate() {
                            out.push(self.call(
                                f,
                                vec![v, Num(i as f64)],
                                line,
                                "this function",
                            )?);
                        }
                        list(out)
                    }
                }
            }
            N::ArrayIsArray => Bool(matches!(values.first(), Some(List(_)))),
            N::FromCharCode => string(
                values
                    .iter()
                    .filter_map(|v| match v {
                        Num(n) => char::from_u32(*n as u32),
                        _ => None,
                    })
                    .collect::<String>(),
            ),
            N::Keys | N::Values | N::Entries => {
                let Some(Object(o)) = values.first() else {
                    return a.bad(0, "an object");
                };
                list(
                    o.borrow()
                        .iter()
                        .map(|(k, v)| match id {
                            N::Keys => Str(k.clone()),
                            N::Values => v.clone(),
                            _ => list(vec![Str(k.clone()), v.clone()]),
                        })
                        .collect(),
                )
            }
            _ => Undefined,
        })
    }
    fn length(&self, n: f64, line: u32) -> Res<usize> {
        match position(n) {
            Some(n) if n <= LIST_LIMIT => Ok(n),
            _ => fault(line, format!("{} is not a length for a list.", number(n))),
        }
    }

    /// Holders of the outermost environment, to find leaks.
    #[cfg(test)]
    pub fn environments(&self) -> usize {
        Rc::strong_count(&self.root)
    }
}

fn short(logic: Logic, v: &Value) -> bool {
    match logic {
        Logic::And => !v.truthy(),
        Logic::Or => v.truthy(),
        Logic::Nullish => !matches!(v, Undefined | Null),
    }
}
fn position(n: f64) -> Option<usize> {
    (n >= 0.0 && n.fract() == 0.0 && n < 1e9).then_some(n as usize)
}
fn inside(r: [i32; 4], x: i32, y: i32) -> bool {
    x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]
}
/// One string argument must stay under the host's limit.
fn clip(s: &str) -> &str {
    &s[..s.floor_char_boundary(TEXT_LIMIT)]
}
