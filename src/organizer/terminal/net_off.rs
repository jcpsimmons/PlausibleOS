//! Stand-in for the browser tab, which can fetch pages but cannot open a
//! socket. The phone book still works. Every call ends at once and says why.
pub use super::address::Address;
use super::telnet::Signal;

pub const CHUNK: usize = 4096;
const OFF: &str = "A browser tab cannot call a board. The Mac, Linux and Windows apps can.";

#[allow(dead_code)] // Only Closed can happen here.
pub enum Event {
    Connected { secure: bool },
    Data(Vec<u8>),
    Signal(Signal),
    Closed(String),
}

#[derive(Default)]
pub struct Trust(());

pub struct Link;
impl Link {
    pub fn dial(_: Address, _: Trust) -> Self {
        Self
    }
    pub fn poll(&self) -> Option<Event> {
        Some(Event::Closed(OFF.into()))
    }
    pub fn send(&self, _: &[u8]) -> bool {
        false
    }
}
