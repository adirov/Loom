use crate::{
    Span,
    number::{max, min},
    page_index, page_range,
};

const RADIUS: f64 = 25.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    Lower(f64),
    Upper(f64),
    Pan(Span, f64),
}

fn moved(range: Span, start: f64) -> Span {
    let span = range.upper - range.lower;
    let lower = max(0.0, min(1.0 - span, start));
    Span::new(lower, lower + span)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Lower,
    Upper,
    Pan,
    Recenter,
}

pub fn hit(x: f64, left: f64, width: f64, range: Span, paged: bool) -> Hit {
    let (lower, upper) = (left + range.lower * width, left + range.upper * width);
    let inside = min(RADIUS / 2.0, (upper - lower) / 4.0);
    if !paged && upper - x > -RADIUS * 1.5 && upper - x < inside {
        Hit::Upper
    } else if !paged && x - lower > -RADIUS * 1.5 && x - lower < inside {
        Hit::Lower
    } else if x >= lower && x <= upper {
        Hit::Pan
    } else {
        Hit::Recenter
    }
}

pub fn snapped(range: Span, pages: usize) -> Span {
    page_range(page_index((range.lower + range.upper) / 2.0, pages) as i64, pages)
}

pub fn is_changed(range: Span, next: Span) -> bool {
    (next.lower - range.lower).abs() > 1e-5 || (next.upper - range.upper).abs() > 1e-5
}

pub fn begin(
    x: f64,
    left: f64,
    width: f64,
    range: Span,
    clicks: u32,
    paged: bool,
) -> Option<(Option<Drag>, Option<Span>)> {
    if !(width > 1.0) || !x.is_finite() {
        return None;
    }
    if clicks >= 2 && !paged {
        return Some((None, Some(Span::new(0.0, 1.0))));
    }
    let fraction = (x - left) / width;
    let (drag, next) = match hit(x, left, width, range, paged) {
        Hit::Upper => (Drag::Upper(fraction - range.upper), None),
        Hit::Lower => (Drag::Lower(fraction - range.lower), None),
        Hit::Pan => (Drag::Pan(range, fraction), None),
        Hit::Recenter => {
            let next = moved(range, fraction - (range.upper - range.lower) / 2.0);
            (Drag::Pan(next, fraction), Some(next))
        }
    };
    Some((Some(drag), next))
}

impl Drag {
    pub fn moved(self, x: f64, left: f64, width: f64, range: Span, min_range: f64) -> Option<Span> {
        self.next(x, left, width, range, min_range).filter(|next| is_changed(range, *next))
    }

    pub fn next(self, x: f64, left: f64, width: f64, range: Span, min_range: f64) -> Option<Span> {
        if !(width > 1.0) || !x.is_finite() {
            return None;
        }
        let fraction = (x - left) / width;
        let least = min(1.0, max(0.01, min_range));
        Some(match self {
            Self::Lower(offset) => Span::new(max(0.0, min(range.upper - least, fraction - offset)), range.upper),
            Self::Upper(offset) => Span::new(range.lower, min(1.0, max(range.lower + least, fraction - offset))),
            Self::Pan(initial, anchor) => moved(initial, initial.lower + fraction - anchor),
        })
    }
}
