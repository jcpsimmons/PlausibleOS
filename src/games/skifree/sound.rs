//! What a run sounds like: the cues each step sets off.
use super::logic::{Run, State, YETI_SPAWN_GAP};
use crate::sound::Cue;

/// What a step can change, to compare the run before and after.
#[derive(Clone, Copy)]
pub struct Before {
    tokens: u32,
    gates: u32,
    falls: u32,
    throttled: bool,
    yeti: bool,
}

impl Before {
    pub fn new(run: &Run) -> Self {
        Self {
            tokens: run.tokens,
            gates: run.gates,
            falls: run.falls,
            throttled: run.throttled(),
            yeti: run.yeti.is_some(),
        }
    }

    /// The end of a run drowns out anything else that step did.
    pub fn cues(self, run: &Run) -> Vec<Cue> {
        match run.state {
            State::Caught => return vec![Cue::Caught],
            State::Escaped => return vec![Cue::Escaped],
            State::Playing => {}
        }
        [
            (run.tokens > self.tokens, Cue::Token),
            (run.gates > self.gates, Cue::Gate),
            (run.falls > self.falls, Cue::Crash),
            (run.throttled() && !self.throttled, Cue::Throttle),
            (run.yeti.is_some() && !self.yeti, Cue::Yeti),
        ]
        .into_iter()
        .filter_map(|(happened, cue)| happened.then_some(cue))
        .collect()
    }
}

/// Seconds between the yeti's footsteps. They quicken as he closes in.
pub fn stride(run: &Run) -> Option<f32> {
    let gap = run.y - run.yeti?.y;
    Some(0.18 + 0.52 * (gap / YETI_SPAWN_GAP).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::super::logic::{Keys, YETI_AT};
    use super::*;

    #[test]
    fn a_step_plays_what_it_changed() {
        let mut run = Run::new(1);
        let before = Before::new(&run);
        assert!(before.cues(&run).is_empty());
        run.tokens += 1;
        run.falls += 1;
        run.throttle = 1.0;
        assert_eq!(before.cues(&run), [Cue::Token, Cue::Crash, Cue::Throttle]);
        assert!(Before::new(&run).cues(&run).is_empty());
        run.state = State::Caught;
        assert_eq!(before.cues(&run), [Cue::Caught]);
        run.state = State::Escaped;
        assert_eq!(before.cues(&run), [Cue::Escaped]);
    }

    #[test]
    fn the_yeti_wakes_once_and_his_steps_quicken() {
        let mut run = Run::new(1);
        assert_eq!(stride(&run), None);
        run.y = YETI_AT;
        let before = Before::new(&run);
        run.step(Keys::default(), 0.04);
        assert!(before.cues(&run).contains(&Cue::Yeti));
        let far = stride(&run).unwrap();
        run.yeti.as_mut().unwrap().y = run.y - 40.0;
        assert!(stride(&run).unwrap() < far);
    }
}
