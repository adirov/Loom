use super::Rgba;
use super::scene::Pen;
use crate::model::Frame;
use loom_motion::effects::{
    FIN_COUNT, STEP_ANGLE, STEP_INTERVAL, STOPPED_ALPHA, fin_alpha, spinner,
};
use loom_motion::policy::PausedLoop;
use loom_motion::{Point, Size};

const FINS: usize = FIN_COUNT as usize;

#[derive(Default)]
pub(super) struct Spinner {
    clock: PausedLoop,
}

impl Spinner {
    pub(super) fn sample(&mut self, now: f64, paused: bool) -> f64 {
        self.clock.follow(paused, now);
        self.clock.time(now)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fins {
    pub(super) first: u32,
    time: f64,
    color: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fin {
    pub ahead: f64,
    pub every: f64,
    pub colors: [Rgba; FINS],
}

impl Fins {
    pub(super) const COUNT: u32 = FIN_COUNT as u32;

    pub(super) fn after(self, shift: u32) -> Self {
        Self { first: self.first + shift, ..self }
    }

    pub(super) fn at(&self, command: usize, start: f64) -> Option<Fin> {
        let fin = command.checked_sub(self.first as usize).filter(|&fin| fin < FINS)?;
        let colors = std::array::from_fn(|phase| ink(self.color, fin as i64, phase as i64));
        Some(Fin { ahead: self.time - start, every: STEP_INTERVAL, colors })
    }
}

fn ink(mut color: Rgba, fin: i64, phase: i64) -> Rgba {
    color[3] *= fin_alpha(FIN_COUNT - fin + phase, 0).max(STOPPED_ALPHA);
    color
}

fn phase(time: f64) -> i64 {
    ((time / STEP_INTERVAL).floor() as i64).rem_euclid(FIN_COUNT)
}

pub(super) fn fins(frame: Frame, color: Rgba, time: f64, moving: bool, pen: &mut Pen<'_>) {
    let (center, from, to, width) = spinner(Size {
        width: frame.width,
        height: frame.height,
    });
    if !(width > 0. && width.is_finite()) || from == to {
        return;
    }
    let phase = phase(time);
    if moving {
        let first = pen.scene().commands.len() as u32;
        pen.turn(Fins { first, time, color }, ((time / STEP_INTERVAL).floor() * STEP_INTERVAL + STEP_INTERVAL - time).max(0.001));
    }
    for index in 0..FIN_COUNT {
        let angle = index as f64 * STEP_ANGLE;
        let (sin, cos) = (angle.sin(), angle.cos());
        let rotate = |p: Point| {
            (
                center.x + (p.x * cos - p.y * sin),
                center.y + (p.x * sin + p.y * cos),
            )
        };
        let (x, y) = rotate(from);
        let (u, v) = rotate(to);
        let path = pen.trace(|tracer| {
            tracer.start([x, y]);
            tracer.line([u, v]);
        });
        pen.round_stroke(frame, path, width, ink(color, index, phase));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_wraps_and_freezes_for_paused_loops() {
        assert_eq!(phase(-0.001), FIN_COUNT - 1);
        assert_eq!(phase(STEP_INTERVAL * FIN_COUNT as f64), 0);
        let mut spinner = Spinner::default();
        assert_eq!(spinner.sample(0.25, true), 0.25);
        assert_eq!(spinner.sample(1.25, false), 0.25);
        assert_eq!(spinner.sample(1.5, false), 0.5);
    }
}
