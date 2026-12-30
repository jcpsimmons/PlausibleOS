//! Native ports of the waveform paths of SONIC/MPLAYER and SOUNDREC.
//! Device operations run in AVFAudio. Windows MCI commands, display math,
//! sample editing, dialog controls and WAV storage are implemented in Rust.

mod confirm;
mod controls;
mod effect;
#[cfg_attr(target_family = "wasm", path = "media/web.rs")]
#[cfg_attr(
    not(any(target_os = "macos", target_family = "wasm")),
    path = "media/unavailable.rs"
)]
mod native;
mod recorder;
mod track;
mod wave;

pub(crate) use effect::Effect;
pub use recorder::SoundRecorder;

use crate::{api::*, control::system_color as sys, gdi::*};
use controls::{Cmd, Controls, Panel, Request};
use native::Output;
use std::path::{Path, PathBuf};
use wave::{Wave, scale};

#[derive(Default)]
struct Transport {
    wave: Wave,
    frame: usize,
    output: Option<Output>,
    paused: bool,
    path: Option<PathBuf>,
}
impl Transport {
    fn name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "(Untitled)".to_string())
    }
    fn load(&mut self, path: &Path) -> Result<(), String> {
        let wave = Wave::read(path)?;
        *self = Self {
            wave,
            path: Some(path.into()),
            ..Self::default()
        };
        Ok(())
    }
    fn playing(&self) -> bool {
        self.output.is_some() && !self.paused
    }
    // MPLAYER.C UpdateDisplay first asks MCIWAVE for a position and
    // total length in milliseconds, then scales to the logical bar range.
    fn mci_slider(&self) -> usize {
        scale(
            self.wave.ms(self.frame),
            Panel::Media.range(),
            self.wave.ms(self.wave.frames()),
        )
    }
    fn seek_mci(&mut self, value: usize) {
        let ms = scale(
            value,
            self.wave.ms(self.wave.frames()),
            Panel::Media.range(),
        );
        // MCIWAVE/MCIWAVE.C time2bytes and RoundedBytePosition round
        // to the nearest byte first, then truncate to nBlockAlign.
        let align = self.wave.channels * self.wave.bits / 8;
        let bytes = scale(ms, self.wave.rate * align, 1000);
        if self.paused {
            // MCI.C SeekMCI leaves a non-playing device stopped.
            self.stop();
        }
        self.seek(bytes / align);
    }
    fn frame_at(&self, seconds: f64) -> usize {
        ((seconds * self.wave.rate as f64).round() as usize).min(self.wave.frames())
    }

    // MPLAYER/MCI.C PlayMCI, PauseMCI, StopMCI and SeekMCI.
    // SOUNDREC/SOUNDREC.C ID_PLAYBTN rewinds when already at the end.
    fn play(&mut self) -> Result<(), String> {
        if self.wave.frames() == 0 || self.playing() {
            return Ok(());
        }
        if self.frame >= self.wave.frames() {
            self.seek(0);
        }
        if let Some(output) = &self.output {
            output.play()?;
        } else {
            let output = Output::open(&self.wave)?;
            output.seek(self.frame as f64 / self.wave.rate as f64);
            output.play()?;
            self.output = Some(output);
        }
        self.paused = false;
        Ok(())
    }
    fn pause(&mut self) {
        if let Some(output) = &self.output {
            output.pause();
            self.frame = self.frame_at(output.position());
            self.paused = true;
        }
    }
    fn stop(&mut self) {
        if let Some(output) = self.output.take() {
            self.frame = self.frame_at(output.position());
        }
        self.paused = false;
    }
    fn seek(&mut self, frame: usize) {
        self.frame = frame.min(self.wave.frames());
        if let Some(output) = &self.output {
            output.seek(self.frame as f64 / self.wave.rate as f64);
        }
    }
    // MPLAYER.C UpdateDisplay rewinds on completion, SOUNDREC/WAVE.C
    // WaveOutDone leaves the cursor at the end of the sound.
    fn poll(&mut self, rewind: bool) -> bool {
        if let Some(output) = &self.output
            && !self.paused
        {
            if !output.playing() {
                self.output = None;
                self.frame = if rewind { 0 } else { self.wave.frames() };
                return true;
            }
            self.frame = self.frame_at(output.position());
        }
        false
    }
}

fn step(position: usize, delta: i32, line: usize, page: usize, max: usize) -> usize {
    let amount = if delta.abs() == 1 { line } else { page };
    if delta < 0 {
        position.saturating_sub(amount)
    } else {
        (position + amount).min(max)
    }
}

fn help(about: &'static str) -> Menu {
    (
        "&Help",
        vec![
            Item::new("&Contents", "help"),
            Item::new("&Search for Help on...", "search"),
            Item::new("&How to use Help", "usage"),
            Item::sep(),
            Item::new(about, "about"),
        ],
    )
}

pub struct MediaPlayer {
    transport: Transport,
    controls: Controls,
    tracks: bool,
    pending_scroll: Option<usize>,
}

impl Default for MediaPlayer {
    fn default() -> Self {
        Self {
            transport: Transport::default(),
            controls: Controls::new(Panel::Media),
            tracks: true,
            pending_scroll: None,
        }
    }
}

impl MediaPlayer {
    fn enabled(t: &Transport, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Play => t.wave.frames() > 0 && !t.playing(),
            Cmd::Pause | Cmd::Stop => t.output.is_some(),
            // UpdateMCI queries whether the device supports eject. A
            // local WAV is a file, not a removable MCI device.
            _ => false,
        }
    }
    // MPLAYER.C MPlayerDlgProc WM_COMMAND, WM_TIMER and WM_HSCROLL.
    fn dispatch(&mut self, e: Event) -> Result<Action, String> {
        let t = &mut self.transport;
        match e {
            Event::Command("open" | "device") => return Ok(Action::Open),
            Event::Command("exit") => return Ok(Action::Close),
            Event::Command("time") => self.tracks = false,
            Event::Command("tracks") => self.tracks = true,
            Event::Command("about") => {
                let info = if t.path.is_some() {
                    t.wave.info()
                } else {
                    "Waveform Audio".into()
                };
                return Ok(Action::Message(
                    "Media Player".into(),
                    format!("Media Player\n{info}"),
                ));
            }
            Event::Key(Key::F(1), _) | Event::Command("help" | "search" | "usage") => {
                let help = concat!(
                    "Open a mono or stereo 8-bit or 16-bit PCM WAV file.\n",
                    "Use Play, Pause and Stop to control playback.\n",
                    "Drag the slider, or use Left, Right, Home and End.\n",
                    "Select Time from the Scale menu to see elapsed seconds.",
                );
                return Ok(Action::Message("Media Player Help".into(), help.into()));
            }
            Event::Key(Key::Char('o'), m) if m.shortcut() => return Ok(Action::Open),
            Event::Tick(_) => {
                // MPLAYER.C UpdateDisplay rewinds a stopped or paused
                // device positioned at EOF as well as a completed play.
                if t.poll(true) {
                    self.controls.focus(Cmd::Play);
                } else if !t.playing()
                    && t.frame > 0
                    && t.frame == t.wave.frames()
                    && !self.controls.tracking()
                {
                    t.seek(0);
                }
            }
            _ => (),
        }
        let pos = self.pending_scroll.unwrap_or_else(|| t.mci_slider());
        let release = matches!(e, Event::Up(_, _, Mouse::Left, _));
        if matches!(e, Event::Blur) {
            self.pending_scroll = None;
        }
        let req = self.controls.event(e, pos, |cmd| Self::enabled(t, cmd));
        if release && let Some(value) = self.pending_scroll.take() {
            t.seek_mci(value);
        }
        match req {
            Request::Button(Cmd::Play) => {
                t.play()?;
                self.controls.focus(Cmd::Pause);
            }
            Request::Button(Cmd::Pause) => {
                if t.paused {
                    t.play()?;
                    self.controls.focus(Cmd::Pause);
                } else {
                    t.pause();
                    self.controls.focus(Cmd::Play);
                }
            }
            Request::Button(Cmd::Stop) if t.output.is_some() => {
                t.stop();
                self.controls.focus(Cmd::Play);
            }
            Request::Step(delta) => {
                // MPLAYER.H SCROLL_GRANULARITY = 1/128 and BIGGRAN = 1/16.
                let new = if self.tracks && delta.abs() == 2 {
                    // MCI.C SkipTrackMCI. Track one is also the last
                    // on MCIWAVE, so Page Down cannot advance.
                    if delta > 0 {
                        return Ok(Action::None);
                    }
                    0
                } else {
                    step(pos, delta, 32, 256, 4096)
                };
                // SB_ENDSCROLL commits the last position, even if
                // several line/page requests arrived during capture.
                if self.controls.tracking() {
                    self.pending_scroll = Some(new);
                } else {
                    t.seek_mci(new);
                }
            }
            Request::Seek(value) => t.seek_mci(value),
            _ => (),
        }
        Ok(Action::None)
    }
}
impl App for MediaPlayer {
    fn title(&self) -> String {
        let t = &self.transport;
        if t.path.is_none() {
            return "Media Player".into();
        }
        let status = if t.paused {
            "paused"
        } else if t.playing() {
            "playing"
        } else {
            "stopped"
        };
        format!("Media Player - {} ({status})", t.name())
    }
    fn menus(&self) -> Vec<Menu> {
        vec![
            (
                "&File",
                vec![
                    Item::new("&Open...", "open"),
                    Item::sep(),
                    Item::new("E&xit", "exit"),
                ],
            ),
            (
                "&Device",
                vec![Item::new("&Waveform Audio...", "device").checked(self.path().is_some())],
            ),
            (
                "&Scale",
                vec![
                    Item::new("&Time", "time").checked(!self.tracks),
                    Item::new("T&racks", "tracks").checked(self.tracks),
                ],
            ),
            help("&About Media Player..."),
        ]
    }
    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, _: u64) {
        c.fill(r, sys(15));
        let t = &self.transport;
        track::draw(c, r, t.wave.ms(t.wave.frames()), self.tracks);
        let position = self.pending_scroll.unwrap_or_else(|| t.mci_slider());
        self.controls
            .draw(c, r, active, position, |cmd| Self::enabled(t, cmd));
    }
    fn event(&mut self, e: Event, _: i32, _: i32) -> Action {
        self.dispatch(e)
            .unwrap_or_else(|message| Action::Message("Media Player".into(), message))
    }
    fn path(&self) -> Option<&Path> {
        self.transport.path.as_deref()
    }
    fn load(&mut self, path: &Path) -> Result<(), String> {
        self.transport.load(path)?;
        self.pending_scroll = None;
        self.controls.cancel();
        self.controls.focus(Cmd::Play);
        Ok(())
    }
    fn extensions(&self) -> Vec<&'static str> {
        vec!["wav"]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mci_wave_is_one_track_and_time_scale_scrolls_by_sixteenths() {
        let temp = native::test_file();
        crate::kernel::write_file(&temp, &Wave::silent(8).encode()).unwrap();
        let mut app = MediaPlayer::default();
        app.load(&temp).unwrap();
        assert!(app.tracks);
        assert!(app.title().ends_with("take.wav (stopped)"));
        app.dispatch(Event::Key(Key::PageDown, Mods::default()))
            .unwrap();
        assert_eq!(app.transport.frame, 0);
        app.dispatch(Event::Command("time")).unwrap();
        app.dispatch(Event::Key(Key::PageDown, Mods::default()))
            .unwrap();
        assert_eq!(app.transport.frame, 11025);
        app.dispatch(Event::Key(Key::End, Mods::default())).unwrap();
        assert_eq!(app.transport.frame, 8 * 22050);
        app.dispatch(Event::Tick(1)).unwrap();
        assert_eq!(app.transport.frame, 0);
        assert!(app.transport.output.is_none());
    }

    #[test]
    fn notched_scrollbar_seeks_only_at_end_scroll() {
        let mut app = MediaPlayer::default();
        app.transport.wave = Wave::silent(1);
        let m = Mods::default();
        app.dispatch(Event::Down(33, 30, Mouse::Left, m, 1))
            .unwrap();
        app.dispatch(Event::Move(198, 30, m)).unwrap();
        assert!(app.controls.tracking());
        assert_eq!(app.transport.frame, 0);
        app.dispatch(Event::Up(198, 30, Mouse::Left, m)).unwrap();
        assert_eq!(app.transport.frame, 11025);
        assert!(!app.controls.tracking());
        assert!(app.transport.output.is_none());
    }
    #[test]
    fn held_arrow_repeats_until_release_but_stops_when_pointer_leaves() {
        let mut app = MediaPlayer::default();
        app.transport.wave = Wave::silent(8);
        let m = Mods::default();
        app.dispatch(Event::Down(381, 30, Mouse::Left, m, 1))
            .unwrap();
        assert_eq!(app.pending_scroll, Some(32));
        app.dispatch(Event::Tick(100)).unwrap();
        assert_eq!(app.pending_scroll, Some(64));
        app.dispatch(Event::Move(386, 45, m)).unwrap();
        app.dispatch(Event::Tick(200)).unwrap();
        assert_eq!(app.pending_scroll, Some(64));
        assert_eq!(app.transport.frame, 0);
        app.dispatch(Event::Up(386, 45, Mouse::Left, m)).unwrap();
        // 64/4096 of 8 seconds is 125 ms. 5,512.5 bytes round up,
        // then RoundedBytePosition discards the partial frame.
        assert_eq!(app.transport.frame, 2756);
        assert_eq!(app.pending_scroll, None);
        assert!(!app.controls.tracking());
    }
    #[test]
    fn media_player_rounds_to_milliseconds_before_aligning_to_a_frame() {
        let mut t = Transport {
            wave: Wave::silent(1),
            ..Transport::default()
        };
        t.seek_mci(32);
        // 1/128 second rounds to 8ms, then 352.8 bytes to 352.
        assert_eq!(t.frame, 176);
        assert_eq!(t.mci_slider(), 33);
    }
}
