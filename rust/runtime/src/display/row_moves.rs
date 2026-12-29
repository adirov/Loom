use super::{Rgba, View, motion::Tone};
use crate::identity::InstanceId;
use crate::layout::{page::PageLayout, tree::NIL};
use loom_motion::Curve;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(crate) struct RowMoves {
    pub(crate) hosted: Vec<View>,
    fades: bool,
    backdrop: Option<Box<str>>,
    noted: Vec<Noted>,
    queued: Queued,
    leaving: Vec<Leaving>,
    lifts: Vec<Lift>,
    lifted_elements: HashSet<u32>,
    pub(super) watched: Vec<InstanceId>,
    pub(super) ghosts: Vec<(Leaving, f64)>,
    pub(super) dropped: Vec<InstanceId>,
    dropping: Vec<InstanceId>,
    pub(super) cut: Option<u32>,
    color: Option<Rgba>,
    time: f64,
}

#[derive(Default)]
struct Queued {
    coming: Vec<View>,
    leaving: Vec<Leaving>,
    lifted: Vec<View>,
    seconds: f64,
    lasts: f64,
}

struct Lift {
    part: View,
    until: f64,
    comes: bool,
}

struct Noted {
    list: View,
    key: u64,
    place: Option<Place>,
    parts: Vec<(View, [f64; 2])>,
}

#[derive(Clone, Copy)]
pub(super) struct Leaving {
    pub id: InstanceId,
    pub curve: Curve,
    pub place: [f64; 2],
    pub under: Option<View>,
}

struct Place {
    top: f64,
    scroll: u32,
    is_seen: bool,
}

impl RowMoves {
    pub(super) fn leaving(&self, id: u64) -> Option<Leaving> {
        self.leaving.iter().find(|leaving| leaving.id.0 == id).copied()
    }

    pub fn drops(&self, id: u64) -> bool {
        self.dropping.iter().any(|dropped| dropped.0 == id)
    }

    pub(super) fn start_ghosts(&mut self, time: f64) {
        self.dropping = std::mem::take(&mut self.dropped);
        for (mut leaving, start) in self.ghosts.drain(..) {
            leaving.curve.delay = start - time;
            self.watched.retain(|&id| id != leaving.id);
            self.leaving.push(leaving);
        }
    }

    pub(super) fn has_ghosts(&self) -> bool {
        !self.watched.is_empty() || !self.leaving.is_empty()
    }

    pub fn backs_lifted(&self, fill: Tone) -> Tone {
        match self.color.filter(|_| fill.color.is_none_or(|color| color[3] < 1.)) {
            Some(color) => Tone { color: Some(color), ..Tone::NONE },
            None => fill,
        }
    }

    #[inline(always)]
    pub(super) fn is_lifted(&self, e: u32) -> bool {
        if self.lifts.is_empty() {
            false
        } else if !self.lifted_elements.is_empty() {
            self.lifted_elements.contains(&e)
        } else {
            self.lifts.iter().any(|lift| lift.part.element == e)
        }
    }
}

impl PageLayout {
    pub(super) fn clear_row_moves(&mut self) {
        self.raised -= usize::from(self.has_lifts());
        self.row_moves.queued = Queued::default();
        self.row_moves.leaving.clear();
        self.row_moves.lifts.clear();
    }

    pub(crate) fn follow_row_moves(&mut self, fades: bool, backdrop: Option<&str>) -> bool {
        if self.row_moves.backdrop.as_deref() != backdrop {
            self.row_moves.backdrop = backdrop.map(Box::from);
        }
        !std::mem::replace(&mut self.row_moves.fades, fades) && fades
    }

    pub(super) fn groups_moving_row(&self, e: u32) -> bool {
        if !self.native_loops || self.row_moves.backdrop.is_none() { return false }
        let tree = &self.layout.tree;
        let mut parent = tree.n(e).parent;
        while parent != NIL && tree.n(parent).kind.transparent() {
            if tree.is_lazy(parent) { return true }
            parent = tree.n(parent).parent;
        }
        false
    }

    pub(super) fn fades_moved_rows(&self) -> bool {
        self.row_moves.fades
    }

    pub(crate) fn note_row_moves(&mut self, places: &[(InstanceId, u32)]) {
        self.entrances.moved(places);
        self.row_moves.noted.clear();
        if !self.row_moves.fades && self.row_moves.backdrop.is_none() {
            return;
        }
        let use_index = places.len() > 8;
        let list_by_id: Option<HashMap<InstanceId, u32>> = use_index.then(|| {
            let mut map = HashMap::with_capacity(self.lists.len());
            for &list in &self.lists {
                map.entry(self.identity(list)).or_insert(list);
            }
            map
        });
        let mut keys_by_list: HashMap<u32, HashMap<u64, usize>> = HashMap::new();
        let mut stack = Vec::new();
        for &(id, index) in places {
            let Some(list) = list_by_id
                .as_ref()
                .map_or_else(|| self.lists.iter().copied().find(|&list| self.identity(list) == id), |map| map.get(&id).copied())
            else { continue };
            let Some(&key) = self.facts.get(&id).and_then(|known| known.facts.keys.get(index as usize)) else { continue };
            let old = if use_index {
                let index_map = keys_by_list.entry(list).or_insert_with(|| build_key_index(self, list));
                index_map.get(&key).copied()
            } else {
                self.row_index(list, key)
            };
            let Some(old) = old else { continue };
            let row = self.built_row(list, old);
            let place = self.row_place(list, old).map(|place| Place { is_seen: place.is_seen && row.is_some(), ..place });
            let mut parts = Vec::new();
            if let Some(row) = row {
                self.visit_drawn_parts(row, &mut stack, |part| {
                    parts.push((self.view(part), self.still_place(part)));
                });
            }
            let list = self.view(list);
            self.row_moves.noted.push(Noted { list, key, place, parts });
        }
    }

    pub(super) fn queue_row_moves(&mut self, curve: Option<Curve>) -> Vec<u32> {
        let noted = std::mem::take(&mut self.row_moves.noted);
        let Some(curve) = curve else { return Vec::new() };
        let (mut leaving, mut coming, mut lifted) = (Vec::new(), Vec::new(), Vec::new());
        let lifts = self.row_moves.backdrop.as_deref().and_then(|token| self.theme.resolve_color(token)).is_some();
        let use_index = noted.len() > 8;
        let mut keys_by_list: HashMap<u32, HashMap<u64, usize>> = HashMap::new();
        let mut stack = Vec::new();
        for Noted { list, key, place, parts } in noted {
            if !self.has(list) {
                continue;
            }
            let index = if use_index {
                let index_map = keys_by_list.entry(list.element).or_insert_with(|| build_key_index(self, list.element));
                index_map.get(&key).copied()
            } else {
                self.row_index(list.element, key)
            };
            let Some(index) = index else { continue };
            let row = self.built_row(list.element, index);
            if lifts && let Some(row) = row {
                self.visit_drawn_parts(row, &mut stack, |part| lifted.push(self.view(part)));
            }
            let Some(under) = self.layout.tree.host(list.element).filter(|_| self.row_moves.fades && self.row_drag.is_none()) else { continue };
            let (Some(old), Some(new)) = (place, self.row_place(list.element, index)) else { continue };
            if new.scroll != old.scroll || (new.top - old.top).abs() <= 0.001 || new.is_seen == old.is_seen {
                continue;
            }
            if old.is_seen {
                let under = self.view(under);
                leaving.extend(parts.into_iter().map(|(part, place)| (part, Leaving { id: part.id, curve, place, under: Some(under) })));
            } else if let Some(row) = row {
                self.visit_drawn_parts(row, &mut stack, |part| coming.push(self.view(part)));
            }
        }
        let faded: Vec<_> = leaving.iter().map(|(part, _)| *part).chain(coming.iter().copied())
            .filter(|&part| self.has(part)).map(|part| part.element).collect();
        for &part in &faded {
            self.movers.forget(part);
        }
        let queued = &mut self.row_moves.queued;
        queued.coming.extend(coming);
        queued.leaving.extend(leaving.into_iter().map(|(_, leaving)| leaving));
        queued.lifted.extend(lifted);
        (queued.seconds, queued.lasts) = (curve.duration, curve.delay + curve.duration);
        faded
    }

    pub(super) fn start_row_moves(&mut self, time: f64) -> (Vec<u32>, f64) {
        if self.row_moves.time != time {
            self.row_moves.time = time;
            self.row_moves.leaving.clear();
        }
        let settled = !self.row_moves.lifts.is_empty();
        if !settled && self.row_moves.queued.lasts == 0. {
            return (Vec::new(), 0.);
        }
        let Queued { coming, leaving, lifted, seconds, lasts } = std::mem::take(&mut self.row_moves.queued);
        if !leaving.is_empty() {
            self.row_moves.leaving = leaving;
        }
        let mut lifts = std::mem::take(&mut self.row_moves.lifts);
        let lifted_set: Option<HashSet<(u32, InstanceId)>> = (lifted.len() > 8 && !lifts.is_empty())
            .then(|| lifted.iter().map(|part| (part.element, part.id)).collect());
        let over: Vec<_> = lifts
            .extract_if(.., |lift| {
                lift.until <= time
                    || !self.has(lift.part)
                    || lifted_set
                        .as_ref()
                        .map_or_else(|| lifted.contains(&lift.part), |set| set.contains(&(lift.part.element, lift.part.id)))
            })
            .collect();
        let use_sets = lifted.len() > 8;
        let coming_set: Option<HashSet<(u32, InstanceId)>> =
            (use_sets && coming.len() > 8).then(|| coming.iter().map(|part| (part.element, part.id)).collect());
        let over_comes: Option<HashSet<(u32, InstanceId)>> = (use_sets && over.len() > 8)
            .then(|| over.iter().filter(|lift| lift.comes).map(|lift| (lift.part.element, lift.part.id)).collect());
        for &part in &lifted {
            let key = (part.element, part.id);
            let in_coming = coming_set
                .as_ref()
                .map_or_else(|| coming.contains(&part), |set| set.contains(&key));
            let was_coming = in_coming
                || over_comes.as_ref().map_or_else(
                    || over.iter().any(|lift| lift.part == part && lift.comes),
                    |set| set.contains(&key),
                );
            lifts.push(Lift { part, until: time + lasts, comes: was_coming });
        }
        self.raised += usize::from(!lifts.is_empty());
        self.raised -= usize::from(settled);
        self.row_moves.lifted_elements.clear();
        if lifts.len() > 8 {
            self.row_moves.lifted_elements.extend(lifts.iter().map(|lift| lift.part.element));
        }
        self.row_moves.lifts = lifts;
        let changed = over.into_iter().map(|lift| lift.part).chain(lifted);
        for part in changed.filter(|&part| self.has(part)).collect::<Vec<_>>() {
            self.repaint(part.element);
            self.layout.tree.forget_reach(part.element);
        }
        self.row_moves.color = if self.row_moves.lifts.is_empty() {
            None
        } else {
            self.row_moves.backdrop.as_deref().and_then(|token| self.theme.resolve_color(token))
        };
        (coming.into_iter().filter(|&part| self.has(part)).map(|part| part.element).collect(), seconds)
    }

    #[inline(always)]
    pub(super) fn is_lifted(&self, e: u32) -> bool {
        self.row_moves.is_lifted(e)
    }

    pub(super) fn has_lifts(&self) -> bool {
        !self.row_moves.lifts.is_empty()
    }

    pub(super) fn lifts_child(&self, e: u32) -> bool {
        self.row_moves.lifts.iter().any(|lift| self.has(lift.part) && self.layout.tree.host(lift.part.element) == Some(e))
    }

    pub(super) fn lifted_backdrop(&self, e: u32, opacity: f64) -> Option<Rgba> {
        self.row_moves.color.filter(|_| opacity < 1. && self.row_moves.lifts.iter().any(|lift| lift.comes && lift.part.element == e))
    }

    fn row_index(&self, list: u32, key: u64) -> Option<usize> {
        self.keys.get(&list)?.1.iter().position(|&known| known == key)
    }
}

fn build_key_index(page: &PageLayout, list: u32) -> HashMap<u64, usize> {
    let Some((_, keys)) = page.keys.get(&list) else {
        return HashMap::new();
    };
    let mut map = HashMap::with_capacity(keys.len());
    for (pos, &key) in keys.iter().enumerate() {
        map.entry(key).or_insert(pos);
    }
    map
}

impl PageLayout {

    fn built_row(&self, list: u32, index: usize) -> Option<u32> {
        let tree = &self.layout.tree;
        tree.children(list).iter().copied().find(|&row| tree.n(row).row as usize == index)
    }

    fn visit_drawn_parts(&self, row: u32, rest: &mut Vec<u32>, mut visit: impl FnMut(u32)) {
        let tree = &self.layout.tree;
        rest.clear();
        rest.push(row);
        while let Some(e) = rest.pop() {
            if tree.n(e).kind.transparent() {
                rest.extend(tree.children(e).iter().rev());
            } else {
                visit(e);
            }
        }
    }

    fn row_place(&self, list: u32, index: usize) -> Option<Place> {
        let (top, height, length, scroll) = self.row_on_screen(list, index)?;
        Some(Place { top, scroll, is_seen: top < length && top + height > 0. })
    }

    pub(super) fn is_part_of(&self, mut e: u32, parts: &[u32]) -> bool {
        while e != NIL {
            if parts.contains(&e) {
                return true;
            }
            e = self.layout.tree.n(e).parent;
        }
        false
    }
}
