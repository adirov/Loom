use super::{Body, Fields, Result, Simulation, V2, body_type, flag, number};
use crate::display::theme::{Ink, Theme};
use crate::layout::page::label;
use crate::model::Value;
use crate::values::Values;
use loom_physics_2d::world::World;
use loom_physics_2d::{
    geometry::Geometry,
    joints::{JointDef, JointType},
    math::{PI, dot, inv_rotate, length, normalize},
    types::{BodyDef, BodyType, ShapeDef},
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Spring,
    Distance,
    Rope,
    Revolute,
    Weld,
    Prismatic,
    Wheel,
    Motor,
    Mouse,
    Gear,
    Pulley,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::display) struct Link {
    kind: Kind,
    to: Option<u32>,
    at: V2,
    anchor: Option<V2>,
    guide: Option<V2>,
    axis: Option<V2>,
    length: Option<f32>,
    least: Option<f32>,
    most: Option<f32>,
    lower: Option<f32>,
    upper: Option<f32>,
    hertz: Option<f32>,
    damping: Option<f32>,
    motor: Option<f32>,
    torque: Option<f32>,
    force: Option<f32>,
    ratio: f32,
    strength: f32,
    collides: bool,
    links: usize,
    width: f32,
    ink: Ink,
}

impl Link {
    pub(in crate::display) fn read_all(f: &Fields<'_>, theme: &mut Theme) -> Result<Option<Vec<Self>>> {
        let Value::List(items) = f.record else {
            return Ok(matches!(f.record, Value::Record(_)).then(|| Self::read(f, theme)).transpose()?.map(|link| vec![link]));
        };
        let mut links = Vec::new();
        for &record in f.values.list(items)?.iter().take(16) {
            if matches!(record, Value::Record(_)) {
                links.push(Self::read(&Fields { values: f.values, record }, theme)?);
            }
        }
        Ok((!links.is_empty()).then_some(links))
    }

    fn read(f: &Fields<'_>, theme: &mut Theme) -> Result<Self> {
        let ink = match f.find("color")? {
            Some(color) => f.ink(color, theme)?,
            None => Ink::NONE,
        };
        Self::fields(f, ink)
    }

    fn fields(f: &Fields<'_>, ink: Ink) -> Result<Self> {
        let most = |name: &str, limit: f32| -> Result<Option<f32>> {
            Ok(f.input(name)?.double().filter(|v| v.is_finite()).map(|v| (v as f32).clamp(-limit, limit)))
        };
        let point = |name: &str| -> Result<Option<V2>> {
            let fit = |v: f64| v.clamp(-20_000., 20_000.) as f32;
            Ok(f.point(name)?.map(|[x, y]| V2::new(fit(x), fit(y))))
        };
        let kind = match f.input("kind")?.text() {
            Some("distance") => Kind::Distance,
            Some("rope") => Kind::Rope,
            Some("revolute") => Kind::Revolute,
            Some("weld") => Kind::Weld,
            Some("prismatic") => Kind::Prismatic,
            Some("wheel") => Kind::Wheel,
            Some("motor") => Kind::Motor,
            Some("mouse") => Kind::Mouse,
            Some("gear") => Kind::Gear,
            Some("pulley") => Kind::Pulley,
            _ => Kind::Spring,
        };
        let links = if kind == Kind::Rope { most("links", 20_000.)?.unwrap_or(0.).clamp(0., 64.) as usize } else { 0 };
        Ok(Self {
            kind,
            to: f.input("to")?.text().and_then(label),
            at: point("at")?.unwrap_or(V2::ZERO),
            anchor: point("anchor")?,
            guide: point("pulleyAnchor")?,
            axis: point("axis")?,
            length: most("length", 20_000.)?,
            least: most("min", 20_000.)?,
            most: most("max", 20_000.)?,
            lower: most("lower", 20_000.)?,
            upper: most("upper", 20_000.)?,
            hertz: most("hertz", 120.)?,
            damping: most("damping", 100.)?,
            motor: most("motor", 7200.)?,
            torque: most("torque", 1e6)?,
            force: most("force", 20_000.)?,
            ratio: number(f, "ratio", 1., 0.05, 20.)?,
            strength: number(f, "breakImpulse", 0., 0., 1e6)?,
            collides: flag(f, "collide", false)?,
            links,
            width: number(f, "width", 3., 1., 40.)?,
            ink,
        })
    }

    #[cfg(test)]
    pub(super) fn spring(hertz: f32, damping: f32) -> Self {
        Self {
            kind: Kind::Spring,
            to: None,
            at: V2::ZERO,
            anchor: None,
            guide: None,
            axis: None,
            length: Some(0.),
            least: None,
            most: None,
            lower: None,
            upper: None,
            hertz: Some(hertz),
            damping: Some(damping),
            motor: None,
            torque: None,
            force: None,
            ratio: 1.,
            strength: 0.,
            collides: false,
            links: 0,
            width: 3.,
            ink: Ink::NONE,
        }
    }

    #[cfg(test)]
    pub(super) fn rope(to: u32, most: f32, links: usize) -> Self {
        Self { kind: Kind::Rope, to: Some(to), length: None, most: Some(most), links, ..Self::spring(0., 0.) }
    }

    pub(in crate::display::scene) fn is_chain(&self) -> bool {
        self.links >= 2
    }
}

#[derive(Clone, Copy)]
enum Ratio {
    Gear { slip: f32, turned: [f32; 2] },
    Pulley { guides: [V2; 2], total: f32 },
}

pub struct Tie {
    owner: i32,
    target: Option<i32>,
    anchored: Option<u32>,
    pub follows: bool,
    slot: usize,
    pub origin: V2,
    pub base: V2,
    local: V2,
    pub joints: Vec<i32>,
    pub links: Vec<i32>,
    pub half: f32,
    pub width: f32,
    ink: Ink,
    pub strength: f32,
    ratio: f32,
    coupling: Option<Ratio>,
    pub impulse: f32,
}

impl Tie {
    pub(super) fn count(&self) -> usize {
        self.joints.len().max(1)
    }

    fn anchor_joints(&self) -> &[i32] {
        let count = if self.links.is_empty() { 1 } else { 2 };
        &self.joints[..count.min(self.joints.len())]
    }
}

pub(in crate::display::scene) struct Chain {
    pub points: Vec<[f64; 2]>,
    pub width: f64,
    pub ink: Ink,
}

impl Simulation {
    pub(super) fn tie(&mut self, mut place: impl FnMut(u32) -> Option<V2>) {
        let scale = self.config.scale;
        for at in 0..self.ties.len() {
            let tie = &self.ties[at];
            if let Some(name) = tie.anchored
                && let Some(point) = place(name)
            {
                self.shift_anchor(at, self.ties[at].base + (point - self.ties[at].origin) / scale);
            }
        }
        if !std::mem::take(&mut self.untied) {
            return;
        }
        let mut order: Vec<_> = self.members.values().filter(|m| !m.tied).map(|m| (m.order, m.id)).collect();
        order.sort_unstable();
        for (_, owner) in order {
            let Some(member) = self.members.values().find(|m| m.id == owner) else { continue };
            let Some(links) = member.links.clone() else { continue };
            let (broken, body, start) = (member.broken, member.body.clone(), member.start);
            let round = member.circle;
            let mut whole = true;
            for (slot, link) in links.iter().enumerate() {
                if broken & 1 << slot != 0 || self.ties.iter().any(|t| t.owner == owner && t.slot == slot) {
                    continue;
                }
                let target = link.to.and_then(|name| {
                    self.members.values().filter(|m| m.name == Some(name)).max_by_key(|m| m.order).map(|m| (m.id, m.circle))
                }).filter(|&(id, _)| id != owner);
                let anchor = match (link.to, target) {
                    (Some(name), None) => match place(name) {
                        Some(point) => Some((name, point)),
                        None => {
                            whole = false;
                            continue;
                        }
                    },
                    _ => None,
                };
                if self.joints >= self.joint_limit {
                    break;
                }
                self.build(owner, &body, round, start, link, slot, target, anchor);
            }
            if let Some(member) = self.members.values_mut().find(|m| m.id == owner) {
                member.tied = whole;
            }
            self.untied |= !whole;
        }
    }

    pub(super) fn follow_layout(&mut self, owner: i32, start: V2) {
        for at in 0..self.ties.len() {
            let tie = &self.ties[at];
            if tie.owner == owner && tie.follows {
                self.shift_anchor(at, tie.base + (start - tie.origin) / self.config.scale);
            }
        }
    }

    fn shift_anchor(&mut self, at: usize, local: V2) {
        let tie = &mut self.ties[at];
        if tie.local == local {
            return;
        }
        tie.local = local;
        for &joint in tie.anchor_joints() {
            self.world.set_joint_anchor_a(joint, local);
        }
    }

    pub(super) fn untie(&mut self, lost: impl Fn(i32, Option<i32>) -> bool) {
        for at in (0..self.ties.len()).rev() {
            let (owner, target) = (self.ties[at].owner, self.ties[at].target);
            if lost(owner, target) {
                self.cut(at);
                if let Some(member) = self.members.values_mut().find(|m| m.id == owner) {
                    member.tied = false;
                    self.untied = true;
                }
            }
        }
    }

    fn cut(&mut self, at: usize) {
        let tie = self.ties.remove(at);
        for &joint in &tie.joints {
            self.world.destroy_joint(joint);
        }
        for &link in &tie.links {
            self.world.destroy_body(link);
        }
        self.joints = self.joints.saturating_sub(tie.count());
    }

    pub(super) fn break_ties(&mut self) {
        for at in (0..self.ties.len()).rev() {
            let tie = &self.ties[at];
            if tie.strength <= 0. {
                continue;
            }
            let impulse = tie.joints.iter().map(|&j| self.world.joint_impulse(j)).reduce(f32::max).unwrap_or(tie.impulse);
            if impulse >= tie.strength {
                let (owner, slot) = (tie.owner, tie.slot);
                if let Some(member) = self.members.values_mut().find(|m| m.id == owner) {
                    member.broken |= 1 << slot;
                }
                self.cut(at);
            }
        }
    }

    pub(in crate::display::scene) fn chains(&self) -> impl Iterator<Item = Chain> + '_ {
        let alpha = self.shown_alpha;
        let scale = f64::from(self.config.scale);
        let ground = self.ground;
        self.ties.iter().filter(|tie| !tie.links.is_empty()).map(move |tie| {
            let at = |body: i32, point: V2| {
                let p = self.world.interpolated_transform(body, alpha).apply(point);
                [f64::from(p.x) * scale, f64::from(p.y) * scale]
            };
            let first = at(tie.target.or(ground).unwrap_or(0), tie.local);
            let rest = tie.links.iter().map(|&link| at(link, V2::new(tie.half, 0.)));
            Chain { points: std::iter::once(first).chain(rest).collect(), width: f64::from(tie.width), ink: tie.ink }
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        &mut self,
        owner: i32,
        body: &Body,
        round: bool,
        start: V2,
        link: &Link,
        slot: usize,
        target: Option<(i32, bool)>,
        anchor: Option<(u32, V2)>,
    ) {
        let ground = self.world.ground_body();
        self.ground = Some(ground);
        let occupied = if link.is_chain() {
            self.members.len() + self.ties.iter().map(|t| t.links.len()).sum::<usize>()
        } else {
            0
        };
        let mut factory = Factory {
            world: &mut self.world,
            scale: self.config.scale,
            gravity: length(self.config.gravity / self.config.scale),
            dynamic: body.kind == BodyType::Dynamic || (matches!(link.kind, Kind::Gear | Kind::Pulley)
                && target.is_some_and(|(id, _)| body_type(&self.members, id) == Some(BodyType::Dynamic))),
            free_joints: self.joint_limit.saturating_sub(self.joints),
            free_bodies: self.config.limit.min(self.limit).saturating_sub(occupied),
        };
        if let Some(tie) = factory.build(ground, owner, round, start, link, slot, target, anchor) {
            self.joints += tie.count();
            self.ties.push(tie);
        }
    }

    pub(super) fn set_motor(&mut self, owner: i32, speed: f32) {
        let s = self.config.scale;
        for tie in &self.ties {
            if tie.owner != owner || !tie.links.is_empty() {
                continue;
            }
            for &joint in &tie.joints {
                let prismatic = self.world.joint_type(joint) == Some(JointType::Prismatic);
                self.world.set_motor_speed(
                    joint,
                    if prismatic { speed / s } else { speed * PI / 180. },
                );
            }
        }
    }

    pub(super) fn couple(&mut self, step: f32) {
        for tie in &mut self.ties {
            tie.solve(&mut self.world, step);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Attachment {
    pub owner: i32,
    pub target: i32,
    pub scale: f32,
    pub point: [f32; 2],
    pub free_joints: usize,
    pub limit: usize,
    pub anchored: bool,
    pub round: bool,
    pub target_round: bool,
}

struct Factory<'a> {
    world: &'a mut World,
    scale: f32,
    gravity: f32,
    dynamic: bool,
    free_joints: usize,
    free_bodies: usize,
}

pub fn connect(world: &mut World, values: Values<'_>, record: Value, p: Attachment) -> Option<Tie> {
    if !(1.0..=1000.0).contains(&p.scale) || !world.is_valid(p.owner) || p.free_joints == 0 {
        return None;
    }
    let link = Link::fields(&Fields { values, record }, Ink::NONE).ok()?;
    let ground = if p.target < 0 {
        world.ground_body()
    } else if p.target != p.owner && world.is_valid(p.target) {
        p.target
    } else {
        return None;
    };
    let point = V2::new(p.point[0], p.point[1]);
    let anchor = p.anchored.then_some((0, point));
    let target = (p.target >= 0).then_some((p.target, p.target_round));
    let mut factory = Factory {
        scale: p.scale,
        gravity: length(world.def().gravity),
        dynamic: world.body_type(p.owner) == BodyType::Dynamic || world.body_type(ground) == BodyType::Dynamic,
        free_joints: p.free_joints,
        free_bodies: p.limit.saturating_sub(world.body_count()),
        world,
    };
    factory.build(ground, p.owner, p.round, point, &link, 0, target, anchor)
}

impl Factory<'_> {
    #[allow(clippy::too_many_arguments)]
    fn build(
        &mut self,
        ground: i32,
        owner: i32,
        round: bool,
        start: V2,
        link: &Link,
        slot: usize,
        target: Option<(i32, bool)>,
        anchor: Option<(u32, V2)>,
    ) -> Option<Tie> {
        let s = self.scale;
        let other = target.map_or(ground, |(id, _)| id);
        let (ours, theirs) = (self.world.transform(owner), self.world.transform(other));
        let at = link.at / s;
        let pin = ours.apply(at);
        let offset = link.anchor.unwrap_or(V2::ZERO);
        let mut follows = false;
        let mut origin = V2::ZERO;
        let held = if target.is_some() {
            theirs.apply(offset / s)
        } else if let Some((_, point)) = anchor {
            origin = point;
            (origin + offset) / s
        } else if link.anchor.is_some() {
            offset / s
        } else {
            follows = true;
            origin = start;
            origin / s + at
        };
        let apart = length(pin - held);
        let gravity = self.gravity.max(10.);
        let mass = self.world.mass(owner).max(0.01);
        let positive = |value: Option<f32>, fallback: f32| value.unwrap_or(fallback).max(0.);
        let mut tie = Tie {
            owner,
            target: target.map(|(id, _)| id),
            anchored: anchor.map(|(name, _)| name),
            follows,
            slot,
            origin,
            base: V2::ZERO,
            local: V2::ZERO,
            joints: Vec::new(),
            links: Vec::new(),
            half: 0.,
            width: 0.,
            ink: link.ink,
            strength: link.strength,
            ratio: link.ratio,
            coupling: None,
            impulse: 0.,
        };
        let mut joint;
        match link.kind {
            Kind::Gear | Kind::Pulley => {
                let moves = self.dynamic;
                if target.is_none() || !moves {
                    return None;
                }
                tie.coupling = Some(if link.kind == Kind::Gear {
                    Ratio::Gear { slip: 0., turned: [theirs.angle(), ours.angle()] }
                } else {
                    let above = V2::new(0., -100.);
                    let guides = [
                        link.anchor.unwrap_or(theirs.p * s + above) / s,
                        link.guide.unwrap_or(ours.p * s + above) / s,
                    ];
                    let total = length(theirs.p - guides[0]) + link.ratio * length(ours.p - guides[1]);
                    Ratio::Pulley { guides, total }
                });
                (tie.follows, tie.anchored) = (false, None);
                return Some(tie);
            }
            Kind::Revolute | Kind::Weld | Kind::Prismatic | Kind::Wheel => {
                let kind = match link.kind {
                    Kind::Revolute => JointType::Revolute,
                    Kind::Weld => JointType::Weld,
                    Kind::Prismatic => JointType::Prismatic,
                    _ => JointType::Wheel,
                };
                let on_chassis = link.kind == Kind::Wheel && target.is_some_and(|(_, circle)| circle) && !round;
                let (frame, wheel, xf_frame, xf_wheel, pin) =
                    if on_chassis { (owner, other, ours, theirs, held) } else { (other, owner, theirs, ours, pin) };
                joint = JointDef::new(kind, frame, wheel);
                joint.local_anchor_a = xf_frame.inv_apply(pin);
                joint.local_anchor_b = xf_wheel.inv_apply(pin);
                joint.reference_angle = xf_wheel.angle() - xf_frame.angle();
                let slides = matches!(link.kind, Kind::Prismatic | Kind::Wheel);
                let unit = if slides { 1. / s } else { PI / 180. };
                if let Some(lower) = link.lower {
                    (joint.enable_limit, joint.lower, joint.upper) = (true, lower * unit, 1e12);
                }
                if let Some(upper) = link.upper {
                    (joint.enable_limit, joint.upper) = (true, upper * unit);
                    if link.lower.is_none() {
                        joint.lower = -1e12;
                    }
                }
                if let Some(motor) = link.motor {
                    joint.enable_motor = true;
                    joint.motor_speed = if link.kind == Kind::Prismatic { motor / s } else { motor * PI / 180. };
                    joint.max_motor_torque = positive(link.torque, 200. * mass * gravity);
                }
                if slides {
                    let axis = link.axis.unwrap_or(if link.kind == Kind::Wheel { V2::new(0., 1.) } else { V2::new(1., 0.) });
                    let axis = if length(axis) > 0. { normalize(axis) } else { V2::new(0., 1.) };
                    joint.local_axis_a = inv_rotate(xf_frame.q, axis);
                }
                if link.kind == Kind::Weld {
                    joint.linear_hertz = positive(link.hertz, 0.);
                    joint.angular_hertz = joint.linear_hertz;
                    joint.damping_ratio = positive(link.damping, 1.);
                } else if link.kind == Kind::Wheel || link.hertz.is_some() {
                    joint.enable_spring = true;
                    joint.hertz = positive(link.hertz, 4.);
                    joint.damping_ratio = positive(link.damping, 0.7);
                }
            }
            Kind::Motor => {
                joint = JointDef::new(JointType::Motor, other, owner);
                joint.linear_offset = theirs.inv_apply(ours.p);
                joint.angular_offset = link.motor.map_or(ours.angle() - theirs.angle(), |m| m * PI / 180.);
                joint.linear_hertz = positive(link.hertz, 6.);
                joint.angular_hertz = joint.linear_hertz;
                joint.damping_ratio = positive(link.damping, 0.7);
                joint.max_force = positive(link.force, 100. * mass * gravity);
                joint.max_torque = positive(link.torque, 100. * mass * gravity);
            }
            Kind::Mouse => {
                joint = JointDef::new(JointType::Mouse, -1, owner);
                joint.local_anchor_b = at;
                joint.target = held;
                joint.hertz = positive(link.hertz, 6.);
                joint.damping_ratio = positive(link.damping, 0.7);
                joint.max_force = positive(link.force, 1000. * mass * gravity);
            }
            Kind::Spring | Kind::Distance | Kind::Rope => {
                joint = JointDef::new(JointType::Distance, other, owner);
                joint.local_anchor_a = theirs.inv_apply(held);
                joint.local_anchor_b = at;
                joint.length = link.length.map_or(apart, |v| v.max(0.) / s);
                match link.kind {
                    Kind::Distance => joint.enable_spring = link.least.is_some() || link.most.is_some(),
                    Kind::Rope => {
                        joint.enable_spring = true;
                        joint.min_length = 0.;
                        joint.max_length = link.most.map_or(joint.length.max(0.01), |v| v.max(0.) / s);
                    }
                    _ => {
                        joint.enable_spring = true;
                        joint.hertz = positive(link.hertz, 4.);
                        joint.damping_ratio = positive(link.damping, 0.5);
                    }
                }
                if let Some(least) = link.least {
                    joint.min_length = least.max(0.) / s;
                    joint.enable_limit = true;
                }
                if link.kind != Kind::Rope
                    && let Some(most) = link.most
                {
                    joint.max_length = joint.min_length.max(most / s);
                }
            }
        }
        joint.collide_connected = link.collides;
        (tie.base, tie.local) = (joint.local_anchor_a, joint.local_anchor_a);
        if link.is_chain() {
            if link.links + 2 > self.free_joints || link.links > self.free_bodies {
                return None;
            }
            self.chain(&mut tie, link, [other, owner], [held, pin], joint.max_length);
        } else {
            let made = self.world.create_joint(&joint);
            if made < 0 {
                return None;
            }
            tie.joints.push(made);
        }
        Some(tie)
    }

    fn chain(&mut self, tie: &mut Tie, link: &Link, [first, last]: [i32; 2], [from, to]: [V2; 2], most: f32) {
        let width = link.width / self.scale;
        let count = link.links as f32;
        let span = length(to - from);
        let total = span.max(count * width);
        let along = if span > 0.001 { normalize(to - from) } else { V2::new(0., 1.) };
        let half = total / count / 2.;
        let angle = along.y.atan2(along.x);
        let shape = ShapeDef {
            density: 0.5,
            friction: 0.4,
            category: 0x8000_0000,
            mask: !0x8000_0000,
            events: false,
            ..ShapeDef::default()
        };
        let reach = (half - width / 2.).max(0.001);
        let hull = Geometry::Capsule { a: V2::new(-reach, 0.), b: V2::new(reach, 0.), radius: width / 2. };
        let mut previous = first;
        let mut point = from;
        for index in 0..link.links {
            let center = from + along * (half * (2 * index + 1) as f32);
            let made = self.world.create_body(&BodyDef {
                angle,
                linear_damping: 0.1,
                angular_damping: 0.5,
                ..BodyDef::new(BodyType::Dynamic, center)
            });
            if !self.world.is_valid(made) {
                break;
            }
            self.world.add_shape(made, &hull, &shape);
            tie.links.push(made);
            self.pin(tie, previous, made, point, point);
            previous = made;
            point = center + along * half;
        }
        self.pin(tie, previous, last, point, to);
        let mut rope = JointDef::new(JointType::Distance, first, last);
        rope.local_anchor_a = self.world.transform(first).inv_apply(from);
        rope.local_anchor_b = self.world.transform(last).inv_apply(to);
        rope.enable_spring = true;
        rope.max_length = total.max(if most < f32::MAX { most.min(total * 1.5) } else { total }) * 1.01;
        rope.length = rope.max_length;
        let made = self.world.create_joint(&rope);
        if made >= 0 {
            tie.joints.insert(0, made);
        }
        (tie.half, tie.width) = (half, width * self.scale);
    }

    fn pin(&mut self, tie: &mut Tie, a: i32, b: i32, from: V2, to: V2) {
        let mut joint = JointDef::new(JointType::Revolute, a, b);
        joint.local_anchor_a = self.world.transform(a).inv_apply(from);
        joint.local_anchor_b = self.world.transform(b).inv_apply(to);
        joint.reference_angle = self.world.angle(b) - self.world.angle(a);
        let made = self.world.create_joint(&joint);
        if made >= 0 {
            tie.joints.push(made);
        }
    }
}

impl Tie {
    pub fn coupled(&self) -> bool {
        self.coupling.is_some()
    }

    pub fn solve(&mut self, world: &mut World, step: f32) {
        let tie = self;
        let push = |error: f32| (error * 0.16 / step).clamp(-20., 20.);
        let scaled = |value: f32, factor: f32| if value > 0. { factor / value } else { 0. };
        let (Some(coupling), Some(a)) = (&mut tie.coupling, tie.target) else {
            return;
        };
        let b = tie.owner;
        if !world.is_awake(a) && !world.is_awake(b) {
            return;
        }
        match coupling {
            Ratio::Gear { slip, turned } => {
                let now = [world.angle(a), world.angle(b)];
                let turn = |now: f32, before: f32| {
                    let (circle, moved) = (2. * PI, now - before);
                    moved - circle * (moved / circle).round_ties_even()
                };
                *slip += turn(now[0], turned[0]) + tie.ratio * turn(now[1], turned[1]);
                *turned = now;
                let weight = scaled(world.inertia(a), 1.) + scaled(world.inertia(b), tie.ratio * tie.ratio);
                if weight <= 0. {
                    return;
                }
                let speed = world.angular_velocity(a) + tie.ratio * world.angular_velocity(b);
                let impulse = -(speed + push(*slip)) / weight;
                world.apply_angular_impulse(a, impulse);
                world.apply_angular_impulse(b, impulse * tie.ratio);
                tie.impulse = impulse.abs();
            }
            Ratio::Pulley { guides, total } => {
                let (da, db) = (world.position(a) - guides[0], world.position(b) - guides[1]);
                let (la, lb) = (length(da), length(db));
                if la <= 0.001 || lb <= 0.001 {
                    return;
                }
                let (ua, ub) = (da / la, db / lb);
                let weight = scaled(world.mass(a), 1.) + scaled(world.mass(b), tie.ratio * tie.ratio);
                if weight <= 0. {
                    return;
                }
                let speed = dot(world.linear_velocity(a), ua) + tie.ratio * dot(world.linear_velocity(b), ub);
                let impulse = -(speed + push(la + tie.ratio * lb - *total)) / weight;
                world.apply_linear_impulse(a, ua * impulse, None);
                world.apply_linear_impulse(b, ub * (impulse * tie.ratio), None);
                tie.impulse = impulse.abs();
            }
        }
    }
}
