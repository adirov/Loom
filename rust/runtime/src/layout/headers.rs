use super::page::PageLayout;
use super::rows::{DEFAULT_ROW, is_measured};
use super::style::flag;
use super::tree::{Kind, NIL, Tree};
use super::window::Window;

struct Span {
    lead: f64,
    end: f64,
}

struct Headers<'a> {
    layout: &'a PageLayout,
    rows: u32,
    sticky: &'a [usize],
    nodes: &'a [u32],
}

fn first_shown(tree: &Tree, e: u32) -> Option<u32> {
    tree.children(e).iter().find_map(|&child| {
        if tree.style(child).has(flag::HIDDEN) {
            None
        } else if tree.n(child).kind.transparent() {
            first_shown(tree, child)
        } else {
            Some(child)
        }
    })
}

fn inset(tree: &Tree, rows: u32) -> f64 {
    let mut node = tree.host(rows);
    while let Some(at) = node {
        if tree.n(at).kind == Kind::Scroll {
            return tree.scroll(at).map_or(0.0, |s| s.inset_top);
        }
        node = tree.host(at);
    }
    0.0
}

impl Headers<'_> {
    fn views(&self, e: u32, visit: &mut impl FnMut(u32), mixed: &mut bool) {
        let tree = &self.layout.layout.tree;
        for &child in tree.children(e) {
            if tree.style(child).has(flag::HIDDEN) {
                continue;
            }
            let kind = tree.n(child).kind;
            if kind.transparent() && kind != Kind::ForEach {
                self.views(child, visit, mixed);
            } else if self.nodes.contains(&self.layout.node(child)) {
                visit(child);
            } else {
                *mixed = true;
            }
        }
    }

    fn span(&self, index: usize) -> Span {
        let tree = &self.layout.layout.tree;
        let state = tree.rows(self.rows);
        let height = state.heights[index];
        let measured = is_measured(height);
        let estimated = if state.cells.is_some() && state.header_estimate > 0.0 {
            state.header_estimate
        } else if state.estimate > 0.0 {
            state.estimate
        } else {
            DEFAULT_ROW
        };
        let whole = Span {
            lead: 0.0,
            end: if measured { height } else { estimated },
        };
        let row = state.elements[index];
        if !measured || row == NIL {
            return whole;
        }
        let (mut header, mut bottom, mut mixed) = (None, f64::NEG_INFINITY, false);
        self.views(row, &mut |child| {
            header.get_or_insert(child);
            let frame = tree.n(child).frame;
            bottom = bottom.max(frame.y + frame.height + tree.style(child).margin.bottom);
        }, &mut mixed);
        let (Some(header), true, Some(first)) = (header, mixed, first_shown(tree, row)) else {
            return whole;
        };
        let above = |e: u32| tree.n(e).frame.y - tree.style(e).margin.top;
        let top = above(first);
        let end = bottom.max(top) - top;
        if !(end > 0.0 && end <= whole.end) {
            return whole;
        }
        Span {
            lead: (above(header) - top).max(0.0),
            end,
        }
    }

    fn at(&self, top: f64) -> Option<usize> {
        let offsets = &self.layout.layout.tree.rows(self.rows).offsets;
        let found = self.sticky.partition_point(|&row| offsets.get(row).is_some_and(|&o| o <= top));
        let row = *self.sticky.get(found.checked_sub(1)?)?;
        if found > 1 && offsets[row] + self.span(row).lead > top {
            return Some(self.sticky[found - 2]);
        }
        Some(row)
    }
}

impl PageLayout {
    pub(super) fn header(&self, rows: u32, seen: &Window) -> Option<u32> {
        self.sticking(rows, seen).map(|(row, _)| row)
    }

    pub(super) fn pinned(&self, rows: u32, seen: &Window) -> Option<u32> {
        self.sticking(rows, seen).and_then(|(row, moved)| (moved > 0.0).then_some(row))
    }

    fn sticking(&self, rows: u32, seen: &Window) -> Option<(u32, f64)> {
        let facts = &self.facts.get(&self.identity(rows))?.facts;
        let tree = &self.layout.tree;
        let list = tree.host(rows)?;
        if facts.sticky.is_empty() || seen.scroll.is_none() || seen.across || !seen.length.is_finite() {
            return None;
        }
        let state = tree.rows(rows);
        let settled = state.valid
            && state.offsets.len() == state.count()
            && state.heights.len() == state.count();
        let padding = tree.style(list).padding;
        let room = tree.n(list).frame.height - padding.top - padding.bottom;
        let end = if facts.fixed { state.total.max(room) } else { state.total };
        if !settled || seen.top >= end {
            return None;
        }
        let headers = Headers {
            layout: self,
            rows,
            sticky: &facts.sticky,
            nodes: &facts.sticky_nodes,
        };
        let top = seen.top + inset(tree, rows);
        let row = headers.at(top)?;
        let span = headers.span(row);
        let origin = state.offsets[row];
        let mut y = top - span.lead;
        if !facts.fixed {
            let next = facts.sticky.partition_point(|&i| i <= row);
            if let Some(&i) = facts.sticky.get(next).filter(|&&i| i < state.count()) {
                y = y.min(state.offsets[i] + headers.span(i).lead - span.end);
            }
        }
        Some((row as u32, (y.min(end - span.end) - origin).max(0.0)))
    }

    pub(super) fn pin_holds(&self, rows: u32, seen: &Window, pinned: &mut Vec<u32>) -> Option<[f64; 2]> {
        let tree = &self.layout.tree;
        let facts = &self.facts.get(&self.identity(rows))?.facts;
        let state = tree.rows(rows);
        let headers = Headers {
            layout: self,
            rows,
            sticky: &facts.sticky,
            nodes: &facts.sticky_nodes,
        };
        let top = seen.top + inset(tree, rows);
        let start = |index: usize| state.offsets.get(index).map(|&offset| offset + headers.span(index).lead);
        let row = headers.at(top);
        let next_pos = facts.sticky.partition_point(|&index| row.is_some_and(|row| index <= row));
        let next_start = facts.sticky.get(next_pos).copied().and_then(start);
        let next = next_start.map_or(f64::INFINITY, |start| start - top);
        let Some(row) = row else { return Some([f64::NEG_INFINITY, next]) };
        let list = tree.host(rows)?;
        if facts.sticky.is_empty() || seen.scroll.is_none() || seen.across || !seen.length.is_finite() {
            return None;
        }
        let settled = state.valid
            && state.offsets.len() == state.count()
            && state.heights.len() == state.count();
        let padding = tree.style(list).padding;
        let room = tree.n(list).frame.height - padding.top - padding.bottom;
        let end = if facts.fixed { state.total.max(room) } else { state.total };
        if !settled || seen.top >= end {
            return None;
        }
        let span = headers.span(row);
        let origin = *state.offsets.get(row)?;
        let free = top - span.lead;
        let mut y = free;
        if !facts.fixed && let Some(next_start) = next_start {
            y = y.min(next_start - span.end);
        }
        let dy = (y.min(end - span.end) - origin).max(0.0);
        if origin + dy < free {
            return Some([origin + dy - free, next - 0.01]);
        }
        if dy <= 0. {
            let is_first = facts.sticky.first() == Some(&row);
            return Some([if is_first { f64::NEG_INFINITY } else { 0. }, 0.]);
        }
        let mut last = state.total - span.end;
        if !facts.fixed && next.is_finite() {
            last = last.min(next + top - span.end);
        }
        let row_element = *state.elements.get(row)?;
        if row_element == NIL {
            return None;
        }
        let first_view = pinned.len();
        let mut mixed = false;
        headers.views(row_element, &mut |child| pinned.push(child), &mut mixed);
        if !mixed || pinned.len() == first_view {
            pinned.truncate(first_view);
            pinned.push(row_element);
        }
        Some([origin - free, (last - free).max(0.)])
    }

    pub fn row_facts(&self, id: crate::identity::InstanceId, revision: u64) -> Option<&crate::session::RowFacts> {
        if self.learned != revision { return None; }
        Some(&self.facts.get(&id)?.facts)
    }

    pub fn header_nodes(&self, rows: u32) -> &[u32] {
        self.facts.get(&self.identity(rows)).map_or(&[], |learned| &learned.facts.sticky_nodes)
    }

    pub fn has_headers(&self, rows: u32) -> bool {
        self.facts.get(&self.identity(rows)).is_some_and(|learned| !learned.facts.sticky.is_empty())
    }

    pub(crate) fn held_during_slide(&self, element: u32, slide: crate::page::Scroll) -> bool {
        let Some(scroll) = self.element(slide.instance as usize) else { return false };
        let tree = &self.layout.tree;
        let mut parent = tree.n(element).parent;
        while parent != NIL && parent != scroll {
            if tree.is_lazy(parent) && self.has_headers(parent)
                && let Some(seen) = self.window(parent, Default::default())
                && seen.scroll == Some(scroll)
            {
                let mut fixed = Vec::new();
                if let Some([lo, hi]) = self.pin_holds(parent, &seen, &mut fixed)
                    && (lo..=hi).contains(&slide.distance)
                    && fixed.into_iter().any(|part| part == element || self.is_inside(element, part))
                {
                    return true;
                }
            }
            parent = tree.n(parent).parent;
        }
        false
    }

    pub fn header_at(&self, rows: u32, viewport: super::box_model::Size, offset: f64) -> Option<(u32, f64)> {
        let mut seen = self.window(rows, viewport)?;
        seen.top += offset - self.layout.tree.offset(seen.scroll?).y;
        self.sticking(rows, &seen)
    }

    pub fn row_window(&self, rows: u32, viewport: super::box_model::Size) -> (std::ops::Range<u32>, Option<(u32, f64)>) {
        let Some(seen) = self.window(rows, viewport) else { return (0..0, None) };
        (self.shown_rows(rows, &seen), self.sticking(rows, &seen))
    }

}

pub(crate) enum PinnedViews {
    One([u32; 1]),
    Many(Vec<u32>),
}

impl PinnedViews {
    pub(crate) fn as_slice(&self) -> &[u32] {
        match self {
            Self::One(one) => one,
            Self::Many(many) => many,
        }
    }
}

impl PageLayout {
    fn pinned_row(&self, rows: u32) -> Option<(&[usize], &[u32], u32, f64)> {
        let facts = &self.facts.get(&self.identity(rows))?.facts;
        if facts.sticky.is_empty() {
            return None;
        }
        let seen = self.window(rows, Default::default())?;
        let (index, dy) = self.sticking(rows, &seen)?;
        let row = *self.layout.tree.rows(rows).elements.get(index as usize)?;
        (row != NIL && dy > 0.0).then_some((&facts.sticky, &facts.sticky_nodes, row, dy))
    }

    pub(crate) fn has_pinned_views(&self, rows: u32) -> bool {
        self.pinned_row(rows).is_some()
    }

    pub(crate) fn pinned_views_inline(&self, rows: u32) -> Option<(PinnedViews, f64)> {
        let (sticky, nodes, row, dy) = self.pinned_row(rows)?;
        let mut first = None;
        let mut many: Option<Vec<u32>> = None;
        let mut mixed = false;
        let headers = Headers {
            layout: self,
            rows,
            sticky,
            nodes,
        };
        headers.views(
            row,
            &mut |child| {
                if let Some(list) = &mut many {
                    list.push(child);
                } else if let Some(prev) = first {
                    many = Some(vec![prev, child]);
                } else {
                    first = Some(child);
                }
            },
            &mut mixed,
        );
        let views = if !mixed {
            PinnedViews::One([row])
        } else if let Some(list) = many {
            PinnedViews::Many(list)
        } else {
            PinnedViews::One([first.unwrap_or(row)])
        };
        Some((views, dy))
    }

    pub fn pinned_views(&self, rows: u32) -> Option<(Vec<u32>, f64)> {
        let (views, dy) = self.pinned_views_inline(rows)?;
        Some((
            match views {
                PinnedViews::One(one) => vec![one[0]],
                PinnedViews::Many(many) => many,
            },
            dy,
        ))
    }
}
