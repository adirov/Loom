use super::*;
use loom_game::{NavShape, Point};

#[derive(Debug, PartialEq)]
pub enum GameAnswer {
    Body(BodyState),
    Ray {
        id: String,
        point: [f64; 3],
        normal: [f64; 3],
        fraction: Option<f64>,
    },
    Contacts(Vec<(String, V, V, f32)>),
    Vehicle {
        speed: f64,
        wheels: usize,
        contacts: usize,
        steer: f64,
    },
    Path(Vec<[f64; 3]>),
    Point([f64; 3]),
    Grid(GridAnswer),
    Time(f64),
    Names(Vec<String>),
    TickBudget {
        budget_ms: f64,
        last_ms: f64,
        max_ms: f64,
        frozen: bool,
        diagnostic: String,
    },
    Node(String),
    Pick {
        id: String,
        point: [f64; 3],
    },
}

fn number(values: Values<'_>, value: Value) -> Option<f32> {
    values
        .double(value)
        .filter(|x| x.is_finite())
        .map(|x| scalar(x, 0.))
}

fn point(values: Values<'_>, value: Value) -> Option<Point> {
    let Value::List(r) = value else { return None };
    let l = values.list(r).ok()?;
    if !(2..=3).contains(&l.len()) {
        return None;
    }
    Some([number(values, l[0])?, number(values, *l.last()?)?])
}

fn shape(values: Values<'_>, value: Value) -> Option<NavShape> {
    if let Value::List(r) = value {
        let l = values.list(r).ok()?;
        let n = |i| l.get(i).and_then(|&v| number(values, v));
        return match l.len() {
            3 => NavShape::circle(n(0)?, n(1)?, n(2)?),
            4 | 5 => NavShape::rectangle(
                n(0)?,
                n(1)?,
                n(2)?,
                n(3)?,
                if l.len() == 5 { n(4)? } else { 0. },
            ),
            _ => None,
        };
    }
    let r = Record::new(values, value);
    let n = |a, b| {
        r.get(a)
            .or_else(|| r.get(b))
            .and_then(|v| number(values, v))
    };
    let x = n("x", "x")?;
    let z = n("z", "z")?;
    if let Some(radius) = n("r", "radius") {
        return NavShape::circle(x, z, radius);
    }
    NavShape::rectangle(
        x,
        z,
        n("w", "width")?,
        n("d", "depth")?,
        n("rot", "rotation").unwrap_or(0.),
    )
}

#[derive(Default)]
pub(super) struct GridSources {
    names: Labels,
    tags: Labels,
    hover_blocked: std::collections::HashSet<u64>,
    pub grids: NavGrids,
    prepared: HashMap<Id, usize>,
}
impl GridSources {
    pub fn reset(&mut self) {
        self.names.clear();
        self.tags.clear();
        self.hover_blocked.clear();
        self.prepared.clear();
    }
    pub fn track(&mut self, i: usize, key: u64, props: &[EvaluatedProperty], node: Record<'_>) {
        self.prepared.retain(|_, index| *index != i);
        let label = if let Value::String(id) = property(props, 48) {
            node.values.string(id).ok()
        } else {
            None
        };
        self.names.track(i, key, label.filter(|s| !s.is_empty()));
        self.tags.track(i, key, node.text("tag"));
        if node.boolean("hoverable", true) {
            self.hover_blocked.remove(&key);
        } else {
            self.hover_blocked.insert(key);
        }
    }
}
#[derive(Default)]
struct Labels {
    by_key: HashMap<u64, (usize, std::sync::Arc<str>)>,
    entries: HashMap<std::sync::Arc<str>, std::collections::BTreeMap<usize, u64>>,
}
impl Labels {
    fn clear(&mut self) {
        self.by_key.clear();
        self.entries.clear();
    }
    fn track(&mut self, i: usize, key: u64, label: Option<&str>) {
        if self.by_key.get(&key).map(|v| (v.0, v.1.as_ref())) == label.map(|s| (i, s)) {
            return;
        }
        if let Some((old, previous)) = self.by_key.remove(&key) {
            if let Some(set) = self.entries.get_mut(&previous) {
                set.remove(&old);
                if set.is_empty() {
                    self.entries.remove(&previous);
                }
            }
        }
        if let Some(s) = label {
            let name = self
                .entries
                .get_key_value(s)
                .map(|p| p.0.clone())
                .unwrap_or_else(|| std::sync::Arc::from(s));
            self.entries.entry(name.clone()).or_default().insert(i, key);
            self.by_key.insert(key, (i, name));
        }
    }
    fn first(&self, label: &str) -> Option<(usize, u64)> {
        self.entries
            .get(label)?
            .first_key_value()
            .map(|(&i, &key)| (i, key))
    }
}
impl DocumentScene {
    fn name_of(&self, snapshot: &Snapshot<'_>, mut id: Id) -> &str {
        loop {
            if let Some((_, s)) = snapshot
                .key(id)
                .and_then(|k| self.grid_sources.names.by_key.get(&k))
            {
                return s;
            }
            let Some(parent) = snapshot.parent(id) else {
                return "";
            };
            id = parent;
        }
    }
    pub fn take_events(&mut self) -> Vec<loom_runtime::host::SceneEvent> {
        use loom_runtime::host::SceneEvent;
        let reports = &mut self.driver.scene.bodies().reports;
        let settled = std::mem::take(&mut reports.settled);
        if reports.collisions.is_empty() && reports.sensors.is_empty() && reports.arrivals.is_empty() {
            return if settled { vec![SceneEvent::Settled] } else { Vec::new() };
        }
        let mut reports = std::mem::take(reports);
        let snapshot = self.driver.scene.snapshot();
        let mut events = Vec::new();
        for (a, b, speed) in reports.collisions.drain(..) {
            let (a, b) = (self.name_of(&snapshot, a), self.name_of(&snapshot, b));
            if !a.is_empty() || !b.is_empty() {
                events.push(SceneEvent::Collision(a.into(), b.into(), (f64::from(speed) * 10000.).round() / 10000.));
            }
        }
        for (a, b) in reports.sensors.drain(..) {
            events.push(SceneEvent::Sensor(self.name_of(&snapshot, a).into(), self.name_of(&snapshot, b).into()));
        }
        for id in reports.arrivals.drain(..) {
            events.push(SceneEvent::Arrive(self.name_of(&snapshot, id).into()));
        }
        if settled { events.push(SceneEvent::Settled); }
        self.driver.scene.bodies().reports = reports;
        events
    }

    pub fn grab(&mut self, point: [f64; 2], phase: u32) -> bool {
        let ray = self.driver.view.and_then(|(projection, size)| projection.ray(point, size));
        self.driver.scene.bodies().pointer(phase, ray)
    }

    pub fn pointer_hit(&self, point: [f64; 2], hover: bool) -> Option<(String, [f64; 3])> {
        let (projection, size) = self.driver.view?;
        let (o, d) = projection.ray(point, size)?;
        let s = self.driver.scene.snapshot();
        let hit = s.pick(o, d, |mut id| {
            if !hover {
                return true;
            }
            loop {
                if s.key(id)
                    .is_some_and(|k| self.grid_sources.hover_blocked.contains(&k))
                {
                    return false;
                }
                let Some(p) = s.parent(id) else { return true };
                id = p;
            }
        });
        if let Some((id, p)) = hit {
            let name = self.name_of(&s, id);
            if !hover || !name.is_empty() {
                return Some((name.to_owned(), rounded(p)));
            }
        }
        if hover {
            return Some((String::new(), [0.; 3]));
        }
        let t = -o[1] / d[1];
        (d[1].abs() > 1e-5 && t > 0.).then(|| {
            let ground = sub(o, scale(d, o[1] / d[1]));
            (String::new(), rounded([ground[0], 0., ground[2]]))
        })
    }
    pub fn query(
        &mut self,
        session: &Session<'_>,
        session_id: u64,
        name: &str,
        args: &[Value],
        now: f64,
    ) -> Option<GameAnswer> {
        let (s, _, rev) = self.stamp?;
        if s != session_id || rev != session.revision() {
            return None;
        }
        let values = session.values();
        if !matches!(name, "g3d.path" | "g3d.reachable" | "g3d.nearestFree") {
            return self.world_query(values, name, args);
        }
        let n = |i| args.get(i).and_then(|&v| number(values, v));
        let Value::String(label) = *args.first()? else {
            return None;
        };
        let limits = self.trust.navigation_limits();
        if !self.grid_sources.grids.admit(limits, now) {
            return None;
        }
        let (i, _) = self.grid_sources.names.first(values.string(label).ok()?)?;
        let instance = session.instances().get(i)?;
        let id = self.driver.scene.authored(instance.identity.0)?;
        if !self.grid_sources.prepared.contains_key(&id) || !self.grid_sources.grids.contains(id) {
            let props = instance.properties.slice(session.properties())?;
            let node = Record::new(values, property(props, key::NODE3D));
            let r = Record::new(values, node.get("navgrid")?);
            let origin = r
                .get("origin")
                .and_then(|v| point(values, v))
                .unwrap_or([0.; 2]);
            let size = point(values, r.get("size")?)?;
            let cell = r.float("cell", 0.5).clamp(0.05, 10.);
            let shapes = |name, cap| {
                r.list(name)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|&v| shape(values, v))
                    .take(cap)
                    .collect::<Vec<_>>()
            };
            let blocked = shapes("blocked", limits.shapes);
            let open = shapes("open", limits.shapes - blocked.len());
            if !self
                .grid_sources
                .grids
                .configure(id, self.trust, origin, size, cell, &blocked, &open)
            {
                return None;
            }
            self.grid_sources
                .prepared
                .retain(|id, _| self.grid_sources.grids.contains(*id));
            self.grid_sources.prepared.insert(id, i);
        }
        let p = |i| args.get(i).and_then(|&v| point(values, v));
        let (query, radius) = match name {
            "g3d.path" => (GridQuery::Path(p(1)?, p(2)?), 3),
            "g3d.reachable" => (GridQuery::Reachable(p(1)?, p(2)?), 3),
            _ => (GridQuery::NearestFree(p(1)?), 2),
        };
        self.grid_sources
            .grids
            .answer(id, limits, query, n(radius).unwrap_or(0.))
            .map(GameAnswer::Grid)
    }

    pub(super) fn resolve_body_targets(&mut self) {
        for c in self
            .driver
            .scene
            .bodies()
            .constraints
            .specs
            .values_mut()
            .flatten()
        {
            c.key = self.grid_sources.names.first(&c.target).map(|(_, key)| key);
        }
        for spec in self.driver.scene.bodies().wheels.values_mut() {
            spec.chassis = self
                .grid_sources
                .names
                .first(&spec.name)
                .map(|(_, key)| key);
        }
    }
    pub fn world_action(&mut self, values: Values<'_>, name: &str, args: &[Value]) -> bool {
        let vector = |start: usize| -> Option<V> {
            let n = |i: usize| number(values, *args.get(start + i)?);
            Some([n(0)?, n(1)?, n(2)?])
        };
        match name {
            "g3d.setCamera" | "g3d.cameraShake" => {
                match GameCommand::read(name, args, values, |_| None) {
                    Some(GameCommand::SetCamera(view)) => self.driver.camera.override_view = view,
                    Some(GameCommand::Shake(amount)) => self.driver.camera.shake(amount),
                    _ => return false,
                }
                true
            }
            "g3d.gravity" => {
                let Some(gravity) = vector(0) else {
                    return false;
                };
                self.driver.deformables.set_gravity(gravity);
                self.driver.scene.bodies().gravity = gravity;
                true
            }
            "g3d.reset" => {
                self.driver.scene.reset_bodies();
                self.driver.deformables.reset();
                true
            }
            "g3d.wake" => {
                self.driver.scene.bodies().wake();
                self.driver.deformables.wake();
                true
            }
            _ => {
                let Some(Value::String(id)) = args.first() else {
                    return false;
                };
                let Ok(id) = values.string(*id) else {
                    return false;
                };
                let Some((_, key)) = self.grid_sources.names.first(id) else {
                    return false;
                };
                if name == "g3d.navigate" {
                    let Some(GameCommand::Navigate { target, speed, .. }) = GameCommand::read(name, args, values, |_| Some(0)) else { return false };
                    let driver = &mut self.driver;
                    driver.scene.update_navigation(&mut driver.navigation);
                    return driver.scene.bodies().navigate(key, &mut driver.navigation, target, speed);
                }
                if name == "g3d.jump" {
                    return self.driver.scene.bodies().jump(key, args.get(1).and_then(|&v| number(values, v)));
                }
                let components = |i: usize| {
                    let Value::List(list) = *args.get(i)? else {
                        return None;
                    };
                    let items = values.list(list).ok()?;
                    let n = |j: usize| {
                        values
                            .double(*items.get(j)?)
                            .filter(|n| n.is_finite())
                            .map(|n| n.clamp(-1e7, 1e7) as f32)
                    };
                    Some([n(0)?, n(1)?, n(2)?])
                };
                let v = if matches!(
                    name,
                    "g3d.force"
                        | "g3d.applyImpulse"
                        | "g3d.torque"
                        | "g3d.angularImpulse"
                        | "g3d.setSpin"
                ) {
                    let Some(v) = components(1) else { return false };
                    v
                } else if name == "g3d.drive" {
                    let arg = |i: usize| args.get(i).and_then(|v| number(values, *v));
                    let Some(throttle) = arg(1) else { return false };
                    [throttle, arg(2).unwrap_or(0.), arg(3).unwrap_or(0.)]
                } else {
                    let Some(v) = vector(1) else { return false };
                    v
                };
                self.driver
                    .scene
                    .bodies()
                    .command(key, name, v, components(2))
            }
        }
    }

    pub fn world_query(
        &mut self,
        values: Values<'_>,
        name: &str,
        args: &[Value],
    ) -> Option<GameAnswer> {
        if matches!(name, "g3d.navPath" | "g3d.navNearest") {
            self.driver
                .scene
                .update_navigation(&mut self.driver.navigation);
        }
        let n = |i| args.get(i).and_then(|&v| number(values, v));
        let pos = |i| Some([n(i)?, n(i + 1)?, n(i + 2)?]);
        match name {
            "g3d.navNearest" => {
                return self
                    .driver
                    .navigation
                    .nearest(pos(0)?)
                    .map(GameAnswer::Point);
            }
            "g3d.navPath" => {
                return self
                    .driver
                    .navigation
                    .path(pos(0)?, pos(3)?)
                    .map(|path| GameAnswer::Path(path.iter().copied().map(rounded).collect()));
            }
            _ => (),
        }
        let text = |i: usize| match *args.get(i)? {
            Value::String(id) => values.string(id).ok(),
            _ => None,
        };
        let snapshot = self.driver.scene.snapshot();
        let named = |i| snapshot.authored(self.grid_sources.names.first(text(i)?)?.1);
        let float = |i: usize| {
            values
                .double(*args.get(i)?)
                .map(|v| v as f32)
                .filter(|v| v.is_finite())
        };
        match name {
            "g3d.clips" | "g3d.joints" => {
                let r = named(0)
                    .and_then(|id| snapshot.model(id))
                    .and_then(|m| self.driver.resources.get(&m));
                Some(GameAnswer::Names(
                    r.map(|a| {
                        if name == "g3d.clips" {
                            &a.clips
                        } else {
                            &a.joints
                        }
                    })
                    .cloned()
                    .unwrap_or_default(),
                ))
            }
            "g3d.tickBudget" => {
                let b = &self.driver.budget;
                Some(GameAnswer::TickBudget {
                    budget_ms: b.budget_ms,
                    last_ms: b.last_ms,
                    max_ms: b.max_ms,
                    frozen: b.frozen,
                    diagnostic: b.diagnostic.clone(),
                })
            }
            "g3d.time" => Some(GameAnswer::Time(
                (self.driver.time * 10000.).round() / 10000.,
            )),
            "g3d.fixedTime" => Some(GameAnswer::Time(
                (snapshot.fixed_time() * 10000.).round() / 10000.,
            )),
            "g3d.contacts" => {
                let mut contacts = Vec::new();
                if let Some(id) = named(0) {
                    snapshot.contacts(id, |other, normal, point, impulse| {
                        let name = other
                            .map(|id| self.name_of(&snapshot, id))
                            .unwrap_or_default();
                        contacts.push((name.to_owned(), normal, point, impulse));
                    });
                }
                Some(GameAnswer::Contacts(contacts))
            }
            "g3d.raycast" | "g3d.shapeCast" => {
                use loom_physics::math::V3;
                let shape = name == "g3d.shapeCast";
                let offset = usize::from(shape);
                let start = V3::from_array(pos(offset)?);
                let end = V3::from_array(pos(offset + 3)?);
                let mask = args
                    .get(offset + 6)
                    .and_then(|&v| self.layers.bits(values, v))
                    .unwrap_or(u32::MAX);
                let (id, fraction, normal) = if shape {
                    snapshot.shape_cast(float(0)?, start, end, mask)?
                } else {
                    let rigid = snapshot.raycast(start, end, mask);
                    let limit = rigid.map_or(1., |(_, fraction, _)| fraction);
                    self.driver
                        .deformables
                        .raycast(start, end, mask, limit)
                        .or(rigid)?
                };
                Some(GameAnswer::Ray {
                    id: self.name_of(&snapshot, id).to_owned(),
                    point: rounded((start + (end - start) * fraction).to_array()),
                    normal: rounded(normal.to_array()),
                    fraction: shape.then(|| (f64::from(fraction) * 1000.).round() / 1000.),
                })
            }
            "g3d.velocity" => Some(GameAnswer::Point(rounded(
                snapshot.body(named(0)?)?.velocity,
            ))),
            "g3d.vehicle" => {
                let (speed, wheels, contacts, steer) = snapshot.vehicle(named(0)?)?;
                let [speed, steer, _] = rounded([speed, steer, 0.]);
                Some(GameAnswer::Vehicle {
                    speed,
                    wheels,
                    contacts,
                    steer,
                })
            }
            "g3d.body" => snapshot.body(named(0)?).map(GameAnswer::Body),
            "g3d.position" => Some(GameAnswer::Point(rounded(xyz(snapshot
                .get(named(0)?)?
                .world[3])))),
            "g3d.hit" => {
                let src = named(0)?;
                let group = self.grid_sources.tags.entries.get(text(1)?)?;
                let hit = snapshot.hit_in(
                    src,
                    float(2).unwrap_or(0.),
                    group.values().filter_map(|&key| snapshot.authored(key)),
                )?;
                Some(GameAnswer::Node(self.name_of(&snapshot, hit).into()))
            }
            "g3d.pick" => {
                let (projection, size) = self.driver.view?;
                let (o, d) = projection.ray([float(0)? as f64, float(1)? as f64], size)?;
                let (id, position) = snapshot.pick(o, d, |_| true)?;
                let id = self.name_of(&snapshot, id).to_owned();
                Some(
                    if args.get(2).is_some_and(|&v| values.truth(v) == Ok(true)) {
                        GameAnswer::Pick {
                            id,
                            point: position.map(f64::from),
                        }
                    } else {
                        GameAnswer::Node(id)
                    },
                )
            }
            _ => None,
        }
    }
}
