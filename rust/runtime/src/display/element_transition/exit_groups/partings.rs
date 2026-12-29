use super::{Followers, NIL, PageLayout, Side, Size, TRAIL, sides};
use crate::{hashing::Map, layout::style::flag};
use std::{ops::Range, sync::Arc};

const LIMIT: usize = 4096;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::display) enum WayOut {
    Inner,
    None,
    Own,
    Timed,
}

#[derive(Clone, Copy)]
struct Child {
    element: u32,
    id: u64,
    depth: f64,
    is_view: bool,
    shown: bool,
}

#[derive(Default)]
pub(crate) struct Partings {
    is_watched: bool,
    links: bool,
    overflows: bool,
    ways: Map<u64, WayOut>,
    former: Map<u64, Range<usize>>,
    children: Vec<Child>,
    shown_rows: Vec<(u64, Range<u32>)>,
    sinks: Vec<Sinking>,
}

struct Sinking {
    id: u64,
    host: (u32, u64),
    prefix: Box<str>,
}

struct Order {
    views: Vec<(u32, u64)>,
    gone: Map<u64, (usize, (f64, usize))>,
    rank: usize,
}

#[derive(Default)]
pub(super) struct Orders {
    orders: Map<u64, Order>,
    after: Map<(u64, usize), Followers>,
    relinked: Map<u64, (Followers, Followers)>,
}

#[derive(Default)]
pub(super) struct Beyond {
    next: Map<(u32, Option<u32>), Option<u32>>,
    units: Vec<Child>,
    later: Vec<u32>,
}

impl PageLayout {
    pub(crate) fn keep_former_children(&mut self, e: u32) {
        let id = self.identity(e).0;
        if self.partings.former.len() == LIMIT {
            self.partings.overflows = true;
        } else if !self.partings.former.contains_key(&id) {
            let mut children = std::mem::take(&mut self.partings.children);
            let start = children.len();
            let shown = self.partings.shown_rows.iter().find(|(list, _)| *list == id).map(|(_, rows)| rows);
            children.extend(self.layout.tree.children(e).iter().map(|&element| {
                let mut child = Child::of(self, element);
                child.shown &= shown.is_none_or(|rows| rows.contains(&self.layout.tree.n(element).row));
                child
            }));
            self.partings.former.insert(id, start..children.len());
            self.partings.children = children;
        }
    }

    pub(crate) fn finish_partings(&mut self, is_watched: bool, links: bool, viewport: Size) {
        let mut shown = std::mem::take(&mut self.partings.shown_rows);
        shown.clear();
        if is_watched && self.has_exit_styles() {
            self.note_shown_rows(viewport, &mut shown);
        }
        self.partings.drawn(is_watched, links);
        self.partings.shown_rows = shown;
    }

    pub(crate) fn note_way_out(&mut self, e: u32) {
        if self.partings.ways.len() == LIMIT {
            self.partings.overflows = true;
            return;
        }
        let way = if self.partings.links { self.way_out(e) } else { WayOut::None };
        self.partings.ways.insert(self.identity(e).0, way);
        self.partings.sinks.extend(self.sinking(e));
        if self.layout.tree.n(e).kind.transparent() && !self.layout.tree.children(e).is_empty() {
            self.keep_former_children(e);
        }
    }

    fn sinking(&self, e: u32) -> Option<Sinking> {
        if !self.entrances.names_views() {
            return None;
        }
        let tree = &self.layout.tree;
        let mut owner = e;
        let exit = loop {
            if let Some(exit) = self.entrances.styles.get(&owner).and_then(|style| sides(style).1) {
                break exit;
            }
            owner = tree.n(owner).parent;
            if owner == NIL || self.present(owner, self.identity(owner).0) {
                return None;
            }
        };
        let side = Side::read(exit, crate::number::parse_double);
        let host = tree.host(e).filter(|_| side.sinks && !side.immediate)?;
        let name = self.entrances.name_of(owner);
        let prefix = name.rfind(['_', '-']).map_or(name, |cut| &name[..cut]).into();
        Some(Sinking { id: self.identity(e).0, host: (host, self.identity(host).0), prefix })
    }

    fn leaves(&self, id: u64) -> bool {
        match self.partings.ways.get(&id) {
            Some(WayOut::Own) => true,
            Some(WayOut::Timed) => self.entrances.running > 0. || self.structural_animation > 0.,
            _ => false,
        }
    }
}

impl Partings {
    pub fn is_watched(&self) -> bool {
        self.is_watched
    }

    pub fn sinks(&self) -> bool {
        !self.sinks.is_empty()
    }

    pub fn showed(&self, parent: u64, child: u64) -> bool {
        let former = self.former.get(&parent).map(|range| &self.children[range.clone()]);
        former.is_none_or(|children| children.iter().all(|former| former.id != child || former.shown))
    }

    fn drawn(&mut self, is_watched: bool, links: bool) {
        (self.is_watched, self.links) = (is_watched, links);
        self.overflows = false;
        self.ways.clear();
        self.former.clear();
        self.children.clear();
        self.sinks.clear();
    }
}

impl Child {
    fn of(page: &PageLayout, element: u32) -> Self {
        Self {
            element,
            id: page.identity(element).0,
            depth: page.paints[element as usize].depth + 0.,
            shown: !page.layout.tree.style(element).has(flag::HIDDEN),
            is_view: !page.layout.tree.n(element).kind.transparent(),
        }
    }
}

fn gather(page: &PageLayout, parent: u32, units: &mut Vec<Child>) {
    for &e in page.layout.tree.children(parent) {
        let child = Child::of(page, e);
        if page.layout.tree.style(e).has(flag::HIDDEN) {
            continue;
        }
        if child.is_view || child.depth != 0. {
            units.push(child);
        } else {
            gather(page, e, units);
        }
    }
}

pub(super) fn sunk(page: &PageLayout, sunk: &mut Vec<(u64, Followers, f64)>) {
    let mut stacks = Map::<u64, Stack>::default();
    for sinking in &page.partings.sinks {
        if page.partings.overflows || !page.present(sinking.host.0, sinking.host.1) {
            continue;
        }
        let stack = stacks.entry(sinking.host.1).or_insert_with(|| Stack::of(page, sinking.host));
        sunk.extend(stack.under(page, sinking).map(|(views, depth)| (sinking.id, views, depth)));
    }
}

fn drawn(page: &PageLayout, parent: u32, is_sorted: bool, views: &mut Vec<Child>) {
    let mut units = Vec::new();
    gather(page, parent, &mut units);
    if is_sorted {
        units.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    }
    for unit in units {
        if unit.is_view {
            views.push(unit);
        } else {
            drawn(page, unit.element, is_sorted, views);
        }
    }
}

pub(super) fn above(page: &PageLayout, parent: u32, depth: f64) -> Followers {
    let mut views = Vec::new();
    drawn(page, parent, true, &mut views);
    views.iter().filter(|view| view.depth > depth).take(TRAIL).map(|view| (view.element, view.id)).collect()
}

fn drawn_before(page: &PageLayout, parent: (u32, u64), views: &mut Vec<Child>) {
    let mut units = Vec::new();
    gather_former(page, parent, &mut units);
    for unit in units {
        let is_group = !unit.is_view && unit.depth != 0.;
        views.push(unit);
        if is_group {
            drawn_before(page, (unit.element, unit.id), views);
        }
    }
}

struct Stack {
    stays: Vec<Child>,
    former: Vec<Child>,
    order: Vec<Child>,
    places: Map<u64, usize>,
}

impl Stack {
    fn of(page: &PageLayout, host: (u32, u64)) -> Self {
        let (mut stays, mut former, mut order) = (Vec::new(), Vec::new(), Vec::new());
        drawn(page, host.0, false, &mut stays);
        drawn(page, host.0, true, &mut order);
        drawn_before(page, host, &mut former);
        let mut places: Map<u64, usize> = stays.iter().enumerate().map(|(at, view)| (view.id, at)).collect();
        let mut next = stays.len();
        for unit in former.iter().rev() {
            next = *places.entry(unit.id).or_insert(next);
        }
        Self { stays, former, order, places }
    }

    fn under(&self, page: &PageLayout, sinking: &Sinking) -> Option<(Followers, f64)> {
        let own = self.places.get(&sinking.id).copied().unwrap_or(self.stays.len());
        let target = self.stays[..own].iter().position(|view| page.entrances.name_of(view.element).starts_with(&*sinking.prefix) && !page.effects.cuts(view.element))?;
        let depth = self.former.iter().find(|unit| unit.id == sinking.id).map_or(0., |unit| unit.depth);
        let place = |view: &Child| (view.depth, self.places.get(&view.id).copied().unwrap_or(0));
        let from = self.order.iter().position(|view| place(view) >= (depth, target)).unwrap_or(self.order.len());
        let views = self.order[from..].iter().take(TRAIL).map(|view| (view.element, view.id)).collect();
        Some((views, depth))
    }
}

fn gather_former(page: &PageLayout, (parent, id): (u32, u64), units: &mut Vec<Child>) {
    let partings = &page.partings;
    let mut visit = |child: Child| {
        let is_here = page.present(child.element, child.id);
        let child = if is_here { Child::of(page, child.element) } else { child };
        if !child.shown {
            return;
        }
        if child.is_view || child.depth != 0. || !is_here {
            units.push(child);
        }
        if !child.is_view && child.depth == 0. {
            gather_former(page, (child.element, child.id), units);
        }
    };
    if let Some(former) = partings.former.get(&id) {
        partings.children[former.clone()].iter().copied().for_each(&mut visit);
    } else if page.present(parent, id) {
        page.layout.tree.children(parent).iter().map(|&e| Child::of(page, e)).for_each(&mut visit);
    }
}

impl Order {
    fn of(page: &PageLayout, host: (u32, u64)) -> Self {
        let mut order = Self { views: Vec::new(), gone: Map::default(), rank: 0 };
        order.add(page, host);
        order
    }

    fn add(&mut self, page: &PageLayout, parent: (u32, u64)) {
        let mut units = Vec::new();
        gather_former(page, parent, &mut units);
        units.sort_by(|a, b| a.depth.total_cmp(&b.depth));
        for unit in units {
            if !page.present(unit.element, unit.id) {
                self.gone.insert(unit.id, (self.views.len(), (unit.depth, self.rank)));
            } else if unit.is_view {
                self.views.push((unit.element, unit.id));
            }
            self.rank += usize::from(unit.is_view);
            if !unit.is_view && unit.depth != 0. {
                self.add(page, (unit.element, unit.id));
            }
        }
    }
}

impl Orders {
    pub(super) fn after(&mut self, page: &PageLayout, id: u64, host: (u32, u64)) -> Option<(Followers, (f64, usize))> {
        if page.partings.overflows || !page.present(host.0, host.1) {
            return None;
        }
        let order = self.orders.entry(host.1).or_insert_with(|| Order::of(page, host));
        let &(at, rank) = order.gone.get(&id)?;
        let after = self.after.entry((host.1, at));
        Some((after.or_insert_with(|| order.views[at..].iter().take(TRAIL).copied().collect()).clone(), rank))
    }

    pub(super) fn relinked(&mut self, page: &PageLayout, views: &Followers, host: (u32, u64), sunk: &[(u64, Followers, f64)]) -> Followers {
        if views.iter().all(|&(element, id)| page.present(element, id)) {
            return views.clone();
        }
        if let Some((_, next)) = self.relinked.get(&host.1).filter(|(old, _)| Arc::ptr_eq(old, views)) {
            return next.clone();
        }
        let mut next = Vec::new();
        for &(element, id) in views.iter() {
            if page.present(element, id) {
                next.push((element, id));
            } else if page.leaves(id)
                && !sunk.iter().any(|sunk| sunk.0 == id)
                && let Some((after, _)) = self.after(page, id, host)
            {
                next.extend_from_slice(&after);
                break;
            }
        }
        next.truncate(TRAIL);
        let next = Followers::from(next);
        self.relinked.insert(host.1, (views.clone(), next.clone()));
        next
    }
}

impl Beyond {
    pub(super) fn clear(&mut self) {
        self.next.clear();
    }

    pub(super) fn first(&mut self, page: &PageLayout, host: u32, clip: Option<u32>, first: impl Fn(u32) -> Option<u32>) -> Option<u32> {
        let tree = &page.layout.tree;
        let mut inner = host;
        while Some(inner) != clip {
            let mut outer = tree.n(inner).parent;
            while outer != NIL && tree.n(outer).kind.transparent() && page.paints[outer as usize].depth == 0. && tree.n(outer).parent != NIL {
                outer = tree.n(outer).parent;
            }
            if outer == NIL {
                break;
            }
            if !self.next.contains_key(&(inner, clip)) {
                self.units.clear();
                gather(page, outer, &mut self.units);
                self.units.sort_by(|a, b| a.depth.total_cmp(&b.depth));
                self.later.clear();
                for unit in self.units.iter().rev() {
                    let own = first(unit.element);
                    while let (Some(own), Some(&later)) = (own, self.later.last())
                        && later < own
                    {
                        self.later.pop();
                    }
                    self.next.insert((unit.element, clip), self.later.last().copied());
                    self.later.extend(own);
                }
                self.next.entry((inner, clip)).or_insert(None);
            }
            if let Some(&Some(at)) = self.next.get(&(inner, clip)) {
                return Some(at);
            }
            inner = outer;
        }
        None
    }
}
