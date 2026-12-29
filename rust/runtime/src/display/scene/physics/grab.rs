use super::{BodyType, InstanceId, Simulation, V2};
use loom_physics_2d::{
    joints::{JointDef, JointType},
    math::length,
};
use loom_physics::math::V3;
use std::time::Instant;

pub(super) struct Grab {
    pub(super) body: Option<InstanceId>,
    pub(super) joint: Option<i32>,
    soft: Option<(InstanceId, V3)>,
    start: V2,
    last: V2,
    time: Instant,
    velocity: V2,
    moved: bool,
}

type Dispatch = (&'static str, String, [f64; 4]);

fn note(name: &'static str, target: &str, point: V2, speed: V2) -> Dispatch {
    (name, target.to_owned(), [point.x, point.y, speed.x.round(), speed.y.round()].map(f64::from))
}

impl super::super::Scene {
    pub fn physics_pointer(
        &self,
        phase: u32,
        point: [f64; 2],
        origin: impl Fn(InstanceId) -> Option<[f64; 2]>,
    ) -> Option<Dispatch> {
        if !point.iter().all(|v| v.is_finite()) {
            return None;
        }
        let mut sims = self.simulations.lock().ok()?;
        let sims = &mut *sims;
        let down = phase & 7 == 4;
        if down {
            for sim in sims.worlds.values_mut() {
                sim.release_grab();
            }
        }
        for key in sims.order.iter().rev() {
            let Some(sim) = sims.worlds.get_mut(key) else { continue };
            if !down && sim.grab.is_none() {
                continue;
            }
            let Some([x, y]) = origin(*key) else {
                sim.release_grab();
                continue;
            };
            let q = [point[0] - x, point[1] - y];
            if !q.iter().all(|v| v.is_finite() && v.abs() <= 1e7) {
                sim.release_grab();
                continue;
            }
            if down && !(0..2).all(|i| (0.0..sim.size[i]).contains(&q[i])) {
                continue;
            }
            let q = if let Some([x, y, zoom]) = sim.camera {
                [(q[0] - x) / zoom, (q[1] - y) / zoom]
            } else { q };
            if !q.iter().all(|v| v.is_finite() && v.abs() <= 1e7) {
                sim.release_grab();
                continue;
            }
            let local = V2::new(q[0] as f32, q[1] as f32);
            if let Some(event) = sim.pointer(phase, local) {
                return Some(event);
            }
        }
        None
    }

    pub fn holds_body(&self) -> bool {
        self.simulations.lock().is_ok_and(|sims| sims.worlds.values().any(|sim| sim.grab.is_some()))
    }
}

impl Simulation {
    pub(super) fn release_grab(&mut self) {
        let Some(grab) = self.grab.take() else { return };
        if let Some(joint) = grab.joint { self.world.destroy_joint(joint); }
        if let Some((key, _)) = grab.soft && let Some(soft) = self.softs.iter_mut().find(|s| s.id == key) {
            soft.drag(None);
        }
    }

    fn pointer(&mut self, phase: u32, q: V2) -> Option<Dispatch> {
        let wp = q / self.config.scale;
        let now = Instant::now();
        let tap = phase & 8 != 0;
        let drag = phase & 16 != 0;
        match phase & 7 {
            4 => {
                let member = self.world.query_point(wp, u32::MAX).and_then(|id| {
                    self.members.iter().find(|(_, m)| m.id == id)
                });
                let body = member.map(|(&key, _)| key);
                let mut joint = None;
                if let Some((_, m)) = member
                    && m.body.drag && m.body.kind == BodyType::Dynamic && self.joints < self.joint_limit
                {
                    let mut def = JointDef::new(JointType::Mouse, -1, m.id);
                    def.target = wp;
                    def.local_anchor_b = self.world.transform(m.id).inv_apply(wp);
                    def.hertz = 6.;
                    def.damping_ratio = 0.7;
                    def.max_force = 1000. * self.world.mass(m.id) * (length(self.config.gravity) / self.config.scale).max(10.);
                    let id = self.world.create_joint(&def);
                    if id >= 0 {
                        joint = Some(id);
                    }
                }
                let soft = if body.is_none() { self.begin_soft_drag(q) } else { None };
                if !drag && joint.is_none() && soft.is_none() {
                    return tap.then(|| note("tap", "", q, V2::ZERO));
                }
                self.grab = Some(Grab {
                    body,
                    joint,
                    soft,
                    start: q,
                    last: q,
                    time: now,
                    velocity: V2::ZERO,
                    moved: false,
                });
                Some(note(if tap && body.is_none() && soft.is_none() { "tap" } else { "" }, "", q, V2::ZERO))
            }
            5 => {
                let grab = self.grab.as_mut()?;
                grab.moved |= length(q - grab.start) > 4.;
                let elapsed = now.duration_since(grab.time).as_secs_f32();
                grab.velocity = if elapsed > 0.001 { (q - grab.last) / elapsed } else { V2::ZERO };
                grab.last = q;
                grab.time = now;
                if let Some(id) = grab.joint {
                    self.world.set_joint_target(id, wp);
                }
                let label = if let Some((key, offset)) = grab.soft {
                    self.softs.iter_mut().find(|s| s.id == key)?.drag(Some(V3::new(q.x, q.y, 0.) + offset))
                } else {
                    grab.body.and_then(|key| self.members.get(&key)?.label.as_deref()).unwrap_or("")
                };
                Some(note(if drag && grab.moved { "drag" } else { "" }, label, q, V2::ZERO))
            }
            6 => {
                let grab = self.grab.as_ref()?;
                let body = grab.body.and_then(|id| self.members.get(&id));
                let event = if drag && grab.moved {
                    let v = body.map_or(grab.velocity, |m| self.world.linear_velocity(m.id) * self.config.scale);
                    let soft = grab.soft.and_then(|(key, _)| self.softs.iter().find(|s| s.id == key)).map(|s| s.name());
                    note("drop", soft.or_else(|| body.and_then(|m| m.label.as_deref())).unwrap_or(""), q, v)
                } else if tap && !grab.moved && body.is_some_and(|m| !m.body.drag) {
                    note("tap", "", grab.start, V2::ZERO)
                } else {
                    note("", "", q, V2::ZERO)
                };
                self.release_grab();
                Some(event)
            }
            _ => {
                self.release_grab();
                None
            }
        }
    }
}
