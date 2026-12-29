use super::{Fill, Frame, Group, Item, Outline, Scene, Shape, Stage, Stop, damage, stage, visible_tail};
use crate::desktop::{group::{self, Held}, panes, text::{Letters, ShownLines}, window::staged_at};
use gpui::{AnyElement, App, AppContext, Bounds, Context, Entity, Hsla, IntoElement, Pixels, Render, StyleRefinement, Styled, Window, canvas, rgba};
use safer_ffi::prelude::*;
use std::{cell::{Cell, RefCell}, collections::VecDeque, ops::Range, rc::Rc};

const LONGEST: usize = 64;
const MAX_SHIFT: usize = 8;
const NEAR: usize = 16;
const MIN_STILL: usize = 4;
const MIN_TEXTS: usize = 8;
const TEXT_WORK: usize = 4;
const PIECE_WORK: usize = 64;
const SMALL_PIECE_WORK: usize = 16;
const MAX_CUTS: usize = 16;
const MAX_PIECES: usize = 64;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Cycle {
    start: usize,
    len: usize,
    ahead: f64,
    every: f64,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Cycling {
    pub(super) item: usize,
    key: u64,
    shown: Bounds<Pixels>,
    cycle: Cycle,
}

impl Cycle {
    fn turn(&self, time: f64) -> f64 {
        ((time + self.ahead) / self.every).floor()
    }

    fn color(&self, colors: &[u32], time: f64) -> u32 {
        colors[self.start..][..self.len][self.turn(time).rem_euclid(self.len as f64) as usize]
    }
}

impl Cycling {
    pub(super) fn color(&self, colors: &[u32], time: f64) -> Hsla {
        rgba(self.cycle.color(colors, time)).into()
    }
}

impl Stage {
    pub(super) fn push_path(&mut self, outline: Outline, fill: Fill) {
        let (at, key, area, cycle) = (self.frame.items.len(), outline.key, outline.area, self.cycle.take());
        let style = outline.contours.style;
        self.push(None, Shape::Path(outline, fill));
        self.keep_arc(at, key, style, fill);
        if let Some(cycle) = cycle && let Some(item) = self.frame.items.get(at) {
            self.frame.cycles.push(Cycling { item: at, key, shown: area.intersect(&item.clip), cycle });
        }
    }

    fn plays(&self) -> bool {
        let Frame { items, colors, cycles, .. } = &self.frame;
        let (mut at, mut depth) = (0, 0);
        cycles.iter().all(|cycling| {
            depth = depth_after(items.get(at..cycling.item).unwrap_or_default(), depth);
            at = cycling.item;
            match items.get(at) {
                Some(Item { clip, shape: Shape::Path(outline, Fill::Solid(color)), .. }) => {
                    let is_whole = cycling.shown.intersect(clip) == cycling.shown;
                    depth == 0 && is_whole && outline.key == cycling.key && *color == cycling.color(colors, staged_at()) && !self.layers.reads_item(at, &outline.area)
                }
                _ => false,
            }
        })
    }

    pub(super) fn take_turns(&mut self, is_refused: bool) -> bool {
        if is_refused {
            self.frame.cycles.clear();
            self.frame.arcs.clear();
        }
        !(self.frame.cycles.is_empty() && self.frame.arcs.is_empty())
    }

    pub(super) fn put_cycles(&mut self, scene: &Scene) -> Option<f64> {
        let (first, colors, time) = (self.frame.items.len() - scene.items().len(), self.frame.colors.len(), staged_at());
        let is_free = !self.parts.is_open() && !self.layers.is_open();
        self.frame.colors.extend_from_slice(scene.colors());
        for cycling in scene.cycles() {
            let item = first + cycling.item;
            if let Some(Item { clip, shape: Shape::Path(outline, fill), .. }) = self.frame.items.get_mut(item) {
                let cycle = Cycle { start: colors + cycling.cycle.start, ..cycling.cycle };
                let turned = Cycling { item, key: outline.key, shown: outline.area.intersect(clip), cycle };
                *fill = Fill::Solid(turned.color(&self.frame.colors, time));
                self.frame.cycles.extend(is_free.then_some(turned));
            }
        }
        next_turn(scene.cycles(), time).filter(|_| !is_free).map(|at| (at - time).max(0.001))
    }

    pub(super) fn end_cycles(&mut self) -> Option<f64> {
        self.cycle = None;
        if self.plays() {
            return None;
        }
        let cycles = self.frame.cycles.iter().filter(|cycle| {
            cycle.item >= self.frame.hidden
                || !matches!(self.frame.items.get(cycle.item), Some(Item { shape: Shape::Path(path, _), .. }) if path.key == cycle.key)
        });
        let next = next_turn(cycles, staged_at());
        self.frame.cycles.clear();
        self.frame.arcs.clear();
        next
    }
}

pub(super) fn depth_after(items: &[Item], depth: usize) -> usize {
    items.iter().fold(depth, |depth, item| match item.shape {
        Shape::Group(Group::Keep { .. }, _) => depth + 1,
        Shape::Group(group, _) => depth.saturating_sub(group.reads()),
        _ => depth,
    })
}

fn next_turn<'a>(cycles: impl IntoIterator<Item = &'a Cycling>, time: f64) -> Option<f64> {
    cycles.into_iter().map(|Cycling { cycle, .. }| (cycle.turn(time) + 1.) * cycle.every - cycle.ahead).reduce(f64::min)
}

impl Frame {
    pub(super) fn covered_prefix(&self, parts: &[super::part::Part], scale: f32) -> usize {
        if self.cycles.is_empty() && self.arcs.is_empty() && parts.is_empty() && !damage::SHOWS_DAMAGE.get() {
            return 0;
        }
        let shown = visible_tail(&self.items, self.viewport, scale);
        let start = self.items.len() - shown.len();
        if start == 0 || !shown[0].covers_viewport(self.viewport, scale) || parts.iter().any(|part| part.items.contains(&start)) {
            return 0;
        }
        start
    }
}

impl Scene {
    pub(super) fn now(&self) -> Self {
        let mut scene = self.clone();
        scene.time = staged_at();
        scene
    }

    fn cycles(&self) -> &[Cycling] {
        self.frame.as_deref().map_or(&[], |f| f.cycles.as_slice())
    }

    pub(super) fn colors(&self) -> &[u32] {
        self.frame.as_deref().map_or(&[], |f| f.colors.as_slice())
    }

    pub(super) fn cycles_in(&self, range: &Range<usize>) -> &[Cycling] {
        let at = |item| self.cycles().partition_point(|cycling| cycling.item < item);
        &self.cycles()[at(range.start)..at(range.end)]
    }

    pub(super) fn items_alike(&self, other: &Self) -> bool {
        let (items, others) = (self.items(), other.items());
        if self.cycles().is_empty() {
            return items == others;
        }
        let mut turning = self.cycles().iter().peekable();
        items.len() == others.len()
            && items.iter().zip(others).enumerate().all(|(at, (a, b))| match (&a.shape, &b.shape) {
                (Shape::Path(line, _), Shape::Path(other, _)) if turning.next_if(|cycling| cycling.item == at).is_some() => {
                    a.clip == b.clip && a.curve == b.curve && line == other
                }
                _ => a == b,
            })
    }

    pub(super) fn cycles_alike(&self, other: &Self) -> bool {
        self.cycles() == other.cycles()
            && self.colors() == other.colors()
            && self.cycles().iter().all(|Cycling { cycle, .. }| cycle.turn(self.time) == cycle.turn(other.time))
    }

    pub(super) fn hidden(&self) -> usize {
        self.frame.as_deref().map_or(0, |frame| frame.hidden)
    }

    fn visible_cycles(&self) -> &[Cycling] {
        let cycles = self.cycles();
        let hidden = self.hidden();
        if hidden == 0 { cycles } else { &cycles[cycles.partition_point(|cycle| cycle.item < hidden)..] }
    }

    pub fn is_still(&self) -> bool {
        self.visible_cycles().is_empty() && self.arcs().iter().all(|arc| arc.item < self.hidden()) && !self.has_parts()
    }

    pub fn next_turn(&self) -> Option<f64> {
        next_turn(self.visible_cycles(), self.time).into_iter().chain(self.next_part(false)).reduce(f64::min)
    }

    pub fn turns_by(&self, time: f64) -> bool {
        self.visible_cycles().iter().any(|Cycling { cycle, .. }| cycle.turn(time) > cycle.turn(self.time))
            || [true, false].into_iter().filter_map(|follows| self.next_part(follows)).any(|due| due <= time)
    }

    fn visible_start(&self, scale: f32) -> usize {
        self.frame.as_deref().map_or(0, |frame| frame.items.len() - visible_tail(&frame.items, frame.viewport, scale).len())
    }

    fn turning(&self) -> Vec<Range<usize>> {
        let mut turning: Vec<Range<usize>> = Vec::new();
        let mut moving: Vec<_> = self.visible_cycles().iter().map(|cycling| cycling.item..cycling.item + 1).chain(self.visible_parts().map(|part| part.items.clone())).collect();
        moving.sort_by_key(|items| items.start);
        for items in moving {
            match turning.last_mut() {
                Some(last) if items.start < last.end + MIN_STILL && self.items().get(last.end..items.start).is_none_or(|between| between.iter().all(is_plain)) => {
                    last.end = last.end.max(items.end);
                }
                _ => turning.push(items),
            }
        }
        turning
    }
}

fn is_plain_shape(shape: &Shape) -> bool {
    match shape {
        Shape::Quad(..) | Shape::Shadow(..) | Shape::Path(..) | Shape::Text(..) | Shape::Image(_) | Shape::Specks(_) | Shape::Turned(_) => true,
        Shape::Glass(_) | Shape::Blend(..) | Shape::Pattern(_) | Shape::Backdrop(_) => true,
        Shape::Masked(inner, _) => is_plain_shape(inner),
        _ => false,
    }
}

fn is_plain(item: &Item) -> bool {
    is_plain_shape(&item.shape)
}

fn has_groups(items: &[Item]) -> bool {
    items.iter().any(|item| matches!(item.shape, Shape::Group(..)))
}

fn group_pairs(items: &[Item]) -> Vec<(usize, usize)> {
    let (mut open, mut pairs) = (Vec::new(), Vec::new());
    for (at, item) in items.iter().enumerate() {
        match &item.shape {
            Shape::Group(Group::Keep { .. }, _) => open.push(at),
            Shape::Group(group, _) => {
                let from = open.len().saturating_sub(group.reads());
                pairs.extend(open.drain(from..).map(|open| (open, at)));
            }
            _ => {}
        }
    }
    pairs
}

fn is_outer_shadow(item: &Item) -> bool {
    matches!(&item.shape, Shape::Shadow(_, _, shadow) if !shadow.inset)
}

fn is_wide(item: &Item, viewport: Bounds<Pixels>, scale: f32) -> bool {
    let is_large = |bounds: Bounds<Pixels>| f32::from(bounds.size.width) * f32::from(bounds.size.height) * 2. >= f32::from(viewport.size.width) * f32::from(viewport.size.height);
    let may_be_large = match &item.shape {
        Shape::Text(..) | Shape::Group(..) => false,
        Shape::Quad(bounds, ..) => is_large(*bounds),
        _ => is_large(item.clip),
    };
    may_be_large && is_plain(item) && !is_outer_shadow(item) && is_large(damage::covered(item, scale))
}

fn work(item: &Item) -> usize {
    if matches!(item.shape, Shape::Text(..)) { TEXT_WORK } else { 1 }
}

fn has_many_texts(items: &[Item]) -> bool {
    items.iter().filter(|item| matches!(item.shape, Shape::Text(..))).nth(MIN_TEXTS - 1).is_some()
}

#[derive(Clone, Copy)]
struct Diff<'a> {
    old: &'a [Item],
    old_stops: &'a [Stop],
    new: &'a [Item],
    new_stops: &'a [Stop],
    same_stops: bool,
}

impl<'a> Diff<'a> {
    fn new(shown: &'a Scene, scene: &'a Scene) -> Self {
        let (old_stops, new_stops) = (shown.stops(), scene.stops());
        Self { old: shown.items(), old_stops, new: scene.items(), new_stops, same_stops: old_stops == new_stops }
    }

    fn fill_eq(self, a: &Fill, b: &Fill) -> bool {
        match (a, b) {
            (Fill::Gradient { angle: a1, start: s1, len: l1 }, Fill::Gradient { angle: a2, start: s2, len: l2 }) => {
                a1 == a2
                    && l1 == l2
                    && self.old_stops.get(*s1 as usize..*s1 as usize + usize::from(*l1))
                        == self.new_stops.get(*s2 as usize..*s2 as usize + usize::from(*l2))
            }
            _ => a == b,
        }
    }

    fn shape_eq(self, a: &Shape, b: &Shape) -> bool {
        match (a, b) {
            (Shape::Quad(b1, r1, f1, e1, c1), Shape::Quad(b2, r2, f2, e2, c2)) => {
                b1 == b2 && r1 == r2 && e1 == e2 && c1 == c2 && self.fill_eq(f1, f2)
            }
            (Shape::Path(o1, f1), Shape::Path(o2, f2)) => o1 == o2 && self.fill_eq(f1, f2),
            (Shape::Blend(m1, b1, r1, f1), Shape::Blend(m2, b2, r2, f2)) => {
                m1 == m2 && b1 == b2 && r1 == r2 && self.fill_eq(f1, f2)
            }
            (Shape::Masked(s1, m1), Shape::Masked(s2, m2)) => m1 == m2 && self.shape_eq(s1, s2),
            _ => a == b,
        }
    }

    fn items_eq(self, a: &Item, b: &Item) -> bool {
        if self.same_stops {
            a == b
        } else {
            a.clip == b.clip && a.curve == b.curve && self.shape_eq(&a.shape, &b.shape)
        }
    }

    fn eq(self, i: usize, j: usize) -> bool {
        self.items_eq(&self.old[i], &self.new[j])
    }

    fn slice_eq(self, old_range: Range<usize>, new_range: Range<usize>) -> bool {
        if self.same_stops {
            self.old[old_range] == self.new[new_range]
        } else {
            old_range.len() == new_range.len()
                && self.old[old_range].iter().zip(&self.new[new_range]).all(|(a, b)| self.items_eq(a, b))
        }
    }

    fn find_sync(self, old_rem: Range<usize>, new_rem: Range<usize>) -> Option<(usize, usize)> {
        let matches_run = |so: usize, sn: usize| {
            let run = MIN_STILL.min(self.old.len() - so).min(self.new.len() - sn);
            run > 0 && (0..run).all(|k| self.eq(so + k, sn + k))
        };
        let from_end = |sn: usize| (sn + self.old.len()).checked_sub(self.new.len());
        (new_rem.start..new_rem.end).find_map(|sn| {
            let base = old_rem.start + (sn - new_rem.start);
            let is_alike = |&so: &usize| old_rem.contains(&so) && if so == base { self.eq(so, sn) } else { matches_run(so, sn) };
            nearby(base, if sn - new_rem.start <= NEAR { MAX_SHIFT } else { 0 }).chain(from_end(sn)).find(is_alike).map(|so| (so, sn))
        })
    }

    fn find_piece(self, old_rem: Range<usize>, new_rem: Range<usize>, pieces: &[Piece]) -> Option<(usize, usize)> {
        let from = pieces.partition_point(|piece| piece.items.start < old_rem.start);
        pieces[from..].iter().map(|piece| &piece.items).take_while(|items| items.end <= old_rem.end).filter(|items| items.len() >= MIN_STILL).find_map(|items| {
            let from_end = (items.start + self.new.len()).checked_sub(self.old.len());
            let base = items.start - old_rem.start + new_rem.start;
            nearby(base, MAX_SHIFT).chain(from_end)
                .find(|&at| at >= new_rem.start && at + items.len() <= new_rem.end && self.eq(items.start, at) && self.slice_eq(items.clone(), at..at + items.len()))
                .map(|at| (items.start, at))
        })
    }

    fn runs(self, pieces: &[Piece]) -> Vec<Run> {
        let alike = |old: Range<usize>, new: Range<usize>| old.zip(new).take_while(|&(i, j)| self.eq(i, j)).count();
        let (old_len, new_len) = (self.old.len(), self.new.len());
        let head = alike(0..old_len, 0..new_len);
        let tail = (1..=old_len.min(new_len) - head).take_while(|&k| self.eq(old_len - k, new_len - k)).count();
        let (old_end, new_end) = (old_len - tail, new_len - tail);
        let mut runs = vec![Run { old: 0..head, new: 0 }];
        let (mut old, mut new) = (head, head);
        while old < old_end && new < new_end {
            let found = self.find_sync(old..old_end, new..new_end).or_else(|| self.find_piece(old..old_end, new..new_end, pieces));
            let Some((so, sn)) = found else { break };
            let len = alike(so..old_end, sn..new_end);
            if len == 0 {
                break;
            }
            runs.push(Run { old: so..so + len, new: sn });
            (old, new) = (so + len, sn + len);
        }
        runs.push(Run { old: old_end..old_len, new: new_end });
        runs
    }
}

fn nearby(base: usize, most: usize) -> impl Iterator<Item = usize> {
    std::iter::once(base).chain((1..=most).flat_map(move |by| [Some(base + by), base.checked_sub(by)]).flatten())
}

struct Run {
    old: Range<usize>,
    new: usize,
}

impl Run {
    fn place(&self, items: &Range<usize>) -> Option<Range<usize>> {
        let is_inside = items.start >= self.old.start && items.end <= self.old.end;
        is_inside.then(|| self.new + items.start - self.old.start..self.new + items.end - self.old.start)
    }

    fn shown(&self) -> Range<usize> {
        self.new..self.new + self.old.len()
    }
}

struct Still {
    scene: Rc<Scene>,
    items: Range<usize>,
    letters: Rc<RefCell<Letters>>,
    held: Held,
}

impl Render for Still {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (scene, items, letters, held) = (self.scene.clone(), self.items.clone(), self.letters.clone(), self.held.clone());
        canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                panes::enter(window);
                damage::painted(&items);
                let mut letters = letters.borrow_mut();
                letters.begin_frame();
                group::hold(&held, || scene.paint_items(items, &mut letters, window, cx));
                letters.end_frame();
            },
        )
        .size_full()
    }
}

struct Piece {
    items: Range<usize>,
    hidden: usize,
    view: Option<Entity<Still>>,
    letters: Rc<RefCell<Letters>>,
    held: Held,
    is_kept: bool,
}

impl Piece {
    fn visible(&self) -> Range<usize> {
        self.items.start + self.hidden..self.items.end
    }
}

fn lines_of(pieces: &[Piece]) -> Option<Rc<ShownLines>> {
    Letters::shown(pieces.iter().map(|piece| &*piece.letters))
}

struct Cutter<'a> {
    scene: Rc<Scene>,
    start: usize,
    scale: f32,
    moving: &'a [Range<usize>],
    pieces: Vec<Piece>,
    lines: Option<Rc<ShownLines>>,
    views: VecDeque<Entity<Still>>,
}

impl<'a> Cutter<'a> {
    fn new(scene: &Scene, moving: &'a [Range<usize>], scale: f32) -> Self {
        let mut still = scene.clone();
        still.parts.clear();
        Self { scene: Rc::new(still), start: scene.visible_start(scale), scale, moving, pieces: Vec::new(), lines: None, views: VecDeque::new() }
    }

    fn hidden(&self, items: &Range<usize>) -> usize {
        self.start.clamp(items.start, items.end) - items.start
    }

    fn view(&mut self, items: Range<usize>, cx: &mut App) {
        if items.is_empty() {
            return;
        }
        let hidden = self.hidden(&items);
        let letters: Rc<RefCell<_>> = Rc::new(self.lines.clone().map_or_else(Letters::default, Letters::after).into());
        let held = Held::default();
        let still = Still { scene: self.scene.clone(), items: items.start + hidden..items.end, letters: letters.clone(), held: held.clone() };
        let view = match self.views.pop_front() {
            Some(view) => {
                view.update(cx, |shown, cx| {
                    *shown = still;
                    cx.notify();
                });
                view
            }
            None => cx.new(|_| still),
        };
        self.pieces.push(Piece { items, hidden, view: Some(view), letters, held, is_kept: false });
    }

    fn follow(&mut self, gone: &[Piece]) {
        self.lines = lines_of(gone);
        self.views = gone.iter().filter_map(|piece| piece.view.clone()).collect();
    }

    fn keep(&mut self, piece: &Piece, items: Range<usize>, cx: &mut App) {
        let kept = Piece { items, hidden: piece.hidden, view: piece.view.clone(), letters: piece.letters.clone(), held: piece.held.clone(), is_kept: true };
        if let Some(view) = &kept.view {
            view.update(cx, |still, _| (still.scene, still.items) = (self.scene.clone(), kept.visible()));
        }
        self.pieces.push(kept);
    }

    fn split(&mut self, items: Range<usize>, most: usize, cx: &mut App) {
        let scene = self.scene.clone();
        let all = scene.items();
        let most = most.max(all[items.clone()].iter().map(work).sum::<usize>().div_ceil(MAX_CUTS));
        let (mut start, mut held) = (items.start, 0);
        let viewport = scene.frame.as_deref().map(|frame| frame.viewport).unwrap_or_default();
        for at in items.clone() {
            let is_wide = all.len() > PIECE_WORK && is_wide(&all[at], viewport, self.scale);
            if is_wide && at > start && !is_outer_shadow(&all[at - 1]) {
                self.view(start..at, cx);
                (start, held) = (at, 0);
            }
            held += work(&all[at]);
            if (is_wide || held >= most) && !is_outer_shadow(&all[at]) {
                self.view(start..at + 1, cx);
                (start, held) = (at + 1, 0);
            }
        }
        self.view(start..items.end, cx);
    }

    fn cut(&mut self, items: Range<usize>, runs: &[Run], cx: &mut App) {
        let mut start = items.start;
        for run in runs.iter().map(Run::shown).filter(|run| run.end >= items.start && run.start <= items.end) {
            let mut end = run.end.min(items.end);
            if end > run.start && end < items.end && is_outer_shadow(&self.scene.items()[end - 1]) {
                end -= 1;
            }
            let from = run.start.clamp(start, items.end);
            self.split(start..from, PIECE_WORK, cx);
            self.split(from..end.max(from), SMALL_PIECE_WORK, cx);
            start = end.max(from);
        }
        self.split(start..items.end, PIECE_WORK, cx);
    }

    fn fill(&mut self, items: Range<usize>, runs: &[Run], gone: &[Piece], cx: &mut App) {
        self.follow(gone);
        if self.lines.is_none() && has_many_texts(&self.scene.items()[items.clone()]) {
            self.lines = Some(Rc::default());
        }
        let mut start = items.start;
        for moving in self.moving.iter().filter(|moving| moving.start >= items.start && moving.end <= items.end) {
            self.cut(start..moving.start, runs, cx);
            self.pieces.push(Piece { items: moving.clone(), hidden: self.hidden(moving), view: None, letters: Rc::default(), held: Held::default(), is_kept: false });
            start = moving.end;
        }
        self.cut(start..items.end, runs, cx);
    }

    fn join(&mut self, cx: &mut App) {
        let scene = self.scene.clone();
        let is_even = |piece: &Piece| piece.view.is_some() && (!piece.is_kept || !has_groups(&scene.items()[piece.items.clone()]));
        while self.pieces.len() > MAX_PIECES {
            let pairs = self.pieces.windows(2).enumerate().filter(|(_, pair)| pair.iter().all(is_even));
            let size = |pair: &[Piece]| (!pair.iter().all(|piece| piece.is_kept), pair[1].items.end - pair[0].items.start);
            let Some((at, _)) = pairs.min_by_key(|(_, pair)| size(pair)) else { return };
            let items = self.pieces[at].items.start..self.pieces[at + 1].items.end;
            self.lines = lines_of(&self.pieces[at..at + 2]);
            self.views.clear();
            self.view(items, cx);
            let joined = self.pieces.pop();
            self.pieces.splice(at..at + 2, joined);
        }
    }

    fn steps(self, gone: Vec<Held>, left: Vec<Bounds<Pixels>>) -> Steps {
        Steps { pieces: self.pieces, left: left.into(), gone: gone.into(), is_whole: false }
    }
}

pub struct Steps {
    pieces: Vec<Piece>,
    left: Cell<Vec<Bounds<Pixels>>>,
    gone: Cell<Vec<Held>>,
    is_whole: bool,
}

impl Steps {
    pub fn new(scene: &Scene, scale: f32, cx: &mut App) -> Self {
        let moving = scene.turning();
        let mut cutter = Cutter::new(scene, &moving, scale);
        cutter.fill(0..scene.items().len(), &[], &[], cx);
        cutter.steps(Vec::new(), Vec::new())
    }

    pub fn between(shown: &Scene, scene: &Scene, kept: Option<&Self>, scale: f32, cx: &mut App) -> Option<Self> {
        let items = scene.items();
        if items.is_empty() {
            return None;
        }
        let kept_pieces = kept.map_or(&[][..], |kept| &kept.pieces);
        let runs = Diff::new(shown, scene).runs(kept_pieces);
        let moving = scene.turning();
        let mut cutter = Cutter::new(scene, &moving, scale);
        let mut places: Vec<Option<Range<usize>>> = {
            let mut runs = runs.iter().peekable();
            kept_pieces.iter().map(|piece| {
                while runs.next_if(|run| run.old.end < piece.items.end).is_some() {}
                let place = runs.peek().filter(|_| piece.view.is_some())?.place(&piece.items)?;
                let is_still = moving.iter().all(|moving| moving.end <= place.start || moving.start >= place.end);
                (is_still && cutter.hidden(&place) == piece.hidden).then_some(place)
            }).collect()
        };
        let (shown_pairs, pairs) = (group_pairs(shown.items()), group_pairs(items));
        loop {
            let shown_at = |at: usize| kept_pieces.iter().zip(&places).find_map(|(piece, place)| place.as_ref().filter(|place| place.contains(&at)).map(|place| piece.items.start + at - place.start));
            let is_torn = |&&(open, close): &&(usize, usize)| match (shown_at(open), shown_at(close)) {
                (None, None) => false,
                (Some(open), Some(close)) => !shown_pairs.contains(&(open, close)),
                _ => true,
            };
            let torn: Vec<usize> = pairs.iter().filter(is_torn).flat_map(|&(open, close)| [open, close]).collect();
            if torn.is_empty() {
                break;
            }
            for place in &mut places {
                place.take_if(|place| torn.iter().any(|at| place.contains(at)));
            }
        }
        let gone_pictures = kept_pieces.iter().zip(&places).filter(|(_, place)| place.is_none()).map(|(piece, _)| piece.held.clone()).collect();
        let (mut start, mut gone) = (0, 0);
        for (at, place) in places.into_iter().enumerate() {
            let Some(place) = place else { continue };
            let piece = &kept_pieces[at];
            cutter.fill(start..place.start, &runs, &kept_pieces[gone..at], cx);
            (start, gone) = (place.end, at + 1);
            cutter.keep(piece, place, cx);
        }
        cutter.fill(start..items.len(), &runs, &kept_pieces[gone..], cx);
        cutter.join(cx);
        let mut left = kept.map(|kept| kept.left.take()).unwrap_or_default();
        left.extend(shown.places_outside(runs.iter().map(|run| run.old.clone())));
        Some(cutter.steps(gone_pictures, left))
    }

    pub fn whole(scene: &Scene, kept: Option<&Self>, scale: f32, cx: &mut App) -> Option<Self> {
        let (items, hidden) = (0..scene.items().len(), scene.visible_start(scale));
        has_many_texts(scene.items()).then(|| {
            let lines = kept.and_then(|kept| lines_of(&kept.pieces)).unwrap_or_default();
            let letters = Rc::new(RefCell::new(Letters::after(lines)));
            let held = Held::default();
            let still = Still { scene: Rc::new(scene.clone()), items: hidden..items.end, letters: letters.clone(), held: held.clone() };
            let piece = Piece { items, hidden, view: Some(cx.new(|_| still)), letters, held, is_kept: false };
            let gone: Vec<_> = kept.iter().flat_map(|kept| &kept.pieces).map(|piece| piece.held.clone()).collect();
            Self { pieces: vec![piece], left: Cell::default(), gone: gone.into(), is_whole: true }
        })
    }

    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    #[cfg(test)]
    pub fn shows_like_a_whole_frame(&self, scene: &Scene, scale: f32) -> bool {
        let shown = self.pieces.iter().flat_map(Piece::visible);
        shown.eq(scene.visible_start(scale)..scene.items().len())
    }

    pub fn prepaint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> Vec<Option<AnyElement>> {
        self.pieces.iter().map(|piece| {
            let mut element = piece.view.clone()?.cached(StyleRefinement::default().size_full()).into_any_element();
            element.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
            Some(element)
        }).collect()
    }

    pub fn paint(&self, scene: &Scene, views: Vec<Option<AnyElement>>, window: &mut Window, cx: &mut App) {
        scene.show_cursor(window);
        group::begin_steps(self.gone.take().into_iter());
        let mut letters = Letters::default();
        for (piece, view) in self.pieces.iter().zip(views) {
            match view {
                Some(mut view) => view.paint(window, cx),
                None => group::hold(&piece.held, || scene.paint_items(piece.visible(), &mut letters, window, cx)),
            }
        }
        let still = self.pieces.iter().filter(|piece| piece.view.is_some()).map(|piece| piece.visible().len()).sum();
        let moving = self.pieces.iter().filter(|piece| piece.view.is_none()).map(|piece| piece.items.clone());
        scene.mark_parts(still, moving, &self.left, window);
    }
}

#[ffi_export]
pub fn loom_path_cycle(colors: c_slice::Ref<'_, u32>, time: f64, every: f64) -> bool {
    cycle_path(&colors, time - staged_at(), every).is_some()
}

#[cfg(test)]
thread_local!(pub static REFUSES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

pub(super) fn cycle_path(colors: &[u32], ahead: f64, every: f64) -> Option<u32> {
    #[cfg(test)]
    if REFUSES.get() {
        return None;
    }
    stage(|s| {
        if s.parts.is_open()
            || s.layers.is_open()
            || s.blend.is_some()
            || !s.stops.is_empty()
            || !(1..=LONGEST).contains(&colors.len())
            || !ahead.is_finite()
            || !every.is_finite()
            || !(every > 0.)
        {
            return None;
        }
        let start = s.frame.colors.len();
        s.frame.colors.extend_from_slice(colors);
        let cycle = Cycle { start, len: colors.len(), ahead, every };
        s.cycle = Some(cycle);
        Some(cycle.color(&s.frame.colors, staged_at()))
    })
}

#[cfg(all(test, feature = "capture"))]
mod covers {
    use super::super::*;
    use crate::desktop::media::tests::exclusive;

    #[test]
    fn non_finite_period_is_rejected() {
        let _guard = exclusive();
        reset();
        begin(rect(0., 0., 120., 90.), 1.);
        loom_path_begin();
        loom_path_move(2., 2.);
        loom_path_line(12., 12.);
        let colors = [0xff0000ff, 0x00ff00ff];
        for every in [f64::NEG_INFINITY, f64::NAN, 0., -1., f64::INFINITY] {
            assert_eq!(super::cycle_path(&colors, 0., every), None);
        }
        loom_path_stroke(colors[0], 2., 1, 1);
        let scene = end();
        assert_eq!(scene.next_turn(), None);
        assert!(scene.is_still());
    }

    fn start() {
        begin(rect(0., 0., 120., 90.), 1.);
        loom_path_begin();
        loom_path_move(2., 2.);
        loom_path_line(12., 12.);
        let colors = [0xff0000ff, 0x00ff00ff, 0x0000ffff];
        assert!(loom_path_cycle(colors.as_slice().into(), 0., 0.125));
        loom_path_stroke(colors[0], 2., 1, 1);
    }

    fn cover(width: f32, radius: f32, color: u32) {
        loom_quad(0., 0., width, 90., radius, radius, radius, radius, color, 0., 0);
    }

    #[test]
    fn covered_cycle_needs_no_frame() {
        let _guard = exclusive();
        reset();
        start();
        cover(120., 0., 0x203040ff);
        let scene = end();
        assert_eq!(scene.next_turn(), None);
        assert!(scene.is_still());
        assert!(!scene.turns_by(scene.time + 1.));
    }

    extern "C" fn stop(_: u32, _: f64) -> f64 {
        -1.
    }

    #[test]
    fn only_motion_above_the_cover_runs() {
        let _guard = exclusive();
        reset();
        start();
        loom_part_begin();
        cover(20., 0., 0xffffffff);
        assert_ne!(loom_part_end(0., stop), 0);
        cover(120., 0., 0x203040ff);
        loom_part_begin();
        cover(10., 0., 0xffffffff);
        assert_ne!(loom_part_end(1., stop), 0);
        let scene = end();
        assert_eq!(scene.next_look(), None);
        assert_eq!(scene.next_turn(), Some(scene.time + 1.));
        assert!(!scene.turns_by(scene.time + 0.5));
        assert!(scene.step(scene.time + 0.5).is_some());
        assert!(scene.turns_by(scene.time + 1.));
    }

    #[test]
    fn an_uncovered_cycle_uses_the_elapsed_time() {
        let _guard = exclusive();
        reset();
        start();
        cover(120., 0., 0x203040ff);
        let covered = end();
        let later = covered.time + 0.625;
        assert!(!covered.turns_by(later));
        start();
        let shown = end().step(later).unwrap();
        assert_eq!(shown.cycles()[0].color(shown.colors(), later), rgba(0x0000ffff).into());
        assert_eq!(shown.next_turn(), Some(later + 0.125));
    }

    #[test]
    fn a_cover_that_can_show_the_cycle_keeps_it_running() {
        let _guard = exclusive();
        reset();
        for draw in [
            (|| cover(120., 24., 0x203040ff)) as fn(),
            || cover(120., 0., 0x203040aa),
            || cover(114., 0., 0x203040ff),
            || {
                assert!(loom_fade_begin());
                cover(120., 0., 0x203040ff);
                cover(15., 0., 0xffffff88);
                assert!(loom_fade_end(0.5));
            },
            || {
                assert!(loom_group_begin(0., 0., 120., 90., true));
                cover(120., 0., 0x203040ff);
                assert!(loom_group_end(1, 0.5));
            },
            || {
                loom_clip_push(8., 0., 112., 90.);
                cover(120., 0., 0x203040ff);
                loom_clip_pop();
            },
            || {
                assert!(soft::loom_turn_begin());
                cover(120., 0., 0x203040ff);
                assert!(soft::loom_turn_end(1., 0., 0., 1., 8., 0., 1.));
            },
            || {
                loom_part_begin();
                cover(120., 0., 0x203040ff);
                assert_ne!(loom_part_end(1., stop), 0);
            },
        ] {
            start();
            draw();
            let scene = end();
            assert!(scene.turns_by(scene.time + 0.125));
        }
    }

    #[test]
    fn a_removed_item_below_the_cover_leaves_no_mark() {
        let _guard = exclusive();
        reset();
        let old = SHOWS_DAMAGE.replace(true);
        begin(rect(0., 0., 120., 90.), 1.);
        cover(16., 0., 0xabcdefff);
        cover(120., 0., 0x203040ff);
        let scene = end();
        let gone = scene.places_outside(std::iter::once(1..2));
        let visible = scene.places_outside(std::iter::once(0..1));
        SHOWS_DAMAGE.set(old);
        assert!(gone.is_empty());
        assert_eq!(visible.len(), 1);
    }
}
