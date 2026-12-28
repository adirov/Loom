use super::{Point, swift_max};
use crate::layout::tree::Kind;
use crate::model::Frame;
use std::ops::RangeInclusive;

#[derive(Clone, Copy, Default, Debug)]
pub struct Mode {
    pub horizontal: bool,
    pub hold: bool,
    pub grid: bool,
    pub lazy: bool,
}
impl Mode {
    fn main(self, p: Point) -> f64 {
        if self.horizontal { p.x } else { p.y }
    }
    fn bounds(self, frame: Frame) -> (f64, f64) {
        let (start, size) = if self.horizontal {
            (frame.x, frame.width)
        } else {
            (frame.y, frame.height)
        };
        if size < 0. {
            (start + size, start)
        } else {
            (start, start + size)
        }
    }
    pub fn autoscroll(self, p: Point, frame: Frame) -> f64 {
        let main = self.main(p);
        let (start, end) = self.bounds(frame);
        if main < start {
            main - start
        } else {
            swift_max(0., main - end)
        }
    }
    pub fn target(
        self,
        point: Point,
        mirror_width: Option<f64>,
        padding: Point,
        slots: &[Frame],
        hole: usize,
        lazy_index: impl FnOnce(Point) -> Option<usize>,
    ) -> Option<usize> {
        let p = Point {
            x: mirror_width.map_or(point.x, |w| w - point.x),
            y: point.y,
        };
        if self.lazy {
            return lazy_index(Point {
                x: p.x - padding.x,
                y: p.y - padding.y,
            });
        }
        if self.grid {
            return slots.iter().position(|s| {
                p.x >= s.x && p.x < s.x + s.width && p.y >= s.y && p.y < s.y + s.height
            });
        }
        let main = self.main(p);
        if main < self.bounds(*slots.first()?).0 {
            return Some(0);
        }
        if main >= self.bounds(*slots.last()?).1 {
            return Some(slots.len() - 1);
        }
        let low = slots.partition_point(|&s| self.bounds(s).1 <= main);
        Some(
            if slots.get(low).is_some_and(|&s| main >= self.bounds(s).0) {
                low
            } else {
                hole
            },
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Waiting,
    Dragging,
    Landing,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Continue,
    Revert,
    End,
}

#[derive(Debug)]
pub struct Drag {
    from: usize,
    range: RangeInclusive<usize>,
    mode: Mode,
    top: f64,
    bottom: f64,
    hole: usize,
    down: Point,
    pointer: Point,
    origin: Point,
    phase: Phase,
    followed: bool,
}
impl Drag {
    pub fn new(
        from: usize,
        range: RangeInclusive<usize>,
        down: Point,
        row: Frame,
        mode: Mode,
    ) -> Option<Self> {
        if !range.contains(&from) {
            return None;
        }
        let (top, bottom) = mode.bounds(row);
        Some(Self {
            from,
            range,
            mode,
            top,
            bottom,
            hole: from,
            down,
            pointer: down,
            origin: Point::default(),
            phase: Phase::Waiting,
            followed: false,
        })
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn hole(&self) -> usize {
        self.hole
    }
    pub fn from(&self) -> usize {
        self.from
    }
    pub fn moved(&self) -> bool {
        self.from != self.hole
    }
    pub fn starts_lift(&mut self, point: Point) -> bool {
        if self.mode.hold {
            self.pointer = point;
            return false;
        }
        if self.mode.grid {
            return (point.x - self.down.x).hypot(point.y - self.down.y) > 4.;
        }
        let main = self.mode.main(point);
        main < self.top || main >= self.bottom
    }
    pub fn finish_hold(&mut self) -> bool {
        if (self.pointer.x - self.down.x).abs() <= 2. && (self.pointer.y - self.down.y).abs() <= 2.
        {
            self.down = self.pointer;
            true
        } else {
            false
        }
    }
    pub fn lift(&mut self, origin: Point) {
        self.origin = origin;
        self.phase = Phase::Dragging
    }
    pub fn land(&mut self) {
        self.phase = Phase::Landing
    }
    pub fn position(&self, p: Point, current: Point, start: Option<f64>) -> Point {
        if self.mode.grid {
            return Point {
                x: (self.origin.x + p.x - self.down.x).round(),
                y: (self.origin.y + p.y - self.down.y).round(),
            };
        }
        if self.mode.horizontal {
            Point {
                x: swift_max(
                    start.unwrap_or(f64::NEG_INFINITY),
                    (self.top + p.x - self.down.x).round(),
                ),
                y: current.y,
            }
        } else {
            Point {
                x: current.x,
                y: swift_max(start.unwrap_or(0.), (self.top + p.y - self.down.y).round()),
            }
        }
    }
    pub fn springs(&mut self) -> bool {
        let first = !self.followed;
        self.followed = true;
        first && !self.mode.grid && !(self.mode.horizontal && self.mode.hold)
    }
    pub fn autoscroll(&self, p: Point, frame: Frame) -> f64 {
        self.mode.autoscroll(p, frame)
    }
    pub fn destination(&self, index: isize, mut movable: impl FnMut(usize) -> bool) -> usize {
        let target = (index.max(0) as usize).clamp(*self.range.start(), *self.range.end());
        if !self.mode.lazy {
            return target;
        }
        let mut reached = self.hole;
        while reached != target {
            let next = if target < reached {
                reached - 1
            } else {
                reached + 1
            };
            if !movable(next) {
                break;
            }
            reached = next;
        }
        reached
    }
    pub fn fate(&self, busy: bool, current: bool) -> Fate {
        if busy && self.phase != Phase::Landing {
            Fate::Revert
        } else if self.phase != Phase::Waiting && !current {
            Fate::End
        } else {
            Fate::Continue
        }
    }
}

pub struct Row {
    pub drag: Drag,
    pub slots: Vec<Frame>,
    order: Option<Vec<u32>>,
}
impl Row {
    pub fn new(drag: Drag) -> Self {
        Self {
            drag,
            slots: Vec::new(),
            order: None,
        }
    }
    pub fn current(&self, index: Option<usize>, order: Option<&[u32]>) -> bool {
        index == Some(self.drag.hole) && order == self.order.as_deref()
    }
    pub fn lift(
        &mut self,
        index: Option<usize>,
        order: Option<&[u32]>,
        origin: Point,
        slots: &[Frame],
    ) -> bool {
        if index != Some(self.drag.hole) {
            return false;
        }
        self.order = order.map(<[u32]>::to_vec);
        if !self.drag.mode.lazy {
            self.slots.clear();
            self.slots.extend_from_slice(slots)
        }
        self.drag.lift(origin);
        true
    }
    pub fn moved_to(&mut self, index: usize, order: Option<&[u32]>) {
        if !self.drag.range.contains(&index) {
            return;
        }
        self.drag.hole = index;
        if let Some(order) = order {
            let buffer = self.order.get_or_insert_default();
            buffer.clear();
            buffer.extend_from_slice(order)
        } else {
            self.order = None
        }
    }
    pub fn finish(self, emit: bool, current: bool) -> Option<(usize, usize)> {
        (emit && current && self.drag.moved()).then_some((self.drag.from, self.drag.hole))
    }
}

pub fn movable_range(
    index: usize,
    count: usize,
    reach: usize,
    headers: Option<&[usize]>,
    movable: impl Fn(usize) -> Option<bool>,
) -> Option<RangeInclusive<usize>> {
    if index >= count || movable(index) != Some(true) {
        return None;
    }
    let (mut start, mut end) = (0, count - 1);
    if let Some(headers) = headers {
        let next = headers.partition_point(|&h| h <= index);
        if next > 0 {
            let header = headers[next - 1];
            if header == index {
                return None;
            }
            start = header + 1;
        }
        if let Some(&header) = headers.get(next) {
            end = end.min(header - 1)
        }
    }
    let (mut low, mut high) = (index, index);
    while low > start && index - low < reach && movable(low - 1) == Some(true) {
        low -= 1
    }
    while high < end && high - index < reach && movable(high + 1) == Some(true) {
        high += 1
    }
    if headers.is_some() {
        if low > start && movable(low - 1).is_none() {
            low = start
        }
        if high < end && movable(high + 1).is_none() {
            high = end
        }
    }
    Some(low..=high)
}

pub fn offset(index: usize, delta: isize, range: &RangeInclusive<usize>) -> Option<usize> {
    index
        .checked_add_signed(delta)
        .filter(|i| range.contains(i))
}

pub fn actions<'a>(
    index: usize,
    range: RangeInclusive<usize>,
    horizontal: bool,
    mut localize: impl FnMut(&'static str) -> Option<&'a str>,
) -> impl Iterator<Item = (&'a str, isize)> {
    let labels = if horizontal {
        [
            ("VoiceOver.Common.MoveEarlier", "Move Earlier"),
            ("VoiceOver.Common.MoveLater", "Move Later"),
        ]
    } else {
        [
            ("VoiceOver.Common.MoveUp", "Move Up"),
            ("VoiceOver.Common.MoveDown", "Move Down"),
        ]
    };
    labels
        .into_iter()
        .zip([-1, 1])
        .filter_map(move |((key, fallback), delta)| {
            offset(index, delta, &range)?;
            Some((
                localize(key)
                    .filter(|&name| name != key)
                    .unwrap_or(fallback),
                delta,
            ))
        })
}
#[cfg(test)]
#[path = "reorder_tests.rs"]
mod tests;

pub fn row_group(row: u8, parent: u8) -> bool {
    row == Kind::Group as u8 && parent == Kind::ForEach as u8
}

pub fn descends(child: Kind) -> bool {
    matches!(child, Kind::Conditional | Kind::Group | Kind::Bind)
}

pub fn horizontal(kind: Kind) -> bool {
    matches!(kind, Kind::HStack | Kind::HScroll | Kind::HList)
}
