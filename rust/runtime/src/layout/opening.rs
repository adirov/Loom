use super::box_model::Size;
use super::page::PageLayout;
use super::tree::EMPTY_REVEAL;
use super::window::{Window, position, rests_at_start};
use crate::identity::InstanceId;
use crate::session::Session;
use std::ops::Range;

const EDGE: f64 = 64.0;
const STEP: f64 = 1.0;

struct Plan {
    rows: Range<u32>,
    count: usize,
}

pub(super) struct Opening {
    pub rows: InstanceId,
    pub next: Option<Range<u32>>,
    ahead: f64,
    plan: Option<Plan>,
    place: Option<(InstanceId, f64)>,
}

impl Opening {
    pub fn reach(&self, margin: f64, length: f64) -> f64 {
        margin.min(self.ahead + EDGE / length.max(1.0))
    }
}

fn retained_covers(retained: &[u32], range: Range<u32>) -> bool {
    if range.is_empty() {
        return true;
    }
    let start = retained.partition_point(|&row| row < range.start);
    let len = (range.end - range.start) as usize;
    let Some(slice) = retained.get(start..start.saturating_add(len)) else {
        return false;
    };
    slice.iter().zip(range).all(|(&got, expected)| got == expected)
}

fn is_built(session: &Session<'_>, id: InstanceId, rows: &Range<u32>) -> bool {
    if rows.is_empty() {
        return true;
    }
    let Some((_, now)) = session.lazy_rows(id) else { return true };
    if now.start <= rows.start && rows.end <= now.end {
        return true;
    }
    let retained = session.retained_rows(id).unwrap_or_default();
    if now.is_empty() || rows.end <= now.start || rows.start >= now.end {
        return retained_covers(retained, rows.clone());
    }
    retained_covers(retained, rows.start..now.start)
        && retained_covers(retained, now.end..rows.end)
}

fn has_rows(session: &Session<'_>, id: InstanceId) -> bool {
    session.lazy_rows(id).is_some_and(|(_, now)| !now.is_empty())
        || session.retained_rows(id).is_some_and(|rows| !rows.is_empty())
}

impl PageLayout {
    pub fn awaits_rows(&self) -> bool {
        self.openings.iter().any(|opening| opening.place.is_some())
    }

    pub fn awaits_rows_in(&self, scroll: InstanceId) -> bool {
        self.openings.iter().any(|o| o.place.is_some_and(|(id, _)| id == scroll))
    }

    pub fn build_more_rows(&mut self) {
        if !self.awaits_rows() {
            return;
        }
        let moved = self.openings.iter().filter_map(|opening| opening.place).any(|(scroll, place)| {
            self.live(scroll).is_none_or(|e| position(&self.layout.tree, e) != place)
        });
        self.open_rows(if moved { f64::INFINITY } else { STEP });
    }

    pub(crate) fn open_rows(&mut self, step: f64) {
        self.openings.iter_mut().for_each(|opening| opening.ahead += step);
        self.rested = None;
    }

    pub(super) fn begin_openings(&mut self, session: &Session<'_>, viewport: Size) {
        if !self.builds_rows_later {
            return;
        }
        for at in 0..self.lists.len() {
            let rows = self.lists[at];
            let id = self.identity(rows);
            if self.host_rows(rows).is_some() || has_rows(session, id) {
                continue;
            }
            self.openings.retain(|opening| opening.rows != id);
            let opens = self.window(rows, viewport).is_some_and(|seen| {
                let tree = &self.layout.tree;
                seen.length.is_finite()
                    && seen.scroll.is_some_and(|scroll| {
                        tree.scroll(scroll).is_none_or(|state| state.target == EMPTY_REVEAL)
                            && rests_at_start(tree, scroll)
                            && session.builds_rows_later(id, tree.sticks_to_bottom(scroll))
                    })
            });
            if opens {
                self.openings.push(Opening { rows: id, next: None, ahead: 0.0, plan: None, place: None });
            }
        }
    }

    pub(super) fn plan_openings(&mut self, session: &Session<'_>, viewport: Size) {
        let mut openings = std::mem::take(&mut self.openings);
        openings.retain_mut(|opening| {
            opening.next = None;
            let Some(rows) = self.live(opening.rows) else { return false };
            let Some(seen) = self.window(rows, viewport).filter(|_| !self.is_left_out(rows, true)) else { return true };
            if self.layout.tree.rows(rows).estimate == 0.0 && !has_rows(session, opening.rows) {
                return true;
            }
            let margin = self.ahead(rows);
            if opening.ahead == 0.0 {
                let shown = self.shown_rows(rows, &seen);
                if !opening.plan.as_ref().is_some_and(|plan| plan.overlaps(&shown)) {
                    opening.plan = Some(Plan { rows: self.rows_within(rows, &seen, margin), count: self.layout.tree.rows(rows).count() });
                }
                return true;
            }
            let reach = if opening.ahead < margin { opening.reach(margin, seen.length) } else { f64::INFINITY };
            opening.next = self.missing(session, opening, rows, &seen, reach);
            if opening.ahead >= margin {
                opening.plan = None;
            }
            true
        });
        self.openings = openings;
    }

    pub(super) fn finish_openings(&mut self, session: &Session<'_>, viewport: Size) {
        let mut openings = std::mem::take(&mut self.openings);
        openings.retain_mut(|opening| {
            opening.place = None;
            let Some(rows) = self.live(opening.rows).filter(|_| has_rows(session, opening.rows)) else { return false };
            if self.is_left_out(rows, true) {
                return true;
            }
            let Some(seen) = self.window(rows, viewport) else { return false };
            let margin = self.ahead(rows);
            let waits = self.missing(session, opening, rows, &seen, f64::INFINITY).is_some()
                || opening.ahead < margin && !is_built(session, opening.rows, &self.rows_within(rows, &seen, margin));
            opening.place = seen.scroll.filter(|_| waits).map(|scroll| (self.identity(scroll), position(&self.layout.tree, scroll)));
            waits
        });
        self.openings = openings;
    }

    fn missing(&self, session: &Session<'_>, opening: &Opening, rows: u32, seen: &Window, reach: f64) -> Option<Range<u32>> {
        let state = self.layout.tree.rows(rows);
        let plan = opening.plan.as_ref().filter(|plan| plan.count == state.count() && plan.overlaps(&self.shown_rows(rows, seen)))?;
        let around = if reach.is_finite() { seen.length * reach } else { f64::INFINITY };
        let from = state.offsets.partition_point(|&o| o < seen.top - around) as u32;
        let end = state.offsets.partition_point(|&o| o <= seen.top + seen.length + around) as u32;
        let part = plan.rows.start.max(from)..plan.rows.end.min(end);
        (!part.is_empty() && !is_built(session, opening.rows, &part)).then_some(part)
    }
}

impl Plan {
    fn overlaps(&self, rows: &Range<u32>) -> bool {
        !rows.is_empty() && self.rows.start < rows.end && rows.start < self.rows.end
    }
}

#[cfg(test)]
mod tests {
    use super::retained_covers;

    #[test]
    fn retained_covers_checks_contiguous_ranges() {
        assert!(retained_covers(&[], 5..5));
        assert!(!retained_covers(&[], 5..6));
        let retained = [1, 2, 4, 5, 6, 9];
        assert!(retained_covers(&retained, 1..3));
        assert!(retained_covers(&retained, 4..7));
        assert!(!retained_covers(&retained, 1..4));
        assert!(!retained_covers(&retained, 3..6));
        assert!(!retained_covers(&retained, 6..8));
        assert!(retained_covers(&retained, 9..10));
        assert!(!retained_covers(&retained, 9..11));
    }
}
