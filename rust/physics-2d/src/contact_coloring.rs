use std::ops::Range;

use crate::admission::{MAX_CONTACTS, MAX_GEOMETRY_ROWS};
use crate::blocks::Blocks;
use crate::lanes::LANES;
use crate::physics_buffer::PhysicsBuffer;
use crate::physics_world::{IslandState, PhysicsContact, body_flags, contact_flags};

pub const OVERFLOW: usize = 24;
const SHARED: usize = 20;
const MOST_POINTS: usize = 2;
const KEYS: usize = (OVERFLOW + 1) * MOST_POINTS;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub bundles: usize,
    pub points: usize,
    pub apart: bool,
}

#[derive(Debug)]
pub struct ContactColoring {
    slots: Vec<i32>,
    taken: Vec<u32>,
    counts: [u32; KEYS],
    starts: [u32; KEYS + 1],
    spans: Vec<u32>,
}

impl Default for ContactColoring {
    fn default() -> Self {
        Self { slots: Vec::new(), taken: Vec::new(), counts: [0; KEYS], starts: [0; KEYS + 1], spans: Vec::new() }
    }
}

impl ContactColoring {
    pub fn bytes(&self) -> usize {
        (self.slots.capacity() + self.taken.capacity() + self.counts.len() + self.starts.len() + self.spans.capacity())
            * 4
    }

    pub fn len(&self) -> usize {
        self.spans.len()
    }

    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    pub fn slots(&self) -> &[i32] {
        &self.slots
    }

    fn begin(&mut self, bodies: usize) {
        self.taken.clear();
        self.taken.resize(bodies, 0);
        self.counts.fill(0);
    }

    #[inline]
    fn pick(&mut self, a: usize, b: usize, dynamic_a: bool, dynamic_b: bool) -> usize {
        if dynamic_a && dynamic_b {
            let free = !(self.taken[a] | self.taken[b]) & ((1 << SHARED) - 1);
            if free == 0 {
                return OVERFLOW;
            }
            let color = free.trailing_zeros();
            self.taken[a] |= 1 << color;
            self.taken[b] |= 1 << color;
            return color as usize;
        }
        if !dynamic_a && !dynamic_b {
            return OVERFLOW;
        }
        let body = if dynamic_a { a } else { b };
        let free = !self.taken[body] & ((1 << OVERFLOW) - 2);
        if free == 0 {
            return OVERFLOW;
        }
        let color = free.trailing_zeros();
        self.taken[body] |= 1 << color;
        color as usize
    }

    fn lay_out(&mut self) -> (usize, usize) {
        self.spans.clear();
        let mut points = 0;
        let tails = self.counts;
        for (key, count) in self.counts.iter_mut().enumerate() {
            self.starts[key] = self.spans.len() as u32;
            let each = key % MOST_POINTS + 1;
            let n = *count as usize;
            let bundles = if key / MOST_POINTS == OVERFLOW { n } else { n.div_ceil(LANES) };
            for _ in 0..bundles {
                self.spans.push((points << 3 | each) as u32);
                points += each;
            }
            *count = 0;
        }
        self.starts[KEYS] = self.spans.len() as u32;
        self.slots.resize(self.spans.len() * LANES, -1);
        for (key, &count) in tails.iter().enumerate() {
            let n = count as usize;
            if n == 0 {
                continue;
            }
            let first = self.starts[key] as usize;
            let end = self.starts[key + 1] as usize;
            if key / MOST_POINTS == OVERFLOW {
                for bundle in first..end {
                    let base = bundle * LANES;
                    self.slots[base + 1..base + LANES].fill(-1);
                }
            } else {
                let rem = n % LANES;
                if rem != 0 {
                    self.slots[(end - 1) * LANES + rem..end * LANES].fill(-1);
                }
            }
        }
        (self.spans.len(), points)
    }

    fn place(&mut self, contact: i32, key: usize) {
        let Some(count) = self.counts.get_mut(key) else { return };
        let n = *count as usize;
        let first = self.starts[key] as usize;
        *count += 1;
        let index = if key / MOST_POINTS == OVERFLOW { (first + n) * LANES } else { first * LANES + n };
        if let Some(slot) = self.slots.get_mut(index) {
            *slot = contact;
        }
    }

    #[inline]
    pub fn span(&self, bundle: usize) -> (usize, usize) {
        let span = self.spans.get(bundle).copied().unwrap_or(0) as usize;
        (span >> 3, span & 7)
    }

    pub fn bundles(&self, color: usize) -> Range<usize> {
        if color > OVERFLOW {
            return 0..0;
        }
        self.starts[color * MOST_POINTS] as usize..self.starts[(color + 1) * MOST_POINTS] as usize
    }

    pub fn runs(&self, colors: Range<usize>) -> impl Iterator<Item = Run> {
        let keys = colors.start * MOST_POINTS..colors.end * MOST_POINTS;
        self.starts[keys.start..=keys.end].windows(2).zip(keys).map(|(ends, key)| Run {
            bundles: (ends[1] - ends[0]) as usize,
            points: key % MOST_POINTS + 1,
            apart: key / MOST_POINTS != OVERFLOW,
        })
    }

    pub fn color<C: PhysicsContact>(
        &mut self,
        contacts: &mut Blocks<C>,
        states: &[impl IslandState],
        solved: &mut PhysicsBuffer<i32>,
        active_mask: u8,
        mut points: impl FnMut(&C, usize) -> usize,
    ) -> (usize, usize) {
        solved.clear();
        if contacts.len() > MAX_CONTACTS || states.len() > MAX_GEOMETRY_ROWS {
            self.begin(0);
            return self.lay_out();
        }
        self.begin(if contacts.is_empty() { 0 } else { states.len() });
        solved.reserve(contacts.len());
        for (i, contact) in contacts.iter_mut().enumerate() {
            if contact.flags() & active_mask != contact_flags::TOUCHING {
                continue;
            }
            let (a, b) = contact.bodies();
            let (a, b) = (a as usize, b as usize);
            let (Some(sa), Some(sb)) = (states.get(a), states.get(b)) else { continue };
            let (fa, fb) = (sa.flags(), sb.flags());
            if (fa | fb) & body_flags::AWAKE == 0 {
                continue;
            }
            let color = self.pick(a, b, fa & body_flags::DYNAMIC != 0, fb & body_flags::DYNAMIC != 0);
            let key = color * MOST_POINTS + points(contact, color).clamp(1, MOST_POINTS) - 1;
            self.counts[key] += 1;
            contact.set_color(key as u8);
            solved.push(i as i32);
        }
        let total = self.lay_out();
        for &i in solved.as_slice() {
            self.place(i, contacts[i as usize].color() as usize);
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn colored(contacts: &[(usize, usize, usize)], bodies: usize, is_fixed: impl Fn(usize) -> bool) -> ContactColoring {
        let mut coloring = ContactColoring::default();
        coloring.begin(bodies);
        let mut keys = Vec::new();
        for &(a, b, points) in contacts {
            let key = coloring.pick(a, b, !is_fixed(a), !is_fixed(b)) * MOST_POINTS + points - 1;
            coloring.counts[key] += 1;
            keys.push(key);
        }
        let (bundles, points) = coloring.lay_out();
        (0..).zip(keys).for_each(|(i, key)| coloring.place(i, key));
        assert_eq!(bundles * LANES, coloring.slots.len());
        assert_eq!(points, (0..bundles).map(|bundle| coloring.span(bundle).1).sum());
        coloring
    }

    #[test]
    fn contacts_of_one_color_move_different_bodies() {
        let contacts: Vec<_> = (0..400)
            .map(|k| (k % 60, (k * 7 + k / 60 + 1) % 61, 1 + k % 2))
            .filter(|(a, b, _)| a != b)
            .collect();
        let coloring = colored(&contacts, 61, |body| body == 60);
        let mut placed = 0;
        for color in 0..=OVERFLOW {
            let mut moved = BTreeSet::new();
            for bundle in coloring.bundles(color) {
                let row = &coloring.slots[bundle * LANES..][..LANES];
                let own: Vec<_> = row.iter().filter(|&&i| i >= 0).map(|&i| contacts[i as usize]).collect();
                placed += own.len();
                assert!(own.iter().all(|&(_, _, points)| points == coloring.span(bundle).1));
                if color == OVERFLOW {
                    assert_eq!(own.len(), 1);
                    continue;
                }
                assert!(own.iter().flat_map(|&(a, b, _)| [a, b]).all(|body| body == 60 || moved.insert(body)));
            }
        }
        assert_eq!(placed, contacts.len());
    }

    #[test]
    fn a_body_with_too_many_contacts_uses_the_overflow() {
        let contacts: Vec<_> = (1..=30).map(|body| (0, body, 1)).collect();
        assert_eq!(colored(&contacts, 31, |_| false).bundles(OVERFLOW).len(), 10);
        let resting = colored(&contacts, 31, |body| body != 0);
        assert_eq!(resting.bundles(OVERFLOW).len(), 7);
        assert!(resting.bundles(0).is_empty());
    }

    #[test]
    fn shared_and_single_body_color_ranges() {
        let mut coloring = ContactColoring::default();
        coloring.begin(3);
        for i in 0..SHARED {
            assert_eq!(coloring.pick(0, 1, true, true), i);
        }
        assert_eq!(coloring.pick(0, 2, true, true), OVERFLOW);
        for i in SHARED..OVERFLOW {
            assert_eq!(coloring.pick(0, 2, true, false), i);
        }
        assert_eq!(coloring.pick(2, 0, false, true), OVERFLOW);
        assert_eq!(coloring.pick(1, 2, false, true), 1);
        assert_eq!(coloring.pick(1, 2, false, false), OVERFLOW);
    }

    #[test]
    fn packs_four_lanes_and_serializes_overflow() {
        let mut coloring = ContactColoring::default();
        coloring.counts[0] = 5;
        coloring.counts[1] = 2;
        coloring.counts[KEYS - 1] = 2;
        assert_eq!(coloring.lay_out(), (5, 8));
        assert_eq!(coloring.bundles(0), 0..3);
        assert_eq!(coloring.bundles(OVERFLOW), 3..5);
        assert_eq!(coloring.span(3), (4, 2));
        assert_eq!(coloring.span(4), (6, 2));
        assert_eq!(coloring.span(usize::MAX), (0, 0));
        assert!(coloring.bundles(usize::MAX).is_empty());
        let runs: Vec<_> = coloring.runs(0..1).chain(coloring.runs(OVERFLOW..OVERFLOW + 1)).collect();
        let sizes: Vec<_> = runs.iter().map(|run| (run.bundles, run.points)).collect();
        assert_eq!(sizes, [(2, 1), (1, 2), (0, 1), (2, 2)]);
        assert!(runs[0].apart && !runs[3].apart);
        for i in 0..5 {
            coloring.place(i, 0);
        }
        coloring.place(5, KEYS - 1);
        coloring.place(6, KEYS - 1);
        assert_eq!(&coloring.slots()[..8], &[0, 1, 2, 3, 4, -1, -1, -1]);
        assert_eq!(&coloring.slots()[12..], &[5, -1, -1, -1, 6, -1, -1, -1]);
    }

    #[test]
    fn reusing_coloring_clears_only_unoccupied_lanes() {
        let mut coloring = ContactColoring::default();
        for &(regular, overflow) in &[(8u32, 2u32), (5, 1), (3, 0), (9, 2), (0, 0)] {
            coloring.counts[0] = regular;
            coloring.counts[KEYS - 1] = overflow;
            let (bundles, _) = coloring.lay_out();
            for i in 0..regular {
                coloring.place(100 + i as i32, 0);
            }
            for i in 0..overflow {
                coloring.place(200 + i as i32, KEYS - 1);
            }
            let expected_bundles = (regular as usize).div_ceil(LANES) + overflow as usize;
            assert_eq!(bundles, expected_bundles);
            let reg_len = (regular as usize).div_ceil(LANES) * LANES;
            for idx in 0..reg_len {
                let expected = if idx < regular as usize { 100 + idx as i32 } else { -1 };
                assert_eq!(coloring.slots()[idx], expected);
            }
            for i in 0..overflow as usize {
                let base = reg_len + i * LANES;
                assert_eq!(&coloring.slots()[base..base + LANES], &[200 + i as i32, -1, -1, -1]);
            }
        }
    }
}
