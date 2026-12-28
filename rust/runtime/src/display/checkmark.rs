use loom_motion::{Curve, PRESS_DURATION, press_remaining};

#[derive(Default)]
pub(super) struct Checkmark {
    pub drawn: bool,
    pub pose: [f64; 2],
    from: [f64; 2],
    start: Option<f64>,
    on: bool,
}

impl Checkmark {
    fn sample(&self, elapsed: f64) -> [f64; 2] {
        let alpha = if self.on { 1. } else { 0. };
        let scale = if self.on { 1. } else { 0.2 };
        let fade = Curve::named("easeOut", 0.2, 0.).progress(elapsed);
        [
            self.from[0] + (alpha - self.from[0]) * fade,
            scale + (self.from[1] - scale) * press_remaining(elapsed),
        ]
    }

    pub fn playback(&self, time: f64) -> Option<super::Loop> {
        let start = self.start?;
        if self.from == [0., 0.] || time >= start + PRESS_DURATION { return None; }
        let mut tracks = super::finite::Tracks::default();
        tracks.scalar(0, start, 0.2, 255., |elapsed| self.sample(elapsed)[0]);
        tracks.scalar(1, start, PRESS_DURATION, 128., |elapsed| self.sample(elapsed)[1]);
        Some(tracks.play(super::LoopPart::Turn))
    }

    pub fn update(&mut self, on: bool, now: Option<f64>) -> bool {
        self.drawn = true;
        let Some(time) = now.filter(|t| t.is_finite()) else {
            self.start = None;
            self.on = on;
            self.pose = self.sample(PRESS_DURATION);
            return false;
        };
        let mut elapsed = self
            .start
            .map_or(PRESS_DURATION, |start| (time - start).max(0.));
        if self.start.is_none() {
            self.on = on;
            self.start = Some(time - PRESS_DURATION);
        } else if self.on != on {
            self.from = self.sample(elapsed);
            self.on = on;
            self.start = Some(time);
            elapsed = 0.;
        }
        self.pose = self.sample(elapsed);
        elapsed < if on { PRESS_DURATION } else { 0.2 }
    }
}

#[test]
fn checkmark_reverses_from_its_current_pose() {
    let mut mark = Checkmark::default();
    assert!(!mark.update(false, Some(0.)));
    assert_eq!(mark.pose, [0., 0.2]);
    assert!(mark.update(true, Some(1.)));
    assert_eq!(mark.pose[0], 0.);
    assert!(mark.update(true, Some(1.1)));
    let middle = mark.pose;
    assert!(middle[0] > 0. && middle[0] < 1.);
    assert!(mark.update(false, Some(1.1)));
    assert_eq!(mark.pose[0], middle[0]);
    assert!((mark.pose[1] - middle[1]).abs() <= f64::EPSILON);
    assert!(!mark.update(false, Some(1.5)));
    assert_eq!(mark.pose, [0., 0.2]);
}

#[test]
fn checkmark_is_immediate_on_first_draw_and_without_motion() {
    let mut mark = Checkmark::default();
    assert!(!mark.update(true, Some(0.)));
    assert_eq!(mark.pose, [1., 1.]);
    assert!(!mark.update(false, None));
    assert_eq!(mark.pose, [0., 0.2]);
}
