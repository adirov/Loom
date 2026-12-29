use crate::{CHUNK, Layout, MAX_IMAGE_SIDE, Point, Rect, Trust, layer_index};
use loom_game::{
    BLOCKED, Cell, CodeTable, Colliders, GID_MASK, GridPathfinder, MAX_LAYERS, MAX_OBJECTS,
    MAX_TILESETS, MapObject, TileRect, Tilemap,
};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

pub const CHUNK_DRAWS_PER_FRAME: usize = 6;
pub const MAX_TRIGGERS: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub origin: Point,
    pub scale: f32,
    pub draw: Option<BTreeSet<String>>,
    pub collide: bool,
    pub category: u32,
    pub mask: u32,
    pub friction: f32,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            origin: [0.; 2],
            scale: 1.,
            draw: None,
            collide: true,
            category: 1,
            mask: u32::MAX,
            friction: 0.6,
        }
    }
}
impl Options {
    fn validated(mut self) -> Option<Self> {
        if !self.origin.iter().all(|v| v.abs() <= 1e7) {
            return None;
        }
        self.scale = crate::bounded(self.scale, 1., 0.01, 64.);
        self.friction = crate::bounded(self.friction, 0.6, 0., 10.);
        Some(self)
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chunk {
    pub index: usize,
    pub frame: Rect,
    pub change: u64,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Draw(Chunk),
    Attach(Chunk),
    Detach(usize),
    Evict(usize),
}

#[derive(Default)]
struct Cache {
    range: Option<[i32; 4]>,
    revision: u64,
    visible: Vec<Chunk>,
    attached: Vec<usize>,
    cached: Vec<usize>,
    actions: Vec<Action>,
    pending: bool,
    pending_draws: Vec<Chunk>,
    pending_at: usize,
    frame: u64,
}

#[derive(Default)]
struct Slot {
    change: u64,
    drawn: u64,
    seen: u64,
    attached: bool,
    dirty: bool,
    body: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Box {
        center: [f32; 2],
        half: [f32; 2],
        one_way: bool,
        trigger: Option<u32>,
    },
    Polygon {
        points: [[f32; 2]; 8],
        count: u8,
    },
}

pub trait Physics {
    fn create_static(&mut self, position: [f32; 2], options: &Options) -> Option<i32>;
    fn shape(&mut self, id: i32, shape: Shape);
    fn destroy(&mut self, id: i32);
    fn wake_movers(&mut self);
}

#[derive(Default)]
struct Triggers {
    names: Vec<Arc<str>>,
    ids: HashMap<Arc<str>, u32>,
}

impl Triggers {
    fn index(&mut self, name: &Arc<str>) -> u32 {
        // All chunks clone the same Arc from the map's CodeTable for equivalent names.
        const DIRECT: usize = 8;
        if let Some(i) = self.names.iter().take(DIRECT).position(|known| Arc::ptr_eq(known, name)) {
            return i as u32 + 1;
        }
        if let Some(&id) = self.ids.get(name) {
            return id;
        }
        if self.names.len() == MAX_TRIGGERS {
            return 0;
        }
        self.names.push(name.clone());
        let id = self.names.len() as u32;
        if self.names.len() > DIRECT {
            self.ids.insert(name.clone(), id);
        }
        id
    }
}

fn add_colliders(
    world: &mut impl Physics,
    c: &Colliders,
    layout: Layout,
    options: &Options,
    scale: f32,
    triggers: &mut Triggers,
) -> Option<i32> {
    if c.solids.is_empty()
        && c.one_ways.is_empty()
        && c.polygons.is_empty()
        && c.triggers.is_empty()
    {
        return None;
    }
    let id = world
        .create_static(layout.origin.map(|x| x as f32 / scale), options)
        .filter(|i| *i >= 0)?;
    let [tw, th] = layout.span([1; 2]).map(|v| v as f32 / scale);
    let strip = (th * 0.25).min(6. / scale);
    let make = |r: TileRect, one_way: bool, trigger: Option<u32>| {
        let half = [
            r.width as f32 * tw / 2.,
            if one_way {
                strip / 2.
            } else {
                r.height as f32 * th / 2.
            },
        ];
        Shape::Box {
            center: [r.x as f32 * tw + half[0], r.y as f32 * th + half[1]],
            half,
            one_way,
            trigger,
        }
    };
    for &r in &c.solids {
        world.shape(id, make(r, false, None))
    }
    for &r in &c.one_ways {
        world.shape(id, make(r, true, None))
    }
    for poly in c.polygons.iter().filter(|p| (3..=8).contains(&p.len())) {
        let mut points = [[0.; 2]; 8];
        for (out, p) in points.iter_mut().zip(poly) {
            *out = [p[0] * tw, p[1] * th]
        }
        world.shape(
            id,
            Shape::Polygon {
                points,
                count: poly.len() as u8,
            },
        );
    }
    for t in &c.triggers {
        world.shape(id, make(t.rect, false, Some(triggers.index(&t.name))));
    }
    Some(id)
}

pub struct Tiles {
    map: Tilemap,
    options: Options,
    layout: Layout,
    slots: Vec<Slot>,
    revision: u64,
    dirty: Vec<usize>,
    codes: Option<CodeTable>,
    blocked: Option<Vec<u8>>,
    triggers: Triggers,
    physics_scale: Option<f32>,
    cache: Cache,
}

impl Tiles {
    pub fn new(map: Tilemap, options: Options, effect_budget: bool) -> Option<Self> {
        if effect_budget
            || map.layers.len() > MAX_LAYERS
            || map.tilesets.len() > MAX_TILESETS
            || map.objects.len() > MAX_OBJECTS
            || !map.layers.iter().all(|l| l.has_valid_extent())
            || map.layers.iter().map(|l| l.gids.len()).sum::<usize>() > loom_game::MAX_CELLS
            || map.tile_width > MAX_IMAGE_SIDE / CHUNK
            || map.tile_height > MAX_IMAGE_SIDE / CHUNK
        {
            return None;
        }
        let options = options.validated()?;
        let layout = Layout::new(&map, options.origin, options.scale)?;
        let n = layout.columns() * layout.rows();
        let slots = (0..n)
            .map(|_| Slot {
                change: 1,
                dirty: true,
                ..Slot::default()
            })
            .collect();
        Some(Self {
            map,
            options,
            layout,
            slots,
            revision: 1,
            dirty: (0..n).collect(),
            codes: None,
            blocked: None,
            triggers: Triggers::default(),
            physics_scale: None,
            cache: Cache::default(),
        })
    }
    pub fn map(&self) -> &Tilemap {
        &self.map
    }
    pub fn options(&self) -> &Options {
        &self.options
    }
    pub fn layout(&self) -> Layout {
        self.layout
    }
    pub fn triggers(&self) -> &[Arc<str>] {
        &self.triggers.names
    }
    pub fn bodies(&self) -> impl Iterator<Item = i32> + '_ {
        self.slots.iter().filter_map(|s| s.body)
    }
    pub fn trigger(&self, body: i32, index: u32) -> Option<&str> {
        if !self.bodies().any(|b| b == body) {
            return None;
        }
        self.triggers
            .names
            .get(index.checked_sub(1)? as usize)
            .map(AsRef::as_ref)
    }
    pub fn configure(&mut self, options: Options) -> bool {
        let Some(options) = options.validated() else {
            return false;
        };
        if options == self.options {
            return true;
        }
        let old = &self.options;
        let geometry = old.scale != options.scale
            || old.origin != options.origin
            || old.collide != options.collide
            || old.category != options.category
            || old.mask != options.mask
            || old.friction != options.friction;
        if old.scale != options.scale || old.draw != options.draw {
            self.revision = self.revision.wrapping_add(1);
            for slot in &mut self.slots {
                slot.change = self.revision
            }
        }
        self.layout.origin = options.origin;
        self.layout.scale = options.scale;
        self.options = options;
        if geometry {
            self.dirty_all()
        }
        true
    }
    fn dirty_all(&mut self) {
        self.dirty.clear();
        self.dirty.extend(0..self.slots.len());
        for s in &mut self.slots {
            s.dirty = true
        }
    }
    fn hit(&self, p: Point, layer: Option<&str>) -> Option<(usize, Cell)> {
        Some((layer_index(&self.map, layer)?, self.layout.tile(p)?))
    }
    pub fn change(&self, index: usize) -> u64 {
        self.slots.get(index).map_or(0, |slot| slot.change)
    }
    pub fn tile(&self, p: Point, layer: Option<&str>) -> Option<u32> {
        let (i, [x, y]) = self.hit(p, layer)?;
        Some(self.map.layers[i].gid(x as i64, y as i64) & GID_MASK)
    }
    pub fn edit(&mut self, p: Point, layer: Option<&str>, gid: u32) -> bool {
        let Some((i, cell)) = self.hit(p, layer) else {
            return false;
        };
        let [x, y] = cell.map(i64::from);
        if self.map.layers[i].gid(x, y) == gid {
            return false;
        }
        let Some(k) = self.layout.chunk(cell) else {
            return false;
        };
        self.map.set_gid(i, x, y, gid);
        self.revision = self.revision.wrapping_add(1);
        self.slots[k].change = self.revision;
        if !self.slots[k].dirty {
            self.slots[k].dirty = true;
            self.dirty.push(k);
        }
        if let Some(blocked) = &mut self.blocked
            && self.map.layers[i].collides
            && let Some(v) = blocked.get_mut((y * self.map.width + x) as usize)
        {
            *v = if self.map.cell_blocks_path(x, y) {
                BLOCKED
            } else {
                0
            };
        }
        true
    }
    pub fn release(&mut self, world: &mut impl Physics) {
        for slot in &mut self.slots {
            if let Some(body) = slot.body.take() {
                world.destroy(body)
            }
        }
        self.dirty_all();
    }
    pub fn rebuild(&mut self, scale: f32, world: &mut impl Physics) {
        if !scale.is_finite() || scale <= 0. {
            return;
        }
        if self.physics_scale != Some(scale) {
            self.physics_scale = Some(scale);
            self.dirty_all()
        }
        if self.dirty.is_empty() {
            return;
        }
        if self.options.collide && self.codes.is_none() {
            self.codes = Some(CodeTable::new(&self.map, (CHUNK * CHUNK) as usize))
        }
        let cols = self.layout.columns();
        self.dirty.sort_unstable();
        for k in self.dirty.drain(..) {
            let slot = &mut self.slots[k];
            slot.dirty = false;
            if let Some(body) = slot.body.take() {
                world.destroy(body)
            }
            if !self.options.collide {
                continue;
            }
            let area = TileRect {
                x: (k % cols) as i64 * CHUNK,
                y: (k / cols) as i64 * CHUNK,
                width: CHUNK,
                height: CHUNK,
            };
            let c = self.map.colliders_in(area, self.codes.as_ref());
            slot.body = add_colliders(
                world,
                &c,
                self.layout,
                &self.options,
                scale,
                &mut self.triggers,
            );
        }
        world.wake_movers();
    }
    pub fn objects<'a>(
        &'a self,
        kind: Option<&'a str>,
    ) -> impl Iterator<Item = (&'a MapObject, Rect)> + 'a {
        let s = self.options.scale as f64;
        let [x, y] = self.options.origin;
        self.map
            .objects
            .iter()
            .filter(move |o| {
                kind.is_none_or(|n| {
                    loom_strings::equal(&o.name, n) || loom_strings::equal(&o.kind, n)
                })
            })
            .take(MAX_OBJECTS)
            .map(move |o| {
                (
                    o,
                    [
                        x + o.x as f64 * s,
                        y + o.y as f64 * s,
                        o.width as f64 * s,
                        o.height as f64 * s,
                    ],
                )
            })
    }
    pub fn invalidate_images(&mut self) {
        for &i in &self.cache.cached {
            self.slots[i].drawn = 0
        }
        self.cache.pending_draws.clear();
        self.cache.pending_draws.extend_from_slice(&self.cache.visible);
        self.cache.pending_at = 0;
        self.cache.pending = !self.cache.pending_draws.is_empty();
    }
    pub fn visible(&self) -> &[Chunk] {
        &self.cache.visible
    }
    pub fn pending(&self) -> bool {
        self.cache.pending
    }
    pub fn cached(&self) -> usize {
        self.cache.cached.len()
    }
    pub fn cull(&mut self, view: Rect, trust: Trust) -> &[Action] {
        let cache = &mut self.cache;
        cache.actions.clear();
        let range = self.layout.chunks(view);
        if range == cache.range && cache.revision == self.revision {
            if !cache.pending {
                return &cache.actions;
            }
            let mut draws = 0;
            while cache.pending_at < cache.pending_draws.len() && draws < CHUNK_DRAWS_PER_FRAME {
                let chunk = cache.pending_draws[cache.pending_at];
                cache.pending_at += 1;
                let slot = &mut self.slots[chunk.index];
                if slot.drawn != slot.change {
                    slot.drawn = slot.change;
                    draws += 1;
                    cache.actions.push(Action::Draw(chunk));
                }
            }
            if cache.pending_at >= cache.pending_draws.len() {
                cache.pending_draws.clear();
                cache.pending_at = 0;
                cache.pending = false;
            }
            return &cache.actions;
        }
        cache.revision = self.revision;
        cache.range = range;
        cache.pending = false;
        cache.pending_draws.clear();
        cache.pending_at = 0;
        cache.frame = cache.frame.wrapping_add(1);
        cache.visible.clear();
        let mut draws = 0;
        if let Some([l, t, r, b]) = range {
            for y in t..=b {
                for x in l..=r {
                    let k = y as usize * self.layout.columns() + x as usize;
                    let slot = &mut self.slots[k];
                    let chunk = Chunk {
                        index: k,
                        frame: self.layout.chunk_frame(x as usize, y as usize),
                        change: slot.change,
                    };
                    cache.visible.push(chunk);
                    if slot.seen == 0 {
                        cache.cached.push(k)
                    }
                    if slot.drawn != slot.change {
                        if draws < CHUNK_DRAWS_PER_FRAME {
                            slot.drawn = slot.change;
                            draws += 1;
                            cache.actions.push(Action::Draw(chunk));
                        } else {
                            cache.pending_draws.push(chunk);
                            cache.pending = true
                        }
                    }
                    if !slot.attached {
                        slot.attached = true;
                        cache.attached.push(k);
                        cache.actions.push(Action::Attach(chunk));
                    }
                    slot.seen = cache.frame;
                }
            }
        }
        cache.attached.retain(|&i| {
            let slot = &mut self.slots[i];
            if slot.seen == cache.frame {
                return true;
            }
            slot.attached = false;
            cache.actions.push(Action::Detach(i));
            false
        });
        let budget = match trust {
            Trust::Untrusted => 48,
            Trust::User => 160,
            Trust::App => 512,
        };
        let excess = cache
            .cached
            .len()
            .saturating_sub(budget.max(cache.attached.len()));
        if excess > 0 {
            if excess < cache.cached.len() {
                cache
                    .cached
                    .select_nth_unstable_by_key(excess, |&i| (self.slots[i].seen, i));
            }
            cache.cached[..excess].sort_unstable_by_key(|&i| (self.slots[i].seen, i));
            for k in cache.cached.drain(..excess) {
                self.slots[k].seen = 0;
                self.slots[k].drawn = 0;
                cache.actions.push(Action::Evict(k));
            }
        }
        &cache.actions
    }
}

#[derive(Default)]
pub struct Paths {
    finder: GridPathfinder,
    cells: Vec<Cell>,
    points: Vec<Point>,
}

impl Paths {
    pub fn path(
        &mut self,
        maps: &mut [Tiles],
        a: Point,
        b: Point,
        diagonal: bool,
        trust: Trust,
    ) -> Option<&[Point]> {
        let index = maps
            .iter()
            .position(|m| m.map.layers.iter().any(|l| l.collides))
            .unwrap_or(0);
        self.in_map(maps.get_mut(index)?, a, b, diagonal, trust)
    }
    pub fn in_map(
        &mut self,
        t: &mut Tiles,
        a: Point,
        b: Point,
        diagonal: bool,
        trust: Trust,
    ) -> Option<&[Point]> {
        let from = t.layout.cell(a)?;
        let to = t.layout.cell(b)?;
        let grid = t.blocked.get_or_insert_with(|| {
            let mut blocked = t.map.blocked_grid();
            for v in &mut blocked {
                if *v != 0 {
                    *v = BLOCKED
                }
            }
            blocked
        });
        let budget = if trust == Trust::Untrusted {
            65536
        } else {
            1 << 20
        };
        if !self.finder.find_path(
            t.map.width,
            t.map.height,
            grid,
            from,
            to,
            diagonal,
            true,
            budget,
            &mut self.cells,
        ) {
            return None;
        }
        self.points.clear();
        self.points
            .extend(self.cells.iter().map(|&c| t.layout.center(c)));
        Some(&self.points)
    }
}
