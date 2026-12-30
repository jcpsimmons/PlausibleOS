//! The language Pi writes apps in: a small subset of JavaScript. The parser
//! runs twice, once here so Pi gets build errors with line numbers, and once
//! inside the prebuilt WebAssembly guest (sdk/apps/script), which compiles
//! this same directory. Only the guest executes a script. No script code
//! ever runs outside the app sandbox.
pub mod ast;
pub mod natives;
pub mod parse;
pub mod resolve;
#[cfg(any(test, target_arch = "wasm32"))]
pub mod run;
#[cfg(test)]
mod tests;

/// Longest script the guest has room for.
pub const SCRIPT_LIMIT: usize = 32 * 1024;

/// A mistake in a script, at build time or while it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub line: u32,
    pub text: String,
}
impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Line {}: {}", self.line, self.text)
    }
}
pub fn fault<T>(line: u32, text: impl Into<String>) -> Result<T, Box<Fault>> {
    Err(Box::new(Fault {
        line,
        text: text.into(),
    }))
}

/// Parse a script and resolve every name in it.
pub fn compile(source: &str) -> Result<ast::Program, Box<Fault>> {
    if source.len() > SCRIPT_LIMIT {
        return fault(
            1,
            format!("The script is longer than {SCRIPT_LIMIT} bytes."),
        );
    }
    resolve::program(parse::program(source)?)
}

/// Identifies the interpreter source. The guest carries the value it was
/// built from, and a test compares the two so a stale module cannot ship.
pub const VERSION: u64 = {
    let mut h = 0xcbf2_9ce4_8422_2325;
    h = hash(h, include_bytes!("mod.rs"));
    h = hash(h, include_bytes!("ast.rs"));
    h = hash(h, include_bytes!("natives.rs"));
    h = hash(h, include_bytes!("parse.rs"));
    h = hash(h, include_bytes!("resolve.rs"));
    h = hash(h, include_bytes!("run.rs"));
    hash(h, include_bytes!("../../../sdk/apps/script/src/lib.rs"))
};
/// FNV-1a.
pub const fn hash(mut h: u64, bytes: &[u8]) -> u64 {
    let mut i = 0;
    while i < bytes.len() {
        h = (h ^ bytes[i] as u64).wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    h
}

/// The guest's script slot starts with this, then VERSION and the script's
/// length, both little endian. The builder finds it and writes the script.
pub const SLOT_MAGIC: [u8; 16] = *b"PlausibleScript\x01";
pub const SLOT_HEADER: usize = 16 + 8 + 4;
