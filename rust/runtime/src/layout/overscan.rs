use super::box_model::Size;
use super::page::PageLayout;
use crate::model::Frame;
use super::tree::{Kind, NIL};
use crate::display::crossing;
use crate::session::Session;

const AHEAD: f64 = 480.;
const LIST_AHEAD: f64 = 220.;
const LIST_MOST: f64 = 250.;
const FRAME: f64 = 1. / 120.;
const BEHIND: f64 = 96.;
const PART_OF_VIEW: f64 = 0.5;

#[derive(Clone, Copy)]
pub(crate) struct Overscan {
    scroll: u32,
    offset: f64,
    top: f64,
    budget: f64,
    travel: f64,
}

impl Overscan {
    fn sides(self) -> [f64; 2] {
        let above = self.offset - self.top;
        [above, self.budget - above]
    }
}

fn list_ahead(distance: f64, elapsed: f64) -> f64 {
    let two_frames = distance / (elapsed / FRAME).round() * 2. + 1.;
    if two_frames <= LIST_MOST { two_frames.max(LIST_AHEAD) } else { LIST_AHEAD }
}

impl PageLayout {
    pub fn look_ahead(&mut self, scroll: u32, distance: f64, elapsed: f64) {
        let node = self.layout.tree.n(scroll);
        if node.kind != Kind::Scroll || distance == 0. {
            return;
        }
        let list = self.lists.iter().any(|&rows| self.is_inside(rows, scroll) && !self.is_left_out(rows, true));
        let limit = if list {
            list_ahead(distance.abs(), elapsed)
        } else {
            AHEAD
        };
        let ahead = limit.min(node.frame.height * PART_OF_VIEW);
        let height = node.frame.height;
        let travel = if distance.abs() > BEHIND && height > 0. {
            let slack = self.overscan.filter(|old| old.scroll == scroll)
                .map_or(0., |old| old.sides()[usize::from(distance < 0.)].min(LIST_MOST));
            let limit = loom_motion::NavigationPlan::continuous_distance(height);
            let extent = if distance.abs() <= limit + LIST_MOST {
                (distance.abs() + slack).min(limit)
            } else { height };
            extent.copysign(distance)
        } else { 0. };
        let behind = BEHIND.min(ahead).max(travel.abs());
        let offset = self.layout.tree.offset(scroll).y;
        let budget = ahead + behind;
        if let Some(old) = &mut self.overscan
            && old.scroll == scroll
            && old.budget == budget && old.travel == travel
            && (offset - old.offset).abs() < behind * 0.5
        {
            let above = offset - old.top;
            if above.min(budget - above) >= behind * 0.5 {
                old.offset = offset;
                return;
            }
        }
        let top = offset - if distance > 0. { behind } else { ahead };
        self.overscan = Some(Overscan { scroll, offset, top, budget, travel });
    }

    pub(super) fn scroll_travel(&self, scroll: Option<u32>) -> f64 {
        self.overscan.filter(|over| Some(over.scroll) == scroll).map_or(0., |over| over.travel)
    }

    pub(super) fn scrolled_sides(&self) -> Option<(u32, [f64; 2])> {
        self.overscan.map(|over| (over.scroll, over.sides()))
    }

    fn paint_margins(&self, scroll: Option<u32>) -> [f64; 2] {
        self.overscan.filter(|over| Some(over.scroll) == scroll).map_or([0.; 2], Overscan::sides)
    }

    pub fn paint_rows(&self, list: u32, viewport: Size) -> Option<std::ops::Range<u32>> {
        let mut seen = self.window(list, viewport)?;
        let [above, below] = self.paint_margins(seen.scroll);
        seen.top -= above;
        seen.length += above + below;
        Some(self.shown_rows(list, &seen))
    }

    pub(crate) fn is_near_view(&self, e: u32, viewport: Size) -> bool {
        let tree = &self.layout.tree;
        let mut at = e;
        while at != NIL {
            let rows = tree.n(at).parent;
            if rows != NIL && tree.is_lazy(rows) && let Some(seen) = self.window(rows, viewport) {
                let [above, below] = self.paint_margins(seen.scroll);
                let row = tree.n(at).row as usize;
                let offsets = &tree.rows(rows).offsets;
                let next = offsets.get(row + 1).copied().unwrap_or(f64::INFINITY);
                if offsets.get(row).is_some_and(|&top| top >= seen.top + seen.length + below || next <= seen.top - above) {
                    return false;
                }
            }
            at = rows;
        }
        true
    }

    pub(crate) fn seen_through(&self, e: u32, clip: Frame, frame: Frame) -> Frame {
        match self.overscan {
            Some(over) if over.scroll == e => {
                let above = over.offset - over.top;
                let widen = |frame: Frame| Frame { y: frame.y - above, height: frame.height + over.budget, ..frame };
                crossing(widen(clip), widen(frame))
            }
            _ => crossing(clip, frame),
        }
    }

    pub fn slides_freely(&self, session: &Session<'_>, scroll: u32, viewport: Size) -> Option<(Vec<u32>, [f64; 2])> {
        let sides = self.paint_margins(Some(scroll));
        let tree = &self.layout.tree;
        let offset = tree.offset(scroll).y;
        let left = tree.max_offset(scroll) - offset;
        let mut range = [
            if offset <= sides[0] { f64::NEG_INFINITY } else { -sides[0] },
            if left <= sides[1] { f64::INFINITY } else { sides[1] },
        ];
        let mut pinned = Vec::new();
        for &rows in &self.lists {
            if !self.is_inside(rows, scroll) || self.is_left_out(rows, true) {
                continue;
            }
            let (count, built) = session.lazy_rows(self.identity(rows))?;
            if count == 0 {
                continue;
            }
            let seen = self.window(rows, viewport)?;
            if seen.scroll != Some(scroll) || seen.across {
                continue;
            }
            if self.has_headers(rows) {
                let holds = self.pin_holds(rows, &seen, &mut pinned)?;
                range = [range[0].max(holds[0]), range[1].min(holds[1])];
            }
            let offsets = &self.layout.tree.rows(rows).offsets;
            if built.start > 0 {
                range[0] = range[0].max(offsets.get(built.start as usize)? - seen.top);
            }
            if built.end < count {
                range[1] = range[1].min(offsets.get(built.end as usize)? - seen.top - seen.length);
            }
        }
        (range[0] <= range[1]).then_some((pinned, range))
    }

    pub fn pin_rows(&self, scroll: u32) -> Option<(crate::identity::InstanceId, f64, &super::rows::Rows)> {
        self.pin_groups(scroll).next()
    }

    pub(super) fn pin_groups(&self, scroll: u32) -> impl Iterator<Item = (crate::identity::InstanceId, f64, &super::rows::Rows)> {
        self.lists.iter().filter_map(move |&list| {
            if !self.is_inside(list, scroll) || self.is_left_out(list, true) { return None; }
            let seen = self.list_window(list, Size::default(), true)?;
            let rows = self.layout.tree.rows(list);
            (seen.scroll == Some(scroll) && !seen.across && seen.length.is_finite() && rows.heights.len() == rows.offsets.len())
                .then(|| (self.identity(list), super::window::position(&self.layout.tree, scroll) - seen.top, rows))
        })
    }

    pub fn can_follow_row_moves(&self, list: u32) -> bool {
        self.is_left_out(list, true) || !self.layout.tree.is_lazy(list) || self.window(list, Size::default()).is_some_and(|w| w.scroll.is_some())
    }

    fn rows_span(&self, e: u32, across: bool) -> Option<(f64, f64)> {
        let node = self.layout.tree.n(e);
        if !node.kind.transparent() {
            let frame = self.frame_in_page(e);
            return Some(if across { (frame.x, frame.x + frame.width) } else { (frame.y, frame.y + frame.height) });
        }
        self.layout.tree.children(e).iter().filter_map(|&kid| self.rows_span(kid, across)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    fn placed_row(&self, row: u32) -> Option<(f64, f64, Frame, bool)> {
        let tree = &self.layout.tree;
        let scroll = std::iter::successors(tree.host(row), |&e| tree.host(e)).find(|&e| matches!(tree.n(e).kind, Kind::Scroll | Kind::HScroll))?;
        let clip = self.frame_in_page(scroll);
        let across = tree.n(scroll).kind == Kind::HScroll;
        let (start, end) = self.rows_span(row, across)?;
        let (origin, length) = if across { (clip.x, clip.width) } else { (clip.y, clip.height) };
        let position = start - origin;
        (end > start && position < length && end > origin)
            .then_some((position, super::window::position(tree, scroll), clip, across))
    }

    pub fn visible_row_place(&self, list: u32, index: usize, row: u32) -> Option<(f64, f64, Frame)> {
        self.visible_row_motion(list, index, row).map(|(start, offset, clip, _)| (start, offset, clip))
    }

    pub fn visible_row_motion(&self, list: u32, index: usize, row: u32) -> Option<(f64, f64, Frame, bool)> {
        if self.is_left_out(list, true) { return None }
        if !self.layout.tree.is_lazy(list) { return self.placed_row(row) }
        let window = self.window(list, Size::default())?;
        if window.across { return self.placed_row(row) }
        let table = self.layout.tree.rows(list);
        let top = *table.offsets.get(index)? - window.top;
        let height = super::rows::known(*table.heights.get(index)?, table.resolved_estimate());
        (height > 0. && top < window.length && top + height > 0.).then_some((top, super::window::position(&self.layout.tree, window.scroll?), self.frame_in_page(window.scroll?), false))
    }

    pub fn row_entry_edge(&self, list: u32, index: usize) -> Option<f64> {
        let (top, height, length, _) = self.row_on_screen(list, index)?;
        Some(top.max(-height).min(length))
    }

    pub(crate) fn row_on_screen(&self, list: u32, index: usize) -> Option<(f64, f64, f64, u32)> {
        let window = self.window(list, Size::default()).filter(|window| !window.across)?;
        let table = self.layout.tree.rows(list);
        let height = super::rows::known(*table.heights.get(index)?, table.resolved_estimate());
        Some((*table.offsets.get(index)? - window.top, height, window.length, window.scroll?))
    }

    pub fn visible_rows(&self, scroll: u32, slide: f64) -> Option<(u32, std::ops::Range<usize>)> {
        self.lists.iter().find_map(|&rows| {
            if !self.is_inside(rows, scroll) || self.is_left_out(rows, true) {
                return None;
            }
            let seen = self.window(rows, Size::default())?;
            if seen.scroll != Some(scroll) || seen.across || !seen.length.is_finite() {
                return None;
            }
            let table = self.layout.tree.rows(rows);
            let top = seen.top + slide;
            let mut first = table.index_at(top)?;
            let end = table.offsets.partition_point(|&offset| offset < top + seen.length);
            let height = super::rows::known(*table.heights.get(first)?, table.resolved_estimate());
            if table.offsets[first] + height <= top {
                first += 1;
            }
            Some((self.node(rows), first.min(end)..end))
        })
    }

    pub fn row_in_view(&self, scroll: u32) -> Option<(u32, usize, f64)> {
        let tree = &self.layout.tree;
        if self.inset_scrolls.contains(&scroll) && std::iter::successors(tree.host(scroll), |&e| tree.host(e)).any(|e| {
            tree.is_pager(e) && crossing(self.frame_in_page(scroll), self.frame_in_page(e)).width <= 0.
        }) {
            return None;
        }
        let lists = || {
            self.lists.iter().filter_map(|&rows| {
                if !self.is_inside(rows, scroll) || self.is_left_out(rows, true) {
                    return None;
                }
                let seen = self.window(rows, Size::default())?;
                let state = self.layout.tree.rows(rows);
                let next = state.offsets.partition_point(|&offset| offset < seen.top);
                (seen.scroll == Some(scroll) && !seen.across).then_some((rows, state, seen, next))
            })
        };
        let whole = lists().find_map(|(rows, state, seen, next)| {
            let place = state.offsets.get(next)? - seen.top;
            (place < seen.length).then_some((self.node(rows), next, place))
        });
        whole.or_else(|| {
            let above = lists().filter_map(|(rows, state, seen, next)| {
                let ends = next == state.count() && state.valid && state.total - seen.top < seen.length;
                let (row, y) = if ends { (next, state.total) } else { (next.checked_sub(1)?, state.offsets[next - 1]) };
                Some((self.node(rows), row, y - seen.top))
            });
            above.max_by(|a, b| a.2.total_cmp(&b.2))
        })
    }

    pub fn is_inside(&self, e: u32, container: u32) -> bool {
        let tree = &self.layout.tree;
        let mut at = tree.n(e).parent;
        while at != NIL {
            if at == container {
                return true;
            }
            at = tree.n(at).parent;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_looks_two_frames_ahead_when_that_is_a_little_more() {
        assert_eq!(list_ahead(330., 3. * FRAME), 221.);
        assert_eq!(list_ahead(230., 2.1 * FRAME), 231.);
        for (distance, elapsed) in [(240., 3. * FRAME), (390., 3. * FRAME), (8., 4.), (50., 0.), (0., 0.), (90., -FRAME), (90., f64::NAN)] {
            assert_eq!(list_ahead(distance, elapsed), LIST_AHEAD, "{distance} in {elapsed}");
        }
    }
}
