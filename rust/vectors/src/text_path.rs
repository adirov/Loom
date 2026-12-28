use crate::geometry::{Point, Rect};
use crate::number::{least, most};
use std::f64::consts::PI;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pen {
    pub line: i64,
    pub location: i64,
    pub x: f64,
    pub advance: f64,
    pub line_start: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub line: i64,
    pub location: i64,
    pub frame: Rect,
    pub origin: Point,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextBox {
    pub lines: i64,
    pub height: f64,
    pub origin: Point,
    pub is_centered: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub glyph: usize,
    pub copy: usize,
    pub center: Point,
    pub anchor: Point,
    pub distance: f64,
}

fn pen_order(a: &Pen, b: &Pen) -> std::cmp::Ordering {
    let place = |pen: &Pen| pen.line_start + pen.x + 0.0;
    place(a).total_cmp(&place(b)).then(a.location.cmp(&b.location))
}

enum Pens<'a> {
    Indexed(Vec<Option<(usize, &'a Pen)>>),
    Sorted(Vec<(usize, &'a Pen)>),
}

impl<'a> Pens<'a> {
    fn new(pens: &'a [Pen], tracking: f64) -> Self {
        let size = (2 * pens.len()).next_power_of_two();
        let slot = |pen: &Pen| pen.location as usize & (size - 1);
        let mut entries = vec![None; size];
        for pen in pens {
            if entries[slot(pen)].replace((0, pen)).is_some() {
                let mut ranked: Vec<_> = pens.iter().collect();
                ranked.sort_by(|a, b| pen_order(a, b));
                let mut sorted: Vec<_> = ranked.into_iter().enumerate().collect();
                sorted.sort_unstable_by_key(|(_, pen)| (pen.line, pen.location));
                return Self::Sorted(sorted);
            }
        }
        if tracking != 0.0 {
            let mut previous = None;
            for (index, (rank, pen)) in entries.iter_mut().flatten().enumerate() {
                if previous.is_some_and(|last| pen_order(last, pen).is_gt()) {
                    let mut ranked: Vec<_> = entries.iter().flatten().map(|&(_, pen)| pen).collect();
                    ranked.sort_unstable_by(|a, b| pen_order(a, b));
                    for (rank, pen) in ranked.into_iter().enumerate() {
                        entries[slot(pen)] = Some((rank, pen));
                    }
                    break;
                }
                previous = Some(*pen);
                *rank = index;
            }
        }
        Self::Indexed(entries)
    }

    fn get(&self, line: i64, location: i64) -> Option<(usize, &'a Pen)> {
        match self {
            Self::Indexed(entries) => entries[location as usize & (entries.len() - 1)]
                .filter(|(_, pen)| pen.line == line && pen.location == location),
            Self::Sorted(entries) => {
                let i = entries.binary_search_by_key(&(line, location), |(_, pen)| (pen.line, pen.location)).ok()?;
                Some(entries[i])
            }
        }
    }
}

pub fn layouts(text: &TextBox, pens: &[Pen], glyphs: &[Glyph], copies: usize, tracking: f64) -> Vec<Layout> {
    if copies == 0 || pens.is_empty() || glyphs.is_empty() {
        return Vec::new();
    }
    let line_height = if text.lines == 0 { 0.0 } else { text.height / text.lines as f64 };
    let known = Pens::new(pens, tracking);
    let mut result = Vec::with_capacity(glyphs.len() * copies);
    for (glyph, Glyph { line, location, frame, origin }) in glyphs.iter().enumerate() {
        let Some((rank, pen)) = known.get(*line, *location) else {
            continue;
        };
        let (width, height) = (frame.width.abs(), frame.height.abs());
        if !(width > 0.0 && height > 0.0) {
            continue;
        }
        let y = if text.is_centered {
            text.origin[1] + *line as f64 * line_height + line_height / 2.0
        } else {
            text.origin[1] + origin[1]
        };
        let center = [text.origin[0] + origin[0] + pen.x + pen.advance / 2.0, y];
        result.push(Layout {
            glyph,
            copy: 0,
            center,
            anchor: [(center[0] - frame.min_x()) / width, (center[1] - frame.min_y()) / height],
            distance: pen.line_start + pen.x + pen.advance / 2.0 + tracking * (rank as f64 + 0.5),
        });
    }
    let count = result.len();
    for copy in 1..copies {
        result.extend_from_within(..count);
        result[copy * count..].iter_mut().for_each(|layout| layout.copy = copy);
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub point: Point,
    pub angle: f64,
}

#[derive(Clone, Debug)]
pub struct RoundedPath {
    middle: Point,
    radius: f64,
    corner: f64,
    length: f64,
    sides: [Side; 4],
}

#[derive(Clone, Copy, Debug)]
struct Side {
    length: f64,
    start: Point,
    corner: Point,
    angle: f64,
    turn: [f64; 2],
}

impl RoundedPath {
    pub fn new(rect: &Rect, radius: f64) -> Self {
        let (width, height) = (rect.width.abs(), rect.height.abs());
        let radius = most(0.0, least(least(radius, width / 2.0), height / 2.0));
        let corner = PI * radius / 2.0;
        let (across, down) = (width - 2.0 * radius, height - 2.0 * radius);
        let (left, top, right, bottom) = (rect.min_x(), rect.min_y(), rect.max_x(), rect.max_y());
        let (inner_left, inner_top) = (left + radius, top + radius);
        let (inner_right, inner_bottom) = (right - radius, bottom - radius);
        let side =
            |length, start, corner, angle: f64| Side { length, start, corner, angle, turn: angle.sin_cos().into() };
        let sides = [
            side(across, [inner_left, top], [inner_right, inner_top], 0.0),
            side(down, [right, inner_top], [inner_right, inner_bottom], PI / 2.0),
            side(across, [inner_right, bottom], [inner_left, inner_bottom], PI),
            side(down, [left, inner_bottom], [inner_left, inner_top], PI * 3.0 / 2.0),
        ];
        let length = sides.iter().fold(0.0, |sum, side| sum + side.length + corner);
        Self { middle: rect.middle(), radius, corner, length, sides }
    }

    pub fn length(&self) -> f64 {
        self.length
    }

    pub fn place(&self, distance: f64, inset: f64) -> Place {
        let (point, angle, [sin, cos]) = self.edge(distance);
        let point = if inset == 0.0 { point } else { [point[0] - sin * inset, point[1] + cos * inset] };
        Place { point, angle }
    }

    fn edge(&self, distance: f64) -> (Point, f64, [f64; 2]) {
        if self.length.is_nan() || self.length <= 0.0 {
            return (self.middle, 0.0, [0.0, 1.0]);
        }
        let mut rest = if distance.abs() < self.length { distance } else { distance % self.length };
        if rest < 0.0 {
            rest += self.length;
        }
        for (place, side) in self.sides.iter().enumerate() {
            if rest <= side.length {
                let [sin, cos] = side.turn;
                return ([side.start[0] + cos * rest, side.start[1] + sin * rest], side.angle, side.turn);
            }
            rest -= side.length;
            if rest <= self.corner || place == 3 {
                let swept = if self.radius > 0.0 { least(rest, self.corner) / self.radius } else { 0.0 };
                let angle = side.angle + swept;
                let (sin, cos) = angle.sin_cos();
                let point = [side.corner[0] + self.radius * sin, side.corner[1] - self.radius * cos];
                return (point, angle, [sin, cos]);
            }
            rest -= self.corner;
        }
        (self.sides[0].start, 0.0, [0.0, 1.0])
    }

    fn around(&self, steps: usize, inset: f64) -> impl Iterator<Item = Place> {
        let mut last = None;
        (0..=steps).map(move |step| {
            let Place { point, angle } = self.place(self.length * step as f64 / steps as f64, inset);
            let whole = last.map_or(angle, |(before, whole)| {
                let mut turn: f64 = angle - before;
                while turn > PI {
                    turn -= 2.0 * PI;
                }
                while turn < -PI {
                    turn += 2.0 * PI;
                }
                whole + turn
            });
            last = Some((angle, whole));
            Place { point, angle: whole }
        })
    }
}

pub fn animation_steps(length: f64) -> usize {
    if length > 0.0 { most(8.0, least(4096.0, (length / 2.0).ceil())) as usize } else { 8 }
}

pub fn wrapped_start(offset: f64, length: f64) -> f64 {
    if !(offset.is_finite() && length.is_finite() && length > 0.0) {
        return 0.0;
    }
    let start = offset % length;
    let start = if start < 0.0 { start + length } else { start };
    if start == 0.0 { 0.0 } else { start }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextPath {
    pub rect: Rect,
    pub radius: f64,
    pub offset: f64,
    pub speed: f64,
    pub inset: f64,
    pub copies: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cluster {
    pub distance: f64,
    pub copy: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub duration: f64,
    pub steps: Vec<Place>,
    pub offsets: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub carried: f64,
    pub places: Vec<Place>,
    pub animation: Option<Animation>,
}

impl TextPath {
    pub fn plan(&self, clusters: &[Cluster], is_animated: bool, carried: f64) -> Plan {
        let path = RoundedPath::new(&self.rect, self.radius);
        let is_moving = is_animated && self.speed > 0.0 && path.length > 0.0;
        let carried = if is_moving { carried % most(1.0, path.length) } else { 0.0 };
        let spacing = if self.copies > 0 { path.length / self.copies as f64 } else { 0.0 };
        let distance = |cluster: &Cluster| cluster.distance + self.offset + carried + cluster.copy as f64 * spacing;
        let animation = is_moving.then(|| Animation {
            duration: path.length / self.speed,
            steps: path.around(animation_steps(path.length), self.inset).collect(),
            offsets: clusters
                .iter()
                .map(|cluster| wrapped_start(distance(cluster), path.length) / self.speed)
                .collect(),
        });
        let places = clusters.iter().map(|cluster| path.place(distance(cluster), self.inset)).collect();
        Plan { carried, places, animation }
    }
}
