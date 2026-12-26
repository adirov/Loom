use std::ops::Range;

use crate::admission::{MAX_CONTACTS, MAX_GEOMETRY_ROWS};
use crate::lanes::LANES;
use crate::physics_buffer::PhysicsBuffer;
use crate::physics_world::{IslandState, PhysicsContact, body_flags, contact_flags};

pub const OVERFLOW: usize = 24;
const SHARED: usize = 20;
const MOST_POINTS: usize = 2;
const KEYS: usize = (OVERFLOW + 1) * MOST_POINTS;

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
        self.slots.clear();
        self.slots.resize(self.spans.len() * LANES, -1);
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

    pub fn color<C: PhysicsContact>(
        &mut self,
        contacts: &mut [C],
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
    use super::*;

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
        for i in 0..5 {
            coloring.place(i, 0);
        }
        coloring.place(5, KEYS - 1);
        coloring.place(6, KEYS - 1);
        assert_eq!(&coloring.slots()[..8], &[0, 1, 2, 3, 4, -1, -1, -1]);
        assert_eq!(&coloring.slots()[12..], &[5, -1, -1, -1, 6, -1, -1, -1]);
    }
}
