use super::{Presenter, Sink, Style, Tree, find, is_root, send, send_style};
use loom_runtime::{hashing::Map, page::Snapshot};
use std::{collections::HashSet, sync::Mutex};

const FIXED: usize = 24;

pub(super) struct Plan {
    scroll: u32,
    planes: Vec<Plane>,
    range: [f64; 2],
    is_used: bool,
}

struct Plane {
    parent: u64,
    parent_at: usize,
    fixed: Vec<(u64, usize)>,
}

impl Plan {
    pub(super) fn moved(&self, id: u64) -> bool {
        self.is_used && self.planes.iter().any(|p| p.parent == id || p.fixed.iter().any(|&(fixed, _)| fixed == id))
    }
}

fn plan(tree: &Tree, s: &Snapshot<'_, '_>, scroll: u32, distance: f64, inside: &mut Map<u64, bool>) -> Option<Plan> {
    if tree.viewport_effects {
        return None;
    }
    let element = s.layout.element(scroll as usize)?;
    let (pinned, range) = s.layout.slides_freely(s.session, element, s.display.surface()?.0)?;
    if distance < range[0] || distance > range[1] {
        return None;
    }
    inside.extend(tree
        .nodes
        .iter()
        .map(|(id, node)| {
            let own = (!is_root(*id)).then(|| s.layout.element(node.instance as usize)).flatten();
            (*id, own.is_some_and(|e| {
                s.layout.is_inside(e, element) && !pinned.iter().any(|&view| e == view || s.layout.is_inside(e, view))
            }))
        }));
    let holders = tree
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, (id, node))| !inside[id] && node.children.iter().any(|child| inside.get(child) == Some(&true)));
    let mut planes: Vec<Plane> = Vec::new();
    for (parent_at, (parent, node)) in holders {
        if !node.style.slides_inside() {
            return None;
        }
        if let Some(first) = planes.first() {
            let original = &tree.nodes[first.parent_at].1;
            let same_clip = node.style.kind == 4 && original.style.kind == 4 && node.instance == scroll && original.instance == scroll;
            if !same_clip && !(super::ROOTS.contains(parent) && super::ROOTS.contains(&first.parent)) {
                return None;
            }
        }
        let fixed_ids: Vec<u64> = node.children.iter().copied().filter(|child| inside.get(child) != Some(&true)).collect();
        if fixed_ids.len() > FIXED {
            return None;
        }
        let mut fixed = Vec::with_capacity(fixed_ids.len());
        if !fixed_ids.is_empty() {
            for (at, (id, node)) in tree.nodes.iter().enumerate() {
                if fixed_ids.contains(id) {
                    if matches!(node.style.kind, 24 | 25) {
                        return None;
                    }
                    fixed.push((*id, at));
                }
            }
        }
        planes.push(Plane { parent: *parent, parent_at, fixed });
    }
    (!planes.is_empty()).then_some(Plan { scroll, planes, range, is_used: false })
}

pub(crate) fn slide(handle: u64, page: u64, scroll: u32, distance: f64, scale: f64, ctx: usize, sink: Sink) -> Option<bool> {
    let state = find::<Mutex<Presenter>>(handle)?;
    let mut state = state.try_lock().ok()?;
    let state = &mut *state;
    let stamp = state.stamp?;
    if !distance.is_finite() || ((distance * scale).round() - distance * scale).abs() > 1e-3 {
        return Some(false);
    }
    if state.slide.as_ref().is_none_or(|plan| plan.scroll != scroll) {
        if state.slide.as_ref().is_some_and(|plan| plan.is_used) {
            return Some(false);
        }
        let previous = &state.previous;
        state.slide = crate::with_page_snapshot(page, |s| {
            ((s.session_id, s.revision) == (stamp.0, stamp.1)).then(|| plan(previous, &s, scroll, distance, &mut state.inside)).flatten()
        })?;
        super::recycle(&mut state.inside);
    }
    let Some(plan) = &mut state.slide else { return Some(false) };
    if distance < plan.range[0] || distance > plan.range[1] {
        return Some(false);
    }
    plan.is_used = true;
    let empty = Style::default();
    send_style(sink, ctx, 1, 0, &empty);
    for plane in &plan.planes {
        let inner = if let Some((id, node)) = state.previous.nodes.get_mut(plane.parent_at) {
            let old = node.style.inner;
            node.style.inner[1] += distance;
            let inner = node.style.inner;
            send_style(sink, ctx, if is_root(*id) { 9 } else { 8 }, *id, &node.style);
            node.style.inner = old;
            inner
        } else {
            [0.; 2]
        };
        for &(_, at) in &plane.fixed {
            if let Some((id, node)) = state.previous.nodes.get_mut(at) {
                let old = node.style.shift;
                node.style.shift = inner;
                send_style(sink, ctx, 8, *id, &node.style);
                node.style.shift = old;
            }
        }
    }
    send_style(sink, ctx, 5, 0, &empty);
    Some(true)
}

pub(crate) fn inside(handle: u64, page: u64, node: u32, ordinal: u32, ctx: usize, sink: Sink) -> Option<()> {
    let top = inside_layers(handle, page, node, ordinal)?;
    send(sink, ctx, 10, 0, &super::Node { children: top, ..super::Node::default() });
    Some(())
}

pub(super) fn inside_layers(handle: u64, page: u64, node: u32, ordinal: u32) -> Option<Vec<u64>> {
    let state = find::<Mutex<Presenter>>(handle)?;
    let mut state = state.try_lock().ok()?;
    let stamp = state.stamp?;
    crate::with_page_snapshot(page, |s| {
        if (s.session_id, s.revision) != (stamp.0, stamp.1) {
            return None;
        }
        let list = s.session.instances();
        if node == u32::MAX - 1 {
            use loom_runtime::layout::tree::Kind;
            return Some(state.previous.nodes.iter().filter_map(|(id, n)| {
                let kind = list.get(n.instance as usize)?.kind;
                (n.style.kind == 4 && matches!(Kind::from_code(kind), Some(Kind::Scroll | Kind::HScroll))).then_some(*id)
            }).collect());
        }
        let is_scroll = node == u32::MAX;
        let at = if is_scroll {
            ordinal as usize
        } else {
            (0..list.len()).filter(|&at| list[at].node.0 == node).find(|&at| super::name(list, at) == ordinal)?
        };
        let element = s.layout.element(at)?;
        let pinned = s.display.surface().and_then(|surface| s.layout.slides_freely(s.session, element, surface.0));
        let mut pinned = pinned.map(|(views, _)| views).filter(|_| is_scroll).unwrap_or_default();
        if is_scroll {
            state.flight_origins.retain(|&(id, y)| {
                let Some(row) = list.iter().position(|item| item.identity.0 == id).and_then(|at| s.layout.element(at)) else {
                    return false;
                };
                if (super::frame_on_page(&s.layout.layout.tree, row).y - y).abs() > 0.5 {
                    return false;
                }
                pinned.push(row);
                true
            });
        }
        let shared = is_scroll && pinned.is_empty() && state.routes.is_empty();
        let track = if shared {
            state.previous.nodes.iter().find_map(|(id, n)| {
                (n.instance == ordinal && n.style.kind == 5 && n.style.flags == super::LIST_CONTENT).then_some(*id)
            })
        } else { None };
        Some(state.previous.topmost(|id, instance| {
            track == Some(id) || !is_root(id)
                && s.layout.element(instance as usize).is_some_and(|e| {
                    (!is_scroll && e == element || s.layout.is_inside(e, element))
                        && !pinned.iter().any(|&view| e == view || s.layout.is_inside(e, view))
                })
        }))
    })?
}

impl Tree {
    fn topmost(&self, is_inside: impl Fn(u64, u32) -> bool) -> Vec<u64> {
        let inside: HashSet<u64> = self.nodes.iter().filter(|(id, node)| is_inside(*id, node.instance)).map(|(id, _)| *id).collect();
        let holders = self.nodes.iter().filter(|(id, _)| !inside.contains(id));
        holders.flat_map(|(_, node)| &node.children).copied().filter(|child| inside.contains(child)).collect()
    }
}

#[test]
fn only_the_outermost_layers_of_a_row_are_named() {
    let node = |instance, children: &[u64]| super::Node { instance, children: children.to_vec(), ..super::Node::default() };
    let mut tree = Tree::default();
    tree.nodes = vec![(0, node(0, &[1, 4])), (1, node(1, &[2, 5])), (2, node(2, &[3])), (3, node(2, &[])), (4, node(2, &[])), (5, node(3, &[]))];
    assert_eq!(tree.topmost(|_, instance| instance == 2), [4, 2]);
    assert!(tree.topmost(|_, instance| instance == 9).is_empty());
}
