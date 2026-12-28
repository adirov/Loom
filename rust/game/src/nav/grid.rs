use super::{
    NavShape,
    field::{DIAGONAL, Field},
    regions::RegionCache,
    search::{Query, Searcher},
};
use crate::Point;

#[derive(Clone, Debug, PartialEq)]
pub struct NavPath {
    pub points: Vec<Point>,
    pub reached: bool,
}

pub struct NavGrid {
    pub(super) field: Field,
    searcher: Searcher,
    regions: RegionCache,
    last_path: Option<(u64, u32)>,
}

fn is_finite(point: Point) -> bool {
    point[0].is_finite() && point[1].is_finite()
}

fn square(a: Point, b: Point) -> f32 {
    let (x, z) = (a[0] - b[0], a[1] - b[1]);
    x * x + z * z
}

impl NavGrid {
    pub fn new(origin: Point, size: Point, cell: f32, max_cells: usize, shape_cells: Option<usize>) -> Option<Self> {
        Some(Self {
            field: Field::new(origin, size, cell, max_cells, shape_cells)?,
            searcher: Searcher::default(),
            regions: RegionCache::default(),
            last_path: None,
        })
    }

    pub fn origin(&self) -> Point {
        self.field.frame.origin
    }

    pub fn size(&self) -> Point {
        self.field.frame.size
    }

    pub fn cell(&self) -> f32 {
        self.field.frame.cell
    }

    pub fn columns(&self) -> usize {
        self.field.frame.columns
    }

    pub fn rows(&self) -> usize {
        self.field.frame.rows
    }

    pub fn cell_count(&self) -> usize {
        self.field.clearance.len()
    }

    pub fn max_radius(&self) -> f32 {
        self.field.max_radius
    }

    pub fn shape_cell_budget(&self) -> i64 {
        self.field.budget
    }

    pub fn blocked(&self) -> &[NavShape] {
        &self.field.blocked
    }

    pub fn open(&self) -> &[NavShape] {
        &self.field.open
    }

    pub fn clearance(&self) -> &[f32] {
        &self.field.clearance
    }

    pub fn ignored_shapes(&self) -> usize {
        self.field.ignored
    }

    pub fn version(&self) -> u64 {
        self.field.version
    }

    pub fn last_updated_cells(&self) -> i64 {
        self.field.updated
    }

    pub fn last_expanded(&self) -> i64 {
        self.searcher.expanded
    }

    pub fn work(&self) -> i64 {
        self.field.work
    }

    pub fn clamp(&self, point: Point) -> Point {
        self.field.frame.clamp(point)
    }

    pub fn clearance_at(&mut self, point: Point) -> f32 {
        self.field.evaluate(self.clamp(point))
    }

    pub fn is_clear(&mut self, from: Point, to: Point, radius: f32, rooms: [f32; 2]) -> bool {
        self.field.is_clear(from, to, radius, (rooms[0], rooms[1]), i64::MAX)
    }

    pub fn cells(&self, low: Point, high: Point) -> [i32; 4] {
        let area = self.field.frame.cells((low[0], high[0]), (low[1], high[1]));
        [area.i0, area.j0, area.i1, area.j1]
    }

    pub fn update(&mut self, blocked: &[NavShape], open: &[NavShape]) -> i64 {
        self.field.update(blocked, open)
    }

    pub fn path(
        &mut self,
        from: Point,
        to: Point,
        radius: f32,
        max_expanded: i64,
        smoothing_work: i64,
    ) -> Option<NavPath> {
        let mut points = Vec::new();
        let reached = self.path_into(from, to, radius, max_expanded, smoothing_work, &mut points)?;
        Some(NavPath { points, reached })
    }

    pub fn path_into(
        &mut self,
        from: Point,
        to: Point,
        radius: f32,
        max_expanded: i64,
        smoothing_work: i64,
        path: &mut Vec<Point>,
    ) -> Option<bool> {
        path.clear();
        if !is_finite(from) || !is_finite(to) {
            return None;
        }
        self.searcher.expanded = 0;
        let field = &mut self.field;
        let (radius, a, b) = (field.radius(radius), field.frame.clamp(from), field.frame.clamp(to));
        let mut direct = || {
            path.push(a);
            path.extend((a != b).then_some(b));
            Some(b == to)
        };
        if field.blocked.is_empty() {
            field.work += 2;
            return direct();
        }
        let (room_a, room_b) = (field.evaluate(a), field.evaluate(b));
        if field.is_clear(a, b, radius, (room_a, room_b), i64::MAX) {
            return direct();
        }
        let start = field.start_cell(a, radius, room_a)?;
        let mut goals = field.visible_cells(b, radius, room_b, |_| true);
        let has_exit = !goals.is_empty();
        let (aim, slack) = if has_exit {
            (field.cell_at(b).index, field.frame.cell * DIAGONAL)
        } else {
            goals.push(field.nearest_walkable(b, radius)? as u32);
            (goals[0] as usize, 0.0)
        };
        let query = Query { goals: &goals, aim, slack, target: b, limit: max_expanded.max(1) };
        let question = Some((field.version, radius.to_bits()));
        let mut slot = self.regions.find(field.version, radius);
        if slot.is_none() && self.last_path == question && field.clearance.len() <= 65_536 {
            slot = Some(self.regions.ensure(field, radius));
        }
        self.last_path = question;
        let (end, mut is_reached) = match slot {
            Some(slot) => {
                let region = &mut self.regions.entries[slot];
                let label = region.labels[start];
                let is_joined = label >= 0 && goals.iter().any(|goal| region.labels[*goal as usize] == label);
                let is_small = label >= 0 && region.size(label) <= query.limit;
                let closest = if is_small && !is_joined { region.only_closest(field, label, b) } else { None };
                field.work += region.use_edges();
                if let Some(closest) = closest {
                    let query = Query { goals: &[closest], ..query };
                    let (end, _) = self.searcher.over_regions(field, start, query, &region.edges, false);
                    (end, false)
                } else {
                    self.searcher.over_regions(field, start, query, &region.edges, !(is_joined && is_small))
                }
            }
            None => self.searcher.over_clearance(field, &[start as u32], query, radius),
        };
        let offsets = field.frame.offsets();
        let mut chain = self.searcher.chain(end, offsets);
        if !is_reached && room_a >= radius && self.searcher.expanded < query.limit {
            let others = field.visible_cells(a, radius, room_a, |index| match slot {
                Some(slot) => {
                    let labels = &self.regions.entries[slot].labels;
                    labels[index] != labels[start]
                }
                None => !self.searcher.has_seen(index),
            });
            if !others.is_empty() {
                let expanded = self.searcher.expanded;
                let query = Query { limit: query.limit - expanded, ..query };
                let (other_end, is_other_reached) = self.searcher.over_clearance(field, &others, query, radius);
                self.searcher.expanded += expanded;
                if is_other_reached || square(field.center(other_end), b) < square(field.center(end), b) {
                    chain = self.searcher.chain(other_end, offsets);
                    is_reached = is_other_reached;
                }
            }
        }
        let mut points = Vec::with_capacity(chain.len() + 2);
        points.push(a);
        points.extend(chain.iter().rev().map(|index| field.center(*index as usize)));
        let is_exact = is_reached && has_exit;
        if is_exact {
            points.push(b);
        }
        points.dedup();
        let limit = field.work.saturating_add(smoothing_work.max(0));
        *path = field.smooth(points, radius, limit);
        Some(is_exact && b == to)
    }

    pub fn reachable(&mut self, from: Point, to: Point, radius: f32) -> bool {
        if !is_finite(from) || !is_finite(to) {
            return false;
        }
        let field = &mut self.field;
        let (radius, a, b) = (field.radius(radius), field.frame.clamp(from), field.frame.clamp(to));
        if b != to {
            return false;
        }
        if field.blocked.is_empty() {
            field.work += 2;
            return true;
        }
        if a == b {
            return field.evaluate(a) >= radius;
        }
        if let Some(slot) = self.regions.find(field.version, radius) {
            let labels = &self.regions.entries[slot].labels;
            return field.is_joined(a, b, radius, labels);
        }
        let room_b = field.evaluate(b);
        if room_b < radius {
            return false;
        }
        let room_a = field.evaluate(a);
        if room_a >= radius && field.is_clear(a, b, radius, (room_a, room_b), i64::MAX) {
            return true;
        }
        let Some(start) = field.start_cell(a, radius, room_a) else {
            return false;
        };
        let exits = field.visible_cells(b, radius, room_b, |_| true);
        if exits.is_empty() {
            return false;
        }
        if let Some(decision) = self.regions.decide(field.version, start, &exits, radius) {
            if decision || room_a < radius {
                return decision;
            }
            let mut is_decided = true;
            for &index in field.visible_cells(a, radius, room_a, |_| true).as_slice() {
                if index as usize != start {
                    match self.regions.decide(field.version, index as usize, &exits, radius) {
                        Some(true) => return true,
                        Some(false) => {}
                        None => is_decided = false,
                    }
                }
            }
            if is_decided {
                return false;
            }
        }
        let slot = self.regions.ensure(field, radius);
        let labels = &self.regions.entries[slot].labels;
        let label = labels[start];
        if label >= 0 && exits.iter().any(|exit| labels[*exit as usize] == label) {
            return true;
        }
        room_a >= radius
            && exits
                .iter()
                .map(|exit| labels[*exit as usize])
                .any(|target| target >= 0 && target != label && field.has_exit(a, radius, room_a, labels, target))
    }

    pub fn nearest_free(&mut self, point: Point, radius: f32) -> Option<Point> {
        if !is_finite(point) {
            return None;
        }
        let field = &mut self.field;
        let (radius, point) = (field.radius(radius), field.frame.clamp(point));
        if field.open.is_empty() {
            let cell = field.cell_at(point);
            let room = cell.room;
            let tolerance = field.frame.tolerance(room, radius);
            let spare = f64::from(room) - f64::from(radius);
            let certain = spare.abs() - tolerance;
            if certain > 0.0 && certain * certain > field.offset(point, cell) {
                return if spare > 0.0 {
                    Some(point)
                } else {
                    field.nearest_walkable(point, radius).map(|index| field.center(index))
                };
            }
        }
        if field.evaluate(point) >= radius {
            return Some(point);
        }
        field.nearest_walkable(point, radius).map(|index| field.center(index))
    }
}
