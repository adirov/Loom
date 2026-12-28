use crate::{Preset, Size, SpringCurve, TimingCurve};
use std::sync::OnceLock;

pub const APPEAR_SCALE: f64 = 0.42;
pub const FADE_DURATION: f64 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bubble {
    pub fraction: f64,
    pub scale: f64,
    pub opacity: f64,
    pub radius: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub scale: f64,
    pub opacity: f64,
    pub radius: f64,
    pub moves: bool,
}

fn spring() -> SpringCurve {
    SpringCurve::new(24.5, 0.84)
}

pub fn duration() -> f64 {
    static DURATION: OnceLock<f64> = OnceLock::new();
    *DURATION.get_or_init(|| {
        let spring = spring();
        let mut time = 0.7;
        while time > 0. && spring.remaining(time).abs() <= 0.002 {
            time -= 1. / 120.;
        }
        (time + 1. / 120.).clamp(0.2, 0.7)
    })
}

pub fn frame_count(seconds: f64, count: usize) -> usize {
    if count > 0 {
        return count;
    }
    (seconds * 120.).ceil().clamp(1., 432_000.) as usize + 1
}

pub fn open(index: usize, count: usize) -> f64 {
    if index >= count.saturating_sub(1) {
        1.
    } else {
        1. - spring().remaining(index as f64 / (count - 1) as f64 * duration())
    }
}

pub fn opacity(openness: f64) -> f64 {
    let t = (openness / 0.35).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub fn pill(radius: f64, width: f64, height: f64) -> f64 {
    radius.max((width.min(height) / 2.).floor())
}

pub fn bubble(open: f64, fraction: f64, scale: f64, pill: f64, radius: f64) -> Bubble {
    Bubble {
        fraction,
        scale: scale + (1. - scale) * open,
        opacity: opacity(open),
        radius: pill + (radius - pill) * open,
    }
}

pub fn frame(time: f64, scale: f64, radius: f64, size: Size) -> Option<Bubble> {
    let duration = duration();
    if !(time < duration) {
        return None;
    }
    let count = frame_count(duration, 0);
    let fraction = (time / duration).max(0.);
    let place = fraction * (count - 1) as f64;
    let i = (place as usize).min(count - 2);
    let a = open(i, count);
    let open = a + (open(i + 1, count) - a) * (place - i as f64);
    Some(bubble(open, fraction, scale, pill(radius, size.width, size.height), radius))
}

pub fn fade(time: f64) -> Option<f64> {
    (time < FADE_DURATION).then(|| 1. - TimingCurve::new(Preset::Default.control_points()).value(time / FADE_DURATION))
}

pub fn pose(opened: Option<f64>, closed: Option<f64>, time: f64, still: bool, radius: f64, size: Size) -> Option<Pose> {
    let opened = opened.filter(|_| closed.is_none() || !still)?;
    let alpha = closed.map_or(Some(1.), |closed| fade(time - closed))?;
    let bubble = if still { None } else { frame(time - opened, APPEAR_SCALE, radius, size) };
    Some(Pose {
        scale: bubble.map_or(1., |bubble| bubble.scale),
        opacity: bubble.map_or(1., |bubble| bubble.opacity) * alpha,
        radius: bubble.map_or(radius, |bubble| bubble.radius),
        moves: bubble.is_some() || closed.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_grows_when_it_opens_and_fades_when_it_closes() {
        let shown = |opened, closed, time, still| pose(opened, closed, time, still, 8., Size { width: 160., height: 210. });
        let rest = Pose { scale: 1., opacity: 1., radius: 8., moves: false };
        assert_eq!(shown(None, None, 1., false), None);
        let first = shown(Some(1.), None, 1., false).unwrap();
        assert_eq!([first.scale, first.opacity, first.radius], [APPEAR_SCALE, 0., 80.]);
        assert!(first.moves);
        assert_eq!(shown(Some(1.), None, 2., false), Some(rest));
        assert_eq!(shown(Some(1.), None, 1., true), Some(rest));
        let leaving = shown(Some(1.), Some(2.), 2.1, false).unwrap();
        assert!(leaving.moves && leaving.scale == 1. && (0.01..0.99).contains(&leaving.opacity));
        assert_eq!(shown(Some(1.), Some(2.), 2.2, false), None);
        assert_eq!(shown(Some(1.), Some(2.), 2., true), None);
    }
}
