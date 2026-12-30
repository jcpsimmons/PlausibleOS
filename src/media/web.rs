//! Playback through the browser's audio element. It reads the same in-memory
//! PCM container that AVAudioPlayer receives on macOS.
use super::wave::Wave;
use crate::web;

pub(super) struct Output(u32);
impl Output {
    pub fn open(wave: &Wave) -> Result<Self, String> {
        Ok(Self(web::audio_open(&wave.encode())))
    }
    pub fn seek(&self, seconds: f64) {
        web::audio_seek(self.0, seconds);
    }
    pub fn play(&self) -> Result<(), String> {
        web::audio_play(self.0);
        Ok(())
    }
    pub fn pause(&self) {
        web::audio_pause(self.0);
    }
    pub fn position(&self) -> f64 {
        web::audio_position(self.0)
    }
    pub fn playing(&self) -> bool {
        web::audio_playing(self.0)
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        web::audio_close(self.0);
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
