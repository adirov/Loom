use crate::{
    Span,
    number::{max, min},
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

pub fn begin(x: f64, left: f64, width: f64, range: Span, clicks: u32, paged: bool) -> Option<(Option<Drag>, Option<Span>)> {
    if !(width > 1.0) || !x.is_finite() {
        return None;
    }
    if clicks >= 2 && !paged {
        return Some((None, Some(Span::new(0.0, 1.0))));
    }
    let fraction = (x - left) / width;
    let (lower, upper) = (left + range.lower * width, left + range.upper * width);
    let inside = min(RADIUS / 2.0, (upper - lower) / 4.0);
    if !paged {
        if upper - x > -RADIUS * 1.5 && upper - x < inside {
            return Some((Some(Drag::Upper(fraction - range.upper)), None));
        }
        if x - lower > -RADIUS * 1.5 && x - lower < inside {
            return Some((Some(Drag::Lower(fraction - range.lower)), None));
        }
    }
    if x >= lower && x <= upper {
        return Some((Some(Drag::Pan(range, fraction)), None));
    }
    let next = moved(range, fraction - (range.upper - range.lower) / 2.0);
    Some((Some(Drag::Pan(next, fraction)), Some(next)))
}

impl Drag {
    pub fn moved(self, x: f64, left: f64, width: f64, range: Span, min_range: f64) -> Option<Span> {
        if !(width > 1.0) || !x.is_finite() {
            return None;
        }
        let fraction = (x - left) / width;
        let least = min(1.0, max(0.01, min_range));
        let next = match self {
            Self::Lower(offset) => Span::new(max(0.0, min(range.upper - least, fraction - offset)), range.upper),
            Self::Upper(offset) => Span::new(range.lower, min(1.0, max(range.lower + least, fraction - offset))),
            Self::Pan(initial, anchor) => moved(initial, initial.lower + fraction - anchor),
        };
        ((next.lower - range.lower).abs() > 1e-5 || (next.upper - range.upper).abs() > 1e-5).then_some(next)
    }
}
