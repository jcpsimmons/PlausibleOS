//! Lexer and parser. Errors name the line and, where a model is likely to
//! reach for ordinary web JavaScript, what to write in its place.
use super::{Fault, ast::*, fault};
use std::rc::Rc;

type Res<T> = Result<T, Box<Fault>>;

/// Nesting allowed in one script. Keeps every recursive pass off the end of
/// the host's stack.
const DEPTH: usize = 120;
/// Levels allowed in the finished tree. A chain such as `a + b + c` adds a
/// level per link without nesting in the source, and later passes recurse
/// into those levels too.
const HEIGHT: usize = 200;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Name(String),
    Punct(&'static str),
    Template(Vec<Part>),
    End,
}
#[derive(Clone, Debug, PartialEq)]
enum Part {
    Text(String),
    Code(Vec<Token>),
}
#[derive(Clone, Debug, PartialEq)]
struct Token {
    tok: Tok,
    line: u32,
    /// A line break came before this token.
    fresh: bool,
}

// Longest first.
const PUNCT: &[&str] = &[
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=",
    "<=", ">=", "&&", "||", "??", "?.", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=",
    "<<", ">>", "**", "{", "}", "(", ")", "[", "]", ";", ",", "<", ">", "+", "-", "*", "/", "%",
    "&", "|", "^", "!", "~", "?", ":", "=", ".",
];

struct Lexer<'a> {
    rest: &'a str,
    line: u32,
    depth: usize,
}
impl Lexer<'_> {
    fn take(&mut self, n: usize) -> &str {
        let (a, b) = self.rest.split_at(n);
        self.rest = b;
        self.line += a.matches('\n').count() as u32;
        a
    }
    fn next_char(&mut self) -> Option<char> {
        let c = self.rest.chars().next()?;
        self.take(c.len_utf8());
        Some(c)
    }

    fn escape(&mut self) -> Res<Option<char>> {
        let line = self.line;
        Ok(match self.next_char() {
            Some('n') => Some('\n'),
            Some('t') => Some('\t'),
            Some('r') => Some('\r'),
            Some('0') => Some('\0'),
            Some('\n') => None,
            Some('u') => {
                let digits = if self.rest.starts_with('{') {
                    let n = self.rest.find('}').unwrap_or(0);
                    self.take(n + usize::from(n > 0))
                        .trim_matches(['{', '}'])
                        .to_owned()
                } else {
                    let n = self
                        .rest
                        .bytes()
                        .take(4)
                        .take_while(u8::is_ascii_hexdigit)
                        .count();
                    self.take(n).to_owned()
                };
                match u32::from_str_radix(&digits, 16)
                    .ok()
                    .and_then(char::from_u32)
                {
                    Some(c) => Some(c),
                    None => return fault(line, "This \\u escape is not a character."),
                }
            }
            Some(c) => Some(c),
            None => return fault(line, "The script ends inside a string."),
        })
    }

    fn string(&mut self, quote: char) -> Res<Tok> {
        let line = self.line;
        let mut s = String::new();
        loop {
            match self.next_char() {
                Some(c) if c == quote => return Ok(Tok::Str(s)),
                Some('\\') => s.extend(self.escape()?),
                Some('\n') | None => {
                    return fault(line, format!("This string has no closing {quote}."));
                }
                Some(c) => s.push(c),
            }
        }
    }

    fn template(&mut self) -> Res<Tok> {
        let line = self.line;
        let mut parts = vec![];
        let mut s = String::new();
        loop {
            match self.next_char() {
                Some('`') => {
                    parts.push(Part::Text(s));
                    return Ok(Tok::Template(parts));
                }
                Some('\\') => s.extend(self.escape()?),
                Some('$') if self.rest.starts_with('{') => {
                    self.take(1);
                    parts.push(Part::Text(std::mem::take(&mut s)));
                    self.depth += 1;
                    if self.depth > 8 {
                        return fault(line, "Template strings are nested too deeply.");
                    }
                    parts.push(Part::Code(self.tokens(true)?));
                    self.depth -= 1;
                }
                Some(c) => s.push(c),
                None => return fault(line, "This template string has no closing `."),
            }
        }
    }

    /// Tokens up to the end, or to the brace that closes `${`.
    fn tokens(&mut self, nested: bool) -> Res<Vec<Token>> {
        let mut out: Vec<Token> = vec![];
        let mut braces = 0;
        let mut fresh = false;
        loop {
            let before = self.line;
            let n = self.rest.len()
                - self
                    .rest
                    .trim_start_matches([' ', '\t', '\r', '\n', '\u{feff}', '\u{a0}'])
                    .len();
            self.take(n);
            if self.rest.starts_with("//") {
                let n = self.rest.find('\n').unwrap_or(self.rest.len());
                self.take(n);
            } else if self.rest.starts_with("/*") {
                let Some(n) = self.rest.find("*/") else {
                    return fault(self.line, "This comment has no closing */.");
                };
                self.take(n + 2);
            } else if n == 0 {
                fresh |= before != self.line;
                let line = self.line;
                let mut push = |tok| {
                    out.push(Token { tok, line, fresh });
                    fresh = false;
                };
                let Some(c) = self.rest.chars().next() else {
                    if nested {
                        return fault(line, "This ${ has no closing }.");
                    }
                    push(Tok::End);
                    return Ok(out);
                };
                if c.is_alphabetic() || c == '_' || c == '$' {
                    let n = self
                        .rest
                        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
                        .unwrap_or(self.rest.len());
                    let name = self.take(n).to_owned();
                    push(Tok::Name(name));
                } else if c.is_ascii_digit()
                    || c == '.' && self.rest[1..].starts_with(|c: char| c.is_ascii_digit())
                {
                    let v = self.number()?;
                    push(Tok::Num(v));
                } else if c == '"' || c == '\'' {
                    self.take(1);
                    let s = self.string(c)?;
                    push(s);
                } else if c == '`' {
                    self.take(1);
                    let s = self.template()?;
                    push(s);
                } else if let Some(p) = PUNCT.iter().find(|p| self.rest.starts_with(**p)) {
                    match *p {
                        "{" => braces += 1,
                        "}" if braces == 0 && nested => {
                            self.take(1);
                            push(Tok::End);
                            return Ok(out);
                        }
                        "}" => braces -= 1,
                        // `a?.5:b` is a conditional.
                        "?." if self.rest[2..].starts_with(|c: char| c.is_ascii_digit()) => {
                            self.take(1);
                            push(Tok::Punct("?"));
                            continue;
                        }
                        _ => {}
                    }
                    self.take(p.len());
                    push(Tok::Punct(p));
                } else {
                    return fault(line, format!("The character {c:?} does not belong here."));
                }
                continue;
            }
            fresh |= before != self.line;
        }
    }

    fn number(&mut self) -> Res<f64> {
        let line = self.line;
        for (prefix, radix) in [("0x", 16), ("0X", 16), ("0b", 2), ("0o", 8)] {
            if let Some(rest) = self.rest.strip_prefix(prefix) {
                let n = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len());
                let digits = rest[..n].replace('_', "");
                self.take(n + 2);
                return u64::from_str_radix(&digits, radix)
                    .map(|v| v as f64)
                    .or_else(|_| fault(line, "This number is not valid."));
            }
        }
        let b = self.rest.as_bytes();
        let digits = |mut i: usize| {
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
                i += 1;
            }
            i
        };
        let mut n = digits(0);
        if b.get(n) == Some(&b'.') {
            n = digits(n + 1);
        }
        if matches!(b.get(n), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(b.get(n + 1), Some(b'+' | b'-')));
            n = digits(n + 1 + sign);
        }
        let s = self.take(n).replace('_', "");
        if self.rest.starts_with(|c: char| c.is_alphabetic()) {
            return fault(line, "A name cannot start with a digit.");
        }
        s.parse()
            .or_else(|_| fault(line, "This number is not valid."))
    }
}

const RESERVED: &[&str] = &[
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "finally",
    "for",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "return",
    "super",
    "switch",
    "this",
    "throw",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
    "async",
    "await",
    "null",
    "true",
    "false",
    "undefined",
];

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
    /// Levels in the tallest tree parsed so far at this depth.
    height: usize,
    /// Functions seen so far. A loop compares it before and after its body.
    functions: usize,
}

fn unsupported(word: &str) -> Option<&'static str> {
    Some(match word {
        "class" | "extends" | "super" => {
            "Classes are not supported. Use plain objects and functions."
        }
        "this" => "`this` is not supported. Use the variable's own name.",
        "async" | "await" | "yield" => {
            "Waiting is not supported. Use function onTick() with timer(ms)."
        }
        "import" | "export" => "Modules are not supported. Put everything in this one script.",
        "try" | "catch" | "throw" | "finally" => {
            "Exceptions are not supported. Check values with if."
        }
        "instanceof" | "with" | "void" => "This keyword is not supported.",
        _ => return None,
    })
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.tokens[self.at].tok
    }
    fn line(&self) -> u32 {
        self.tokens[self.at].line
    }
    fn next(&mut self) -> Tok {
        let t = self.tokens[self.at].tok.clone();
        if self.at + 1 < self.tokens.len() {
            self.at += 1;
        }
        t
    }
    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::Punct(q) if *q == p)
    }
    fn is_word(&self, w: &str) -> bool {
        matches!(self.peek(), Tok::Name(n) if n == w)
    }
    fn eat(&mut self, p: &str) -> bool {
        let yes = self.is(p);
        if yes {
            self.next();
        }
        yes
    }
    fn eat_word(&mut self, w: &str) -> bool {
        let yes = self.is_word(w);
        if yes {
            self.next();
        }
        yes
    }
    fn found(&self) -> String {
        match self.peek() {
            Tok::Num(n) => format!("the number {n}"),
            Tok::Str(s) => format!("the string {s:?}"),
            Tok::Name(s) => format!("`{s}`"),
            Tok::Punct(s) => format!("`{s}`"),
            Tok::Template(_) => "a template string".into(),
            Tok::End => "the end of the script".into(),
        }
    }
    fn expect(&mut self, p: &str, place: &str) -> Res<()> {
        if self.eat(p) {
            Ok(())
        } else {
            fault(
                self.line(),
                format!("Expected `{p}` {place}, found {}.", self.found()),
            )
        }
    }
    fn deeper<T>(&mut self, f: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        if self.depth >= DEPTH {
            return fault(self.line(), "This code is nested too deeply.");
        }
        self.depth += 1;
        let outside = std::mem::take(&mut self.height);
        let r = f(self);
        self.height = outside.max(self.height + 1);
        self.depth -= 1;
        r
    }
    /// One more link in a chain. It goes on top of what is already there.
    fn link(&mut self) -> Res<()> {
        self.height += 1;
        if self.height > HEIGHT {
            return fault(self.line(), "This expression is too long. Split it up.");
        }
        Ok(())
    }
    /// A semicolon, or the end of a line where one may be left out.
    fn end(&mut self) -> Res<()> {
        if self.eat(";") || self.is("}") || *self.peek() == Tok::End || self.tokens[self.at].fresh {
            Ok(())
        } else {
            fault(
                self.line(),
                format!("Expected `;` or a new line before {}.", self.found()),
            )
        }
    }
    fn name(&mut self, what: &str) -> Res<String> {
        let line = self.line();
        match self.peek() {
            Tok::Name(n) if !RESERVED.contains(&n.as_str()) => {
                let n = n.clone();
                self.next();
                Ok(n)
            }
            _ => fault(line, format!("Expected {what}, found {}.", self.found())),
        }
    }
    fn var(&mut self, what: &str) -> Res<Var> {
        Ok(Var {
            name: self.name(what)?,
            place: Place::Unset,
        })
    }

    fn pattern(&mut self) -> Res<Pattern> {
        if self.eat("[") {
            let mut items = vec![];
            while !self.eat("]") {
                if self.eat(",") {
                    items.push(None);
                    continue;
                }
                items.push(Some(self.var("a variable name")?));
                if !self.is("]") {
                    self.expect(",", "between names")?;
                }
            }
            Ok(Pattern::List(items))
        } else if self.eat("{") {
            let mut items = vec![];
            while !self.eat("}") {
                let mut var = self.var("a property name")?;
                let key: Rc<str> = var.name.as_str().into();
                if self.eat(":") {
                    var = self.var("a variable name")?;
                }
                items.push((key, var));
                if !self.is("}") {
                    self.expect(",", "between names")?;
                }
            }
            Ok(Pattern::Object(items))
        } else {
            Ok(Pattern::Name(self.var("a variable name")?))
        }
    }

    // Statements.

    fn block(&mut self) -> Res<Vec<Stmt>> {
        let start = self.line();
        self.expect("{", "to open this block")?;
        let mut out = vec![];
        while !self.eat("}") {
            if *self.peek() == Tok::End {
                return fault(
                    self.line(),
                    format!("The `{{` on line {start} is never closed."),
                );
            }
            self.statement_into(&mut out)?;
        }
        Ok(hoist(out))
    }
    fn statement_into(&mut self, out: &mut Vec<Stmt>) -> Res<()> {
        if !self.eat(";") {
            let s = self.deeper(Self::statement)?;
            out.push(s);
        }
        Ok(())
    }
    /// The body of an if or a loop.
    fn body(&mut self) -> Res<Box<Stmt>> {
        let line = self.line();
        if self.eat(";") {
            return Ok(Box::new(Stmt {
                line,
                st: St::Block(vec![]),
            }));
        }
        Ok(Box::new(self.deeper(Self::statement)?))
    }
    fn loop_body(&mut self) -> Res<(Box<Stmt>, Fresh)> {
        let before = self.functions;
        let body = self.body()?;
        Ok((
            body,
            Fresh {
                on: self.functions != before,
                ..Fresh::default()
            },
        ))
    }

    fn statement(&mut self) -> Res<Stmt> {
        let line = self.line();
        let make = |st| Ok(Stmt { line, st });
        if self.is("{") {
            let body = self.block()?;
            return make(St::Block(body));
        }
        let Tok::Name(word) = self.peek().clone() else {
            let e = self.expr()?;
            self.end()?;
            return make(St::Expr(e));
        };
        match word.as_str() {
            "let" | "const" | "var" => {
                let s = self.declaration()?;
                self.end()?;
                Ok(s)
            }
            "function" => {
                self.next();
                let name = self.name("a function name")?;
                let f = self.function(name.clone())?;
                make(St::Fun(
                    Var {
                        name,
                        place: Place::Unset,
                    },
                    f,
                ))
            }
            "if" => {
                self.next();
                let cond = self.condition("if")?;
                let yes = self.body()?;
                let no = if self.eat_word("else") {
                    Some(self.body()?)
                } else {
                    None
                };
                make(St::If(cond, yes, no))
            }
            "while" => {
                self.next();
                let cond = self.condition("while")?;
                let (body, fresh) = self.loop_body()?;
                make(St::While(cond, body, fresh))
            }
            "do" => {
                self.next();
                let (body, fresh) = self.loop_body()?;
                if !self.eat_word("while") {
                    return fault(self.line(), "Expected `while` after this do block.");
                }
                let cond = self.condition("while")?;
                self.eat(";");
                make(St::DoWhile(body, cond, fresh))
            }
            "for" => {
                self.next();
                self.for_loop(line)
            }
            "switch" => {
                self.next();
                let value = self.condition("switch")?;
                self.expect("{", "after switch (...)")?;
                let mut cases = vec![];
                while !self.eat("}") {
                    let test = if self.eat_word("default") {
                        None
                    } else if self.eat_word("case") {
                        Some(self.expr()?)
                    } else {
                        return fault(
                            self.line(),
                            format!(
                                "Expected `case`, `default` or `}}`, found {}.",
                                self.found()
                            ),
                        );
                    };
                    self.expect(":", "after this case")?;
                    let mut body = vec![];
                    while !self.is("}") && !self.is_word("case") && !self.is_word("default") {
                        if *self.peek() == Tok::End {
                            return fault(self.line(), "This switch is never closed.");
                        }
                        self.statement_into(&mut body)?;
                    }
                    cases.push((test, body));
                }
                make(St::Switch(value, cases))
            }
            "return" => {
                self.next();
                let t = &self.tokens[self.at];
                let none = t.fresh || self.is(";") || self.is("}") || t.tok == Tok::End;
                let value = if none { None } else { Some(self.expr()?) };
                self.end()?;
                make(St::Return(value))
            }
            "break" | "continue" => {
                self.next();
                self.end()?;
                make(if word == "break" {
                    St::Break
                } else {
                    St::Continue
                })
            }
            _ => {
                if let Some(why) = unsupported(&word) {
                    return fault(line, why);
                }
                let e = self.expr()?;
                self.end()?;
                make(St::Expr(e))
            }
        }
    }

    fn condition(&mut self, word: &str) -> Res<Expr> {
        self.expect("(", &format!("after {word}"))?;
        let e = self.expr()?;
        self.expect(")", &format!("to close {word} (...)"))?;
        Ok(e)
    }

    fn declaration(&mut self) -> Res<Stmt> {
        let line = self.line();
        let kind = match self.next() {
            Tok::Name(n) if n == "const" => Declare::Const,
            Tok::Name(n) if n == "var" => Declare::Var,
            _ => Declare::Let,
        };
        let mut items = vec![];
        loop {
            let pattern = self.pattern()?;
            let value = if self.eat("=") {
                Some(self.expr()?)
            } else {
                None
            };
            items.push((pattern, value));
            if !self.eat(",") {
                break;
            }
        }
        Ok(Stmt {
            line,
            st: St::Let(kind, items),
        })
    }

    fn for_loop(&mut self, line: u32) -> Res<Stmt> {
        self.expect("(", "after for")?;
        let declares = ["let", "const", "var"].iter().any(|w| self.is_word(w));
        if declares {
            let mark = self.at;
            self.next();
            if let Ok(pattern) = self.pattern()
                && (self.is_word("of") || self.is_word("in"))
            {
                let keys = self.is_word("in");
                self.next();
                let list = self.expr()?;
                self.expect(")", "to close for (...)")?;
                let (body, fresh) = self.loop_body()?;
                return Ok(Stmt {
                    line,
                    st: St::ForEach(pattern, keys, list, body, fresh),
                });
            }
            self.at = mark;
        }
        let init = if self.is(";") {
            None
        } else if declares {
            Some(Box::new(self.declaration()?))
        } else {
            let e = self.expr()?;
            Some(Box::new(Stmt {
                line,
                st: St::Expr(e),
            }))
        };
        self.expect(";", "after the first part of for (...)")?;
        let cond = if self.is(";") {
            None
        } else {
            Some(self.expr()?)
        };
        self.expect(";", "after the second part of for (...)")?;
        let mut step = vec![];
        while !self.is(")") {
            step.push(self.expr()?);
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")", "to close for (...)")?;
        let (body, fresh) = self.loop_body()?;
        Ok(Stmt {
            line,
            st: St::For {
                init,
                cond,
                step,
                body,
                fresh,
            },
        })
    }

    /// Parameters and body, after the name.
    fn function(&mut self, name: String) -> Res<Rc<Func>> {
        self.expect("(", "before the parameters")?;
        let (params, rest) = self.params()?;
        let body = self.block()?;
        Ok(self.finish(name, params, rest, body))
    }
    fn finish(
        &mut self,
        name: String,
        params: Vec<(Pattern, Option<Expr>)>,
        rest: Option<Var>,
        body: Vec<Stmt>,
    ) -> Rc<Func> {
        self.functions += 1;
        Rc::new(Func {
            name,
            plain: (params.iter()).all(|(p, d)| matches!(p, Pattern::Name(_)) && d.is_none()),
            params,
            rest,
            body,
            size: 0,
        })
    }
    #[allow(clippy::type_complexity)]
    fn params(&mut self) -> Res<(Vec<(Pattern, Option<Expr>)>, Option<Var>)> {
        let mut params = vec![];
        let mut rest = None;
        while !self.eat(")") {
            if self.eat("...") {
                rest = Some(self.var("a parameter name")?);
                self.expect(")", "after the last parameter")?;
                break;
            }
            let p = self.pattern()?;
            let default = if self.eat("=") {
                Some(self.expr()?)
            } else {
                None
            };
            params.push((p, default));
            if !self.is(")") {
                self.expect(",", "between parameters")?;
            }
        }
        Ok((params, rest))
    }

    // Expressions.

    fn expr(&mut self) -> Res<Expr> {
        self.deeper(Self::assignment)
    }

    /// True when the parentheses at the cursor belong to an arrow function.
    fn arrow_ahead(&self) -> bool {
        let mut depth = 0;
        for (i, t) in self.tokens.iter().enumerate().skip(self.at) {
            match t.tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") => {
                    depth -= 1;
                    if depth == 0 {
                        return self
                            .tokens
                            .get(i + 1)
                            .is_some_and(|t| t.tok == Tok::Punct("=>"));
                    }
                }
                Tok::End => return false,
                _ => {}
            }
        }
        false
    }
    fn arrow_body(&mut self, params: Vec<(Pattern, Option<Expr>)>, rest: Option<Var>) -> Res<Ex> {
        self.expect("=>", "after the parameters")?;
        let body = if self.is("{") {
            self.block()?
        } else {
            let line = self.line();
            let e = self.expr()?;
            vec![Stmt {
                line,
                st: St::Return(Some(e)),
            }]
        };
        Ok(Ex::Fun(self.finish(String::new(), params, rest, body)))
    }

    fn assignment(&mut self) -> Res<Expr> {
        let line = self.line();
        let make = |ex| Ok(Expr { line, ex });
        if self.is("(") && self.arrow_ahead() {
            self.next();
            let (params, rest) = self.params()?;
            let f = self.arrow_body(params, rest)?;
            return make(f);
        }
        if matches!(self.peek(), Tok::Name(n) if !RESERVED.contains(&n.as_str()))
            && self.tokens[self.at + 1].tok == Tok::Punct("=>")
        {
            let p = self.pattern()?;
            let f = self.arrow_body(vec![(p, None)], None)?;
            return make(f);
        }
        let left = self.conditional()?;
        let Tok::Punct(p) = *self.peek() else {
            return Ok(left);
        };
        let op = match p {
            "=" => None,
            "+=" => Some(Op::Add),
            "-=" => Some(Op::Sub),
            "*=" => Some(Op::Mul),
            "/=" => Some(Op::Div),
            "%=" => Some(Op::Rem),
            "**=" => Some(Op::Pow),
            "&=" => Some(Op::BitAnd),
            "|=" => Some(Op::BitOr),
            "^=" => Some(Op::BitXor),
            "<<=" => Some(Op::Shl),
            ">>=" => Some(Op::Shr),
            ">>>=" => Some(Op::UShr),
            "&&=" | "||=" | "??=" => {
                let logic = match p {
                    "&&=" => Logic::And,
                    "||=" => Logic::Or,
                    _ => Logic::Nullish,
                };
                self.target(&left)?;
                self.next();
                let right = self.expr()?;
                return make(Ex::AssignLogic(logic, Box::new(left), Box::new(right)));
            }
            _ => return Ok(left),
        };
        self.target(&left)?;
        self.next();
        let (left, right) = (Box::new(left), Box::new(self.expr()?));
        make(match op {
            None => Ex::Assign(left, right),
            Some(op) => Ex::AssignOp(op, left, right),
        })
    }
    fn target(&self, e: &Expr) -> Res<()> {
        match e.ex {
            Ex::Name(_) | Ex::Member(_, _, false) | Ex::Index(_, _, false) => Ok(()),
            Ex::List(_) | Ex::Object(_) => fault(
                e.line,
                "Assign one variable at a time, or declare them with let.",
            ),
            _ => fault(e.line, "Only a variable, a.b or a[i] can be assigned."),
        }
    }

    fn conditional(&mut self) -> Res<Expr> {
        let line = self.line();
        let cond = self.binary(0)?;
        if !self.eat("?") {
            return Ok(cond);
        }
        let yes = self.expr()?;
        self.expect(":", "in this ? : choice")?;
        let no = self.expr()?;
        Ok(Expr {
            line,
            ex: Ex::Cond(Box::new(cond), Box::new(yes), Box::new(no)),
        })
    }

    fn binary(&mut self, min: u8) -> Res<Expr> {
        let mut left = self.unary()?;
        loop {
            enum Kind {
                Op(Op),
                Logic(Logic),
            }
            use Kind::Logic as L;
            use Kind::Op as O;
            let (power, kind) = match self.peek() {
                Tok::Punct(p) => match *p {
                    "??" => (1, L(Logic::Nullish)),
                    "||" => (1, L(Logic::Or)),
                    "&&" => (2, L(Logic::And)),
                    "|" => (3, O(Op::BitOr)),
                    "^" => (4, O(Op::BitXor)),
                    "&" => (5, O(Op::BitAnd)),
                    "==" | "===" => (6, O(Op::Eq)),
                    "!=" | "!==" => (6, O(Op::Ne)),
                    "<" => (7, O(Op::Lt)),
                    "<=" => (7, O(Op::Le)),
                    ">" => (7, O(Op::Gt)),
                    ">=" => (7, O(Op::Ge)),
                    "<<" => (8, O(Op::Shl)),
                    ">>" => (8, O(Op::Shr)),
                    ">>>" => (8, O(Op::UShr)),
                    "+" => (9, O(Op::Add)),
                    "-" => (9, O(Op::Sub)),
                    "*" => (10, O(Op::Mul)),
                    "/" => (10, O(Op::Div)),
                    "%" => (10, O(Op::Rem)),
                    "**" => (11, O(Op::Pow)),
                    _ => return Ok(left),
                },
                Tok::Name(n) if n == "in" => (7, O(Op::In)),
                Tok::Name(n) if n == "instanceof" => {
                    return fault(self.line(), "instanceof is not supported.");
                }
                _ => return Ok(left),
            };
            if power <= min {
                return Ok(left);
            }
            let line = self.line();
            self.next();
            // Powers group to the right, everything else to the left.
            let right = self.deeper(|p| p.binary(power - u8::from(power == 11)))?;
            self.link()?;
            let (a, b) = (Box::new(left), Box::new(right));
            left = Expr {
                line,
                ex: match kind {
                    O(op) => Ex::Binary(op, a, b),
                    L(logic) => Ex::Logic(logic, a, b),
                },
            };
        }
    }

    fn unary(&mut self) -> Res<Expr> {
        let line = self.line();
        let op = match self.peek() {
            Tok::Punct("!") => Unary::Not,
            Tok::Punct("-") => Unary::Neg,
            Tok::Punct("+") => Unary::Plus,
            Tok::Punct("~") => Unary::BitNot,
            Tok::Name(n) if n == "typeof" => Unary::TypeOf,
            Tok::Name(n) if n == "delete" => {
                self.next();
                let e = self.deeper(Self::unary)?;
                if !matches!(e.ex, Ex::Member(..) | Ex::Index(..)) {
                    return fault(line, "delete works on a.b or a[key].");
                }
                return Ok(Expr {
                    line,
                    ex: Ex::Delete(Box::new(e)),
                });
            }
            Tok::Punct(p @ ("++" | "--")) => {
                let change = if *p == "++" { 1.0 } else { -1.0 };
                self.next();
                let e = self.deeper(Self::unary)?;
                self.target(&e)?;
                return Ok(Expr {
                    line,
                    ex: Ex::Update(Box::new(e), change, true),
                });
            }
            _ => return self.postfix(),
        };
        self.next();
        let e = self.deeper(Self::unary)?;
        Ok(Expr {
            line,
            ex: match (op, &e.ex) {
                (Unary::Neg, Ex::Num(n)) => Ex::Num(-n),
                _ => Ex::Unary(op, Box::new(e)),
            },
        })
    }

    fn postfix(&mut self) -> Res<Expr> {
        let mut e = self.primary()?;
        // As in JavaScript, `a?.b.c` stops at a missing `a`.
        let mut soft = false;
        loop {
            let line = self.line();
            let optional = self.eat("?.");
            soft |= optional;
            let ex = if self.is("(") {
                self.next();
                let args = self.items(")")?;
                Ex::Call(Box::new(e), args, optional)
            } else if self.eat("[") {
                let i = self.expr()?;
                self.expect("]", "to close this index")?;
                Ex::Index(Box::new(e), Box::new(i), soft)
            } else if optional || self.eat(".") {
                // Any word is allowed after a dot, reserved or not.
                let Tok::Name(n) = self.next() else {
                    return fault(line, "Expected a property name after the dot.");
                };
                Ex::Member(Box::new(e), n.as_str().into(), soft)
            } else if (self.is("++") || self.is("--")) && !self.tokens[self.at].fresh {
                self.target(&e)?;
                let change = if self.is("++") { 1.0 } else { -1.0 };
                self.next();
                return Ok(Expr {
                    line,
                    ex: Ex::Update(Box::new(e), change, false),
                });
            } else if matches!(self.peek(), Tok::Template(_)) {
                return fault(line, "Tagged templates are not supported.");
            } else {
                return Ok(e);
            };
            e = Expr { line, ex };
            self.link()?;
        }
    }

    fn items(&mut self, close: &str) -> Res<Vec<Item>> {
        let mut out = vec![];
        while !self.eat(close) {
            let spread = self.eat("...");
            out.push((spread, self.expr()?));
            if !self.is(close) {
                self.expect(",", &format!("or `{close}`"))?;
            }
        }
        Ok(out)
    }

    fn primary(&mut self) -> Res<Expr> {
        let line = self.line();
        let make = |ex| Ok(Expr { line, ex });
        let found = self.found();
        match self.next() {
            Tok::Num(n) => make(Ex::Num(n)),
            Tok::Str(s) => make(Ex::Str(s.into())),
            Tok::Template(parts) => {
                let mut out = vec![];
                for part in parts {
                    match part {
                        Part::Text(s) if s.is_empty() => {}
                        Part::Text(s) => out.push(Expr {
                            line,
                            ex: Ex::Str(s.into()),
                        }),
                        Part::Code(tokens) => {
                            let mut inner = Parser {
                                tokens,
                                at: 0,
                                depth: self.depth + 1,
                                height: 0,
                                functions: self.functions,
                            };
                            let e = inner.expr()?;
                            if *inner.peek() != Tok::End {
                                return fault(
                                    inner.line(),
                                    format!("Expected `}}`, found {}.", inner.found()),
                                );
                            }
                            self.functions = inner.functions;
                            self.height = self.height.max(inner.height + 1);
                            out.push(e);
                        }
                    }
                }
                make(Ex::Template(out))
            }
            Tok::Punct("(") => {
                let e = self.expr()?;
                self.expect(")", "to close this group")?;
                Ok(e)
            }
            Tok::Punct("[") => {
                let items = self.items("]")?;
                make(Ex::List(items))
            }
            Tok::Punct("{") => self.object(line),
            Tok::Punct("/") => fault(
                line,
                "Regular expressions are not supported. Use includes(), indexOf() or split().",
            ),
            Tok::Name(word) => match word.as_str() {
                "true" | "false" => make(Ex::Bool(word == "true")),
                "null" => make(Ex::Null),
                "undefined" => make(Ex::Undefined),
                "NaN" => make(Ex::Num(f64::NAN)),
                "Infinity" => make(Ex::Num(f64::INFINITY)),
                "function" => {
                    let name = if self.is("(") {
                        String::new()
                    } else {
                        self.name("a function name")?
                    };
                    let f = self.function(name)?;
                    make(Ex::Fun(f))
                }
                "new" => {
                    if self.is_word("Array") {
                        return self.primary();
                    }
                    let Tok::Name(what) = self.peek() else {
                        return fault(line, "`new` is not supported here.");
                    };
                    fault(
                        line,
                        format!(
                            "new {what} is not supported. {}",
                            super::natives::hint(what)
                                .unwrap_or("Use a plain object, such as {x: 0, y: 0}.")
                        ),
                    )
                }
                w => {
                    if let Some(why) = unsupported(w) {
                        return fault(line, why);
                    }
                    if RESERVED.contains(&w) {
                        return fault(line, format!("Expected a value, found {found}."));
                    }
                    make(Ex::Name(word))
                }
            },
            _ => fault(line, format!("Expected a value, found {found}.")),
        }
    }

    fn object(&mut self, line: u32) -> Res<Expr> {
        let mut out = vec![];
        while !self.eat("}") {
            let at = self.line();
            if self.eat("...") {
                out.push((None, self.expr()?));
            } else {
                let (key, name) = match self.next() {
                    Tok::Name(n) => (Ex::Str(n.as_str().into()), Some(n)),
                    Tok::Str(s) => (Ex::Str(s.into()), None),
                    Tok::Num(n) => (Ex::Str(n.to_string().into()), None),
                    Tok::Punct("[") => {
                        let e = self.expr()?;
                        self.expect("]", "to close this key")?;
                        (e.ex, None)
                    }
                    _ => {
                        self.at -= 1;
                        return fault(
                            at,
                            format!("Expected a property name, found {}.", self.found()),
                        );
                    }
                };
                let value = if self.eat(":") {
                    self.expr()?
                } else if self.is("(") {
                    let f = self.function(name.unwrap_or_default())?;
                    Expr {
                        line: at,
                        ex: Ex::Fun(f),
                    }
                } else if let Some(n) = name.filter(|n| !RESERVED.contains(&n.as_str())) {
                    Expr {
                        line: at,
                        ex: Ex::Name(n),
                    }
                } else {
                    return fault(at, "Expected `:` after this property name.");
                };
                out.push((Some(Expr { line: at, ex: key }), value));
            }
            if !self.is("}") {
                self.expect(",", "between properties")?;
            }
        }
        Ok(Expr {
            line,
            ex: Ex::Object(out),
        })
    }
}

/// Functions can be called before the line that defines them.
fn hoist(body: Vec<Stmt>) -> Vec<Stmt> {
    let (mut first, rest): (Vec<_>, Vec<_>) =
        body.into_iter().partition(|s| matches!(s.st, St::Fun(..)));
    first.extend(rest);
    first
}

pub fn program(source: &str) -> Res<Vec<Stmt>> {
    let tokens = Lexer {
        rest: source,
        line: 1,
        depth: 0,
    }
    .tokens(false)?;
    let mut p = Parser {
        tokens,
        at: 0,
        depth: 0,
        height: 0,
        functions: 0,
    };
    let mut body = vec![];
    while *p.peek() != Tok::End {
        if p.is("}") {
            return fault(p.line(), "This `}` closes nothing. Remove it.");
        }
        p.statement_into(&mut body)?;
    }
    Ok(hoist(body))
}
