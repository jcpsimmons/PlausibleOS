//! Gives every variable a slot. A name nothing declares is a build error,
//! which is where most small mistakes in a generated script show up.
use super::{Fault, ast::*, fault, natives};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

type Res<T> = Result<T, Box<Fault>>;

#[derive(Clone, Copy)]
struct Known {
    place: Place,
    constant: bool,
}
#[derive(Default)]
struct Level {
    global: bool,
    blocks: Vec<HashMap<String, Known>>,
    size: usize,
}

struct Resolver {
    levels: Vec<Level>,
    used: HashSet<String>,
    natives: HashSet<natives::N>,
    /// First line that needs onPress.
    presses: Option<u32>,
    loops: usize,
    in_function: bool,
}

/// Edit distance, for suggestions. Two swapped letters count as one edit.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.to_lowercase().chars().take(64).collect();
    let b: Vec<char> = b.to_lowercase().chars().take(64).collect();
    let mut d = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            d[i][j] = if i == 0 || j == 0 {
                i + j
            } else {
                let change = d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
                let mut n = change.min(d[i - 1][j] + 1).min(d[i][j - 1] + 1);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    n = n.min(d[i - 2][j - 2] + 1);
                }
                n
            };
        }
    }
    d[a.len()][b.len()]
}

impl Resolver {
    fn level(&mut self) -> &mut Level {
        self.levels.last_mut().unwrap()
    }
    fn declare(&mut self, name: &str, constant: bool, whole: bool) -> Option<Place> {
        let level = self.level();
        let block = if whole {
            level.blocks.first_mut().unwrap()
        } else {
            level.blocks.last_mut().unwrap()
        };
        if let Some(old) = block.get(name) {
            return whole.then_some(old.place);
        }
        let place = if level.global {
            Place::Global(level.size)
        } else {
            Place::Local(level.size)
        };
        level.size += 1;
        block.insert(name.into(), Known { place, constant });
        Some(place)
    }
    fn declare_var(&mut self, v: &mut Var, line: u32, constant: bool, whole: bool) -> Res<()> {
        match self.declare(&v.name, constant, whole) {
            Some(place) => {
                v.place = place;
                Ok(())
            }
            None => fault(line, format!("`{}` is declared twice.", v.name)),
        }
    }
    fn declare_pattern(&mut self, p: &mut Pattern, line: u32, kind: Declare) -> Res<()> {
        let (constant, whole) = (kind == Declare::Const, kind == Declare::Var);
        match p {
            Pattern::Name(v) => self.declare_var(v, line, constant, whole),
            Pattern::List(vs) => vs
                .iter_mut()
                .flatten()
                .try_for_each(|v| self.declare_var(v, line, constant, whole)),
            Pattern::Object(vs) => vs
                .iter_mut()
                .try_for_each(|(_, v)| self.declare_var(v, line, constant, whole)),
        }
    }

    fn lookup(&self, name: &str) -> Option<(usize, Known)> {
        let mut climb = 0;
        for level in self.levels.iter().rev() {
            for block in level.blocks.iter().rev() {
                if let Some(k) = block.get(name) {
                    return Some((climb, *k));
                }
            }
            climb += usize::from(!level.global);
        }
        None
    }

    fn unknown(&self, name: &str, line: u32) -> Box<Fault> {
        let mut text = format!("`{name}` is not defined.");
        if let Some(hint) = natives::hint(name) {
            text = format!("{text} {hint}");
        } else {
            let own = self
                .levels
                .iter()
                .flat_map(|l| &l.blocks)
                .flat_map(|b| b.keys().map(String::as_str));
            let best = own
                .chain(natives::NATIVES.iter().map(|n| n.name))
                .map(|n| (distance(name, n), n))
                .min();
            match best {
                Some((d, n)) if d <= name.chars().count() / 3 => {
                    text = format!("{text} Did you mean `{n}`?");
                }
                _ => text.push_str(" Declare it with let first."),
            }
        }
        Box::new(Fault { line, text })
    }

    fn statements(&mut self, body: &mut [Stmt]) -> Res<()> {
        self.level().blocks.push(HashMap::new());
        for s in &mut *body {
            match &mut s.st {
                St::Let(kind, items) => {
                    for (p, _) in items {
                        self.declare_pattern(p, s.line, *kind)?;
                    }
                }
                St::Fun(v, _) => self.declare_var(v, s.line, false, false)?,
                _ => {}
            }
        }
        for s in body {
            self.statement(s)?;
        }
        self.level().blocks.pop();
        Ok(())
    }

    /// The body of a loop, in its own environment when it makes functions.
    fn loop_body(
        &mut self,
        body: &mut Stmt,
        fresh: &mut Fresh,
        pattern: Option<&mut Pattern>,
        names: &[String],
    ) -> Res<()> {
        if fresh.on {
            self.levels.push(Level::default());
        }
        self.level().blocks.push(HashMap::new());
        if let Some(p) = pattern {
            self.declare_pattern(p, body.line, Declare::Let)?;
        }
        if fresh.on {
            for name in names {
                let outer = self.levels[self.levels.len() - 2]
                    .blocks
                    .iter()
                    .rev()
                    .find_map(|b| b.get(name))
                    .unwrap()
                    .place;
                if let Some(Place::Local(slot)) = self.declare(name, false, false) {
                    fresh.copies.push((outer, slot));
                }
            }
        }
        self.loops += 1;
        self.statement(body)?;
        self.loops -= 1;
        self.level().blocks.pop();
        if fresh.on {
            fresh.size = self.levels.pop().unwrap().size;
        }
        Ok(())
    }

    fn statement(&mut self, s: &mut Stmt) -> Res<()> {
        let line = s.line;
        match &mut s.st {
            St::Let(_, items) => items
                .iter_mut()
                .filter_map(|(_, e)| e.as_mut())
                .try_for_each(|e| self.expr(e)),
            St::Fun(_, f) => self.function(f, line),
            St::Expr(e) => self.expr(e),
            St::If(cond, yes, no) => {
                self.expr(cond)?;
                self.scoped(yes)?;
                no.as_mut().map_or(Ok(()), |no| self.scoped(no))
            }
            St::While(cond, body, fresh) => {
                self.expr(cond)?;
                self.loop_body(body, fresh, None, &[])
            }
            St::DoWhile(body, cond, fresh) => {
                self.loop_body(body, fresh, None, &[])?;
                self.expr(cond)
            }
            St::For {
                init,
                cond,
                step,
                body,
                fresh,
            } => {
                self.level().blocks.push(HashMap::new());
                let mut names = vec![];
                if let Some(init) = init {
                    if let St::Let(kind, items) = &mut init.st {
                        for (p, _) in items {
                            self.declare_pattern(p, line, *kind)?;
                            if let Pattern::Name(v) = p {
                                names.push(v.name.clone());
                            }
                        }
                    }
                    self.statement(init)?;
                }
                cond.iter_mut().chain(step).try_for_each(|e| self.expr(e))?;
                self.loop_body(body, fresh, None, &names)?;
                self.level().blocks.pop();
                Ok(())
            }
            St::ForEach(p, _, list, body, fresh) => {
                self.expr(list)?;
                self.loop_body(body, fresh, Some(p), &[])
            }
            St::Switch(value, cases) => {
                self.expr(value)?;
                self.level().blocks.push(HashMap::new());
                self.loops += 1;
                for (test, body) in cases {
                    test.as_mut().map_or(Ok(()), |t| self.expr(t))?;
                    self.statements(body)?;
                }
                self.loops -= 1;
                self.level().blocks.pop();
                Ok(())
            }
            St::Block(body) => self.statements(body),
            St::Return(value) => {
                if !self.in_function {
                    return fault(line, "return only works inside a function.");
                }
                value.as_mut().map_or(Ok(()), |v| self.expr(v))
            }
            St::Break | St::Continue if self.loops == 0 => {
                fault(line, "break and continue only work inside a loop.")
            }
            St::Break | St::Continue => Ok(()),
        }
    }
    /// A lone statement after if or else. `if (x) let y` is legal enough.
    fn scoped(&mut self, s: &mut Stmt) -> Res<()> {
        if matches!(s.st, St::Block(_)) {
            self.statement(s)
        } else {
            self.statements(std::slice::from_mut(s))
        }
    }

    fn function(&mut self, f: &mut Rc<Func>, line: u32) -> Res<()> {
        let f = Rc::get_mut(f).expect("functions are shared only after resolving");
        self.levels.push(Level::default());
        self.level().blocks.push(HashMap::new());
        let outer = (
            std::mem::take(&mut self.loops),
            std::mem::replace(&mut self.in_function, true),
        );
        // Arguments land in the first slots, one per parameter.
        let slots = f.params.len() + usize::from(f.rest.is_some());
        for (i, (p, _)) in f.params.iter_mut().enumerate() {
            if let Pattern::Name(v) = p {
                self.level().size = i;
                self.declare_var(v, line, false, false)?;
            }
        }
        if let Some(v) = &mut f.rest {
            self.level().size = f.params.len();
            self.declare_var(v, line, false, false)?;
        }
        self.level().size = slots;
        for (p, default) in &mut f.params {
            if !matches!(p, Pattern::Name(_)) {
                self.declare_pattern(p, line, Declare::Let)?;
            }
            if let Some(e) = default {
                self.expr(e)?;
            }
        }
        self.statements(&mut f.body)?;
        (self.loops, self.in_function) = outer;
        f.size = self.levels.pop().unwrap().size;
        Ok(())
    }

    fn target(&mut self, e: &mut Expr) -> Res<()> {
        if let Ex::Name(n) = &e.ex {
            match self.lookup(n) {
                Some((_, k)) if k.constant => {
                    return fault(
                        e.line,
                        format!("`{n}` is const. Declare it with let to change it."),
                    );
                }
                None if natives::find(n).is_some() => {
                    return fault(
                        e.line,
                        format!("`{n}` is built in. Pick another name and declare it with let."),
                    );
                }
                _ => {}
            }
        }
        self.expr(e)
    }

    fn native(&mut self, index: usize, line: u32) -> Ex {
        let id = natives::NATIVES[index].id;
        self.natives.insert(id);
        if matches!(id, natives::N::Button | natives::N::Menu) {
            self.presses.get_or_insert(line);
        }
        Ex::Native(index)
    }

    fn expr(&mut self, e: &mut Expr) -> Res<()> {
        let line = e.line;
        match &mut e.ex {
            Ex::Name(name) => {
                self.used.insert(name.clone());
                e.ex = match self.lookup(name) {
                    Some((climb, k)) => match k.place {
                        Place::Global(slot) => Ex::Global(slot, name.as_str().into()),
                        Place::Local(slot) => Ex::Local(climb, slot, name.as_str().into()),
                        Place::Unset => unreachable!(),
                    },
                    None => match natives::find(name) {
                        Some(i) => self.native(i, line),
                        None if natives::NAMESPACES.contains(&name.as_str()) => {
                            return fault(line, format!("`{name}` needs a function after it."));
                        }
                        None => return Err(self.unknown(name, line)),
                    },
                };
                Ok(())
            }
            Ex::Member(target, key, _) => {
                if let Ex::Name(space) = &target.ex
                    && natives::NAMESPACES.contains(&space.as_str())
                    && self.lookup(space).is_none()
                {
                    let full = format!("{space}.{key}");
                    let constant = match full.as_str() {
                        "Math.PI" => Some(std::f64::consts::PI),
                        "Math.E" => Some(std::f64::consts::E),
                        _ => None,
                    };
                    e.ex = match (constant, natives::find(&full)) {
                        (Some(n), _) => Ex::Num(n),
                        (_, Some(i)) => self.native(i, line),
                        _ => {
                            let prefix = format!("{space}.");
                            let have: Vec<_> = natives::NATIVES
                                .iter()
                                .filter_map(|n| n.name.strip_prefix(&prefix))
                                .collect();
                            return fault(
                                line,
                                format!(
                                    "{full} is not available. {space} has {}.",
                                    have.join(", ")
                                ),
                            );
                        }
                    };
                    return Ok(());
                }
                self.expr(target)
            }
            Ex::Template(items) => items.iter_mut().try_for_each(|e| self.expr(e)),
            Ex::List(items) => items.iter_mut().try_for_each(|(_, e)| self.expr(e)),
            Ex::Object(items) => items.iter_mut().try_for_each(|(k, v)| {
                k.as_mut().map_or(Ok(()), |k| self.expr(k))?;
                self.expr(v)
            }),
            Ex::Fun(f) => self.function(f, line),
            Ex::Unary(_, a) | Ex::Delete(a) => self.expr(a),
            Ex::Update(a, ..) => self.target(a),
            Ex::Binary(_, a, b) | Ex::Logic(_, a, b) | Ex::Index(a, b, _) => {
                self.expr(a)?;
                self.expr(b)
            }
            Ex::Cond(a, b, c) => {
                self.expr(a)?;
                self.expr(b)?;
                self.expr(c)
            }
            Ex::Assign(a, b) | Ex::AssignOp(_, a, b) | Ex::AssignLogic(_, a, b) => {
                self.target(a)?;
                self.expr(b)
            }
            Ex::Call(f, args, _) => {
                self.expr(f)?;
                args.iter_mut().try_for_each(|(_, e)| self.expr(e))
            }
            Ex::Num(_)
            | Ex::Str(_)
            | Ex::Bool(_)
            | Ex::Null
            | Ex::Undefined
            | Ex::Local(..)
            | Ex::Global(..)
            | Ex::Native(_) => Ok(()),
        }
    }
}

pub fn program(mut body: Vec<Stmt>) -> Res<Program> {
    let mut r = Resolver {
        levels: vec![Level {
            global: true,
            blocks: vec![HashMap::new()],
            size: 0,
        }],
        used: HashSet::new(),
        natives: HashSet::new(),
        presses: None,
        loops: 0,
        in_function: false,
    };
    // `statements` drops its block at the end, and the handlers are in it.
    // Declare the top level here instead, in the block that stays.
    let mut lines = HashMap::new();
    for s in &mut body {
        match &mut s.st {
            St::Let(kind, items) => {
                for (p, _) in items {
                    r.declare_pattern(p, s.line, *kind)?;
                    if let Pattern::Name(v) = p {
                        lines.insert(v.name.clone(), s.line);
                    }
                }
            }
            St::Fun(v, _) => {
                r.declare_var(v, s.line, false, false)?;
                lines.insert(v.name.clone(), s.line);
            }
            _ => {}
        }
    }
    for s in &mut body {
        r.statement(s)?;
    }
    let top = &r.levels[0].blocks[0];
    let mut handlers = vec![];
    for (name, _) in natives::HANDLERS {
        if let Some(Known {
            place: Place::Global(slot),
            ..
        }) = top.get(*name)
        {
            handlers.push((*name, *slot));
        }
    }
    let has = |n: &str| handlers.iter().any(|(h, _)| *h == n);
    // An event name that does not exist would fail without a sound.
    let mut stray: Vec<_> = lines
        .iter()
        .filter(|(n, _)| {
            n.strip_prefix("on")
                .is_some_and(|r| r.starts_with(|c: char| c.is_uppercase()))
                && !has(n)
                && !r.used.contains(*n)
        })
        .map(|(n, line)| (*line, n))
        .collect();
    stray.sort();
    if let Some((line, name)) = stray.first() {
        let names: Vec<_> = natives::HANDLERS.iter().map(|(n, _)| *n).collect();
        return fault(
            *line,
            format!(
                "Nothing calls `{name}`. The events are {}.",
                names.join(", ")
            ),
        );
    }
    if !has("draw") {
        return fault(
            1,
            "The script needs function draw(w, h) to paint the window.",
        );
    }
    if let Some(line) = r.presses
        && !has("onPress")
    {
        return fault(
            line,
            "button() and menu() need function onPress(id) to receive the click.",
        );
    }
    Ok(Program {
        globals: r.levels[0].size,
        handlers,
        clock: r.natives.contains(&natives::N::Clock),
        body,
    })
}
