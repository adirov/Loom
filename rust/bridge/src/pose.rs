use crate::terrain_particles::rig::LoomRigPose;
use crate::{LoomBridgeAnswer, find, keep};
use loom_model_poses::{Clip, Mode, Scratch};
use loom_terrain_particles::rig::LocalPose;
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
    rank: i32,
    size: i32,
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
    bind: Vec<LocalPose>,
    ranks: Vec<(i32, i32)>,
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

pub fn set(joints: &[LoomPoseJoint], ids: &[u64]) -> LoomBridgeAnswer {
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
            Some(Set {
                bind: joints.iter().map(|j| j.pose.into()).collect(),
                ranks: joints.iter().map(|j| (j.rank, j.size)).collect(),
                clips,
            })
        },
    )
}

#[derive(Default)]
struct Frame {
    replaced: Vec<u8>,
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
) -> bool {
    let (Some(set), Some((base, layers))) = (find::<Set>(id), samples.split_first()) else {
        return false;
    };
    if base.mode != 0 || samples.len() > 7 || out.len() != set.bind.len() {
        return false;
    }
    SCRATCH.with_borrow_mut(|frame| {
        let Frame {
            scratch,
            additive,
            replaced,
        } = frame;
        let clip = set.clips.get(base.clip as usize);
        if base.clip != -1 && clip.is_none() {
            return false;
        }
        let mask = |layer: &LoomPoseSample| {
            set.ranks
                .get(layer.root as usize)
                .map(|&(rank, size)| rank..rank.saturating_add(size))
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
                    if range.as_ref().is_none_or(|r| r.contains(&set.ranks[j].0)) {
                        replaced[j] = (i + 1) as u8;
                    }
                }
            }
        }
        if replaced.is_empty() {
            scratch.sample(&set.bind, clip.map(Arc::as_ref), base.time);
        } else {
            scratch.sample_masked(&set.bind, clip.map(Arc::as_ref), base.time, |j| {
                replaced[j] == 0
            });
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
                    && range.as_ref().is_none_or(|r| r.contains(&set.ranks[j].0))
            };
            if mode == Mode::From && range.is_none() && !replaced.is_empty() {
                scratch.fade_clip(&set.bind, clip, layer.time, layer.weight, includes);
            } else if mode == Mode::Add {
                let key = (id, layer.clip, layer.time.to_bits(), layer.weight.to_bits());
                if *additive != Some(key) {
                    scratch.prepare_additive(&set.bind, clip, layer.time, layer.weight);
                    *additive = Some(key);
                }
                scratch.add(clip, includes);
            } else {
                scratch.mix(&set.bind, clip, layer.time, layer.weight, mode, includes);
            }
        }
        for (pose, &local) in out.iter_mut().zip(scratch.local()) {
            *pose = local.into();
        }
        true
    })
}

#[test]
fn shared_offsets_follow_the_asset_clip_time_and_weight_but_not_the_joint_mask() {
    use crate::{DONE, REFUSED, free};
    let bind = LoomRigPose::from(LocalPose::default());
    let joints = [0, 1].map(|rank| LoomPoseJoint {
        pose: bind,
        rank,
        size: 2 - rank,
    });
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
    let first = set(&joints, &[a, b]);
    let second = set(&joints, &[b, a]);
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
        assert!(evaluate(id, &[base, layer], &[], &mut out));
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
    let joints = [0, 1, 2].map(|rank| LoomPoseJoint {
        pose: bind,
        rank,
        size: 3 - rank,
    });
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
    let id = set(&joints, &[all, pair]).id;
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
    assert!(evaluate(id, &[base, from, replace, mix], &[], &mut out));
    assert_eq!(out.map(|p| p.translation.x), [5., 6., 3.]);
    assert!(evaluate(id, &[base, from], &[], &mut out));
    assert_eq!(out.map(|p| p.translation.x), [6., 6., 2.]);
    assert!(free(id));
}
