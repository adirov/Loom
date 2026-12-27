use super::{Shell, effects::Fields, sparks::Random};
use crate::{model::Frame, values::Result};

const LIFETIME: f64 = 8.;
const GROWTH: f64 = 0.4;
const SIDE: f64 = 10. / 9.;
const OUTSET: f64 = 20.;
const REACH: f64 = 35.;
const MOST_BIRTHS: f64 = 100_000.;
const DAY: f64 = 86_400.;
const STREAM: u64 = 3;
const REVEAL: f64 = 0.3;
const HIDE: f64 = 0.4;
const WAKE: f64 = 1. / 30.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MediaDust {
    revealed: bool,
    pub stationary: bool,
    limit: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speck {
    pub x: f64,
    pub y: f64,
    pub side: f64,
    pub alpha: f64,
}

#[derive(Default)]
pub(super) struct Clock {
    pub now: f64,
    delay: f64,
    stopped: bool,
}

impl Clock {
    pub fn advance(&mut self, time: f64, runs: bool) {
        if runs && self.stopped {
            self.delay = time - self.now;
        }
        if runs {
            self.now = time - self.delay;
        }
        self.stopped = !runs;
    }

    pub fn wake(&self) -> Option<f64> {
        (!self.stopped).then_some(WAKE)
    }
}

pub(super) struct Fade {
    target: f64,
    start: f64,
    from: f64,
    pub moves: bool,
    pub drawn: bool,
}

impl Fade {
    pub fn new(dust: MediaDust) -> Self {
        Self { target: dust.shown(), start: 0., from: 0., moves: false, drawn: true }
    }

    pub fn follow(&mut self, dust: MediaDust, time: f64) -> f64 {
        let next = dust.shown();
        let length = if self.target == 0. { REVEAL } else { HIDE };
        let t = ((time - self.start) / length).clamp(0., 1.);
        let opacity = if self.moves && t < 1. { self.from + (self.target - self.from) * t } else { self.target };
        if next != self.target {
            (self.start, self.from, self.target) = (time, opacity, next);
        }
        self.moves = opacity != next;
        self.drawn = true;
        opacity
    }
}

fn twinkle(age: f64) -> f64 {
    if age < 0.25 {
        0.
    } else if age < 0.5 {
        (age - 0.25) * 4.
    } else {
        1. - (age - 0.5) * 4.
    }
}

fn covers(hole: &Shell, [x, y]: [f64; 2]) -> bool {
    let Frame { x: left, y: top, width, height } = hole.frame;
    let (right, bottom) = (left + width, top + height);
    if x < left || y < top || x >= right || y >= bottom {
        return false;
    }
    let (is_left, is_top) = (x < left + width / 2., y < top + height / 2.);
    let [tl, tr, br, bl] = hole.radii;
    let radius = match (is_top, is_left) {
        (true, true) => tl,
        (true, false) => tr,
        (false, true) => bl,
        (false, false) => br,
    };
    let dx = (radius - if is_left { x - left } else { right - x }).max(0.);
    let dy = (radius - if is_top { y - top } else { bottom - y }).max(0.);
    dx * dx + dy * dy <= radius * radius
}

impl MediaDust {
    pub fn read(fields: &Fields<'_>, limit: Option<f64>) -> Result<Option<Self>> {
        if fields.input("style")?.text() != Some("spoiler") {
            return Ok(None);
        }
        let flag = |key| fields.input(key).map(|value| value.truthy());
        Ok(Some(Self { revealed: flag("revealed")?, stationary: flag("stationary")?, limit }))
    }

    fn shown(self) -> f64 {
        if self.revealed { 0. } else { 1. }
    }

    pub fn specks(self, bounds: Frame, time: f64, holes: &[Shell], clip: Frame, mut draw: impl FnMut(Speck)) {
        if bounds.width <= 0. || bounds.height <= 0. {
            return;
        }
        let (outset, density) = if self.stationary { (0., 0.016) } else { (OUTSET, 0.02) };
        let (width, height) = (bounds.width + outset * 2., bounds.height + outset * 2.);
        let births = (width * height * density).min(MOST_BIRTHS).min(self.limit.map_or(f64::INFINITY, |most| most / LIFETIME));
        if births <= 0. || !births.is_finite() || !time.is_finite() {
            return;
        }
        let clock = time % DAY;
        let last = (clock * births).floor() as i64;
        let first = ((clock - LIFETIME) * births).floor() as i64 + 1;
        let middle = [bounds.width / 2., bounds.height / 2.];
        let pulls = [0., 2.4].map(|phase| [
            middle[0] + width * 0.4 * (clock * 0.73 + phase).cos(),
            middle[1] + height * 0.4 * (clock * 0.51 + phase).sin(),
        ]);
        for number in first..=last {
            let mut random = Random::new(STREAM, number);
            let age = clock - number as f64 / births;
            let alpha = (random.spread() + twinkle(age % 1.)).min(1.);
            if alpha <= 0. {
                continue;
            }
            let mut spot = [-outset + random.unit() * width, -outset + random.unit() * height];
            for pull in pulls.iter().filter(|_| !self.stationary) {
                let away = [pull[0] - spot[0], pull[1] - spot[1]];
                let strength = (1. - (away[0] * away[0] + away[1] * away[1]) / (REACH * REACH)).max(0.) * 0.5;
                spot = [spot[0] + away[0] * strength, spot[1] + away[1] * strength];
            }
            if holes.iter().any(|hole| covers(hole, spot)) {
                continue;
            }
            let side = (age / GROWTH).min(1.) * SIDE;
            let [x, y] = spot.map(|at| at - side / 2.);
            let is_inside = side > 0.
                && x >= -outset
                && y >= -outset
                && x + side <= bounds.width + outset
                && y + side <= bounds.height + outset;
            let (x, y) = (bounds.x + x, bounds.y + y);
            let is_near = x < clip.x + clip.width && y < clip.y + clip.height && x + side > clip.x && y + side > clip.y;
            if is_inside && is_near {
                draw(Speck { x, y, side, alpha });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUST: MediaDust = MediaDust { revealed: false, stationary: true, limit: None };
    const AREA: Frame = Frame { x: 10., y: 20., width: 100., height: 80. };

    fn specks(dust: MediaDust, holes: &[Shell]) -> Vec<Speck> {
        let mut found = Vec::new();
        dust.specks(AREA, 40., holes, Frame { x: 0., y: 0., width: 400., height: 400. }, |speck| found.push(speck));
        found
    }

    #[test]
    fn still_dust_stays_on_the_picture_and_moving_dust_passes_its_edge() {
        let is_inside = |speck: &Speck| speck.x >= 10. && speck.y >= 20. && speck.x + speck.side <= 110. && speck.y + speck.side <= 100.;
        let still = specks(DUST, &[]);
        assert!(still.len() > 300 && still.iter().all(is_inside));
        let moving = specks(MediaDust { stationary: false, ..DUST }, &[]);
        assert!(moving.len() > still.len() && !moving.iter().all(is_inside));
        assert!(specks(MediaDust { limit: Some(300.), ..DUST }, &[]).len() < 300);
    }

    #[test]
    fn no_dust_lies_over_a_child_but_its_round_corners_are_free() {
        let hole = Shell { frame: Frame { x: 0., y: 0., width: 100., height: 80. }, radii: [0.; 4], smooth: false };
        assert!(specks(DUST, &[hole]).is_empty());
        let corners = specks(DUST, &[Shell { radii: [40.; 4], ..hole }]);
        assert!(!corners.is_empty() && corners.len() < 100);
    }

    #[test]
    fn dust_leaves_when_it_is_revealed_and_its_clock_stops_with_the_window() {
        let mut fade = Fade::new(DUST);
        assert_eq!(fade.follow(DUST, 1.), 1.);
        let revealed = MediaDust { revealed: true, ..DUST };
        assert_eq!(fade.follow(revealed, 2.), 1.);
        assert!((fade.follow(revealed, 2. + REVEAL / 2.) - 0.5).abs() < 1e-9);
        assert_eq!((fade.follow(revealed, 3.), fade.moves), (0., false));
        let mut clock = Clock::default();
        for (time, runs, now) in [(3., true, 3.), (5., false, 3.), (9., true, 3.), (10., true, 4.)] {
            clock.advance(time, runs);
            assert_eq!(clock.now, now);
        }
    }
}
