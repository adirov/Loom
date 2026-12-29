pub const NOT_FOUND: isize = isize::MAX;
pub const SPELLING: isize = 1;
pub const GRAMMAR: isize = 2;
pub const QUOTE: u32 = 1;
pub const DASH: u32 = 2;
pub const CORRECTION: u32 = 4;
pub const REPLACEMENT: u32 = 8;
pub const DOT: f64 = 2.5;
const DOT_STEP: f64 = 4.;
const MOST_DOTS: usize = 1 << 20;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub location: isize,
    pub length: isize,
}

impl Span {
    pub const fn new(location: isize, length: isize) -> Self {
        Self { location, length }
    }

    pub fn end(self) -> isize {
        self.location.saturating_add(self.length)
    }

    pub fn clamp(self, length: isize) -> Self {
        let bound = length.max(0);
        let location = if self.location == NOT_FOUND { bound } else { self.location.clamp(0, bound) };
        Self { location, length: self.length.max(0).min(bound - location) }
    }

    fn union(self, other: Self) -> Self {
        let location = self.location.min(other.location);
        Self { location, length: self.end().max(other.end()).saturating_sub(location) }
    }

    fn overlaps(self, other: Self) -> bool {
        self.location.max(other.location) < self.end().min(other.end())
    }
}

pub fn record_edit(pending: Option<Span>, edited: Span, delta: isize, length: isize) -> Span {
    let range = pending.map_or(edited, |pending| {
        let follows = pending.location >= edited.location;
        let location = if follows { pending.location.saturating_add(delta).max(0) } else { pending.location };
        Span { location, ..pending }.union(edited)
    });
    range.clamp(length)
}

pub fn rechecks(skipped: Span, selection: Span) -> bool {
    selection.length != 0 || selection.location < skipped.location || selection.location > skipped.end()
}

pub fn classify(rows: &mut [isize], caret: Option<isize>, length: isize) -> (usize, Option<Span>) {
    let (rows, _) = rows.as_chunks_mut::<4>();
    let (mut count, mut skipped) = (0, None);
    for at in 0..rows.len() {
        let [mark, outer, location, extent] = rows[at];
        let range = Span::new(outer.saturating_add(location), extent);
        if mark == SPELLING && caret.is_some_and(|caret| range.location <= caret && range.end() >= caret) {
            skipped = Some(range);
            continue;
        }
        let flag = range.clamp(length);
        if flag.length > 0 && (mark == SPELLING || mark == GRAMMAR) {
            rows[count] = [mark, flag.location, flag.length, 0];
            count += 1;
        }
    }
    (count, skipped)
}

pub fn mark(state: isize) -> isize {
    if state & SPELLING != 0 {
        SPELLING
    } else {
        state & GRAMMAR
    }
}

pub fn next(locations: &[isize], selection: Span) -> Option<usize> {
    let start = selection.end();
    locations.iter().position(|&location| location >= start).or((!locations.is_empty()).then_some(0))
}

pub fn typing_kinds(quote: bool, separator: bool, settings: u32) -> u32 {
    let boundary = if separator && !quote { CORRECTION | REPLACEMENT } else { 0 };
    let typed = if quote { QUOTE } else { 0 };
    settings & (typed | DASH | boundary)
}

pub fn plan(rows: &[isize], caret: isize, typed: isize, order: &mut [usize]) -> usize {
    let (rows, _) = rows.as_chunks::<3>();
    let before = caret.saturating_sub(typed);
    let mut accepted: Vec<(usize, Span)> = Vec::new();
    for (at, &[kind, location, length]) in rows.iter().enumerate() {
        let range = Span::new(location, length);
        let fits = match kind {
            0 => range.location <= caret.saturating_sub(1) && range.end() >= caret,
            1 => range.end() >= before,
            2 | 3 => range.end() == before,
            _ => false,
        };
        if fits && !accepted.iter().any(|kept| kept.1.overlaps(range)) {
            accepted.push((at, range));
        }
    }
    accepted.sort_by(|first, second| second.1.location.cmp(&first.1.location));
    let count = accepted.len().min(order.len());
    for (place, kept) in order.iter_mut().zip(&accepted) {
        *place = kept.0;
    }
    count
}

pub fn adjusted_caret(caret: isize, rows: &[isize], length: isize) -> isize {
    let (rows, _) = rows.as_chunks::<3>();
    let moved = rows.iter().fold(caret, |position, &[location, extent, replacement]| {
        if Span::new(location, extent).end() <= position {
            position.saturating_add(replacement).saturating_sub(extent)
        } else {
            position
        }
    });
    moved.min(length)
}

pub fn dots(line: [f64; 2], baseline: f64, bounds: [f64; 2], inset: f64, origin: f64, places: &mut [f64]) -> (f64, usize) {
    let y = (line[0] + baseline + 2.).min(line[1] - DOT) + origin;
    let (mut x, mut count) = (bounds[0] + inset, 0);
    while x + DOT <= bounds[1] + inset && count < MOST_DOTS {
        if let Some(place) = places.get_mut(count) {
            *place = x;
        }
        count += 1;
        if x + DOT_STEP <= x {
            break;
        }
        x += DOT_STEP;
    }
    (y, count)
}

#[cfg(test)]
#[path = "text_checking_tests.rs"]
mod tests;
