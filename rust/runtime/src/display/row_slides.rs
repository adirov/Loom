use super::row_moves::Leaving;
use crate::{
    identity::InstanceId,
    layout::page::PageLayout,
    model::Frame,
};
use loom_motion::{Curve, Point, element_transition::Pose};

const REST: Pose = Pose { opacity: 1., scale: 1., offset: Point { x: 0., y: 0. }, blur_own: 1., blur_radius: 0. };
const NEAR: f64 = 0.25;

pub struct RowSlide {
    pub offset: Option<[f64; 2]>,
    pub fades: bool,
    pub height: Option<f64>,
    pub start: f64,
    pub curve: Curve,
}

#[derive(Clone, Copy)]
struct Run {
    from: f64,
    start: f64,
    curve: Curve,
}

impl Run {
    fn value(&self, end: f64, time: f64) -> Option<f64> {
        let passed = time - self.start;
        (passed < self.curve.duration).then(|| end + (self.from - end) * (1. - self.curve.progress(passed)))
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Slide {
    offset: Option<([f64; 2], Run)>,
    fade: Option<Run>,
    height: Option<Run>,
}

impl Slide {
    pub fn add(&mut self, new: RowSlide) {
        let run = |from, curve| Run { from, start: new.start, curve };
        if let Some([x, y]) = new.offset {
            self.offset = (x.abs().max(y.abs()) > NEAR).then(|| ([x, y], run(1., new.curve)));
        }
        if new.fades {
            self.fade = Some(run(0., Curve::named("easeOut", new.curve.duration, 0.)));
        }
        if let Some(height) = new.height {
            self.height = Some(run(height, new.curve));
        }
    }

    fn retarget(&mut self, mut new: RowSlide) {
        let shown = self.pose(None, new.start);
        if let (Some(pose), Some(offset)) = (shown, new.offset.as_mut()) {
            offset[0] += pose.offset.x;
            offset[1] += pose.offset.y;
        }
        let continues = new.fades && self.fade.is_some();
        self.add(new);
        if continues && let (Some(pose), Some(fade)) = (shown, self.fade.as_mut()) {
            fade.from = pose.opacity;
        }
    }

    pub fn moves(&self, time: f64) -> bool {
        [self.offset.map(|(_, run)| run), self.fade, self.height].into_iter().flatten().any(|run| run.value(0., time).is_some())
    }

    pub fn interval(&self) -> Option<[f64; 2]> {
        if self.height.is_some() { return None; }
        [self.offset.map(|(_, run)| run), self.fade].into_iter().flatten()
            .map(|run| [run.start, run.start + run.curve.duration])
            .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])
    }

    pub fn travels(&self) -> bool {
        self.offset.is_some() || self.height.is_some()
    }

    pub fn pose(&self, own: Option<Pose>, time: f64) -> Option<Pose> {
        if !self.moves(time) {
            return own;
        }
        let own = own.unwrap_or(REST);
        let [x, y] = self.offset.and_then(|(by, run)| run.value(0., time).map(|left| by.map(|by| by * left))).unwrap_or_default();
        let opacity = self.fade.and_then(|run| run.value(1., time)).unwrap_or(1.);
        Some(Pose { opacity: own.opacity * opacity, offset: Point { x: own.offset.x + x, y: own.offset.y + y }, ..own })
    }
}

impl PageLayout {
    pub(crate) fn slide_rows(&mut self, slides: impl IntoIterator<Item = (InstanceId, RowSlide)>) -> bool {
        self.ensure_by_identity();
        let mut moves = false;
        for (id, slide) in slides {
            let Some(e) = self.live(id) else { continue };
            if slide.offset.is_some() {
                self.movers.updates.cancel_parent_slide(&self.layout.tree, e);
            }
            let row = self.entrances.slides.entry(e).or_default();
            if self.entrances.hosted { row.retarget(slide); } else { row.add(slide); }
            self.entrances.invalidate_loop(e);
            self.repaint(e);
            moves = true;
        }
        moves
    }

    pub(crate) fn watch_leaving_row(&mut self, id: InstanceId) -> bool {
        let is_new = !self.row_moves.watched.contains(&id);
        if is_new {
            self.row_moves.watched.push(id);
        }
        is_new
    }

    pub(crate) fn fade_leaving_row(&mut self, id: InstanceId, place: [f64; 2], start: f64, seconds: f64) {
        let curve = Curve::named("easeOut", seconds, 0.);
        self.row_moves.ghosts.push((Leaving { id, curve, place, under: None }, start));
    }

    pub(crate) fn drop_leaving_rows(&mut self, ids: Vec<InstanceId>) {
        self.row_moves.watched.retain(|id| !ids.contains(id));
        self.row_moves.ghosts.retain(|(leaving, _)| !ids.contains(&leaving.id));
        self.row_moves.dropped.extend(ids);
    }

    pub(super) fn begin_slides(&mut self, time: f64) -> bool {
        let slides = &mut self.entrances.slides;
        if slides.is_empty() {
            return false;
        }
        self.entrances.time = time;
        slides.retain(|_, slide| slide.moves(time));
        for (&e, _) in slides.iter().filter(|(_, slide)| slide.travels()) {
            self.entrances.paths.insert_way(&self.layout.tree, e);
        }
        !self.entrances.slides.is_empty()
    }

    #[inline(always)]
    pub(super) fn watches_leaving(&self, e: u32) -> bool {
        !self.row_moves.watched.is_empty() && self.is_watched_row(e)
    }

    #[cold]
    fn is_watched_row(&self, e: u32) -> bool {
        self.row_moves.watched.contains(&self.identity(e))
    }

    #[inline(always)]
    pub(super) fn slid_cut(&self, e: u32) -> Option<Frame> {
        if self.entrances.slides.is_empty() { None } else { self.cut_of(e) }
    }

    #[cold]
    fn cut_of(&self, e: u32) -> Option<Frame> {
        if self.row_moves.cut == Some(e) {
            return None;
        }
        let run = self.entrances.slides.get(&e)?.height?;
        let own = self.layout.tree.n(e).frame;
        let time = self.entrances.time;
        let height = run.value(own.height, time)?;
        let shift = self.entrances.pose(e).map_or(Point { x: 0., y: 0. }, |pose| pose.offset);
        Some(Frame { x: own.x - own.width + shift.x, y: own.y + shift.y, width: own.width * 3., height })
    }
}
