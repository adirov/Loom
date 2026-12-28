use super::{Fill, Frame, Group, Item, Outline, Scene, Shape, Stage, Stop, damage, stage, visible_tail};
use crate::desktop::{group, panes, text::Letters, window::staged_at};
use gpui::{AnyElement, App, AppContext, Bounds, Context, Entity, Hsla, IntoElement, Pixels, Render, StyleRefinement, Styled, Window, canvas, rgba};
use safer_ffi::prelude::*;
use std::{cell::{Cell, RefCell}, ops::Range, rc::Rc};

const NEAR: usize = 16;
const LONGEST: usize = 64;
const MAX_TURNING: usize = 8;
const MAX_SHIFT: usize = 8;
const MAX_GAP: usize = 16;
const MIN_STILL: usize = 4;
const MIN_TEXTS: usize = 8;
const MIN_KEPT: usize = 48;
const QUIET_FRAMES: u32 = 8;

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
}

impl Cycling {
    pub(super) fn color(&self, colors: &[u32], time: f64) -> Hsla {
        let Cycle { start, len, .. } = self.cycle;
        rgba(colors[start..][..len][self.cycle.turn(time).rem_euclid(len as f64) as usize]).into()
    }
}

impl Stage {
    pub(super) fn push_path(&mut self, outline: Outline, fill: Fill) {
        let (at, key, area, cycle) = (self.frame.items.len(), outline.key, outline.area, self.cycle.take());
        self.push(None, Shape::Path(outline, fill));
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

    pub(super) fn end_cycles(&mut self) -> Option<f64> {
        self.cycle = None;
        if self.plays() {
            return None;
        }
        let next = next_turn(&self.frame.cycles, staged_at());
        self.frame.cycles.clear();
        next
    }
}

fn depth_after(items: &[Item], depth: usize) -> usize {
    items.iter().fold(depth, |depth, item| match item.shape {
        Shape::Group(Group::Keep { .. }, _) => depth + 1,
        Shape::Group(group, _) => depth.saturating_sub(group.reads()),
        _ => depth,
    })
}

fn next_turn(cycles: &[Cycling], time: f64) -> Option<f64> {
    cycles.iter().map(|Cycling { cycle, .. }| (cycle.turn(time) + 1.) * cycle.every - cycle.ahead).reduce(f64::min)
}

impl Scene {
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

    pub fn next_turn(&self) -> Option<f64> {
        next_turn(self.cycles(), self.time).into_iter().chain(self.next_part(false)).reduce(f64::min)
    }

    pub fn turns_by(&self, time: f64) -> bool {
        self.cycles().iter().any(|Cycling { cycle, .. }| cycle.turn(time) > cycle.turn(self.time))
            || [true, false].into_iter().filter_map(|follows| self.next_part(follows)).any(|due| due <= time)
    }

    fn visible_start(&self, scale: f32) -> usize {
        self.frame.as_deref().map_or(0, |frame| frame.items.len() - visible_tail(&frame.items, frame.viewport, scale).len())
    }

    fn turning(&self) -> Vec<Range<usize>> {
        let mut turning: Vec<Range<usize>> = Vec::new();
        let mut moving: Vec<_> = self.cycles().iter().map(|cycling| cycling.item..cycling.item + 1).chain(self.parts.iter().map(|part| part.items.clone())).collect();
        moving.sort_by_key(|items| items.start);
        for items in moving {
            match turning.last_mut() {
                Some(last) if items.start.saturating_sub(last.end) < NEAR => last.end = last.end.max(items.end),
                _ => turning.push(items),
            }
        }
        turning
    }
}

fn is_plain_shape(shape: &Shape) -> bool {
    match shape {
        Shape::Quad(..) | Shape::Shadow(..) | Shape::Path(..) | Shape::Text(..) | Shape::Image(_) | Shape::Specks(_) => true,
        Shape::Masked(inner, _) => is_plain_shape(inner),
        _ => false,
    }
}

fn is_plain(item: &Item) -> bool {
    is_plain_shape(&item.shape)
}

fn may_hide(item: &Item) -> bool {
    matches!(&item.shape, Shape::Quad(_, _, Fill::Solid(color), ..) if color.a >= 1.)
        || matches!(&item.shape, Shape::Image(draw) if draw.opacity >= 1.)
}

fn needs_next(items: &[Item], start: usize, end: usize) -> bool {
    end > start
        && ((start == 0 && end == 1) || matches!(&items[end - 1].shape, Shape::Shadow(_, _, shadow) if !shadow.inset))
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

    fn lookahead_ok(self, old_s: usize, old_e: usize, new_e: usize) -> bool {
        if !needs_next(self.old, old_s, old_e) {
            return true;
        }
        let next = (self.old.get(old_e), self.new.get(new_e));
        if old_s == 0 && old_e == 1 {
            return match next {
                (None, None) => true,
                (Some(a), Some(b)) => self.items_eq(a, b),
                _ => false,
            };
        }
        match next {
            (None, None) => true,
            (Some(a), None) => !may_hide(a),
            (None, Some(b)) => !may_hide(b),
            (Some(a), Some(b)) => (!may_hide(a) && !may_hide(b)) || self.items_eq(a, b),
        }
    }

    fn find_interior(self, old_range: Range<usize>, bounds: Range<usize>, expected: usize, scene: &Scene) -> Option<usize> {
        let len = old_range.len();
        let check = |cand: usize| -> bool {
            if cand < bounds.start || cand > bounds.end {
                return false;
            }
            if len > 0 && (!self.eq(old_range.start, cand) || !self.eq(old_range.end - 1, cand + len - 1)) {
                return false;
            }
            scene.cycles_in(&(cand..cand + len)).is_empty()
                && self.slice_eq(old_range.clone(), cand..cand + len)
                && self.lookahead_ok(old_range.start, old_range.end, cand + len)
        };
        let expected = expected.clamp(bounds.start, bounds.end);
        if check(expected) {
            return Some(expected);
        }
        for delta in 1..=MAX_SHIFT {
            if let Some(cand) = expected.checked_add(delta) && check(cand) {
                return Some(cand);
            }
            if let Some(cand) = expected.checked_sub(delta) && check(cand) {
                return Some(cand);
            }
        }
        let from_end = self.new.len().saturating_sub(self.old.len() - old_range.start);
        check(from_end).then_some(from_end)
    }

    fn find_sync(self, old_rem: Range<usize>, new_rem: Range<usize>, max_step: usize) -> Option<(usize, usize)> {
        let matches_run = |so: usize, sn: usize| {
            let run = MIN_STILL.min(self.old.len() - so).min(self.new.len() - sn);
            run > 0 && (0..run).all(|k| self.eq(so + k, sn + k))
        };
        let end_delta = (old_rem.end as isize - old_rem.start as isize) - (new_rem.end as isize - new_rem.start as isize);
        for step in 0..=max_step {
            if step > 0 && !is_plain(&self.new[new_rem.start + step - 1]) {
                return None;
            }
            let sn = new_rem.start + step;
            if sn == new_rem.end {
                return Some((old_rem.end, sn));
            }
            let base = old_rem.start + step;
            let check = |so: usize| (so >= old_rem.start && so < old_rem.end && matches_run(so, sn)).then_some((so, sn));
            if let Some(hit) = check(base) {
                return Some(hit);
            }
            for delta in 1..=MAX_SHIFT {
                if let Some(hit) = base.checked_add(delta).and_then(check) {
                    return Some(hit);
                }
                if let Some(hit) = base.checked_sub(delta).and_then(check) {
                    return Some(hit);
                }
            }
            if let Some(target) = (base as isize).checked_add(end_delta).and_then(|v| usize::try_from(v).ok())
                && let Some(hit) = check(target)
            {
                return Some(hit);
            }
        }
        None
    }
}

fn reuse(diff: Diff<'_>, scene: &Scene, kept: &Steps, limit: usize) -> Option<Vec<Range<usize>>> {
    if kept.turning.is_empty() {
        return (diff.old.len() == diff.new.len()
            && scene.cycles().is_empty()
            && diff.slice_eq(0..diff.old.len(), 0..diff.new.len()))
        .then(Vec::new);
    }
    let mut old_stills = Vec::with_capacity(kept.turning.len() + 1);
    let (mut cursor, mut still_total) = (0usize, 0usize);
    for range in &kept.turning {
        if range.start < cursor || range.end < range.start || range.end > diff.old.len() {
            return None;
        }
        old_stills.push(cursor..range.start);
        still_total += range.start - cursor;
        cursor = range.end;
    }
    old_stills.push(cursor..diff.old.len());
    still_total += diff.old.len() - cursor;
    let turning_total = diff.new.len().checked_sub(still_total)?;
    if turning_total > limit {
        return None;
    }
    let head = old_stills[0].end;
    let tail_len = old_stills.last()?.len();
    let tail_start = diff.new.len() - tail_len;
    if head > tail_start
        || !scene.cycles_in(&(0..head)).is_empty()
        || !scene.cycles_in(&(tail_start..diff.new.len())).is_empty()
        || !diff.slice_eq(0..head, 0..head)
        || !diff.lookahead_ok(0, head, head)
        || !diff.slice_eq(diff.old.len() - tail_len..diff.old.len(), tail_start..diff.new.len())
    {
        return None;
    }
    let mut new_turning = Vec::with_capacity(kept.turning.len());
    let (mut prev_new_end, mut prev_old_end) = (head, head);
    let mut rem_still = still_total - head - tail_len;
    for old_still in &old_stills[1..old_stills.len() - 1] {
        let len = old_still.len();
        rem_still -= len;
        let max_s = tail_start.checked_sub(len + rem_still)?;
        if prev_new_end > max_s {
            return None;
        }
        let expected = prev_new_end.saturating_add(old_still.start - prev_old_end);
        let cand = diff.find_interior(old_still.clone(), prev_new_end..max_s, expected, scene)?;
        if !diff.new[prev_new_end..cand].iter().all(is_plain) {
            return None;
        }
        new_turning.push(prev_new_end..cand);
        prev_new_end = cand + len;
        prev_old_end = old_still.end;
    }
    if !diff.new[prev_new_end..tail_start].iter().all(is_plain) {
        return None;
    }
    new_turning.push(prev_new_end..tail_start);
    Some(new_turning)
}

fn map_point(matches: &[(Range<usize>, Range<usize>)], index: usize, is_end: bool, new_len: usize) -> usize {
    let mut prev_new_end = 0;
    for (old_r, new_r) in matches {
        if index < old_r.start {
            return if is_end { new_r.start } else { prev_new_end };
        }
        if index <= old_r.end {
            return new_r.start + (index - old_r.start);
        }
        prev_new_end = new_r.end;
    }
    if is_end { new_len } else { prev_new_end }
}

fn normalize_turning(new: &[Item], mut spans: Vec<Range<usize>>, cycles: &[Range<usize>], limit: usize) -> Option<Vec<Range<usize>>> {
    let max_turning = MAX_TURNING.max(cycles.len());
    spans.extend(cycles.iter().cloned());
    spans.sort_unstable_by_key(|range| (range.start, range.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(spans.len());
    for mut range in spans {
        let prev_end = merged.last().map_or(0, |last| last.end);
        if range.start > prev_end && needs_next(new, prev_end, range.start) {
            range.start -= 1;
        }
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            Some(last) if range.start - last.end < NEAR && new[last.end..range.start].iter().all(is_plain) => {
                last.end = last.end.max(range.end);
            }
            _ => merged.push(range),
        }
    }
    let total: usize = merged.iter().map(Range::len).sum();
    if merged.len() > max_turning
        || total > limit
        || !merged.iter().all(|range| new[range.clone()].iter().all(is_plain))
    {
        return None;
    }
    Some(merged)
}

fn diff_turning(diff: Diff<'_>, scene: &Scene, kept: Option<&Steps>, limit: usize) -> Option<Vec<Range<usize>>> {
    let head = (0..diff.old.len().min(diff.new.len())).take_while(|&i| diff.eq(i, i)).count();
    let tail = (0..(diff.old.len() - head).min(diff.new.len() - head))
        .take_while(|&k| diff.eq(diff.old.len() - 1 - k, diff.new.len() - 1 - k))
        .count();
    let (old_end, new_end) = (diff.old.len() - tail, diff.new.len() - tail);
    let mut spans: Vec<Range<usize>> = Vec::new();
    let mut matches: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    if head > 0 {
        matches.push((0..head, 0..head));
    }
    if head < old_end || head < new_end {
        if new_end - head <= limit && diff.new[head..new_end].iter().all(is_plain) {
            spans.push(head..new_end);
        } else {
            let (mut oi, mut ni, mut used) = (head, head, 0usize);
            while oi < old_end || ni < new_end {
                let (run_o, run_n) = (oi, ni);
                while oi < old_end && ni < new_end && diff.eq(oi, ni) {
                    oi += 1;
                    ni += 1;
                }
                if oi > run_o {
                    matches.push((run_o..oi, run_n..ni));
                }
                if oi == old_end && ni == new_end {
                    break;
                }
                if spans.len() >= MAX_TURNING {
                    return None;
                }
                let rem = limit.saturating_sub(used);
                if oi == old_end {
                    if new_end - ni > rem || !diff.new[ni..new_end].iter().all(is_plain) {
                        return None;
                    }
                    spans.push(ni..new_end);
                    break;
                }
                if ni == new_end {
                    spans.push(ni..ni);
                    break;
                }
                let max_step = rem.min(MAX_GAP).min(new_end - ni);
                let (sync_o, sync_n) = diff.find_sync(oi..old_end, ni..new_end, max_step)?;
                used += sync_n - ni;
                spans.push(ni..sync_n);
                (oi, ni) = (sync_o, sync_n);
            }
        }
    }
    if tail > 0 {
        matches.push((old_end..diff.old.len(), new_end..diff.new.len()));
    }
    let cycle_ranges = scene.turning();
    if let Some(kept) = kept && !kept.turning.is_empty() {
        let mut combined = spans.clone();
        for range in &kept.turning {
            let start = map_point(&matches, range.start, false, diff.new.len());
            let end = map_point(&matches, range.end, true, diff.new.len()).max(start);
            combined.push(start..end);
        }
        if let Some(merged) = normalize_turning(diff.new, combined, &cycle_ranges, limit) {
            return Some(merged);
        }
    }
    normalize_turning(diff.new, spans, &cycle_ranges, limit)
}

struct Still {
    scene: Scene,
    items: Range<usize>,
    letters: Rc<RefCell<Letters>>,
    is_part: bool,
}

impl Still {
    fn new(scene: &Scene, items: Range<usize>, letters: Letters) -> Self {
        Self { scene: scene.clone(), items, letters: Rc::new(RefCell::new(letters)), is_part: false }
    }
}

impl Render for Still {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (scene, items, letters, is_part) = (self.scene.clone(), self.items.clone(), self.letters.clone(), self.is_part);
        canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                panes::enter(window);
                let mut range = items;
                if range.start == 0 && !is_part {
                    group::begin_frame();
                    let skip = scene.visible_start(window.scale_factor());
                    if skip < range.end {
                        range.start = skip;
                    }
                }
                let mut letters = letters.borrow_mut();
                letters.begin_frame();
                scene.paint_items(range, &mut letters, window, cx);
                if !is_part {
                    damage::STILL.set(true);
                }
            },
        )
        .size_full()
    }
}

fn moving(turning: &[Range<usize>], scene: &Scene, kept: Option<&Steps>, cx: &mut App) -> Vec<Option<Entity<Still>>> {
    let has_texts = |items: &Range<usize>| scene.items()[items.clone()].iter().filter(|item| matches!(item.shape, Shape::Text(..))).nth(MIN_TEXTS - 1).is_some();
    let mut view = |(at, items): (usize, &Range<usize>)| {
        let known = kept.and_then(|kept| kept.moving.get(at)?.clone());
        has_texts(items).then(|| known.unwrap_or_else(|| cx.new(|_| Still::new(scene, items.clone(), Letters::that_repeat()))))
    };
    turning.iter().enumerate().map(&mut view).collect()
}

pub struct Views {
    stills: Vec<AnyElement>,
    moving: Vec<Option<AnyElement>>,
}

pub struct Steps {
    stills: Vec<Entity<Still>>,
    turning: Vec<Range<usize>>,
    moving: Vec<Option<Entity<Still>>>,
    painted: Cell<Vec<Bounds<Pixels>>>,
    quiet: u32,
}

impl Steps {
    pub fn new(scene: &Scene, cx: &mut App) -> Self {
        let mut still = scene.clone();
        still.parts.clear();
        Self::around(scene.turning(), &still, cx)
    }

    pub fn between(shown: &Scene, scene: &Scene, kept: Option<&Self>, cx: &mut App) -> Option<Self> {
        if scene.items().is_empty() {
            return None;
        }
        let diff = Diff::new(shown, scene);
        let small = diff.new.len() / 4;
        let large = diff.new.len().saturating_sub(MIN_KEPT).max(small);
        if let Some(kept) = kept && let Some(turning) = reuse(diff, scene, kept, large)
            && scene.parts.iter().all(|part| turning.iter().any(|items| items.start <= part.items.start && part.items.end <= items.end))
        {
            if turning.iter().map(Range::len).sum::<usize>() <= small {
                return Some(kept.with(turning, 0, scene, cx));
            }
            let smaller = diff_turning(diff, scene, Some(kept), small);
            let quiet = if smaller.is_some() { kept.quiet + 1 } else { 0 };
            if quiet < QUIET_FRAMES {
                return Some(kept.with(turning, quiet, scene, cx));
            }
            let turning = smaller?;
            return Some(Self { moving: moving(&turning, scene, Some(kept), cx), ..Self::around(turning, scene, cx) });
        }
        let turning = diff_turning(diff, scene, kept, small)
            .or_else(|| (large > small).then(|| diff_turning(diff, scene, kept, large))?)?;
        Some(Self { moving: moving(&turning, scene, kept, cx), ..Self::around(turning, scene, cx) })
    }

    fn with(&self, turning: Vec<Range<usize>>, quiet: u32, scene: &Scene, cx: &mut App) -> Self {
        Self { stills: self.stills.clone(), moving: moving(&turning, scene, Some(self), cx), turning, painted: self.painted.take().into(), quiet }
    }

    fn around(turning: Vec<Range<usize>>, scene: &Scene, cx: &mut App) -> Self {
        let starts = std::iter::once(0).chain(turning.iter().map(|items| items.end));
        let ends = turning.iter().map(|items| items.start).chain([scene.items().len()]);
        let stills = starts.zip(ends).map(|(start, end)| cx.new(|_| Still::new(scene, start..end, Letters::default()))).collect();
        Self { stills, turning, moving: Vec::new(), painted: Cell::default(), quiet: 0 }
    }

    pub fn whole(scene: &Scene, kept: Option<&Self>, cx: &mut App) -> Option<Self> {
        let turning = vec![0..scene.items().len()];
        let moving = moving(&turning, scene, kept, cx);
        moving[0].is_some().then(|| Self { stills: Vec::new(), turning, moving, painted: Cell::default(), quiet: 0 })
    }

    pub fn is_whole(&self) -> bool {
        self.stills.is_empty()
    }

    pub fn show(&self, scene: &Scene, cx: &mut App) {
        for (view, items) in self.moving.iter().zip(&self.turning) {
            let Some(view) = view else { continue };
            view.update(cx, |view, cx| {
                (view.scene, view.items, view.is_part) = (scene.clone(), items.clone(), !self.is_whole());
                cx.notify();
            });
        }
    }

    pub fn prepaint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> Views {
        let mut prepaint = |view: &Entity<Still>| {
            let mut element = view.clone().cached(StyleRefinement::default().size_full()).into_any_element();
            element.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
            element
        };
        Views {
            stills: self.stills.iter().map(&mut prepaint).collect(),
            moving: self.moving.iter().map(|view| view.as_ref().map(&mut prepaint)).collect(),
        }
    }

    pub fn paint(&self, scene: &Scene, views: Views, window: &mut Window, cx: &mut App) {
        scene.show_cursor(window);
        let (mut stills, mut moving, mut letters) = (views.stills.into_iter(), views.moving.into_iter(), Letters::default());
        for items in &self.turning {
            if let Some(mut still) = stills.next() {
                still.paint(window, cx);
            }
            match moving.next().flatten() {
                Some(mut view) => view.paint(window, cx),
                None => scene.paint_items(items.clone(), &mut letters, window, cx),
            }
        }
        for mut still in stills {
            still.paint(window, cx);
        }
        scene.mark_parts(&self.turning, &self.painted, window);
    }
}

#[ffi_export]
pub fn loom_path_cycle(colors: c_slice::Ref<'_, u32>, time: f64, every: f64) -> bool {
    stage(|s| {
        let ahead = time - staged_at();
        if s.parts.is_open() || s.layers.is_open() || s.blend.is_some() || !s.stops.is_empty() || !(1..=LONGEST).contains(&colors.len()) || !ahead.is_finite() || !(every > 0.) {
            return false;
        }
        let start = s.frame.colors.len();
        s.frame.colors.extend_from_slice(&colors);
        s.cycle = Some(Cycle { start, len: colors.len(), ahead, every });
        true
    })
}
