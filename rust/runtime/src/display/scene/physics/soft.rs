use super::{Fields, InstanceId, Result, Simulation, V2, flag, number, pair};
use crate::display::outline::Tracer;
use loom_physics::{
    deformables::{
        ParticleBody, ParticleBodySpec, ParticleCollider, ParticleKind, ParticleObstacles, ParticleSurface,
        ParticleSurfaces,
    },
    math::{Quat, V3},
};
use std::sync::Arc;

const STEP: f64 = 1. / 240.;

#[derive(Clone, Debug, PartialEq)]
pub(in crate::display) struct Spec {
    kind: ParticleKind,
    particles: Option<f32>,
    velocity: V2,
    pressure: f32,
    compressibility: f32,
    least: f32,
    stiffness: f32,
    tear: f32,
    damping: f32,
    pinned: bool,
    drag: bool,
    gravity: f32,
    sides: super::Sides,
    name: Arc<str>,
}

impl Spec {
    pub(in crate::display) fn read(f: &Fields<'_>, name: &str) -> Result<Option<Self>> {
        let Some(kind) = f.input("type")?.text().and_then(ParticleKind::from_raw) else { return Ok(None) };
        Ok(Some(Self {
            kind,
            particles: f.input("particles")?.double().filter(|v| v.is_finite()).map(|v| v as f32),
            velocity: pair(f, "velocity", V2::ZERO, 20_000.)?,
            pressure: number(f, "pressure", 1., 0.1, 2.)?,
            compressibility: number(f, "compressibility", 0.05, 0., 20.)?,
            least: number(f, "minArea", 0.55, 0.1, 1.)?,
            stiffness: number(f, "stiffness", 0.65, 0.05, 1.)?,
            tear: number(f, "tear", 0., 0., 20.)?,
            damping: number(f, "linearDamping", 4., 0., 60.)?,
            pinned: flag(f, "pinned", false)?,
            drag: flag(f, "drag", false)?,
            gravity: number(f, "gravityScale", 1., -10., 10.)?,
            sides: super::Sides::read(f)?,
            name: name.into(),
        }))
    }

    #[cfg(test)]
    pub(super) fn plain(kind: ParticleKind) -> Self {
        Self {
            kind,
            particles: None,
            velocity: V2::ZERO,
            pressure: 1.,
            compressibility: 0.05,
            least: 0.55,
            stiffness: 0.65,
            tear: 0.,
            damping: 4.,
            pinned: false,
            drag: false,
            gravity: 1.,
            sides: super::Sides::all(),
            name: "".into(),
        }
    }

    pub(in crate::display::scene) fn is_filled(&self) -> bool {
        self.kind == ParticleKind::Soft
    }
}

pub(super) struct Soft {
    pub(super) id: InstanceId,
    pub(super) drawn: bool,
    pub(super) shift: [f64; 2],
    spec: Arc<Spec>,
    size: [f64; 2],
    body: ParticleBody,
    center: V3,
    shown: Vec<[f64; 2]>,
}

pub(in crate::display::scene) enum Form<'a> {
    Body(&'a [[f64; 2]]),
    Edges(Vec<[[f64; 2]; 2]>, f64),
    Particles(&'a [[f64; 2]], f64),
}

impl Soft {
    fn settle(&mut self, alpha: f32) {
        let alpha = if self.body.sleeping { 1. } else { alpha };
        let mut sum = V3::ZERO;
        self.shown.clear();
        for index in 0..self.body.positions.len() {
            let point = self.body.sample(index, alpha);
            sum = sum + point;
            self.shown.push([f64::from(point.x), f64::from(point.y)]);
        }
        self.center = sum / self.shown.len() as f32;
    }

    pub(super) fn name(&self) -> &str { &self.spec.name }

    pub(super) fn drag(&mut self, point: Option<V3>) -> &str {
        self.body.update_grab(point);
        self.name()
    }

    pub(super) fn form(&self) -> Form<'_> {
        let radius = f64::from(self.body.radius);
        match self.body.kind {
            ParticleKind::Soft => Form::Body(&self.shown),
            ParticleKind::Rope | ParticleKind::Chain | ParticleKind::Cloth => {
                let edges = self.body.edges.iter().filter(|e| e.intact);
                let edges = edges.map(|e| [self.shown[e.a], self.shown[e.b]]).collect();
                Form::Edges(edges, if self.body.kind == ParticleKind::Cloth { 2. } else { f64::from(self.body.radius * 2.) })
            }
            ParticleKind::Fluid => Form::Particles(&self.shown, f64::from(self.body.radius * 1.45)),
            ParticleKind::Particles => Form::Particles(&self.shown, radius),
        }
    }
}

impl Form<'_> {
    pub(in crate::display::scene) fn trace(&self, tracer: &mut Tracer<'_>) {
        match self {
            Self::Body(points) => polygon(points, tracer),
            Self::Edges(edges, _) => {
                for &[from, to] in edges {
                    tracer.start(from);
                    tracer.line(to);
                }
            }
            Self::Particles(centers, radius) => {
                let bend = radius * (1. - 0.552_284_749_8);
                for &[x, y] in *centers {
                    let [left, top] = [x - radius, y - radius];
                    let [right, bottom] = [left + 2. * radius, top + 2. * radius];
                    tracer.start([left + radius, top]);
                    tracer.line([right - radius, top]);
                    tracer.curve([right - bend, top], [right, top + bend], [right, top + radius]);
                    tracer.line([right, bottom - radius]);
                    tracer.curve([right, bottom - bend], [right - bend, bottom], [right - radius, bottom]);
                    tracer.line([left + radius, bottom]);
                    tracer.curve([left + bend, bottom], [left, bottom - bend], [left, bottom - radius]);
                    tracer.line([left, top + radius]);
                    tracer.curve([left, top + bend], [left + bend, top], [left + radius, top]);
                    tracer.close();
                }
            }
        }
    }
}

fn polygon(points: &[[f64; 2]], tracer: &mut Tracer<'_>) {
    let Some((&first, rest)) = points.split_first() else { return };
    tracer.start(first);
    for &point in rest {
        tracer.line(point);
    }
    tracer.close();
}

pub(in crate::display::scene) struct Placed {
    pub shift: [f64; 2],
    pub outline: Option<String>,
}

impl Simulation {
    pub(super) fn place_soft(
        &mut self,
        id: InstanceId,
        spec: &Arc<Spec>,
        size: [f64; 2],
        layout: [f64; 2],
        start: V2,
    ) -> Option<Placed> {
        let known = self.softs.iter().position(|soft| soft.id == id);
        let index = match known {
            Some(at) if self.softs[at].size == size && self.softs[at].spec == *spec => at,
            _ => {
                if let Some(at) = known {
                    self.softs.remove(at);
                }
                let soft = self.soften(id, spec, size, start)?;
                self.softs.push(soft);
                self.softs.len() - 1
            }
        };
        let soft = &mut self.softs[index];
        soft.drawn = true;
        soft.settle(self.soft_alpha);
        let shift = [f64::from(soft.center.x) - layout[0], f64::from(soft.center.y) - layout[1]];
        let outline = spec.is_filled().then(|| {
            use std::fmt::Write;
            let corner = [f64::from(soft.center.x) - size[0] / 2., f64::from(soft.center.y) - size[1] / 2.];
            let mut text = String::with_capacity(soft.shown.len() * 40);
            for (index, [x, y]) in soft.shown.iter().enumerate() {
                let letter = if index == 0 { 'M' } else { 'L' };
                let _ = write!(text, "{letter}{} {}", x - corner[0], y - corner[1]);
            }
            text.push('Z');
            text
        });
        soft.shift = shift;
        Some(Placed { shift, outline })
    }

    fn soften(&mut self, id: InstanceId, spec: &Arc<Spec>, size: [f64; 2], start: V2) -> Option<Soft> {
        let used: usize = self.softs.iter().map(|soft| soft.body.positions.len()).sum();
        if used + 8 > self.soft_limit || size[0] <= 0. || size[1] <= 0. {
            return None;
        }
        let most = (self.soft_limit - used).min(ParticleBody::MAX_PARTICLES);
        let count = spec.particles.map_or(most.min(24), |count| count.clamp(4., most as f32) as usize);
        let seed = spec.name.bytes().fold(self.config.seed, |seed, byte| {
            (seed ^ u64::from(byte)).wrapping_mul(1_099_511_628_211)
        });
        let mut body = ParticleBody::from_spec(ParticleBodySpec {
            pressure: spec.pressure,
            compressibility: spec.compressibility,
            minimum_measure: spec.least,
            stiffness: spec.stiffness,
            tear_ratio: spec.tear,
            damping: spec.damping,
            pinned: spec.pinned,
            velocity: V3::new(spec.velocity.x, spec.velocity.y, 0.),
            seed,
            ..ParticleBodySpec::new(
                spec.kind,
                V3::new(start.x, start.y, 0.),
                V3::new(size[0] as f32, size[1] as f32, 0.),
                count,
            )
        });
        body.gravity_scale = spec.gravity;
        (body.category, body.mask) = spec.sides.bits(&mut self.names);
        Some(Soft { id, drawn: true, shift: [0.; 2], spec: spec.clone(), size, body, center: V3::ZERO, shown: Vec::new() })
    }

    pub(super) fn step_softs(&mut self, elapsed: f64) {
        self.soft_alpha = 1.;
        if self.softs.is_empty() {
            return;
        }
        self.soft_time += elapsed.clamp(0., 0.1);
        if self.soft_time < STEP || !self.softs_move() {
            return;
        }
        let steps = ((self.soft_time / STEP) as usize).min(8);
        self.soft_time = (self.soft_time - steps as f64 * STEP) % STEP;
        self.soft_alpha = (self.soft_time / STEP) as f32;
        let colliders = self.colliders();
        let mut surfaces: Vec<_> = if self.softs.len() > 1 {
            self.softs.iter().map(|soft| ParticleSurface::new(&soft.body)).collect()
        } else {
            vec![None]
        };
        let gravity = self.world.def().gravity * self.config.scale;
        let gravity = V3::new(gravity.x, gravity.y, 0.);
        let [width, height] = self.size.map(|side| side as f32);
        for at in 0..self.softs.len() {
            let body = &mut self.softs[at].body;
            if body.sleeping {
                continue;
            }
            let meets = |category: u32, mask: u32| category & body.mask != 0 && mask & body.category != 0;
            let (lower, upper) = body.bounds();
            let near = surfaces.iter().enumerate().filter_map(|(other, surface)| {
                let surface = surface.as_ref().filter(|_| other != at)?;
                (meets(surface.category, surface.mask) && surface.overlaps(lower, upper, body.radius + 16.))
                    .then(|| surface.clone())
            });
            let near: Vec<_> = near.collect();
            let met: Vec<_> = colliders.iter().filter(|c| meets(c.category, c.mask)).copied().collect();
            let near = ParticleSurfaces::new(near, body.radius);
            let met = ParticleObstacles::new(&met, body.radius);
            for _ in 0..steps {
                body.step_with(
                    gravity,
                    |_, _| V3::ZERO,
                    |point, previous, radius| {
                        let mut p = near.project(met.project(point, previous));
                        if self.config.bounds {
                            p.x = p.x.clamp(radius, (width - radius).max(radius));
                            p.y = p.y.clamp(radius, (height - radius).max(radius));
                        }
                        p
                    },
                );
            }
        }
        surfaces.clear();
    }

    fn colliders(&self) -> Vec<ParticleCollider> {
        let scale = self.config.scale;
        let mut bodies: Vec<_> = self.members.values().filter(|m| !m.body.sensor).collect();
        bodies.sort_unstable_by_key(|m| m.order);
        let solid = bodies.into_iter().take(64).filter_map(|member| {
            let mut half = V3::ZERO;
            let rounded = if let loom_physics_2d::geometry::Geometry::Circle { radius, .. } = member.geometry {
                radius * scale
            } else {
                let hull = member.geometry.hull()?;
                let polygon = hull.poly();
                for index in 0..polygon.count {
                    let vertex = polygon.v.get(index);
                    half.x = half.x.max((vertex.x * scale).abs());
                    half.y = half.y.max((vertex.y * scale).abs());
                }
                hull.radius * scale
            };
            let position = self.world.position(member.id) * scale;
            let turn = Quat::from_axis_angle(self.world.angle(member.id), V3::new(0., 0., 1.));
            let mut collider = ParticleCollider::new(V3::new(position.x, position.y, 0.), half, turn);
            collider.rounded = rounded;
            (collider.category, collider.mask) = member.sides;
            collider.one_way = member.body.one_way;
            Some(collider)
        });
        solid.collect()
    }

    pub(super) fn softs_move(&self) -> bool {
        self.softs.iter().any(|soft| !soft.body.sleeping)
    }

    pub(super) fn wake_softs(&mut self) {
        for soft in &mut self.softs {
            if soft.body.sleeping {
                soft.body.wake();
            }
        }
    }

    pub(super) fn soft_named(&self, name: &str) -> Option<usize> {
        self.softs.iter().position(|soft| soft.spec.name.as_ref() == name)
    }

    pub(super) fn soft_body_record(&self, name: &str) -> Option<(f64, f64, f64, f64, bool)> {
        let soft = self.softs.get(self.soft_named(name)?)?;
        let p = soft.body.center();
        Some((
            f64::from(p.x),
            f64::from(p.y),
            f64::from(soft.body.measure()),
            f64::from(soft.body.rest_measure),
            soft.body.sleeping,
        ))
    }

    fn soft_at(&self, x: f32, y: f32) -> Option<usize> {
        let point = V3::new(x, y, 0.);
        self.softs.iter().rposition(|soft| {
            if soft.body.kind == ParticleKind::Soft && contains(&soft.shown, f64::from(x), f64::from(y)) {
                true
            } else {
                let reach = soft.body.radius + 7.;
                soft.body.positions.iter().any(|&p| (p - point).len_sq() <= reach * reach)
            }
        })
    }

    pub(super) fn hit_soft(&self, x: f32, y: f32) -> Option<&str> {
        Some(&self.softs[self.soft_at(x, y)?].spec.name)
    }

    pub(super) fn begin_soft_drag(&mut self, p: V2) -> Option<(InstanceId, V3)> {
        let at = self.soft_at(p.x, p.y)?;
        let soft = &mut self.softs[at];
        if !soft.spec.drag { return None; }
        let offset = soft.body.begin_grab(V3::new(p.x, p.y, 0.), f32::MAX)?;
        Some((soft.id, offset))
    }


    pub(super) fn nearest_soft(&self, a: V2, b: V2, mask: u32, within: f32) -> Option<(f32, V2, String)> {
        let mut best: Option<(f32, V2, String)> = None;
        let from = V3::new(a.x, a.y, 0.);
        let to = V3::new(b.x, b.y, 0.);
        for soft in &self.softs {
            if soft.body.category & mask == 0 {
                continue;
            }
            if let Some((fraction, normal)) = soft.body.raycast(from, to)
                && fraction < best.as_ref().map_or(within, |found| found.0)
            {
                best = Some((fraction, V2::new(normal.x, normal.y), soft.spec.name.to_string()));
            }
        }
        best
    }

    pub(super) fn append_soft_ids(&self, lo: V2, hi: V2, into: &mut Vec<String>) {
        for soft in &self.softs {
            if soft.spec.name.is_empty() || soft.shown.is_empty() {
                continue;
            }
            let reach = if matches!(soft.body.kind, ParticleKind::Fluid | ParticleKind::Particles) {
                f64::from(soft.body.radius * if soft.body.kind == ParticleKind::Fluid { 1.45 } else { 1. })
            } else {
                0.
            };
            let (mut min_x, mut min_y) = (f64::INFINITY, f64::INFINITY);
            let (mut max_x, mut max_y) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
            for &[px, py] in &soft.shown {
                min_x = min_x.min(px);
                min_y = min_y.min(py);
                max_x = max_x.max(px);
                max_y = max_y.max(py);
            }
            if max_x + reach >= f64::from(lo.x)
                && min_x - reach <= f64::from(hi.x)
                && max_y + reach >= f64::from(lo.y)
                && min_y - reach <= f64::from(hi.y)
            {
                into.push(soft.spec.name.to_string());
            }
        }
    }

    pub(super) fn perform_soft(&mut self, name: &str, action: &str, value: V3) {
        let Some(index) = self.soft_named(name) else { return };
        let soft = &mut self.softs[index];
        if action == "p2d.place" {
            let delta = value - soft.body.center();
            soft.body.move_by(delta);
        } else {
            soft.body.kick(value, action == "p2d.velocity");
        }
        soft.settle(1.);
    }
}

fn contains(polygon: &[[f64; 2]], x: f64, y: f64) -> bool {
    let Some(&mut mut a) = polygon.last().copied().as_mut() else {
        return false;
    };
    let mut winding = 0i32;
    for &b in polygon {
        let side = (b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1]);
        if a[1] <= y && b[1] > y && side > 0. {
            winding += 1;
        }
        if a[1] > y && b[1] <= y && side < 0. {
            winding -= 1;
        }
        a = b;
    }
    winding != 0
}
