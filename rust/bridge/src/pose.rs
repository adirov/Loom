pub(crate) mod mesh;
pub(crate) mod playback;
use crate::terrain_particles::rig::{LoomRigMatrix, LoomRigPose, LoomRigVector};
use crate::{LoomBridgeAnswer, find, keep, with};
use loom_model_poses::{Bones, BoundPart, Bounds, Clip, Mode, Reaches, Scratch};
use loom_terrain_particles::rig::LocalPose;
use loom_terrain_particles::rig_math::Mat4;
use loom_terrain_particles::skeleton::Skeleton;
use std::cell::RefCell;
use std::sync::Arc;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomJointTrack {
    joint: u32,
    keys: u32,
    channels: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomJointKey {
    time: f32,
    pose: LoomRigPose,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomPoseJoint {
    pose: LoomRigPose,
    inverse_bind: LoomRigMatrix,
    parent: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomPoseBounds {
    lo: LoomRigVector,
    hi: LoomRigVector,
}

impl From<Bounds> for LoomPoseBounds {
    fn from(Bounds { lo, hi }: Bounds) -> Self {
        Self {
            lo: lo.into(),
            hi: hi.into(),
        }
    }
}

impl From<LoomPoseBounds> for Bounds {
    fn from(LoomPoseBounds { lo, hi }: LoomPoseBounds) -> Self {
        Self {
            lo: lo.into(),
            hi: hi.into(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomPoseBox {
    bounds: LoomPoseBounds,
    submesh: u32,
    joint: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomPoseReach {
    bind: LoomPoseBounds,
    least_weight: f32,
    most_weight: f32,
    card: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomPoseSample {
    clip: i32,
    root: i32,
    time: f32,
    weight: f32,
    mode: u32,
}

struct Set {
    skeleton: Skeleton,
    bones: Bones,
    clips: Vec<Arc<Clip>>,
}

pub fn clip(tracks: &[LoomJointTrack], values: &[[u8; 4]]) -> LoomBridgeAnswer {
    keep(
        |_| values.len(),
        || {
            Clip::from_keys(
                tracks
                    .iter()
                    .map(|t| (t.joint, t.keys as usize, t.channels)),
                values,
            )
        },
    )
}

pub fn keys(id: u64, joint: u32, out: &mut [LoomJointKey]) -> bool {
    let (Some(clip), Ok(joint)) = (find::<Clip>(id), u16::try_from(joint)) else {
        return false;
    };
    let mut i = 0;
    clip.track(joint, |time, pose| {
        if let Some(key) = out.get_mut(i) {
            *key = LoomJointKey {
                time,
                pose: pose.into(),
            };
        }
        i += 1;
    }) && i == out.len()
}

fn joint(index: i32) -> Option<Option<usize>> {
    match index {
        -1 => Some(None),
        _ => usize::try_from(index).ok().map(Some),
    }
}

pub fn set(joints: &[LoomPoseJoint], ids: &[u64], boxes: &[LoomPoseBox]) -> LoomBridgeAnswer {
    keep(
        |_| joints.len(),
        || {
            if joints.len() > u16::MAX as usize {
                return None;
            }
            let clips = ids
                .iter()
                .map(|&id| find::<Clip>(id).filter(|clip| clip.fits(joints.len())))
                .collect::<Option<_>>()?;
            let parents: Vec<_> = joints
                .iter()
                .map(|j| joint(j.parent))
                .collect::<Option<_>>()?;
            let parts = boxes
                .iter()
                .map(|b| {
                    Some(BoundPart::new(
                        b.submesh as usize,
                        joint(b.joint)?,
                        b.bounds.into(),
                    ))
                })
                .collect::<Option<_>>()?;
            Some(Set {
                skeleton: Skeleton::new(&parents).ok()?,
                bones: Bones::new(
                    joints.iter().map(|j| j.pose.into()).collect(),
                    joints.iter().map(|j| j.inverse_bind.into()).collect(),
                    parts,
                )?,
                clips,
            })
        },
    )
}

pub fn compose(id: u64, local: &[LoomRigPose], globals: &mut [Mat4]) -> bool {
    let Some(set) = find::<Set>(id).filter(|set| set.bones.bind().len() == local.len()) else {
        return false;
    };
    SCRATCH.with_borrow_mut(|Frame { local: poses, .. }| {
        poses.clear();
        poses.extend(local.iter().copied().map(LocalPose::from));
        set.skeleton.compose(0..poses.len(), poses, globals);
        true
    })
}

pub fn skin(id: u64, globals: &[Mat4], skins: &mut [Mat4]) -> bool {
    with(id, |set: &Set| {
        let fits = set.bones.bind().len() == globals.len();
        if fits {
            set.bones.skin(globals, skins);
        }
        fits
    })
    .unwrap_or(false)
}

pub fn bounds(id: u64, skins: &[Mat4], hidden: &[u8]) -> Option<LoomPoseBounds> {
    let hides = |submesh| hidden.get(submesh).is_some_and(|&hidden| hidden != 0);
    let bounds = find::<Set>(id)?.bones.posed_bounds(skins, hides)?;
    Some(bounds.into())
}

pub fn animated_bounds(
    id: u64,
    durations: &[f32],
    radii: &[f32],
    reach: LoomPoseReach,
) -> Option<LoomPoseBounds> {
    let set = find::<Set>(id)?;
    if durations.len() != set.clips.len() || radii.len() != set.bones.bind().len() {
        return None;
    }
    let clips = set.clips.iter().map(Arc::as_ref);
    let reaches = Reaches {
        joints: radii,
        card: reach.card,
        least_weight: reach.least_weight,
        most_weight: reach.most_weight,
    };
    let bounds = set.bones.animated_bounds(
        &set.skeleton,
        clips.zip(durations.iter().copied()),
        reach.bind.into(),
        reaches,
    );
    Some(bounds.into())
}

#[derive(Default)]
struct Frame {
    replaced: Vec<u8>,
    local: Vec<LocalPose>,
    scratch: Scratch,
    additive: Option<(u64, i32, u32, u32)>,
}

thread_local! {
    static SCRATCH: RefCell<Frame> = RefCell::default();
}

pub fn evaluate(
    id: u64,
    samples: &[LoomPoseSample],
    snapshot: &[LoomRigPose],
    out: &mut [LoomRigPose],
    matrices: Option<(&mut [Mat4], &mut [Mat4])>,
) -> bool {
    let (Some(set), Some((base, layers))) = (find::<Set>(id), samples.split_first()) else {
        return false;
    };
    let bind = set.bones.bind();
    if base.mode != 0 || samples.len() > 7 || out.len() != bind.len() {
        return false;
    }
    SCRATCH.with_borrow_mut(|frame| {
        let Frame {
            scratch,
            additive,
            replaced,
            ..
        } = frame;
        let clip = set.clips.get(base.clip as usize);
        if base.clip != -1 && clip.is_none() {
            return false;
        }
        let mask = |layer: &LoomPoseSample| {
            let root = usize::try_from(layer.root).ok()?;
            (root < bind.len()).then(|| set.skeleton.subtree(root))
        };
        replaced.clear();
        for (i, layer) in layers.iter().enumerate() {
            if layer.mode == 3 && layer.weight >= 1.0 {
                let Some(clip) = set.clips.get(layer.clip as usize) else {
                    return false;
                };
                let range = mask(layer);
                replaced.resize(out.len(), 0);
                for j in clip.joints() {
                    if range
                        .as_ref()
                        .is_none_or(|r| r.contains(&set.skeleton.subtree(j).start))
                    {
                        replaced[j] = (i + 1) as u8;
                    }
                }
            }
        }
        if replaced.is_empty() {
            scratch.sample(bind, clip.map(Arc::as_ref), base.time);
        } else {
            scratch.sample_masked(bind, clip.map(Arc::as_ref), base.time, |j| replaced[j] == 0);
        }
        for (i, layer) in layers.iter().enumerate() {
            if layer.mode == 1 && layer.clip == -1 {
                if snapshot.len() != out.len() {
                    return false;
                }
                scratch.fade(snapshot.iter().copied().map(Into::into), layer.weight);
                continue;
            }
            let Some(clip) = set.clips.get(layer.clip as usize) else {
                return false;
            };
            let mode = match layer.mode {
                1 => Mode::From,
                2 => Mode::Mix,
                3 => Mode::Replace,
                4 => Mode::Add,
                _ => return false,
            };
            let range = mask(layer);
            if layer.root != -1 && range.is_none() {
                return false;
            }
            let includes = |j: usize| {
                (replaced.is_empty() || replaced[j] <= (i + 1) as u8)
                    && range
                        .as_ref()
                        .is_none_or(|r| r.contains(&set.skeleton.subtree(j).start))
            };
            if mode == Mode::From && range.is_none() && !replaced.is_empty() {
                scratch.fade_clip(bind, clip, layer.time, layer.weight, includes);
            } else if mode == Mode::Add {
                let key = (id, layer.clip, layer.time.to_bits(), layer.weight.to_bits());
                if *additive != Some(key) {
                    scratch.prepare_additive(bind, clip, layer.time, layer.weight);
                    *additive = Some(key);
                }
                scratch.add(clip, includes);
            } else {
                scratch.mix(bind, clip, layer.time, layer.weight, mode, includes);
            }
        }
        for (pose, &local) in out.iter_mut().zip(scratch.local()) {
            *pose = local.into();
        }
        if let Some((globals, skins)) = matrices {
            set.skeleton
                .compose(0..bind.len(), scratch.local(), globals);
            set.bones.skin(globals, skins);
        }
        true
    })
}

#[cfg(test)]
fn chain<const N: usize>(pose: LoomRigPose) -> [LoomPoseJoint; N] {
    std::array::from_fn(|i| LoomPoseJoint {
        pose,
        inverse_bind: loom_terrain_particles::rig_math::IDENTITY_MATRIX.into(),
        parent: i as i32 - 1,
    })
}

#[test]
fn matrices_and_bounds_follow_the_joints_and_damaged_sets_are_refused() {
    use crate::{DONE, REFUSED, free};
    use loom_terrain_particles::rig_math::{IDENTITY_MATRIX, translation};
    let mut joints: [_; 2] = chain(LocalPose::default().into());
    joints[1].pose.translation.x = 1.;
    joints[1].inverse_bind.columns[3].x = -1.;
    let cube = |submesh, joint, side: f32| LoomPoseBox {
        bounds: Bounds {
            lo: [-side; 3],
            hi: [side; 3],
        }
        .into(),
        submesh,
        joint,
    };
    let boxes = [cube(0, 1, 1.), cube(1, -1, 5.)];
    let track = LoomJointTrack {
        joint: 0,
        keys: 2,
        channels: 1,
    };
    let walk = clip(
        &[track],
        &[0., 1., 0., 0., 0., 4., 0., 0.].map(f32::to_le_bytes),
    );
    let answer = set(&joints, &[walk.id], &boxes);
    assert_eq!(answer.state, DONE);
    let id = answer.id;

    let base = LoomPoseSample {
        clip: 0,
        root: -1,
        time: 1.,
        weight: 1.,
        mode: 0,
    };
    let mut local = [joints[0].pose; 2];
    let [mut globals, mut skins] = [[IDENTITY_MATRIX; 2]; 2];
    let matrices = Some((&mut globals[..], &mut skins[..]));
    assert!(evaluate(id, &[base], &[], &mut local, matrices));
    assert_eq!(globals.map(|m| translation(m)[0]), [4., 5.]);
    assert_eq!(skins.map(|m| translation(m)[0]), [4., 4.]);
    let [mut composed, mut skinned] = [[IDENTITY_MATRIX; 2]; 2];
    assert!(compose(id, &local, &mut composed) && skin(id, &composed, &mut skinned));
    assert_eq!((composed, skinned), (globals, skins));
    assert!(!compose(id, &local[..1], &mut composed[..1]));
    assert!(!skin(id, &globals[..1], &mut skinned[..1]));

    let ends = |b: LoomPoseBounds| (b.lo.x, b.hi.x);
    assert_eq!(bounds(id, &skins, &[0, 1]).map(ends), Some((3., 5.)));
    assert_eq!(bounds(id, &skins, &[1, 0]).map(ends), Some((-5., 5.)));
    assert!(bounds(id, &skins, &[1, 1]).is_none());
    assert!(bounds(id, &skins[..1], &[0, 0]).is_none());
    let reach = LoomPoseReach {
        bind: cube(0, -1, 1.).bounds,
        least_weight: 1.,
        most_weight: 1.,
        card: 0.,
    };
    let animated = |durations: &[f32], radii: &[f32]| animated_bounds(id, durations, radii, reach);
    assert_eq!(animated(&[1.], &[-1., 2.]).map(ends), Some((-1., 7.)));
    assert!(animated(&[], &[-1., 2.]).is_none());
    assert!(animated(&[1.], &[2.]).is_none());

    for parent in [-2, 1, 2] {
        let mut damaged = joints;
        damaged[1].parent = parent;
        assert_eq!(set(&damaged, &[], &[]).state, REFUSED);
    }
    for joint in [-2, 2] {
        assert_eq!(set(&joints, &[], &[cube(0, joint, 1.)]).state, REFUSED);
    }
    assert!(free(id) && free(walk.id));
}

#[test]
fn shared_offsets_follow_the_asset_clip_time_and_weight_but_not_the_joint_mask() {
    use crate::{DONE, REFUSED, free};
    let bind = LoomRigPose::from(LocalPose::default());
    let joints: [_; 2] = chain(bind);
    let tracks = [LoomJointTrack {
        joint: 0,
        keys: 2,
        channels: 1,
    }];
    let make = |distance: f32| {
        let words = [0., 1., 0., 0., 0., distance, 0., 0.].map(f32::to_le_bytes);
        assert_eq!(clip(&tracks, &words[..7]).state, REFUSED);
        let c = clip(&tracks, &words);
        assert_eq!(c.state, DONE);
        c.id
    };
    let a = make(4.);
    let b = make(8.);
    let first = set(&joints, &[a, b], &[]);
    let second = set(&joints, &[b, a], &[]);
    assert!(free(a) && free(b));
    let base = LoomPoseSample {
        clip: -1,
        root: -1,
        time: 0.,
        weight: 1.,
        mode: 0,
    };
    let sample = |id, clip, root, time, weight| {
        let mut out = [bind; 2];
        let layer = LoomPoseSample {
            clip,
            root,
            time,
            weight,
            mode: 4,
        };
        assert!(evaluate(id, &[base, layer], &[], &mut out, None));
        out[0].translation.x
    };
    assert_eq!(sample(first.id, 0, 1, 0.5, 1.), 0.);
    assert_eq!(sample(first.id, 0, 0, 0.5, 1.), 2.);
    assert_eq!(sample(first.id, 0, 0, 0.5, 0.5), 1.);
    assert_eq!(sample(first.id, 0, 0, 1., 0.5), 2.);
    assert_eq!(sample(first.id, 1, 0, 1., 0.5), 4.);
    assert_eq!(sample(second.id, 1, 0, 1., 0.5), 2.);
    assert!(free(first.id) && free(second.id));
}

#[test]
fn replacement_only_hides_earlier_tracks_in_its_subtree() {
    use crate::free;
    let bind = LoomRigPose::from(LocalPose::default());
    let joints: [_; 3] = chain(bind);
    let tracks = [0, 1, 2].map(|joint| LoomJointTrack {
        joint,
        keys: 1,
        channels: 1,
    });
    let values = [0., 4., 0., 0.].map(f32::to_le_bytes);
    let all = clip(&tracks, &values.repeat(3)).id;
    let pair = clip(
        &tracks[..2],
        &[0., 8., 0., 0.].map(f32::to_le_bytes).repeat(2),
    )
    .id;
    let id = set(&joints, &[all, pair], &[]).id;
    assert!(free(all) && free(pair));
    let base = LoomPoseSample {
        clip: 0,
        root: -1,
        time: 0.,
        weight: 1.,
        mode: 0,
    };
    let from = LoomPoseSample {
        clip: 1,
        mode: 1,
        weight: 0.5,
        ..base
    };
    let replace = LoomPoseSample {
        clip: 1,
        root: 1,
        mode: 3,
        ..base
    };
    let mix = LoomPoseSample {
        mode: 2,
        weight: 0.5,
        ..base
    };
    let mut out = [bind; 3];
    assert!(evaluate(
        id,
        &[base, from, replace, mix],
        &[],
        &mut out,
        None
    ));
    assert_eq!(out.map(|p| p.translation.x), [5., 6., 3.]);
    assert!(evaluate(id, &[base, from], &[], &mut out, None));
    assert_eq!(out.map(|p| p.translation.x), [6., 6., 2.]);
    assert!(free(id));
}
