use std::mem::size_of;

use crate::box_tree::BoxTree;
use crate::lanes::{F4, LANES};
use crate::math::Aabb;
use crate::physics_buffer::push_tight;

const NOBODY: i32 = i32::MIN;

#[derive(Clone, Copy, Debug)]
#[repr(C)]
struct Quad {
    lower_x: F4,
    lower_y: F4,
    upper_x: F4,
    upper_y: F4,
    children: [i32; LANES],
}

impl Quad {
    const EMPTY: Self = Self {
        lower_x: F4::splat(f32::INFINITY),
        lower_y: F4::splat(f32::INFINITY),
        upper_x: F4::splat(f32::NEG_INFINITY),
        upper_y: F4::splat(f32::NEG_INFINITY),
        children: [NOBODY; LANES],
    };

    #[inline(always)]
    fn hit_mask(&self, bounds: Aabb) -> u8 {
        let hit = |i: usize| {
            !((self.lower_x.0[i] > bounds.upper.x)
                | (self.lower_y.0[i] > bounds.upper.y)
                | (bounds.lower.x > self.upper_x.0[i])
                | (bounds.lower.y > self.upper_y.0[i]))
        };
        u8::from(hit(0)) | (u8::from(hit(1)) << 1) | (u8::from(hit(2)) << 2) | (u8::from(hit(3)) << 3)
    }
}

#[derive(Debug, Default)]
pub struct QuadTree {
    quads: Vec<Quad>,
    waiting: Vec<(i32, u32, u32)>,
}

impl QuadTree {
    pub fn bytes(&self) -> usize {
        self.quads.capacity() * size_of::<Quad>() + self.waiting.capacity() * size_of::<(i32, u32, u32)>()
    }

    pub fn build(&mut self, tree: &BoxTree) -> bool {
        self.quads.clear();
        self.waiting.clear();
        let nodes = tree.nodes();
        if tree.root() == -1 {
            return true;
        }
        push_tight(&mut self.quads, Quad::EMPTY);
        let mut lanes = [tree.root(), -1, -1, -1];
        let mut at = 0;
        loop {
            let quad = &mut self.quads[at];
            for (lane, &id) in lanes.iter().enumerate().filter(|(_, id)| **id != -1) {
                let node = &nodes[id as usize];
                let Aabb { lower, upper } = node.bounds;
                if (lower.x + lower.y + upper.x + upper.y).is_nan() {
                    return false;
                }
                quad.lower_x.0[lane] = lower.x;
                quad.lower_y.0[lane] = lower.y;
                quad.upper_x.0[lane] = upper.x;
                quad.upper_y.0[lane] = upper.y;
                quad.children[lane] = !node.data();
                if !node.is_leaf() {
                    self.waiting.push((id, at as u32, lane as u32));
                }
            }
            let Some((id, quad, lane)) = self.waiting.pop() else { return true };
            at = self.quads.len();
            self.quads[quad as usize].children[lane as usize] = at as i32;
            push_tight(&mut self.quads, Quad::EMPTY);
            let node = &nodes[id as usize];
            lanes = [-1; LANES];
            for (pair, child) in [node.child2(), node.child1].into_iter().enumerate() {
                let below = &nodes[child as usize];
                (lanes[2 * pair], lanes[2 * pair + 1]) =
                    if below.is_leaf() { (child, -1) } else { (below.child2(), below.child1) };
            }
        }
    }

    #[inline]
    pub fn visit(&self, bounds: Aabb, stack: &mut Vec<i32>, mut body: impl FnMut(i32)) {
        if self.quads.is_empty() {
            return;
        }
        if stack.len() < LANES {
            stack.resize(64, 0);
        }
        let mut next = 0i32;
        let mut top = 0usize;
        loop {
            if next < 0 {
                if next != NOBODY {
                    body(!next);
                }
                if top == 0 {
                    return;
                }
                top -= 1;
                next = stack[top];
                continue;
            }
            let quad = &self.quads[next as usize];
            let mask = quad.hit_mask(bounds);
            if mask == 0 {
                if top == 0 {
                    return;
                }
                top -= 1;
                next = stack[top];
                continue;
            }
            let first = mask.trailing_zeros() as usize;
            let rest = mask & !(1 << first);
            if rest != 0 {
                if stack.len() < top + LANES - 1 {
                    stack.resize(2 * stack.len(), 0);
                }
                for lane in (first + 1..LANES).rev() {
                    if rest & (1 << lane) != 0 {
                        stack[top] = quad.children[lane];
                        top += 1;
                    }
                }
            }
            next = quad.children[first];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::V2;

    #[test]
    fn finds_the_same_boxes_in_the_same_order_as_the_box_tree() {
        let mut state = 7u32;
        let mut next = |range: f32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / (1 << 24) as f32 * range
        };
        let mut tree = BoxTree::default();
        let mut quads = QuadTree::default();
        let mut stack = Vec::new();
        let mut leaves = Vec::new();
        for i in 0..600 {
            let mut area = |size: f32| {
                let lower = V2::new(next(40.0).floor(), next(40.0));
                Aabb { lower, upper: lower + V2::new(next(size).ceil(), next(size)) }
            };
            leaves.push(tree.insert(area(3.0), i));
            if i % 5 == 0 {
                tree.enlarge(leaves[i as usize / 2], area(6.0));
            }
            if i % 50 == 0 {
                tree.rebuild();
            }
            if i % 17 == 0 {
                tree.remove(leaves[i as usize / 3]);
            }
            assert!(quads.build(&tree));
            let mut bounds = area(12.0);
            if i % 11 == 0 {
                bounds.upper.x = f32::NAN;
            }
            let (mut expected, mut found) = (Vec::new(), Vec::new());
            tree.visit(bounds, |id| expected.push(id));
            quads.visit(bounds, &mut stack, |id| found.push(id));
            assert_eq!(found, expected);
        }
        tree.enlarge(leaves[599], Aabb { lower: V2::ZERO, upper: V2::new(f32::NAN, 1.0) });
        assert!(!quads.build(&tree));
    }
}
