use super::effects::{Effects, MaskKind};
use super::list::{EVERYWHERE, empty, inset};
use super::motion::{Paces, Stage, Track};
use crate::hashing::Map;
use crate::layout::page::PageLayout;
use crate::layout::style::flag;
use crate::layout::tree::{Kind, NIL, Tree, bit};
use crate::model::Frame;
use crate::session::Session;
use loom_motion::Curve;

const AT_ONCE: f64 = 0.001;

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
    pub suppress_rows: bool,
    pub rigid_rows: bool,
    next: Option<Update>,
    left: Map<u32, Frame>,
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

pub(super) fn is_inside_row(tree: &Tree, e: u32) -> bool {
    let (mut at, mut is_deeper) = (tree.n(e).parent, false);
    while at != NIL {
        if is_deeper && tree.is_lazy(at) {
            return true;
        }
        is_deeper |= !tree.n(at).kind.transparent();
        at = tree.n(at).parent;
    }
    false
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

    pub(super) fn end(&mut self) {
        self.now = None;
        self.left.clear();
        self.shifts.clear();
        self.carriers.clear();
    }

    pub(super) fn forget(&mut self, e: u32) {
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

    pub(super) fn note_left(&mut self, e: u32, frame: Frame) {
        self.left.entry(e).or_insert(frame);
    }

    pub(super) fn remove_left(&mut self, e: u32) {
        if !self.left.is_empty() {
            self.left.remove(&e);
        }
    }

    pub(super) fn is_left_empty(&self) -> bool {
        self.left.is_empty()
    }

    pub(super) fn left_frame(&self, e: u32) -> Option<Frame> {
        self.left.get(&e).copied()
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

    pub(super) fn cancel_parent_slide(&mut self, tree: &Tree, mut e: u32) {
        if self.slides.is_empty() && self.shifts.is_empty() {
            return;
        }
        while e != NIL {
            let node = tree.n(e);
            if matches!(node.kind, Kind::Scroll | Kind::HScroll) {
                if let Some(shift) = self.shifts.get_mut(&e) {
                    shift.slid = [0.; 2];
                }
                self.slides.remove(&e);
                break;
            }
            e = node.parent;
        }
    }

    #[inline(always)]
    pub(super) fn slides_empty(&self) -> bool {
        self.slides.is_empty()
    }

    #[inline]
    pub fn slide(&self, e: u32) -> [f64; 2] {
        if self.slides.is_empty() {
            return [0.0; 2];
        }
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

    pub(crate) fn layer(&self, e: u32, frame: Frame) -> Frame {
        if self.paints[e as usize].insets { inset(frame, self.insets(e)) } else { frame }
    }

    pub fn asked_size(&self, e: u32) -> Option<[f64; 2]> {
        let shown = self.movers.shown(e)?.frame;
        let rest = self.layer(e, self.layout.tree.n(e).frame);
        if shown.width == rest.width && shown.height == rest.height { return None; }
        self.movers.motions.get(&e).map(|motion| motion.picture_size)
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
            let was_lent = self.movers.motions.get_mut(&e).is_some_and(|motion| std::mem::replace(&mut motion.lent, true));
            let was_lending = std::mem::replace(&mut self.movers.lending, true);
            let keeps_reach = was_lent
                && was_lending
                && self.layout.tree.n(e).bits & (bit::REACHED | bit::ROAMS) == (bit::REACHED | bit::ROAMS)
                && self.reaches.get(e as usize).is_some_and(|reach| reach.still == EVERYWHERE);
            if !keeps_reach {
                self.layout.tree.forget_reach(e);
            }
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
        let follows = is_asked || self.structural_animation > 0.0 || self.movers.shows_exits;
        self.layout.left_places = follows.then(Vec::new);
    }

    fn moves_itself(&self, e: u32) -> bool {
        self.effects.get(&e).and_then(|fx| fx.motions.as_ref()).is_some_and(|m| m.duration > 0.)
    }

    fn holds_row_motion(&self, e: u32) -> bool {
        if self.moves_itself(e) {
            return false;
        }
        let tree = &self.layout.tree;
        let mut at = tree.n(e).parent;
        if at != NIL && tree.anchors_bottom(at) && tree.children(e).iter().any(|&child| tree.is_lazy(child)) {
            return true;
        }
        while at != NIL {
            if tree.is_lazy(at) { return true; }
            at = tree.n(at).parent;
        }
        false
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
        let update = asked.or(structural);
        self.entrances.update_duration = update.map_or(0., |update| update.curve.duration).max(self.entrances.update_duration);
        let update = update.filter(|update| update.curve.duration > AT_ONCE);
        let mut faded = self.queue_row_moves(update.map(|update| update.curve));
        faded.extend(self.row_moves.hosted.iter().filter(|list| self.has(**list)).map(|list| list.element));
        if update.is_none() && (!self.movers.shows_exits || self.layout.left_offsets.is_empty()) { return; }
        self.shift_scrolls(update.is_some());
        if update.is_none() && self.movers.updates.shifts.is_empty() { return; }
        for (e, old) in places {
            let node = self.layout.tree.n(e);
            if !self.layout.tree.is_live(e) || node.kind.transparent() || !self.was_shown(e)
                || !faded.is_empty() && self.is_part_of(e, &faded)
                || self.movers.updates.suppress_rows && asked.is_none() && self.holds_row_motion(e)
                || self.movers.updates.rigid_rows && !self.moves_itself(e) && is_inside_row(&self.layout.tree, e)
            {
                continue;
            }
            let layer = self.layer(e, old);
            self.movers.note_left(e, layer);
            if update.is_some() {
                self.movers.lending = true;
                let node = self.layout.tree.m(e);
                node.only_moved = false;
                if node.has(bit::REACHED) {
                    self.layout.tree.forget_reach(e);
                }
            }
        }
        if let Some(update) = update {
            self.movers.updates.lend(update);
        }
    }

    fn shift_scrolls(&mut self, is_animated: bool) {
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
            let pinned = self.pinned.iter().find(|pinned| pinned.0 == scroll);
            let drift = pinned.and_then(|(_, _, rows)| self.drift(scroll, rows));
            if !is_animated && (drift.is_none() || pinned.is_some_and(|pin| pin.1)) {
                continue;
            }
            let held = if !is_animated || tree.n(scroll).kind == Kind::HScroll {
                by[1]
            } else {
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
}
