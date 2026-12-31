//! Every sound PlausibleOS makes, synthesized from square waves and noise in
//! the manner of an old console: pitches step, they never glide.
//!
//! A host with a user in front of it calls [`attach`]. Without that, as in
//! tests and snapshots, [`play`] does nothing. Control Panel's Sound switch
//! turns all of it off.
use crate::media::Effect;
use std::{cell::RefCell, collections::HashMap};

const RATE: usize = 22_050;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cue {
    Startup,
    Open,
    Close,
    Minimize,
    Restore,
    Switch,
    Menu,
    Tick,
    Select,
    Press,
    Tap,
    Alert,
    Question,
    Notice,
    Dial,
    Connect,
    HangUp,
    Reply,
    Lift,
    Card,
    Flip,
    Home,
    Deal,
    Reveal,
    Sweep,
    Flag,
    Start,
    Token,
    Gate,
    Crash,
    Throttle,
    Yeti,
    Step,
    Caught,
    Escaped,
}

thread_local! {
    /// None until a host attaches. Each sound is made when first heard.
    static EFFECTS: RefCell<Option<HashMap<Cue, Effect>>> = const { RefCell::new(None) };
    #[cfg(test)]
    static HEARD: RefCell<Vec<Cue>> = const { RefCell::new(vec![]) };
}

pub fn attach() {
    EFFECTS.set(Some(HashMap::new()));
}

pub fn play(cue: Cue) {
    if !crate::control::sound_enabled() {
        return;
    }
    #[cfg(test)]
    HEARD.with_borrow_mut(|heard| heard.push(cue));
    EFFECTS.with_borrow_mut(|effects| {
        if let Some(effects) = effects {
            effects
                .entry(cue)
                .or_insert_with(|| Effect::new(&cue.samples(), RATE))
                .play();
        }
    });
}

/// The cues played on this thread since the last call.
#[cfg(test)]
pub fn heard() -> Vec<Cue> {
    HEARD.take()
}

impl Cue {
    #[cfg(test)]
    const ALL: &[Cue] = &[
        Cue::Startup,
        Cue::Open,
        Cue::Close,
        Cue::Minimize,
        Cue::Restore,
        Cue::Switch,
        Cue::Menu,
        Cue::Tick,
        Cue::Select,
        Cue::Press,
        Cue::Tap,
        Cue::Alert,
        Cue::Question,
        Cue::Notice,
        Cue::Dial,
        Cue::Connect,
        Cue::HangUp,
        Cue::Reply,
        Cue::Lift,
        Cue::Card,
        Cue::Flip,
        Cue::Home,
        Cue::Deal,
        Cue::Reveal,
        Cue::Sweep,
        Cue::Flag,
        Cue::Start,
        Cue::Token,
        Cue::Gate,
        Cue::Crash,
        Cue::Throttle,
        Cue::Yeti,
        Cue::Step,
        Cue::Caught,
        Cue::Escaped,
    ];

    // Later layers start with the first one, so a cue can hold a chord.
    fn layers(self) -> &'static [&'static [Note]] {
        // The const blocks keep these tables in the binary.
        match self {
            // The desktop. Short and quiet, since they are heard all day.
            Cue::Startup => {
                const {
                    &[
                        &[
                            sq(294, 110, 14),
                            sq(440, 110, 14),
                            sq(587, 110, 14),
                            sq(880, 620, 16),
                        ],
                        &[rest(330), sq(587, 620, 9)],
                        &[rest(330), buzz(147, 620, 14)],
                    ]
                }
            }
            Cue::Open => const { &[&[sq(440, 32, 11), sq(587, 32, 11), sq(880, 70, 11)]] },
            Cue::Close => const { &[&[sq(880, 32, 11), sq(587, 32, 11), sq(440, 70, 11)]] },
            Cue::Minimize => {
                const {
                    &[&[
                        sq(784, 28, 10),
                        sq(523, 28, 10),
                        sq(349, 28, 10),
                        sq(233, 60, 11),
                    ]]
                }
            }
            Cue::Restore => {
                const {
                    &[&[
                        sq(233, 28, 10),
                        sq(349, 28, 10),
                        sq(523, 28, 10),
                        sq(784, 60, 11),
                    ]]
                }
            }
            Cue::Switch => const { &[&[sq(523, 22, 8), sq(659, 40, 8)]] },
            Cue::Menu => const { &[&[sq(659, 34, 9)]] },
            Cue::Tick => const { &[&[sq(880, 14, 6)]] },
            Cue::Select => const { &[&[sq(784, 22, 9), sq(1175, 46, 9)]] },
            Cue::Press => const { &[&[sq(587, 20, 10), sq(392, 40, 10)]] },
            Cue::Tap => const { &[&[hiss(3200, 12, 9)]] },
            Cue::Alert => const { &[&[buzz(330, 90, 20), rest(30), buzz(247, 220, 22)]] },
            Cue::Question => const { &[&[sq(587, 80, 14), sq(784, 160, 14)]] },
            Cue::Notice => const { &[&[sq(784, 70, 13), sq(988, 70, 13), sq(1175, 200, 13)]] },
            // A telephone, a modem answering it, and the line going dead.
            Cue::Dial => {
                const {
                    &[
                        &[
                            sq(697, 70, 12),
                            rest(40),
                            sq(770, 70, 12),
                            rest(40),
                            sq(852, 70, 12),
                            rest(40),
                            sq(941, 70, 12),
                        ],
                        &[
                            sq(1209, 70, 9),
                            rest(40),
                            sq(1477, 70, 9),
                            rest(40),
                            sq(1336, 70, 9),
                            rest(40),
                            sq(1209, 70, 9),
                        ],
                    ]
                }
            }
            Cue::Connect => {
                const {
                    &[
                        &[
                            sq(1270, 180, 11),
                            sq(2225, 220, 9),
                            buzz(1200, 160, 10),
                            sq(1800, 260, 8),
                        ],
                        &[rest(400), hiss(5200, 420, 12)],
                    ]
                }
            }
            Cue::HangUp => {
                const {
                    &[&[
                        sq(480, 160, 12),
                        rest(110),
                        sq(480, 160, 12),
                        rest(110),
                        sq(480, 160, 12),
                    ]]
                }
            }
            Cue::Reply => const { &[&[sq(659, 50, 12), sq(988, 50, 12), sq(880, 140, 12)]] },
            // Cards and paper.
            Cue::Lift => const { &[&[hiss(4200, 22, 18)]] },
            Cue::Card => const { &[&[hiss(2600, 26, 26), hiss(1200, 34, 22)]] },
            Cue::Flip => const { &[&[hiss(5200, 22, 18), hiss(3200, 30, 20)]] },
            Cue::Home => const { &[&[sq(784, 45, 18), sq(1175, 120, 18)]] },
            Cue::Deal => {
                const {
                    &[&[
                        hiss(3000, 30, 24),
                        rest(24),
                        hiss(3300, 30, 24),
                        rest(24),
                        hiss(3600, 30, 24),
                        rest(24),
                        hiss(3900, 30, 24),
                        rest(24),
                        hiss(4200, 30, 24),
                        rest(24),
                        hiss(2200, 60, 28),
                    ]]
                }
            }
            Cue::Reveal => const { &[&[sq(698, 26, 14), hiss(3000, 24, 14)]] },
            Cue::Sweep => {
                const {
                    &[&[
                        hiss(1800, 36, 20),
                        hiss(2400, 36, 20),
                        hiss(3200, 36, 20),
                        hiss(4300, 60, 18),
                    ]]
                }
            }
            Cue::Flag => const { &[&[buzz(392, 30, 18), buzz(587, 60, 18)]] },
            // Plausible Ski.
            Cue::Start => const { &[&[sq(392, 60, 30), sq(523, 60, 30), sq(784, 130, 30)]] },
            Cue::Token => const { &[&[sq(988, 55, 26), sq(1319, 170, 26)]] },
            Cue::Gate => {
                const {
                    &[
                        &[
                            sq(523, 60, 26),
                            sq(659, 60, 26),
                            sq(784, 60, 26),
                            sq(1047, 200, 28),
                        ],
                        &[rest(180), sq(659, 200, 14)],
                    ]
                }
            }
            Cue::Crash => {
                const {
                    &[
                        &[
                            hiss(9000, 50, 60),
                            hiss(5000, 70, 52),
                            hiss(2400, 110, 42),
                            hiss(1100, 220, 34),
                        ],
                        &[buzz(150, 60, 40), buzz(98, 80, 38), buzz(62, 180, 36)],
                    ]
                }
            }
            Cue::Throttle => {
                const {
                    &[&[
                        buzz(440, 70, 26),
                        buzz(370, 70, 26),
                        buzz(294, 70, 26),
                        buzz(220, 90, 28),
                        buzz(147, 240, 30),
                    ]]
                }
            }
            Cue::Yeti => {
                const {
                    &[
                        &[
                            buzz(73, 120, 44),
                            buzz(110, 120, 44),
                            buzz(98, 120, 44),
                            buzz(82, 160, 44),
                            buzz(65, 480, 46),
                        ],
                        &[hiss(900, 300, 26), hiss(1500, 220, 30), hiss(700, 480, 26)],
                    ]
                }
            }
            Cue::Step => const { &[&[buzz(82, 35, 40), buzz(55, 90, 38)], &[hiss(700, 60, 24)]] },
            Cue::Caught => {
                const {
                    &[
                        &[
                            sq(494, 130, 28),
                            sq(466, 130, 28),
                            sq(440, 130, 28),
                            sq(415, 130, 28),
                            sq(208, 520, 32),
                        ],
                        &[rest(520), buzz(52, 520, 36)],
                    ]
                }
            }
            Cue::Escaped => {
                const {
                    &[
                        &[
                            sq(523, 90, 26),
                            sq(659, 90, 26),
                            sq(784, 90, 26),
                            sq(1047, 180, 28),
                            sq(784, 90, 26),
                            sq(1047, 520, 30),
                        ],
                        &[
                            rest(270),
                            sq(523, 180, 16),
                            sq(494, 90, 16),
                            sq(659, 520, 18),
                        ],
                        &[
                            rest(270),
                            buzz(131, 180, 24),
                            buzz(98, 90, 24),
                            buzz(131, 520, 26),
                        ],
                    ]
                }
            }
        }
    }

    fn samples(self) -> Vec<i16> {
        let layers = self.layers();
        let length = |notes: &[Note]| notes.iter().map(Note::frames).sum::<usize>();
        let total = layers.iter().map(|l| length(l)).max().unwrap_or(0);
        let mut mix = vec![0.0f32; total];
        for notes in layers {
            let mut at = 0;
            for note in *notes {
                note.add(&mut mix[at..at + note.frames()]);
                at += note.frames();
            }
        }
        mix.iter()
            .map(|v| (v.clamp(-0.9, 0.9) * f32::from(i16::MAX)) as i16)
            .collect()
    }
}

#[derive(Clone, Copy)]
enum Voice {
    Square,
    /// A narrow pulse, rough and full of overtones.
    Buzz,
    /// Noise held for one period, so the pitch sets how coarse it is.
    Hiss,
}

struct Note {
    voice: Voice,
    hz: u32,
    ms: u32,
    /// Percent of full scale.
    level: u32,
}

const fn sq(hz: u32, ms: u32, level: u32) -> Note {
    note(Voice::Square, hz, ms, level)
}
const fn buzz(hz: u32, ms: u32, level: u32) -> Note {
    note(Voice::Buzz, hz, ms, level)
}
const fn hiss(hz: u32, ms: u32, level: u32) -> Note {
    note(Voice::Hiss, hz, ms, level)
}
const fn rest(ms: u32) -> Note {
    note(Voice::Square, 100, ms, 0)
}
const fn note(voice: Voice, hz: u32, ms: u32, level: u32) -> Note {
    Note {
        voice,
        hz,
        ms,
        level,
    }
}

impl Note {
    fn frames(&self) -> usize {
        self.ms as usize * RATE / 1000
    }

    fn add(&self, out: &mut [f32]) {
        let frames = out.len() as f32;
        let edge = RATE as f32 * 0.003;
        let mut phase = 0.0f32;
        let mut noise = 0x5a17u32;
        let mut smooth = 0.0f32;
        for (i, sample) in out.iter_mut().enumerate() {
            let raw = match self.voice {
                Voice::Square => {
                    if phase < 0.5 {
                        1.0
                    } else {
                        -1.0
                    }
                }
                // Balanced, so that a note leaves no thump behind.
                Voice::Buzz => {
                    if phase < 0.2 {
                        1.6
                    } else {
                        -0.4
                    }
                }
                Voice::Hiss => (noise & 0xffff) as f32 / 32768.0 - 1.0,
            };
            phase += self.hz as f32 / RATE as f32;
            if phase >= 1.0 {
                phase -= 1.0;
                noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12_345) >> 1;
            }
            // Round the corners off, as a small speaker would.
            smooth += (raw - smooth) * 0.55;
            let i = i as f32;
            let ends = (i / edge).min((frames - i) / edge).min(1.0);
            let decay = 1.0 - 0.75 * i / frames;
            *sample += smooth * ends * decay * self.level as f32 / 100.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cue_is_audible_short_and_free_of_clicks() {
        for &cue in Cue::ALL {
            let samples = cue.samples();
            let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
            assert!((900..29_600).contains(&peak), "{cue:?} {peak}");
            assert!(samples.len() < RATE * 3 / 2, "{cue:?}");
            assert!(samples[0].unsigned_abs() < 400, "{cue:?}");
            assert!(samples.last().unwrap().unsigned_abs() < 400, "{cue:?}");
        }
    }
}
