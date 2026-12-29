use super::box_model::Size;
use super::page::{PageLayout, TextHost};
use super::style::flag;
use super::tree::{EMPTY_REVEAL, Kind, NIL, Tree, bit};
use crate::hashing::Map;
use crate::identity::InstanceId;
use crate::model::Value;
use crate::session::{Event, Session};
use crate::values::{Error, Result};
use std::ops::Range;

const STANDARD_AHEAD: f64 = 0.5;
const SETTLED_AHEAD: f64 = 1.5;
const SETTLED_STEP: u32 = 6;
const ROW_PADDING: f64 = 0.25;
const LEAST_KEPT: f64 = 1.5;
const KEEP_SLACK: f64 = 0.5;
const PINNED_ROWS: usize = 160;
const SETTLING_ROUNDS: usize = 10_000;
const PUBLISHING_ROUNDS: usize = 4;

#[derive(Clone, Copy, Default)]
pub(super) struct Margins {
    list: Option<f64>,
    grid: Option<f64>,
    pub nearest: bool,
    settled: bool,
    pub fractional: bool,
    pub structural: Option<f64>,
}

impl Margins {
    pub fn read(session: &Session<'_>) -> Result<Self> {
        let values = session.values();
        let Some(Value::Record(meta)) = session.document().meta else {
            return Ok(Self::default());
        };
        let (keys, fields) = values.record(meta)?;
        let mut margins = Self::default();
        let mut suppress_row_motion = false;
        for (&key, &field) in keys.iter().zip(fields) {
            let margin = values.double(field).filter(|m| m.is_finite() && *m >= 0.0);
            match values.string(key)? {
                "lazyMargin" => margins.list = margin,
                "lazyGridMargin" => margins.grid = margin,
                "structuralAnimation" => margins.structural = margin,
                "table" if session.has_table() => {
                    suppress_row_motion = values.truth(values.lookup(field, "suppressRowMotion")?)?
                }
                "pixelSnap" => margins.fractional = true,
                _ => {}
            }
        }
        if suppress_row_motion {
            margins.structural = Some(0.0);
        }
        Ok(margins)
    }

    fn ahead(self, grid: bool) -> f64 {
        if self.nearest {
            return ROW_PADDING;
        }
        let asked = if grid { self.grid.or(self.list) } else { self.list };
        let usual = if self.settled { SETTLED_AHEAD } else { STANDARD_AHEAD };
        asked.map_or(usual, |a| a.max(ROW_PADDING))
    }
}

pub(super) struct Window {
    pub top: f64,
    pub length: f64,
    moved: f64,
    pub scroll: Option<u32>,
    pub across: bool,
}

#[derive(Clone)]
pub(crate) struct PinnedRow {
    row: u32,
    identity: InstanceId,
    list: u32,
    y: f64,
}

pub(super) struct Pin {
    scroll: u32,
    identity: InstanceId,
    offset: f64,
    inset: f64,
    edge: bool,
    furthest: f64,
    pub(super) rows: Vec<PinnedRow>,
}

impl Pin {
    fn new(tree: &Tree, scroll: u32, identity: InstanceId, rows: Vec<PinnedRow>) -> Self {
        let (offset, furthest) = (position(tree, scroll), furthest(tree, scroll));
        let edge = if tree.anchors_bottom(scroll) {
            tree.sticks_to_bottom(scroll)
        } else if starts_right(tree, scroll) {
            offset >= furthest - 0.5
        } else {
            offset <= 0.5
        };
        let inset = tree.scroll(scroll).map_or(0., |state| state.inset_top);
        Self { scroll, identity, offset, inset, edge, furthest, rows }
    }
}

pub(super) fn position(tree: &Tree, scroll: u32) -> f64 {
    let offset = tree.offset(scroll);
    if tree.n(scroll).kind == Kind::HScroll { offset.x } else { offset.y }
}

pub(super) fn furthest(tree: &Tree, scroll: u32) -> f64 {
    if tree.n(scroll).kind == Kind::HScroll {
        (tree.content(scroll).width - tree.n(scroll).frame.width).max(0.0)
    } else {
        tree.max_offset(scroll)
    }
}

pub(super) fn starts_right(tree: &Tree, scroll: u32) -> bool {
    tree.n(scroll).kind == Kind::HScroll && tree.n(scroll).has(bit::RTL)
}

pub(super) fn leading_offset(tree: &Tree, scroll: u32) -> f64 {
    let x = tree.offset(scroll).x;
    if starts_right(tree, scroll) && !tree.is_pager(scroll) {
        furthest(tree, scroll) - x
    } else {
        x
    }
}

pub(super) fn built_row(tree: &Tree, rows: u32, index: u32) -> Option<u32> {
    let row = *tree.rows(rows).elements.get(index as usize)?;
    (row != NIL).then_some(row)
}

fn list_place(tree: &Tree, rows: u32) -> Option<(u32, f64)> {
    let list = tree.host(rows)?;
    let across = tree.n(list).kind == Kind::HList;
    let padding = tree.style(list).padding;
    let leading = if across { padding.leading } else { padding.top };
    let mut place = leading;
    let mut node = list;
    loop {
        let frame = tree.n(node).frame;
        place += if across { frame.x } else { frame.y };
        let parent = tree.host(node)?;
        let kind = tree.n(parent).kind;
        if matches!(kind, Kind::Scroll | Kind::HScroll) {
            let along = tree.n(parent).has(bit::RTL) == tree.n(list).has(bit::RTL);
            let fits = (kind == Kind::HScroll) == across
                && !tree.is_pager(parent)
                && (!across || along);
            let place = if starts_right(tree, parent) {
                tree.n(parent).frame.width + 2.0 * leading - tree.n(list).frame.width - place
            } else {
                place
            };
            return fits.then_some((parent, place));
        }
        node = parent;
    }
}

fn is_grid(tree: &Tree, rows: u32) -> bool {
    tree.host(rows).is_some_and(|list| tree.style(list).has(flag::GRID))
}

fn first_row(tree: &Tree, rows: u32, from: f64) -> usize {
    let state = tree.rows(rows);
    if from >= state.total && state.total > 0.0 {
        return state.count();
    }
    let row = state.offsets.partition_point(|&o| o <= from).saturating_sub(1);
    if is_grid(tree, rows) { state.row_start(row) } else { row }
}

pub(super) fn rests_at_start(tree: &Tree, e: u32) -> bool {
    if tree.scroll(e).is_some_and(|s| s.revealed < super::tree::EMPTY_REVEAL) { return false; }
    if tree.anchors_bottom(e) {
        return tree.sticks_to_bottom(e);
    }
    let offset = tree.offset(e);
    if starts_right(tree, e) {
        offset.x >= tree.content(e).width - tree.n(e).frame.width
    } else {
        offset.x == 0.0 && offset.y == 0.0
    }
}

fn holds_scrolled(tree: &Tree, e: u32) -> bool {
    let scrolls = matches!(tree.n(e).kind, Kind::Scroll | Kind::HScroll);
    scrolls && !rests_at_start(tree, e) || tree.children(e).iter().any(|&c| holds_scrolled(tree, c))
}

fn first_kept(tree: &Tree, rows: u32, from: f64, asked: Option<f64>) -> usize {
    if asked.is_none() {
        return first_row(tree, rows, from);
    }
    let state = tree.rows(rows);
    let row = state.offsets.partition_point(|&o| o < from).saturating_sub(1);
    if is_grid(tree, rows) { state.row_start(row) } else { row }
}

fn keep_policy(tree: &Tree, rows: u32, margins: Margins, asked: Option<f64>) -> (f64, f64) {
    let grid = is_grid(tree, rows);
    let ahead = margins.ahead(grid);
    match asked {
        None => ((ahead + 1.0).max(LEAST_KEPT), 0.0),
        Some(asked) => {
            let asked = if grid { asked.min(LEAST_KEPT) } else { asked };
            let slack = if margins.settled { 0.0 } else { KEEP_SLACK };
            (ahead.max(asked.max(ROW_PADDING)), slack)
        }
    }
}

fn release_bounds(
    tree: &Tree,
    rows: u32,
    seen: &Window,
    asked: Option<f64>,
    viewports: f64,
) -> (u32, u32) {
    let first = first_kept(tree, rows, seen.top - seen.length * viewports, asked);
    let limit = seen.top + seen.length * (1.0 + viewports);
    let end = tree.rows(rows).offsets.partition_point(|&o| o <= limit);
    (first as u32, end.max(first) as u32)
}

#[allow(clippy::too_many_arguments)]
fn release(
    tree: &Tree,
    rows: u32,
    seen: &Window,
    built: &mut Vec<u32>,
    extra: &[Option<u32>],
    kept: &[u32],
    margins: Margins,
    asked: Option<f64>,
) {
    let (keep, slack) = keep_policy(tree, rows, margins, asked);
    let loose = release_bounds(tree, rows, seen, asked, keep + slack);
    let (Some(&low), Some(&high)) = (built.first(), built.last()) else {
        return;
    };
    if low >= loose.0 && high < loose.1 {
        return;
    }
    let (first, end) = release_bounds(tree, rows, seen, asked, keep);
    let elements = &tree.rows(rows).elements;
    let may_scroll = tree.scroll_count() > usize::from(list_place(tree, rows).is_some());
    let holds = |element| {
        debug_assert!(may_scroll || !holds_scrolled(tree, element));
        may_scroll && holds_scrolled(tree, element)
    };
    let mut scrolled = Vec::new();
    built.retain(|&row| {
        let element = elements[row as usize];
        if (first..end).contains(&row) || extra.contains(&Some(row)) || element != NIL && kept.contains(&element) {
            return true;
        }
        if element == NIL || !holds(element) { return false; }
        scrolled.push(row);
        true
    });
    if scrolled.len() > 64 {
        scrolled.sort_by_key(|&i| first.saturating_sub(i).max(i.saturating_add(1).saturating_sub(end)));
        let dropped = &mut scrolled[64..];
        dropped.sort_unstable();
        built.retain(|i| dropped.binary_search(i).is_err());
    }
}

fn wanted(
    tree: &Tree,
    rows: u32,
    seen: Option<&Window>,
    empty: bool,
    margin: f64,
    ahead: f64,
) -> Range<u32> {
    let state = tree.rows(rows);
    let count = state.count();
    let Some(seen) = seen else {
        return 0..count as u32;
    };
    let limit = seen.top + seen.length * (1.0 + ahead);
    if state.estimate == 0.0 && empty {
        let first = first_row(tree, rows, seen.top - seen.length * margin);
        let shown = state.offsets.get(first).is_some_and(|&o| o <= limit);
        return first as u32..first as u32 + u32::from(shown);
    }
    let first = first_row(tree, rows, seen.top - seen.length * ahead);
    let end = state.offsets.partition_point(|&o| o <= limit);
    first as u32..end.max(first) as u32
}

fn wanted_step(tree: &Tree, rows: u32, seen: &Window, now: &Range<u32>, ahead: f64) -> Range<u32> {
    let offsets = &tree.rows(rows).offsets;
    let first = offsets.partition_point(|&o| o < seen.top - seen.length * ahead) as u32;
    let end = offsets.partition_point(|&o| o <= seen.top + seen.length * (1.0 + ahead)) as u32;
    let start = first.max(now.start.saturating_sub(SETTLED_STEP));
    start.min(now.start)..end.min(now.end + SETTLED_STEP).max(now.end)
}

pub(super) struct Asked {
    id: InstanceId,
    rows: u32,
    range: Range<u32>,
    retained: Vec<u32>,
}

pub(super) fn split(built: Vec<u32>, wanted: &Range<u32>) -> (Range<u32>, Vec<u32>) {
    let anchor = if wanted.is_empty() {
        built.len().saturating_sub(1)
    } else {
        built.partition_point(|&row| row < wanted.start)
    };
    let Some(&row) = built.get(anchor) else {
        return (0..0, built);
    };
    let (mut low, mut high) = (anchor, anchor + 1);
    while low > 0 && built[low - 1] + 1 == built[low] {
        low -= 1;
    }
    while high < built.len() && built[high - 1] + 1 == built[high] {
        high += 1;
    }
    let range = row - (anchor - low) as u32..row + (high - anchor) as u32;
    let mut rest = built;
    rest.drain(low..high);
    (range, rest)
}

fn split_slice(built: &[u32], wanted: &Range<u32>) -> (Range<u32>, Vec<u32>) {
    let anchor = if wanted.is_empty() {
        built.len().saturating_sub(1)
    } else {
        built.partition_point(|&row| row < wanted.start)
    };
    let Some(&row) = built.get(anchor) else {
        return (0..0, Vec::new());
    };
    let (mut low, mut high) = (anchor, anchor + 1);
    while low > 0 && built[low - 1] + 1 == built[low] {
        low -= 1;
    }
    while high < built.len() && built[high - 1] + 1 == built[high] {
        high += 1;
    }
    let range = row - (anchor - low) as u32..row + (high - anchor) as u32;
    let mut rest = Vec::with_capacity(low + (built.len() - high));
    rest.extend_from_slice(&built[..low]);
    rest.extend_from_slice(&built[high..]);
    (range, rest)
}

fn release_pins(pins: &mut Vec<Pin>, pool: &mut Vec<Vec<PinnedRow>>) {
    for mut pin in pins.drain(..) {
        pin.rows.clear();
        pool.push(pin.rows);
    }
}

impl PageLayout {
    pub fn groups_scrolled_rows(&self, scroll: u32) -> bool {
        let tree = &self.layout.tree;
        self.lists.iter().any(|&rows| {
            tree.host(rows).is_some_and(|list| tree.n(list).kind == Kind::List && tree.host(list) == Some(scroll))
                && !is_grid(tree, rows) && !self.has_headers(rows) && !self.is_left_out(rows, true)
        })
    }

    pub(super) fn window(&self, rows: u32, viewport: Size) -> Option<Window> {
        self.list_window(rows, viewport, false)
    }

    pub(super) fn list_window(&self, rows: u32, viewport: Size, allow_empty: bool) -> Option<Window> {
        let tree = &self.layout.tree;
        let list = tree.host(rows).filter(|_| tree.is_lazy(rows))?;
        let state = tree.rows(rows);
        if (!allow_empty && state.count() == 0) || state.offsets.len() != state.count() {
            return None;
        }
        let across = tree.n(list).kind == Kind::HList;
        let padding = tree.style(list).padding;
        let mut origin = if across { padding.leading } else { padding.top };
        let mut node = list;
        let mut scroll = None;
        let (mut moved, mut distorted) = (0.0, false);
        loop {
            let frame = tree.n(node).frame;
            origin += if across { frame.x } else { frame.y };
            if self.poses.contains_key(&node) {
                let pose = self.pose(node);
                moved += pose.offset[usize::from(!across)];
                distorted |= pose.is_distorted(tree.n(node).has(bit::RTL));
            }
            let Some(parent) = tree.host(node) else { break };
            if tree.n(parent).kind == if across { Kind::HScroll } else { Kind::Scroll } {
                scroll = Some(parent);
                break;
            }
            node = parent;
        }
        let (width, height) = scroll.map_or((viewport.width, viewport.height), |s| {
            let frame = tree.n(s).frame;
            (frame.width, frame.height)
        });
        let offset = scroll.map_or(0.0, |s| position(tree, s));
        let shown = if across { width } else { height };
        let top = if distorted {
            0.0
        } else if across && tree.n(list).has(bit::RTL) {
            let extent = tree.n(list).frame.width - 2.0 * padding.leading;
            extent - offset + origin + moved - shown
        } else {
            offset - origin - moved
        };
        Some(Window {
            top,
            length: if distorted { f64::INFINITY } else { shown },
            moved,
            scroll,
            across,
        })
    }

    pub(crate) fn chosen_part(&mut self, e: u32) -> Option<u32> {
        let mut owner = e;
        while self.layout.tree.n(owner).kind.transparent() {
            owner = self.layout.host(owner)?;
        }
        let tree = &mut self.layout.tree;
        let at = match tree.n(owner).kind {
            Kind::Fits => tree.n(owner).choice as usize,
            _ if tree.is_pager(owner) => tree.selected_page(owner),
            _ => return None,
        };
        let laid = tree.laid(owner);
        Some(if at < laid.len() { tree.id(laid, at) } else { NIL })
    }

    pub(crate) fn is_out_of_sight(&mut self, e: u32) -> bool {
        let mut child = e;
        loop {
            if self.layout.tree.style(child).has(flag::HIDDEN) {
                return true;
            }
            let above = self.layout.tree.n(child).parent;
            if above == NIL {
                return false;
            }
            if self.chosen_part(above).is_some_and(|chosen| !self.holds(child, chosen)) {
                return true;
            }
            child = above;
        }
    }

    pub(crate) fn is_left_out(&self, e: u32, hidden: bool) -> bool {
        let tree = &self.layout.tree;
        let mut child = e;
        loop {
            if hidden && tree.style(child).has(flag::HIDDEN) {
                return true;
            }
            let parent = tree.n(child).parent;
            if parent == NIL {
                return false;
            }
            let kind = tree.n(parent).kind;
            let owner = if kind == Kind::Fits {
                Some(parent)
            } else if kind.transparent() {
                tree.host(parent).filter(|&h| tree.n(h).kind == Kind::Fits)
            } else {
                None
            };
            if owner.is_some_and(|fits| !self.holds(child, tree.chosen(fits))) {
                return true;
            }
            child = parent;
        }
    }

    pub(crate) fn drift(&self, scroll: u32, rows: &[PinnedRow]) -> Option<f64> {
        let shifts = rows.iter().filter_map(|row| self.row_top(row, scroll).map(|top| top - row.y));
        shifts.min_by(|a, b| a.abs().total_cmp(&b.abs()))
    }

    fn row_top(&self, pin: &PinnedRow, scroll: u32) -> Option<f64> {
        let tree = &self.layout.tree;
        if !tree.is_live(pin.list) || !tree.is_lazy(pin.list) {
            return None;
        }
        let (own, top) = list_place(tree, pin.list)?;
        let state = tree.rows(pin.list);
        if own != scroll {
            return None;
        }
        if pin.row == pin.list {
            return Some(top + state.total);
        }
        if !tree.is_live(pin.row) || self.identity(pin.row) != pin.identity {
            return None;
        }
        let index = tree.n(pin.row).row as usize;
        let placed = state.elements.get(index) == Some(&pin.row);
        placed.then(|| state.offsets.get(index).map(|o| top + o)).flatten()
    }

    fn fill_pins(
        &self,
        viewport: Size,
        limit: usize,
        except: &[Pin],
        pins: &mut Vec<Pin>,
        pool: &mut Vec<Vec<PinnedRow>>,
    ) {
        release_pins(pins, pool);
        let tree = &self.layout.tree;
        let changed = limit == 1 || self.has_changes();
        for &rows in &self.lists {
            if self.frames_only && self.host_rows(rows).is_some() && is_grid(tree, rows) || !changed && tree.host_kind(rows) == Some(Kind::HList) {
                continue;
            }
            let state = tree.rows(rows);
            let count = state.count();
            let placed = count > 0
                && (state.valid || state.offsets_placed)
                && state.offsets.len() == count
                && state.heights.len() == count;
            if !placed || self.is_left_out(rows, true) {
                continue;
            }
            let Some((scroll, top)) = list_place(tree, rows) else { continue };
            if except.iter().any(|p| p.scroll == scroll) {
                continue;
            }
            let Some(seen) = self.window(rows, viewport).filter(|w| w.length.is_finite()) else {
                continue;
            };
            let at = pins.iter().position(|p| p.scroll == scroll).unwrap_or_else(|| {
                let mut rows = pool.pop().unwrap_or_default();
                rows.clear();
                pins.push(Pin::new(tree, scroll, self.identity(scroll), rows));
                pins.len() - 1
            });
            if limit != 1 && tree.scroll(scroll).is_some_and(|s| s.target != EMPTY_REVEAL) {
                continue;
            }
            let pin = &mut pins[at].rows;
            let shown = position(tree, scroll) - seen.moved;
            let first = if starts_right(tree, scroll) { -shown } else { shown } - top;
            let frame = tree.n(scroll).frame;
            let last = first + if seen.across { frame.width } else { frame.height };
            let grid = is_grid(tree, rows);
            let sticky = self.pinned(rows, &seen).map_or(usize::MAX, |row| row as usize);
            let low = state.offsets.partition_point(|&o| o < first).saturating_sub(1);
            let mut index = if grid { state.row_start(low) } else { low };
            while index < count && state.offsets[index] < last && pin.len() < limit {
                let (row, height) = (state.elements[index], state.heights[index]);
                if row != NIL && Self::can_pin_row(
                    state.offsets[index], height, first, index == sticky, grid && state.section_start(index).1,
                ) {
                    pin.push(PinnedRow {
                        row,
                        identity: self.identity(row),
                        list: rows,
                        y: top + state.offsets[index],
                    });
                }
                index += 1;
            }
            if limit != 1 || !pin.is_empty() || first < 0.0 {
                continue;
            }
            if first >= state.total {
                pin.push(PinnedRow {
                    row: rows,
                    identity: self.identity(rows),
                    list: rows,
                    y: top + state.total,
                });
                continue;
            }
            let low = state.offsets.partition_point(|&o| o <= first).saturating_sub(1);
            let index = if grid { state.row_start(low) } else { low };
            let row = state.elements[index];
            if row != NIL && index != sticky {
                pin.push(PinnedRow {
                    row,
                    identity: self.identity(row),
                    list: rows,
                    y: top + state.offsets[index],
                });
            }
        }
        for pin in pins.iter_mut() {
            pin.rows.sort_by(|a, b| a.y.total_cmp(&b.y));
        }
    }

    pub fn can_pin_row(offset: f64, height: f64, first: f64, sticky: bool, header: bool) -> bool {
        !sticky && !header && height > 0.5 && offset + height > first + 0.5
    }

    fn survivor(
        &self,
        pin: &Pin,
        moved: &[InstanceId],
        places: &mut Vec<(usize, f64)>,
        starts: &mut Vec<f64>,
    ) -> Option<(usize, f64)> {
        let iter = pin
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !moved.contains(&row.identity))
            .filter_map(|(i, row)| self.row_top(row, pin.scroll).map(|y| (i, y)));
        if pin.rows.len() == 1 || is_grid(&self.layout.tree, pin.rows.first()?.list) {
            return iter.into_iter().next();
        }
        places.clear();
        places.extend(iter);
        Self::stable_row(places, starts)
    }

    pub fn stable_row(places: &[(usize, f64)], starts: &mut Vec<f64>) -> Option<(usize, f64)> {
        if places.is_sorted_by(|a, b| a.1 <= b.1) {
            return places.first().copied();
        }
        starts.clear();
        let mut first = None;
        for &(index, y) in places.iter().rev() {
            let low = starts.partition_point(|&start| y <= start);
            if low == starts.len() {
                starts.push(y);
            } else {
                starts[low] = y;
            }
            if low == starts.len() - 1 {
                first = Some((index, y));
            }
        }
        first
    }

    fn hold_hidden_pins(&mut self, held: &mut Vec<Pin>, moved: &[InstanceId]) {
        if !self.layout.holds_hidden_pages {
            return;
        }
        let mut kept = std::mem::take(&mut self.hidden_pins);
        kept.retain(|pin| {
            self.layout.tree.is_live(pin.scroll)
                && self.identity(pin.scroll) == pin.identity
                && self.layout.tree.scroll(pin.scroll).is_none_or(|state| state.target == EMPTY_REVEAL)
        });
        let tree = &mut self.layout.tree;
        for pin in &mut kept {
            if pin.offset != position(tree, pin.scroll) {
                *pin = Pin::new(tree, pin.scroll, pin.identity, std::mem::take(&mut pin.rows));
            }
        }
        for mut pin in kept.into_iter().chain(std::mem::take(held)) {
            if tree.hidden_page(pin.scroll).is_some() {
                pin.rows.retain(|row| !moved.contains(&row.identity));
                self.hidden_pins.push(pin);
            } else {
                held.push(pin);
            }
        }
    }

    fn restore_with(
        &mut self,
        pin: &mut Pin,
        moved: &[InstanceId],
        places: &mut Vec<(usize, f64)>,
        starts: &mut Vec<f64>,
    ) -> bool {
        if pin.edge || !self.layout.tree.is_live(pin.scroll) {
            return false;
        }
        let Some((index, y)) = self.survivor(pin, moved, places, starts) else { return false };
        let tree = &mut self.layout.tree;
        let limit = furthest(tree, pin.scroll);
        let across = tree.n(pin.scroll).kind == Kind::HScroll;
        let beyond = tree.scroll(pin.scroll).is_some_and(|s| s.elastic)
            && (pin.offset < 0.0 || pin.offset > pin.furthest + 0.5);
        let changed_inset = if !across && self.inset_scrolls.contains(&pin.scroll) {
            tree.scroll(pin.scroll).map_or(0., |state| state.inset_top - pin.inset)
        } else { 0. };
        let shift = y - pin.rows[index].y - changed_inset;
        let mut target = pin.offset + if starts_right(tree, pin.scroll) { -shift } else { shift };
        if !beyond {
            target = target.max(0.0).min(limit);
        }
        let bottom = tree.anchors_bottom(pin.scroll);
        let scroll = tree.own_scroll(pin.scroll);
        if across {
            scroll.offset.x = target;
        } else {
            scroll.anchor_shift += target - scroll.offset.y;
            scroll.offset.y = target;
            if bottom {
                scroll.sticks_to_bottom = target >= limit - 0.5;
            }
        }
        pin.rows.swap(0, index);
        pin.rows.truncate(1);
        true
    }

    pub(crate) fn set_host_margin(&mut self, margin: Option<f64>) {
        if self.margins.list != margin {
            self.margins.list = margin;
            self.rested = None;
        }
    }

    pub fn build_settled_rows(&mut self) {
        self.nearest_rows_only = false;
        self.margins.nearest = false;
        self.margins.settled = true;
        self.rested = None;
    }

    pub(super) fn ahead(&self, rows: u32) -> f64 {
        self.margins.ahead(is_grid(&self.layout.tree, rows))
    }

    pub(super) fn shown_rows(&self, rows: u32, seen: &Window) -> Range<u32> {
        let tree = &self.layout.tree;
        let first = first_row(tree, rows, seen.top);
        let end = tree.rows(rows).offsets.partition_point(|&o| o < seen.top + seen.length);
        first as u32..end.max(first) as u32
    }

    pub(crate) fn shows_row(&self, row: u32, viewport: Size, shown: &mut Map<u32, Range<u32>>) -> bool {
        let tree = &self.layout.tree;
        let rows = tree.n(row).parent;
        if rows == NIL || !tree.is_lazy(rows) {
            return true;
        }
        let range = shown.entry(rows).or_insert_with(|| {
            let seen = self.window(rows, viewport);
            seen.map_or(0..0, |seen| self.shown_rows(rows, &seen))
        });
        range.contains(&tree.n(row).row)
    }

    pub(crate) fn note_shown_rows(&self, viewport: Size, shown: &mut Vec<(u64, Range<u32>)>) {
        shown.extend(self.lists.iter().map(|&rows| {
            let seen = self.window(rows, viewport);
            (self.identity(rows).0, seen.map_or(0..0, |seen| self.shown_rows(rows, &seen)))
        }));
    }

    pub(super) fn rows_within(&self, rows: u32, seen: &Window, ahead: f64) -> Range<u32> {
        wanted(&self.layout.tree, rows, Some(seen), false, ahead, ahead)
    }

    fn ask_into(&mut self, session: &mut Session<'_>, viewport: Size, releases: bool) {
        let (spoken, missing) = if self.spoken_row.is_empty() {
            (None, None)
        } else if let Ok(Some(row)) = self.find(session, &self.spoken_row) {
            (Some(self.identity(row)), None)
        } else {
            (None, self.matching_row(session, &self.spoken_row, None).ok().flatten())
        };
        self.plan_openings(session, viewport);
        let mut asked = std::mem::take(&mut self.scratch.asked);
        let mut kept = std::mem::take(&mut self.scratch.kept);
        let mut built = std::mem::take(&mut self.scratch.built);
        asked.clear();
        let mut kept_ready = false;
        for &rows in &self.lists {
            let id = self.identity(rows);
            let Some((count, now)) = session.lazy_rows(id) else { continue };
            let retained = session.retained_rows(id).unwrap_or_default();
            if let Some(host) = self.host_rows(rows) {
                if now != host.range || retained != host.retained {
                    asked.push(Asked { id, rows, range: host.range.clone(), retained: host.retained.clone() });
                }
                continue;
            }
            if count == 0 || self.is_left_out(rows, true)
                || self.layout.holds_hidden_pages && self.layout.tree.hidden_page(rows).is_some()
            {
                continue;
            }
            let tree = &self.layout.tree;
            let before = now.len() + retained.len();
            let seen = self.window(rows, viewport);
            let header = seen.as_ref().and_then(|seen| self.header(rows, seen));
            let margin = self.ahead(rows);
            let opening = self.openings.iter().find(|opening| opening.rows == id);
            let ahead = opening.zip(seen.as_ref()).map_or(margin, |(opening, seen)| opening.reach(margin, seen.length));
            let mut next = match (opening.and_then(|opening| opening.next.clone()), &seen) {
                (Some(next), _) => next,
                (None, Some(seen)) if self.margins.settled && !now.is_empty() => {
                    wanted_step(tree, rows, seen, &now, ahead)
                }
                _ => wanted(tree, rows, seen.as_ref(), before == 0, margin, ahead),
            };
            if let Some(seen) = &seen && !seen.across {
                let travel = self.scroll_travel(seen.scroll);
                if travel > 0. {
                    next.start = next.start.min(first_row(tree, rows, seen.top - travel) as u32);
                } else if travel < 0. {
                    let end = seen.top + seen.length - travel;
                    next.end = next.end.max(tree.rows(rows).offsets.partition_point(|&o| o < end) as u32);
                }
            }
            let low = match (retained.first().copied(), (!now.is_empty()).then_some(now.start)) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            let high = match (
                retained.last().copied(),
                (!now.is_empty()).then_some(now.end.saturating_sub(1)),
            ) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            let covered = next.is_empty() || (next.start >= now.start && next.end <= now.end);
            let maybe_release = releases
                && seen.as_ref().is_some_and(|seen| {
                    let (Some(low), Some(high)) = (low, high) else { return false };
                    let (keep, slack) = keep_policy(tree, rows, self.margins, self.row_keep);
                    let loose = release_bounds(tree, rows, seen, self.row_keep, keep + slack);
                    if low >= loose.0 && high < loose.1 {
                        return false;
                    }
                    if covered && let [row] = retained && header == Some(*row) {
                        let tight = release_bounds(tree, rows, seen, self.row_keep, keep);
                        return !now.is_empty() && (now.start < tight.0 || now.end > tight.1);
                    }
                    true
                });
            let extra = [header, missing.filter(|(list, _)| *list == id).map(|(_, row)| row)];
            let mut extended;
            let extra = if self.host_kept.is_empty() {
                extra.as_slice()
            } else {
                extended = Vec::from(extra);
                extended.extend(self.host_kept.iter().filter(|&&(list, i)| list == id.0 && i < count).map(|&(_, i)| Some(i)));
                extended.as_slice()
            };
            if !maybe_release && covered && extra.iter().flatten().copied().all(|h| now.contains(&h) || retained.binary_search(&h).is_ok()) {
                continue;
            }
            if !maybe_release
                && retained.is_empty()
                && !now.is_empty()
                && !next.is_empty()
                && next.start <= now.end
                && now.start <= next.end
            {
                let range = now.start.min(next.start)..now.end.max(next.end);
                if extra.iter().flatten().copied().all(|h| range.contains(&h)) {
                    asked.push(Asked { id, rows, range, retained: Vec::new() });
                    continue;
                }
            }
            built.clear();
            built.reserve(before);
            let split_at = retained.partition_point(|&row| row < now.start);
            built.extend_from_slice(&retained[..split_at]);
            built.extend(now);
            built.extend_from_slice(&retained[split_at..]);
            if maybe_release {
                if !kept_ready {
                    self.kept_elements_into(&mut kept, spoken);
                    kept_ready = true;
                }
                if let Some(seen) = &seen {
                    release(
                        tree,
                        rows,
                        seen,
                        &mut built,
                        extra,
                        &kept,
                        self.margins,
                        self.row_keep,
                    );
                }
                if built.is_empty() && before != 0 {
                    next = wanted(tree, rows, seen.as_ref(), true, margin, ahead);
                }
            }
            let released = built.len() != before;
            let low = built.partition_point(|&row| row < next.start);
            let high = built.partition_point(|&row| row < next.end);
            let grown = high - low != next.len();
            if grown {
                built.splice(low..high, next.clone());
            }
            for row in extra.iter().flatten().copied() {
                if let Err(at) = built.binary_search(&row) { built.insert(at, row); }
            }
            if !released && !grown && built.len() == before {
                continue;
            }
            let (range, retained) = split_slice(&built, &next);
            asked.push(Asked { id, rows, range, retained });
        }
        self.scratch.asked = asked;
        self.scratch.kept = kept;
        self.scratch.built = built;
    }

    pub fn show<H: TextHost>(
        &mut self,
        session: &mut Session<'_>,
        host: &mut H,
        viewport: Size,
    ) -> Result<()> {
        let before = self.rest(session, viewport);
        if self.host_kept.is_empty() && self.rested == Some(before) && self.is_calm() {
            return Ok(());
        }
        self.rested = None;
        self.keep_targets();
        self.begin_update(session);
        self.show_published(session, host, viewport)?;
        self.announce_update(session);
        if self.rest(session, viewport) == before {
            if self.host_kept.is_empty() { self.rested = Some(before); }
        } else {
            self.passes += 1;
        }
        Ok(())
    }

    pub(super) fn show_again<H: TextHost>(
        &mut self,
        session: &mut Session<'_>,
        host: &mut H,
        viewport: Size,
    ) -> Result<()> {
        self.rested = None;
        self.passes += 1;
        self.begin_update(session);
        self.show_rows(session, host, viewport)?;
        self.announce_update(session);
        Ok(())
    }

    pub(super) fn show_published<H: TextHost>(
        &mut self,
        session: &mut Session<'_>,
        host: &mut H,
        viewport: Size,
    ) -> Result<()> {
        self.show_rows(session, host, viewport)?;
        if self.frames_only || session.has_pending_changes() { return Ok(()); }
        for _ in 0..PUBLISHING_ROUNDS {
            if self.targets.is_empty() {
                break;
            }
            if !session.run_appearance_handlers(self)? && !self.publish(session)? {
                break;
            }
            self.show_rows(session, host, viewport)?;
        }
        Ok(())
    }

    fn has_rows_to_scroll(&self, session: &Session<'_>, viewport: Size) -> bool {
        let Some((scroll, [above, below])) = self.scrolled_sides() else { return false };
        !self.awaits_rows() && self.scratch.asked.iter().all(|asked| {
            let rows = if asked.rows < self.layout.tree.nodes.len() as u32 && self.identity(asked.rows) == asked.id {
                asked.rows
            } else if let Some(&found) = self.lists.iter().find(|&&r| self.identity(r) == asked.id) {
                found
            } else {
                return false;
            };
            let Some(seen) = self.window(rows, viewport).filter(|seen| seen.scroll == Some(scroll) && !seen.across) else { return false };
            let Some((_, built)) = session.lazy_rows(asked.id) else { return false };
            let offsets = &self.layout.tree.rows(rows).offsets;
            let first = offsets.partition_point(|&at| at <= seen.top - above).saturating_sub(1);
            let end = offsets.partition_point(|&at| at < seen.top + seen.length + below).min(self.layout.tree.rows(rows).count());
            self.host_rows(rows).is_none()
                && self.header(rows, &seen).is_none_or(|row| built.contains(&row) || session.retained_rows(asked.id).is_some_and(|kept| kept.contains(&row)))
                && built.start as usize <= first && end <= built.end as usize
        })
    }

    pub(super) fn show_rows<H: TextHost>(
        &mut self,
        session: &mut Session<'_>,
        host: &mut H,
        viewport: Size,
    ) -> Result<()> {
        self.note(session);
        let calm = !self.has_changes()
            && self.revision == session.revision()
            && self.learned == self.revision
            && self.is_calm()
            && self.laid == Some(self.layout_key(viewport))
            && self.layout.tree.held.is_empty()
            && self.layout.parked.is_empty()
            && self.layout.tree.n(self.root()).kind != Kind::HScroll
            && !self.has_unbuilt_reveal();
        if calm {
            self.begin_openings(session, viewport);
            self.ask_into(session, viewport, true);
            if self.scratch.asked.is_empty() {
                self.finish_openings(session, viewport);
                return Ok(());
            }
        }
        let mut held = std::mem::take(&mut self.scratch.held);
        let mut pool = std::mem::take(&mut self.scratch.pin_pool);
        self.fill_pins(viewport, PINNED_ROWS, &self.hidden_pins, &mut held, &mut pool);
        if self.layout.left_places.is_some() && self.pinned.is_empty() {
            self.pinned.extend(held.iter().map(|pin| (pin.scroll, pin.edge, pin.rows.clone())));
        }
        let mut places = std::mem::take(&mut self.scratch.survivor_places);
        let mut starts = std::mem::take(&mut self.scratch.survivor_starts);
        let mut pins = std::mem::take(&mut self.scratch.pins);
        let (moved, moved_places) = session.take_moved_rows();
        let result = (|| -> Result<()> {
            if !calm {
                self.flights.built = false;
                self.movers.updates.restructured = false;
                self.layout.rows_resized = false;
                self.learn(session)?;
                self.note_row_moves(&moved_places);
                self.sync(session)?;
                self.build_revealed(session)?;
                self.hold_hidden_pins(&mut held, &moved);
                self.layout(session, host, viewport)?;
                self.movers.updates.rearranged |= self.movers.updates.restructured || self.layout.rows_resized;
            }
            held.retain_mut(|pin| {
                if self.restore_with(pin, &moved, &mut places, &mut starts) {
                    true
                } else {
                    pin.rows.clear();
                    pool.push(std::mem::take(&mut pin.rows));
                    false
                }
            });
            if !calm {
                self.begin_openings(session, viewport);
            }
            self.layout.set_settles_rows(true);
            let mut releases = !calm && !self.keeps_rows;
            let mut has_asked = calm;
            for round in 0..SETTLING_ROUNDS {
                if !has_asked {
                    self.ask_into(session, viewport, releases);
                    releases = false;
                }
                has_asked = false;
                if round > 0 && self.has_rows_to_scroll(session, viewport) {
                    self.scratch.asked.clear();
                }
                if self.scratch.asked.is_empty() {
                    self.finish_openings(session, viewport);
                    return Ok(());
                }
                let mut batch = std::mem::take(&mut self.scratch.asked);
                let step_result = (|| -> Result<()> {
                    let windows: Vec<_> = batch
                        .iter()
                        .map(|asked| Event::RowsWith(asked.id, asked.range.clone(), &asked.retained))
                        .collect();
                    session.step(&windows)?;
                    self.row_generation = self.row_generation.wrapping_add(1);
                    self.note(session);
                    Ok(())
                })();
                batch.clear();
                self.scratch.asked = batch;
                step_result?;
                self.learn(session)?;
                self.sync_rows(session)?;
                self.build_revealed(session)?;
                self.fill_pins(viewport, 1, &held, &mut pins, &mut pool);
                self.layout(session, host, viewport)?;
                for pin in held.iter_mut().chain(pins.iter_mut()) {
                    self.restore_with(pin, &[], &mut places, &mut starts);
                }
            }
            Err(Error::Limit("row rounds"))
        })();
        self.layout.set_settles_rows(false);
        release_pins(&mut held, &mut pool);
        release_pins(&mut pins, &mut pool);
        self.scratch.held = held;
        self.scratch.pins = pins;
        self.scratch.pin_pool = pool;
        self.scratch.survivor_places = places;
        self.scratch.survivor_starts = starts;
        result
    }
}
