pub mod plans;
mod commands;
mod confetti;
mod grab;
pub(crate) mod events;
mod layers;
mod tiles;
mod camera;
pub(super) use tiles::{MapSource, Material};
pub(in crate::display) mod letters;
mod movement;
pub(in crate::display) mod links;
mod platformer;
pub(in crate::display) mod soft;
use self::layers::{LayerNames, Layers, Sides};
use super::{Frame, InstanceId, Map};
use crate::display::effects::Fields;
use crate::model::Trust;
use crate::values::Result;
use loom_game::FixedClock;
use loom_physics_2d::{
    admission::WorldDef,
    geometry::Geometry,
    math::{PI, Transform, V2},
    types::{BodyDef, BodyType, ShapeDef},
    world::World,
};
use std::sync::Arc;

fn number(f: &Fields<'_>, name: &str, fallback: f32, low: f32, high: f32) -> Result<f32> {
    Ok(f.input(name)?
        .double()
        .filter(|v| v.is_finite())
        .map_or(fallback, |v| (v as f32).clamp(low, high)))
}

fn pair(f: &Fields<'_>, name: &str, fallback: V2, limit: f32) -> Result<V2> {
    let Some(&[x, y]) = f.list(name)? else {
        return Ok(fallback);
    };
    let component = |v, default| {
        f.values.double(v).filter(|n| n.is_finite()).map_or(default, |n| (n as f32).clamp(-limit, limit))
    };
    Ok(V2::new(component(x, fallback.x), component(y, fallback.y)))
}

fn flag(f: &Fields<'_>, name: &str, fallback: bool) -> Result<bool> {
    f.find(name)?.map_or(Ok(fallback), |v| f.values.truth(v))
}

fn body_type(members: &Map<InstanceId, Member>, id: i32) -> Option<BodyType> {
    members.values().find(|m| m.id == id).map(|m| m.body.kind)
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::display) struct Config {
    pairs: events::Pairs,
    layers: Layers,
    pub scale: f32,
    seed: u64,
    gravity: V2,
    bounds: bool,
    paused: bool,
    continuous: bool,
    inertia: f32,
    hz: i64,
    substeps: i32,
    time_scale: f64,
    tick_hz: f64,
    limit: usize,
}

impl Config {
    fn timing(&self, clock: &mut FixedClock, trust: Trust) -> i64 {
        let speed = if trust == Trust::Untrusted { self.time_scale.min(1.) } else { self.time_scale };
        clock.set_hz(self.hz);
        clock.set_max_steps((4 * speed.ceil().max(1.) as i64).min(16));
        clock.set_time_scale(speed);
        let cap = match trust {
            Trust::App => 60.,
            Trust::User => 30.,
            Trust::Untrusted => 15.,
        };
        FixedClock::ticks_every(self.hz, self.tick_hz.min(cap))
    }

    pub(super) fn focused(&self, focused: bool) -> Self {
        let mut config = self.clone();
        config.paused |= config.continuous && !focused;
        config
    }

    pub(in crate::display) fn read(f: &Fields<'_>) -> Result<Self> {
        Ok(Self {
            scale: f
                .length("scale")?
                .filter(|s| (1.0..=1000.0).contains(s))
                .unwrap_or(50.) as f32,
            gravity: pair(f, "gravity", V2::new(0., 1500.), 1e6)?,
            seed: f.input("seed")?.double().filter(|v| v.is_finite())
                .map_or(1, |v| v.abs().clamp(1., 9_007_199_254_740_991.) as u64),
            bounds: flag(f, "bounds", true)?,
            paused: flag(f, "paused", false)?,
            continuous: flag(f, "continuous", false)?,
            inertia: number(f, "inertia", 0., 0., 1.)?,
            pairs: events::Pairs::read(f)?,
            layers: Layers::read(f.find("layers")?, f.values)?,
            hz: number(f, "hz", 120., 30., 240.)?.round() as i64,
            substeps: number(f, "substeps", 4., 1., 8.)? as i32,
            tick_hz: f.input("tickHz")?.double().unwrap_or(60.),
            time_scale: f
                .input("timeScale")?
                .double()
                .filter(|v| v.is_finite())
                .unwrap_or(1.)
                .clamp(0., 8.),
            limit: number(f, "maxBodies", 4000., 0., 4000.)? as usize,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Circle,
    Capsule,
    Rounded,
    Box,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::display) struct Body {
    kind: BodyType,
    drag: bool,
    break_impulse: f32,
    platformer: Option<platformer::Spec>,
    shape: Option<Shape>,
    radius: Option<f32>,
    velocity: V2,
    spin: f32,
    linear: f32,
    angular: f32,
    fixed: bool,
    gravity: f32,
    density: f32,
    friction: f32,
    restitution: f32,
    rolling: f32,
    bullet: bool,
    sensor: bool,
    events: bool,
    one_way: bool,
    collide: bool,
    sides: Sides,
}

impl Body {
    pub(in crate::display) fn read(f: &Fields<'_>) -> Result<Self> {
        let name = f.input("type")?;
        let kind = match name.text() {
            Some("static" | "sensor") => BodyType::Static,
            Some("kinematic" | "platformer") => BodyType::Kinematic,
            _ => BodyType::Dynamic,
        };
        let (density, friction, restitution) = match f.input("material")?.text() {
            Some("rubber") => (1.1, 0.85, 0.78),
            Some("ice") => (0.92, 0.025, 0.08),
            Some("wood") => (0.65, 0.55, 0.22),
            Some("metal") => (7.8, 0.35, 0.15),
            Some("jelly") => (1., 0.75, 0.05),
            _ => (1., 0.6, 0.),
        };
        let shape = f.input("shape")?;
        Ok(Self {
            kind,
            drag: flag(f, "drag", false)?,
            break_impulse: number(f, "breakImpulse", f32::from(name.text() == Some("breakable")), 0., 1e6)?,
            platformer: if name.text() == Some("platformer") { Some(platformer::Spec::read(f)?) } else { None },
            shape: shape.text().map(|name| match name {
                "circle" => Shape::Circle,
                "capsule" => Shape::Capsule,
                "rounded" => Shape::Rounded,
                _ => Shape::Box,
            }),
            radius: f.length("radius")?.map(|v| v.max(0.) as f32),
            velocity: pair(f, "velocity", V2::ZERO, 20000.)?,
            spin: number(f, "spin", 0., -7200., 7200.)? * PI / 180.,
            linear: number(f, "linearDamping", 0., 0., 1000.)?,
            angular: number(f, "angularDamping", 0.05, 0., 1000.)?,
            fixed: flag(f, "fixedRotation", false)?,
            gravity: number(f, "gravityScale", 1., -100., 100.)?,
            density: number(f, "density", density, 0.001, 1000.)?,
            friction: number(f, "friction", friction, 0., 10.)?,
            restitution: number(f, "restitution", restitution, 0., 1.5)?,
            sensor: name.text() == Some("sensor") || flag(f, "sensor", false)?,
            events: flag(f, "events", true)?,
            rolling: number(f, "rolling", 0., 0., 10.)?,
            bullet: flag(f, "bullet", false)?,
            one_way: kind == BodyType::Static && flag(f, "oneWay", false)?,
            collide: flag(f, "collide", true)?,
            sides: Sides::read(f)?,
        })
    }
}

impl Body {
    fn geometry(&self, size: [f64; 2], scale: f32, circle: bool, corner: f64) -> Geometry {
        let shape = if self.platformer.is_some() { Some(Shape::Box) } else { self.shape };
        Self::solid(shape, self.radius, size, scale, circle, corner)
    }

    fn solid(shape: Option<Shape>, radius: Option<f32>, size: [f64; 2], scale: f32, circle: bool, corner: f64) -> Geometry {
        let half = size.map(|side| side as f32 / scale / 2.);
        let least = half[0].min(half[1]);
        let boxed = |radius: f32| Geometry::Box {
            half_width: if radius > 0. { (half[0] - radius).max(0.001) } else { half[0] },
            half_height: if radius > 0. { (half[1] - radius).max(0.001) } else { half[1] },
            center: V2::ZERO,
            angle: 0.,
            radius,
        };
        let shape = shape.unwrap_or(match () {
            _ if circle => Shape::Circle,
            _ if corner > 0. => Shape::Rounded,
            _ => Shape::Box,
        });
        match shape {
            Shape::Circle => {
                let radius = radius.map_or(least, |r| r / scale).max(0.001);
                Geometry::Circle { center: V2::ZERO, radius }
            }
            Shape::Capsule => {
                let reach = V2::new(half[0] - least, half[1] - least);
                Geometry::Capsule { a: V2::ZERO - reach, b: reach, radius: least }
            }
            Shape::Rounded => boxed((radius.unwrap_or(corner as f32) / scale).min(least - 0.001).max(0.)),
            Shape::Box => boxed(0.),
        }
    }
}

#[derive(Clone)]
pub(super) struct Item {
    pub body: Body,
    pub links: Option<Arc<Vec<links::Link>>>,
    pub name: u32,
    pub label: Option<Arc<str>>,
    pub circle: bool,
    pub corner: f64,
    pub size: [f64; 2],
    pub layout: [f64; 2],
}

#[derive(Default)]
pub(crate) struct Simulations {
    worlds: Map<InstanceId, Box<Simulation>>,
    order: Vec<InstanceId>,
    pub(super) changed: bool,
    updates: u64,
    last_read: Map<u32, (u64, f64)>,
    first: Option<InstanceId>,
    primary: Option<InstanceId>,
    pub heard: events::Heard,
    host: events::Host,
    host_tick: bool,
    pending_tick: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicsTicks {
    pub time: f64,
    pub interval: f64,
    pub count: usize,
}

impl super::Scene {
    pub(crate) fn physics_worlds(&self) -> Option<Arc<std::sync::Mutex<Simulations>>> {
        let held = self.simulations.lock().is_ok_and(|sims| !sims.worlds.is_empty());
        held.then(|| self.simulations.clone())
    }

    pub fn physics_keys(&self, keys: &std::collections::BTreeSet<String>) -> bool {
        let Ok(mut sims) = self.simulations.lock() else { return false };
        let input = loom_scene_2d::held_input(keys);
        let mut drives = false;
        for sim in sims.worlds.values_mut() {
            if sim.controllers.iter_mut().any(|controller| controller.keys) {
                sim.held = input;
                drives = true;
            }
        }
        drives
    }

    pub fn body_displacement(&self, id: InstanceId) -> Option<[f64; 2]> {
        let sims = self.simulations.lock().ok()?;
        sims.worlds.values().find_map(|sim| {
            let member = sim.members.get(&id)?;
            let delta = sim.world.position(member.id) * sim.config.scale - member.start;
            (delta.x.is_finite() && delta.y.is_finite()).then_some([delta.x.into(), delta.y.into()])
        })
    }

    pub fn take_physics_tick(&self) -> Option<f64> {
        let mut sims = self.simulations.lock().ok()?;
        sims.host_tick = !sims.heard.has("tick");
        sims.pending_tick.take()
    }

    pub(crate) fn physics_drives_clock(&self, ticking: bool) -> bool {
        self.simulations.lock().is_ok_and(|sims| {
            sims.worlds.values().any(|sim| !sim.config.paused && (ticking || sim.config.time_scale > 0.))
        })
    }

    pub fn physics_paused(&self) -> bool {
        self.simulations.lock().is_ok_and(|sims| {
            sims.primary.and_then(|id| sims.worlds.get(&id)).is_some_and(|sim| sim.config.paused)
        })
    }

    pub(crate) fn physics_changed(&self) -> bool {
        self.simulations.lock().is_ok_and(|s| s.changed)
    }

    pub(crate) fn host_physics_moving(&self) -> bool {
        self.simulations.lock().is_ok_and(|sims| {
            sims.host_tick && sims.primary.and_then(|id| sims.worlds.get(&id))
                .is_some_and(|sim| !sim.config.paused && sim.config.time_scale > 0.)
        })
    }

    pub fn physics_stats(&self) -> Option<(usize, usize, i64, u64, bool, bool)> {
        let sims = self.simulations.lock().ok()?;
        let sim = sims.primary.and_then(|id| sims.worlds.get(&id));
        Some((
            sims.worlds.len(), sim.map_or(0, |s| s.world.body_count()),
            sim.map_or(0, |s| s.clock.steps()), sims.updates,
            sims.worlds.values().any(|s| s.grab.is_some()),
            sims.worlds.values().any(|s| s.active()),
        ))
    }

    pub fn broken_body(&self, id: InstanceId) -> bool {
        self.simulations.lock().is_ok_and(|sims| sims.worlds.values().any(|s| s.shattered.contains_key(&id)))
    }

    pub fn body_camera(&self, id: InstanceId) -> Option<[f64; 3]> {
        self.simulations.lock().ok()?.worlds.get(&id)?.camera
    }

    pub fn body_pose(&self, id: InstanceId) -> Option<[f64; 4]> {
        self.simulations.lock().ok()?.worlds.values().find_map(|sim| {
            if let Some(member) = sim.members.get(&id) {
                let pose = sim.world.interpolated_transform(member.id, sim.shown_alpha);
                let dx = f64::from(pose.p.x) * f64::from(sim.config.scale) - member.layout[0];
                let dy = f64::from(pose.p.y) * f64::from(sim.config.scale) - member.layout[1];
                return Some([dx, dy, pose.q.x.into(), pose.q.y.into()]);
            }
            sim.softs.iter().find(|soft| soft.id == id).map(|soft| [soft.shift[0], soft.shift[1], 1., 0.])
        })
    }

    pub fn physics_ticks(&self, now: f64) -> Option<PhysicsTicks> {
        let sims = self.simulations.lock().ok()?;
        let sim = sims.worlds.get(&sims.primary?)?;
        Some(sim.ticks(now))
    }
}

struct Simulation {
    config: Config,
    camera: Option<[f64; 3]>,
    tracking: Option<Box<camera::Tracking>>,
    size: [f64; 2],
    names: LayerNames,
    world: World,
    maps: Vec<Arc<std::sync::Mutex<loom_scene_2d::Tiles>>>,
    controllers: loom_scene_2d::Controllers,
    held: loom_game::PlatformerInput,
    clock: FixedClock,
    tick_every: i64,
    time: f64,
    members: Map<InstanceId, Member>,
    fragile: Map<i32, (InstanceId, f32)>,
    shattered: Map<InstanceId, (Body, bool)>,
    drawn: bool,
    reset_pending: bool,
    refused_at_limit: bool,
    joints: usize,
    joint_limit: usize,
    limit: usize,
    order: u64,
    ties: Vec<links::Tie>,
    untied: bool,
    ground: Option<i32>,
    softs: Vec<soft::Soft>,
    soft_limit: usize,
    soft_time: f64,
    soft_alpha: f32,
    heard: events::Heard,
    was_awake: bool,
    last_tick: f64,
    drives: std::collections::BTreeMap<i32, movement::Drive>,
    arrivals: Vec<Arc<str>>,
    grab: Option<grab::Grab>,
    confetti: confetti::Confetti,
    letters: Map<InstanceId, letters::Set>,
    shown_alpha: f32,
    scroll: Option<[f64; 2]>,
    started: bool,
}

struct Member {
    id: i32,
    order: u64,
    drawn: bool,
    body: Body,
    size: [f64; 2],
    geometry: Geometry,
    sides: (u32, u32),
    name: Option<u32>,
    label: Option<Arc<str>>,
    circle: bool,
    links: Option<Arc<Vec<links::Link>>>,
    tied: bool,
    broken: u16,
    start: V2,
    layout: [f64; 2],
    awake: bool,
}

impl Simulations {
    pub(super) fn begin(
        &mut self,
        id: InstanceId,
        frame: Frame,
        config: Config,
        trust: Trust,
        time: f64,
    ) {
        if !time.is_finite() || self.worlds.len() >= 16 && !self.worlds.contains_key(&id) {
            return;
        }
        let size = [frame.width, frame.height];
        self.updates = self.updates.wrapping_add(1);
        self.first.get_or_insert(id);
        if !self.order.contains(&id) {
            self.order.push(id);
        }
        let sim = self
            .worlds
            .entry(id)
            .or_insert_with(|| Box::new(Simulation::new(config.clone(), size, trust, time)));
        if sim.config.paused != config.paused {
            sim.config.paused = config.paused;
            sim.time = time;
        }
        if (sim.config.hz, sim.config.tick_hz, sim.config.time_scale) != (config.hz, config.tick_hz, config.time_scale) {
            sim.tick_every = config.timing(&mut sim.clock, trust);
            sim.config.hz = config.hz;
            sim.config.tick_hz = config.tick_hz;
            sim.config.time_scale = config.time_scale;
        }
        if sim.reset_pending || sim.config != config || sim.size != size || time < sim.time {
            sim.release_maps();
            **sim = Simulation::new(config, size, trust, time);
        }
        sim.camera = None;
        sim.drawn = true;
        sim.heard = self.host.hearing(self.heard);
        if let Some((due, elapsed)) = sim.wind(time) {
            for _ in 0..due {
                sim.step();
            }
            sim.step_softs(elapsed);
            sim.show();
        } else if sim.started && !sim.config.paused {
            sim.show();
        }
    }

    pub(super) fn set_camera(&mut self, id: InstanceId, camera: [f64; 3]) {
        if let Some(sim) = self.worlds.get_mut(&id) { sim.camera = Some(camera); }
    }

    pub(super) fn follow_scroll(&mut self, id: InstanceId, tree: &crate::layout::tree::Tree, mut at: u32) {
        let Some(sim) = self.worlds.get_mut(&id).filter(|s| s.config.inertia > 0.) else { return };
        let mut offset = [0.; 2];
        while at != crate::layout::tree::NIL {
            let here = tree.offset(at);
            offset[0] += here.x;
            offset[1] += here.y;
            at = tree.n(at).parent;
        }
        let Some(old) = sim.scroll.replace(offset) else { return };
        if old == offset { return; }
        let delta = |i: usize| ((offset[i] - old[i]) * f64::from(sim.config.inertia)).clamp(-40., 40.) as f32;
        let shift = V2::new(delta(0), delta(1)) / sim.config.scale;
        for m in sim.members.values().filter(|m| m.body.kind == BodyType::Dynamic && m.links.is_some()) {
            sim.world.set_transform(m.id, sim.world.position(m.id) + shift, sim.world.angle(m.id));
            sim.world.wake(m.id);
        }
    }

    pub(super) fn skips(&mut self, world: InstanceId, id: InstanceId, body: &Body) -> bool {
        let Some(sim) = self.worlds.get_mut(&world) else { return false };
        let Some((old, drawn)) = sim.shattered.get_mut(&id) else { return false };
        if old != body {
            sim.shattered.remove(&id);
            return false;
        }
        *drawn = true;
        true
    }

    pub(super) fn place(
        &mut self,
        world: InstanceId,
        id: InstanceId,
        item: Item,
        position: V2,
        angle: f32,
    ) -> Option<Transform> {
        let sim = self.worlds.get_mut(&world)?;
        if sim.members.get(&id).is_some_and(|m| m.body != item.body || m.size != item.size) {
            sim.remove(id);
        }
        let start = position * sim.config.scale;
        let Some(member) = sim.members.get_mut(&id) else {
            let index = sim.add(id, item, position, angle)?;
            return Some(sim.world.interpolated_transform(index, sim.shown_alpha));
        };
        let index = member.id;
        member.drawn = true;
        member.name = name(item.name);
        member.label = item.label;
        let relinked = member.links != item.links;
        let shifted = member.layout != item.layout && item.links.is_some();
        let moved = member.start != start;
        (member.start, member.layout) = (start, item.layout);
        if relinked {
            member.links = item.links;
            member.broken = 0;
            sim.untie(|owner, _| owner == index);
            if let Some(member) = sim.members.get_mut(&id) {
                member.tied = member.links.is_none();
                sim.untied |= !member.tied;
            }
        } else if shifted {
            sim.follow_layout(index, start);
        }
        let displaced = match item.body.kind {
            BodyType::Static => sim.world.position(index) != position,
            BodyType::Kinematic => moved && item.body.platformer.is_none(),
            BodyType::Dynamic => false,
        };
        if displaced {
            sim.world.set_transform(index, position, sim.world.angle(index));
            sim.wake_softs();
        }
        Some(sim.world.interpolated_transform(index, sim.shown_alpha))
    }

    pub(super) fn place_soft(
        &mut self,
        world: InstanceId,
        id: InstanceId,
        spec: &Arc<soft::Spec>,
        size: [f64; 2],
        layout: [f64; 2],
        offset: [f64; 2],
    ) -> Option<soft::Placed> {
        let start = V2::new((layout[0] + offset[0]) as f32, (layout[1] + offset[1]) as f32);
        self.worlds.get_mut(&world)?.place_soft(id, spec, size, layout, start)
    }

    pub(super) fn connect(&mut self, world: InstanceId, place: impl FnMut(u32) -> Option<V2>) {
        if let Some(sim) = self.worlds.get_mut(&world) {
            sim.release();
            sim.tie(place);
        }
    }

    pub(super) fn chains(&self, world: InstanceId) -> impl Iterator<Item = links::Chain> + '_ {
        self.worlds.get(&world).into_iter().flat_map(|sim| sim.chains())
    }

    pub(super) fn softs(&self, world: InstanceId) -> impl Iterator<Item = (InstanceId, soft::Form<'_>)> {
        self.worlds.get(&world).into_iter().flat_map(|sim| sim.softs.iter().rev().map(|soft| (soft.id, soft.form())))
    }

    pub(super) fn finish(&mut self) -> bool {
        let mut moving = false;
        self.primary = self.first.take();
        self.worlds.retain(|_, sim| {
            if !std::mem::take(&mut sim.drawn) {
                sim.release_maps();
                return false;
            }
            sim.release();
            sim.release_letters();
            if std::mem::take(&mut sim.refused_at_limit) && sim.has_space() {
                self.changed = true;
                moving = true;
            }
            if sim.camera.is_none() { sim.tracking = None; }
            sim.shattered.retain(|_, (_, drawn)| std::mem::take(drawn));
            for m in sim.members.values_mut() {
                m.drawn = false;
            }
            for soft in &mut sim.softs {
                soft.drawn = false;
            }
            let active = sim.active();
            if active {
                sim.started = true;
            }
            moving |= active && sim.config.time_scale > 0.;
            true
        });
        self.order.retain(|id| self.worlds.contains_key(id));
        moving
    }
}

impl Simulation {
    fn active(&self) -> bool {
        !self.config.paused && (self.world.awake_body_count() > 0 || self.softs_move()
            || self.tracking.as_ref().is_some_and(|t| t.state.moving() || t.reaim || t.pending > 0.)
            || self.heard.keeps_time() || self.held != Default::default()
            || self.controllers.iter().any(|c| c.input != Default::default() || c.state.velocity != [0.; 2]
                || !c.state.grounded && self.world.def().gravity.y * c.gravity_scale != 0.)
            || !self.drives.is_empty() || self.confetti.active() || self.letters_active())
    }

    fn wind(&mut self, time: f64) -> Option<(i64, f64)> {
        let past = time - std::mem::replace(&mut self.time, time);
        if self.config.paused || past <= 0. {
            return None;
        }
        let elapsed = past.min(0.25) * self.clock.time_scale();
        Some((self.clock.advance(past), elapsed))
    }

    fn step(&mut self) {
        self.confetti.step(self.clock.dt() as f32, &self.config, self.size[1]);
        self.drive(false);
        self.step_controllers();
        self.couple(self.clock.dt() as f32);
        self.world.step(self.clock.dt() as f32, self.config.substeps);
        self.drive(true);
        self.break_ties();
        self.step_camera();
    }

    fn show(&mut self) {
        let sleeping = self.world.is_sleeping() && !self.softs_move();
        self.shown_alpha = if sleeping { 1. } else { self.clock.alpha() };
        self.step_letters();
        self.started &= !sleeping || self.letters_active();
    }

    fn ticks(&self, now: f64) -> PhysicsTicks {
        let mut clock = self.clock.clone();
        let due = if self.config.paused || !now.is_finite() || now <= self.time {
            0
        } else {
            clock.advance(now - self.time)
        };
        PhysicsTicks {
            time: (clock.time() * 10_000.).round() / 10_000.,
            interval: self.tick_every as f64 / clock.hz() as f64,
            count: (clock.steps() - due..clock.steps())
                .filter(|tick| tick % self.tick_every == 0)
                .count(),
        }
    }

    fn new(config: Config, size: [f64; 2], trust: Trust, time: f64) -> Self {
        let (limit, joint_limit) = match trust {
            Trust::Untrusted => (200, 100),
            Trust::User => (1000, 1000),
            Trust::App => (4000, 4000),
        };
        let mut clock = FixedClock::new(config.hz, 4);
        let tick_every = config.timing(&mut clock, trust);
        let mut world = World::new(WorldDef {
            gravity: config.gravity / config.scale,
            max_bodies: limit + 2,
            ..WorldDef::default()
        });
        if config.bounds && size[0] > 0. && size[1] > 0. {
            let w = size[0] as f32 / config.scale;
            let h = size[1] as f32 / config.scale;
            let id = world.create_body(&BodyDef::new(BodyType::Static, V2::ZERO));
            if world.is_valid(id) {
                for (x, y, hw, hh) in [
                    (w / 2., h + 1., w / 2. + 2., 1.),
                    (w / 2., -1., w / 2. + 2., 1.),
                    (-1., h / 2., 1., h / 2. + 2.),
                    (w + 1., h / 2., 1., h / 2. + 2.),
                ] {
                    world.add_shape(
                        id,
                        &Geometry::Box {
                            half_width: hw,
                            half_height: hh,
                            center: V2::new(x, y),
                            radius: 0.,
                            angle: 0.,
                        },
                        &ShapeDef::default(),
                    );
                }
            }
        }
        Self {
            camera: None,
            tracking: None,
            names: LayerNames::declared(&config.layers),
            size,
            world,
            maps: Vec::new(),
            controllers: Default::default(),
            held: Default::default(),
            tick_every,
            clock,
            time,
            members: Map::default(),
            fragile: Map::default(),
            shattered: Map::default(),
            drawn: true,
            reset_pending: false,
            refused_at_limit: false,
            joints: 0,
            joint_limit,
            limit: limit as usize,
            order: 0,
            ties: Vec::new(),
            untied: false,
            ground: None,
            softs: Vec::new(),
            soft_limit: if trust == Trust::Untrusted { 96 } else { 384 },
            soft_time: 0.,
            soft_alpha: 1.,
            drives: Default::default(),
            arrivals: Vec::new(),
            grab: None,
            scroll: None,
            confetti: confetti::Confetti::new(trust, config.seed),
            letters: Map::default(),
            shown_alpha: 1.,
            started: false,
            heard: Default::default(),
            was_awake: false,
            last_tick: time,
            config,
        }
    }

    fn release(&mut self) {
        let left: Vec<_> = self.members.iter().filter(|(_, m)| !m.drawn).map(|(&id, _)| id).collect();
        for id in left {
            self.remove(id);
        }
        self.softs.retain(|soft| soft.drawn);
    }

    fn remove(&mut self, id: InstanceId) {
        if self.grab.as_ref().is_some_and(|g| g.body == Some(id)) {
            self.release_grab();
        }
        if let Some(m) = self.members.remove(&id) {
            self.fragile.remove(&m.id);
            self.drives.remove(&m.id);
            self.controllers.remove(m.id);
            self.untie(|owner, target| owner == m.id || target == Some(m.id));
            self.world.destroy_body(m.id);
        }
    }

    fn has_space(&self) -> bool {
        self.members.len() + self.letter_count() < self.config.limit.min(self.limit)
    }

    fn add(&mut self, key: InstanceId, item: Item, position: V2, angle: f32) -> Option<i32> {
        let Item { body, links, label, circle, corner, size, layout, .. } = item;
        if !(size[0] > 0. && size[1] > 0.) {
            return None;
        }
        if !self.has_space() {
            self.refused_at_limit = true;
            return None;
        }
        let s = self.config.scale;
        let geometry = body.geometry(size, s, circle, corner);
        let id = self.world.create_body(&body.definition(position, angle, s));
        if !self.world.is_valid(id) {
            return None;
        }
        let sides = if body.collide { body.sides.bits(&mut self.names) } else { (0x40000000, 0) };
        let shape = body.shape(sides, self.heard.contacts());
        if self.world.add_shape(id, &geometry, &shape) < 0 {
            self.world.destroy_body(id);
            return None;
        }
        if let Some(spec) = body.platformer {
            self.attach_controller(spec, id, size, &shape);
        }
        self.order += 1;
        self.untied |= links.is_some();
        if body.break_impulse > 0. { self.fragile.insert(id, (key, body.break_impulse)); }
        self.members.insert(key, Member {
            id,
            order: self.order,
            drawn: true,
            size,
            geometry,
            sides,
            name: name(item.name),
            label,
            circle: body.shape.map_or(circle, |shape| shape == Shape::Circle),
            body,
            tied: links.is_none(),
            links,
            broken: 0,
            start: position * s,
            layout,
            awake: self.world.is_awake(id),
        });
        Some(id)
    }
}

fn name(name: u32) -> Option<u32> {
    (name != crate::layout::tree::NIL).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORLD: InstanceId = InstanceId(1);
    const ITEM: InstanceId = InstanceId(2);
    const FRAME: Frame = Frame {
        x: 0.,
        y: 0.,
        width: 12.,
        height: 12.,
    };

    fn config() -> Config {
        Config {
            gravity: V2::ZERO,
            seed: 1,
            pairs: Default::default(),
            layers: Default::default(),
            scale: 50.,
            bounds: false,
            paused: false,
            continuous: false,
            inertia: 0.,
            hz: 120,
            substeps: 4,
            tick_hz: 30.,
            time_scale: 1.,
            limit: 4000,
        }
    }

    fn moving() -> Body {
        Body {
            kind: BodyType::Dynamic,
            drag: false,
            break_impulse: 0.,
            platformer: None,
            shape: Some(Shape::Rounded),
            radius: Some(2.),
            velocity: V2::new(28., 21.),
            spin: -48. * PI / 180.,
            angular: 5.,
            linear: 0.,
            fixed: false,
            gravity: 1.,
            density: 1.,
            friction: 0.6,
            restitution: 0.,
            rolling: 0.,
            bullet: false,
            sensor: false,
            events: true,
            one_way: false,
            collide: true,
            sides: Sides::all(),
        }
    }

    fn item(links: Option<Vec<links::Link>>) -> Item {
        Item {
            body: moving(),
            links: links.map(Arc::new),
            name: crate::layout::tree::NIL,
            label: None,
            circle: false,
            corner: 0.,
            size: [FRAME.width, FRAME.height],
            layout: [0.; 2],
        }
    }

    fn sample(worlds: &mut Simulations, config: Config, time: f64) -> Transform {
        worlds.begin(WORLD, FRAME, config, Trust::App, time);
        worlds
            .place(WORLD, ITEM, item(None), V2::ZERO, 0.)
            .unwrap()
    }

    #[test]
    fn positional_audio_follows_the_body_relative_to_its_original_offset() {
        let mut sims = Simulations::default();
        sims.begin(WORLD, FRAME, config(), Trust::App, 0.);
        sims.place(WORLD, ITEM, item(None), V2::new(0.5, 0.25), 0.).unwrap();
        let sim = sims.worlds.get_mut(&WORLD).unwrap();
        sim.world.set_transform(sim.members[&ITEM].id, V2::new(1.25, 0.), 0.);
        let scene = super::super::Scene {
            simulations: Arc::new(std::sync::Mutex::new(sims)),
            ..Default::default()
        };
        assert_eq!(scene.body_displacement(ITEM), Some([37.5, -12.5]));
        assert_eq!(scene.body_displacement(WORLD), None);
    }

    #[test]
    fn glides_land_on_the_fixed_step_and_steering_brakes_at_the_destination() {
        let mut sims = Simulations::default();
        let mut body = item(None);
        body.body.kind = BodyType::Kinematic;
        body.body.velocity = V2::ZERO;
        body.body.spin = 0.;
        sims.begin(WORLD, FRAME, config(), Trust::App, 0.);
        sims.place(WORLD, ITEM, body, V2::ZERO, 0.).unwrap();
        let sim = sims.worlds.get_mut(&WORLD).unwrap();
        let id = sim.members[&ITEM].id;
        sim.glide(id, 100., 50., 0.5);
        for _ in 0..59 { sim.step(); }
        assert!(sim.world.position(id).x < 2.);
        sim.step();
        assert_eq!(sim.world.position(id), V2::new(2., 1.));
        assert_eq!(sim.world.linear_velocity(id), V2::ZERO);
        sim.steer(id, 40., None, 100., 400.);
        for _ in 0..240 { sim.step(); }
        assert!(sim.drives.is_empty());
        assert!((sim.world.position(id).x * 50. - 40.).abs() <= 1.5);
        assert_eq!(sim.world.position(id).y, 1.);
        sim.fling(id, true, 0., 0.);
        assert!((-22. ..= -14.).contains(&sim.world.linear_velocity(id).y));
    }

    #[test]
    fn dragging_a_body_moves_the_joint_and_releases_it_on_drop_or_removal() {
        let mut sims = Simulations::default();
        let mut box_item = item(None);
        box_item.body.drag = true;
        sims.begin(WORLD, FRAME, config(), Trust::App, 0.);
        sims.place(WORLD, ITEM, box_item, V2::new(0.12, 0.12), 0.).unwrap();
        sims.finish();
        let scene = super::super::Scene {
            simulations: Arc::new(std::sync::Mutex::new(sims)),
            ..Default::default()
        };
        let send = |phase: u32, x| scene.physics_pointer(phase | 16, [x, 36.], |_| Some([20., 30.]));
        assert!(send(4, 5.).is_none());
        assert_eq!(send(4, 26.).unwrap().0, "");
        let held = || scene.simulations.lock().unwrap().worlds[&WORLD].grab.as_ref().and_then(|g| g.joint);
        assert!(held().is_some());
        assert_eq!(send(5, 29.).unwrap().0, "");
        assert_eq!(send(5, 34.).unwrap().0, "drag");
        assert_eq!(send(6, 39.).unwrap().0, "drop");
        assert!(held().is_none());
        assert!(send(6, 39.).is_none());
        assert!(send(4, 26.).is_some());
        scene.simulations.lock().unwrap().worlds.get_mut(&WORLD).unwrap().remove(ITEM);
        assert!(held().is_none());
    }

    #[test]
    fn host_ticks_keep_an_empty_physics_container_alive_only_while_enabled() {
        let mut sims = Simulations::default();
        let frame = FRAME;
        let mut cfg = config();
        let id = InstanceId(41);
        sims.begin(id, frame, cfg.clone(), Trust::App, 0.);
        sims.finish();
        let mut scene = super::super::Scene::default();
        scene.simulations = Arc::new(std::sync::Mutex::new(sims));
        assert!(!scene.host_physics_moving());
        assert_eq!(scene.take_physics_tick(), None);
        assert!(scene.host_physics_moving());
        cfg.paused = true;
        scene.simulations.lock().unwrap().begin(id, frame, cfg, Trust::App, 1.);
        assert!(!scene.host_physics_moving());
    }

    #[test]
    fn physics_ticks_report_the_clock_without_consuming_world_steps() {
        let mut worlds = Simulations::default();
        sample(&mut worlds, config(), 0.);
        worlds.finish();
        let first = worlds.worlds[&WORLD].ticks(1. / 60.);
        assert_eq!(
            first,
            PhysicsTicks {
                time: 0.0167,
                interval: 1. / 30.,
                count: 1
            }
        );
        assert_eq!(worlds.worlds[&WORLD].ticks(1. / 60.), first);
        sample(&mut worlds, config(), 1. / 60.);
        worlds.finish();
        assert_eq!(worlds.worlds[&WORLD].ticks(1. / 30.).count, 0);
        assert_eq!(worlds.worlds[&WORLD].ticks(1. / 20.).count, 1);
    }

    #[test]
    fn a_body_only_moves_on_new_ticks_and_the_container_releases_it() {
        let mut worlds = Simulations::default();
        let first = sample(&mut worlds, config(), 0.);
        assert!(worlds.finish());
        let next = sample(&mut worlds, config(), 1. / 60.);
        assert!(worlds.finish());
        assert!(next.p.x > first.p.x && next.q.y < 0.);
        assert_eq!(next, sample(&mut worlds, config(), 1. / 60.));
        assert!(worlds.finish());
        assert_eq!(first, sample(&mut worlds, config(), 0.));
        assert!(worlds.finish());
        assert!(!worlds.finish());
        assert!(worlds.worlds.is_empty());
        let paused = Config {
            paused: true,
            ..config()
        };
        assert_eq!(first, sample(&mut worlds, paused.clone(), 0.));
        assert!(!worlds.finish());
        assert_eq!(first, sample(&mut worlds, paused, 4.));
    }

    #[test]
    fn world_and_document_limits_bound_allocations() {
        for (trust, limit, joints) in [
            (Trust::App, 4000, 4000),
            (Trust::User, 1000, 1000),
            (Trust::Untrusted, 200, 100),
        ] {
            let sim = Simulation::new(config(), [10., 20.], trust, 0.);
            assert_eq!((sim.limit, sim.joint_limit), (limit, joints));
        }
        let mut worlds = Simulations::default();
        worlds.begin(
            WORLD,
            FRAME,
            Config {
                limit: 1,
                ..config()
            },
            Trust::App,
            0.,
        );
        let spring = links::Link::spring(3., 0.83);
        assert!(worlds.place(WORLD, ITEM, item(Some(vec![spring])), V2::ZERO, 0.).is_some());
        worlds.connect(WORLD, |_| None);
        assert_eq!(worlds.worlds[&WORLD].joints, 1);
        assert!(
            worlds
                .place(WORLD, InstanceId(3), item(None), V2::ZERO, 0.)
                .is_none()
        );
        assert!(worlds.finish());
        worlds.begin(
            WORLD,
            FRAME,
            Config {
                limit: 1,
                ..config()
            },
            Trust::App,
            1. / 60.,
        );
        assert!(!worlds.finish());
        assert_eq!(worlds.worlds[&WORLD].joints, 0);
        for i in 1..=17 {
            worlds.begin(InstanceId(i), FRAME, config(), Trust::App, 0.);
        }
        assert_eq!(worlds.worlds.len(), 16);
    }

    const ROOM: Frame = Frame { x: 0., y: 0., width: 200., height: 200. };

    fn falling() -> Config {
        Config { gravity: V2::new(0., 900.), bounds: true, ..config() }
    }

    fn run(worlds: &mut Simulations, frames: usize, mut show: impl FnMut(&mut Simulations)) {
        for frame in 0..frames {
            worlds.begin(WORLD, ROOM, falling(), Trust::App, frame as f64 / 60.);
            show(worlds);
            worlds.connect(WORLD, |_| None);
            worlds.finish();
        }
    }

    #[test]
    fn a_joint_holds_two_bodies_and_leaves_with_either() {
        let mut worlds = Simulations::default();
        let hung = InstanceId(3);
        let part = |name, kind, links| {
            let body = Body { kind, velocity: V2::ZERO, spin: 0., ..moving() };
            Item { body, name, ..item(links) }
        };
        let rope = links::Link::rope(7, 60., 6);
        let mut last = V2::ZERO;
        run(&mut worlds, 240, |worlds| {
            let held = part(7, BodyType::Static, None);
            worlds.place(WORLD, ITEM, held, V2::new(2., 0.5), 0.).unwrap();
            let loose = part(8, BodyType::Dynamic, Some(vec![rope]));
            last = worlds.place(WORLD, hung, loose, V2::new(3., 0.5), 0.).unwrap().p;
        });
        let apart = (last.x - 2.).hypot(last.y - 0.5);
        assert!(apart > 0.95 && apart < 1.1, "{apart}");
        let chain: Vec<_> = worlds.chains(WORLD).collect();
        assert_eq!((chain.len(), chain[0].points.len()), (1, 7));
        assert!((chain[0].points[0][0] - 100.).abs() < 1e-3 && (chain[0].points[0][1] - 25.).abs() < 1e-3);
        worlds.begin(WORLD, ROOM, falling(), Trust::App, 4.);
        worlds.place(WORLD, hung, part(8, BodyType::Dynamic, Some(vec![rope])), V2::new(3., 0.5), 0.);
        worlds.connect(WORLD, |_| None);
        worlds.finish();
        assert_eq!((worlds.chains(WORLD).count(), worlds.worlds[&WORLD].joints), (0, 0));
    }

    #[test]
    fn a_body_takes_the_corners_of_its_element() {
        let of = |shape, corner, circle| Body { shape, radius: None, ..moving() }.geometry([100., 40.], 50., circle, corner);
        let rounded = Geometry::Box { half_width: 0.8, half_height: 0.2, center: V2::ZERO, angle: 0., radius: 0.2 };
        assert_eq!(of(None, 10., false), rounded);
        assert_eq!(of(Some(Shape::Rounded), 10., false), rounded);
        assert!(matches!(of(Some(Shape::Box), 10., false), Geometry::Box { half_width: 1., radius: 0., .. }));
        assert!(matches!(of(None, 10., true), Geometry::Circle { radius: 0.4, .. }));
        assert!(matches!(of(Some(Shape::Capsule), 0., false), Geometry::Capsule { radius: 0.4, .. }));
    }

    #[test]
    fn soft_bodies_fall_to_the_floor_and_rest_on_bodies() {
        use loom_physics::deformables::ParticleKind;
        for kind in [ParticleKind::Soft, ParticleKind::Fluid, ParticleKind::Particles, ParticleKind::Cloth, ParticleKind::Rope] {
            let mut worlds = Simulations::default();
            let spec = Arc::new(soft::Spec::plain(kind));
            let mut shift = [0.; 2];
            run(&mut worlds, 180, |worlds| {
                let shelf = Item { size: [200., 20.], ..item(None) };
                let shelf = Item { body: Body { kind: BodyType::Static, ..moving() }, ..shelf };
                worlds.place(WORLD, ITEM, shelf, V2::new(2., 3.), 0.).unwrap();
                shift = worlds.place_soft(WORLD, InstanceId(5), &spec, [40., 40.], [100., 40.], [0.; 2]).unwrap().shift;
            });
            assert!(shift[1] > 40. && shift[1] < 110., "{kind:?} {shift:?}");
            assert_eq!(worlds.softs(WORLD).count(), 1);
            worlds.begin(WORLD, ROOM, falling(), Trust::App, 3.);
            worlds.connect(WORLD, |_| None);
            assert_eq!(worlds.softs(WORLD).count(), 0);
        }
    }

    #[test]
    fn opening_frame_keeps_shown_alpha_at_one_before_the_first_tick() {
        let angle = -8. * PI / 180.;
        let mut worlds = Simulations::default();
        worlds.begin(WORLD, FRAME, config(), Trust::App, 0.);
        let first = worlds
            .place(WORLD, ITEM, item(None), V2::new(2., 3.), angle)
            .unwrap();
        assert_eq!(first.q, loom_physics_2d::math::rotation(angle));
        assert!(worlds.finish());
        worlds.begin(WORLD, FRAME, config(), Trust::App, 0.);
        let second = worlds
            .place(WORLD, ITEM, item(None), V2::new(2., 3.), angle)
            .unwrap();
        assert_eq!(
            second.q,
            loom_physics_2d::math::nlerp_rotation(first.q, first.q, 0.)
        );
    }
}
