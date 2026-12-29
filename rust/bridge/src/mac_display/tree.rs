use super::Node;
use loom_runtime::display::Affine;
use loom_runtime::hashing::{Map, Set};

pub(super) type Key = (u64, u32, u32);
pub(super) type Place = (Key, Option<usize>);

#[derive(Default)]
pub(super) struct Ordinals {
    slots: Vec<(u64, u32, u32, u32)>,
    round: u32,
    count: usize,
}

impl Ordinals {
    pub(super) fn begin(&mut self) {
        self.count = 0;
        self.round = self.round.wrapping_add(1);
        if self.round == 0 || self.slots.len() > 8192 {
            (self.slots, self.round) = (Vec::new(), 1);
        }
    }

    pub(super) fn next(&mut self, identity: u64, kind: u32) -> u32 {
        if self.count * 2 >= self.slots.len() {
            let grown = vec![(0, 0, 0, 0); (self.slots.len() * 2).max(256)];
            for (identity, kind, next, round) in std::mem::replace(&mut self.slots, grown) {
                if round == self.round {
                    let at = self.slot(identity, kind);
                    self.slots[at] = (identity, kind, next, round);
                }
            }
        }
        let at = self.slot(identity, kind);
        let slot = &mut self.slots[at];
        if slot.3 != self.round {
            *slot = (identity, kind, 0, self.round);
            self.count += 1;
        }
        slot.2 += 1;
        slot.2 - 1
    }

    fn slot(&self, identity: u64, kind: u32) -> usize {
        let mask = self.slots.len() - 1;
        let hash = (identity.rotate_left(7) ^ u64::from(kind)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut at = (hash >> 32) as usize & mask;
        while self.slots[at].3 == self.round && (self.slots[at].0, self.slots[at].1) != (identity, kind) {
            at = (at + 1) & mask;
        }
        at
    }
}

#[derive(Default)]
pub(super) struct Tree {
    pub(super) viewport_effects: bool,
    pub(super) nodes: Vec<(u64, Node)>,
    pub(super) places: Vec<Place>,
    pub(super) underlays: Set<(u64, u64)>,
    pub(super) exits: Vec<(u64, u32, u32, Affine)>,
    pub(super) matched: Vec<(u64, u64, u32)>,
    pub(super) entered: Vec<(u64, loom_motion::element_transition::Pose)>,
    pub(super) left: Vec<super::leaving::Left>,
    pub(super) labels: Vec<String>,
    pub(super) child_lists: Vec<Vec<u64>>,
    pub(super) stop_lists: Vec<Vec<[f64; 5]>>,
    pub(super) operand_lists: Vec<Vec<f64>>,
}

impl Tree {
    pub(super) fn take_children(&mut self) -> Vec<u64> {
        self.child_lists.pop().unwrap_or_default()
    }

    pub(super) fn take_stops(&mut self) -> Vec<[f64; 5]> {
        self.stop_lists.pop().unwrap_or_default()
    }

    pub(super) fn take_operands(&mut self) -> Vec<f64> {
        self.operand_lists.pop().unwrap_or_default()
    }

    pub(super) fn push_child(&mut self, parent: usize, id: u64) -> Option<()> {
        let owner = &mut self.nodes.get_mut(parent)?.1;
        if owner.children.capacity() == 0
            && let Some(buf) = self.child_lists.pop()
        {
            owner.children = buf;
        }
        owner.children.push(id);
        Some(())
    }
    pub(super) fn root(&self, index: usize) -> Place {
        let key = (u64::MAX, u32::MAX, index as u32);
        (key, self.places.get(index).is_some_and(|place| place.0 == key).then_some(index))
    }

    #[inline(always)]
    pub(super) fn add(&mut self, id: u64, node: Node, place: Place) {
        if self.nodes.len() == self.nodes.capacity() && self.nodes.len() >= 256 {
            self.nodes.reserve_exact(self.nodes.len() / 4);
        }
        if self.places.len() == self.places.capacity() && self.places.len() >= 256 {
            self.places.reserve_exact(self.places.len() / 4);
        }
        self.places.push(place);
        self.nodes.push((id, node));
    }

    pub(super) fn protected(&self, at: usize) -> bool {
        let ((_, kind, _), _) = self.places[at];
        kind & super::PROTECTED != 0
    }

    pub(super) fn before(&self, next: &Self, at: usize) -> Option<&Node> {
        Some(&self.nodes.get(next.places.get(at)?.1?)?.1)
    }

    pub(super) fn find(&self, key: Key, near: usize, all: &mut Map<Key, usize>) -> Option<usize> {
        let start = near.saturating_sub(1);
        let mut close = self.places.iter().enumerate().skip(start).take(3);
        if let Some((at, _)) = close.find(|(_, place)| place.0 == key) {
            return Some(at);
        }
        if all.is_empty() {
            all.extend(self.places.iter().enumerate().map(|(at, place)| (place.0, at)));
        }
        all.get(&key).copied()
    }

    pub(super) fn emptied(mut self) -> Self {
        self.labels.clear();
        self.child_lists.clear();
        self.stop_lists.clear();
        self.operand_lists.clear();
        for (_, node) in self.nodes.iter_mut().rev() {
            if node.style.kind == 9 && (1..=256).contains(&node.name.capacity()) && self.labels.len() < 256 {
                let mut name = std::mem::take(&mut node.name);
                name.clear();
                self.labels.push(name);
            }
            if (1..=4096).contains(&node.children.capacity()) && self.child_lists.len() < 512 {
                let mut children = std::mem::take(&mut node.children);
                children.clear();
                self.child_lists.push(children);
            }
            if (1..=64).contains(&node.stops.capacity()) && self.stop_lists.len() < 256 {
                let mut stops = std::mem::take(&mut node.stops);
                stops.clear();
                self.stop_lists.push(stops);
            }
            if (1..=256).contains(&node.operands.capacity()) && self.operand_lists.len() < 256 {
                let mut operands = std::mem::take(&mut node.operands);
                operands.clear();
                self.operand_lists.push(operands);
            }
        }
        self.nodes.clear();
        self.places.clear();
        self.underlays.clear();
        self.exits.clear();
        self.matched.clear();
        self.entered.clear();
        self.left.clear();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Presenter, card_tests::config};
    use super::*;

    fn tree(keys: &[Key]) -> Tree {
        let mut tree = Tree::default();
        for (id, key) in keys.iter().enumerate() {
            tree.add(id as u64, Node::default(), (*key, None));
        }
        tree
    }

    #[test]
    fn ordinals_count_like_a_map() {
        let (mut counts, mut seed) = (Ordinals::default(), 9u64);
        for round in 0..40 {
            counts.begin();
            let mut expected = Map::<(u64, u32), u32>::default();
            for _ in 0..round * 40 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let (identity, kind) = ((seed >> 33) % 700, (seed >> 50) as u32 % 3);
                let next = expected.entry((identity, kind)).or_insert(0);
                assert_eq!(counts.next(identity, kind), *next);
                *next += 1;
            }
        }
    }

    #[test]
    fn a_layer_is_found_wherever_it_moved() {
        let mut seed = 5u64;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % below
        };
        for _ in 0..300 {
            let old: Vec<Key> = (0..random(40)).map(|at| (at as u64 / 3, 9, at as u32 % 3)).collect();
            let mut new = old.clone();
            for _ in 0..random(4) {
                let at = random(new.len() + 1);
                if random(2) == 0 && at < new.len() {
                    let key = new.remove(at);
                    new.insert(random(new.len() + 1), key);
                } else {
                    new.insert(at, (100 + random(50) as u64, 4, 0));
                }
            }
            let known = tree(&old);
            let (mut near, mut all) = (1, Map::default());
            for key in new {
                let found = known.find(key, near, &mut all);
                assert_eq!(found, old.iter().position(|other| *other == key));
                near = found.map_or(near, |at| at + 1);
            }
        }
    }

    #[test]
    fn layers_in_the_same_order_need_no_table() {
        let keys: Vec<Key> = (0..50).map(|at| (at, 9, 0)).collect();
        let (old, mut all) = (tree(&keys), Map::default());
        for (at, key) in keys.iter().enumerate() {
            assert_eq!(old.find(*key, at, &mut all), Some(at));
        }
        assert_eq!(all.capacity(), 0);
        assert_eq!(old.find((50, 9, 0), 50, &mut all), None);
        assert_eq!(all.len(), keys.len());
    }

    #[test]
    fn the_root_has_a_past_only_after_the_first_frame() {
        let known = tree(&[(u64::MAX, u32::MAX, 0), (u64::MAX, u32::MAX, 1), (1, 9, 0)]);
        assert_eq!(Tree::default().root(0).1, None);
        assert_eq!([0, 1, 2].map(|index| known.root(index).1), [Some(0), Some(1), None]);
        assert_eq!(known.emptied().root(0).1, None);
    }

    #[test]
    fn every_layer_of_the_next_frame_knows_its_last_place() {
        let hex = include_str!("../../../runtime/tests/fixtures/uneven-cards.txt").trim();
        let digits = (0..hex.len()).step_by(2);
        let page: Vec<u8> = digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let id = crate::page::open(Some(&page), 2, Some(&config())).id;
        let mut presenter = Presenter::default();
        for frame in 0..3 {
            let next = crate::with_page_snapshot(id, |s| presenter.collect(s, 2., &mut None)).flatten();
            let next = next.unwrap_or_else(|| panic!("{}", presenter.reason));
            let kinds: Vec<u32> = next.nodes.iter().map(|(_, node)| node.style.kind).collect();
            assert_eq!(kinds, [0, 0, 0, 1, 4, 15, 15, 4, 4, 15]);
            for ((id, _), place) in next.nodes.iter().zip(&next.places) {
                let before = presenter.previous.nodes.iter().position(|old| old.0 == *id);
                assert_eq!((place.1, before.is_some()), (before, frame > 0));
            }
            presenter.previous = next;
        }
        assert!(crate::free(id));
    }
}
