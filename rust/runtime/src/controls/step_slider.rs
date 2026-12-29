use super::{Point, swift_max, swift_min};
use crate::{
    layout::box_model::{Insets, Size},
    model::Frame,
};
use crate::{
    model::Value,
    values::{Result, Values},
};
use loom_motion::{Curve, CurveKind};

pub const SETTLE: Curve = Curve::new(CurveKind::Bezier([0.5, 1. + 0.4 / 3., 1., 1.]), 0.35, 0.);
pub fn fade(time: f64) -> f64 {
    Curve::named("easeOut", 0.2, 0.).progress(time)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settle {
    pub from: f64,
    pub to: f64,
    pub begin: f64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct StepRelease {
    pub from: f64,
    pub index: usize,
    pub changes: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lens {
    Unchanged,
    Remove,
    Update,
}

#[derive(Debug, Default)]
pub struct StepSlider {
    pub current: usize,
    pub settle: Option<Settle>,
    pub press: Option<(f64, bool)>,
    pub committed: Option<(usize, f64)>,
    pub reported: Option<usize>,
    pub host_current: usize,
    pub count: usize,
    pub shown: bool,
}

impl StepSlider {
    pub fn index(value: f64, count: usize) -> usize {
        if !value.is_finite() || count == 0 {
            0
        } else {
            (value.round() as usize).min(count - 1)
        }
    }
    pub fn target(&self) -> f64 {
        self.press.map_or(self.current as f64, |p| p.0)
    }
    pub fn held_until(&self) -> Option<f64> {
        self.committed.map(|p| p.1)
    }
    pub fn lifted(&self) -> bool {
        self.press.is_some_and(|p| p.1)
    }
    pub fn tracking(&self) -> bool {
        self.press.is_some()
    }
    pub fn lens(
        &self,
        installed: bool,
        reduce_motion: bool,
        enabled: impl FnOnce() -> bool,
    ) -> Lens {
        if reduce_motion {
            Lens::Remove
        } else if !self.lifted() && !installed {
            Lens::Unchanged
        } else if self.count > 0 && enabled() {
            Lens::Update
        } else {
            Lens::Remove
        }
    }

    pub fn show(&mut self, value: f64, count: usize, changed: bool, time: f64) -> bool {
        self.count = count;
        self.host_current = Self::index(value, count);
        let mut next = self.host_current;
        if let Some((value, until)) = self.committed {
            if self.host_current == value || time > until || value >= count {
                self.committed = None;
            } else {
                next = value;
            }
        }
        if self.committed.is_none() && !self.tracking() {
            self.reported = None;
        }
        if !changed && next == self.current && self.shown {
            return false;
        }
        self.shown = true;
        self.current = next;
        if !self.tracking() {
            self.settle = None;
        }
        true
    }

    pub fn position(&self, time: f64) -> f64 {
        self.settle
            .map_or_else(|| self.target(), |s| s.position(time))
    }

    pub fn settle(&self, time: f64) -> Option<Settle> {
        self.settle.filter(|s| time < s.begin + SETTLE.duration)
    }

    pub fn press(
        &mut self,
        point: Point,
        geometry: &Geometry,
        lifts: bool,
        reduce_motion: bool,
        time: f64,
    ) -> Option<f64> {
        if geometry.count == 0 || !geometry.contains(point) {
            return None;
        }
        let from = self.position(time);
        self.committed = None;
        self.press = Some((geometry.position(point.x), lifts && !reduce_motion));
        self.current = Self::index(self.target(), geometry.count);
        self.move_from(from, reduce_motion, time);
        Some(from)
    }
    pub fn drag(&mut self, x: f64, geometry: &Geometry) -> bool {
        let Some(press) = &mut self.press else {
            return false;
        };
        if geometry.count == 0 {
            return false;
        }
        self.settle = None;
        press.0 = geometry.position(x);
        self.current = Self::index(self.target(), geometry.count);
        true
    }
    pub fn release(&mut self, reduce_motion: bool, time: f64) -> Option<StepRelease> {
        self.press?;
        if self.count == 0 {
            self.cancel();
            return None;
        }
        let from = self.position(time);
        self.current = Self::index(self.target(), self.count);
        self.press = None;
        self.move_from(from, reduce_motion, time);
        let changes = self.host_current != self.current
            || self.reported.unwrap_or(self.current) != self.current;
        self.committed = changes.then_some((self.current, time + 0.42 + 1.));
        Some(StepRelease {
            from,
            index: self.current,
            changes,
        })
    }
    fn move_from(&mut self, from: f64, reduce_motion: bool, time: f64) {
        let to = self.target();
        self.settle = ((from - to).abs() > 0.001 && !reduce_motion).then_some(Settle {
            from,
            to,
            begin: time,
        });
    }
    pub fn cancel(&mut self) -> bool {
        if self.press.take().is_none() {
            return false;
        }
        self.current = self.host_current;
        self.settle = None;
        true
    }
    pub fn drop_commit(&mut self) {
        self.committed = None;
    }
    pub fn report(&mut self, index: usize) {
        self.reported = Some(index);
    }
    pub fn step(&mut self, delta: isize) -> Option<usize> {
        if self.count == 0 {
            return None;
        }
        let next = self
            .current
            .saturating_add_signed(delta)
            .min(self.count - 1);
        if next == self.current {
            return None;
        }
        self.committed = None;
        self.current = next;
        self.settle = None;
        Some(next)
    }
}

impl Settle {
    pub fn position(self, time: f64) -> f64 {
        self.from + (self.to - self.from) * SETTLE.progress(time - self.begin)
    }
    pub fn samples(self) -> impl Iterator<Item = (f64, f64)> {
        (0..=60).map(move |i| {
            let f = i as f64 / 60.;
            (
                f,
                self.from + (self.to - self.from) * SETTLE.progress(f * SETTLE.duration),
            )
        })
    }
    pub fn dot_track(self, index: usize, passed: &mut Vec<bool>, times: &mut Vec<f64>) -> bool {
        passed.clear();
        times.clear();
        times.push(0.);
        for (time, position) in self.samples() {
            let next = Geometry::passed(index, position);
            if passed.last() == Some(&next) {
                continue;
            }
            if !passed.is_empty() {
                times.push(time);
            }
            passed.push(next);
        }
        if passed.len() < 2 {
            return false;
        }
        times.push(1.);
        true
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    pub size: Size,
    pub count: usize,
    pub min_x: f64,
    pub line_width: f64,
    pub per: f64,
    pub insets: Insets,
    pub shift: f64,
    pub start: f64,
    pub end: f64,
}

fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame {
        x,
        y,
        width,
        height,
    }
}

impl Geometry {
    pub fn new(
        size: Size,
        count: usize,
        insets: Insets,
        titled: bool,
        markers: &[f64],
        scale: f64,
    ) -> Self {
        let shift = if titled { 24. - insets.bottom } else { 0. };
        let gap = if markers.is_empty() { 0. } else { 12. };
        let start = insets.leading + markers.first().copied().unwrap_or(0.) + gap;
        let end = size.width - insets.trailing - markers.get(1).copied().unwrap_or(0.) - gap;
        let available = swift_max(0., end - start - 32.);
        let scale = swift_max(1., scale);
        let even = available / count.saturating_sub(1).max(1) as f64;
        let per = if even < 4. {
            even
        } else {
            (even * scale).floor() / scale
        };
        let (line_width, min_x) = if count > 1 && even >= 4. {
            let width = per * (count - 1) as f64;
            (
                width,
                start + 16. + (swift_max(0., available - width) / 2. * scale).floor() / scale,
            )
        } else {
            (
                available,
                if available > 0. {
                    start + 16.
                } else {
                    (start + end) / 2.
                },
            )
        };
        Self {
            size,
            count,
            min_x,
            line_width,
            per,
            insets,
            shift,
            start,
            end,
        }
    }
    fn y(&self, height: f64) -> f64 {
        ((self.size.height - height) / 2.).round() + self.shift
    }
    pub fn marks(&self) -> std::ops::Range<usize> {
        0..if self.per < 4. { 0 } else { self.count }
    }
    pub fn stride(&self) -> usize {
        if self.per < 4. {
            swift_min(self.count.max(1) as f64, (4. / self.per).ceil()) as usize
        } else {
            1
        }
    }
    pub fn passed(index: usize, pos: f64) -> bool {
        index as f64 <= pos + 0.001
    }
    pub fn center(&self, index: usize) -> f64 {
        self.min_x + self.per * index as f64
    }
    pub fn center_x(&self, pos: f64) -> f64 {
        let Some(last) = self.count.checked_sub(1) else {
            return self.min_x;
        };
        let value = swift_min(swift_max(pos, 0.), last as f64);
        let index = value.floor() as usize;
        let a = self.center(index);
        a + (self.center((index + 1).min(last)) - a) * (value - index as f64)
    }
    pub fn remainder(&self, pos: f64) -> f64 {
        swift_max(
            0.,
            self.min_x + self.line_width - (self.min_x + self.per * pos),
        )
    }
    pub fn position(&self, x: f64) -> f64 {
        if self.count <= 1 || !(self.per > 0.) {
            return 0.;
        }
        swift_max(
            0.,
            swift_min((x - self.min_x) / self.per, (self.count - 1) as f64),
        )
    }
    pub fn line(&self) -> Frame {
        frame(self.min_x, self.y(2.), self.line_width, 2.)
    }
    pub fn square(&self, index: usize) -> Frame {
        frame(self.center(index) - 5., self.y(10.), 10., 10.)
    }
    pub fn dot(&self, index: usize) -> Frame {
        let q = self.square(index);
        frame(q.x + 3., q.y + 3., 4., 4.)
    }
    pub fn marker(&self, index: usize, s: Size) -> Frame {
        frame(
            if index == 0 {
                self.insets.leading
            } else {
                self.size.width - self.insets.trailing - s.width
            },
            self.y(s.height),
            s.width,
            s.height,
        )
    }
    pub fn caption(&self, s: Size) -> Frame {
        frame(
            ((self.size.width - s.width) / 2.).round(),
            self.insets.top,
            s.width,
            s.height,
        )
    }
    pub fn title_room(previous: Frame, end: (Frame, Option<Frame>)) -> (f64, f64) {
        (previous.x + previous.width + 4., end.1.unwrap_or(end.0).x - 6.)
    }

    pub fn title(
        &self,
        index: usize,
        s: Size,
        image: Option<Size>,
        room: Option<(f64, f64)>,
    ) -> (Frame, Option<Frame>) {
        let y = self.square(index).y - 15. - s.height;
        let low = swift_min(self.start, self.end);
        let high = swift_max(self.start, self.end);
        let width = image.map_or(s.width, |i| i.width + 2. + s.width);
        let mut x = swift_min(
            swift_max(self.center(index) - width / 2., low),
            swift_max(low, high - width),
        );
        if let Some((from, to)) = room
            && x + width > to
        {
            x = to - width;
            if x < from {
                let none = frame(to, y, 0., s.height);
                return (none, image.map(|_| none));
            }
        }
        (
            frame(image.map_or(x, |i| x + i.width + 2.), y, s.width, s.height),
            image.map(|i| frame(x, y, i.width, i.height)),
        )
    }
    pub fn thumb(&self, pos: f64) -> Frame {
        frame(self.center_x(pos) - 16., self.y(20.) + 10. - 10., 32., 20.)
    }
    pub fn lifted(rest: Frame) -> Frame {
        frame(
            super::frame_midpoint(rest.x, rest.width) - 23.,
            super::frame_midpoint(rest.y, rest.height) - 14.,
            46.,
            28.,
        )
    }
    pub fn press_area(&self) -> Option<Frame> {
        let last = self.count.checked_sub(1)?;
        Some(frame(
            self.center(0) - 20.,
            self.y(20.) + 10. - 16.,
            self.center(last) - self.center(0) + 40.,
            32.,
        ))
    }
    pub fn contains(&self, p: Point) -> bool {
        self.press_area().is_some_and(|r| {
            p.x >= r.x && p.x < r.x + r.width && p.y >= r.y && p.y < r.y + r.height
        })
    }
    pub fn step_rects(&self) -> impl Iterator<Item = Frame> + '_ {
        (0..self.count).map(|index| frame(self.center(index) - 10., self.y(20.), 20., 20.))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensPose {
    pub start: Frame,
    pub frame: Frame,
    pub lifted: bool,
}
impl StepSlider {
    pub fn lens_pose(&self, geometry: &Geometry, previous: Option<Frame>) -> LensPose {
        let rest = geometry.thumb(self.target());
        LensPose {
            start: previous.unwrap_or(rest),
            frame: if self.lifted() {
                Geometry::lifted(rest)
            } else {
                rest
            },
            lifted: self.lifted(),
        }
    }
}

#[cfg(test)]
#[path = "step_tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepOption {
    pub title: Value,
    pub image: Value,
    pub label: Value,
}

pub fn options(
    values: Values<'_>,
    steps: Value,
) -> Result<impl ExactSizeIterator<Item = Result<StepOption>> + '_> {
    let list = match steps {
        Value::List(range) => values.list(range)?,
        _ => &[],
    };
    Ok(list.iter().map(move |&step| {
        let Value::Record(id) = step else {
            return Ok(StepOption {
                title: step,
                image: Value::Null,
                label: step,
            });
        };
        let (keys, items) = values.record(id)?;
        let (mut title, mut image, mut label) = (Value::Null, Value::Null, None);
        for (&key, &item) in keys.iter().zip(items) {
            match values.string(key)? {
                "title" => title = item,
                "image" => image = item,
                "label" => label = Some(item),
                _ => (),
            }
        }
        Ok(StepOption {
            title,
            image,
            label: label.unwrap_or(title),
        })
    }))
}

pub fn markers(values: Values<'_>, value: Value) -> Result<Option<[f64; 2]>> {
    if let Value::List(range) = value
        && let &[a, b] = values.list(range)?
        && let (Some(low), Some(high)) = (values.double(a), values.double(b))
    {
        return Ok(Some([low, high]));
    }
    Ok(None)
}
