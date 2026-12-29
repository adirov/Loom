use super::{LoomPoseBounds, LoomPoseBox, LoomPoseJoint, LoomPoseReach, joint};
use crate::morph::LoomModelVertex3D;
use crate::terrain_particles::rig::LoomRigVector;
use crate::{DONE, FAILED_ANSWER, LoomBridgeAnswer, REFUSED_ANSWER, find, keep, with};
use loom_model_poses::{Bounds, FARTHEST_POSITION, Morph, SkinBounds};
use loom_render::scene_pictures::{Submesh, Trust};
use loom_terrain_particles::skeleton::Skeleton;
use std::sync::Mutex;

struct Builder {
    skeleton: Skeleton,
    global: Vec<super::Mat4>,
    joints: Vec<LoomPoseJoint>,
    model: Mutex<Option<Model>>,
}

struct Model {
    skin: SkinBounds,
    bounds: Option<Bounds>,
    parts: Vec<LoomPoseBox>,
    count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Order {
    rank: i32,
    count: i32,
    joint: i32,
    parent_first: i32,
}

pub fn begin(joints: &[LoomPoseJoint]) -> LoomBridgeAnswer {
    keep(
        |_: &Builder| joints.len(),
        || {
            if joints.len() > u16::MAX as usize {
                return None;
            }
            let parents: Vec<_> = joints
                .iter()
                .map(|j| joint(j.parent))
                .collect::<Option<_>>()?;
            let skeleton = Skeleton::new(&parents).ok()?;
            let mut global = vec![[[0.; 4]; 4]; joints.len()];
            let bind: Vec<_> = joints.iter().map(|j| j.pose.into()).collect();
            skeleton.compose(0..joints.len(), &bind, &mut global);
            let model = Model {
                skin: SkinBounds::new(&global),
                bounds: None,
                parts: Vec::new(),
                count: 0,
            };
            Some(Builder {
                skeleton,
                global,
                joints: joints.to_vec(),
                model: Mutex::new(Some(model)),
            })
        },
    )
}

pub fn order(id: u64, out: &mut [Order]) -> Option<()> {
    with(id, |builder: &Builder| {
        let skeleton = &builder.skeleton;
        if out.len() != skeleton.order().len() {
            return None;
        }
        let mut order = Vec::with_capacity(out.len());
        let mut path = Vec::new();
        let mut visited = vec![false; out.len()];
        for i in 0..out.len() {
            let mut current = Some(i);
            while let Some(j) = current.filter(|&j| !visited[j]) {
                visited[j] = true;
                path.push(j);
                current = skeleton.parent(j);
            }
            order.extend(path.drain(..).rev());
        }
        for (i, o) in out.iter_mut().enumerate() {
            let subtree = skeleton.subtree(i);
            *o = Order {
                rank: subtree.start as i32,
                count: subtree.len() as i32,
                joint: skeleton.order()[i] as i32,
                parent_first: order[i] as i32,
            };
        }
        Some(())
    })?
}

pub fn global(id: u64, out: &mut [super::Mat4]) -> Option<()> {
    with(id, |builder: &Builder| {
        if builder.global.len() != out.len() {
            return None;
        }
        out.copy_from_slice(&builder.global);
        Some(())
    })?
}

pub struct Attributes<'a> {
    pub positions: &'a [f32],
    pub normals: &'a [f32],
    pub indices: &'a [u32],
    pub uv: &'a [f32],
    pub colors: &'a [u8],
    pub cards: &'a [f32],
    pub weights: &'a [f32],
    pub joints: &'a [u16],
    pub tracks: &'a [f32],
}

struct Prepared {
    vertices: Vec<LoomModelVertex3D>,
    indices: Vec<u32>,
    offsets: Vec<u32>,
    bounds: Vec<LoomRigVector>,
}

#[repr(C)]
pub struct Info {
    mesh: LoomBridgeAnswer,
    bounds: LoomPoseBounds,
    ranks: usize,
    cards: bool,
}

impl Info {
    pub fn failed() -> Self {
        Self {
            mesh: FAILED_ANSWER,
            bounds: Bounds {
                lo: [0.; 3],
                hi: [0.; 3],
            }
            .into(),
            ranks: 0,
            cards: false,
        }
    }
}

fn rows<T, const N: usize>(values: &[T]) -> Option<&[[T; N]]> {
    let (rows, extra) = values.as_chunks();
    extra.is_empty().then_some(rows)
}

pub fn prepare(id: u64, morph: u64, a: Attributes<'_>) -> Option<Info> {
    let builder = find::<Builder>(id)?;
    let positions = rows::<_, 3>(a.positions)?;
    let count = positions.len();
    if a.positions.iter().fold(0.0_f32, |r, &x| r.max(x.abs())) > FARTHEST_POSITION {
        return Some(Info {
            mesh: REFUSED_ANSWER,
            ..Info::failed()
        });
    }
    let reach = if morph == 0 {
        None
    } else {
        let morph = find::<Morph>(morph).filter(|m| m.vertex_count() == count)?;
        morph.reach(a.tracks)
    };
    let bounds = |i, p| {
        reach
            .as_ref()
            .map_or(Bounds { lo: p, hi: p }, |r| r.around(i, p))
    };
    let mut sub = Submesh::with_cards(
        positions.to_vec(),
        rows::<_, 3>(a.normals)?.to_vec(),
        a.indices.to_vec(),
        || a.cards.iter().copied(),
        Trust::App,
        bounds,
    )
    .ok()?;
    let uv = rows::<_, 2>(a.uv)?;
    let colors = rows::<_, 4>(a.colors)?;
    let joints = rows::<_, 4>(a.joints)?;
    let weights = rows::<_, 4>(a.weights)?;
    let mut packed = Vec::new();
    if !joints.is_empty() {
        if joints.len() != count
            || weights.len() != count
            || a.joints
                .iter()
                .copied()
                .max()
                .is_some_and(|j| usize::from(j) >= builder.joints.len())
        {
            return None;
        }
        packed.extend(a.joints.iter().map(|j| j.to_le_bytes()));
        sub.joints = &packed;
        sub.weights = weights.to_vec();
        sub.sort(&builder.skeleton, bounds);
    }
    let vertices = sub
        .positions
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            LoomModelVertex3D::new(
                p,
                sub.normals[i],
                uv.get(i).copied().unwrap_or_default(),
                weights.get(i).copied().unwrap_or([1., 0., 0., 0.]),
                joints.get(i).copied().unwrap_or_default(),
                sub.cards.get(i).copied().unwrap_or_default(),
                colors.get(i).map_or(0, |&c| !u32::from_le_bytes(c)),
            )
        })
        .collect();
    let mut list = builder.model.lock().ok()?;
    let model = list.as_mut()?;
    let index = model.count;
    model.count = model.count.checked_add(1)?;
    model.bounds = Some(model.bounds.map_or(sub.bounds, |b| b.union(sub.bounds)));
    if !joints.is_empty() {
        model.skin.include(&sub, reach.as_ref());
    }
    let ranks = sub.rank_bounds();
    if ranks.is_empty() {
        model.parts.push(LoomPoseBox {
            bounds: sub.bounds.into(),
            submesh: index,
            joint: -1,
        });
    } else {
        for i in 0..builder.joints.len() {
            if let Some(b) = ranks[builder.skeleton.subtree(i).start] {
                model.parts.push(LoomPoseBox {
                    bounds: b.into(),
                    submesh: index,
                    joint: i as i32,
                });
            }
        }
    }
    let mut info = Info {
        mesh: FAILED_ANSWER,
        bounds: sub.bounds.into(),
        ranks: ranks.len(),
        cards: !sub.cards.is_empty(),
    };
    let bounds = ranks
        .iter()
        .flat_map(|b| {
            let b = b.unwrap_or(Bounds {
                lo: [f32::MAX; 3],
                hi: [-f32::MAX; 3],
            });
            [b.lo.into(), b.hi.into()]
        })
        .collect();
    let offsets = sub.triangle_offsets().collect();
    let indices = sub.indices;
    info.mesh = keep(
        |v: &Prepared| v.vertices.len(),
        || {
            Some(Prepared {
                vertices,
                indices,
                offsets,
                bounds,
            })
        },
    );
    Some(info)
}

fn copy<T: Copy>(id: u64, out: &mut [T], get: impl FnOnce(&Prepared) -> &[T]) -> Option<()> {
    with(id, |mesh: &Prepared| {
        let values = get(mesh);
        if values.len() != out.len() {
            return None;
        }
        out.copy_from_slice(values);
        Some(())
    })?
}

pub fn vertices(id: u64, out: &mut [LoomModelVertex3D]) -> Option<()> {
    copy(id, out, |v| &v.vertices)
}
pub fn indices(id: u64, out: &mut [u32]) -> Option<()> {
    copy(id, out, |v| &v.indices)
}
pub fn offsets(id: u64, out: &mut [u32]) -> Option<()> {
    copy(id, out, |v| &v.offsets)
}
pub fn bounds(id: u64, out: &mut [LoomRigVector]) -> Option<()> {
    copy(id, out, |v| &v.bounds)
}

#[repr(C)]
pub struct Summary {
    poses: LoomBridgeAnswer,
    bind: LoomPoseBounds,
    animated: LoomPoseBounds,
}

impl Summary {
    pub fn failed() -> Self {
        let bounds = Bounds {
            lo: [0.; 3],
            hi: [0.; 3],
        }
        .into();
        Self {
            poses: FAILED_ANSWER,
            bind: bounds,
            animated: bounds,
        }
    }
}

pub fn finish(id: u64, clips: &[u64], durations: &[f32]) -> Option<Summary> {
    let builder = find::<Builder>(id)?;
    let mut model = builder.model.lock().ok()?.take()?;
    let bind = model
        .bounds
        .unwrap_or(Bounds {
            lo: [0.; 3],
            hi: [0.; 3],
        })
        .into();
    if builder.joints.is_empty() {
        return Some(Summary {
            poses: LoomBridgeAnswer::empty(DONE),
            bind,
            animated: bind,
        });
    }
    let poses = super::set(&builder.joints, clips, &model.parts);
    if poses.state != DONE {
        return None;
    }
    let animated = if clips.is_empty() {
        bind
    } else {
        let r = model.skin.finish();
        let reaches = LoomPoseReach {
            bind,
            least_weight: r.least_weight,
            most_weight: r.most_weight,
            card: r.card,
        };
        let Some(bounds) = super::animated_bounds(poses.id, durations, r.joints, reaches) else {
            crate::free(poses.id);
            return None;
        };
        bounds
    };
    Some(Summary {
        poses,
        bind,
        animated,
    })
}
