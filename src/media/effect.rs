//! One short sound held ready for `sound::play`. Hosts without audio stay
//! silent.
use super::{native::Output, wave::Wave};

/// One sound held ready to play. Playing it again starts it over.
pub(crate) struct Effect(Option<Output>);

impl Effect {
    /// Mono 16-bit samples at `rate` a second.
    pub fn new(samples: &[i16], rate: usize) -> Self {
        let wave = Wave::mono(samples.to_vec(), rate);
        Self(Output::open(&wave).ok())
    }

    pub fn play(&self) {
        if let Some(output) = &self.0 {
            output.seek(0.0);
            // A missing speaker is no reason to interrupt a game.
            let _ = output.play();
        }
    }
}
