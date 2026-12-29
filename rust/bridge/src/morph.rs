use crate::{LoomBridgeAnswer, find, keep};
use loom_model_poses::{Morph, MorphVertex, Target};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomModelVertex3D {
    position: [f32; 3],
    u: f32,
    normal: [f32; 3],
    v: f32,
    weights: [f32; 4],
    joints: [u16; 4],
    padding: [u32; 2],
}

impl LoomModelVertex3D {
    #[inline]
    pub(crate) fn new(
        position: [f32; 3],
        normal: [f32; 3],
        [u, v]: [f32; 2],
        weights: [f32; 4],
        joints: [u16; 4],
        card: u32,
        color: u32,
    ) -> Self {
        Self {
            position,
            u,
            normal,
            v,
            weights,
            joints,
            padding: [card, color],
        }
    }
}

impl MorphVertex for LoomModelVertex3D {
    fn position(&mut self) -> &mut [f32; 3] {
        &mut self.position
    }

    fn normal(&mut self) -> &mut [f32; 3] {
        &mut self.normal
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomMorphDelta {
    vertex: u32,
    position: [f32; 3],
    normal: [f32; 3],
}

pub fn target(count: usize, positions: &[f32], normals: &[f32], base: &[f32]) -> LoomBridgeAnswer {
    fn rows(values: &[f32]) -> Option<&[[f32; 3]]> {
        let (rows, extra) = values.as_chunks();
        extra.is_empty().then_some(rows)
    }
    keep(
        |target: &Target| target.deltas().len(),
        || Target::from_deltas(count, rows(positions)?, rows(normals)?, rows(base)?),
    )
}

pub fn make(ids: &[u64], rest: &[f32]) -> LoomBridgeAnswer {
    keep(Morph::touched_count, || {
        if ids.len() > 64 {
            return None;
        }
        let targets = ids
            .iter()
            .map(|&id| find::<Target>(id))
            .collect::<Option<_>>()?;
        Morph::from_targets(rest.to_vec(), targets)
    })
}

pub fn deltas(id: u64, out: &mut [LoomMorphDelta]) -> bool {
    let Some(target) = find::<Target>(id) else {
        return false;
    };
    if target.deltas().len() != out.len() {
        return false;
    }
    for (delta, (vertex, position, normal)) in out.iter_mut().zip(target.deltas()) {
        *delta = LoomMorphDelta {
            vertex,
            position,
            normal,
        };
    }
    true
}

pub fn apply(
    id: u64,
    weights: &[f32],
    base: &[LoomModelVertex3D],
    out: &mut [LoomModelVertex3D],
) -> bool {
    find::<Morph>(id).is_some_and(|morph| morph.apply_into(weights, base, out))
}

#[test]
fn a_morph_keeps_its_targets_and_resets_only_the_vertices_it_moves() {
    use crate::{DONE, REFUSED, free};
    let shifts = [1., 2., 3., 0., 0., 0.];
    assert_eq!(target(2, &shifts[..5], &[], &[]).state, REFUSED);
    let delta = target(2, &shifts, &[], &[]);
    assert_eq!(delta.length, 1);
    assert_eq!(make(&[delta.id; 65], &[0.; 65]).state, REFUSED);
    let morph = make(&[delta.id; 64], &[0.; 64]);
    assert_eq!(morph.state, DONE);
    assert!(free(delta.id));
    let mut base = [LoomModelVertex3D::default(); 2];
    base[0].joints = [4, 3, 2, 1];
    let mut out = [LoomModelVertex3D::default(); 2];
    out[1].v = 0.25;
    let mut weights = [0.; 64];
    weights[63] = 2.;
    assert!(!apply(morph.id, &weights, &base, &mut out[..1]));
    for _ in 0..2 {
        assert!(apply(morph.id, &weights, &base, &mut out));
        assert_eq!(out[0].position, [2., 4., 6.]);
        assert_eq!(out[0].joints, base[0].joints);
        assert_eq!(out[1].v, 0.25);
    }
    assert!(free(morph.id));
}
