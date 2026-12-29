use super::{Node, Planes, ROOTS, Style, Tree, UPPER_ROOT, is_root, tree::Place};
use loom_motion::element_transition::Pose;
use loom_runtime::display::{Affine, Effect, ExitSample, MaskKind, Scene, Step};
use loom_runtime::hashing::{Map, Set};
use loom_runtime::model::Frame;
use std::ops::Range;

const OWN: u64 = 1 << 63;
const KEPT: u32 = 1 << 30;
const TURN: u32 = 6;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Spot {
    End(u32),
    Masked,
    Before,
}

impl Spot {
    fn order(self) -> u8 {
        match self {
            Self::End(_) => 0,
            Self::Masked => 1,
            Self::Before => 2,
        }
    }
}

struct Part {
    plane: usize,
    around: Affine,
    nodes: Vec<usize>,
    is_new: bool,
    holder: Option<usize>,
}

struct Leaf<'a> {
    at: usize,
    spot: Spot,
    space: Affine,
    sample: &'a ExitSample,
    exits: &'a loom_runtime::display::ExitGroups,
    entered: Option<Pose>,
    parts: Vec<Part>,
}

#[derive(Default)]
pub(super) struct Leaving<'a> {
    leaves: Vec<Leaf<'a>>,
    next: usize,
}

pub(super) struct Left {
    id: u64,
    plane: usize,
    around: Affine,
    holder: u64,
    nodes: Range<usize>,
}

type Space = (Range<usize>, Affine);

fn space(spaces: &[Space], is_around: impl Fn(&Range<usize>) -> bool) -> Affine {
    spaces.iter().rev().find(|(range, _)| is_around(range)).map_or(Affine::moved(0., 0.), |space| space.1)
}

fn spot(sample: &ExitSample, scene: &Scene, spaces: &[Space]) -> (usize, Spot, Affine) {
    let inside = |at: usize| space(spaces, |range| range.start < at && at < range.end);
    if let Some(before) = sample.before {
        return (before, Spot::Before, inside(before));
    }
    let body = &scene.commands[..scene.body()];
    let host = sample.host.and_then(|host| {
        body.iter().enumerate().rev().find_map(|(at, command)| match command.step {
            Step::Group { effect: Effect::Mask { kind: MaskKind::Content, stencil, .. }, end } if command.element == host => {
                Some((at, end as usize, command.instance, (stencil < end).then_some(stencil as usize)))
            }
            Step::Group { effect, end } if command.element == host && (effect.is_look() || matches!(effect, Effect::Clip(_) | Effect::Transform(_))) => {
                Some((at, end as usize, command.instance, None))
            }
            _ => None,
        })
    });
    match host {
        Some((_, _, _, Some(stencil))) => (stencil, Spot::Masked, inside(stencil)),
        Some((at, end, instance, _)) => (end, Spot::End(instance), space(spaces, |range| range.start <= at && end <= range.end)),
        None => (body.len(), Spot::Before, inside(body.len())),
    }
}

pub(super) fn turn_of(style: &Style) -> Affine {
    let ([x, y, ..], [a, b, c, d, tx, ty]) = (style.frame, style.args);
    Affine::moved(-x, -y).then(Affine { a, b, c, d, tx, ty }).then(Affine::moved(x, y))
}

fn plane_of(root: u64, planes: usize) -> usize {
    let plane = ROOTS.iter().position(|&known| known == root).unwrap_or_else(|| (UPPER_ROOT - root) as usize + ROOTS.len() - 1);
    if plane < planes { plane } else { 0 }
}

fn parts(id: u64, former: &Tree, planes: usize, parents: &mut Map<u64, u64>, samples: &[ExitSample], carried: &mut Set<u64>) -> Vec<Part> {
    let left = former.left.iter().filter(|left| left.id == id);
    let mut parts: Vec<_> = left
        .map(|left| Part { plane: left.plane, around: left.around, nodes: left.nodes.clone().collect(), is_new: false, holder: None })
        .collect();
    if !parts.is_empty() {
        return parts;
    }
    let Some(&(_, start, end, back)) = former.exits.iter().find(|exit| exit.0 == id) else { return parts };
    let mut nodes: Vec<_> = (start as usize..end as usize).filter(|&at| at < former.nodes.len()).collect();
    let mut at = 0;
    while !former.left.is_empty()
        && let Some(&node) = nodes.get(at)
    {
        for left in former.left.iter().filter(|left| left.holder == former.nodes[node].0) {
            if samples.iter().any(|sample| sample.id == left.id) {
                if former.nodes[node].1.looped.is_none() {
                    continue;
                }
                carried.insert(left.id);
            }
            nodes.extend(left.nodes.clone());
        }
        at += 1;
    }
    if parents.is_empty() {
        parents.extend(former.nodes.iter().flat_map(|(id, node)| node.children.iter().map(move |&child| (child, *id))));
    }
    let own: Set<_> = nodes.iter().map(|&at| former.nodes[at].0).collect();
    let styles: Map<u64, &Style> = former.nodes.iter().filter(|(_, node)| node.style.kind == TURN).map(|(id, node)| (*id, &node.style)).collect();
    for at in nodes {
        let id = former.nodes[at].0;
        let outer = || std::iter::successors(parents.get(&id).copied(), |id| parents.get(id).copied()).take(former.nodes.len());
        let plane = outer().last().filter(|&root| is_root(root)).map_or(0, |root| plane_of(root, planes));
        match parts.iter_mut().find(|part| part.plane == plane) {
            Some(part) => part.nodes.push(at),
            None => {
                let around = outer().filter(|id| !own.contains(id)).filter_map(|id| styles.get(&id));
                let around = around.fold(Affine::moved(0., 0.), |inner, style| inner.then(turn_of(style)));
                parts.push(Part { plane, around: around.then(back), nodes: vec![at], is_new: true, holder: None });
            }
        }
    }
    parts
}

impl<'a> Leaving<'a> {
    pub(super) fn of(scene: &'a Scene, former: &Tree, planes: usize) -> Self {
        let (mut parents, mut carried) = (Map::default(), Set::default());
        let spaces = if scene.exits.samples.is_empty() { Vec::new() } else { scene.exits.spaces(&scene.commands[..scene.body()]) };
        let mut leaves: Vec<_> = scene
            .exits
            .samples
            .iter()
            .filter_map(|sample| {
                let parts = parts(sample.id, former, planes, &mut parents, &scene.exits.samples, &mut carried);
                let (at, spot, space) = spot(sample, scene, &spaces);
                let entered = former.entered.iter().find(|entered| entered.0 == sample.id).map(|entered| entered.1);
                (!parts.is_empty()).then_some(Leaf { at, spot, space, sample, entered, parts, exits: &scene.exits })
            })
            .collect();
        leaves.retain(|leaf| !carried.contains(&leaf.sample.id));
        leaves.sort_by_key(|leaf| (leaf.at, leaf.spot.order()));
        Self { leaves, next: 0 }
    }

    pub(super) fn waits(&self, at: usize) -> bool {
        self.leaves.get(self.next).is_some_and(|leaf| leaf.at <= at)
    }

    pub(super) fn open(
        &mut self,
        at: usize,
        has_closed: bool,
        tree: &mut Tree,
        planes: &mut Planes,
        groups: &[(usize, usize, usize)],
        canvas: Frame,
        reserve: &mut impl FnMut(u64, u32) -> Option<(Place, u64)>,
        stencils: &Map<usize, usize>,
    ) -> Option<()> {
        while let Some(leaf) = self.leaves.get_mut(self.next).filter(|leaf| leaf.at <= at && (has_closed || leaf.spot.order() == 0)) {
            self.next += 1;
            let ends = |instance: u32| {
                let same = |group: &(usize, usize, usize)| tree.nodes.get(group.1).is_some_and(|(_, node)| node.instance == instance);
                groups[1..].iter().rposition(|group| group.0 == at && same(group)).map(|depth| depth + 1)
            };
            let inside = match leaf.spot {
                Spot::End(instance) => ends(instance),
                Spot::Masked | Spot::Before => None,
            };
            let depth = inside.unwrap_or(groups.len() - 1);
            let &(_, around, plane) = groups.get(depth)?;
            let still = Affine::moved(0., 0.);
            let outer = groups[1..=depth].iter().rev().map(|group| &tree.nodes[group.1].1.style).filter(|style| style.kind == TURN);
            let outer = outer.fold(still, |inner, style| inner.then(turn_of(style)));
            for part in &mut leaf.parts {
                let parent = if part.plane == plane {
                    Some(around)
                } else if part.plane >= ROOTS.len() {
                    Some(part.plane)
                } else if part.plane != 0 && plane == 0 {
                    planes.under(tree, groups, part.plane, reserve)?
                } else {
                    Some(around)
                };
                let Some(parent) = parent.filter(|&parent| tree.nodes[parent].1.style.kind != super::DISPLACEMENT) else { continue };
                let is_routed = part.plane != plane && part.plane >= ROOTS.len();
                let Some(back) = (if is_routed { Some(still) } else { outer.inverse() }) else { continue };
                let after = leaf.space.then(back);
                let (pose, turn, looped) = match leaf.exits.playback(leaf.sample, leaf.entered, part.around, after) {
                    Some((pose, turn, plan)) => (pose, turn, Some(Box::new((plan, super::LoopPart::Turn)))),
                    None => {
                        let (pose, turn) = leaf.sample.since(leaf.entered);
                        (pose, part.around.then(turn).then(after), None)
                    }
                };
                let mut style = Style { kind: 6, flags: 64, ..Style::default() };
                style.rect(canvas);
                style.color[3] = pose.opacity.min(1.);
                style.args = [turn.a, turn.b, turn.c, turn.d, turn.tx, turn.ty];
                if !style.args.iter().chain(&style.color).all(|v| v.is_finite()) {
                    continue;
                }
                let kind = 1000 * part.plane as u32;
                let (place, id) = reserve(leaf.sample.id | OWN, kind + 6)?;
                tree.add(id, Node { instance: u32::MAX, style, looped, ..Node::default() }, place);
                tree.push_child(parent, id)?;
                if stencils.get(&parent).is_some_and(|&start| at < start || at == start && leaf.spot != Spot::Before) {
                    tree.nodes[parent].1.style.args[0] += 1.;
                }
                part.holder = Some(tree.nodes.len() - 1);
                if pose.blur_radius > 0. && pose.blur_radius.is_finite() {
                    let mut style = Style { kind: 8, ..Style::default() };
                    style.rect(canvas);
                    style.args[0] = pose.blur_radius;
                    let (place, id) = reserve(leaf.sample.id | OWN, kind + 8)?;
                    tree.add(id, Node { instance: u32::MAX, style, ..Node::default() }, place);
                    tree.push_child(tree.nodes.len() - 2, id)?;
                    part.holder = Some(tree.nodes.len() - 1);
                }
            }
        }
        Some(())
    }

    pub(super) fn fill(self, scene: &Scene, former: &Tree, tree: &mut Tree) {
        let parts = self.leaves.into_iter().flat_map(|leaf| {
            let id = leaf.sample.id;
            leaf.parts.into_iter().filter_map(move |part| Some((id, part.holder?, part)))
        });
        let mut taken: Option<Set<usize>> = None;
        let mut ordinal = 0;
        for (id, holder, mut part) in parts {
            let matched = former.matched.iter().filter(|matched| matched.0 == id);
            if !scene.exits.skipped.is_empty() {
                let skipped: Set<_> = matched.clone().filter(|matched| scene.exits.skipped.contains(&(id, matched.2))).map(|matched| matched.1).collect();
                part.nodes.retain(|&at| !skipped.contains(&former.nodes[at].0));
            }
            if part.is_new {
                let taken = taken.get_or_insert_with(|| tree.places.iter().filter_map(|place| place.1).collect());
                part.nodes.retain(|&at| taken.insert(at));
            }
            tree.matched.extend(matched);
            tree.entered.extend(former.entered.iter().find(|entered| entered.0 == id && tree.entered.iter().all(|known| known.0 != id)));
            let own: Set<_> = part.nodes.iter().map(|&at| former.nodes[at].0).collect();
            let inner: Set<_> = part.nodes.iter().flat_map(|&at| &former.nodes[at].1.children).copied().collect();
            let start = tree.nodes.len();
            for &at in &part.nodes {
                let (id, node) = &former.nodes[at];
                let mut node = Node { identity: 0, instance: u32::MAX, is_leaving: true, ..node.clone() };
                if node.looped.as_ref().is_some_and(|plan| plan.0.is_entrance()) {
                    node.looped = None;
                }
                node.children.retain(|child| own.contains(child));
                let protected = former.protected(at);
                if !inner.contains(id) && !protected {
                    node.style.shift = [0.; 2];
                    let _ = tree.push_child(holder, *id);
                }
                let kind = if protected { KEPT | super::PROTECTED } else { KEPT };
                tree.add(*id, node, ((OWN, kind, ordinal), Some(at)));
                ordinal += 1;
            }
            tree.left.push(Left { id, plane: part.plane, around: part.around, holder: tree.nodes[holder].0, nodes: start..tree.nodes.len() });
        }
    }
}

impl Tree {
    pub(super) fn remember(&mut self, scene: &Scene, marks: &[u32]) {
        let spaces = if scene.exits.sources.is_empty() { Vec::new() } else { scene.exits.spaces(&scene.commands[..scene.body()]) };
        for source in &scene.exits.sources {
            let (Some(&start), Some(&end)) = (marks.get(source.start), marks.get(source.end)) else { continue };
            if start == end {
                continue;
            }
            let Some(back) = space(&spaces, |range| range.start < source.start && source.end <= range.end).inverse() else { continue };
            self.exits.push((source.id, start, end, back));
            self.entered.extend(source.entered.map(|pose| (source.id, pose)));
            let lifted = source.lifted.iter().map(|&at| &scene.exits.sources[at]).map(|view| (view.start..view.end, view.element));
            for (range, element) in source.matched.iter().cloned().chain(lifted) {
                let (Some(&start), Some(&end)) = (marks.get(range.start), marks.get(range.end)) else { continue };
                let nodes = self.nodes[start as usize..end as usize].iter();
                self.matched.extend(nodes.map(|(id, _)| (source.id, *id, element)));
            }
        }
    }
}
