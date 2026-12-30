//! Stand-in for builds without the `apps` feature. Packages can be read and
//! listed. Running one reports why it cannot start.
use super::{Manifest, Package, io::Io};
use crate::gdi::Canvas;

pub const MEMORY_LIMIT: usize = 0;
pub const CALL_FUEL: u64 = 1;
const OFF: &str = "This build of PlausibleOS cannot run apps.";

pub(super) fn validate(_manifest: &Manifest, _wasm: &[u8]) -> Result<(), String> {
    Ok(())
}

pub(super) enum Guest {}
impl Guest {
    pub fn start(_package: &Package, _io: Io) -> Result<Self, String> {
        Err(OFF.into())
    }
    pub fn io(&self) -> &Io {
        match *self {}
    }
    pub fn io_mut(&mut self) -> &mut Io {
        match *self {}
    }
    pub fn take_spent(&mut self) -> u64 {
        match *self {}
    }
    pub fn event(&mut self, _kind: i32, _a: [i32; 4]) -> Result<i32, String> {
        match *self {}
    }
    pub fn draw(&mut self, _canvas: Canvas) -> (Option<Canvas>, Result<(), String>) {
        match *self {}
    }
}
