use super::{Layers, InstanceId, Simulation, Simulations};
use crate::host::LibraryCall;
use crate::model::Value;
use crate::session::Input;
use crate::values::{Result, Values};
use loom_physics::math::V3;
use loom_physics_2d::box_cast::BoxCast;
use loom_physics_2d::geometry::Geometry;
use loom_physics_2d::math::{PI, Transform, V2, length};
use loom_physics_2d::types::BodyType;

fn r1(v: f32) -> Input<'static> {
    Input::Double((f64::from(v) * 10.).round() / 10.)
}

fn r3(v: f32) -> Input<'static> {
    Input::Double((f64::from(v) * 1000.).round() / 1000.)
}

fn num(values: Values<'_>, args: &[Value], index: usize) -> Option<f32> {
    let v = args.get(index).and_then(|&v| values.double(v))?;
    v.is_finite().then_some(v.clamp(-1e9, 1e9) as f32)
}

fn finite(values: Values<'_>, args: &[Value], index: usize, limit: f32) -> Option<f32> {
    let v = args.get(index).and_then(|&v| values.double(v))?;
    (v.is_finite() && v.abs() <= f64::from(limit)).then_some(v as f32)
}

fn text<'a>(values: Values<'a>, args: &[Value], index: usize) -> Option<&'a str> {
    match args.get(index) {
        Some(Value::String(id)) => values.string(*id).ok(),
        _ => None,
    }
}

impl Simulation {
    fn layer_mask(&mut self, values: Values<'_>, args: &[Value], index: usize) -> Result<u32> {
        let wanted = Layers::read(args.get(index).copied(), values)?;
        Ok(self.names.bits(&wanted).unwrap_or(u32::MAX) & !0x4000_0000)
    }

    pub(super) fn body_named(&self, name: &str) -> Option<i32> {
        let mut best: Option<(u64, i32)> = None;
        for m in self.members.values() {
            if m.label.as_deref() == Some(name)
                && best.is_none_or(|(order, _)| m.order < order)
            {
                best = Some((m.order, m.id));
            }
        }
        best.map(|(_, id)| id)
    }

    fn label_of(&self, body: i32) -> &str {
        self.members
            .values()
            .find(|m| m.id == body)
            .and_then(|m| m.label.as_deref())
            .unwrap_or("")
    }

    fn knows(&self, name: &str) -> bool {
        self.body_named(name).is_some() || self.soft_named(name).is_some()
            || self.letters.values().any(|set| set.spec.name.as_ref() == name)
    }

    fn query_here(
        &mut self,
        name: &str,
        args: &[Value],
        call: &mut LibraryCall<'_, '_>,
    ) -> Result<bool> {
        let values = call.values();
        let s = self.config.scale;
        match name {
            "p2d.camera" => {
                let Some([x, y, zoom]) = self.camera else { return Ok(false) };
                call.answer(Input::Record(&[
                    ("x", Input::Double(-x / zoom)),
                    ("y", Input::Double(-y / zoom)),
                    ("w", Input::Double(self.size[0] / zoom)),
                    ("h", Input::Double(self.size[1] / zoom)),
                ]))?;
                Ok(true)
            }
            "p2d.time" => {
                call.answer(Input::Double((self.clock.time() * 10_000.).round() / 10_000.))?;
                Ok(true)
            }
            "p2d.body" => {
                let Some(id) = text(values, args, 0) else {
                    call.answer(Input::Null)?;
                    return Ok(true);
                };
                if let Some(soft) = self.soft_body_record(id) {
                    call.answer(Input::Record(&[
                        ("x", Input::Double(soft.0)),
                        ("y", Input::Double(soft.1)),
                        ("measure", Input::Double(soft.2)),
                        ("restMeasure", Input::Double(soft.3)),
                        ("sleeping", Input::Bool(soft.4)),
                    ]))?;
                    return Ok(true);
                }
                let Some(b) = self.body_named(id) else {
                    call.answer(Input::Null)?;
                    return Ok(true);
                };
                let p = self.world.position(b) * s;
                let v = self.world.linear_velocity(b) * s;
                call.answer(Input::Record(&[
                    ("x", r1(p.x)),
                    ("y", r1(p.y)),
                    ("angle", r1(self.world.angle(b) * 180. / PI)),
                    ("vx", r1(v.x)),
                    ("vy", r1(v.y)),
                    ("spin", r1(self.world.angular_velocity(b) * 180. / PI)),
                    ("mass", Input::Double(f64::from(self.world.mass(b)))),
                ]))?;
                Ok(true)
            }
            "p2d.pointQuery" => {
                let (Some(x), Some(y)) = (num(values, args, 0), num(values, args, 1)) else {
                    return Ok(false);
                };
                if let Some(id) = self.hit_soft(x, y) {
                    let owned = id.to_owned();
                    call.answer(Input::Text(&owned))?;
                    return Ok(true);
                }
                if let Some(body) = self.world.query_point(V2::new(x, y) / s, !0x4000_0000) {
                    let label = self.label_of(body).to_owned();
                    call.answer(Input::Text(&label))?;
                    return Ok(true);
                }
                Ok(false)
            }
            "p2d.raycast" => {
                let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
                    num(values, args, 0),
                    num(values, args, 1),
                    num(values, args, 2),
                    num(values, args, 3),
                ) else {
                    return Ok(false);
                };
                let a = V2::new(x1, y1) / s;
                let b = V2::new(x2, y2) / s;
                if !(length(b - a) > 0.) {
                    return Ok(false);
                }
                let mask = self.layer_mask(values, args, 4)?;
                let rigid = self.world.ray_cast_closest(a, b, mask);
                let mut nearest = rigid.map_or(1., |hit| hit.fraction);
                let mut normal = rigid.map_or(V2::ZERO, |hit| hit.normal);
                let mut hit_id = rigid
                    .map(|hit| self.label_of(hit.body).to_owned())
                    .unwrap_or_default();
                if let Some((fraction, n, id)) =
                    self.nearest_soft(V2::new(x1, y1), V2::new(x2, y2), mask, nearest)
                {
                    nearest = fraction;
                    normal = n;
                    hit_id = id;
                }
                if !(nearest < 1.) {
                    return Ok(false);
                }
                let point = (a + (b - a) * nearest) * s;
                call.answer(Input::Record(&[
                    ("id", Input::Text(&hit_id)),
                    ("x", r1(point.x)),
                    ("y", r1(point.y)),
                    ("nx", r3(normal.x)),
                    ("ny", r3(normal.y)),
                ]))?;
                Ok(true)
            }
            "p2d.shapeCast" => {
                let (Some(r), Some(x1), Some(y1), Some(x2), Some(y2)) = (
                    num(values, args, 0),
                    num(values, args, 1),
                    num(values, args, 2),
                    num(values, args, 3),
                    num(values, args, 4),
                ) else {
                    return Ok(false);
                };
                let radius = r.clamp(0.5, 2000.) / s;
                let a = V2::new(x1, y1) / s;
                let b = V2::new(x2, y2) / s;
                let delta = b - a;
                let dist = length(delta);
                if !(dist > 0. && dist < 100_000. / s) {
                    return Ok(false);
                }
                let mask = self.layer_mask(values, args, 5)?;
                let Some((body, fraction)) = self.world.shape_cast(
                    &Geometry::Circle { center: V2::ZERO, radius },
                    Transform { p: a, q: V2::new(1., 0.) },
                    delta,
                    mask,
                ) else {
                    return Ok(false);
                };
                let point = (a + delta * fraction) * s;
                let hit_id = self.label_of(body).to_owned();
                call.answer(Input::Record(&[
                    ("id", Input::Text(&hit_id)),
                    ("x", r1(point.x)),
                    ("y", r1(point.y)),
                    ("fraction", r3(fraction)),
                ]))?;
                Ok(true)
            }
            "p2d.boxCast" => {
                let (Some(w), Some(h), Some(x1), Some(y1), Some(x2), Some(y2)) = (
                    num(values, args, 0),
                    num(values, args, 1),
                    num(values, args, 2),
                    num(values, args, 3),
                    num(values, args, 4),
                    num(values, args, 5),
                ) else {
                    return Ok(false);
                };
                let a = V2::new(x1, y1) / s;
                let b = V2::new(x2, y2) / s;
                let delta = b - a;
                let dist = length(delta);
                if !(dist > 0. && dist < 100_000. / s) {
                    return Ok(false);
                }
                let half = V2::new(w.clamp(0.5, 4000.), h.clamp(0.5, 4000.)) / (2. * s);
                let ignore = text(values, args, 7)
                    .and_then(|id| self.body_named(id))
                    .unwrap_or(-1);
                let one_way = args
                    .get(8)
                    .and_then(|&v| values.truth(v).ok())
                    .unwrap_or(false);
                let mask = self.layer_mask(values, args, 6)?;
                let Some(hit) = self.world.cast_box(&BoxCast {
                    half_size: half,
                    radius: 0.,
                    from: a,
                    translation: delta,
                    ignore,
                    category: u32::MAX,
                    mask,
                    one_way,
                    skips_separating: false,
                }) else {
                    return Ok(false);
                };
                let point = (a + delta * hit.fraction) * s;
                let hit_id = self.label_of(hit.body).to_owned();
                call.answer(Input::Record(&[
                    ("id", Input::Text(&hit_id)),
                    ("x", r1(point.x)),
                    ("y", r1(point.y)),
                    ("fraction", r3(hit.fraction)),
                    ("nx", r3(hit.normal.x)),
                    ("ny", r3(hit.normal.y)),
                    ("vx", r1(hit.velocity.x * s)),
                    ("vy", r1(hit.velocity.y * s)),
                    ("oneWay", Input::Bool(hit.one_way)),
                ]))?;
                Ok(true)
            }
            "p2d.regionQuery" => {
                let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
                    finite(values, args, 0, 100_000.),
                    finite(values, args, 1, 100_000.),
                    finite(values, args, 2, 100_000.),
                    finite(values, args, 3, 100_000.),
                ) else {
                    call.answer(Input::Null)?;
                    return Ok(true);
                };
                let lo = V2::new(x1.min(x2), y1.min(y2));
                let hi = V2::new(x1.max(x2), y1.max(y2));
                let mut names: Vec<String> = self
                    .world
                    .region(lo / s, hi / s, 64)
                    .into_iter()
                    .map(|body| self.label_of(body).to_owned())
                    .filter(|s| !s.is_empty())
                    .collect();
                self.append_soft_ids(lo, hi, &mut names);
                names.sort();
                names.dedup();
                names.truncate(64);
                let items: Vec<Input<'_>> = names.iter().map(|s| Input::Text(s)).collect();
                call.answer(Input::List(&items))?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn perform_here(&mut self, name: &str, args: &[Value], values: Values<'_>) {
        if name == "p2d.cameraShake" {
            self.shake_camera(num(values, args, 0).unwrap_or(0.5));
            return;
        }
        if matches!(name, "p2d.push" | "p2d.velocity" | "p2d.place")
            && let Some(id) = text(values, args, 0)
            && self.soft_named(id).is_some()
            && let (Some(x), Some(y)) = (
                finite(values, args, 1, 100_000.),
                finite(values, args, 2, 100_000.),
            )
        {
            self.perform_soft(id, name, V3::new(x, y, 0.));
            return;
        }
        let s = self.config.scale;
        if matches!(name, "p2d.input" | "p2d.velocity" | "p2d.push")
            && let Some(id) = text(values, args, 0)
            && let Some(body) = self.body_named(id)
            && let Some(controller) = self.controllers.get_mut(body)
        {
            if name == "p2d.input" {
                let move_x = num(values, args, 1).unwrap_or(0.).clamp(-1., 1.);
                let jump = args.get(2).and_then(|&v| values.truth(v).ok()).unwrap_or(false);
                let down = args.get(3).and_then(|&v| values.truth(v).ok()).unwrap_or(false);
                controller.input.walk = move_x;
                controller.input.jump = jump;
                controller.input.down = down;
                self.world.wake(body);
                return;
            }
            if let (Some(x), Some(y)) = (num(values, args, 1), num(values, args, 2)) {
                controller.set_velocity(
                    [x.clamp(-20_000., 20_000.), y.clamp(-20_000., 20_000.)],
                    s,
                    name == "p2d.push",
                );
                return;
            }
        }
        let id = text(values, args, 0);
        if matches!(name, "p2d.jump" | "p2d.toss" | "p2d.push" | "p2d.velocity" | "p2d.spin")
            && let Some(bodies) = id.and_then(|id| self.letter_ids(id))
        {
            for body in bodies { self.apply_to(Some(body), name, args, values); }
            return;
        }
        self.apply_to(id.and_then(|id| self.body_named(id)), name, args, values);
    }

    fn apply_to(&mut self, target: Option<i32>, name: &str, args: &[Value], values: Values<'_>) {
        let s = self.config.scale;
        if matches!(name, "p2d.push" | "p2d.velocity")
            && let Some(b) = target
            && matches!(self.drives.get(&b), Some(super::movement::Drive::Glide { .. }))
        {
            self.drives.remove(&b);
        }
        match name {
            "p2d.jump" | "p2d.toss" => {
                if let Some(body) = target {
                    let power = num(values, args, 1).unwrap_or(520.).clamp(0., 5000.);
                    let spin = num(values, args, 2).unwrap_or(540.).clamp(0., 7200.);
                    self.fling(body, name == "p2d.toss", power, spin);
                }
            }
            "p2d.shake" => self.shake(num(values, args, 0).unwrap_or(600.)),
            "p2d.glide" => {
                if let (Some(b), Some(x), Some(y), Some(seconds)) = (
                    target, finite(values, args, 1, 100_000.), finite(values, args, 2, 100_000.), num(values, args, 3),
                ) {
                    self.glide(b, x, y, seconds);
                }
            }
            "p2d.steer" => {
                if let (Some(b), Some(x)) = (target, finite(values, args, 1, 100_000.)) {
                    let speed = num(values, args, 3).unwrap_or(0.).clamp(0., 2000.);
                    let acceleration = num(values, args, 4).unwrap_or(speed * 4.).clamp(1., 20_000.);
                    self.steer(b, x, num(values, args, 2), speed, acceleration);
                }
            }
            "p2d.force" => {
                if let (Some(b), Some(fx), Some(fy)) =
                    (target, num(values, args, 1), num(values, args, 2))
                {
                    let at = num(values, args, 3)
                        .zip(num(values, args, 4))
                        .map(|(x, y)| V2::new(x, y) / s);
                    self.world.apply_force(b, V2::new(fx, fy) / s, at);
                }
            }
            "p2d.torque" => {
                if let (Some(b), Some(t)) = (target, num(values, args, 1)) {
                    self.world.apply_torque(b, t / (s * s));
                }
            }
            "p2d.push" => {
                if let (Some(b), Some(dx), Some(dy)) =
                    (target, num(values, args, 1), num(values, args, 2))
                {
                    let v = self.world.linear_velocity(b) + V2::new(dx, dy) / s;
                    self.world.set_linear_velocity(b, v);
                }
            }
            "p2d.velocity" => {
                if let (Some(b), Some(vx), Some(vy)) =
                    (target, num(values, args, 1), num(values, args, 2))
                {
                    self.world.set_linear_velocity(b, V2::new(vx, vy) / s);
                }
            }
            "p2d.spin" => {
                if let (Some(b), Some(w)) = (target, num(values, args, 1)) {
                    let next = self.world.angular_velocity(b) + w * PI / 180.;
                    self.world.set_angular_velocity(b, next);
                }
            }
            "p2d.place" => {
                if let (Some(b), Some(x), Some(y)) =
                    (target, num(values, args, 1), num(values, args, 2))
                {
                    if self.camera.is_some() { self.started = true; }
                    let angle = num(values, args, 3).map(|deg| deg * PI / 180.);
                    self.world
                        .set_transform(b, V2::new(x, y) / s, angle.unwrap_or_else(|| self.world.angle(b)));
                    if let Some(a) = angle {
                        self.world.restart_turns(b, a);
                    }
                }
            }
            "p2d.gravity" => {
                if let (Some(x), Some(y)) = (num(values, args, 0), num(values, args, 1)) {
                    self.world.set_gravity(V2::new(x, y) / s);
                    self.wake_all();
                }
            }
            "p2d.motor" => {
                if let (Some(b), Some(speed)) = (target, num(values, args, 1)) {
                    self.set_motor(b, speed.clamp(-7200., 7200.));
                }
            }
            "p2d.wake" => self.wake_all(),
            "p2d.reset" => {
                self.reset_pending = true;
            }
            _ => {}
        }
    }

    fn wake_all(&mut self) {
        self.wake_softs();
        for set in self.letters.values() {
            if let Some(active) = &set.active { active.wake(&mut super::letters::Bodies(&mut self.world)); }
        }
        let dynamic: Vec<i32> = self
            .members
            .values()
            .filter(|m| m.body.kind != BodyType::Static)
            .map(|m| m.id)
            .collect();
        for id in dynamic {
            self.world.wake(id);
        }
    }
}

impl Simulations {
    pub(in crate::display::scene) fn has_worlds(&self) -> bool {
        !self.worlds.is_empty()
    }

    fn world_ids(&self) -> Vec<InstanceId> {
        if !self.order.is_empty() {
            self.order
                .iter()
                .copied()
                .filter(|id| self.worlds.contains_key(id))
                .collect()
        } else {
            self.worlds.keys().copied().collect()
        }
    }

    pub(in crate::display::scene) fn query(
        &mut self,
        name: &str,
        args: &[Value],
        call: &mut LibraryCall<'_, '_>,
    ) -> Result<()> {
        let ids = self.world_ids();
        if ids.is_empty() {
            return Ok(());
        }
        if matches!(
            name,
            "p2d.pointQuery" | "p2d.raycast" | "p2d.shapeCast" | "p2d.boxCast"
        ) {
            for id in ids {
                if let Some(sim) = self.worlds.get_mut(&id)
                    && sim.query_here(name, args, call)?
                {
                    return Ok(());
                }
            }
            return call.answer(Input::Null);
        }
        let target = text(call.values(), args, 0);
        let chosen = target
            .and_then(|label| {
                ids.iter()
                    .copied()
                    .find(|id| self.worlds.get(id).is_some_and(|s| s.knows(label)))
            })
            .or_else(|| ids.first().copied());
        if let Some(id) = chosen
            && let Some(sim) = self.worlds.get_mut(&id)
        {
            if !sim.query_here(name, args, call)? {
                call.answer(Input::Null)?;
            }
        }
        Ok(())
    }

    pub(in crate::display::scene) fn perform(
        &mut self,
        name: &str,
        args: &[Value],
        values: Values<'_>,
    ) {
        let ids = self.world_ids();
        if ids.is_empty() {
            return;
        }
        if matches!(name, "p2d.gravity" | "p2d.shake" | "p2d.wake" | "p2d.reset") {
            for id in ids.into_iter().rev() {
                if let Some(sim) = self.worlds.get_mut(&id) {
                    sim.perform_here(name, args, values);
                }
            }
            return;
        }
        if matches!(name, "p2d.burst" | "p2d.confetti") {
            let burst = name == "p2d.burst";
            let requested = text(values, args, if burst { 5 } else { 1 }).and_then(crate::layout::page::label);
            let world = ids.iter().find(|&id| requested.is_some() && self.worlds.get(id).is_some_and(|s| s.confetti.label == requested)).unwrap_or(&ids[0]);
            if let Some(sim) = self.worlds.get_mut(world) { sim.confetti.emit(burst, args, values); }
            return;
        }
        let target = text(values, args, 0);
        let chosen = target
            .and_then(|label| {
                ids.iter()
                    .copied()
                    .find(|id| self.worlds.get(id).is_some_and(|s| s.knows(label)))
            })
            .or_else(|| ids.first().copied());
        if let Some(id) = chosen
            && let Some(sim) = self.worlds.get_mut(&id)
        {
            sim.perform_here(name, args, values);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::Constants;
    use crate::display::scene::physics::{Body, Config, Item, Sides};
    use crate::model::{Frame, Trust};
    use crate::values::Arena;
    use std::sync::Arc;

    fn world_config() -> Config {
        Config {
            gravity: V2::new(0., 0.),
            scale: 100.,
            seed: 1,
            pairs: Default::default(),
            layers: Default::default(),
            bounds: false,
            paused: false, continuous: false, inertia: 0.,
            hz: 60,
            substeps: 4,
            tick_hz: 60.,
            time_scale: 1.,
            limit: 16,
        }
    }

    fn box_body(kind: BodyType) -> Body {
        Body {
            kind,
            drag: false,
            break_impulse: 0.,
            platformer: None,
            shape: None,
            radius: None,
            velocity: V2::ZERO,
            spin: 0.,
            angular: 0.,
            linear: 0.,
            fixed: false,
            gravity: 1.,
            density: 1.,
            friction: 0.4,
            restitution: 0.2,
            rolling: 0.,
            bullet: false,
            sensor: false,
            events: true,
            one_way: false,
            collide: true,
            sides: Sides::all(),
        }
    }

    fn query(
        sims: &mut Simulations,
        constants: &Constants<'_>,
        arena: &mut Arena,
        name: &str,
        args: &[Input<'_>],
    ) -> Option<Value> {
        let vals: Vec<Value> = args
            .iter()
            .map(|a| a.value(constants, arena).unwrap())
            .collect();
        let mut call = LibraryCall::new(constants, arena);
        sims.query(name, &vals, &mut call).unwrap();
        call.taken()
    }

    fn perform(
        sims: &mut Simulations,
        constants: &Constants<'_>,
        arena: &mut Arena,
        name: &str,
        args: &[Input<'_>],
    ) {
        let vals: Vec<Value> = args
            .iter()
            .map(|a| a.value(constants, arena).unwrap())
            .collect();
        let values = Values { constants, arena };
        sims.perform(name, &vals, values);
    }

    fn field(constants: &Constants<'_>, arena: &Arena, record: Value, key: &str) -> Option<Value> {
        let Value::Record(id) = record else {
            return None;
        };
        let values = Values { constants, arena };
        let (keys, vals) = values.record(id).ok()?;
        keys.iter()
            .zip(vals.iter())
            .find(|&(&k, _)| values.string(k).ok() == Some(key))
            .map(|(_, &v)| v)
    }

    #[test]
    fn queries_and_actions_read_and_drive_rigid_bodies() {
        let frame = Frame {
            x: 0.,
            y: 0.,
            width: 400.,
            height: 300.,
        };
        let world = InstanceId(1);
        let ball = InstanceId(2);
        let wall = InstanceId(3);
        let mut sims = Simulations::default();
        let step = |sims: &mut Simulations, time: f64| {
            sims.begin(world, frame, world_config(), Trust::App, time);
            let ball_item = Item {
                body: box_body(BodyType::Dynamic),
                links: None,
                name: crate::layout::tree::NIL,
                label: Some(Arc::from("ball")),
                circle: true,
                corner: 0.,
                size: [20., 20.],
                layout: [100., 100.],
            };
            let wall_item = Item {
                body: box_body(BodyType::Static),
                links: None,
                name: crate::layout::tree::NIL,
                label: Some(Arc::from("wall")),
                circle: false,
                corner: 0.,
                size: [20., 100.],
                layout: [200., 100.],
            };
            sims.place(world, ball, ball_item, V2::new(1., 1.), 0.).unwrap();
            sims.place(world, wall, wall_item, V2::new(2., 1.), 0.).unwrap();
            sims.finish();
        };

        step(&mut sims, 0.);
        let constants = Constants::default();
        let mut arena = Arena::default();

        let rec = query(&mut sims, &constants, &mut arena, "p2d.body", &[Input::Text("ball")]).unwrap();
        assert_eq!(field(&constants, &arena, rec, "x"), Some(Value::Double(100.)));
        assert_eq!(field(&constants, &arena, rec, "vx"), Some(Value::Double(0.)));

        perform(
            &mut sims,
            &constants,
            &mut arena,
            "p2d.velocity",
            &[Input::Text("ball"), Input::Double(120.), Input::Double(-60.)],
        );
        perform(
            &mut sims,
            &constants,
            &mut arena,
            "p2d.push",
            &[Input::Text("ball"), Input::Double(30.), Input::Double(10.)],
        );
        let after_vel = query(&mut sims, &constants, &mut arena, "p2d.body", &[Input::Text("ball")]).unwrap();
        assert_eq!(field(&constants, &arena, after_vel, "vx"), Some(Value::Double(150.)));
        assert_eq!(field(&constants, &arena, after_vel, "vy"), Some(Value::Double(-50.)));

        let ray = query(
            &mut sims,
            &constants,
            &mut arena,
            "p2d.raycast",
            &[Input::Double(120.), Input::Double(100.), Input::Double(260.), Input::Double(100.)],
        )
        .unwrap();
        let hit_id = field(&constants, &arena, ray, "id").unwrap();
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        assert_eq!(
            match hit_id {
                Value::String(id) => values.string(id).ok(),
                _ => None,
            },
            Some("wall")
        );

        assert_eq!(
            query(&mut sims, &constants, &mut arena, "p2d.pointQuery", &[Input::Null, Input::Null]),
            Some(Value::Null)
        );
        let pt = query(
            &mut sims,
            &constants,
            &mut arena,
            "p2d.pointQuery",
            &[Input::Double(200.), Input::Double(100.)],
        )
        .unwrap();
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        assert_eq!(
            match pt {
                Value::String(id) => values.string(id).ok(),
                _ => None,
            },
            Some("wall")
        );

        perform(
            &mut sims,
            &constants,
            &mut arena,
            "p2d.place",
            &[Input::Text("ball"), Input::Double(50.), Input::Double(80.)],
        );
        let placed = query(&mut sims, &constants, &mut arena, "p2d.body", &[Input::Text("ball")]).unwrap();
        assert_eq!(field(&constants, &arena, placed, "x"), Some(Value::Double(50.)));
        assert_eq!(field(&constants, &arena, placed, "y"), Some(Value::Double(80.)));

        perform(&mut sims, &constants, &mut arena, "p2d.reset", &[]);
        step(&mut sims, 1. / 60.);
        let reset = query(&mut sims, &constants, &mut arena, "p2d.body", &[Input::Text("ball")]).unwrap();
        assert_eq!(field(&constants, &arena, reset, "x"), Some(Value::Double(100.)));
        assert_eq!(field(&constants, &arena, reset, "vx"), Some(Value::Double(0.)));
    }
}
