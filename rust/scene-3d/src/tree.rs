pub(crate) mod rigid;
pub use rigid::BodyState;
use super::*;
use loom_motion::{Curve, CurveKind, Preset};
const NONE: usize = usize::MAX;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trust {
    Untrusted,
    User,
    App,
}
pub struct Limits {
    pub nodes: usize,
    pub triangles: usize,
    pub texture_bytes: usize,
    pub frame_ms: u32,
    pub ticks: u32,
}
impl Trust {
    pub fn limits(self) -> Limits {
        let (nodes, triangles, mb, frame_ms, ticks) = match self {
            Self::Untrusted => (500, 100_000, 24, 4, 30),
            Self::User => (5000, 1_000_000, 96, 8, 60),
            Self::App => (20000, 4_000_000, 256, 12, 0),
        };
        Limits {
            nodes,
            triangles,
            texture_bytes: mb << 20,
            frame_ms,
            ticks,
        }
    }
}
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct Id {
    pub index: u32,
    pub generation: u32,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    pub velocity: V,
    pub spin: V,
    pub wrap: [f32; 2],
}
impl Motion {
    fn apply(self, mut pose: Pose, t: f32) -> Pose {
        pose.position = add(pose.position, scale(self.velocity, t));
        pose.rotation = add(pose.rotation, scale(self.spin, t));
        let [lo, hi] = self.wrap;
        let width = hi - lo;
        if width > 0. {
            for (p, v) in pose.position.iter_mut().zip(self.velocity) {
                if v != 0. {
                    let x = *p - lo;
                    *p = lo + x - (x / width).floor() * width;
                }
            }
        }
        pose
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub pose: Pose,
    pub visible: bool,
    pub size: V,
    pub shape: Option<Bounds>,
}
impl Default for Node {
    fn default() -> Self {
        Self {
            pose: Pose::default(),
            visible: true,
            size: [1.; 3],
            shape: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub world: Matrix,
    pub instance: Matrix,
    pub shown: bool,
    pub bounds: Option<Bounds>,
}
impl Default for Placed {
    fn default() -> Self {
        Self {
            world: IDENTITY,
            instance: IDENTITY,
            shown: true,
            bounds: None,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct AuthoredNode {
    pub key: u64,
    pub parent: Option<u64>,
    pub node: Node,
    pub motion: Option<Motion>,
    pub animation: (f64, Option<Curve>),
    pub surface: Option<Surface>,
    pub model: Option<u32>,
    pub emitter: bool,
    pub panel: Option<PanelStyle>,
    pub navigation_order: Option<usize>,
    pub light: Option<Lamp>,
}

#[derive(Clone, Copy)]
pub enum Command<'a> {
    Game(GameCommand),
    AuthoredEmitter(u64, &'a EmitterSpec),
    Sync(&'a AuthoredNode),
    Detach(u64),
    Forget(u64),
    Tag(Id, Option<u32>),
    Model(Id, Option<u32>),
    Surface(Id, Option<Surface>),
    Emitter(Id, Option<&'a EmitterSpec>),
    Lamp(Id, Option<Lamp>),
    Add(Option<Id>, Node),
    Remove(Id),
    Parent(Id, Option<Id>),
    Set(Id, Node),
    Show(Id, bool),
    Move(Id, Option<Motion>),
    Tween(Id, Pose, f64, Option<Curve>),
}
pub trait Physics {
    fn characters(&self) -> &[(u32, V)] {
        &[]
    }
    fn walk(&mut self, _commands: &[Walk]) {}
    fn step(&mut self, dt: f32, commands: &[Command], outputs: &mut Vec<(Id, Pose)>);
}
pub struct NoPhysics;
impl Physics for NoPhysics {
    fn step(&mut self, _: f32, _: &[Command], _: &mut Vec<(Id, Pose)>) {}
}
struct Link {
    generation: u32,
    alive: bool,
    parent: usize,
    first: usize,
    next: usize,
    prev: usize,
    queued: bool,
    marked: bool,
    aggregate: bool,
    motion: usize,
    tween: usize,
    tween_end: f64,
}
impl Link {
    fn new(generation: u32) -> Self {
        Self {
            generation,
            alive: true,
            parent: NONE,
            first: NONE,
            next: NONE,
            prev: NONE,
            queued: false,
            marked: false,
            aggregate: false,
            motion: NONE,
            tween: NONE,
            tween_end: -1.,
        }
    }
}
struct Tween {
    from: Pose,
    to: Pose,
    start: f64,
    duration: f64,
    curve: Option<Curve>,
}
#[derive(Default)]
struct Tables {
    bodies: rigid::Bodies,
    driven: std::collections::HashMap<Id, Matrix>,
    physics_awake: bool,
    authored: std::collections::HashMap<u64, Id>,
    keys: Vec<Option<u64>>,
    tags: Vec<Option<u32>>,
    models: Vec<(Id, u32)>,
    model_slots: Vec<Option<u32>>,
    model_bounds: std::collections::HashMap<u32, Bounds>,
    model_changes: Vec<(Id, Bounds)>,
    surfaces: Vec<Option<Surface>>,
    links: Vec<Link>,
    nodes: Vec<Node>,
    placed: Vec<Placed>,
    free: Vec<usize>,
    movements: Vec<(usize, Motion)>,
    tweens: Vec<(usize, Tween)>,
    physics: Vec<(Id, Pose)>,
    roots: Vec<usize>,
    changed: Vec<usize>,
    groups: Vec<usize>,
    stack: Vec<usize>,
    panels: Vec<(Id, PanelStyle)>,
    navigation_faces: std::collections::HashMap<usize, usize>,
    navigation_dirty: bool,
    emitters: Vec<(Id, Emitter)>,
    lamps: Vec<(Id, Lamp)>,
    added: Vec<Id>,
    removed: Vec<Id>,
}
pub struct Scene {
    trust: Trust,
    limits: Limits,
    data: Tables,
}
pub struct Snapshot<'a> {
    data: &'a Tables,
    pub changed: &'a [usize],
    pub added: &'a [Id],
    pub removed: &'a [Id],
    pub moving: bool,
    pub tweening: bool,
    pub rejected: usize,
}
impl Snapshot<'_> {
    pub(crate) fn colliders(&self) -> Vec<loom_physics::deformables::ParticleCollider> {
        self.data.bodies.colliders()
    }
    pub fn surface(&self, id: Id) -> Option<Surface> {
        self.data
            .surfaces
            .get(self.data.resolve(id)?)?
            .as_ref()
            .copied()
    }
    pub fn authored(&self, key: u64) -> Option<Id> {
        self.data.authored.get(&key).copied()
    }
    pub fn model(&self, id: Id) -> Option<u32> {
        self.data
            .model_slots
            .get(self.data.resolve(id)?)
            .copied()
            .flatten()
    }
    pub fn models(&self) -> &[(Id, u32)] {
        &self.data.models
    }
    pub fn key(&self, id: Id) -> Option<u64> {
        self.data
            .keys
            .get(self.data.resolve(id)?)
            .copied()
            .flatten()
    }
    pub fn parent(&self, id: Id) -> Option<Id> {
        let i = self.data.links[self.data.resolve(id)?].parent;
        (i != NONE).then(|| self.data.id(i))
    }
    pub fn hit(&self, id: Id, tag: u32, margin: f32) -> Option<Id> {
        self.hit_in(
            id,
            margin,
            self.data
                .tags
                .iter()
                .enumerate()
                .filter(|(_, t)| **t == Some(tag))
                .filter_map(|(i, _)| self.at(i).map(|p| p.0)),
        )
    }
    pub fn hit_in(
        &self,
        id: Id,
        margin: f32,
        mut candidates: impl Iterator<Item = Id>,
    ) -> Option<Id> {
        if !(margin.abs() <= 1e6) {
            return None;
        }
        let a = self.get(id)?.bounds?;
        let padding = [margin, 0., margin];
        let lo = add(a.lo, padding);
        let hi = sub(a.hi, padding);
        candidates.find(|&candidate| {
            candidate != id
                && self.get(candidate).is_some_and(|p| {
                    p.shown
                        && p.bounds.is_some_and(|b| {
                            (0..3).all(|axis| lo[axis] < b.hi[axis] && hi[axis] > b.lo[axis])
                        })
                })
        })
    }
    pub fn pick(&self, o: V, d: V, mut accepts: impl FnMut(Id) -> bool) -> Option<(Id, V)> {
        if !o.iter().all(|x| x.abs() <= 1e9) || !d.iter().all(|x| x.abs() <= 1e6) {
            return None;
        }
        let mut best: Option<(f32, Id)> = None;
        for (i, n) in self.data.nodes.iter().enumerate() {
            let Some(local) = n.shape else { continue };
            let Some((id, p)) = self.at(i) else { continue };
            if !p.shown || !accepts(id) || p.bounds.and_then(|b| b.ray(o, d)).is_none() {
                continue;
            }
            let Some(inv) = inverse(p.instance) else {
                continue;
            };
            if let Some(t) = local.ray(
                xyz(transform(inv, point(o))),
                xyz(transform(inv, [d[0], d[1], d[2], 0.])),
            ) {
                if best.is_none_or(|b| t < b.0) {
                    best = Some((t, id))
                }
            }
        }
        best.map(|(t, id)| (id, add(o, scale(d, t))))
    }
    pub fn panels(&self) -> &[(Id, PanelStyle)] {
        &self.data.panels
    }
    pub fn emitters(&self) -> impl Iterator<Item = (Id, &Emitter)> {
        self.data
            .emitters
            .iter()
            .filter(|(id, _)| self.get(*id).is_some_and(|p| p.shown))
            .map(|(id, e)| (*id, e))
    }
    pub fn lighting(&self, light: &mut loom_raster_3d::Light, linear: bool) -> bool {
        illuminate(
            light,
            self.data.lamps.iter().filter_map(|(id, l)| {
                self.get(*id)
                    .filter(|p| p.shown)
                    .map(|p| (*l, xyz(p.world[3])))
            }),
            linear,
        )
    }
    pub fn get(&self, id: Id) -> Option<&Placed> {
        self.data.resolve(id).map(|i| &self.data.placed[i])
    }
    pub fn at(&self, i: usize) -> Option<(Id, &Placed)> {
        let link = self.data.links.get(i)?;
        link.alive.then(|| (self.data.id(i), &self.data.placed[i]))
    }
}
impl Scene {
    pub(crate) fn bodies(&mut self) -> &mut rigid::Bodies {
        &mut self.data.bodies
    }
    pub(crate) fn emitters(&self) -> impl Iterator<Item = &Emitter> {
        self.data.emitters.iter().map(|(_, emitter)| emitter)
    }
    pub(crate) fn is_panel(&self, id: Id) -> bool {
        self.data.panels.iter().any(|p| p.0 == id)
    }
    pub(crate) fn update_navigation(&mut self, nav: &mut Navigation) {
        let d = &mut self.data;
        if !std::mem::take(&mut d.navigation_dirty) {
            return;
        }
        nav.polygons.clear();
        for (&i, &order) in &d.navigation_faces {
            let Some(placed) = d.placed.get(i) else {
                continue;
            };
            let Some(b) = placed.bounds else { continue };
            let mesh = d.surfaces.get(i).copied().flatten().map(|s| s.mesh);
            let polygon = if matches!(mesh, Some(0 | 2)) {
                let y = if mesh == Some(0) { 0.5 } else { 0. };
                [
                    [-0.5, y, 0.5],
                    [0.5, y, 0.5],
                    [0.5, y, -0.5],
                    [-0.5, y, -0.5],
                ]
                .map(|v| xyz(transform(placed.instance, point(v))))
            } else {
                [
                    [b.lo[0], b.hi[1], b.hi[2]],
                    [b.hi[0], b.hi[1], b.hi[2]],
                    [b.hi[0], b.hi[1], b.lo[2]],
                    [b.lo[0], b.hi[1], b.lo[2]],
                ]
            };
            nav.polygons.push(crate::game::WalkableFace(order, polygon));
        }
        nav.polygons.sort_unstable_by_key(|p| p.0);
        nav.polygons.truncate(loom_game::MAX_POLYGONS);
        nav.mesh =
            (!nav.polygons.is_empty()).then(|| loom_game::NavMesh::new(&nav.polygons, 0.35, 0.05));
    }
    pub fn authored(&self, key: u64) -> Option<Id> {
        self.data.authored.get(&key).copied()
    }
    pub fn new(trust: Trust) -> Self {
        Self {
            trust,
            limits: trust.limits(),
            data: Tables::default(),
        }
    }
    pub(crate) fn install_bounds(&mut self, asset: u32, bounds: Option<Bounds>) {
        let d = &mut self.data;
        if let Some(b) = bounds {
            d.model_bounds.insert(asset, b);
        } else {
            d.model_bounds.remove(&asset);
        }
        for j in 0..d.models.len() {
            let (id, index) = d.models[j];
            if index == asset {
                if let Some(i) = d.resolve(id) {
                    d.nodes[i].shape = bounds;
                    d.queue(i);
                }
            }
        }
    }
    pub fn frame(
        &mut self,
        time: f64,
        dt: f32,
        commands: &[Command],
        physics: &mut impl Physics,
    ) -> Snapshot<'_> {
        self.evaluate(time, dt, commands, physics, &mut Rest)
    }
    pub fn evaluate(
        &mut self,
        time: f64,
        dt: f32,
        commands: &[Command],
        physics: &mut impl Physics,
        poses: &mut impl ModelPoses,
    ) -> Snapshot<'_> {
        let dt = if dt.is_finite() { dt.clamp(0., 1.) } else { 0. };
        let d = &mut self.data;
        d.added.clear();
        d.removed.clear();
        d.changed.clear();
        let mut rejected = 0;
        for &cmd in commands {
            if d.command(cmd, time, self.limits.nodes).is_none() {
                rejected += 1;
            }
        }
        d.physics.clear();
        physics.step(dt, commands, &mut d.physics);
        for j in 0..d.physics.len() {
            let (id, pose) = d.physics[j];
            if let Some(i) = d.resolve(id) {
                d.nodes[i].pose = pose;
                d.queue(i);
            }
        }
        d.model_changes.clear();
        poses.evaluate(dt, &d.models, &mut d.model_changes);
        for j in 0..d.model_changes.len() {
            let (id, bounds) = d.model_changes[j];
            if let Some(i) = d.resolve(id) {
                d.nodes[i].shape = Some(bounds);
                d.queue(i)
            }
        }
        d.advance(time);
        d.update(time as f32);
        if d.bodies.present() {
            let mut bodies = std::mem::take(&mut d.bodies);
            bodies.advance(d, self.trust, dt, time as f32);
            d.bodies = bodies;
        }
        if !d.navigation_faces.is_empty() {
            d.navigation_dirty |= d.changed.iter().any(|i| d.navigation_faces.contains_key(i));
        }
        let mut left = self.trust.particles();
        for (id, e) in &mut d.emitters {
            let p = &d.placed[id.index as usize];
            if p.shown {
                e.advance(dt, p.world, left);
                left = left.saturating_sub(e.len())
            }
        }
        d.snapshot(rejected)
    }
    pub fn snapshot(&self) -> Snapshot<'_> {
        self.data.snapshot(0)
    }
}
impl Tables {
    fn snapshot(&self, rejected: usize) -> Snapshot<'_> {
        Snapshot {
            data: self,
            changed: &self.changed,
            added: &self.added,
            removed: &self.removed,
            moving: self.physics_awake || !self.movements.is_empty(),
            tweening: !self.tweens.is_empty(),
            rejected,
        }
    }
    fn id(&self, i: usize) -> Id {
        Id {
            index: i as u32,
            generation: self.links[i].generation,
        }
    }
    fn resolve(&self, id: Id) -> Option<usize> {
        let i = id.index as usize;
        let l = self.links.get(i)?;
        (l.alive && l.generation == id.generation).then_some(i)
    }
    fn parent(&self, id: Option<Id>) -> Option<usize> {
        match id {
            Some(h) => self.resolve(h),
            None => Some(NONE),
        }
    }
    fn queue(&mut self, i: usize) {
        if !self.links[i].queued {
            self.links[i].queued = true;
            self.roots.push(i)
        }
    }
    fn group(&mut self, mut i: usize) {
        while i != NONE && self.nodes[i].shape.is_none() && !self.links[i].aggregate {
            self.links[i].aggregate = true;
            self.groups.push(i);
            i = self.links[i].parent;
        }
    }
    fn unlink(&mut self, i: usize) {
        let Link {
            parent, prev, next, ..
        } = self.links[i];
        if prev != NONE {
            self.links[prev].next = next;
        } else if parent != NONE {
            self.links[parent].first = next;
        }
        if next != NONE {
            self.links[next].prev = prev;
        }
        self.group(parent);
    }
    fn link(&mut self, i: usize, p: usize) {
        self.links[i].parent = p;
        self.links[i].prev = NONE;
        self.links[i].next = if p == NONE { NONE } else { self.links[p].first };
        if p != NONE {
            let first = self.links[p].first;
            if first != NONE {
                self.links[first].prev = i;
            }
            self.links[p].first = i;
        }
        self.queue(i)
    }
    fn stop_motion(&mut self, i: usize) {
        let j = std::mem::replace(&mut self.links[i].motion, NONE);
        if j != NONE {
            self.movements.swap_remove(j);
            if let Some(&(k, _)) = self.movements.get(j) {
                self.links[k].motion = j;
            }
        }
    }
    fn stop_tween(&mut self, i: usize) {
        let j = std::mem::replace(&mut self.links[i].tween, NONE);
        if j != NONE {
            self.tweens.swap_remove(j);
            if let Some(&(k, _)) = self.tweens.get(j) {
                self.links[k].tween = j;
            }
        }
    }
    fn command(&mut self, c: Command, time: f64, limit: usize) -> Option<()> {
        match c {
            Command::Game(_) => (),
            Command::AuthoredEmitter(key, spec) => {
                self.command(
                    Command::Emitter(*self.authored.get(&key)?, Some(spec)),
                    time,
                    limit,
                )?;
            }
            Command::Sync(authored) => {
                let parent = match authored.parent {
                    Some(key) => Some(*self.authored.get(&key)?),
                    None => None,
                };
                let id = if let Some(&id) = self.authored.get(&authored.key) {
                    let i = self.resolve(id)?;
                    if self.links[i].parent != self.parent(parent)? {
                        self.command(Command::Parent(id, parent), time, limit)?;
                    }
                    let (duration, curve) = authored.animation;
                    if duration > 0. {
                        let active = self.tweens.get(self.links[i].tween);
                        let shown = self.nodes[i].pose;
                        let target = active.map_or(shown, |(_, t)| t.to);
                        self.nodes[i] = Node { pose: shown, ..authored.node };
                        self.queue(i);
                        if target != authored.node.pose {
                            self.command(Command::Tween(id, authored.node.pose, duration, curve), time, limit)?;
                        }
                    } else {
                        self.command(Command::Set(id, authored.node), time, limit)?;
                    }
                    id
                } else {
                    self.command(Command::Add(parent, authored.node), time, limit)?;
                    let id = *self.added.last()?;
                    let i = id.index as usize;
                    if self.keys.len() <= i {
                        self.keys.resize(i + 1, None);
                    }
                    self.keys[i] = Some(authored.key);
                    self.authored.insert(authored.key, id);
                    id
                };
                if let Some(style) = authored.panel {
                    if let Some((_, p)) = self.panels.iter_mut().find(|p| p.0 == id) {
                        *p = style;
                    } else {
                        self.panels.push((id, style));
                    }
                } else if !self.panels.is_empty() {
                    self.panels.retain(|p| p.0 != id);
                }
                let index = id.index as usize;
                if let Some(order) = authored.navigation_order {
                    self.navigation_dirty |=
                        self.navigation_faces.insert(index, order) != Some(order);
                } else {
                    self.navigation_dirty |= self.navigation_faces.remove(&index).is_some();
                }
                self.command(Command::Move(id, authored.motion), time, limit)?;
                self.command(Command::Surface(id, authored.surface), time, limit)?;
                self.command(Command::Lamp(id, authored.light), time, limit)?;
                if !authored.emitter && !self.emitters.is_empty() {
                    self.command(Command::Emitter(id, None), time, limit)?;
                }
                if authored.model.is_some()
                    || self
                        .model_slots
                        .get(id.index as usize)
                        .is_some_and(Option::is_some)
                {
                    self.command(Command::Model(id, authored.model), time, limit)?;
                    if authored.model.is_none() {
                        self.nodes[id.index as usize].shape = authored.node.shape;
                    }
                }
            }
            Command::Detach(key) => {
                let id = *self.authored.get(&key)?;
                self.command(Command::Parent(id, None), time, limit)?;
            }
            Command::Forget(key) => {
                let id = *self.authored.get(&key)?;
                self.command(Command::Remove(id), time, limit)?;
            }
            Command::Tag(id, tag) => {
                let i = self.resolve(id)?;
                if self.tags.len() <= i {
                    self.tags.resize(i + 1, None)
                }
                self.tags[i] = tag;
            }
            Command::Surface(id, surface) => {
                let i = self.resolve(id)?;
                if self.surfaces.len() <= i {
                    self.surfaces.resize(i + 1, None)
                }
                self.surfaces[i] = surface;
                self.queue(i)
            }
            Command::Model(id, asset) => {
                let i = self.resolve(id)?;
                if self.model_slots.len() <= i {
                    self.model_slots.resize(i + 1, None);
                }
                let previous = self.model_slots[i];
                self.model_slots[i] = asset;
                if let Some(b) = asset.and_then(|k| self.model_bounds.get(&k)) {
                    self.nodes[i].shape = Some(*b);
                } else if previous.is_some_and(|k| self.model_bounds.contains_key(&k)) {
                    self.nodes[i].shape = None;
                }
                if let Some(a) = asset {
                    if let Some(pair) = self.models.iter_mut().find(|x| x.0 == id) {
                        pair.1 = a
                    } else {
                        self.models.push((id, a))
                    }
                } else {
                    self.models.retain(|x| x.0 != id)
                }
                self.queue(i)
            }
            Command::Emitter(id, spec) => {
                self.resolve(id)?;
                if let Some(s) = spec {
                    if let Some((_, e)) = self.emitters.iter_mut().find(|x| x.0 == id) {
                        e.update(s)
                    } else if self.emitters.len() < 16 {
                        self.emitters.push((id, Emitter::new(s)))
                    } else {
                        return None;
                    }
                } else {
                    self.emitters.retain(|x| x.0 != id)
                }
            }
            Command::Lamp(id, lamp) => {
                self.resolve(id)?;
                if let Some(l) = lamp {
                    if let Some(pair) = self.lamps.iter_mut().find(|x| x.0 == id) {
                        pair.1 = l
                    } else {
                        self.lamps.push((id, l))
                    }
                } else {
                    self.lamps.retain(|x| x.0 != id)
                }
            }
            Command::Add(parent, n) => {
                let p = self.parent(parent)?;
                let i = if let Some(i) = self.free.pop() {
                    let g = self.links[i].generation.checked_add(1)?;
                    self.links[i] = Link::new(g);
                    self.placed[i] = Placed::default();
                    self.nodes[i] = n;
                    i
                } else {
                    let i = self.links.len();
                    if i >= limit {
                        return None;
                    }
                    self.links.push(Link::new(1));
                    self.nodes.push(n);
                    self.placed.push(Placed::default());
                    i
                };
                self.link(i, p);
                self.added.push(self.id(i))
            }
            Command::Remove(id) => {
                let i = self.resolve(id)?;
                self.unlink(i);
                self.stack.push(i);
                while let Some(j) = self.stack.pop() {
                    let mut child = self.links[j].first;
                    while child != NONE {
                        self.stack.push(child);
                        child = self.links[child].next;
                    }
                    self.stop_tween(j);
                    self.stop_motion(j);
                    self.removed.push(self.id(j));
                    self.navigation_dirty |= self.navigation_faces.remove(&j).is_some();
                    if let Some(s) = self.model_slots.get_mut(j) {
                        *s = None;
                    }
                    if let Some(key) = self.keys.get_mut(j).and_then(Option::take) {
                        self.authored.remove(&key);
                    }
                    if let Some(surface) = self.surfaces.get_mut(j) {
                        *surface = None
                    }
                    if let Some(t) = self.tags.get_mut(j) {
                        *t = None
                    }
                    self.links[j].alive = false;
                    if self.links[j].generation != u32::MAX {
                        self.free.push(j);
                    }
                }
                self.models
                    .retain(|(id, _)| self.links[id.index as usize].alive);
                self.lamps
                    .retain(|(id, _)| self.links[id.index as usize].alive);
                self.panels
                    .retain(|(id, _)| self.links[id.index as usize].alive);
                self.emitters
                    .retain(|(id, _)| self.links[id.index as usize].alive);
            }
            Command::Parent(id, parent) => {
                let i = self.resolve(id)?;
                let p = self.parent(parent)?;
                let mut a = p;
                while a != NONE {
                    if a == i {
                        return None;
                    }
                    a = self.links[a].parent;
                }
                self.unlink(i);
                self.link(i, p);
            }
            Command::Set(id, n) => {
                let i = self.resolve(id)?;
                self.stop_tween(i);
                self.nodes[i] = n;
                self.queue(i);
            }
            Command::Show(id, visible) => {
                let i = self.resolve(id)?;
                if self.nodes[i].visible != visible {
                    self.nodes[i].visible = visible;
                    self.queue(i);
                }
            }
            Command::Move(id, m) => {
                let i = self.resolve(id)?;
                self.stop_motion(i);
                if let Some(m) = m {
                    self.links[i].motion = self.movements.len();
                    self.movements.push((i, m));
                }
                self.queue(i);
            }
            Command::Tween(id, to, duration, curve) => {
                let curve = curve
                    .filter(|c| c.duration > 0. && c.kind != CurveKind::Preset(Preset::Default))
                    .map(|mut c| {
                        c.delay = c.delay.min(10.).max(0.);
                        c.duration = c.duration.min(10.);
                        c
                    });
                let duration = curve.map_or(duration.min(10.), |c| c.delay + c.duration);
                let i = self.resolve(id)?;
                let end = self.links[i].tween_end;
                let start = if self.links[i].tween == NONE && end >= 0. && time >= end
                    && curve.is_some_and(|c| c.kind == CurveKind::Preset(Preset::Linear)
                        && time - end < c.duration.min(0.25))
                {
                    end
                } else {
                    time
                };
                self.stop_tween(i);
                self.links[i].tween = self.tweens.len();
                self.tweens.push((
                    i,
                    Tween {
                        from: self.nodes[i].pose,
                        to,
                        start,
                        duration,
                        curve,
                    },
                ));
            }
        }
        Some(())
    }
    fn advance(&mut self, time: f64) {
        for j in 0..self.movements.len() {
            self.queue(self.movements[j].0);
        }
        for j in (0..self.tweens.len()).rev() {
            let (i, t) = &self.tweens[j];
            let i = *i;
            let p = if t.duration > 0. {
                (time - t.start) / t.duration
            } else {
                1.
            };
            if p >= 1. {
                self.nodes[i].pose = t.to;
                self.links[i].tween_end = t.start + t.duration;
                self.stop_tween(i);
            } else {
                let x = p.clamp(0., 1.) as f32;
                let k = if let Some(c) = t.curve {
                    c.progress(time - t.start) as f32
                } else if x < 0.5 {
                    4. * x * x * x
                } else {
                    1. - (-2. * x + 2.).powf(3.) / 2.
                };
                self.nodes[i].pose = t.from.interpolate(t.to, k);
            }
            self.queue(i);
        }
    }
    fn update(&mut self, time: f32) {
        for j in 0..self.roots.len() {
            let i = self.roots[j];
            if !self.links[i].alive || !self.links[i].queued {
                continue;
            }
            let mut a = self.links[i].parent;
            while a != NONE && !self.links[a].queued {
                a = self.links[a].parent;
            }
            if a != NONE {
                continue;
            }
            self.stack.push(i);
            while let Some(k) = self.stack.pop() {
                let l = &mut self.links[k];
                l.queued = false;
                l.marked = true;
                let p = l.parent;
                let mut child = l.first;
                let n = self.nodes[k];
                let pose = if l.motion == NONE {
                    n.pose
                } else {
                    self.movements[l.motion].1.apply(n.pose, time)
                };
                let local = pose.matrix();
                let id = Id { index: k as u32, generation: l.generation };
                let world = if let Some(world) = self.driven.get(&id) {
                    *world
                } else if p == NONE {
                    local
                } else {
                    multiply(self.placed[p].world, local)
                };
                let shown = n.visible && (p == NONE || self.placed[p].shown);
                let out = &mut self.placed[k];
                out.world = world;
                out.shown = shown;
                out.bounds = n.shape.filter(|_| shown).map(|b| {
                    let mut m = world;
                    for (col, s) in m.iter_mut().zip(n.size) {
                        *col = scale(*col, s);
                    }
                    out.instance = m;
                    b.placed(m)
                });
                self.changed.push(k);
                self.group(p);
                while child != NONE {
                    self.stack.push(child);
                    child = self.links[child].next;
                }
            }
        }
        self.roots.clear();
        for j in 0..self.groups.len() {
            let i = self.groups[j];
            if !self.links[i].alive || !self.links[i].aggregate {
                continue;
            }
            let mut k = i;
            let start = self.stack.len();
            while k != NONE && self.links[k].aggregate {
                self.links[k].aggregate = false;
                self.stack.push(k);
                k = self.links[k].parent;
            }
            self.stack[start..].reverse();
        }
        self.groups.clear();
        while let Some(i) = self.stack.pop() {
            if self.nodes[i].shape.is_some() {
                continue;
            }
            let mut b: Option<Bounds> = None;
            let mut k = self.links[i].first;
            while k != NONE {
                if let Some(other) = self.placed[k].bounds {
                    b = Some(b.map_or(other, |a| a.union(other)));
                }
                k = self.links[k].next;
            }
            self.placed[i].bounds = b;
            if !self.links[i].marked {
                self.changed.push(i);
                self.links[i].marked = true;
            }
        }
        for &i in &self.changed {
            self.links[i].marked = false;
        }
    }
}
