use crate::element_transition::sink_target;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone)]
pub struct Followers {
    order: Arc<[u64]>,
    start: usize,
}

impl Followers {
    pub fn from(order: Arc<[u64]>, start: usize) -> Self {
        Self { start: start.min(order.len()), order }
    }

    fn remaining(&self) -> &[u64] {
        &self.order[self.start..]
    }
}

pub struct Leaving {
    pub element: u64,
    pub followers: Followers,
    pub moved: bool,
    pub lifted: Vec<u64>,
}

pub struct Restack<'a> {
    pub drawn: Arc<[u64]>,
    pub surviving: &'a [u64],
    pub former: &'a [u64],
}

impl Restack<'_> {
    pub fn apply<'a>(
        &self,
        moved: impl IntoIterator<Item = (&'a mut Leaving, Option<&'a str>)>,
        owner: impl Fn(u64) -> Option<&'a str>,
        depth: impl Fn(u64) -> f64,
    ) {
        let shown: HashSet<_> = self.drawn.iter().copied().collect();
        let stays: Vec<_> = self.surviving.iter().copied().filter(|id| shown.contains(id)).collect();
        let mut places = HashMap::new();
        for (i, id) in stays.iter().enumerate() {
            places.entry(*id).or_insert(i);
        }
        let mut next = stays.len();
        for id in self.former.iter().rev() {
            next = *places.entry(*id).or_insert(next);
        }
        let mut depths: Option<Vec<(f64, usize)>> = None;
        for (ghost, prefix) in moved {
            let own = places.get(&ghost.element).copied();
            let at = prefix.and_then(|p| sink_target(own.unwrap_or(stays.len()), p, stays.iter().map(|id| owner(*id))));
            if let Some(place) = at.or_else(|| own.is_none().then_some(stays.len())) {
                let key = (depth(ghost.element), place);
                let keys = depths.get_or_insert_with(|| {
                    self.drawn.iter().map(|id| (depth(*id), places.get(id).copied().unwrap_or(0))).collect()
                });
                let at = keys.iter().position(|&item| item >= key);
                ghost.followers = Followers::from(self.drawn.clone(), at.unwrap_or(self.drawn.len()));
                ghost.moved = true;
            }
        }
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct ExitOrder {
    pub before: HashMap<u64, Vec<u64>>,
    pub last: Vec<u64>,
    pub lifted: HashSet<u64>,
}

impl ExitOrder {
    pub fn arrange(drawn: &[u64], leaving: &[Leaving], depth: impl Fn(u64) -> f64) -> Self {
        let mut result = Self::default();
        if leaving.is_empty() {
            return result;
        }
        let present: HashSet<_> = drawn.iter().copied().collect();
        let mut ghosts: Vec<_> = leaving.iter().filter(|g| !g.moved).collect();
        ghosts.sort_by_key(|g| g.followers.start);
        let mut next = HashMap::<u64, Option<u64>>::new();
        let follower = |g: &Leaving, next: &HashMap<u64, Option<u64>>| {
            g.followers.remaining().iter().copied().find(|id| present.contains(id) || next.contains_key(id))
        };
        for ghost in ghosts.iter().rev() {
            let target = follower(ghost, &next).and_then(|id| next.get(&id).copied().unwrap_or(Some(id)));
            next.insert(ghost.element, target);
        }
        let mut below = HashMap::<u64, Vec<u64>>::new();
        let mut above = Vec::new();
        for ghost in leaving {
            result.lifted.extend(ghost.lifted.iter().copied());
            if ghost.moved {
                if let Some(id) = follower(ghost, &next) {
                    below.entry(id).or_default().push(ghost.element);
                } else {
                    above.push(ghost.element);
                }
            }
        }
        for ghost in ghosts {
            let elements = match next.get(&ghost.element).copied().flatten() {
                Some(id) => result.before.entry(id).or_default(),
                None => &mut result.last,
            };
            if let Some(moved) = below.remove(&ghost.element) {
                elements.extend(moved)
            }
            elements.push(ghost.element);
        }
        for (id, moved) in below {
            let group = result.before.entry(id).or_default();
            group.extend(moved);
            sort(group, &depth);
        }
        if !above.is_empty() {
            result.last.extend(above);
            sort(&mut result.last, &depth);
        }
        result
    }
}

fn sort(group: &mut [u64], depth: &impl Fn(u64) -> f64) {
    let level = |id| {
        let z = depth(id);
        if z.is_nan() || z == 0. { 0. } else { z }
    };
    group.sort_by(|a, b| level(*a).total_cmp(&level(*b)));
}
