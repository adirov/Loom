use crate::transforms::{Affine, Matrix};
use crate::{Point, Rect, Size, bezier};
pub const CUBE_KEY: &str = "loom.cube";
pub const CUBE_FADE_KEY: &str = "loom.cubeFade";
pub const CUBE_DURATION: f64 = 0.25;
pub const CUBE_SAMPLES: usize = 60;
pub fn cube_times() -> impl Iterator<Item = f64> {
    (0..=CUBE_SAMPLES).map(|i| i as f64 / CUBE_SAMPLES as f64)
}
pub fn cube_frames(from: f64, to: f64) -> impl Iterator<Item = f64> {
    static FRACTIONS: std::sync::OnceLock<[f64; CUBE_SAMPLES]> = std::sync::OnceLock::new();
    FRACTIONS
        .get_or_init(|| std::array::from_fn(|i| bezier([0.42, 0., 0.58, 1.], (i as f64 + 0.5) / CUBE_SAMPLES as f64)))
        .iter()
        .map(move |t| from + (to - from) * t)
}
pub fn repeats_forever(count: f32, duration: f64) -> bool {
    count >= 1000. || duration == f64::INFINITY
}
pub fn stalled(forever: bool, removed: bool, key: &str) -> bool {
    !forever && (removed || key.starts_with("appear") || key.starts_with("retire"))
}
pub fn restored_speed(speed: Option<f32>) -> f32 {
    speed.filter(|v| *v != 0.).unwrap_or(1.)
}
pub fn resumed(now: f64, offset: f64, speed: f32) -> f64 {
    now - offset / speed as f64
}
pub fn next_mark(current: u32) -> u32 {
    current.wrapping_add(1).max(1)
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PausedLoop {
    begin: f64,
    offset: Option<f64>,
}
impl PausedLoop {
    pub fn is_paused(&self) -> bool {
        self.offset.is_some()
    }
    pub fn follow(&mut self, pauses: bool, now: f64) {
        match (pauses, self.offset) {
            (true, None) => self.offset = Some(now - self.begin),
            (false, Some(t)) => {
                self.begin = resumed(now, t, 1.);
                self.offset = None
            }
            _ => {}
        }
    }
    pub fn time(&self, now: f64) -> f64 {
        self.offset.unwrap_or(now - self.begin)
    }
}
const EVENTS: [i64; 22] = [1, 6, 2, 3, 7, 4, 25, 27, 26, 5, 8, 9, 22, 30, 32, 18, 31, 10, 11, 12, 0, 34];
pub fn kind_code(raw: i64) -> usize {
    EVENTS.iter().position(|&n| raw == n).unwrap_or(20)
}
pub fn event_types(kinds: &[usize]) -> impl Iterator<Item = i64> + '_ {
    EVENTS.into_iter().enumerate().filter_map(|(i, n)| (n != 0 && kinds.contains(&i)).then_some(n))
}
pub const MATRIX_KEY: &str = "loom.kf.matrix";
pub const MARKER: &str = MATRIX_KEY;
pub const MASK_KEY: &str = "loom.kf.maskRect";
pub const MASK_NAME: &str = "loom.kf.mask";
pub const SERIAL_KEY: &str = "loom.kf.serial";
pub const START_KEY: &str = "loom.kf.start";
pub const VERTICES: usize = 12;
pub fn uses_pose_matrices(poses: usize, rects: usize) -> bool {
    poses == rects
}
pub fn translation_offset(xs: &[f64], ys: &[f64], i: usize) -> Option<Point> {
    let x = xs.get(i).copied().unwrap_or(0.);
    let y = ys.get(i).copied().unwrap_or(0.);
    (x != 0. || y != 0.).then_some(Point { x, y })
}
pub fn z_row(x: f64, y: f64, w: f64, s: Size, p: Point) -> Point {
    let scale = |v| if v == 0. { 1. } else { v };
    Point { x: x * scale(s.width) + w * p.x, y: y * scale(s.height) + w * p.y }
}
pub fn reuse_mask(source: Option<i64>, detached: Option<i64>, size: Size, target: Size) -> bool {
    source == detached && size == target
}
pub fn flip(flips: bool, height: f64) -> Affine {
    if flips { Affine([1., 0., 0., -1., 0., height]) } else { Affine::IDENTITY }
}
pub fn animation_begin(begin: f64, start: Option<f64>) -> (Option<f64>, bool) {
    if begin != 0. { (Some(begin), false) } else { (start, start.is_some()) }
}
pub struct PlaybackTarget<'a, T> {
    pub carrier: &'a str,
    pub layer: Option<T>,
    pub flipped_parent: bool,
    pub holds_last_frame: bool,
}
pub fn play<T, C: FnOnce()>(
    targets: &[PlaybackTarget<T>],
    completion: Option<C>,
    event: impl FnOnce() -> bool,
    mut mirror: impl FnMut(&PlaybackTarget<T>, &T, Option<&C>) -> bool,
    forget: impl FnOnce(),
) -> bool {
    let mut played = false;
    let mut pending = completion;
    if event() {
        for t in targets {
            if let Some(layer) = &t.layer
                && mirror(t, layer, pending.as_ref())
            {
                pending = None;
                played = true
            }
        }
        forget()
    }
    if let Some(c) = pending {
        c()
    }
    played
}
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Receiver {
    Field,
    Slot,
    Next,
    Nobody,
}
pub struct SlotPointer {
    pub field: bool,
    pub field_scrolls: bool,
    pub presses: bool,
    pub releases: bool,
    pub blocks_scroll: bool,
}
impl SlotPointer {
    fn receiver(&self, handles: bool) -> Receiver {
        if self.field {
            Receiver::Field
        } else if handles {
            Receiver::Slot
        } else {
            Receiver::Next
        }
    }
    pub fn press(&self) -> Receiver {
        self.receiver(self.presses)
    }
    pub fn release(&self) -> Receiver {
        self.receiver(self.releases)
    }
    pub fn scroll(&self) -> Receiver {
        if self.blocks_scroll {
            Receiver::Nobody
        } else if self.field_scrolls {
            Receiver::Field
        } else {
            Receiver::Next
        }
    }
}
pub struct SlotHit {
    pub ignored: bool,
    pub takes_hits: bool,
    pub passes_background: bool,
}
impl SlotHit {
    pub fn target<T: Eq>(
        &self,
        slot: T,
        p: Point,
        accepts: Option<&dyn Fn(Point) -> bool>,
        route: Option<&dyn Fn(T, Point) -> Option<T>>,
        below: impl FnOnce(Point) -> Option<T>,
    ) -> Option<T> {
        if self.ignored {
            return None;
        }
        if let Some(accepts) = accepts {
            return accepts(p).then_some(slot);
        }
        if !self.takes_hits {
            return None;
        }
        let t = below(p)?;
        if let Some(route) = route {
            return route(t, p);
        }
        (!(self.passes_background && t == slot)).then_some(t)
    }
}
pub fn kept<T>(attached: bool, surface: Option<T>, retained: bool) -> Option<T> {
    surface.filter(|_| attached && retained)
}
pub fn mounted<T>(old: Option<T>, shown: bool, surface: Option<T>, retained: bool) -> Option<T> {
    if !shown {
        None
    } else if retained {
        surface
    } else {
        old
    }
}
pub fn mirror(x: f64, y: f64, size: Size, anchor: Point) -> Matrix {
    if x == 1. && y == 1. {
        return Matrix::IDENTITY;
    }
    let cx = size.width * (0.5 - anchor.x);
    let cy = size.height * (0.5 - anchor.y);
    Matrix::affine(Affine([x, 0., 0., y, cx - cx * x, cy - cy * y]))
}
pub fn mask_anchor(r: Rect, p: Point) -> Point {
    crate::follow::anchor(r, p)
}
