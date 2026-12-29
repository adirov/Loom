use loom_model_payload::{
    Clip, Event, Joint, Material, Mesh, Model, Surface, Texture, Track, Words,
};
use loom_terrain_particles::rig_math::{add, scale, sub};

mod hero;
mod rig;

type V = [f32; 3];
type Q = [f32; 4];
type Word = [u8; 4];
use super::PI;
const ID: Q = [0., 0., 0., 1.];

struct Bone {
    name: &'static str,
    parent: i32,
    bind: V,
    local: V,
}

impl Bone {
    fn transform(&self) -> [Word; 26] {
        let [x, y, z] = self.bind;
        let [i, j, k] = self.local;
        [
            i, j, k, 0., 0., 0., 1., 1., 1., 1., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.,
            -x, -y, -z, 1.,
        ]
        .map(f32::to_le_bytes)
    }
}

#[derive(Default)]
struct Geometry {
    positions: Vec<Word>,
    normals: Vec<Word>,
    uv: Vec<Word>,
    triangles: Vec<Word>,
    joints: Vec<[u8; 2]>,
    weights: Vec<Word>,
}

#[derive(Clone, Copy)]
enum Skin {
    Rigid(u16),
    Band(u16, u16, f32, f32),
}

impl Geometry {
    fn cuboid(&mut self, at: V, size: V, [u0, v0, u1, v1]: Q, skin: Skin) {
        let half = scale(size, 0.5);
        for (normal, right, up) in [
            ([0., 0., 1.], [1., 0., 0.], [0., 1., 0.]),
            ([0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]),
            ([1., 0., 0.], [0., 0., -1.], [0., 1., 0.]),
            ([-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]),
            ([0., 1., 0.], [1., 0., 0.], [0., 0., -1.]),
            ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.]),
        ] {
            let first = (self.positions.len() / 3) as u32;
            for (x, y, u, v) in [
                (-1., -1., u0, v0),
                (1., -1., u1, v0),
                (1., 1., u1, v1),
                (-1., 1., u0, v1),
            ] {
                let corner = add(normal, add(scale(right, x), scale(up, y)));
                let p = add(at, std::array::from_fn(|i| half[i] * corner[i]));
                let (a, b, t) = match skin {
                    Skin::Rigid(i) => (i, 0, 0.),
                    Skin::Band(a, b, lo, hi) => (a, b, ((p[1] - lo) / (hi - lo)).clamp(0., 1.)),
                };
                self.positions.extend(p.map(f32::to_le_bytes));
                self.normals.extend(normal.map(f32::to_le_bytes));
                self.uv.extend([u, v].map(f32::to_le_bytes));
                self.joints.extend([a, b, 0, 0].map(u16::to_le_bytes));
                self.weights
                    .extend([1. - t, t, 0., 0.].map(f32::to_le_bytes));
            }
            self.triangles
                .extend([0, 1, 2, 0, 2, 3].map(|i| (first + i).to_le_bytes()));
        }
    }

    fn mesh(&self, material: i32) -> Mesh<'_> {
        Mesh {
            positions: words(&self.positions),
            normals: words(&self.normals),
            texcoords: words(&self.uv),
            indices: words(&self.triangles),
            joint_indices: &self.joints,
            joint_weights: words(&self.weights),
            material,
            name: "",
            morph_weights: words(&[]),
            targets: Vec::new(),
            colors: &[],
            cards: words(&[]),
        }
    }
}

fn words(bytes: &[Word]) -> Words<'_> {
    Words::from_little_endian_words(bytes)
}

fn material(color: Q, textured: bool) -> Material<'static> {
    Material {
        surface: Surface::default(),
        normal: None,
        finish: None,
        name: "",
        color,
        metalness: if textured { 0.08 } else { 0. },
        roughness: if textured { 0.45 } else { 0.7 },
        texture: if textured { 0 } else { -1 },
        lighting: 1,
        double_sided: false,
    }
}

struct Animation {
    name: &'static str,
    duration: f32,
    times: Vec<Word>,
    keys: Vec<(Vec<Word>, Vec<Word>)>,
    events: &'static [(f32, &'static str)],
}

impl Animation {
    fn new(
        bones: &[Bone],
        name: &'static str,
        duration: f32,
        steps: usize,
        events: &'static [(f32, &'static str)],
        mut pose: impl FnMut(f32, &mut [V], &mut [Q]),
    ) -> Self {
        let mut times = Vec::with_capacity(steps + 1);
        let mut keys: Vec<_> = bones
            .iter()
            .map(|_| {
                (
                    Vec::with_capacity((steps + 1) * 3),
                    Vec::with_capacity((steps + 1) * 4),
                )
            })
            .collect();
        let mut translations = vec![[0.; 3]; bones.len()];
        let mut rotations = vec![ID; bones.len()];
        for i in 0..=steps {
            for (t, b) in translations.iter_mut().zip(bones) {
                *t = b.local;
            }
            rotations.fill(ID);
            let f = i as f32 / steps as f32;
            times.push((f * duration).to_le_bytes());
            pose(f, &mut translations, &mut rotations);
            for ((t, r), (v, q)) in keys.iter_mut().zip(translations.iter().zip(&rotations)) {
                t.extend(v.map(f32::to_le_bytes));
                r.extend(q.map(f32::to_le_bytes));
            }
        }
        Self {
            name,
            duration,
            times,
            keys,
            events,
        }
    }

    fn clip(&self) -> Clip<'_> {
        Clip {
            name: self.name,
            duration: self.duration,
            tracks: self
                .keys
                .iter()
                .enumerate()
                .map(|(i, (t, r))| Track {
                    joint: i as u32,
                    times: words(&self.times),
                    translations: words(t),
                    rotations: words(r),
                    scales: words(&[]),
                })
                .collect(),
            events: self
                .events
                .iter()
                .map(|&(time, name)| Event { time, name })
                .collect(),
        }
    }
}

fn build(
    bones: &[Bone],
    geometry: &[Geometry],
    materials: Vec<Material<'_>>,
    textures: Vec<Texture<'_>>,
    clips: &[Animation],
) -> Vec<u8> {
    let bind: Vec<_> = bones.iter().map(Bone::transform).collect();
    let joints = bones
        .iter()
        .zip(&bind)
        .map(|(b, data)| Joint {
            name: b.name,
            parent: b.parent,
            transform: words(data),
        })
        .collect();
    let meshes = geometry
        .iter()
        .enumerate()
        .map(|(i, g)| g.mesh(i as i32))
        .collect();
    Model::rigged(
        materials,
        textures,
        meshes,
        joints,
        clips.iter().map(Animation::clip).collect(),
    )
    .encoded()
}

pub fn demo_model(rigged: bool) -> Vec<u8> {
    if rigged { rig::make() } else { hero::make() }
}
