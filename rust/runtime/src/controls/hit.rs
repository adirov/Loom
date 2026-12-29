use super::Point;
use crate::model::{Frame, TableRange};

#[derive(Clone, Copy, Debug)]
pub struct ProjectivePose {
    pub center: Point,
    pub xx: f64,
    pub xy: f64,
    pub xw: f64,
    pub yx: f64,
    pub yy: f64,
    pub yw: f64,
    pub tx: f64,
    pub ty: f64,
    pub tw: f64,
}

impl ProjectivePose {
    pub fn is_translation(self) -> bool {
        self.xw == 0.
            && self.yw == 0.
            && self.tw == 1.
            && self.xx == 1.
            && self.yy == 1.
            && self.xy == 0.
            && self.yx == 0.
    }

    pub(super) fn bounds(self, frame: Frame) -> Frame {
        self.flat().bounds(frame)
    }

    pub(super) fn flat(self) -> crate::display::Affine {
        if self.is_translation() {
            return crate::display::Affine::moved(self.tx, self.ty);
        }
        let Point { x, y } = self.center;
        let [a, b, c, d] = [self.xx, self.xy, self.yx, self.yy].map(|n| if n.abs() < 1e-15 { 0. } else { n });
        let tx = -x * a - y * c + self.tx + x;
        let ty = -x * b - y * d + self.ty + y;
        crate::display::Affine { a, b, c, d, tx, ty }
    }

    fn unpose(self, p: Point, plugin: bool) -> Option<Point> {
        let center = self.center;
        if self.xw == 0. && self.yw == 0. && self.tw == 1. {
            if !plugin && self.xx == 1. && self.yy == 1. && self.xy == 0. && self.yx == 0. {
                return Some(Point {
                    x: p.x - self.tx,
                    y: p.y - self.ty,
                });
            }
            let det = self.xx * self.yy - self.xy * self.yx;
            if det == 0. || !det.is_finite() {
                return plugin.then_some(p);
            }
            let vx = p.x - center.x - self.tx;
            let vy = p.y - center.y - self.ty;
            let q = Point {
                x: center.x + (vx * self.yy - vy * self.yx) / det,
                y: center.y + (vy * self.xx - vx * self.xy) / det,
            };
            return (plugin || q.x.is_finite() && q.y.is_finite()).then_some(q);
        }
        let sx = p.x - center.x;
        let sy = p.y - center.y;
        let (a, b, c) = (
            self.xx - sx * self.xw,
            self.yx - sx * self.yw,
            sx * self.tw - self.tx,
        );
        let (d, e, f) = (
            self.xy - sy * self.xw,
            self.yy - sy * self.yw,
            sy * self.tw - self.ty,
        );
        let det = a * e - b * d;
        let outside = plugin.then_some(Point {
            x: -f64::MAX,
            y: -f64::MAX,
        });
        if det == 0. || !det.is_finite() {
            return outside;
        }
        let x = (c * e - b * f) / det;
        let y = (a * f - c * d) / det;
        if !(x * self.xw + y * self.yw + self.tw > 0. && x.is_finite() && y.is_finite()) {
            return outside;
        }
        Some(Point {
            x: center.x + x,
            y: center.y + y,
        })
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct HitNode {
    pub frame: Frame,
    pub parent: Option<u32>,
    pub content_pose: Option<u32>,
    pub children: TableRange,
    pub scroll_offset: Option<Point>,
    pub pose: Option<u32>,
    pub plugin_pose: bool,
    pub hidden: bool,
    pub transparent: bool,
    pub escapes_frame: bool,
    pub moved_child: bool,
    pub pinned_children: TableRange,
    pub lazy: Option<u32>,
    pub round_hit: bool,
    pub hit_through: bool,
    pub clips: bool,
    pub invisible: bool,
    pub paints_itself: bool,
    pub above_natives: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct HitEdge {
    pub child: u32,
    pub pinned_shift: Option<crate::display::PinPosition>,
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub instance: u32,
    pub point: Point,
}

#[derive(Clone, Copy, Debug)]
enum Visit {
    Enter(Hit, bool),
    Match(Hit),
    Children {
        parent: u32,
        sorted: bool,
        start: usize,
        end: usize,
        point: Point,
        careful: bool,
    },
}

#[derive(Default)]
pub struct HitWalk {
    stack: Vec<Visit>,
    ancestors: Vec<u32>,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct LazyHitRows {
    pub offsets: TableRange,
    pub grid_starts: Option<TableRange>,
    pub sorted_edges: TableRange,
    pub child_count: u32,
    pub row_count: u32,
    pub horizontal: bool,
    pub rtl: bool,
    pub width: f64,
    pub padding: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct RowEdge {
    pub row: u32,
    pub edge: HitEdge,
}

pub struct HitTree<'a> {
    pub pin_offset: f64,
    pub nodes: &'a mut [HitNode],
    pub edges: &'a [HitEdge],
    pub poses: &'a [ProjectivePose],
    pub lazy: &'a [LazyHitRows],
    pub offsets: &'a [f64],
    pub grid_starts: &'a [u32],
    pub row_edges: &'a [RowEdge],
    pub content_poses: &'a [Affine],
}

impl LazyHitRows {
    fn window(self, tree: &HitTree<'_>, point: Point) -> Option<Option<TableRange>> {
        if self.child_count <= 8 || self.offsets.count != self.row_count || self.row_count == 0 {
            return Some(None);
        }
        let offsets = self.offsets.slice(tree.offsets)?;
        let coordinate = if self.horizontal && self.rtl {
            self.width - point.x
        } else if self.horizontal {
            point.x
        } else {
            point.y
        };
        let end = offsets.partition_point(|&v| v <= coordinate - self.padding);
        let start = if let Some(starts) = self.grid_starts {
            let starts = starts.slice(tree.grid_starts)?;
            let row = *starts.get(end.saturating_sub(1))? as usize;
            if row == 0 {
                0
            } else {
                *starts.get(row - 1)? as usize
            }
        } else {
            end.saturating_sub(2)
        };
        let upper = end.saturating_add(1).min(offsets.len());
        let rows = self.sorted_edges.slice(tree.row_edges)?;
        let a = rows.partition_point(|r| (r.row as usize) < start);
        let b = rows.partition_point(|r| (r.row as usize) < upper);
        Some(Some(TableRange {
            start: self.sorted_edges.start.checked_add(a as u32)?,
            count: u32::try_from(b.checked_sub(a)?).ok()?,
        }))
    }
}

pub(super) fn in_frame(f: Frame, p: Point) -> (bool, Point) {
    let (left, right) = if f.width < 0. {
        (f.x + f.width, f.x)
    } else {
        (f.x, f.x + f.width)
    };
    let (top, bottom) = if f.height < 0. {
        (f.y + f.height, f.y)
    } else {
        (f.y, f.y + f.height)
    };
    let inside = p.x >= left && p.x < right && p.y >= top && p.y < bottom;
    (inside, Point { x: p.x - left, y: p.y - top })
}

fn in_shape(node: &HitNode, p: Point) -> bool {
    !node.round_hit || {
        let f = node.frame;
        let r = f.width.min(f.height) / 2.;
        let x = p.x - f.width / 2.;
        let y = p.y - f.height / 2.;
        x * x + y * y <= r * r
    }
}

pub fn stops_click(tree: &HitTree<'_>, targets: &[super::batch::Target], instance: u32) -> bool {
    let Some(node) = tree.nodes.get(instance as usize) else {
        return false;
    };
    if node.invisible {
        return false;
    }
    let mut current = Some(instance);
    let mut steps = tree.nodes.len();
    while let Some(index) = current {
        if steps == 0 {
            return false;
        }
        steps -= 1;
        let Some(ancestor) = tree.nodes.get(index as usize) else {
            return false;
        };
        if ancestor.hit_through {
            return false;
        }
        current = ancestor.parent;
    }
    let Some(target) = targets.get(instance as usize) else {
        return false;
    };
    if target.control.interactive()
        || target.on_drag.is_some()
        || target.on_press.is_some()
        || target.on_scroll.is_some()
        || target.on_magnify.is_some()
        || target.on_rotate.is_some()
        || target.on_double_tap.is_some()
        || target.on_menu.is_some()
        || target.on_drop
        || target.on_drop_hover
    {
        return true;
    }
    if target.is_scroll_control {
        return true;
    }
    if target.is_media {
        return false;
    }
    node.paints_itself
}

fn is_descendant(nodes: &[HitNode], mut instance: u32, ancestor: u32) -> bool {
    let mut steps = nodes.len();
    while steps > 0 {
        steps -= 1;
        let Some(node) = nodes.get(instance as usize) else {
            return false;
        };
        if instance == ancestor {
            return true;
        }
        let Some(parent) = node.parent else {
            return false;
        };
        instance = parent;
    }
    false
}

#[derive(Default)]
pub struct NativeCover {
    possible: bool,
    covers: Vec<u32>,
}

impl NativeCover {
    pub fn new(possible: bool) -> Self {
        Self { possible, covers: Vec::new() }
    }

    pub fn hides(
        &mut self,
        nodes: &[HitNode],
        targets: &[super::batch::Target],
        instance: u32,
        is_raised: impl Fn(u32) -> bool,
    ) -> bool {
        if !self.possible {
            return false;
        }
        let Some(target) = targets.get(instance as usize) else {
            return false;
        };
        if !self.covers.is_empty()
            && (target.control.kind == super::widgets::Kind::Field || target.is_picker)
            && self
                .covers
                .iter()
                .any(|&cover| cover != instance && !is_descendant(nodes, instance, cover))
        {
            return true;
        }
        if let Some(cover) = Self::raised_view(nodes, instance, is_raised)
            && !self.covers.contains(&cover)
        {
            self.covers.push(cover);
        }
        false
    }

    fn raised_view(
        nodes: &[HitNode],
        instance: u32,
        is_raised: impl Fn(u32) -> bool,
    ) -> Option<u32> {
        let node = nodes.get(instance as usize)?;
        if !node.paints_itself {
            return None;
        }
        let mut found = None;
        let mut current = Some(instance);
        let mut steps = nodes.len();
        while let Some(index) = current {
            if steps == 0 {
                return None;
            }
            steps -= 1;
            let x = nodes.get(index as usize)?;
            if x.hit_through || x.invisible {
                return None;
            }
            if found.is_none() && x.above_natives && is_raised(index) {
                found = Some(index);
            }
            current = x.parent;
        }
        found
    }
}

impl HitWalk {
    pub fn first(
        &mut self,
        tree: &HitTree<'_>,
        root: u32,
        point: Point,
        mut accepts: impl FnMut(Hit) -> bool,
    ) -> Option<Hit> {
        self.stack.clear();
        self.stack.push(Visit::Enter(
            Hit {
                instance: root,
                point,
            },
            true,
        ));
        let mut budget = tree.nodes.len();
        while let Some(visit) = self.stack.pop() {
            let (hit, careful) = match visit {
                Visit::Match(hit) => {
                    if accepts(hit) {
                        return Some(hit);
                    }
                    continue;
                }
                Visit::Children {
                    parent,
                    sorted,
                    start,
                    end,
                    point,
                    careful,
                } => {
                    let edge_at = end.checked_sub(1)?;
                    let edge = if sorted {
                        tree.row_edges.get(edge_at)?.edge
                    } else {
                        *tree.edges.get(edge_at)?
                    };
                    if edge.child <= parent {
                        return None;
                    }
                    if end - 1 > start {
                        self.stack.push(Visit::Children {
                            parent,
                            sorted,
                            start,
                            end: end - 1,
                            point,
                            careful,
                        });
                    }
                    let local = if let Some(dy) = edge.pinned_shift.map(|s| s.screen(tree.pin_offset)) {
                        Point {
                            x: point.x,
                            y: point.y - dy,
                        }
                    } else {
                        point
                    };
                    (
                        Hit {
                            instance: edge.child,
                            point: local,
                        },
                        careful,
                    )
                }
                Visit::Enter(hit, careful) => (hit, careful),
            };
            budget = budget.checked_sub(1)?;
            let node = tree.nodes.get(hit.instance as usize)?;
            if node.hidden {
                continue;
            }
            let mut p = hit.point;
            if let Some(i) = node.pose {
                if node.plugin_pose || careful && !node.transparent {
                    let Some(posed) = tree.poses.get(i as usize)?.unpose(p, node.plugin_pose)
                    else {
                        continue;
                    };
                    p = posed;
                }
            }
            if !node.transparent {
                let (inside, local) = in_frame(node.frame, p);
                if !inside && !(careful && node.escapes_frame) {
                    continue;
                }
                p = local;
                if inside && in_shape(node, p) {
                    self.stack.push(Visit::Match(Hit { point: p, ..hit }));
                }
                if let Some(offset) = node.scroll_offset {
                    p.x += offset.x;
                    p.y += offset.y;
                }
            }
            if !node.transparent
                && let Some(i) = node.content_pose
            {
                p = tree.content_poses.get(i as usize)?.apply(p);
            }
            let careful = if node.transparent {
                careful
            } else {
                node.moved_child
            };
            let (range, sorted) = if let Some(lazy) =
                node.lazy.and_then(|i| tree.lazy.get(i as usize))
                && let Some(range) = lazy.window(tree, p)?
            {
                (range, true)
            } else {
                node.children.slice(tree.edges)?;
                (node.children, false)
            };
            for (children, sorted) in [(range, sorted), (node.pinned_children, false)] {
                if children.count == 0 {
                    continue;
                }
                let start = children.start as usize;
                let count = children.count as usize;
                if count > budget {
                    return None;
                }
                self.stack.push(Visit::Children {
                    parent: hit.instance,
                    sorted,
                    start,
                    end: start.checked_add(count)?,
                    point: p,
                    careful,
                });
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}
impl Affine {
    fn apply(self, p: Point) -> Point {
        Point {
            x: self.a * p.x + self.c * p.y + self.tx,
            y: self.b * p.x + self.d * p.y + self.ty,
        }
    }
}

impl HitWalk {
    pub fn local_point(
        &mut self,
        tree: &HitTree<'_>,
        root: u32,
        instance: u32,
        p: Point,
    ) -> Option<Point> {
        self.convert_point(tree, root, instance, p, true, None, |_| false)
    }

    pub(super) fn press_point(
        &mut self,
        scene: &super::batch::Scene<'_>,
        instance: u32,
        p: Point,
        hit: Option<Point>,
    ) -> Point {
        if let Some(local) = hit
            && scene.tree.poses.is_empty()
        {
            return local;
        }
        self.convert_point(&scene.tree, scene.root, instance, p, true, hit, |id| {
            scene.targets[id as usize].control.mirrored
        })
        .or(hit)
        .unwrap_or_default()
    }

    pub fn point_inside(
        &mut self,
        tree: &HitTree<'_>,
        root: u32,
        instance: u32,
        p: Point,
    ) -> Option<Point> {
        self.convert_point(tree, root, instance, p, false, None, |_| false)
    }

    fn convert_point(
        &mut self,
        tree: &HitTree<'_>,
        root: u32,
        instance: u32,
        mut p: Point,
        visible_only: bool,
        mut hit: Option<Point>,
        flips: impl Fn(u32) -> bool,
    ) -> Option<Point> {
        self.ancestors.clear();
        let mut id = instance;
        loop {
            let node = tree.nodes.get(id as usize)?;
            if visible_only && node.hidden {
                return None;
            }
            if hit.is_some() && node.pose.is_some() && flips(id) {
                hit = None;
            }
            self.ancestors.push(id);
            if id == root {
                break;
            }
            id = node.parent.filter(|parent| *parent < id)?;
        }
        if hit.is_some() {
            return hit;
        }
        for &i in self.ancestors.iter().rev() {
            let node = tree.nodes.get(i as usize)?;
            if i != root {
                let parent = tree.nodes.get(node.parent? as usize)?;
                let edge = parent
                    .pinned_children
                    .slice(tree.edges)?
                    .iter()
                    .chain(parent.children.slice(tree.edges)?.iter())
                    .find(|e| e.child == i)?;
                if let Some(shift) = edge.pinned_shift.map(|s| s.screen(tree.pin_offset)) {
                    p.y -= shift;
                }
            }
            if let Some(slot) = node.pose
                && (node.plugin_pose || !node.transparent)
            {
                let mut pose = *tree.poses.get(slot as usize)?;
                if flips(i) {
                    pose.xx = -pose.xx;
                    pose.yx = -pose.yx;
                }
                p = pose.unpose(p, node.plugin_pose)?;
            }
            if !node.transparent {
                let f = node.frame;
                p.x -= if f.width < 0. { f.x + f.width } else { f.x };
                p.y -= if f.height < 0. { f.y + f.height } else { f.y };
                if i != instance {
                    if let Some(offset) = node.scroll_offset {
                        p.x += offset.x;
                        p.y += offset.y;
                    }
                    if let Some(i) = node.content_pose {
                        p = tree.content_poses.get(i as usize)?.apply(p);
                    }
                }
            }
        }
        Some(p)
    }

    pub fn takes_click(
        &mut self,
        scene: &super::batch::Scene<'_>,
        point: Point,
        paints_background: bool,
    ) -> bool {
        paints_background
            || self
                .first(&scene.tree, scene.root, point, |hit| {
                    stops_click(&scene.tree, scene.targets, hit.instance)
                })
                .is_some()
    }

    pub fn painted_hit(&mut self, tree: &HitTree<'_>, root: u32, point: Point) -> bool {
        let mut budget = tree.nodes.len();
        self.painted_hit_at(tree, root, point, &mut budget)
    }

    fn painted_hit_at(
        &mut self,
        tree: &HitTree<'_>,
        instance: u32,
        mut p: Point,
        budget: &mut usize,
    ) -> bool {
        let Some(left) = budget.checked_sub(1) else {
            return false;
        };
        *budget = left;
        let Some(node) = tree.nodes.get(instance as usize).copied() else {
            return false;
        };
        if node.hit_through || node.hidden || node.invisible {
            return false;
        }
        if node.transparent {
            return self.painted_children(tree, &node, p, budget);
        }
        if let Some(i) = node.pose {
            let Some(pose) = tree.poses.get(i as usize) else {
                return false;
            };
            let Some(q) = pose.unpose(p, node.plugin_pose) else {
                return false;
            };
            p = q;
        }
        let (inside, inner) = in_frame(node.frame, p);
        if (node.clips || node.scroll_offset.is_some()) && !inside {
            return false;
        }
        if self.painted_children(tree, &node, inner, budget) {
            return true;
        }
        inside && in_shape(&node, inner) && node.paints_itself
    }

    fn painted_children(
        &mut self,
        tree: &HitTree<'_>,
        node: &HitNode,
        p: Point,
        budget: &mut usize,
    ) -> bool {
        if let Some(edges) = node.pinned_children.slice(tree.edges) {
            for edge in edges {
                let local = match edge.pinned_shift.map(|s| s.screen(tree.pin_offset)) {
                    Some(dy) => Point { x: p.x, y: p.y - dy },
                    None => p,
                };
                if self.painted_hit_at(tree, edge.child, local, budget) {
                    return true;
                }
            }
        }
        if let Some(lazy) = node.lazy.and_then(|i| tree.lazy.get(i as usize))
            && let Some(Some(range)) = lazy.window(tree, p)
            && let Some(edges) = range.slice(tree.row_edges)
        {
            return edges.iter().any(|r| {
                let local = match r.edge.pinned_shift.map(|s| s.screen(tree.pin_offset)) {
                    Some(dy) => Point { x: p.x, y: p.y - dy },
                    None => p,
                };
                self.painted_hit_at(tree, r.edge.child, local, budget)
            });
        }
        if let Some(edges) = node.children.slice(tree.edges) {
            for edge in edges {
                if self.painted_hit_at(tree, edge.child, p, budget) {
                    return true;
                }
            }
        }
        false
    }

    pub fn foreground_hit(
        &mut self,
        tree: &HitTree<'_>,
        root: u32,
        point: Point,
        is_raised: impl Fn(u32) -> bool,
    ) -> bool {
        let mut budget = tree.nodes.len();
        self.foreground_hit_at(tree, root, point, &is_raised, &mut budget)
    }

    fn foreground_hit_at(
        &mut self,
        tree: &HitTree<'_>,
        instance: u32,
        mut p: Point,
        is_raised: &impl Fn(u32) -> bool,
        budget: &mut usize,
    ) -> bool {
        let Some(node) = tree.nodes.get(instance as usize).copied() else {
            return false;
        };
        if node.hidden || node.hit_through {
            return false;
        }
        if is_raised(instance) {
            return self.painted_hit_at(tree, instance, p, budget);
        }
        let Some(left) = budget.checked_sub(1) else {
            return false;
        };
        *budget = left;
        if node.transparent {
            return self.foreground_children(tree, &node, p, is_raised, budget);
        }
        if let Some(i) = node.pose
            && let Some(pose) = tree.poses.get(i as usize)
            && pose.is_translation()
        {
            p.x -= pose.tx;
            p.y -= pose.ty;
        }
        let (inside, mut inner) = in_frame(node.frame, p);
        if node.clips && !inside {
            return false;
        }
        if let Some(offset) = node.scroll_offset {
            inner.x += offset.x;
            inner.y += offset.y;
        }
        self.foreground_children(tree, &node, inner, is_raised, budget)
    }

    fn foreground_children(
        &mut self,
        tree: &HitTree<'_>,
        node: &HitNode,
        p: Point,
        is_raised: &impl Fn(u32) -> bool,
        budget: &mut usize,
    ) -> bool {
        if let Some(edges) = node.pinned_children.slice(tree.edges) {
            for edge in edges {
                let local = match edge.pinned_shift.map(|s| s.screen(tree.pin_offset)) {
                    Some(dy) => Point { x: p.x, y: p.y - dy },
                    None => p,
                };
                if self.foreground_hit_at(tree, edge.child, local, is_raised, budget) {
                    return true;
                }
            }
        }
        if let Some(lazy) = node.lazy.and_then(|i| tree.lazy.get(i as usize))
            && let Some(Some(range)) = lazy.window(tree, p)
            && let Some(edges) = range.slice(tree.row_edges)
        {
            return edges.iter().any(|r| {
                let local = match r.edge.pinned_shift.map(|s| s.screen(tree.pin_offset)) {
                    Some(dy) => Point { x: p.x, y: p.y - dy },
                    None => p,
                };
                self.foreground_hit_at(tree, r.edge.child, local, is_raised, budget)
            });
        }
        if let Some(edges) = node.children.slice(tree.edges) {
            for edge in edges {
                if self.foreground_hit_at(tree, edge.child, p, is_raised, budget) {
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::{batch::Target, widgets::Kind};

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Frame {
        Frame { x, y, width, height }
    }

    fn range(start: u32, count: u32) -> TableRange {
        TableRange { start, count }
    }

    fn tree<'a>(
        nodes: &'a mut [HitNode],
        edges: &'a [HitEdge],
        poses: &'a [ProjectivePose],
    ) -> HitTree<'a> {
        HitTree {
            pin_offset: 0.,
            nodes,
            edges,
            poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &[],
        }
    }

    #[test]
    fn hit_through_passes_foreground_painted_and_click_checks_without_blocking_loom_hit() {
        let mut nodes = [
            HitNode {
                frame: rect(0., 0., 100., 100.),
                children: range(0, 1),
                ..Default::default()
            },
            HitNode {
                frame: rect(10., 10., 80., 80.),
                parent: Some(0),
                children: range(1, 1),
                above_natives: true,
                hit_through: true,
                ..Default::default()
            },
            HitNode {
                frame: rect(0., 0., 40., 40.),
                parent: Some(1),
                paints_itself: true,
                ..Default::default()
            },
        ];
        let edges = [
            HitEdge { child: 1, pinned_shift: None },
            HitEdge { child: 2, pinned_shift: None },
        ];
        let mut targets = [Target::default(); 3];
        targets[2].control.tap = true;
        let p = Point { x: 20., y: 20. };
        let mut walk = HitWalk::default();

        let ht = tree(&mut nodes, &edges, &[]);
        assert!(!walk.foreground_hit(&ht, 0, p, |i| ht.nodes[i as usize].above_natives));
        assert!(!walk.painted_hit(&ht, 1, p));
        assert!(!stops_click(&ht, &targets, 2));
        assert_eq!(walk.first(&ht, 0, p, |h| h.instance == 2).map(|h| h.instance), Some(2));

        nodes[1].hit_through = false;
        let ht = tree(&mut nodes, &edges, &[]);
        assert!(walk.foreground_hit(&ht, 0, p, |i| ht.nodes[i as usize].above_natives));
        assert!(walk.painted_hit(&ht, 1, p));
        assert!(stops_click(&ht, &targets, 2));
    }

    #[test]
    fn painted_hit_respects_visibility_clips_shape_and_pose() {
        let mut nodes = [
            HitNode {
                frame: rect(0., 0., 100., 100.),
                children: range(0, 1),
                clips: true,
                pose: Some(0),
                ..Default::default()
            },
            HitNode {
                frame: rect(0., 0., 40., 40.),
                parent: Some(0),
                paints_itself: true,
                round_hit: true,
                ..Default::default()
            },
        ];
        let edges = [HitEdge { child: 1, pinned_shift: None }];
        let poses = [ProjectivePose {
            center: Point::default(),
            xx: 1.,
            xy: 0.,
            xw: 0.,
            yx: 0.,
            yy: 1.,
            yw: 0.,
            tx: 10.,
            ty: 10.,
            tw: 1.,
        }];
        let mut walk = HitWalk::default();

        let ht = tree(&mut nodes, &edges, &poses);
        assert!(walk.foreground_hit(&ht, 0, Point { x: 30., y: 30. }, |i| i == 1));
        assert!(!walk.foreground_hit(&ht, 0, Point { x: 11., y: 11. }, |i| i == 1));

        nodes[1].invisible = true;
        let ht = tree(&mut nodes, &edges, &poses);
        assert!(!walk.painted_hit(&ht, 0, Point { x: 30., y: 30. }));
    }

    #[test]
    fn native_cover_ignores_hit_through_and_invisible_raised_views() {
        let mut nodes = [
            HitNode { frame: rect(0., 0., 100., 100.), ..Default::default() },
            HitNode {
                frame: rect(0., 0., 100., 100.),
                parent: Some(0),
                above_natives: true,
                paints_itself: true,
                hit_through: true,
                ..Default::default()
            },
            HitNode {
                frame: rect(0., 0., 50., 20.),
                parent: Some(0),
                paints_itself: true,
                ..Default::default()
            },
        ];
        let mut targets = [Target::default(); 3];
        targets[2].control.kind = Kind::Field;

        let mut cover = NativeCover::new(true);
        assert!(!cover.hides(&nodes, &targets, 1, |_| true));
        assert!(!cover.hides(&nodes, &targets, 2, |_| true));

        nodes[1].hit_through = false;
        let mut cover = NativeCover::new(true);
        assert!(!cover.hides(&nodes, &targets, 1, |_| true));
        assert!(cover.hides(&nodes, &targets, 2, |_| true));

        nodes[1].invisible = true;
        let mut cover = NativeCover::new(true);
        assert!(!cover.hides(&nodes, &targets, 1, |_| true));
        assert!(!cover.hides(&nodes, &targets, 2, |_| true));
    }

    #[test]
    fn stops_click_handles_media_scroll_and_unpainted_containers() {
        let mut nodes = [
            HitNode { frame: rect(0., 0., 100., 100.), ..Default::default() },
            HitNode { frame: rect(0., 0., 100., 100.), parent: Some(0), ..Default::default() },
            HitNode {
                frame: rect(0., 0., 100., 100.),
                parent: Some(0),
                paints_itself: true,
                ..Default::default()
            },
        ];
        let mut targets = [Target::default(); 3];
        targets[1].is_scroll_control = true;
        targets[2].is_media = true;

        let ht = tree(&mut nodes, &[], &[]);
        assert!(!stops_click(&ht, &targets, 0));
        assert!(stops_click(&ht, &targets, 1));
        assert!(!stops_click(&ht, &targets, 2));

        targets[2].on_drop = true;
        let ht = tree(&mut nodes, &[], &[]);
        assert!(stops_click(&ht, &targets, 2));

        nodes[2].hit_through = true;
        let ht = tree(&mut nodes, &[], &[]);
        assert!(!stops_click(&ht, &targets, 2));
    }
}
