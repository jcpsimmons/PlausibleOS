//! Everything a script can call that it did not write itself. The parser,
//! the interpreter and the guide Pi reads all use this table.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum N {
    Rect,
    Frame,
    Line,
    Circle,
    Ring,
    Ellipse,
    Polygon,
    Text,
    Center,
    Button,
    TextWidth,
    Title,
    Message,
    Timer,
    Menu,
    Close,
    Log,
    Random,
    Now,
    Clock,
    Width,
    Height,
    Number,
    String,
    ParseInt,
    NanTest,
    Array,
    ArrayFrom,
    ArrayIsArray,
    FromCharCode,
    Keys,
    Values,
    Entries,
    IsInteger,
    Floor,
    Ceil,
    Round,
    Trunc,
    Abs,
    Sign,
    Sqrt,
    Sin,
    Cos,
    Tan,
    Atan,
    Atan2,
    Hypot,
    Pow,
    Min,
    Max,
    MathRandom,
    Log10,
    LogE,
    Exp,
}

pub struct Native {
    pub name: &'static str,
    /// Parameter names. One ending in `?` may be left out.
    pub params: &'static str,
    pub id: N,
}
const fn n(name: &'static str, params: &'static str, id: N) -> Native {
    Native { name, params, id }
}

pub const NATIVES: &[Native] = &[
    n("rect", "x, y, w, h, color", N::Rect),
    n("frame", "x, y, w, h, color", N::Frame),
    n("line", "x1, y1, x2, y2, color", N::Line),
    n("circle", "x, y, radius, color", N::Circle),
    n("ring", "x, y, radius, color", N::Ring),
    n("ellipse", "x, y, w, h, color", N::Ellipse),
    n("polygon", "points, color", N::Polygon),
    n("text", "string, x, y, color?, size?", N::Text),
    n("center", "string, x, y, w, h, color?, size?", N::Center),
    n("button", "label, x, y, w, h, id?", N::Button),
    n("textWidth", "string, size?", N::TextWidth),
    n("title", "string", N::Title),
    n("message", "string", N::Message),
    n("timer", "ms", N::Timer),
    n("menu", "name, items", N::Menu),
    n("close", "", N::Close),
    n("log", "values?", N::Log),
    n("console.log", "values?", N::Log),
    n("random", "n", N::Random),
    n("now", "", N::Now),
    n("clock", "", N::Clock),
    n("WIDTH", "", N::Width),
    n("HEIGHT", "", N::Height),
    n("Number", "value", N::Number),
    n("parseFloat", "value", N::Number),
    n("parseInt", "value, base?", N::ParseInt),
    n("String", "value", N::String),
    n("isNaN", "value", N::NanTest),
    n("Number.isNaN", "value", N::NanTest),
    n("Number.isInteger", "value", N::IsInteger),
    n("Array", "length", N::Array),
    n("Array.from", "list, function?", N::ArrayFrom),
    n("Array.isArray", "value", N::ArrayIsArray),
    n("String.fromCharCode", "code", N::FromCharCode),
    n("Object.keys", "object", N::Keys),
    n("Object.values", "object", N::Values),
    n("Object.entries", "object", N::Entries),
    n("Math.floor", "x", N::Floor),
    n("Math.ceil", "x", N::Ceil),
    n("Math.round", "x", N::Round),
    n("Math.trunc", "x", N::Trunc),
    n("Math.abs", "x", N::Abs),
    n("Math.sign", "x", N::Sign),
    n("Math.sqrt", "x", N::Sqrt),
    n("Math.sin", "x", N::Sin),
    n("Math.cos", "x", N::Cos),
    n("Math.tan", "x", N::Tan),
    n("Math.atan", "x", N::Atan),
    n("Math.atan2", "y, x", N::Atan2),
    n("Math.hypot", "x, y", N::Hypot),
    n("Math.pow", "x, y", N::Pow),
    n("Math.min", "values?", N::Min),
    n("Math.max", "values?", N::Max),
    n("Math.random", "", N::MathRandom),
    n("Math.log10", "x", N::Log10),
    n("Math.log", "x", N::LogE),
    n("Math.exp", "x", N::Exp),
];
/// Names that only prefix other names in the table.
pub const NAMESPACES: &[&str] = &["Math", "Object", "console", "Array", "String", "Number"];

/// Functions the desktop calls. A script must define the first.
pub const HANDLERS: &[(&str, &str)] = &[
    ("draw", "w, h"),
    ("onPress", "id"),
    ("onClick", "x, y, button"),
    ("onDrag", "x, y"),
    ("onRelease", "x, y"),
    ("onMove", "x, y"),
    ("onKey", "key"),
    ("onTick", "ms"),
];

pub fn find(name: &str) -> Option<usize> {
    NATIVES.iter().position(|n| n.name == name)
}

/// Names a web page would have, with what to write in their place.
pub fn hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "document" | "window" | "canvas" | "ctx" | "context" | "g" | "screen" => {
            "There is no web page here. Call rect(), circle() and text() directly inside function draw(w, h)."
        }
        "setInterval" | "setTimeout" | "requestAnimationFrame" | "clearInterval" => {
            "Define function onTick() and call timer(ms)."
        }
        "alert" | "prompt" | "confirm" => "Use message(string).",
        "Date" | "performance" => {
            "Use clock(), which returns {year, month, day, hour, minute, second}, or now() for milliseconds."
        }
        "fetch" | "require" | "localStorage" | "XMLHttpRequest" | "WebSocket" | "process" => {
            "Apps have no files and no network."
        }
        "fillRect" | "drawRect" | "fill" | "clear" | "background" => "Use rect(x, y, w, h, color).",
        "fillText" | "drawText" => "Use text(string, x, y, color, size).",
        "Set" | "Map" | "JSON" | "Promise" | "Image" | "Audio" | "Symbol" => {
            "Use plain lists and objects."
        }
        _ => return None,
    })
}
