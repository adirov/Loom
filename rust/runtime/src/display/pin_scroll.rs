mod travel;

use crate::identity::InstanceId;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PinPosition {
    Viewport(f64),
    Content(f64),
}

impl PinPosition {
    pub fn screen(self, offset: f64) -> f64 {
        match self { Self::Viewport(y) => y, Self::Content(y) => y - offset }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PinBounds {
    pub start: f64,
    pub end: f64,
    pub height: f64,
    pub line: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PinLayer {
    pub bounds: PinBounds,
    pub level: isize,
    pub edge: u8,
}

impl PinLayer {
    pub fn moved(from: f64, old_end: f64, offset: f64, end: f64, handler: bool) -> bool {
        handler && from != offset && (old_end - from - end + offset).abs() > 0.01
    }

    pub fn keeps(origin: f64, at: f64, old: f64, previous: f64, distance: f64) -> bool {
        (origin + at - old - previous - distance).abs() < 0.01
    }

    #[inline]
    pub fn resolve(
        start_y: f64, end_y: f64, last_height: f64, origin: f64, viewport: f64,
        first: isize, target: isize, before: bool, lower: bool,
        level: isize, rule: PinBounds,
    ) -> Option<Self> {
        let start = usize::try_from(first).ok()?;
        let last = usize::try_from(target).ok()?;
        if last < start || last == start && before {
            return None;
        }
        let mut end = end_y;
        if !before {
            end += last_height;
        }
        let bounds = PinBounds {
            start: origin + start_y + rule.start,
            end: origin + end - rule.end,
            height: rule.height,
            line: if lower { viewport - rule.line - rule.height } else { rule.line },
        };
        Some(Self { bounds, level, edge: if lower { 2 } else { 1 } })
    }

    pub fn leaders(&self, layers: &[Self], out: &mut [usize]) -> usize {
        if self.edge == 0 || self.level == 0 || out.len() < layers.len() {
            return 0;
        }
        let mut count = 0;
        for (index, layer) in layers.iter().enumerate() {
            if layer.edge == self.edge && layer.level < self.level {
                out[count] = index;
                count += 1;
            }
        }
        count
    }
}

impl PinBounds {
    fn top(self, offset: f64, interval: &mut Interval) -> Edge {
        let first = interval.max(Edge::content(self.start), Edge::fixed(offset + self.line));
        interval.min(first, Edge::content(self.end - self.height))
    }

    fn place(self, offset: f64, viewport: f64, leading: impl Iterator<Item = Self>, interval: &mut Interval) -> (Edge, Option<usize>) {
        let mut y = self.top(offset, interval);
        let mut limit = self.end;
        let mut shown = Vec::new();
        for (index, leader) in leading.enumerate() {
            if !interval.less(Edge::content(leader.start), Edge::fixed(offset + viewport))
                || !interval.less(Edge::fixed(offset), Edge::content(leader.end)) { continue; }
            if limit == self.end && leader.start > self.start && leader.start < limit && (leader.start + leader.height - limit).abs() < 1. {
                limit = leader.start;
            }
            let top = leader.top(offset, interval);
            shown.push((index, top, top.plus(leader.height)));
        }
        let last = Edge::content(limit - self.height);
        y = interval.min(y, last);
        let mut leader = None;
        for _ in 0..2 {
            let mut lowest = None;
            for &(index, top, bottom) in &shown {
                if interval.less(top, y.plus(self.height)) && interval.less(y, bottom)
                    && lowest.is_none_or(|(_, previous)| interval.less(previous, bottom)) {
                    lowest = Some((index, bottom));
                }
            }
            let Some((index, bottom)) = lowest else { break };
            let pushed = interval.max(y, bottom);
            y = interval.min(last, pushed);
            leader = Some(index);
        }
        (y, leader)
    }

    pub fn placement(self, offset: f64, scale: f64, viewport: f64, leading: impl Iterator<Item = Self>) -> PinPlacement {
        let mut interval = Interval::default();
        let (top, leader) = self.place(offset, viewport, leading, &mut interval);
        let distance = (top.y - self.start).abs();
        let screen = top.y - offset;
        let scale = scale.max(1.);
        let snap = |y: f64| (y * scale).round() / scale;
        let shift = if distance < 0.01 { snap(top.y) + snap(-offset) } else { snap(screen) };
        if top.content {
            interval.split(screen + self.height);
        } else {
            for threshold in [0.01, 0.5, self.height / 2.] {
                interval.split(self.start - top.y - threshold);
                interval.split(self.start - top.y + threshold);
            }
        }
        let snap_difference = top.content && distance >= 0.01;
        PinPlacement {
            top: top.y, shift, leader: leader.map_or(-1, |i| i as isize),
            held: distance > 0.5 && top.y + self.height > offset, away: distance >= self.height / 2.,
            span: PinSpan {
                before: interval.before, after: interval.after, content: top.content,
                snap_difference, fractional: snap_difference && (top.y * scale).fract().abs() > 1e-8,
            },
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PinPlacement {
    pub top: f64,
    pub shift: f64,
    pub leader: isize,
    pub held: bool,
    pub away: bool,
    pub span: PinSpan,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PinSpan {
    pub before: f64,
    pub after: f64,
    pub content: bool,
    pub snap_difference: bool,
    pub fractional: bool,
}

#[derive(Clone, Copy)]
struct Edge {
    y: f64,
    content: bool,
}

impl Edge {
    fn content(y: f64) -> Self { Self { y, content: true } }
    fn fixed(y: f64) -> Self { Self { y, content: false } }
    fn plus(self, height: f64) -> Self { Self { y: self.y + height, ..self } }
}

struct Interval {
    before: f64,
    after: f64,
}

impl Default for Interval {
    fn default() -> Self {
        Self { before: f64::MIN, after: f64::MAX }
    }
}

impl Interval {
    fn split(&mut self, delta: f64) {
        if delta <= 0. { self.before = self.before.max(delta); }
        if delta >= 0. { self.after = self.after.min(delta); }
    }

    fn less(&mut self, a: Edge, b: Edge) -> bool {
        if a.content != b.content {
            self.split(if a.content { a.y - b.y } else { b.y - a.y });
        }
        a.y < b.y
    }

    fn min(&mut self, a: Edge, b: Edge) -> Edge {
        if self.less(a, b) || a.y == b.y && a.content { a } else { b }
    }

    fn max(&mut self, a: Edge, b: Edge) -> Edge {
        if self.less(b, a) || a.y == b.y && a.content { a } else { b }
    }
}

#[derive(Default)]
pub struct PinScroll {
    pub offset: f64,
    pub local: HashMap<InstanceId, f64>,
    pub fixed: HashSet<InstanceId>,
    pub(crate) shape: [u64; 3],
    anchor: f64,
    interval: Interval,
    scale: f64,
    fractional_anchor: bool,
    snapped_difference: bool,
}

impl PinScroll {
    pub fn plan(spans: &[(InstanceId, f64, PinSpan)], offset: f64, scale: f64) -> Option<Self> {
        if !offset.is_finite() || !scale.is_finite() || scale < 1. || spans.len() > crate::values::COLLECTION_LIMIT { return None; }
        let snapped = (offset * scale).round() / scale;
        if !snapped.is_finite() { return None; }
        let mut pins = Self { offset: snapped, anchor: offset, scale, ..Self::default() };
        for &(id, shift, span) in spans {
            let local = if span.content { shift + snapped } else { shift };
            if !local.is_finite() || !span.before.is_finite() || !span.after.is_finite() || pins.local.insert(id, local).is_some() { return None; }
            if !span.content { pins.fixed.insert(id); }
            pins.interval.before = pins.interval.before.max(span.before);
            pins.interval.after = pins.interval.after.min(span.after);
            pins.snapped_difference |= span.snap_difference;
            pins.fractional_anchor |= span.fractional;
        }
        Some(pins)
    }

    pub fn slide(&mut self, offset: f64) -> bool {
        let delta = offset - self.anchor;
        if !(self.interval.before < delta && delta < self.interval.after) { return false; }
        if delta != 0. && self.snapped_difference {
            let half_pixel = |x: f64| ((x * self.scale).fract().abs() - 0.5).abs() < 1e-8;
            if half_pixel(offset) || half_pixel(self.anchor) || self.fractional_anchor && (delta * self.scale).fract().abs() > 1e-8 { return false; }
        }
        let snapped = (offset * self.scale).round() / self.scale;
        if !snapped.is_finite() { return false; }
        self.offset = snapped;
        true
    }

    pub fn updates<'a>(&'a self, previous: Option<&'a Self>) -> impl Iterator<Item = (InstanceId, f64, bool)> + 'a {
        let previous = previous.filter(|old| old.shape == self.shape);
        self.local.iter().filter_map(move |(&id, &shift)| {
            let fixed = self.fixed.contains(&id);
            if previous.is_some_and(|old| old.local.get(&id) == Some(&shift) && old.fixed.contains(&id) == fixed) { return None; }
            Some((id, shift, fixed))
        })
    }

    pub fn positions(&self) -> impl Iterator<Item = (InstanceId, PinPosition)> + '_ {
        self.local.iter().map(|(&id, &y)| (id, if self.fixed.contains(&id) { PinPosition::Viewport(y) } else { PinPosition::Content(y) }))
    }

    pub fn screen(&self) -> HashMap<InstanceId, f64> {
        self.positions().map(|(id, position)| (id, position.screen(self.offset))).collect()
    }
}
