use super::{
    field::TextEdit,
    field_geometry::Line,
    field_label::{FieldLines, LINE_BREAKS},
};
use std::ops::Range;

const LONGEST_LINE: usize = 4096;

#[derive(Clone, Copy, Debug)]
pub struct Letter {
    pub start: usize,
    pub end: usize,
    pub leading: f64,
    pub trailing: f64,
    pub rtl: bool,
}

#[derive(Clone, Copy)]
pub struct GlyphEdges {
    pub byte: usize,
    pub left: f64,
    pub right: f64,
    pub rtl: bool,
    pub count: usize,
}

impl Letter {
    pub fn from_glyph(
        units: Range<usize>,
        byte: usize,
        advances: [f64; 2],
        glyph: GlyphEdges,
        following_glyph: Option<usize>,
    ) -> Self {
        let ligature = following_glyph == Some(glyph.byte);
        let alone = glyph.byte == byte && glyph.count > 0 && !ligature;
        let leading = if !alone {
            advances[0]
        } else if glyph.rtl {
            glyph.right
        } else {
            glyph.left
        };
        let trailing = if ligature {
            advances[1]
        } else if glyph.rtl {
            glyph.left
        } else {
            glyph.right
        };
        Self {
            start: units.start,
            end: units.end,
            leading,
            trailing,
            rtl: glyph.rtl,
        }
    }

    fn seen(self) -> bool {
        (self.trailing - self.leading).abs() > 0.01
    }
    fn left(self) -> f64 {
        if self.rtl {
            self.trailing
        } else {
            self.leading
        }
    }
    fn right(self) -> f64 {
        if self.rtl {
            self.leading
        } else {
            self.trailing
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Place {
    pub unit: usize,
    pub x: f64,
}

#[derive(Clone, Default)]
pub struct CaretPlaces {
    places: Vec<Place>,
    stops: Range<usize>,
    lookup: Vec<(usize, usize)>,
}

fn merge_runs(
    order: &mut [usize],
    runs: &mut Vec<Range<usize>>,
    i: usize,
    copy: &mut Vec<usize>,
    before: impl Fn(usize, usize) -> bool,
) {
    let (start, mid, end) = (runs[i - 1].start, runs[i].start, runs[i].end);
    copy.clear();
    if mid - start < end - mid {
        copy.extend_from_slice(&order[start..mid]);
        let (mut a, mut b, mut dest) = (0, mid, start);
        while a < copy.len() && b < end {
            if before(order[b], copy[a]) {
                order[dest] = order[b];
                b += 1;
            } else {
                order[dest] = copy[a];
                a += 1;
            }
            dest += 1;
        }
        order[dest..dest + copy.len() - a].copy_from_slice(&copy[a..]);
    } else {
        copy.extend_from_slice(&order[mid..end]);
        let (mut a, mut b, mut dest) = (mid, copy.len(), end);
        while a > start && b > 0 {
            dest -= 1;
            if before(copy[b - 1], order[a - 1]) {
                a -= 1;
                order[dest] = order[a];
            } else {
                b -= 1;
                order[dest] = copy[b];
            }
        }
        order[start..start + b].copy_from_slice(&copy[..b]);
    }
    runs[i - 1].end = end;
    runs.remove(i);
}

fn visual_order(letters: &[Letter]) -> Vec<usize> {
    let before = |a: usize, b: usize| {
        let (x, y) = (letters[a], letters[b]);
        if (x.leading - y.leading).abs() > 0.01 {
            x.leading < y.leading
        } else if x.rtl != y.rtl {
            x.rtl
        } else if x.rtl {
            a > b
        } else {
            a < b
        }
    };
    let mut order: Vec<_> = (0..letters.len()).collect();
    let mut minimum = order.len();
    let mut remainder = 0;
    while minimum >= 64 {
        remainder |= minimum & 1;
        minimum >>= 1;
    }
    minimum += remainder;
    let mut runs: Vec<Range<usize>> = Vec::new();
    let mut copy = Vec::new();
    let mut start = 0;
    while start < order.len() {
        let mut end = start + 1;
        if order.len() > minimum && end < order.len() {
            let descending = before(order[end], order[start]);
            end += 1;
            while end < order.len() && before(order[end], order[end - 1]) == descending {
                end += 1;
            }
            if descending {
                order[start..end].reverse();
            }
        }
        let extended = end.max((start + minimum).min(order.len()));
        for pos in end..extended {
            let value = order[pos];
            let mut dest = pos;
            while dest > start && before(value, order[dest - 1]) {
                order[dest] = order[dest - 1];
                dest -= 1;
            }
            order[dest] = value;
        }
        runs.push(start..extended);
        while runs.len() > 1 {
            let i = runs.len() - 1;
            let upper = i >= 3 && runs[i - 3].len() <= runs[i - 2].len() + runs[i - 1].len();
            let lower = i >= 2 && runs[i - 2].len() <= runs[i - 1].len() + runs[i].len();
            if !upper && !lower && runs[i - 1].len() > runs[i].len() {
                break;
            }
            let at = if (upper || lower) && runs[i - 2].len() < runs[i].len() {
                i - 1
            } else {
                i
            };
            merge_runs(&mut order, &mut runs, at, &mut copy, before);
        }
        start = extended;
    }
    while runs.len() > 1 {
        let at = runs.len() - 1;
        merge_runs(&mut order, &mut runs, at, &mut copy, before);
    }
    order
}

fn assign_missing_boundaries(kept: &[Letter], order: &[usize], found: &mut [Place]) {
    let n = kept.len();
    let mut held = vec![false; n + 1];
    held[found[0].unit] = true;
    held[found[n].unit] = true;
    let mut repeated = Vec::new();
    for gap in 1..n {
        if std::mem::replace(&mut held[found[gap].unit], true) {
            repeated.push(gap);
        }
    }
    let mut free = 0;
    for gap in repeated {
        let (prev, next) = (order[gap - 1], order[gap]);
        let choices = [
            prev + usize::from(!kept[prev].rtl),
            next + usize::from(kept[next].rtl),
        ];
        let unit = choices.into_iter().find(|&i| !held[i]).unwrap_or_else(|| {
            while held[free] {
                free += 1;
            }
            free
        });
        found[gap].unit = unit;
        held[unit] = true;
    }
}

fn visual_places(kept: &[Letter], order: &[usize], rtl: bool) -> Vec<Place> {
    let n = kept.len();
    let mut ranks = vec![0; n];
    let mut found = Vec::with_capacity(n + 1);
    for (rank, &i) in order.iter().enumerate() {
        ranks[i] = rank;
        found.push(Place {
            unit: i + usize::from(kept[i].rtl),
            x: kept[i].left(),
        });
    }
    let left = kept[order[0]].left();
    let right = kept[order[n - 1]].right();
    found.push(Place::default());
    found[0] = Place {
        unit: if rtl { n } else { 0 },
        x: left,
    };
    found[n] = Place {
        unit: if rtl { 0 } else { n },
        x: right,
    };
    let mut settled = vec![false; n];
    let mut parts = vec![(0..n, rtl, false)];
    while let Some((part, rtl, turned)) = parts.pop() {
        let low = *ranks[part.clone()].iter().min().unwrap();
        let rank = |i| {
            if rtl {
                low + (part.end - 1 - i)
            } else {
                low + (i - part.start)
            }
        };
        let mut reached = 0;
        for i in part.clone() {
            let passed = if rtl { n - 1 - ranks[i] } else { ranks[i] };
            settled[i] = kept[i].rtl == rtl && ranks[i] == rank(i) && passed >= reached;
            reached = reached.max(passed + 1);
            if i > part.start && (settled[i - 1] || settled[i]) {
                found[rank(i) + usize::from(rtl)] = Place {
                    unit: i,
                    x: if settled[i] {
                        kept[i].leading
                    } else {
                        kept[i - 1].trailing
                    },
                };
            }
        }
        let mut start = part.start;
        while start < part.end {
            let mut end = start + 1;
            while end < part.end && settled[end] == settled[start] {
                end += 1;
            }
            let whole = start == part.start && end == part.end;
            if !settled[start] && end - start > 1 && !(whole && turned) {
                parts.push((start..end, !rtl, whole));
            }
            start = end;
        }
    }
    assign_missing_boundaries(kept, order, &mut found);
    found
}

impl CaretPlaces {
    pub fn new(all: &[Letter], rtl: bool, continued: bool) -> Self {
        let (Some(first), Some(last)) = (all.first(), all.last()) else {
            return Self::default();
        };
        let mut kept: Vec<_> = all.iter().copied().filter(|l| l.seen()).collect();
        if kept.is_empty() {
            kept.push(*first);
        }
        kept[0].start = first.start;
        let n = kept.len();
        for i in 0..n {
            kept[i].end = kept.get(i + 1).map_or(last.end, |l| l.start);
        }
        let order = visual_order(&kept);
        let mut found = visual_places(&kept, &order, rtl);
        let mut visual = vec![0; n + 1];
        for (i, p) in found.iter_mut().enumerate() {
            visual[p.unit] = i;
            p.unit = kept.get(p.unit).map_or(last.end, |l| l.start);
        }
        let mut lookup = Vec::with_capacity(all.len() + 1);
        lookup.push((first.start, visual[0]));
        let mut reached = 0;
        let mut boundary = 0;
        for l in all {
            if l.seen() {
                reached += 1;
            }
            while boundary < n && kept[boundary].end < l.end {
                boundary += 1;
            }
            let i = if kept.get(boundary).is_some_and(|k| k.end == l.end) {
                boundary + 1
            } else {
                reached
            };
            lookup.push((l.end, visual[i]));
        }
        let stops = usize::from(continued && rtl)..found.len() - usize::from(continued && !rtl);
        Self {
            places: found,
            stops,
            lookup,
        }
    }

    pub fn places(&self) -> &[Place] {
        &self.places
    }
    pub fn stops(&self) -> &[Place] {
        &self.places[self.stops.clone()]
    }
    fn position(&self, unit: usize) -> Option<usize> {
        self.lookup
            .binary_search_by_key(&unit, |v| v.0)
            .ok()
            .map(|i| self.lookup[i].1)
    }
    pub fn place(&self, unit: usize) -> Option<Place> {
        self.position(unit).map(|i| self.places[i])
    }
    pub fn stop(&self, unit: Option<usize>, x: f64, right: bool) -> Option<Place> {
        let Some(i) = unit
            .and_then(|u| self.position(u))
            .filter(|i| self.stops.contains(i))
        else {
            return if right {
                self.stops().iter().find(|p| p.x > x + 0.5)
            } else {
                self.stops().iter().rfind(|p| p.x < x - 0.5)
            }
            .copied();
        };
        let next = if right {
            i.checked_add(1)
        } else {
            i.checked_sub(1)
        }?;
        self.stops.contains(&next).then(|| self.places[next])
    }
}

pub struct FieldText<'a> {
    pub prefix: &'a str,
    pub edit: &'a TextEdit,
    pub lines: &'a [Line],
}

pub(super) fn content(text: &str, before: usize, lines: &[Line], line: usize) -> Option<Range<usize>> {
    let row = lines.get(line)?;
    let start = row.start.saturating_sub(before);
    let mut end = row.end.saturating_sub(before).min(text.len());
    let next = lines.get(line + 1).map(|next| next.start.saturating_sub(before));
    if next.and_then(|next| text.get(..next)).is_some_and(|above| above.ends_with(LINE_BREAKS)) {
        end = start + text.get(start..end)?.trim_end_matches(LINE_BREAKS).len();
    }
    (start <= end).then_some(start..end)
}

impl FieldText<'_> {
    pub fn is_right_to_left(&self, line: usize) -> bool {
        let whole = [self.prefix, self.edit.text()].concat();
        let start = self.lines.get(line).map(|row| row.start as u32);
        start.is_some_and(|start| FieldLines::paragraph_directions(&whole, std::iter::once(start)).next() == Some(true))
    }

    pub fn caret_places(
        &self,
        line: usize,
        x: impl Fn(usize) -> f64,
        glyph: impl Fn(usize) -> GlyphEdges,
    ) -> Option<CaretPlaces> {
        let (text, before) = (self.edit.text(), self.prefix.len());
        let Range { start, end } = content(text, before, self.lines, line)?;
        let next = self.lines.get(line + 1).map(|next| next.start.saturating_sub(before));
        let content = text.get(start..end)?;
        if content.is_empty() || content.len() > LONGEST_LINE {
            return None;
        }
        let last = before + end;
        let (mut byte, mut unit) = (before + start, self.edit.utf16_for_byte(start));
        let mut edges = glyph(byte);
        let letters: Vec<_> = loom_strings::characters(content)
            .map(|character| {
                let (from, units) = (byte, unit..unit + character.encode_utf16().count());
                (byte, unit) = (byte + character.len(), units.end);
                let following = (byte < last).then(|| glyph(byte));
                let letter = Letter::from_glyph(units, from, [x(from), x(byte)], edges, following.map(|next| next.byte));
                edges = following.unwrap_or(edges);
                letter
            })
            .collect();
        Some(CaretPlaces::new(&letters, self.is_right_to_left(line), next == Some(end)))
    }
}

#[cfg(test)]
#[path = "caret_places_tests.rs"]
mod tests;
