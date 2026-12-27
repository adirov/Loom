use std::sync::Mutex;

use loom_terrain_particles::{
    rig::{
        Binding, ChainBinding, FootIk, GroundHit, LocalPose, Locomotion, LocomotionFrame, LookAt,
        Playback, PoseFrame, Rig, Spring,
    },
    rig_math::{self, Mat4, Quat, Vec3},
};

const MAX_FEET: usize = 4;
const MAX_CHAINS: usize = 8;
const MAX_LINKS: usize = 11;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigVector {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl From<Vec3> for LoomRigVector {
    fn from([x, y, z]: Vec3) -> Self {
        Self { x, y, z }
    }
}

impl From<LoomRigVector> for Vec3 {
    fn from(v: LoomRigVector) -> Self {
        [v.x, v.y, v.z]
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigQuaternion {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl From<Quat> for LoomRigQuaternion {
    fn from([x, y, z, w]: Quat) -> Self {
        Self { x, y, z, w }
    }
}

impl From<LoomRigQuaternion> for Quat {
    fn from(v: LoomRigQuaternion) -> Self {
        [v.x, v.y, v.z, v.w]
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigMatrix {
    pub columns: [LoomRigQuaternion; 4],
}

impl From<Mat4> for LoomRigMatrix {
    fn from(m: Mat4) -> Self {
        Self {
            columns: m.map(Into::into),
        }
    }
}

impl From<LoomRigMatrix> for Mat4 {
    fn from(m: LoomRigMatrix) -> Self {
        m.columns.map(Into::into)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigPose {
    pub translation: LoomRigVector,
    pub rotation: LoomRigQuaternion,
    pub scale: LoomRigVector,
}

impl From<LocalPose> for LoomRigPose {
    fn from(pose: LocalPose) -> Self {
        Self {
            translation: pose.translation.into(),
            rotation: pose.rotation.into(),
            scale: pose.scale.into(),
        }
    }
}

impl From<LoomRigPose> for LocalPose {
    fn from(pose: LoomRigPose) -> Self {
        Self {
            translation: pose.translation.into(),
            rotation: pose.rotation.into(),
            scale: pose.scale.into(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigJoint {
    pub parent: i32,
    pub pose: LoomRigPose,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigSpring {
    pub stiffness: f32,
    pub damping: f32,
    pub gravity: LoomRigVector,
    pub wind: LoomRigVector,
    pub scene_wind: u32,
}

impl TryFrom<LoomRigSpring> for Spring {
    type Error = ();

    fn try_from(spring: LoomRigSpring) -> Result<Self, Self::Error> {
        if spring.scene_wind > 1 {
            return Err(());
        }
        Ok(Self {
            stiffness: spring.stiffness,
            damping: spring.damping,
            gravity: spring.gravity.into(),
            wind: spring.wind.into(),
            scene_wind: spring.scene_wind != 0,
        })
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigSpringInput {
    pub joint_count: u32,
    pub spring: LoomRigSpring,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigBinding {
    pub pelvis: i32,
    pub root: i32,
    pub lean_joint: i32,
    pub foot_count: u32,
    pub look_count: u32,
    pub eye_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigSpringLink {
    pub joint: u32,
    pub axis: LoomRigVector,
    pub length: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigSpringBinding {
    pub source: u32,
    pub end: u32,
    pub link_count: u32,
    pub links: [LoomRigSpringLink; MAX_LINKS],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigOptionalFloat {
    pub value: f32,
    pub present: u8,
}

impl TryFrom<LoomRigOptionalFloat> for Option<f32> {
    type Error = ();

    fn try_from(value: LoomRigOptionalFloat) -> Result<Self, Self::Error> {
        match value.present {
            0 => Ok(None),
            1 => Ok(Some(value.value)),
            _ => Err(()),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigLocomotion {
    pub position: LoomRigVector,
    pub instance: LoomRigMatrix,
    pub dt: f32,
    pub walk_speed: f32,
    pub run_speed: f32,
    pub lean: f32,
    pub turn: f32,
    pub playback_speed: LoomRigOptionalFloat,
    pub walk_duration: LoomRigOptionalFloat,
    pub run_duration: LoomRigOptionalFloat,
    pub enabled: u8,
    pub face: u8,
    pub managed: u8,
    pub idle_available: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigPlayback {
    pub speed: f32,
    pub run_weight: f32,
    pub changed: u8,
    pub walk: u8,
    pub idle: u8,
}

impl From<Playback> for LoomRigPlayback {
    fn from(playback: Playback) -> Self {
        match playback {
            Playback::Keep => Self::default(),
            Playback::Release { speed } => Self {
                speed,
                changed: 1,
                ..Self::default()
            },
            Playback::Idle { use_clip, speed } => Self {
                speed,
                changed: 1,
                idle: u8::from(use_clip),
                ..Self::default()
            },
            Playback::Move { run_weight, speed } => Self {
                speed,
                run_weight,
                changed: 1,
                walk: 1,
                ..Self::default()
            },
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigMotion {
    pub state: u32,
    pub playback: LoomRigPlayback,
    pub velocity: LoomRigVector,
    pub speed: f32,
    pub heading: f32,
    pub yaw_offset: f32,
    pub lean_roll: f32,
    pub lean_pitch: f32,
    pub moving: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigFootIK {
    pub weight: f32,
    pub max_step: f32,
    pub tilt: f32,
    pub enabled: u8,
    pub align: u8,
    pub track_contact: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigLook {
    pub weight: f32,
    pub smoothing: f32,
    pub yaw_limit: f32,
    pub pitch_limit: f32,
    pub enabled: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigFrame {
    pub instance: LoomRigMatrix,
    pub dt: f32,
    pub time: f32,
    pub scene_wind: LoomRigVector,
    pub look_target: LoomRigVector,
    pub foot_ik: LoomRigFootIK,
    pub look: LoomRigLook,
    pub has_look_target: u8,
}

impl TryFrom<LoomRigFrame> for PoseFrame {
    type Error = ();

    fn try_from(frame: LoomRigFrame) -> Result<Self, Self::Error> {
        let ik = frame.foot_ik;
        let look = frame.look;
        if [
            frame.has_look_target,
            ik.enabled,
            ik.align,
            ik.track_contact,
            look.enabled,
        ]
        .into_iter()
        .any(|flag| flag > 1)
        {
            return Err(());
        }
        Ok(Self {
            instance: frame.instance.into(),
            dt: frame.dt,
            time: frame.time,
            scene_wind: frame.scene_wind.into(),
            look_target: (frame.has_look_target != 0).then_some(frame.look_target.into()),
            foot_ik: (ik.enabled != 0).then_some(FootIk {
                weight: ik.weight,
                max_step: ik.max_step,
                align: ik.align != 0,
                track_contact: ik.track_contact != 0,
                tilt: ik.tilt,
            }),
            look: (look.enabled != 0).then_some(LookAt {
                weight: look.weight,
                smoothing: look.smoothing,
                limits: [look.yaw_limit, look.pitch_limit],
            }),
        })
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigQuery {
    pub x: f32,
    pub z: f32,
    pub top: f32,
    pub bottom: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigQueries {
    pub state: u32,
    pub count: u32,
    pub queries: [LoomRigQuery; MAX_FEET],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigHit {
    pub height: f32,
    pub normal: LoomRigVector,
    pub present: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigLeg {
    pub offset: f32,
    pub normal: LoomRigVector,
    pub ankle: f32,
    pub landed: LoomRigVector,
    pub contact: u8,
    pub settled: u8,
    pub has_landed: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigLinkState {
    pub tail: LoomRigVector,
    pub previous: LoomRigVector,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigChain {
    pub root: LoomRigVector,
    pub link_count: u32,
    pub links: [LoomRigLinkState; MAX_LINKS],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomRigResult {
    pub state: u32,
    pub pelvis_offset: f32,
    pub look_yaw: f32,
    pub look_pitch: f32,
    pub look_weight: f32,
    pub spring_clock: f32,
    pub active: u8,
    pub legs: [LoomRigLeg; MAX_FEET],
}

struct BoundRig {
    rig: Rig,
    animated: Vec<LocalPose>,
    pending_hits: Option<usize>,
}

fn optional_index(index: i32) -> Option<Option<usize>> {
    if index == -1 {
        Some(None)
    } else {
        Some(Some(usize::try_from(index).ok()?))
    }
}

fn bind<T>(
    layout: LoomRigBinding,
    joints: &[LoomRigJoint],
    indices: &[u32],
    springs: &[LoomRigSpringInput],
    work: impl FnOnce(&[Option<usize>], &[LocalPose], Binding<'_>) -> Option<T>,
) -> Option<T> {
    let (feet, look, eyes) = (
        layout.foot_count as usize,
        layout.look_count as usize,
        layout.eye_count as usize,
    );
    if joints.len() > u16::MAX as usize
        || feet > MAX_FEET
        || look > 4
        || eyes > 2
        || springs.len() > MAX_CHAINS
        || indices.len() > MAX_FEET + 4 + 2 + MAX_CHAINS * (MAX_LINKS + 1)
    {
        return None;
    }
    let parent = joints
        .iter()
        .map(|j| optional_index(j.parent))
        .collect::<Option<Vec<_>>>()?;
    let local: Vec<_> = joints.iter().map(|j| j.pose.into()).collect();
    let indices: Vec<_> = indices.iter().map(|&i| i as usize).collect();
    let (feet, rest) = indices.split_at_checked(feet)?;
    let (look_joints, rest) = rest.split_at_checked(look)?;
    let (eyes, mut rest) = rest.split_at_checked(eyes)?;
    let mut chains = Vec::with_capacity(springs.len());
    for input in springs {
        let count = input.joint_count as usize;
        if !(2..=MAX_LINKS + 1).contains(&count) {
            return None;
        }
        let (joints, next) = rest.split_at_checked(count)?;
        chains.push(ChainBinding {
            joints,
            spring: input.spring.try_into().ok()?,
        });
        rest = next;
    }
    if !rest.is_empty() {
        return None;
    }
    let binding = Binding {
        pelvis: optional_index(layout.pelvis)?,
        root: optional_index(layout.root)?,
        lean_joint: optional_index(layout.lean_joint)?,
        feet,
        look_joints,
        eyes,
        chains: &chains,
    };
    work(&parent, &local, binding)
}

pub(crate) fn make(
    layout: LoomRigBinding,
    joints: &[LoomRigJoint],
    indices: &[u32],
    springs: &[LoomRigSpringInput],
) -> crate::LoomBridgeAnswer {
    crate::keep(
        |_| 0,
        || {
            let rig = bind(layout, joints, indices, springs, |parent, pose, binding| {
                Rig::new(parent, pose, binding).ok()
            })?;
            Some(Mutex::new(BoundRig {
                rig,
                animated: Vec::new(),
                pending_hits: None,
            }))
        },
    )
}

fn with_rig<T>(id: u64, work: impl FnOnce(&mut BoundRig) -> Option<T>) -> Option<T> {
    let object = crate::find::<Mutex<BoundRig>>(id)?;
    let mut object = object.lock().ok()?;
    work(&mut object)
}

pub(crate) fn rebind(
    id: u64,
    layout: LoomRigBinding,
    joints: &[LoomRigJoint],
    indices: &[u32],
    springs: &[LoomRigSpringInput],
) -> bool {
    with_rig(id, |object| {
        bind(layout, joints, indices, springs, |parent, pose, binding| {
            object.rig.rebind(parent, pose, binding).ok()
        })?;
        object.pending_hits = None;
        Some(())
    })
    .is_some()
}

pub(crate) fn update_springs(id: u64, input: &[LoomRigSpring]) -> bool {
    if input.len() > MAX_CHAINS {
        return false;
    }
    let Ok(springs) = input
        .iter()
        .copied()
        .map(Spring::try_from)
        .collect::<Result<Vec<_>, _>>()
    else {
        return false;
    };
    with_rig(id, |object| object.rig.update_springs(&springs).ok()).is_some()
}

pub(crate) fn spring_bindings(id: u64, output: &mut [LoomRigSpringBinding]) -> bool {
    with_rig(id, |object| {
        if output.len() != MAX_CHAINS {
            return None;
        }
        output.fill(LoomRigSpringBinding::default());
        for (binding, output) in object.rig.spring_bindings().zip(output) {
            output.source = binding.source as u32;
            output.end = binding.end as u32;
            output.link_count = binding.links().len() as u32;
            for ((joint, axis, length), link) in binding.links().zip(&mut output.links) {
                *link = LoomRigSpringLink {
                    joint: joint as u32,
                    axis: axis.into(),
                    length,
                };
            }
        }
        Some(())
    })
    .is_some()
}

pub(crate) fn step_locomotion(id: u64, input: LoomRigLocomotion) -> Option<LoomRigMotion> {
    if [
        input.enabled,
        input.face,
        input.managed,
        input.idle_available,
    ]
    .into_iter()
    .any(|flag| flag > 1)
    {
        return None;
    }
    let frame = LocomotionFrame {
        position: input.position.into(),
        instance: input.instance.into(),
        dt: input.dt,
        managed: input.managed != 0,
        playback_speed: input.playback_speed.try_into().ok()?,
        walk_duration: input.walk_duration.try_into().ok()?,
        run_duration: input.run_duration.try_into().ok()?,
        idle_available: input.idle_available != 0,
    };
    with_rig(id, |object| {
        let config = (input.enabled != 0).then_some(Locomotion {
            walk_speed: input.walk_speed,
            run_speed: input.run_speed,
            lean: input.lean,
            face: input.face != 0,
            turn: input.turn,
        });
        let playback = object
            .rig
            .step_locomotion_with_frame_interval(config, frame)
            .ok()?;
        let state = object.rig.locomotion();
        let [lean_roll, lean_pitch] = state.lean();
        Some(LoomRigMotion {
            state: crate::DONE,
            playback: playback.into(),
            velocity: state.velocity().into(),
            speed: state.speed(),
            moving: u8::from(state.moving()),
            heading: state.heading(),
            yaw_offset: state.yaw_offset(),
            lean_roll,
            lean_pitch,
        })
    })
}

pub(crate) fn release_locomotion(id: u64, speed: LoomRigOptionalFloat) -> LoomRigPlayback {
    with_rig(id, |object| {
        object
            .rig
            .release_locomotion(speed.try_into().ok()?)
            .ok()
            .map(Into::into)
    })
    .unwrap_or_default()
}

pub(crate) fn prepare(
    id: u64,
    frame: LoomRigFrame,
    animated: &[LoomRigPose],
) -> Option<LoomRigQueries> {
    with_rig(id, |object| {
        object.prepare(frame, animated)?;
        let mut output = LoomRigQueries {
            state: crate::DONE,
            ..LoomRigQueries::default()
        };
        for (query, slot) in object.rig.ground_queries().zip(&mut output.queries) {
            *slot = LoomRigQuery {
                x: query.x,
                z: query.z,
                top: query.top,
                bottom: query.bottom,
            };
            output.count += 1;
        }
        object.pending_hits = Some(output.count as usize);
        Some(output)
    })
}

pub(crate) fn finish(
    id: u64,
    hits: &[LoomRigHit],
    output: &mut [LoomRigPose],
) -> Option<LoomRigResult> {
    with_rig(id, |object| {
        if object.pending_hits? != hits.len()
            || output.len() != object.rig.local_pose().len()
            || hits.iter().any(|hit| hit.present > 1)
        {
            return None;
        }
        object.pending_hits = None;
        let mut hits = hits.iter().map(|hit| {
            (hit.present != 0).then_some(GroundHit {
                height: hit.height,
                normal: hit.normal.into(),
            })
        });
        object
            .rig
            .finish_allowing_skipped_foot_ik(Some(&mut |_| hits.next().flatten()))
            .ok()?;
        Some(object.write_pose(output))
    })
}

pub(crate) fn apply(
    id: u64,
    frame: LoomRigFrame,
    animated: &[LoomRigPose],
    output: &mut [LoomRigPose],
) -> Option<LoomRigResult> {
    with_rig(id, |object| {
        if output.len() != object.rig.local_pose().len() {
            return None;
        }
        object.prepare(frame, animated)?;
        object.rig.finish_allowing_skipped_foot_ik(None).ok()?;
        Some(object.write_pose(output))
    })
}

pub(crate) fn globals(id: u64, output: &mut [LoomRigMatrix]) -> bool {
    with_rig(id, |object| {
        let globals = object.rig.global_pose();
        if output.len() != globals.len() {
            return None;
        }
        for (matrix, slot) in globals.iter().zip(output) {
            *slot = (*matrix).into();
        }
        Some(())
    })
    .is_some()
}

pub(crate) fn chains(id: u64, output: &mut [LoomRigChain]) -> bool {
    with_rig(id, |object| {
        if output.len() != MAX_CHAINS {
            return None;
        }
        output.fill(LoomRigChain::default());
        for ((root, state), chain) in object.rig.springs().zip(output) {
            chain.root = root.into();
            chain.link_count = state.len() as u32;
            for (link, slot) in state.iter().zip(&mut chain.links) {
                *slot = LoomRigLinkState {
                    tail: link.tail.into(),
                    previous: link.previous.into(),
                };
            }
        }
        Some(())
    })
    .is_some()
}

pub(crate) fn from_to(from: LoomRigVector, to: LoomRigVector) -> LoomRigQuaternion {
    rig_math::from_to(from.into(), to.into()).into()
}

impl BoundRig {
    fn prepare(&mut self, frame: LoomRigFrame, animated: &[LoomRigPose]) -> Option<()> {
        if self.pending_hits.is_some() || animated.len() != self.rig.local_pose().len() {
            return None;
        }
        let frame = frame.try_into().ok()?;
        self.animated.clear();
        self.animated
            .extend(animated.iter().copied().map(LocalPose::from));
        self.rig.prepare(&self.animated, frame).ok()
    }

    fn write_pose(&self, output: &mut [LoomRigPose]) -> LoomRigResult {
        let look = self.rig.look();
        let mut result = LoomRigResult {
            state: crate::DONE,
            active: u8::from(self.rig.active()),
            pelvis_offset: self.rig.pelvis_offset(),
            look_yaw: look.yaw,
            look_pitch: look.pitch,
            look_weight: look.weight,
            spring_clock: self.rig.spring_clock(),
            ..LoomRigResult::default()
        };
        for ((state, details), slot) in self
            .rig
            .legs()
            .zip(self.rig.leg_details())
            .zip(&mut result.legs)
        {
            *slot = LoomRigLeg {
                offset: state.offset,
                normal: state.normal.into(),
                ankle: details.ankle,
                contact: u8::from(state.contact),
                settled: u8::from(details.settled),
                landed: state.landed.unwrap_or_default().into(),
                has_landed: u8::from(state.landed.is_some()),
            };
        }
        for (pose, slot) in self.rig.local_pose().iter().zip(output) {
            *slot = (*pose).into();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARENTS: [Option<usize>; 5] = [None, Some(0), Some(1), Some(2), Some(1)];
    const OFFSETS: [Vec3; 5] = [
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -0.5, 0.15],
        [0.0, -0.5, -0.15],
        [0.0, 0.1, 0.25],
    ];
    const LAYOUT: LoomRigBinding = LoomRigBinding {
        pelvis: 0,
        root: 0,
        lean_joint: 1,
        foot_count: 1,
        look_count: 1,
        eye_count: 0,
    };
    const INDICES: [u32; 4] = [3, 1, 1, 4];

    fn poses() -> [LocalPose; 5] {
        OFFSETS.map(|translation| LocalPose {
            translation,
            ..LocalPose::default()
        })
    }

    fn joints() -> [LoomRigJoint; 5] {
        std::array::from_fn(|i| LoomRigJoint {
            parent: PARENTS[i].map_or(-1, |parent| parent as i32),
            pose: poses()[i].into(),
        })
    }

    fn springs() -> [LoomRigSpringInput; 1] {
        let spring = Spring::default();
        [LoomRigSpringInput {
            joint_count: 2,
            spring: LoomRigSpring {
                stiffness: spring.stiffness,
                damping: spring.damping,
                gravity: spring.gravity.into(),
                wind: spring.wind.into(),
                scene_wind: u32::from(spring.scene_wind),
            },
        }]
    }

    fn make_rig() -> u64 {
        let answer = make(LAYOUT, &joints(), &INDICES, &springs());
        assert_eq!(answer.state, crate::DONE);
        answer.id
    }

    fn matrix(columns: Mat4) -> LoomRigMatrix {
        LoomRigMatrix {
            columns: columns.map(Into::into),
        }
    }

    fn frame(input: PoseFrame) -> LoomRigFrame {
        let ik = input.foot_ik.unwrap_or_default();
        let look = input.look.unwrap_or_default();
        LoomRigFrame {
            instance: matrix(input.instance),
            dt: input.dt,
            time: input.time,
            scene_wind: input.scene_wind.into(),
            look_target: input.look_target.unwrap_or_default().into(),
            has_look_target: u8::from(input.look_target.is_some()),
            foot_ik: LoomRigFootIK {
                weight: ik.weight,
                max_step: ik.max_step,
                tilt: ik.tilt,
                enabled: u8::from(input.foot_ik.is_some()),
                align: u8::from(ik.align),
                track_contact: u8::from(ik.track_contact),
            },
            look: LoomRigLook {
                weight: look.weight,
                smoothing: look.smoothing,
                yaw_limit: look.limits[0],
                pitch_limit: look.limits[1],
                enabled: u8::from(input.look.is_some()),
            },
        }
    }

    fn pose_fields(poses: &[LoomRigPose]) -> Vec<u32> {
        poses
            .iter()
            .flat_map(|pose| {
                let translation: Vec3 = pose.translation.into();
                let rotation: Quat = pose.rotation.into();
                let scale: Vec3 = pose.scale.into();
                translation
                    .into_iter()
                    .chain(rotation)
                    .chain(scale)
                    .map(f32::to_bits)
            })
            .collect()
    }

    fn spring_chains(id: u64) -> [LoomRigChain; MAX_CHAINS] {
        let mut output = [LoomRigChain::default(); MAX_CHAINS];
        assert!(chains(id, &mut output));
        output
    }

    fn global_fields(matrices: impl IntoIterator<Item = Mat4>) -> Vec<u32> {
        matrices
            .into_iter()
            .flat_map(|matrix| matrix.into_iter().flatten().map(f32::to_bits))
            .collect()
    }

    fn summary_fields(id: u64, result: LoomRigResult) -> Vec<u32> {
        let mut words = vec![result.state, u32::from(result.active)];
        words.extend(
            [
                result.pelvis_offset,
                result.look_yaw,
                result.look_pitch,
                result.look_weight,
                result.spring_clock,
            ]
            .map(f32::to_bits),
        );
        for leg in result.legs {
            words.extend([leg.offset, leg.ankle].map(f32::to_bits));
            words.extend([leg.contact, leg.settled, leg.has_landed].map(u32::from));
            words.extend(Vec3::from(leg.normal).map(f32::to_bits));
            words.extend(Vec3::from(leg.landed).map(f32::to_bits));
        }
        for chain in spring_chains(id) {
            words.push(chain.link_count);
            words.extend(Vec3::from(chain.root).map(f32::to_bits));
            for link in &chain.links[..chain.link_count as usize] {
                words.extend(Vec3::from(link.tail).map(f32::to_bits));
                words.extend(Vec3::from(link.previous).map(f32::to_bits));
            }
        }
        words
    }

    #[test]
    fn sampled_rig_frames_match_native_solver() {
        let first = make_rig();
        let second = make_rig();
        let mut native = Rig::new(
            &PARENTS,
            &poses(),
            Binding {
                pelvis: Some(0),
                root: Some(0),
                lean_joint: Some(1),
                feet: &[3],
                look_joints: &[1],
                chains: &[ChainBinding {
                    joints: &[1, 4],
                    spring: Spring::default(),
                }],
                ..Binding::default()
            },
        )
        .unwrap();
        let mut time = 0.0;
        let animated = poses().map(Into::into);
        for (index, dt) in [0.0, 1.0 / 60.0, 0.0, 0.1, 0.8, 1.0 / 60.0]
            .into_iter()
            .enumerate()
        {
            time += dt;
            let mut instance = rig_math::IDENTITY_MATRIX;
            instance[3][0] = time;
            let input = PoseFrame {
                instance,
                dt,
                time,
                foot_ik: Some(FootIk::default()),
                look: Some(LookAt::default()),
                look_target: Some([1.25, 0.75, 2.0]),
                ..PoseFrame::default()
            };
            let ground = |query: loom_terrain_particles::rig::GroundQuery| {
                (index != 2).then_some(GroundHit {
                    height: 0.08 + query.x * 0.2,
                    normal: [-0.2, 1.0, 0.0],
                })
            };
            let mut native_query = None;
            if index == 3 {
                native.apply(&poses(), input, None).unwrap();
            } else {
                native
                    .apply(
                        &poses(),
                        input,
                        Some(&mut |query| {
                            native_query = Some(query);
                            ground(query)
                        }),
                    )
                    .unwrap();
            }
            let mut frames = Vec::new();
            for id in [first, second] {
                let mut output = [LoomRigPose::default(); 5];
                let result = if let Some(query) = native_query {
                    let queries = prepare(id, frame(input), &animated).unwrap();
                    assert_eq!(queries.count, 1);
                    let sample = queries.queries[0];
                    assert_eq!(
                        [sample.x, sample.z, sample.top, sample.bottom].map(f32::to_bits),
                        [query.x, query.z, query.top, query.bottom].map(f32::to_bits)
                    );
                    let hit = ground(query).map_or_else(LoomRigHit::default, |hit| LoomRigHit {
                        height: hit.height,
                        normal: hit.normal.into(),
                        present: 1,
                    });
                    assert!(finish(id, &[], &mut output).is_none());
                    let result = finish(id, &[hit], &mut output).unwrap();
                    assert!(finish(id, &[hit], &mut output).is_none());
                    result
                } else {
                    apply(id, frame(input), &animated, &mut output).unwrap()
                };
                let expected: Vec<_> = native
                    .local_pose()
                    .iter()
                    .copied()
                    .map(Into::into)
                    .collect();
                assert_eq!(pose_fields(&output), pose_fields(&expected));
                let mut globals = [LoomRigMatrix::default(); 5];
                assert!(super::globals(id, &mut globals));
                assert_eq!(
                    global_fields(globals.map(Into::into)),
                    global_fields(native.global_pose().iter().copied())
                );
                assert_eq!(result.active, u8::from(native.active()));
                frames.push(summary_fields(id, result));
            }
            assert_eq!(frames[0], frames[1]);
        }
        assert!(crate::free(first));
        assert!(crate::free(second));
    }

    #[test]
    fn matrices_and_chains_fill_only_a_whole_buffer() {
        let id = make_rig();
        for count in [0, 4, 6] {
            let mut output = vec![LoomRigMatrix::default(); count];
            assert!(!globals(id, &mut output));
        }
        for count in [0, MAX_CHAINS - 1, MAX_CHAINS + 1] {
            let mut output = vec![LoomRigChain::default(); count];
            assert!(!chains(id, &mut output));
        }
        assert!(crate::free(id));
        assert!(!globals(id, &mut [LoomRigMatrix::default(); 5]));
        assert!(!chains(id, &mut [LoomRigChain::default(); MAX_CHAINS]));
    }

    #[test]
    fn rig_rebind_rejects_bad_topology_and_preserves_the_previous_binding() {
        let id = make_rig();
        let mut broken = joints();
        broken[0].parent = 0;
        assert!(!rebind(id, LAYOUT, &broken, &INDICES, &springs()));
        let mut bindings = [LoomRigSpringBinding::default(); MAX_CHAINS];
        assert!(spring_bindings(id, &mut bindings));
        let b = bindings[0];
        assert_eq!(
            (b.source, b.link_count, b.end, b.links[0].joint),
            (0, 1, 4, 1)
        );
        assert!(rebind(id, LAYOUT, &joints(), &INDICES, &springs()));
        assert!(crate::free(id));
    }

    #[test]
    fn rig_rejects_nonbinary_spring_and_locomotion_flags() {
        let id = make_rig();
        let mut bad_springs = springs();
        bad_springs[0].spring.scene_wind = 2;
        assert_eq!(
            make(LAYOUT, &joints(), &INDICES, &bad_springs).state,
            crate::REFUSED
        );
        assert!(!rebind(id, LAYOUT, &joints(), &INDICES, &bad_springs));
        assert!(!update_springs(id, &[bad_springs[0].spring]));

        let valid = LoomRigLocomotion {
            instance: matrix(rig_math::IDENTITY_MATRIX),
            dt: 1.0 / 60.0,
            walk_speed: 1.2,
            run_speed: 2.8,
            turn: 10.0,
            walk_duration: LoomRigOptionalFloat {
                value: 1.0,
                present: 1,
            },
            enabled: 1,
            managed: 1,
            ..LoomRigLocomotion::default()
        };
        assert_eq!(step_locomotion(id, valid).unwrap().playback.changed, 1);
        let invalid_flags: [fn(&mut LoomRigLocomotion) -> &mut u8; 7] = [
            |input| &mut input.enabled,
            |input| &mut input.face,
            |input| &mut input.managed,
            |input| &mut input.idle_available,
            |input| &mut input.playback_speed.present,
            |input| &mut input.walk_duration.present,
            |input| &mut input.run_duration.present,
        ];
        for field in invalid_flags {
            let mut invalid = LoomRigLocomotion::default();
            *field(&mut invalid) = 2;
            assert!(step_locomotion(id, invalid).is_none());
            let mut invalid = valid;
            *field(&mut invalid) = 2;
            assert!(step_locomotion(id, invalid).is_none());
        }
        let bad_speed = LoomRigOptionalFloat {
            value: 2.0,
            present: 2,
        };
        assert_eq!(release_locomotion(id, bad_speed).changed, 0);
        assert_eq!(
            release_locomotion(id, LoomRigOptionalFloat::default()).changed,
            1
        );
        assert!(crate::free(id));
    }

    #[test]
    fn rig_rejects_nonbinary_pose_flags_including_disabled_modifiers() {
        let id = make_rig();
        let valid = frame(PoseFrame::default());
        let animated = poses().map(Into::into);
        let mut output = [LoomRigPose::default(); 5];
        let invalid_flags: [fn(&mut LoomRigFrame) -> &mut u8; 5] = [
            |input| &mut input.has_look_target,
            |input| &mut input.foot_ik.enabled,
            |input| &mut input.foot_ik.align,
            |input| &mut input.foot_ik.track_contact,
            |input| &mut input.look.enabled,
        ];
        for field in invalid_flags {
            let mut invalid = valid;
            *field(&mut invalid) = 2;
            assert!(prepare(id, invalid, &animated).is_none());
            assert!(apply(id, invalid, &animated, &mut output).is_none());
        }
        assert!(apply(id, valid, &animated, &mut output).is_some());
        assert!(crate::free(id));
    }

    #[test]
    fn rig_keeps_the_first_preparation_until_valid_hits_arrive() {
        let id = make_rig();
        let input = frame(PoseFrame {
            foot_ik: Some(FootIk::default()),
            ..PoseFrame::default()
        });
        let animated = poses().map(Into::into);
        let mut shifted: [LoomRigPose; 5] = animated;
        shifted[0].translation.x = 2.0;
        let mut output = [LoomRigPose::default(); 5];
        assert_eq!(prepare(id, input, &animated).unwrap().count, 1);
        assert!(prepare(id, input, &shifted).is_none());
        assert!(apply(id, input, &shifted, &mut output).is_none());
        let invalid_hit = LoomRigHit {
            present: 2,
            ..LoomRigHit::default()
        };
        assert!(finish(id, &[invalid_hit], &mut output).is_none());
        assert!(finish(id, &[], &mut output).is_none());
        assert!(finish(id, &[LoomRigHit::default()], &mut output[..4]).is_none());
        assert!(finish(id, &[LoomRigHit::default()], &mut output).is_some());
        assert_eq!(output[0].translation.x, 0.0);
        assert_eq!(prepare(id, input, &shifted).unwrap().count, 1);
        assert!(finish(id, &[LoomRigHit::default()], &mut output).is_some());
        assert_eq!(output[0].translation.x, 2.0);
        assert!(crate::free(id));
    }

    #[test]
    fn singular_rig_foot_ik_preserves_look_and_spring_results() {
        let sampled = make_rig();
        let no_feet = make_rig();
        let mut instance = rig_math::IDENTITY_MATRIX;
        instance[0][0] = 0.0;
        let mut input = PoseFrame {
            instance,
            dt: 1.0 / 60.0,
            foot_ik: Some(FootIk::default()),
            look: Some(LookAt::default()),
            look_target: Some([1.25, 0.75, 2.0]),
            ..PoseFrame::default()
        };
        let animated = poses().map(Into::into);
        assert_eq!(prepare(sampled, frame(input), &animated).unwrap().count, 1);
        let hit = LoomRigHit {
            height: 0.2,
            normal: [0.0, 1.0, 0.0].into(),
            present: 1,
        };
        let mut actual_pose = [LoomRigPose::default(); 5];
        let actual = finish(sampled, &[hit], &mut actual_pose).unwrap();

        input.foot_ik = None;
        let mut expected_pose = [LoomRigPose::default(); 5];
        let expected = apply(no_feet, frame(input), &animated, &mut expected_pose).unwrap();
        assert_eq!(pose_fields(&actual_pose), pose_fields(&expected_pose));
        assert_eq!(
            summary_fields(sampled, actual),
            summary_fields(no_feet, expected)
        );
        assert_eq!(actual.look_weight, 1.0);
        assert_eq!(spring_chains(sampled)[0].link_count, 1);
        assert!(crate::free(sampled));
        assert!(crate::free(no_feet));
    }

    #[test]
    fn walk_only_rig_measures_motion_over_the_previous_frame_interval() {
        let frame_step = 1.0 / 60.0;
        for (long_step, expected_speed) in [
            (2.0, 3.0 * rig_math::approach(frame_step, 10.0)),
            (f32::MAX, 0.0),
        ] {
            let id = make_rig();
            let mut output = LoomRigMotion::default();
            for (x, dt) in [
                (0.0, frame_step),
                (0.0, frame_step),
                (6.0, long_step),
                (6.0, frame_step),
            ] {
                output = step_locomotion(
                    id,
                    LoomRigLocomotion {
                        position: [x, 0.0, 0.0].into(),
                        instance: matrix(rig_math::IDENTITY_MATRIX),
                        dt,
                        walk_speed: 1.2,
                        run_speed: 2.8,
                        lean: 1.0,
                        turn: 10.0,
                        walk_duration: LoomRigOptionalFloat {
                            value: 1.0,
                            present: 1,
                        },
                        enabled: 1,
                        managed: 1,
                        ..LoomRigLocomotion::default()
                    },
                )
                .unwrap();
            }
            assert_eq!(output.speed.to_bits(), expected_speed.to_bits());
            assert_eq!(output.playback.changed, 1);
            assert_eq!(output.playback.walk, u8::from(long_step == 2.0));
            assert_eq!(output.playback.run_weight, 0.0);
            assert!(crate::free(id));
        }
    }
}
