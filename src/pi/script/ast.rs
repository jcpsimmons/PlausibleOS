//! Syntax tree. The resolver replaces every Name with a slot.
use std::rc::Rc;

pub struct Program {
    pub body: Vec<Stmt>,
    pub globals: usize,
    /// Event handlers and their global slots.
    pub handlers: Vec<(&'static str, usize)>,
    /// The script calls clock(), so its app needs that capability.
    pub clock: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    UShr,
    In,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Logic {
    And,
    Or,
    Nullish,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unary {
    Not,
    Neg,
    Plus,
    BitNot,
    TypeOf,
}

/// Where a variable lives, seen from the scope that declares it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    #[default]
    Unset,
    Local(usize),
    Global(usize),
}

pub struct Expr {
    pub line: u32,
    pub ex: Ex,
}
pub type Bx = Box<Expr>;
/// An item with an optional `...` in front.
pub type Item = (bool, Expr);

pub enum Ex {
    Num(f64),
    Str(Rc<str>),
    Bool(bool),
    Null,
    Undefined,
    Name(String),
    /// Environments to climb, slot, and the name for messages.
    Local(usize, usize, Rc<str>),
    Global(usize, Rc<str>),
    Native(usize),
    Template(Vec<Expr>),
    List(Vec<Item>),
    /// None as the key marks `...value`.
    Object(Vec<(Option<Expr>, Expr)>),
    Fun(Rc<Func>),
    Unary(Unary, Bx),
    Delete(Bx),
    Binary(Op, Bx, Bx),
    Logic(Logic, Bx, Bx),
    Cond(Bx, Bx, Bx),
    Assign(Bx, Bx),
    AssignOp(Op, Bx, Bx),
    AssignLogic(Logic, Bx, Bx),
    /// Target, change, and whether the new value is the result.
    Update(Bx, f64, bool),
    Member(Bx, Rc<str>, bool),
    Index(Bx, Bx, bool),
    Call(Bx, Vec<Item>, bool),
}

pub struct Var {
    pub name: String,
    pub place: Place,
}
pub enum Pattern {
    Name(Var),
    List(Vec<Option<Var>>),
    Object(Vec<(Rc<str>, Var)>),
}

pub struct Func {
    pub name: String,
    pub params: Vec<(Pattern, Option<Expr>)>,
    /// Every parameter is a name without a default.
    pub plain: bool,
    /// `...rest`
    pub rest: Option<Var>,
    pub body: Vec<Stmt>,
    /// Slots in one call's environment.
    pub size: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Declare {
    Var,
    Let,
    Const,
}

/// A loop whose body makes functions gets new variables every time round,
/// so those functions remember the right ones.
#[derive(Default)]
pub struct Fresh {
    pub on: bool,
    pub size: usize,
    /// Loop variables copied in before the body and back out after it.
    pub copies: Vec<(Place, usize)>,
}

pub struct Stmt {
    pub line: u32,
    pub st: St,
}
pub enum St {
    Let(Declare, Vec<(Pattern, Option<Expr>)>),
    Fun(Var, Rc<Func>),
    Expr(Expr),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    While(Expr, Box<Stmt>, Fresh),
    DoWhile(Box<Stmt>, Expr, Fresh),
    For {
        init: Option<Box<Stmt>>,
        cond: Option<Expr>,
        step: Vec<Expr>,
        body: Box<Stmt>,
        fresh: Fresh,
    },
    /// The flag is true for `in`, which walks keys.
    ForEach(Pattern, bool, Expr, Box<Stmt>, Fresh),
    Switch(Expr, Vec<(Option<Expr>, Vec<Stmt>)>),
    Block(Vec<Stmt>),
    Return(Option<Expr>),
    Break,
    Continue,
}
