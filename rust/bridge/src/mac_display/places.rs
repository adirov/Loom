use super::{Style, Tree};
use loom_runtime::hashing::Map;

pub(super) enum Change {
    Same,
    Place,
    Look,
}

type Point = [f64; 2];

fn near(a: Point, b: Point) -> bool {
    (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6
}

fn moved(a: &Style, b: &Style) -> Point {
    [b.frame[0] - a.frame[0], b.frame[1] - a.frame[1]]
}

impl Style {
    fn is_group(&self) -> bool {
        matches!(self.kind, 3..=8 | 14 | 18 | 19 | 21 | 23 | 25..=27 | 33 | 41 | 42 | super::HELD | super::CAPTURE)
    }

    pub(super) fn slides_inside(&self) -> bool {
        match self.kind {
            0 | 5..=8 | 26 | 27 => true,
            4 => {
                let radius = self.radii.iter().copied().fold(0., f64::max);
                radius == 0. || self.flags & 8 == 0 && self.radii.iter().all(|&r| r <= 0. || r == radius)
            }
            _ => false,
        }
    }

    pub(super) fn change(&self, next: &Self) -> Change {
        let still = self.frame[..2] == next.frame[..2];
        if self.kind != next.kind
            || self.flags != next.flags
            || self.frame[2..] != next.frame[2..]
            || self.color != next.color
            || self.radii != next.radii
            || self.kind == super::DISPLACEMENT && !still
        {
            return Change::Look;
        }
        if self.args != next.args {
            if self.kind == 11 && self.args[0] == next.args[0] && self.args[4..] == next.args[4..] {
                return Change::Place;
            }
            return Change::Look;
        }
        let at = |s: &Self, by: Point| [s.frame[0] + by[0], s.frame[1] + by[1]];
        let outside = near(at(self, self.shift), at(next, next.shift));
        let inside = !self.is_group() || near(at(self, self.inner), at(next, next.inner));
        match (outside, inside) {
            (true, true) => Change::Same,
            _ if matches!(self.kind, 24 | 25) || self.kind == 4 && self.flags & 512 != 0 => Change::Look,
            (_, true) => Change::Place,
            _ if self.slides_inside() => Change::Place,
            _ => Change::Look,
        }
    }
}

pub(super) fn follow(old: &Tree, next: &mut Tree, index: &mut Map<u64, usize>) {
    index.extend(next.nodes.iter().enumerate().map(|(at, (id, _))| (*id, at)));
    let mut deltas: Vec<(Point, usize)> = Vec::new();
    for at in 0..next.nodes.len() {
        let node = &next.nodes[at].1;
        let Some(before) = old.before(next, at) else { continue };
        if node.children.is_empty() {
            if matches!(node.style.kind, 4..=8) {
                let by = moved(&before.style, &node.style);
                next.nodes[at].1.style.inner = [before.style.inner[0] - by[0], before.style.inner[1] - by[1]];
            }
            continue;
        }
        let own = moved(&before.style, &node.style);
        let slides = node.style.slides_inside() && before.style.slides_inside();
        let mut inner = before.style.inner;
        if slides || matches!(node.style.kind, 3 | 4 | 14 | 18 | 19 | 21 | 23 | 41 | super::HELD | super::CAPTURE) {
            deltas.clear();
            let mut total = 0;
            for child in &node.children {
                let Some(&new) = index.get(child) else { continue };
                let Some(old) = old.before(next, new) else { continue };
                let child = &next.nodes[new].1.style;
                let mut by = moved(&old.style, child);
                if child.kind == 6 {
                    for axis in 0..2 {
                        by[axis] += child.shift[axis] - (old.style.shift[axis] - before.style.inner[axis]);
                    }
                }
                total += 1;
                if let Some(known) = deltas.iter_mut().find(|known| near(known.0, by)) {
                    known.1 += 1;
                } else if deltas.len() < 16 {
                    deltas.push((by, 1));
                }
            }
            if let Some(&(by, count)) = deltas.iter().max_by_key(|known| known.1)
                && count * 2 > total
                && (slides || near(by, own))
            {
                inner = [inner[0] - by[0], inner[1] - by[1]];
            }
        }
        let children = std::mem::take(&mut next.nodes[at].1.children);
        for child in &children {
            if let Some(&new) = index.get(child) {
                let shift = &mut next.nodes[new].1.style.shift;
                shift[0] += inner[0];
                shift[1] += inner[1];
            }
        }
        let node = &mut next.nodes[at].1;
        node.children = children;
        node.style.inner = inner;
    }
}

#[cfg(test)]
mod tests {
    use super::super::Node;
    use super::*;

    fn at(kind: u32, x: f64, width: f64) -> Style {
        Style {
            kind,
            frame: [x, 5., width, 9.],
            ..Style::default()
        }
    }

    fn tree(nodes: &[(u64, u32, f64, &[u64])]) -> Tree {
        Tree {
            nodes: nodes
                .iter()
                .map(|&(id, kind, y, children)| {
                    let mut style = at(kind, 0., 4.);
                    style.frame[1] = y;
                    (id, Node { style, children: children.to_vec(), ..Node::default() })
                })
                .collect(),
            ..Tree::default()
        }
    }

    fn step(old: &Tree, new: &[(u64, u32, f64, &[u64])]) -> (Tree, Vec<(u64, bool)>) {
        let mut new = tree(new);
        for (id, _) in &new.nodes {
            let before = old.nodes.iter().position(|known| known.0 == *id);
            new.places.push(((*id, 0, 0), before));
        }
        follow(old, &mut new, &mut Map::default());
        let sent = new
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(at, (id, n))| match old.before(&new, at)?.style.change(&n.style) {
                Change::Same => None,
                Change::Place => Some((*id, true)),
                Change::Look => Some((*id, false)),
            })
            .collect();
        (new, sent)
    }

    #[test]
    fn a_layer_that_only_moved_keeps_its_picture() {
        assert!(matches!(at(9, 1., 4.).change(&at(9, 1., 4.)), Change::Same));
        assert!(matches!(at(9, 1., 4.).change(&at(9, 2., 4.)), Change::Place));
        assert!(matches!(at(9, 1., 4.).change(&at(9, 1., 5.)), Change::Look));
        assert!(matches!(at(9, 1., 4.).change(&at(28, 2., 4.)), Change::Look));
        for masked in [3, 14, 18, 19, 21, 24, 25, 33, 41] {
            assert!(matches!(at(masked, 1., 4.).change(&at(masked, 2., 4.)), Change::Look));
        }
    }

    #[test]
    fn a_media_view_keeps_its_content_when_an_ancestor_fades() {
        let mut old = at(11, 1., 4.);
        old.args = [0.5, 0.5, 0., 0., 0., 2.];
        let mut next = old.clone();
        next.args[1] = 0.25;
        assert!(matches!(old.change(&next), Change::Place));
        next.args[2] = 0.5;
        assert!(matches!(old.change(&next), Change::Place));
        next.args[3] = 0.75;
        assert!(matches!(old.change(&next), Change::Place));
        next.frame[0] += 5.;
        assert!(matches!(old.change(&next), Change::Place));
        next.args[5] = 1.;
        assert!(matches!(old.change(&next), Change::Look));
        next.args[5] = 2.;
        next.args[0] = 0.25;
        assert!(matches!(old.change(&next), Change::Look));
    }

    #[test]
    fn a_scrolled_list_moves_its_parent_and_not_its_rows() {
        let old = tree(&[(0, 0, 0., &[1, 2, 3, 4, 6]), (1, 9, 10., &[]), (2, 9, 20., &[]), (3, 28, 30., &[]), (4, 5, 0., &[5]), (5, 9, 40., &[]), (6, 9, 0., &[])]);
        let (new, sent) = step(&old, &[(0, 0, 0., &[1, 2, 3, 4, 6]), (1, 9, 3., &[]), (2, 9, 13., &[]), (3, 28, 23., &[]), (4, 5, 0., &[5]), (5, 9, 33., &[]), (6, 9, 0., &[])]);
        assert_eq!(new.nodes[0].1.style.inner, [0., 7.]);
        assert_eq!(sent, [(4, true), (6, true)]);
        let (_, sent) = step(&new, &[(0, 0, 0., &[1, 2, 3, 4, 6]), (1, 9, 3., &[]), (2, 9, 13., &[]), (3, 28, 23., &[]), (4, 5, 0., &[5]), (5, 9, 33., &[]), (6, 9, 0., &[])]);
        assert_eq!(sent, []);
    }

    #[test]
    fn a_scrolling_shader_keeps_the_picture_until_its_input_changes() {
        let row = |y| [(0, 0, 0., &[1][..]), (1, 41, y, &[2, 3][..]), (2, 4, y, &[4][..]), (3, 28, y, &[][..]), (4, 9, y - 18.5, &[][..])];
        let mut old = tree(&row(80.));
        let mut redraws = 0;
        for offset in 1..=60 {
            let (next, sent) = step(&old, &row(80. - f64::from(offset)));
            redraws += sent.iter().filter(|(_, place)| !place).count();
            old = next;
        }
        assert_eq!(redraws, 0);
        assert_eq!(old.nodes[1].1.style.inner, [0., 60.]);
        let mut changed = row(20.);
        changed[4].2 += 2.;
        let (next, sent) = step(&old, &changed);
        assert_eq!(sent, [(2, true)]);
        assert_eq!(next.nodes[2].1.style.inner, [0., 58.]);
    }

    #[test]
    fn a_masked_group_only_travels_with_its_content() {
        let old = tree(&[(0, 0, 0., &[1]), (1, 14, 10., &[2, 3]), (2, 9, 10., &[]), (3, 9, 12., &[])]);
        let (new, sent) = step(&old, &[(0, 0, 0., &[1]), (1, 14, 4., &[2, 3]), (2, 9, 4., &[]), (3, 9, 6., &[])]);
        assert_eq!((sent, new.nodes[0].1.style.inner), (vec![], [0., 6.]));
        let (_, sent) = step(&old, &[(0, 0, 0., &[1]), (1, 14, 10., &[2, 3]), (2, 9, 4., &[]), (3, 9, 6., &[])]);
        assert_eq!(sent, [(2, true), (3, true)]);
    }
}
