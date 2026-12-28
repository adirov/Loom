use super::effects::{Effects, MaskKind};
use super::list::{empty, inset};
use super::motion::{Paces, Stage, Track};
use super::paint::Paint;
use crate::hashing::Map;
use crate::layout::page::PageLayout;
use crate::layout::style::flag;
use crate::layout::tree::{Kind, NIL, Tree};
use crate::model::Frame;
use crate::session::Session;
use loom_motion::Curve;

#[derive(Clone, Copy)]
pub(crate) struct Update {
    pub curve: Curve,
    pub only_moves: bool,
}

#[derive(Clone, Copy, Default)]
struct Shift {
    carried: [f64; 2],
    slid: [f64; 2],
}

struct Slide {
    track: Track<[f64; 2]>,
    paint: u32,
    shown: [f64; 2],
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Scrolled {
    pub inside: bool,
    pub moved: bool,
    pub carry: [f64; 2],
    pub slide: [f64; 2],
}

#[derive(Default)]
pub(crate) struct Updates {
    pub now: Option<Update>,
    next: Option<Update>,
    pub left: Map<u32, Frame>,
    shifts: Map<u32, Shift>,
    slides: Map<u32, Slide>,
    pub carriers: Vec<u32>,
    offsets: Vec<(u32, [f64; 2])>,
    last_offsets: Vec<(u32, [f64; 2])>,
    pub scrolled: Scrolled,
    pub records: bool,
    pub hidden: Vec<(u32, bool)>,
    pub restructured: bool,
    pub rearranged: bool,
    asked: Option<Update>,
    announced: u64,
}

fn sum(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

pub(crate) fn is_near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
}

impl Updates {
    pub fn begin(&mut self) {
        std::mem::swap(&mut self.offsets, &mut self.last_offsets);
        self.offsets.clear();
        self.scrolled = Scrolled::default();
        self.now = self.next.take();
    }

    pub fn coming(&self) -> Option<Update> {
        self.now.or(self.next)
    }

    pub fn end(&mut self) {
        self.now = None;
        self.left.clear();
        self.shifts.clear();
        self.carriers.clear();
    }

    pub fn forget(&mut self, e: u32) {
        if !self.left.is_empty() {
            self.left.remove(&e);
        }
        if !self.shifts.is_empty() {
            self.shifts.remove(&e);
        }
        if !self.slides.is_empty() {
            self.slides.remove(&e);
        }
    }

    pub fn move_on(&mut self, by: f64, mut moves: impl FnMut(u32) -> bool) {
        for (&e, slide) in &mut self.slides {
            if moves(e) {
                slide.track.move_on(by);
            }
        }
    }

    pub fn is_quiet(&self) -> bool {
        self.now.is_none() && self.left.is_empty() && self.shifts.is_empty() && self.slides.is_empty()
    }

    pub fn slide(&self, e: u32) -> [f64; 2] {
        self.slides.get(&e).map_or([0.0; 2], |slide| slide.shown)
    }

    fn lend(&mut self, update: Update) {
        let Some(known) = self.next else {
            self.next = Some(update);
            return;
        };
        let curve = if known.curve.duration > update.curve.duration { known.curve } else { update.curve };
        self.next = Some(Update { curve, only_moves: update.only_moves && known.only_moves });
    }
}

impl PageLayout {
    pub(crate) fn enter_scroll(&mut self, e: u32, stage: &Stage) -> bool {
        let offset = self.layout.tree.offset(e);
        let offset = [offset.x, offset.y];
        let is_still = self.movers.is_still || stage.is_tracking;
        let paint = self.movers.paint;
        let updates = &mut self.movers.updates;
        updates.offsets.push((e, offset));
        let last = updates.last_offsets.iter().find(|last| last.0 == e);
        updates.scrolled = Scrolled { inside: true, moved: last.is_some_and(|last| last.1 != offset), ..Scrolled::default() };
        if updates.shifts.is_empty() && updates.slides.is_empty() {
            return false;
        }
        let known = updates.slides.remove(&e);
        let mut slide = known.unwrap_or(Slide { track: Track::new([0.0; 2]), paint: 0, shown: [0.0; 2] });
        if let Some(shift) = updates.shifts.get(&e) {
            (updates.scrolled.moved, updates.scrolled.carry) = (false, shift.carried);
            if slide.paint != paint {
                slide.paint = paint;
                if shift.slid != [0.0; 2] {
                    let now = slide.track.value(stage.time);
                    slide.track = Track::new([now[0] - shift.slid[0], now[1] - shift.slid[1]]);
                }
            }
        }
        let curve = updates.now.map(|update| update.curve).filter(|_| !is_still);
        slide.shown = slide.track.aim([0.0; 2], Paces::of(curve, stage.time), false, stage.time);
        updates.scrolled.slide = slide.shown;
        let runs = slide.track.runs();
        if runs {
            updates.slides.insert(e, slide);
        }
        runs
    }

    pub(super) fn exit_carry(&self, mut e: u32, key: u64) -> [f64; 2] {
        let Updates { shifts, left, .. } = &self.movers.updates;
        if shifts.is_empty() || !self.present(e, key) {
            return [0.; 2];
        }
        let tree = &self.layout.tree;
        let mut moved = [0.; 2];
        while e != NIL {
            let node = tree.n(e);
            if matches!(node.kind, Kind::Scroll | Kind::HScroll) {
                let carried = shifts.get(&e).map_or([0.; 2], |shift| shift.carried);
                return if carried == [0.; 2] { carried } else { sum(carried, moved) };
            }
            if tree.is_lazy(e) || node.kind != Kind::List && self.owns_layer(e) {
                break;
            }
            if let Some(old) = left.get(&e) {
                let now = self.layer(e, node.frame);
                moved = sum(moved, [old.x - now.x, old.y - now.y]);
            }
            e = node.parent;
        }
        [0.; 2]
    }

    pub(crate) fn is_carried(&self, e: u32) -> bool {
        let tree = &self.layout.tree;
        let carriers = &self.movers.updates.carriers;
        let mut at = tree.n(e).parent;
        while at != NIL && !matches!(tree.n(at).kind, Kind::Scroll | Kind::HScroll) {
            if carriers.contains(&at) {
                return true;
            }
            at = tree.n(at).parent;
        }
        false
    }

    pub(crate) fn is_hollow(&self, e: u32, kind: Kind, paint: &Paint, effects: &Effects) -> bool {
        let is_frame = matches!(
            kind,
            Kind::VStack
                | Kind::HStack
                | Kind::ZStack
                | Kind::Spacer
                | Kind::Button
                | Kind::List
                | Kind::HList
                | Kind::Grid
                | Kind::Wrap
                | Kind::Fits
                | Kind::Rect
                | Kind::Circle
        );
        is_frame
            && effects.only_motions()
            && paint.opacity == 1.0
            && !(paint.border > 0.0)
            && !paint.clips
            && !self.poses.contains_key(&e)
            && self.fill_ink(kind, paint).1.is_none()
    }

    pub(crate) fn layer(&self, e: u32, frame: Frame) -> Frame {
        if self.paints[e as usize].insets { inset(frame, self.insets(e)) } else { frame }
    }

    pub fn asked_size(&self, e: u32) -> Option<[f64; 2]> {
        let shown = self.movers.shown(e)?.frame;
        let rest = self.layer(e, self.layout.tree.n(e).frame);
        (shown.width != rest.width || shown.height != rest.height).then_some([rest.width, rest.height])
    }

    fn was_hidden(&self, e: u32) -> bool {
        let known = self.movers.updates.hidden.iter().find(|known| known.0 == e);
        known.map_or_else(|| self.layout.tree.style(e).has(flag::HIDDEN), |known| known.1)
    }

    fn was_shown(&self, e: u32) -> bool {
        let tree = &self.layout.tree;
        let ring = tree.n(e).kind == Kind::InfiniteProgress && empty(tree.n(e).frame);
        let mut at = e;
        while at != NIL {
            if self.was_hidden(at)
                || self.paints[at as usize].masks && self.fresh_text_mask(at)
                || ring && at != e && empty(tree.n(at).frame) && self.mask_operand(at).is_some_and(|mask| mask.kind() == MaskKind::Content)
                || at != e && !self.matching.matches_views
                    && self.entrances.pose(at).is_some_and(|pose| pose.opacity <= super::scene::UNSEEN)
            {
                return false;
            }
            at = tree.n(at).parent;
        }
        true
    }

    pub(crate) fn record(&mut self, e: u32, owns: bool) {
        let node = self.layout.tree.n(e);
        let (kind, frame) = (node.kind, node.frame);
        let effects = self.effects.get(&e).map(AsRef::as_ref);
        if kind.transparent() || frame == Frame::default() && effects.and_then(Effects::ring).is_none() || !self.was_shown(e) {
            return;
        }
        let owns = owns || effects.is_some_and(|fx| fx.motions.is_some());
        if !self.movers.motions.contains_key(&e) {
            let layer = self.layer(e, frame);
            let model = self.model(e, kind, &self.paints[e as usize], effects.unwrap_or(Effects::empty()), layer);
            let traits = self.traits_with(e, kind, effects);
            self.movers.add(e, &model, &traits, false);
        }
        if !owns {
            if let Some(motion) = self.movers.motions.get_mut(&e) {
                motion.lent = true;
            }
            self.movers.lending = true;
            self.layout.tree.forget_reach(e);
        }
    }

    pub(crate) fn begin_update(&mut self, session: &Session<'_>) {
        self.entrances.timer_pending = session.has_timers();
        let updates = &mut self.movers.updates;
        updates.asked = session
            .animation()
            .filter(|_| updates.announced != session.revision())
            .map(|curve| Update { curve, only_moves: false });
        let is_asked = updates.asked.is_some();
        updates.records = is_asked;
        updates.rearranged = false;
        updates.hidden.clear();
        self.pinned.clear();
        self.layout.left_offsets.clear();
        let follows = is_asked || self.structural_animation > 0.0;
        self.layout.left_places = follows.then(Vec::new);
    }

    pub(crate) fn announce_update(&mut self, session: &Session<'_>) {
        self.movers.updates.announced = session.revision();
        self.movers.updates.records = false;
        let Some(places) = self.layout.left_places.take() else { return };
        let asked = self.movers.updates.asked.take();
        let grows = |&(e, old): &(u32, Frame)| {
            let node = self.layout.tree.n(e);
            node.kind == Kind::TextField && node.frame.height != old.height
        };
        let is_structural = self.movers.updates.rearranged;
        let structural = (self.structural_animation > 0.0 && (is_structural || places.iter().any(grows)))
            .then(|| Update { curve: Curve::named("easeOut", self.structural_animation, 0.0), only_moves: true });
        let faded = self.queue_row_moves(asked.or(structural).map(|update| update.curve));
        let Some(update) = asked.or(structural) else { return };
        self.entrances.update_duration = self.entrances.update_duration.max(update.curve.duration);
        for (e, old) in places {
            let node = self.layout.tree.n(e);
            if !self.layout.tree.is_live(e) || node.kind.transparent() || !self.was_shown(e) || !faded.is_empty() && self.is_part_of(e, &faded) {
                continue;
            }
            let layer = self.layer(e, old);
            self.movers.updates.left.entry(e).or_insert(layer);
            self.movers.lending = true;
            self.layout.tree.forget_reach(e);
        }
        self.shift_scrolls();
        self.movers.updates.lend(update);
    }

    fn shift_scrolls(&mut self) {
        let offsets = std::mem::take(&mut self.layout.left_offsets);
        for (at, &(scroll, old)) in offsets.iter().enumerate() {
            let tree = &self.layout.tree;
            if !tree.is_live(scroll) || offsets[..at].iter().any(|known| known.0 == scroll) {
                continue;
            }
            let now = tree.offset(scroll);
            let by = [now.x - old.x, now.y - old.y];
            if by == [0.0; 2] {
                continue;
            }
            let held = if tree.n(scroll).kind == Kind::HScroll {
                by[1]
            } else {
                let pinned = self.pinned.iter().find(|pinned| pinned.0 == scroll);
                let drift = pinned.and_then(|(_, rows)| self.drift(scroll, rows));
                drift.unwrap_or(if tree.sticks_to_bottom(scroll) { 0.0 } else { by[1] })
            };
            let slid = by[1] - held;
            let slid = [0.0, if slid.abs() < 0.01 { 0.0 } else { slid }];
            let shift = self.movers.updates.shifts.entry(scroll).or_default();
            shift.carried = sum(shift.carried, [by[0], held]);
            shift.slid = sum(shift.slid, slid);
        }
        self.layout.left_offsets = offsets;
    }

    pub(crate) fn follow_clock(&mut self, e: u32, time_offset: f64) {
        let by = time_offset - self.effects.get(&e).map_or(0.0, |effects| effects.time_offset);
        if by == 0.0 {
            return;
        }
        let tree = &mut self.layout.tree;
        let is_inside = |tree: &Tree, inner: u32| {
            let parent = |&at: &u32| Some(tree.n(at).parent).filter(|&at| at != NIL);
            std::iter::successors(Some(inner), parent).any(|at| at == e)
        };
        self.movers.clocks.leap(tree, e, by);
        let clocks = std::mem::take(&mut self.movers.clocks);
        let follows = |tree: &Tree, inner| is_inside(tree, inner) && !clocks.between(tree, inner, e);
        self.text_rolls.move_on(by, |inner| follows(tree, inner));
        self.text_paths.move_on(by, |inner| follows(tree, inner));
        self.movers.move_on(by, |inner| {
            let moves = follows(tree, inner);
            if is_inside(tree, inner) {
                tree.forget_reach(inner);
            }
            moves
        });
        self.movers.clocks = clocks;
    }

    pub(crate) fn is_in_list(&self, e: u32) -> bool {
        matches!(self.layout.tree.host_kind(e), Some(Kind::List | Kind::HList))
    }
}
