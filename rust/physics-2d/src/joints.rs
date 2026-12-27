use crate::admission::{MAX_JOINTS, valid, valid_vector};
use crate::collision::LINEAR_SLOP;
use crate::contact_softness::ContactSoftness;
use crate::joint_rows::{Timing, axial_mass};
use crate::math::{PI, V2, left_perp, length, max, min, normalize, relative_angle, rotate};
use crate::physics_buffer::push_tight;
use crate::physics_world::PhysicsJoint;
use crate::physics_world::body_flags::AWAKE;
use crate::types::{BodyDef, BodySim, BodyType};
use crate::world::World;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JointType {
    #[default]
    Distance,
    Revolute,
    Weld,
    Mouse,
    Motor,
    Prismatic,
    Wheel,
}

#[derive(Clone, Copy, Debug)]
pub struct JointDef {
    pub kind: JointType,
    pub body_a: i32,
    pub body_b: i32,
    pub local_anchor_a: V2,
    pub local_anchor_b: V2,
    pub reference_angle: f32,
    pub collide_connected: bool,
    pub length: f32,
    pub min_length: f32,
    pub max_length: f32,
    pub enable_spring: bool,
    pub hertz: f32,
    pub damping_ratio: f32,
    pub enable_limit: bool,
    pub lower: f32,
    pub upper: f32,
    pub enable_motor: bool,
    pub motor_speed: f32,
    pub max_motor_torque: f32,
    pub max_force: f32,
    pub max_torque: f32,
    pub target: V2,
    pub linear_offset: V2,
    pub angular_offset: f32,
    pub linear_hertz: f32,
    pub angular_hertz: f32,
    pub local_axis_a: V2,
}

impl JointDef {
    pub fn new(kind: JointType, body_a: i32, body_b: i32) -> Self {
        Self {
            kind,
            body_a,
            body_b,
            local_anchor_a: V2::ZERO,
            local_anchor_b: V2::ZERO,
            reference_angle: 0.0,
            collide_connected: false,
            length: 1.0,
            min_length: 0.0,
            max_length: f32::MAX,
            enable_spring: false,
            hertz: 0.0,
            damping_ratio: 0.0,
            enable_limit: false,
            lower: 0.0,
            upper: 0.0,
            enable_motor: false,
            motor_speed: 0.0,
            max_motor_torque: 0.0,
            max_force: 0.0,
            max_torque: 0.0,
            target: V2::ZERO,
            linear_offset: V2::ZERO,
            angular_offset: 0.0,
            linear_hertz: 0.0,
            angular_hertz: 0.0,
            local_axis_a: V2::new(1.0, 0.0),
        }
    }

    fn is_valid(&self) -> bool {
        let vectors =
            [self.local_anchor_a, self.local_anchor_b, self.local_axis_a, self.target, self.linear_offset];
        let numbers = [
            self.reference_angle,
            self.length,
            self.min_length,
            self.hertz,
            self.damping_ratio,
            self.lower,
            self.upper,
            self.motor_speed,
            self.max_motor_torque,
            self.max_force,
            self.max_torque,
            self.angular_offset,
            self.linear_hertz,
            self.angular_hertz,
        ];
        vectors.into_iter().all(valid_vector)
            && numbers.into_iter().all(valid)
            && (self.max_length == f32::MAX || valid(self.max_length))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Joint {
    pub kind: JointType,
    pub alive: bool,
    pub collide_connected: bool,
    pub enable_spring: bool,
    pub enable_limit: bool,
    pub enable_motor: bool,
    pub body_a: i32,
    pub body_b: i32,
    pub next_a: i32,
    pub next_b: i32,
    pub local_a: V2,
    pub local_b: V2,
    pub reference_angle: f32,
    pub length: f32,
    pub min_length: f32,
    pub max_length: f32,
    pub hertz: f32,
    pub damping_ratio: f32,
    pub lower: f32,
    pub upper: f32,
    pub motor_speed: f32,
    pub max_motor_torque: f32,
    pub max_force: f32,
    pub max_torque: f32,
    pub target: V2,
    pub linear_offset: V2,
    pub angular_offset: f32,
    pub linear_hertz: f32,
    pub angular_hertz: f32,
    pub local_axis_a: V2,
    pub delta_angle: f32,
    pub linear_impulse: V2,
    pub angular_impulse: f32,
    pub spring_impulse: f32,
    pub motor_impulse: f32,
    pub lower_impulse: f32,
    pub upper_impulse: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Ready {
    pub anchor_a: V2,
    pub anchor_b: V2,
    pub axis_a: V2,
    pub delta_center: V2,
    pub axial_mass: f32,
    pub m_a: f32,
    pub i_a: f32,
    pub m_b: f32,
    pub i_b: f32,
    pub softness: ContactSoftness,
    pub spring_softness: ContactSoftness,
    pub angular_softness: ContactSoftness,
    pub h: f32,
}

impl Default for Ready {
    fn default() -> Self {
        Self {
            anchor_a: V2::ZERO,
            anchor_b: V2::ZERO,
            axis_a: V2::ZERO,
            delta_center: V2::ZERO,
            axial_mass: 0.0,
            m_a: 0.0,
            i_a: 0.0,
            m_b: 0.0,
            i_b: 0.0,
            softness: ContactSoftness::RIGID,
            spring_softness: ContactSoftness::RIGID,
            angular_softness: ContactSoftness::RIGID,
            h: 0.0,
        }
    }
}

impl Ready {
    pub fn new(j: &Joint, sims: &[BodySim], Timing { soft, h }: Timing) -> Self {
        let (a, b) = (&sims[j.body_a as usize], &sims[j.body_b as usize]);
        let (spring_softness, angular_softness) = j.softness(soft, h);
        Self {
            anchor_a: a.anchor(j.local_a),
            anchor_b: b.anchor(j.local_b),
            axis_a: rotate(a.q, j.local_axis_a),
            delta_center: b.c - if j.kind == JointType::Mouse { j.target } else { a.c },
            axial_mass: axial_mass(a.inv_i, b.inv_i),
            m_a: a.inv_mass,
            i_a: a.inv_i,
            m_b: b.inv_mass,
            i_b: b.inv_i,
            softness: soft,
            spring_softness,
            angular_softness,
            h,
        }
    }
}

impl PhysicsJoint for Joint {
    fn alive(&self) -> bool {
        self.alive
    }
}

impl Joint {
    fn new(d: &JointDef, (a, b): (i32, i32), (next_a, next_b): (i32, i32)) -> Self {
        Self {
            kind: d.kind,
            alive: true,
            collide_connected: d.collide_connected,
            enable_spring: d.enable_spring,
            enable_limit: d.enable_limit,
            enable_motor: d.enable_motor,
            body_a: a,
            body_b: b,
            next_a,
            next_b,
            local_a: d.local_anchor_a,
            local_b: d.local_anchor_b,
            reference_angle: d.reference_angle,
            length: max(d.length, LINEAR_SLOP),
            min_length: max(d.min_length, 0.0),
            max_length: max(d.max_length, d.min_length),
            hertz: max(0.0, d.hertz),
            damping_ratio: max(0.0, d.damping_ratio),
            lower: min(d.lower, d.upper),
            upper: max(d.lower, d.upper),
            motor_speed: d.motor_speed,
            max_motor_torque: max(0.0, d.max_motor_torque),
            max_force: max(0.0, d.max_force),
            max_torque: max(0.0, d.max_torque),
            target: d.target,
            linear_offset: d.linear_offset,
            angular_offset: d.angular_offset,
            linear_hertz: max(0.0, d.linear_hertz),
            angular_hertz: max(0.0, d.angular_hertz),
            local_axis_a: normalize(d.local_axis_a),
            delta_angle: 0.0,
            linear_impulse: V2::ZERO,
            angular_impulse: 0.0,
            spring_impulse: 0.0,
            motor_impulse: 0.0,
            lower_impulse: 0.0,
            upper_impulse: 0.0,
            h: 0.0,
        }
    }

    pub fn is_driven(&self) -> bool {
        self.enable_motor
            && self.max_motor_torque > 0.0
            && self.motor_speed != 0.0
            && matches!(self.kind, JointType::Revolute | JointType::Prismatic | JointType::Wheel)
    }

    #[inline]
    pub fn next(&self, body: i32) -> i32 {
        if self.body_a == body { self.next_a } else { self.next_b }
    }

    #[inline]
    pub fn other(&self, body: i32) -> i32 {
        if self.body_a == body { self.body_b } else { self.body_a }
    }

    #[inline]
    pub fn connects(&self, a: i32, b: i32) -> bool {
        (self.body_a == a && self.body_b == b) || (self.body_b == a && self.body_a == b)
    }

    fn softness(&self, soft: ContactSoftness, h: f32) -> (ContactSoftness, ContactSoftness) {
        let or = |x: f32, default: f32| if x > 0.0 { x } else { default };
        match self.kind {
            JointType::Mouse => (
                ContactSoftness::new(or(self.hertz, 5.0), or(self.damping_ratio, 0.7), h),
                ContactSoftness::new(0.5, 0.1, h),
            ),
            JointType::Weld => {
                let stiff = |hertz: f32| {
                    if hertz == 0.0 { soft } else { ContactSoftness::new(hertz, self.damping_ratio, h) }
                };
                (stiff(self.linear_hertz), stiff(self.angular_hertz))
            }
            JointType::Motor => {
                let zeta = or(self.damping_ratio, 1.0);
                let stiff = |hertz: f32| ContactSoftness::new(or(hertz, 5.0), zeta, h);
                (stiff(self.linear_hertz), stiff(self.angular_hertz))
            }
            JointType::Distance | JointType::Revolute | JointType::Prismatic | JointType::Wheel => {
                (ContactSoftness::new(self.hertz, self.damping_ratio, h), ContactSoftness::RIGID)
            }
        }
    }
}

fn wrapped(turn: f32) -> f32 {
    turn.sin().atan2(turn.cos())
}

const INVALID_JOINT: &str = "Invalid joint definition, body reference or joint limit reached";

impl World {
    pub fn ground_body(&mut self) -> i32 {
        if let Some(ground) = self.ground {
            return ground;
        }
        let ground = self.insert_body(&BodyDef::new(BodyType::Static, V2::ZERO), true);
        self.ground = Some(ground);
        ground
    }

    pub fn create_joint(&mut self, d: &JointDef) -> i32 {
        if (self.free_joints.is_empty() && self.joints.len() >= MAX_JOINTS) || !d.is_valid() {
            return self.reject(INVALID_JOINT);
        }
        let a = if d.kind == JointType::Mouse { self.ground_body() } else { d.body_a };
        let b = d.body_b;
        if !self.is_valid(a) || !self.is_valid(b) || a == b {
            return self.reject(INVALID_JOINT);
        }
        let (ia, ib) = (a as usize, b as usize);
        if !self.sims[ia].is_dynamic() && !self.sims[ib].is_dynamic() {
            return self.reject(INVALID_JOINT);
        }
        let joint = Joint::new(d, (a, b), (self.sims[ia].first_joint, self.sims[ib].first_joint));
        let id = if let Some(recycled) = self.free_joints.pop() {
            self.joints[recycled as usize] = joint;
            recycled
        } else {
            push_tight(&mut self.joints, joint);
            self.joints.len() as i32 - 1
        };
        self.joint_plan.forget();
        self.sims[ia].first_joint = id;
        self.sims[ib].first_joint = id;
        if !d.collide_connected {
            for i in (0..self.contacts.len()).rev() {
                let c = &self.contacts[i];
                if (c.body_a == a && c.body_b == b) || (c.body_a == b && c.body_b == a) {
                    self.destroy_contact(i);
                }
            }
        }
        self.wake(a);
        self.wake(b);
        id
    }

    pub fn destroy_joint(&mut self, joint: i32) {
        let Some((a, b)) = self.live_joint(joint).map(|j| (j.body_a, j.body_b)) else { return };
        self.unlink_joint(joint, a);
        self.unlink_joint(joint, b);
        self.joints[joint as usize].alive = false;
        self.free_joints.push(joint);
        self.wake(a);
        self.wake(b);
        for body in [a, b] {
            let mut shape = self.sims[body as usize].first_shape;
            while shape != -1 {
                self.mark_moved(shape);
                shape = self.shapes[shape as usize].next;
            }
        }
    }

    fn unlink_joint(&mut self, joint: i32, body: i32) {
        let mut previous = -1;
        let mut current = self.sims[body as usize].first_joint;
        while current != -1 {
            let next = self.joints[current as usize].next(body);
            if current == joint {
                if previous == -1 {
                    self.sims[body as usize].first_joint = next;
                } else {
                    let link = &mut self.joints[previous as usize];
                    if link.body_a == body { link.next_a = next } else { link.next_b = next }
                }
                return;
            }
            previous = current;
            current = next;
        }
    }

    #[inline]
    fn live_joint(&self, joint: i32) -> Option<&Joint> {
        self.joints.get(joint as usize).filter(|j| j.alive)
    }

    pub fn set_joint_target(&mut self, joint: i32, target: V2) {
        let Some(body) = self.live_joint(joint).map(|j| j.body_b) else { return };
        if valid_vector(target) {
            self.joints[joint as usize].target = target;
            self.wake(body);
        }
    }

    pub fn set_joint_anchor_a(&mut self, joint: i32, local: V2) {
        let Some(&Joint { body_a, body_b, local_a, .. }) = self.live_joint(joint) else { return };
        if valid_vector(local) && local_a != local {
            self.joints[joint as usize].local_a = local;
            self.wake(body_a);
            self.wake(body_b);
        }
    }

    pub fn set_motor_speed(&mut self, joint: i32, speed: f32) {
        let Some(&Joint { body_a, body_b, .. }) = self.live_joint(joint) else { return };
        if valid(speed) {
            self.joints[joint as usize].motor_speed = speed;
            self.wake(body_a);
            self.wake(body_b);
        }
    }

    pub fn restart_turns(&mut self, body: i32, given: f32) {
        if !self.is_valid(body) || !valid(given) {
            return;
        }
        let mut i = self.sims[body as usize].first_joint;
        while i != -1 {
            let j = self.joints[i as usize];
            let opened = if j.body_a == body { self.angle(j.body_b) - given } else { given - self.angle(j.body_a) };
            let turn = opened - j.reference_angle;
            let left = turn - j.delta_angle;
            let excess = |x: f32| max(max(j.lower - x, x - j.upper), 0.0);
            let mut count = wrapped(turn);
            let opposite = if count.abs() > PI - 0.001 { -count } else { count };
            for other in [opposite, turn, j.delta_angle + wrapped(left)] {
                if excess(other) < excess(count) - 0.001 {
                    count = other;
                }
            }
            self.joints[i as usize].delta_angle = count;
            i = j.next(body);
        }
    }

    pub fn is_joint_alive(&self, joint: i32) -> bool {
        self.live_joint(joint).is_some()
    }

    pub fn joint_type(&self, joint: i32) -> Option<JointType> {
        self.live_joint(joint).map(|j| j.kind)
    }

    pub fn joints(&self) -> &[Joint] {
        &self.joints
    }

    pub fn joint_count(&self) -> usize {
        self.joints.len() - self.free_joints.len()
    }

    pub fn joint_impulse(&self, joint: i32) -> f32 {
        self.live_joint(joint).map_or(0.0, |j| {
            [j.angular_impulse, j.motor_impulse, j.spring_impulse, j.lower_impulse, j.upper_impulse]
                .into_iter()
                .fold(length(j.linear_impulse), |most, impulse| max(most, impulse.abs()))
        })
    }

    pub fn joint_reaction_force(&self, joint: i32) -> V2 {
        let Some(j) = self.live_joint(joint).filter(|j| j.h > 0.0) else { return V2::ZERO };
        let (a, b) = (&self.sims[j.body_a as usize], &self.sims[j.body_b as usize]);
        match j.kind {
            JointType::Distance => {
                let axis = normalize(b.transform().apply(j.local_b) - a.transform().apply(j.local_a));
                (j.linear_impulse.x + j.spring_impulse + j.lower_impulse - j.upper_impulse) / j.h * axis
            }
            JointType::Prismatic | JointType::Wheel => {
                let axis = rotate(a.q, j.local_axis_a);
                let motor = if j.kind == JointType::Prismatic { j.motor_impulse } else { 0.0 };
                let axial = j.spring_impulse + motor + j.lower_impulse - j.upper_impulse;
                (axial * axis + j.linear_impulse.x * left_perp(axis)) / j.h
            }
            JointType::Revolute | JointType::Weld | JointType::Mouse | JointType::Motor => j.linear_impulse / j.h,
        }
    }

    pub(crate) fn prepare_joints(&mut self, h: f32, soft: ContactSoftness) {
        self.active_joints.clear();
        for (i, j) in self.joints.iter_mut().enumerate() {
            let (a, b) = (j.body_a as usize, j.body_b as usize);
            if !j.alive || (self.states[a].flags | self.states[b].flags) & AWAKE == 0 {
                continue;
            }
            self.active_joints.push(i as i32);
            j.h = h;
            if j.kind != JointType::Revolute || j.enable_limit {
                let known = if j.kind == JointType::Revolute { j.delta_angle } else { 0.0 };
                let turned = relative_angle(self.sims[b].q, self.sims[a].q);
                j.delta_angle = known + wrapped(turned - j.reference_angle - known);
            }
        }
        let bodies = (&self.sims[..], &self.states[..]);
        self.joint_plan.plan(self.active_joints.as_slice(), &self.joints, bodies, Timing { soft, h });
    }
}
