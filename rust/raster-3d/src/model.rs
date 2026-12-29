use crate::{
    Coverage, Error, Frame, Instance, MAX_TRIANGLES, Matrix, Mesh, MeshData, Projected, Vertex, View, math::*,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default)]
pub struct Binding {
    pub joints: [u16; 4],
    pub weights: [f32; 4],
    pub card: [i16; 2],
}

impl Mesh {
    pub fn model(vertices: Vec<Vertex>, indices: Vec<u32>, bindings: Vec<Binding>) -> Result<Self, Error> {
        if vertices.len() != bindings.len() {
            return Err(Error::InvalidMesh);
        }
        Self::validate(&vertices, &indices)?;
        let cards = bindings.iter().any(|b| b.card != [0; 2]);
        Ok(Self(Arc::new(MeshData { id: crate::metal::next_resource(), center: Default::default(), vertices, indices, model: Some(bindings), cards, flat_color: None }), None))
    }
    pub fn posed(&self, pose: Arc<[Matrix]>) -> Result<Self, Error> {
        if pose.len() > 256 || self.0.model.is_none() {
            return Err(Error::InvalidMesh);
        }
        Ok(Self(Arc::clone(&self.0), Some(pose)))
    }
}

impl Binding {
    fn skin(self, v: &Vertex, bones: &[Matrix]) -> ([f32; 3], [f32; 3]) {
        if bones.is_empty() {
            return (v.position, v.normal);
        }
        let mut skin = [[0.; 3]; 4];
        for (joint, weight) in self.joints.into_iter().zip(self.weights) {
            if weight != 0. {
                let bone = bones[(joint as usize).min(bones.len() - 1)];
                for (column, vector) in skin.iter_mut().zip(bone) {
                    *column = add(*column, scale(xyz(vector), weight));
                }
            }
        }
        let [x, y, z, w] = skin;
        (add(interpolate([x, y, z], v.position), w), interpolate([x, y, z], v.normal))
    }
}

impl Frame {
    pub fn place_model(&mut self, object: &Instance, bindings: &[Binding], view: &View) -> Result<u32, Error> {
        let base = self.vertices.len();
        if self.diffuse.len() + base + bindings.len() > MAX_TRIANGLES * 3 {
            return Err(Error::Limit);
        }
        self.vertices.try_reserve(bindings.len()).map_err(|_| Error::Limit)?;
        let m = object.transform;
        let normals = std::array::from_fn(|i| {
            let v = xyz(m[i]);
            let square = dot(v, v).max(1e-8);
            v.map(|c| c / square)
        });
        let size: [f32; 3] = std::array::from_fn(|i| dot(xyz(m[i]), xyz(m[i])).sqrt());
        let tint = object.color.to_le_bytes().map(|c| c as f32 / 255.);
        let bones = object.mesh.1.as_deref().unwrap_or_default();
        let axes = (object.mesh.0.cards && object.surface.casts && view.light.projection.is_some())
            .then(|| crate::ShadowMap::card_axes(scale(view.light.towards_sun, -1.)));
        if axes.is_some() {
            self.casters.try_reserve(bindings.len()).map_err(|_| Error::Limit)?
        }
        for (v, binding) in object.mesh.vertices().iter().zip(bindings) {
            let ([x, y, z], n) = binding.skin(v, bones);
            let mut world = xyz(transform(m, [x, y, z, 1.]));
            let normal = interpolate(normals, n);
            let mut color = mul(tint, v.color.to_le_bytes().map(|c| c as f32 / 255.));
            if object.surface.coverage == Coverage::Opaque {
                color[3] = 1.;
            }
            let mut local = mul(v.position, size);
            let mut card = 0;
            let [u, h] = binding.card.map(|k| k as f32 * (size[0] / 1024.));
            if let Some((right, up)) = axes {
                self.casters.push(add(add(world, scale(right, u)), scale(up, h)));
            }
            if binding.card != [0; 2] {
                world = add(world, add(scale(view.right, u), scale(view.up, h)));
                local = [if binding.card[0] > 0 { 1. } else { 0. }, if binding.card[1] > 0 { 0. } else { 1. }, 0.];
                let [x, y, z] = v.position.map(f32::to_bits);
                card = crate::glyph::hash(x, z ^ y) | 1;
            }
            let clip = transform(view.view_proj, [world[0], world[1], world[2], 1.]);
            self.push_vertex(Projected {
                clip,
                world,
                normal,
                color,
                uv: [v.uv[0], 1. - v.uv[1]],
                local,
                local_normal: v.normal,
                card,
                ..Default::default()
            })?;
        }
        Ok(base as u32)
    }
}
