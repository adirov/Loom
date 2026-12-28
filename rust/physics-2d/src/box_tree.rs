use std::mem::size_of;

use crate::math::{Aabb, V2, dot, left_perp, normalize, vmax, vmin};
use crate::physics_buffer::{PhysicsBuffer, push_tight};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxTreeNode {
    pub bounds: Aabb,
    pub parent: i32,
    pub child1: i32,
    second: i32,
    twice_height: i32,
}

impl BoxTreeNode {
    fn leaf(bounds: Aabb, parent: i32, data: i32) -> Self {
        Self { bounds, parent, child1: -1, second: data, twice_height: 0 }
    }

    fn vacant(next: i32) -> Self {
        Self { twice_height: -2, ..Self::leaf(Aabb { lower: V2::ZERO, upper: V2::ZERO }, next, -1) }
    }

    #[inline]
    pub fn is_leaf(&self) -> bool {
        self.child1 == -1
    }

    #[inline]
    pub fn child2(&self) -> i32 {
        if self.is_leaf() { -1 } else { self.second }
    }

    #[inline]
    pub fn data(&self) -> i32 {
        if self.is_leaf() { self.second } else { -1 }
    }

    #[inline]
    pub fn height(&self) -> i32 {
        self.twice_height >> 1
    }

    #[inline]
    pub fn is_enlarged(&self) -> bool {
        self.twice_height & 1 != 0
    }

    #[inline]
    fn fit(&mut self, first: Self, second: Self) {
        self.bounds = first.bounds.union(second.bounds);
        self.twice_height = 2 * (1 + first.height().max(second.height())) | self.twice_height & 1;
    }

    fn replace_child(&mut self, old: i32, new: i32) {
        if self.child1 == old {
            self.child1 = new;
        } else {
            self.second = new;
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Unit {
    node: i32,
    center: V2,
}

#[derive(Debug)]
pub struct BoxTree {
    nodes: Vec<BoxTreeNode>,
    root: i32,
    free_list: i32,
    stack: Vec<i32>,
    units: Vec<Unit>,
    leaf_count: usize,
}

impl Default for BoxTree {
    fn default() -> Self {
        Self { nodes: Vec::new(), root: -1, free_list: -1, stack: Vec::new(), units: Vec::new(), leaf_count: 0 }
    }
}

impl BoxTree {
    pub fn bytes(&self) -> usize {
        self.nodes.capacity() * size_of::<BoxTreeNode>()
            + self.stack.capacity() * size_of::<i32>()
            + self.units.capacity() * size_of::<Unit>()
    }

    pub fn root(&self) -> i32 {
        self.root
    }

    pub fn nodes(&self) -> &[BoxTreeNode] {
        &self.nodes
    }

    pub fn leaf_count(&self) -> usize {
        self.leaf_count
    }

    fn allocate(&mut self) -> i32 {
        if self.free_list != -1 {
            let i = self.free_list;
            self.free_list = self.nodes[i as usize].parent;
            i
        } else {
            let i = self.nodes.len() as i32;
            push_tight(&mut self.nodes, BoxTreeNode::vacant(-1));
            i
        }
    }

    fn release(&mut self, i: i32) {
        self.nodes[i as usize] = BoxTreeNode::vacant(self.free_list);
        self.free_list = i;
    }

    fn is_leaf(&self, leaf: i32) -> bool {
        self.nodes.get(leaf as usize).is_some_and(|node| node.twice_height & !1 == 0)
    }

    pub fn insert(&mut self, bounds: Aabb, data: i32) -> i32 {
        if self.leaf_count > i32::MAX as usize / 2 {
            return -1;
        }
        let leaf = self.allocate();
        self.insert_leaf(leaf, bounds, data);
        self.leaf_count += 1;
        leaf
    }

    pub fn remove(&mut self, leaf: i32) {
        if self.is_leaf(leaf) {
            self.remove_leaf(leaf);
            self.release(leaf);
            self.leaf_count -= 1;
        }
    }

    pub fn move_leaf(&mut self, leaf: i32, bounds: Aabb) {
        if self.is_leaf(leaf) {
            self.remove_leaf(leaf);
            self.insert_leaf(leaf, bounds, self.nodes[leaf as usize].second);
        }
    }

    pub fn enlarge(&mut self, leaf: i32, bounds: Aabb) {
        if !self.is_leaf(leaf) {
            return;
        }
        self.nodes[leaf as usize].bounds = bounds;
        let mut p = self.nodes[leaf as usize].parent;
        while p != -1 {
            let node = &mut self.nodes[p as usize];
            if !node.bounds.contains(bounds) {
                node.bounds = node.bounds.union(bounds);
            } else if node.is_enlarged() {
                break;
            }
            node.twice_height |= 1;
            p = node.parent;
        }
    }

    pub fn rebuild(&mut self) {
        if self.root == -1 || !self.nodes[self.root as usize].is_enlarged() {
            return;
        }
        self.units.clear();
        let mut i = self.root;
        loop {
            let node = self.nodes[i as usize];
            if !node.is_leaf() && node.is_enlarged() {
                self.stack.push(node.child1);
                self.release(i);
                i = node.second;
            } else {
                push_tight(&mut self.units, Unit { node: i, center: node.bounds.lower + node.bounds.upper });
                let Some(waiting) = self.stack.pop() else { break };
                i = waiting;
            }
        }
        self.root = self.build(0, self.units.len(), -1);
    }

    fn build(&mut self, lo: usize, hi: usize, parent: i32) -> i32 {
        let first = self.units[lo];
        if hi - lo == 1 {
            self.nodes[first.node as usize].parent = parent;
            return first.node;
        }
        let mut lower = first.center;
        let mut upper = lower;
        for unit in &self.units[lo + 1..hi] {
            let center = unit.center;
            if center.x < lower.x {
                lower.x = center.x;
            }
            if center.y < lower.y {
                lower.y = center.y;
            }
            if center.x > upper.x {
                upper.x = center.x;
            }
            if center.y > upper.y {
                upper.y = center.y;
            }
        }
        let d = upper - lower;
        let coordinate = |v: V2| if d.x >= d.y { v.x } else { v.y };
        let split = (coordinate(lower) + coordinate(upper)) * 0.5;
        let mut i = lo;
        let mut end = hi;
        while i < end {
            if coordinate(self.units[i].center) < split {
                i += 1;
            } else {
                end -= 1;
                self.units.swap(i, end);
            }
        }
        let n = hi - lo;
        let least = (n / 8).max(1);
        let mid = if i - lo < least || hi - i < least { lo + n / 2 } else { i };
        let index = self.allocate();
        let child1 = self.build(lo, mid, index);
        let child2 = self.build(mid, hi, index);
        let mut node = BoxTreeNode { child1, ..BoxTreeNode::leaf(Aabb { lower, upper }, parent, child2) };
        node.fit(self.nodes[child1 as usize], self.nodes[child2 as usize]);
        self.nodes[index as usize] = node;
        index
    }

    fn insert_leaf(&mut self, leaf: i32, bounds: Aabb, data: i32) {
        if self.root == -1 {
            self.root = leaf;
            self.nodes[leaf as usize] = BoxTreeNode::leaf(bounds, -1, data);
            return;
        }
        let mut index = self.root;
        let mut node = self.nodes[index as usize];
        let mut area = node.bounds.cost();
        let mut combined = node.bounds.union(bounds).cost();
        while !node.is_leaf() {
            let first = self.nodes[node.child1 as usize];
            let second = self.nodes[node.second as usize];
            let area1 = first.bounds.cost();
            let area2 = second.bounds.cost();
            let combined1 = bounds.union(first.bounds).cost();
            let combined2 = bounds.union(second.bounds).cost();
            let cost = 2.0 * combined;
            let inheritance = 2.0 * (combined - area);
            let cost1 = (if first.is_leaf() { combined1 } else { combined1 - area1 }) + inheritance;
            let cost2 = (if second.is_leaf() { combined2 } else { combined2 - area2 }) + inheritance;
            if cost < cost1 && cost < cost2 {
                break;
            }
            (index, node, area, combined) = if cost1 < cost2 {
                (node.child1, first, area1, combined1)
            } else {
                (node.second, second, area2, combined2)
            };
        }
        let parent = self.allocate();
        self.nodes[parent as usize] = BoxTreeNode {
            bounds: bounds.union(node.bounds),
            parent: node.parent,
            child1: index,
            second: leaf,
            twice_height: 2 * (node.height() + 1),
        };
        self.replace_child(node.parent, index, parent);
        self.nodes[index as usize].parent = parent;
        self.nodes[leaf as usize] = BoxTreeNode::leaf(bounds, parent, data);
        self.refit(parent);
    }

    fn remove_leaf(&mut self, leaf: i32) {
        if leaf == self.root {
            self.root = -1;
            return;
        }
        let parent = self.nodes[leaf as usize].parent;
        let node = self.nodes[parent as usize];
        let sibling = if node.child1 == leaf { node.second } else { node.child1 };
        self.replace_child(node.parent, parent, sibling);
        self.nodes[sibling as usize].parent = node.parent;
        self.release(parent);
        self.refit(node.parent);
    }

    fn replace_child(&mut self, parent: i32, old: i32, new: i32) {
        if parent == -1 {
            self.root = new;
        } else {
            self.nodes[parent as usize].replace_child(old, new);
        }
    }

    fn refit(&mut self, mut index: i32) {
        while index != -1 {
            let node = self.nodes[index as usize];
            let first = self.nodes[node.child1 as usize];
            let second = self.nodes[node.second as usize];
            if node.height() >= 2 && second.height().abs_diff(first.height()) > 1 {
                self.rotate(index, node, first, second);
            } else {
                self.nodes[index as usize].fit(first, second);
            }
            index = node.parent;
        }
    }

    fn rotate(&mut self, index: i32, mut node: BoxTreeNode, first: BoxTreeNode, second: BoxTreeNode) {
        let (raised, stays, mut top) = if second.height() > first.height() {
            (node.second, first, second)
        } else {
            (node.child1, second, first)
        };
        let (high, low) = if self.nodes[top.child1 as usize].height() > self.nodes[top.second as usize].height() {
            (top.child1, top.second)
        } else {
            (top.second, top.child1)
        };
        top.parent = node.parent;
        node.replace_child(raised, low);
        node.parent = raised;
        node.fit(stays, self.nodes[low as usize]);
        top.child1 = index;
        top.second = high;
        top.fit(node, self.nodes[high as usize]);
        self.nodes[index as usize] = node;
        self.nodes[raised as usize] = top;
        self.nodes[low as usize].parent = index;
        self.replace_child(top.parent, index, raised);
    }

    #[inline]
    fn following(&self, mut i: i32, mut parent: i32) -> i32 {
        while parent != -1 {
            let above = &self.nodes[parent as usize];
            if above.second == i {
                return above.child1;
            }
            i = parent;
            parent = above.parent;
        }
        -1
    }

    #[inline]
    pub fn next(&self, cursor: &mut i32, mut crosses: impl FnMut(Aabb) -> bool) -> Option<i32> {
        while let Some(node) = self.nodes.get(*cursor as usize) {
            if node.twice_height < 0 {
                break;
            }
            if !crosses(node.bounds) {
                *cursor = self.following(*cursor, node.parent);
            } else if node.is_leaf() {
                *cursor = self.following(*cursor, node.parent);
                return Some(node.second);
            } else {
                *cursor = node.second;
            }
        }
        *cursor = -1;
        None
    }

    #[inline]
    pub fn visit(&self, bounds: Aabb, mut body: impl FnMut(i32)) {
        if self.root == -1 {
            return;
        }
        let mut stack = [0i32; 64];
        let mut spill = Vec::new();
        let mut top = 0usize;
        let mut cursor = self.root;
        loop {
            while let Some(node) = self.nodes.get(cursor as usize) {
                if node.twice_height < 0 || !node.bounds.overlaps(bounds) {
                    break;
                }
                if node.is_leaf() {
                    body(node.second);
                    break;
                }
                if top < stack.len() {
                    stack[top] = node.child1;
                    top += 1;
                } else {
                    spill.push(node.child1);
                }
                cursor = node.second;
            }
            if let Some(next) = spill.pop() {
                cursor = next;
            } else if top > 0 {
                top -= 1;
                cursor = stack[top];
            } else {
                break;
            }
        }
    }

    pub fn query(&self, bounds: Aabb, out: &mut PhysicsBuffer<i32>) {
        self.visit(bounds, |id| out.push(id));
    }

    pub fn ray_cast(&self, p1: V2, p2: V2, mut max_fraction: f32, mut visit: impl FnMut(i32, f32) -> f32) {
        let v = left_perp(normalize(p2 - p1));
        let abs_v = V2::new(v.x.abs(), v.y.abs());
        let segment = |f: f32| {
            let end = p1 + f * (p2 - p1);
            Aabb { lower: vmin(p1, end), upper: vmax(p1, end) }
        };
        let mut bounds = segment(max_fraction);
        let mut i = self.root;
        while let Some(item) = self.next(&mut i, |a| {
            if !a.overlaps(bounds) {
                return false;
            }
            let c = (a.lower + a.upper) * 0.5;
            let h = (a.upper - a.lower) * 0.5;
            !(dot(v, p1 - c).abs() - dot(abs_v, h) > 0.0)
        }) {
            let f = visit(item, max_fraction);
            if f == 0.0 {
                return;
            }
            if f > 0.0 && f < max_fraction {
                max_fraction = f;
                bounds = segment(f);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::math::{max, min};

    struct Dice(u64);

    impl Dice {
        fn range(&mut self, low: f32, high: f32) -> f32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            low + (high - low) * (self.0 >> 40) as f32 / (1 << 24) as f32
        }

        fn point(&mut self, reach: f32) -> V2 {
            V2::new(self.range(-reach, reach), self.range(-reach, reach))
        }

        fn bounds(&mut self) -> Aabb {
            let (center, half) = (self.point(12.0), V2::new(self.range(0.1, 2.0), self.range(0.1, 2.0)));
            Aabb { lower: center - half, upper: center + half }
        }
    }

    fn second_child_first(tree: &BoxTree, area: Aabb) -> Vec<i32> {
        let (mut found, mut waiting) = (Vec::new(), vec![tree.root]);
        while let Some(node) = waiting.pop().and_then(|i| tree.nodes.get(i as usize)) {
            if !node.bounds.overlaps(area) {
                continue;
            }
            if node.is_leaf() { found.push(node.data()) } else { waiting.extend([node.child1, node.child2()]) }
        }
        found
    }

    fn bounds(x: f32) -> Aabb {
        Aabb { lower: V2::new(x, 0.0), upper: V2::new(x + 1.0, 1.0) }
    }

    #[test]
    fn reverse_child_order_and_ray_clipping() {
        let mut tree = BoxTree::default();
        tree.insert(bounds(5.0), 10);
        tree.insert(bounds(1.0), 11);
        let mut hits = PhysicsBuffer::default();
        tree.query(bounds(3.0).inflated(2.0), &mut hits);
        assert_eq!(hits.as_slice(), &[11, 10]);
        hits.clear();
        tree.ray_cast(V2::ZERO, V2::new(10.0, 0.0), 1.0, |item, _| {
            hits.push(item);
            0.3
        });
        assert_eq!(hits.as_slice(), &[11]);
    }

    #[test]
    fn proxy_reuse_and_rebuild() {
        let mut tree = BoxTree::default();
        let ids: Vec<_> = (0..64).map(|i| tree.insert(bounds(i as f32), i)).collect();
        tree.remove(ids[3]);
        tree.remove(ids[3]);
        tree.remove(tree.root());
        tree.remove(-1);
        tree.move_leaf(i32::MAX, bounds(0.0));
        assert_eq!(tree.insert(bounds(100.0), 100), ids[3]);
        assert_eq!(tree.leaf_count(), 64);
        for i in 0..32 {
            tree.enlarge(ids[i], bounds((i * 2) as f32));
        }
        tree.rebuild();
        assert_eq!(tree.nodes[tree.root as usize].bounds, bounds(0.0).union(bounds(63.0)));
        let mut hits = PhysicsBuffer::default();
        tree.query(bounds(3.0), &mut hits);
        hits.as_mut_slice().sort_unstable();
        assert_eq!(hits.as_slice(), &[1, 2]);
        for id in ids {
            tree.remove(id);
        }
        assert_eq!(tree.root(), -1);
        assert_eq!(tree.leaf_count(), 0);
    }

    #[test]
    fn boxes_and_rays_visit_the_same_leaves_in_the_same_order_while_the_tree_changes() {
        let (mut tree, mut dice) = (BoxTree::default(), Dice(21));
        let mut kept = BTreeMap::<i32, (i32, Aabb)>::new();
        for round in 0..400 {
            let item = dice.range(0.0, 60.0) as i32;
            let next = dice.bounds();
            match (kept.get_mut(&item), round % 3) {
                (None, _) => {
                    kept.insert(item, (tree.insert(next, item), next));
                }
                (Some((leaf, _)), 0) => {
                    tree.remove(*leaf);
                    kept.remove(&item);
                }
                (Some((leaf, bounds)), 1) => {
                    *bounds = next;
                    tree.move_leaf(*leaf, next);
                }
                (Some((leaf, bounds)), _) => {
                    *bounds = bounds.union(next);
                    tree.enlarge(*leaf, *bounds);
                    if round % 2 == 0 {
                        tree.rebuild();
                    }
                }
            }
            let area = dice.bounds().inflated(2.0);
            let mut visited = PhysicsBuffer::default();
            tree.query(area, &mut visited);
            assert_eq!(visited.as_slice(), second_child_first(&tree, area));
            visited.as_mut_slice().sort_unstable();
            let expected: Vec<_> = kept.iter().filter(|(_, (_, b))| b.overlaps(area)).map(|(&item, _)| item).collect();
            assert_eq!(visited.as_slice(), expected);

            let (start, end) = (dice.point(14.0), dice.point(14.0));
            let mut crossed = BTreeSet::new();
            tree.ray_cast(start, end, 1.0, |item, _| {
                assert!(crossed.insert(item));
                -1.0
            });
            for (item, (_, bounds)) in &kept {
                let (a, b, d) = (bounds.lower - start, bounds.upper - start, end - start);
                let (ax, ay, bx, by) = (a.x / d.x, a.y / d.y, b.x / d.x, b.y / d.y);
                let enter = max(max(min(ax, bx), min(ay, by)), 0.0);
                let exit = min(min(max(ax, bx), max(ay, by)), 1.0);
                assert!(enter + 1e-3 >= exit || crossed.contains(item), "{item} in round {round}");
                assert!(enter <= exit + 1e-3 || !crossed.contains(item), "{item} in round {round}");
            }
        }
        kept.values().for_each(|&(leaf, _)| tree.remove(leaf));
        assert_eq!(tree.root(), -1);
    }

    #[test]
    fn a_rebuild_after_boxes_grew_finds_every_overlap() {
        let (mut tree, mut dice) = (BoxTree::default(), Dice(7));
        let mut kept: Vec<_> = (0..400)
            .map(|item| {
                let lower = dice.point(25.0);
                let bounds = Aabb { lower, upper: lower + V2::new(dice.range(0.5, 1.5), dice.range(0.5, 1.5)) };
                (tree.insert(bounds, item), bounds)
            })
            .collect();
        for round in 0..20 {
            for (leaf, bounds) in kept.iter_mut().skip((3 - round % 3) % 3).step_by(3) {
                let by = dice.point(2.0);
                *bounds = Aabb { lower: bounds.lower + by, upper: bounds.upper + by };
                tree.enlarge(*leaf, *bounds);
            }
            if round % 2 == 0 {
                tree.rebuild();
            }
            for _ in 0..20 {
                let lower = dice.point(25.0);
                let area = Aabb { lower, upper: lower + V2::new(3.0, 3.0) };
                let mut found = BTreeSet::new();
                tree.visit(area, |item| assert!(found.insert(item)));
                let mut expected = (0..).zip(&kept).filter(|(_, (_, bounds))| bounds.overlaps(area));
                assert!(expected.all(|(item, _)| found.contains(&item)), "round {round}");
            }
        }
        tree.rebuild();
        assert_eq!(tree.leaf_count(), 400);
        assert!(!tree.nodes[tree.root as usize].is_enlarged());
    }
}
