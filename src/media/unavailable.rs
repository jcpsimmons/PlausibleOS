//! Hosts without a native audio backend. Editing and saving WAV files still
//! work. Play and Record report why nothing happened.
use super::wave::Wave;

pub(super) enum Output {}
impl Output {
    pub fn open(_: &Wave) -> Result<Self, String> {
        Err("Sound playback needs the Mac app or a browser.".into())
    }
    pub fn seek(&self, _: f64) {
        match *self {}
    }
    pub fn play(&self) -> Result<(), String> {
        match *self {}
    }
    pub fn pause(&self) {
        match *self {}
    }
    pub fn position(&self) -> f64 {
        match *self {}
    }
    pub fn playing(&self) -> bool {
        match *self {}
    }
}

pub(super) enum InputDevice {}
impl InputDevice {
    pub fn record(_: f64) -> Result<Self, String> {
        Err("Recording needs the Mac app.".into())
    }
    pub fn poll(&self) -> Option<(f64, u8)> {
        match *self {}
    }
    pub fn finish(self) -> Result<Wave, String> {
        match self {}
    }
}

/// A private file for the WAV tests.
#[cfg(test)]
pub(super) fn test_file() -> impl std::ops::Deref<Target = std::path::PathBuf> {
    use std::{path::PathBuf, sync::atomic::*};
    struct Take(PathBuf);
    impl std::ops::Deref for Take {
        type Target = PathBuf;
        fn deref(&self) -> &PathBuf {
            &self.0
        }
    }
    impl Drop for Take {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
        }
    }
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let id = SERIAL.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("plausible-wave-{}-{id}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    Take(dir.join("take.wav"))
}
