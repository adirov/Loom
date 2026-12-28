use super::{Frame, Pace, blend};
use loom_motion::Segments;
use loom_vectors::{
    extent::path_bounds,
    geometry::{Rect, Transform},
    path::{CLOSE, CUBIC, LINE, MAX_BYTES, MOVE, Path, QUAD},
};
use std::{fmt::Write, sync::Arc};

pub(super) struct Outline {
    data: Arc<str>,
    run: Option<Run>,
    pub shown: Option<Arc<str>>,
}

struct Run {
    start: Path,
    end: Path,
    pace: Pace,
}

fn parse(data: &str) -> Option<Path> {
    let mut path = Path::parse(data.as_bytes())?;
    for v in path.points.iter_mut().flatten() {
        *v = f64::from(*v as f32);
        if !v.is_finite() {
            return None;
        }
    }
    (!path.verbs.is_empty()).then_some(path)
}

fn bounds(path: &Path) -> Option<Rect> {
    path_bounds(&path.verbs, path.points.iter().copied(), true).ok()?
}

fn refit(path: &mut Path, old: Option<Rect>, new: Option<Rect>, frame: Frame) {
    let (Some(old), Some(new)) = (old, new) else {
        return;
    };
    if old == new {
        return;
    }
    let a = Transform::fit(old, frame.width, frame.height);
    let b = Transform::fit(new, frame.width, frame.height);
    let determinant = b.a * b.d;
    if determinant <= 1e-12 || !determinant.is_finite() {
        return;
    }
    let back = b.d / determinant;
    let scale = a.a * back;
    let x = a.tx * back - b.d * b.tx / determinant;
    let y = a.ty * back - b.a * b.ty / determinant;
    for p in &mut path.points {
        p[0] = f64::from((scale * p[0] + x) as f32);
        p[1] = f64::from((scale * p[1] + y) as f32);
    }
}

pub(in crate::display) fn placed(shown: &str, resting: &str, frame: Frame) -> Option<Frame> {
    let (shown, resting) = (bounds(&parse(shown)?)?, bounds(&parse(resting)?)?);
    let place = Transform::fit(resting, frame.width, frame.height);
    let side = |start: f64, length: f64, whole: f64| {
        if length > 0. { (start, length) } else { (start - whole / 2., whole) }
    };
    let (x, width) = side(place.a * shown.min_x() + place.tx, place.a * shown.width.abs(), frame.width);
    let (y, height) = side(place.d * shown.min_y() + place.ty, place.d * shown.height.abs(), frame.height);
    Some(Frame { x: frame.x + x, y: frame.y + y, width, height })
}

fn encoded(path: &Path) -> Option<Arc<str>> {
    let mut data = String::new();
    let mut points = path.points.iter();
    for &verb in &path.verbs {
        let (letter, count) = match verb {
            MOVE => ('M', 1),
            LINE => ('L', 1),
            QUAD => ('Q', 2),
            CUBIC => ('C', 3),
            CLOSE => ('Z', 0),
            _ => return None,
        };
        data.push(letter);
        for _ in 0..count {
            let &[x, y] = points.next()?;
            if !x.is_finite() || !y.is_finite() {
                return None;
            }
            write!(data, " {x} {y}").ok()?;
        }
        if data.len() > MAX_BYTES {
            return None;
        }
    }
    Some(data.into())
}

impl Run {
    fn sample(&self, now: f64) -> Path {
        interpolate(&self.start, &self.end, self.pace.progress(now))
    }
}

fn interpolate(start: &Path, end: &Path, t: f64) -> Path {
    if t == 1. {
        return end.clone();
    }
    let mut path = start.clone();
    if t != 0. {
        for (a, b) in path
            .points
            .iter_mut()
            .flatten()
            .zip(end.points.iter().flatten())
        {
            *a = f64::from(blend(*a, *b, t) as f32);
        }
    }
    path
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PathTrack {
    pub(in crate::display) frames: Vec<Path>,
    pub(in crate::display) segments: Segments,
    pub(in crate::display) discrete: bool,
}

impl PathTrack {
    pub(crate) fn new<'a>(
        frames: impl Iterator<Item = &'a str>,
        segments: Segments,
    ) -> Option<Self> {
        let frames = frames.map(parse).collect::<Option<Vec<_>>>()?;
        let first = frames.first()?;
        let discrete = frames
            .iter()
            .skip(1)
            .any(|frame| frame.verbs != first.verbs || frame.points.len() != first.points.len());
        Some(Self {
            frames,
            segments,
            discrete,
        })
    }

    pub(crate) fn sample(&self, progress: f64) -> Option<Arc<str>> {
        if !progress.is_finite() {
            return None;
        }
        if self.discrete {
            let count = self.frames.len();
            let index = (progress.clamp(0., 1.) * count as f64) as usize;
            return encoded(&self.frames[index.min(count - 1)]);
        }
        let part = self.segments.sample(progress)?;
        encoded(&interpolate(
            &self.frames[part.from],
            &self.frames[part.to],
            part.fraction,
        ))
    }
}

impl Outline {
    pub fn new(data: &Arc<str>) -> Box<Self> {
        Box::new(Self {
            data: data.clone(),
            run: None,
            shown: None,
        })
    }

    pub fn move_on(&mut self, by: f64) {
        if let Some(run) = &mut self.run {
            run.pace.move_on(by);
        }
    }

    pub fn running(&self) -> bool {
        self.run.is_some()
    }

    fn retarget(
        &self,
        next: &str,
        fits: bool,
        frame: Frame,
        pace: Option<Pace>,
        keeps: bool,
        now: f64,
    ) -> Option<Run> {
        let (mut start, old, pace) = if let Some(pace) = pace {
            if let Some(previous) = &self.run {
                (previous.sample(now), bounds(&previous.end), pace)
            } else {
                let from = parse(&self.data)?;
                let old = bounds(&from);
                (from, old, pace)
            }
        } else if keeps {
            let previous = self.run.as_ref()?;
            (previous.start.clone(), bounds(&previous.end), previous.pace)
        } else {
            return None;
        };
        let end = parse(next)?;
        if start.verbs != end.verbs {
            return None;
        }
        if fits {
            refit(&mut start, old, bounds(&end), frame);
        }
        (start != end).then_some(Run { start, end, pace })
    }

    pub fn look(&mut self, now: f64) {
        self.shown = self.run.as_ref().and_then(|r| encoded(&r.sample(now)));
    }

    #[cfg(test)]
    pub fn aim(
        &mut self,
        next: &Arc<str>,
        fits: bool,
        frame: Frame,
        pace: Option<Pace>,
        keeps: bool,
        now: f64,
    ) {
        self.aim_after(next, fits, frame, pace, keeps, now, 0.);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn aim_after(
        &mut self,
        next: &Arc<str>,
        fits: bool,
        frame: Frame,
        pace: Option<Pace>,
        keeps: bool,
        now: f64,
        tail: f64,
    ) {
        if !Arc::ptr_eq(&self.data, next) && self.data != *next {
            self.run = self.retarget(next, fits, frame, pace, keeps, now);
            self.data = next.clone();
        }
        self.shown = self
            .run
            .as_ref()
            .filter(|r| !r.pace.is_over(now, tail))
            .and_then(|r| encoded(&r.sample(now)));
        if self.shown.is_none() {
            self.run = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_keyframes_interpolate_matching_commands_and_step_between_distinct_shapes() {
        let segments = || Segments::new(2, &Default::default(), Some(loom_motion::Timing::LINEAR));
        let frames = ["M0 0H120V120Z", "M0 0H120V0Z"];
        let track = PathTrack::new(frames.into_iter(), segments()).unwrap();
        let point = |time| parse(&track.sample(time).unwrap()).unwrap().points[2];
        assert_eq!(point(0.), [120., 120.]);
        assert_eq!(point(0.25), [120., 90.]);
        assert_eq!(point(1.), [120., 0.]);
        let shapes = ["M0 0L1 0", "M2 1Q3 4 5 6"];
        let stepped = PathTrack::new(shapes.into_iter(), segments()).unwrap();
        for (time, index) in [(0.49, 0), (0.5, 1), (1., 1)] {
            assert_eq!(parse(&stepped.sample(time).unwrap()), parse(shapes[index]));
        }
        assert!(stepped.sample(f64::NAN).is_none());
    }

    fn linear(now: f64) -> Option<Pace> {
        Some(Pace::new(loom_motion::Curve::named("linear", 1., 0.), now))
    }

    #[test]
    fn moves_the_whole_path_and_retargets_from_the_visible_shape() {
        let start = Arc::from("M0 0L10 0L12 4Z");
        let end = Arc::from("M0 0L20 0L22 4Z");
        let mut outline = Outline::new(&start);
        let frame = Frame::default();
        outline.aim(&end, false, frame, linear(0.), false, 0.);
        assert_eq!(parse(outline.shown.as_deref().unwrap()), parse(&start));
        outline.aim(&start, false, frame, linear(0.5), false, 0.5);
        assert_eq!(
            parse(outline.shown.as_deref().unwrap()),
            parse("M0 0L15 0L17 4Z")
        );
        outline.aim(&start, false, frame, None, false, 1.5);
        assert!(!outline.running());
        assert!(outline.shown.is_none());
    }

    #[test]
    fn a_flat_outline_is_placed_on_its_line() {
        let frame = Frame { x: 5., y: 5., width: 100., height: 40. };
        assert_eq!(placed("M0 0L5 0", "M0 0L10 0", frame), Some(Frame { width: 50., ..frame }));
        assert_eq!(placed("M0 0L0 5", "M0 0L0 10", frame), Some(Frame { height: 20., ..frame }));
    }

    #[test]
    fn a_path_whose_clock_is_moved_goes_on_from_there() {
        let mut outline = Outline::new(&Arc::from("M0 0L10 0"));
        outline.aim(&Arc::from("M0 0L20 0"), false, Frame::default(), linear(0.), false, 0.);
        outline.move_on(0.5);
        outline.look(0.25);
        assert_eq!(parse(outline.shown.as_deref().unwrap()), parse("M0 0L17.5 0"));
    }

    #[test]
    fn fitted_paths_share_the_new_coordinate_space_and_incompatible_verbs_snap() {
        let mut outline = Outline::new(&Arc::from("M0 0L20 10"));
        let frame = Frame {
            width: 100.,
            height: 100.,
            ..Default::default()
        };
        outline.aim(&Arc::from("M0 0L20 20"), true, frame, linear(0.), false, 0.);
        assert_eq!(
            parse(outline.shown.as_deref().unwrap()),
            parse("M0 5L20 15")
        );
        outline.aim(
            &Arc::from("M0 0Q5 5 20 10"),
            false,
            frame,
            linear(0.5),
            false,
            0.5,
        );
        assert!(!outline.running());
    }
}
