use crate::{
    Point,
    element_transition::{Context, Moving, Pose, Side},
    exit_order::{ExitOrder, Leaving},
};
use std::collections::HashMap;

pub struct Retired<T> {
    visual: T,
    motion: Moving,
    scroll: Option<u64>,
    passed: Point,
    origin: Point,
}

impl<T> Retired<T> {
    pub fn departing(visual: T, mut motion: Moving, side: Side<'_>, context: Context, time: f64) -> Option<Self> {
        if !motion.leaving(side, context, time) || !motion.moves(time) {
            return None;
        }
        Some(Self { visual, motion, scroll: None, passed: Point::default(), origin: Point::default() })
    }

    pub fn fading(visual: T, mut motion: Moving, curve: crate::Curve, time: f64) -> Option<Self> {
        motion.fade_out(curve, time);
        motion.moves(time).then_some(Self {
            visual,
            motion,
            scroll: None,
            passed: Point::default(),
            origin: Point::default(),
        })
    }

    pub fn in_scroll(mut self, scroll: u64, passed: Point, origin: Point) -> Self {
        self.scroll = Some(scroll);
        self.passed = passed;
        self.origin = origin;
        self
    }
}

pub enum Draw<'a, T> {
    Live(u64),
    Retired { element: u64, visual: &'a T, pose: Pose },
}

pub struct Retiring<T> {
    leaving: Vec<Leaving>,
    layers: HashMap<u64, Retired<T>>,
    order: ExitOrder,
    dirty: bool,
}

impl<T> Default for Retiring<T> {
    fn default() -> Self {
        Self { leaving: Vec::new(), layers: HashMap::new(), order: ExitOrder::default(), dirty: false }
    }
}

impl<T> Retiring<T> {
    pub fn moving(&self, id: u64) -> Option<(&Moving, &T)> {
        self.layers.get(&id).map(|layer| (&layer.motion, &layer.visual))
    }

    pub fn keep(&mut self, leaving: Leaving, retired: Retired<T>) {
        let id = leaving.element;
        if self.layers.insert(id, retired).is_some() {
            self.leaving.retain(|old| old.element != id);
        }
        self.leaving.push(leaving);
        self.dirty = true;
    }

    pub fn clear(&mut self) {
        self.leaving.clear();
        self.layers.clear();
        self.order = ExitOrder::default();
        self.dirty = false;
    }

    pub fn lifts(&self, id: u64) -> bool {
        self.order.lifted.contains(&id)
    }

    pub fn begin(
        &mut self,
        now: f64,
        drawn: &[u64],
        reordered: bool,
        depth: impl Fn(u64) -> f64,
        mut scroll: impl FnMut(u64) -> (Point, Point),
    ) -> bool {
        if self.layers.is_empty() {
            return false;
        }
        self.layers.retain(|_, layer| {
            if !layer.motion.moves(now) {
                return false;
            }
            if let Some(id) = layer.scroll {
                let (way, origin) = scroll(id);
                layer.motion.carry(way, layer.passed, origin, layer.origin);
                layer.passed = Point::default();
                layer.origin = origin;
            }
            true
        });
        if self.layers.len() != self.leaving.len() {
            self.leaving.retain(|g| self.layers.contains_key(&g.element));
            self.dirty = true;
        }
        if self.dirty || reordered {
            self.order = ExitOrder::arrange(drawn, &self.leaving, depth);
            self.dirty = false;
        }
        !self.layers.is_empty()
    }

    pub fn draw(&self, now: f64, live: &[u64], mut visit: impl FnMut(Draw<'_, T>)) {
        let paint = |id, visit: &mut dyn FnMut(Draw<'_, T>)| {
            if let Some(layer) = self.layers.get(&id) {
                visit(Draw::Retired { element: id, visual: &layer.visual, pose: layer.motion.pose(now) });
            }
        };
        for &id in live {
            if let Some(group) = self.order.before.get(&id) {
                for &ghost in group {
                    paint(ghost, &mut visit)
                }
            }
            visit(Draw::Live(id));
        }
        for &ghost in &self.order.last {
            paint(ghost, &mut visit)
        }
    }
}
