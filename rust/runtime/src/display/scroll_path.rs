use super::{affine::Affine, effects::Fields};
use crate::{
    layout::{
        page::PageLayout,
        tree::{NIL, bit},
    },
    model::{Frame, Value},
    values::Result,
};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    x: f64,
    y: f64,
    scale: f64,
    opacity: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ScrollPath {
    offset: f64,
    stops: Vec<f64>,
    places: Vec<Place>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PathShift {
    pub is_mirrored: bool,
    pub scale: f64,
    pub shift: [f64; 2],
    pub opacity: Option<f64>,
}

impl PathShift {
    pub fn corner(&self, frame: Frame) -> [f64; 2] {
        [if self.is_mirrored { frame.x + frame.width } else { frame.x }, frame.y]
    }

    pub fn scaled(&self, frame: Frame) -> Option<Affine> {
        let [x, y] = self.corner(frame);
        (self.scale != 1.).then(|| Affine::moved(-x, -y).then(Affine::scaled(self.scale, self.scale)).then(Affine::moved(x, y)))
    }

    pub fn moved(&self, pose: Option<Affine>) -> Option<Affine> {
        joined(pose, (self.shift != [0.; 2]).then(|| Affine::moved(self.shift[0], self.shift[1])))
    }

    pub fn around(&self, pose: Option<Affine>, frame: Frame) -> Option<Affine> {
        joined(self.scaled(frame), self.moved(pose))
    }
}

pub(super) fn joined(first: Option<Affine>, next: Option<Affine>) -> Option<Affine> {
    match (first, next) {
        (Some(first), Some(next)) => Some(first.then(next)),
        (one, other) => one.or(other),
    }
}

fn numbers(fields: &Fields<'_>, name: &str) -> Result<Option<Vec<f64>>> {
    let Some(list) = fields.list(name)? else { return Ok(None) };
    Ok(list.iter().map(|&value| fields.values.double(value).filter(|n| n.is_finite())).collect())
}

impl ScrollPath {
    pub fn read(fields: &Fields<'_>) -> Result<Option<Self>> {
        let offset = fields.find("offset")?.and_then(|value| fields.values.double(value)).filter(|n| n.is_finite());
        let (Some(offset), Some(stops)) = (offset, numbers(fields, "at")?) else { return Ok(None) };
        if stops.is_empty() || !stops.is_sorted_by(|a, b| a < b) {
            return Ok(None);
        }
        let mut places = vec![Place { x: 0., y: 0., scale: 1., opacity: 1. }; stops.len()];
        let channels: [(&str, fn(&mut Place) -> &mut f64); 4] = [
            ("x", |place| &mut place.x),
            ("y", |place| &mut place.y),
            ("scale", |place| &mut place.scale),
            ("opacity", |place| &mut place.opacity),
        ];
        for (name, channel) in channels {
            if fields.find(name)?.is_none_or(|value| value == Value::Null) {
                continue;
            }
            let Some(list) = numbers(fields, name)?.filter(|list| list.len() == stops.len()) else { return Ok(None) };
            for (place, value) in places.iter_mut().zip(list) {
                *channel(place) = value;
            }
        }
        Ok(Some(Self { offset, stops, places }))
    }

    fn place(&self, offset: f64) -> Place {
        let next = self.stops.partition_point(|&stop| stop <= offset);
        let Some(&to) = self.places.get(next) else { return self.places[self.places.len() - 1] };
        if next == 0 {
            return to;
        }
        let from = self.places[next - 1];
        let part = (offset - self.stops[next - 1]) / (self.stops[next] - self.stops[next - 1]);
        let mix = |a: f64, b: f64| a + (b - a) * part;
        Place {
            x: mix(from.x, to.x),
            y: mix(from.y, to.y),
            scale: mix(from.scale, to.scale),
            opacity: mix(from.opacity, to.opacity),
        }
    }

    fn change(&self, offset: f64, is_mirrored: bool) -> Option<PathShift> {
        let (base, shown) = (self.place(self.offset), self.place(offset));
        if shown == base {
            return None;
        }
        let across = shown.x - base.x;
        Some(PathShift {
            is_mirrored,
            scale: if base.scale > 0. { shown.scale / base.scale } else { 1. },
            shift: [if is_mirrored { -across } else { across }, shown.y - base.y],
            opacity: (shown.opacity != base.opacity).then_some(shown.opacity),
        })
    }
}

impl PageLayout {
    pub(crate) fn follow_page(&mut self) {
        let root = Some(self.root()).filter(|&root| root != NIL && self.effects.has_scroll_paths());
        self.page_offset = root.and_then(|root| self.first_scroll(root)).map(|e| self.layout.tree.offset(e).y);
    }

    pub(crate) fn path_shift(&self, e: u32) -> Option<PathShift> {
        let path = self.effects.get(&e)?.scroll_path.as_ref()?;
        path.change(self.page_offset?, self.layout.tree.n(e).has(bit::MIRRORED))
    }
}
