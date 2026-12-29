use crate::{Coverage, Error, IDENTITY, Mesh, Scene, Surface, Texture};
use std::sync::atomic::{AtomicU64, Ordering};

static SEQUENCE: AtomicU64 = AtomicU64::new(1);
const MAX_BUFFER: usize = 256 << 20;
const UNIFORMS: usize = 1024;

pub(super) fn next_resource() -> u64 {
    SEQUENCE.fetch_add(1, Ordering::Relaxed)
}

#[derive(Default)]
pub struct Draw {
    generation: u64,
    bytes: Vec<u8>,
    inputs: Vec<Input>,
    alpha: Vec<(f32, u32)>,
}

struct Input {
    mesh: Mesh,
    textures: [Option<Texture>; 4],
}

fn floats(bytes: &mut Vec<u8>, values: impl IntoIterator<Item = f32>) {
    bytes.extend(values.into_iter().flat_map(f32::to_le_bytes));
}

fn vector([x, y, z]: [f32; 3], w: f32) -> [f32; 4] {
    [x, y, z, w]
}

fn uniforms(scene: &Scene, bytes: &mut Vec<u8>) {
    let view = &scene.view;
    let light = &view.light;
    let detail = &scene.detail;
    let phase = detail.phases;
    let shadow = light.projection;
    let points = light.points.len().min(4);
    let contacts = light.contacts.len().min(8);
    let ripples = detail.water.ripples.len().min(4);
    let mut u = [[0.; 4]; UNIFORMS / 16];
    u[..4].copy_from_slice(&view.view_proj);
    if view.linear {
        u[4] = vector(view.eye, 1.);
        u[5] = vector(view.right, 0.);
        u[6] = vector(view.up, 0.);
        u[7] = vector(light.ambient, points as f32);
        u[8] = vector(light.towards_sun, 0.);
        u[9] = vector(light.sun, 0.);
        for (i, point) in light.points.iter().take(points).enumerate() {
            u[10 + i] = vector(point.position, point.range);
            u[14 + i] = vector(point.color, 0.);
        }
        return floats(bytes, u.into_iter().flatten());
    }
    u[4..8].copy_from_slice(&shadow.map_or(IDENTITY, |s| s.matrix));
    u[8] = vector(view.eye, 1.);
    u[9] = vector(light.towards_sun.map(|v| -v), f32::from(shadow.is_some()));
    u[10] = vector(light.sun, 0.);
    u[11] = vector(light.ambient, points as f32);
    u[12] = vector(light.fog_color, 1.);
    let [near, far] = light.fog.unwrap_or_default();
    u[13] = [near, far, f32::from(light.fog.is_some()), 1024.];
    for (i, point) in light.points.iter().take(points).enumerate() {
        u[14 + i] = vector(point.position, point.range);
        u[18 + i] = vector(point.color, 0.);
    }
    u[22] = [(detail.time % 4096.) as f32, view.vignette, ripples as f32, contacts as f32];
    for (i, &[x, z]) in detail.water.ripples.iter().take(ripples).enumerate() {
        u[23 + i] = [x, 0., z, 1.];
    }
    u[27] = shadow.map_or([0., 0., light.strength, 1.], |s| [s.texel, s.bias, light.strength, light.shadow_ambient]);
    for (k, contact) in light.contacts.iter().take(contacts).enumerate() {
        u[28 + k * 2..30 + k * 2].copy_from_slice(&contact.endpoints());
    }
    for (k, &[x, z, radius]) in detail.pushers.iter().take(4).enumerate() {
        u[44 + k] = [x, 0., z, radius];
    }
    u[48] = vector(view.right, 0.);
    u[49] = vector(view.up, 0.);
    u[50] = [phase.direction[0], phase.direction[2], phase.wind as f32, detail.water.rain];
    u[51] = [light.mist, detail.frost, phase.gust as f32, detail.wetness];
    if let Some(clouds) = &light.clouds {
        u[52..54].copy_from_slice(&clouds.uniforms());
    }
    u[54] = [
        (detail.time / 4096.).floor() as f32,
        (phase.gust_turns / 4096.).floor() as f32,
        phase.gust_turns.rem_euclid(4096.) as f32,
        phase.sway as f32,
    ];
    floats(bytes, u.into_iter().flatten());
}

fn linear_surface(bytes: &mut Vec<u8>, item: &crate::Instance) {
    let surface = &item.surface;
    let gloss = crate::Gloss::plain(surface);
    let relief = surface.normal_map.is_some();
    floats(bytes, item.transform.into_iter().flatten());
    floats(bytes, crate::gloss::decode(item.color.to_le_bytes()));
    floats(bytes, [1., -1., 0., 1.]);
    floats(bytes, [1., 1., 0., 0.]);
    floats(bytes, [gloss.metalness, gloss.roughness, gloss.emission, gloss.fill]);
    floats(
        bytes,
        [gloss.clearcoat, gloss.coat_roughness, f32::from(gloss.lit), f32::from(surface.finish_map.is_some())],
    );
    floats(
        bytes,
        [f32::from(surface.texture.is_some()), 0., f32::from(relief), if relief { surface.normal_scale } else { 0. }],
    );
}

fn parameters(surface: &Surface, model: bool) -> u32 {
    let set = u32::from(surface.ascii_set);
    let byte = |value: f32| (value * 255.).round().clamp(0., 255.) as u32;
    let flags = if model {
        u32::from(surface.texture.is_some()) << 4
            | u32::from(!surface.culls) << 5
            | u32::from(surface.normal_map.is_some()) << 24
            | u32::from(surface.finish_map.is_some()) << 25
    } else {
        0
    };
    let material = if surface.kind == 3 {
        surface
            .glyph
            .filter(|&k| k < 128)
            .map_or(1 | 128 << 8, |k| 3 | (k as u32) << 8 | ((surface.motion * 8.).clamp(0., 255.) as u32) << 16)
    } else {
        u32::from(surface.kind) | byte(1. - surface.gloss) << 8 | byte(surface.metalness) << 16
    };
    material
        | flags
        | u32::from(surface.casts) << 2
        | u32::from(surface.receives) << 3
        | (set & 3) << 26
        | u32::from(surface.ascii_style & 7) << 28
        | (set >> 2) << 31
}

fn blend_distance(item: &crate::Instance, eye: [f32; 3]) -> f32 {
    let mesh = &item.mesh.0;
    let middle = mesh.center.get_or_init(|| {
        let mut low = [f32::MAX; 3];
        let mut high = [f32::MIN; 3];
        for vertex in &mesh.vertices {
            for axis in 0..3 {
                low[axis] = low[axis].min(vertex.position[axis]);
                high[axis] = high[axis].max(vertex.position[axis]);
            }
        }
        std::array::from_fn(|i| (low[i] + high[i]) * 0.5)
    });
    let world = crate::math::transform(item.transform, vector(*middle, 1.));
    let offset = crate::math::sub(crate::math::xyz(world), eye);
    crate::math::dot(offset, offset)
}

impl Draw {
    pub fn encode(&mut self, scene: &Scene, size: [usize; 2], tilt: Option<[f32; 4]>) -> Result<(), Error> {
        self.encode_with_glyphs(scene, size, tilt, &[])
    }

    pub fn encode_with_glyphs(
        &mut self,
        scene: &Scene,
        [width, height]: [usize; 2],
        tilt: Option<[f32; 4]>,
        scalars: &[char],
    ) -> Result<(), Error> {
        let glyphs = &scene.detail.glyphs;
        let has_glyphs = !glyphs.is_empty();
        if glyphs.len() > 128 || scalars.len() > 64 {
            return Err(Error::Limit);
        }
        if glyphs.iter().any(|g| {
            g.weight > 2
                || g.codes.is_empty()
                || g.codes.len() > 16
                || g.codes.iter().any(|&c| c >= 128 && usize::from(c - 128) >= scalars.len())
        }) || scene
            .instances
            .iter()
            .any(|v| v.surface.kind == 3 && v.surface.glyph.is_some_and(|i| i >= glyphs.len()))
        {
            return Err(Error::InvalidTexture);
        }
        let count = scene.instances.len();
        let mapped = scene.instances.iter().any(|item| {
            let surface = &item.surface;
            surface.texture.is_some() || surface.normal_map.is_some() || surface.finish_map.is_some()
        });
        let emission = scene
            .instances
            .iter()
            .any(|item| item.surface.emission_texture.is_some() || item.surface.emission != [0.; 3]);
        self.alpha.clear();
        for (i, item) in scene.instances.iter().enumerate() {
            if item.surface.coverage == Coverage::Blend {
                self.alpha.push((blend_distance(item, scene.view.eye), i as u32));
            }
        }
        self.alpha.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let has_alpha = !self.alpha.is_empty();
        let poses = || {
            let mut last = None;
            scene.instances.iter().map(move |item| {
                let pose = item.mesh.1.as_ref();
                let repeated = pose.zip(last).is_some_and(|(a, b)| std::sync::Arc::ptr_eq(a, b));
                last = pose;
                (pose, repeated)
            })
        };
        let palettes = || poses().filter_map(|(p, repeated)| p.filter(|_| !repeated));
        let joints = palettes().try_fold(0usize, |n, p| n.checked_add(p.len())).ok_or(Error::Limit)?;
        let size = 32
            + UNIFORMS
            + count
                .saturating_mul(
                    112 + 32 * (usize::from(mapped) + usize::from(emission)) + 160 * usize::from(scene.view.linear),
                )
                .min(MAX_BUFFER)
            + joints.saturating_mul(64).min(MAX_BUFFER)
            + (self.alpha.len() + usize::from(has_alpha)) * 4
            + usize::from(tilt.is_some()) * 16
            + usize::from(has_glyphs) * (8 + glyphs.len() * 80 + scalars.len() * 4);
        if size > MAX_BUFFER || width > crate::MAX_SIDE || height > crate::MAX_SIDE {
            return Err(Error::Limit);
        }
        let bytes = &mut self.bytes;
        bytes.clear();
        self.inputs.clear();
        bytes.try_reserve(size).map_err(|_| Error::Limit)?;
        self.inputs.try_reserve(count).map_err(|_| Error::Limit)?;
        self.generation = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        bytes.extend(self.generation.to_le_bytes());
        let flags = u32::from(scene.view.ascii)
            | u32::from(scene.view.linear) << 1
            | u32::from(mapped) << 2
            | u32::from(has_alpha) << 3
            | u32::from(emission) << 4
            | u32::from(tilt.is_some()) << 5
            | u32::from(has_glyphs) << 6;
        bytes.extend(
            [width as u32, height as u32, scene.view.background, flags, count as u32, joints as u32]
                .into_iter()
                .flat_map(u32::to_le_bytes),
        );
        uniforms(scene, bytes);
        let mut end = 0u32;
        for (item, (pose, repeated)) in scene.instances.iter().zip(poses()) {
            let surface = &item.surface;
            let bones = pose.map_or(0, |m| m.len() as u32);
            if !repeated {
                end += bones;
            }
            let offset = end - bones;
            let params = parameters(surface, item.mesh.0.model.is_some());
            floats(bytes, item.transform.into_iter().flatten());
            bytes.extend([item.color, params, offset, bones].into_iter().flat_map(u32::to_le_bytes));
            self.inputs.push(Input {
                mesh: item.mesh.clone(),
                textures: [
                    surface.texture.clone(),
                    surface.normal_map.clone(),
                    surface.finish_map.clone(),
                    surface.emission_texture.clone(),
                ],
            });
        }
        for pose in palettes() {
            for matrix in pose.iter() {
                floats(bytes, matrix.iter().flatten().copied());
            }
        }
        for item in &scene.instances {
            let mesh = &item.mesh.0;
            let surface = &item.surface;
            let stride = if mesh.model.is_some() { 64 } else { 20 };
            let (mode, cutoff) = match surface.coverage {
                Coverage::Opaque => (0, 0.),
                Coverage::Mask(value) => (1, value),
                Coverage::Blend => (2, 0.),
            };
            bytes.extend(mesh.id.to_le_bytes());
            bytes.extend(
                [
                    stride,
                    mesh.vertices.len() as u32,
                    mesh.indices.len() as u32,
                    mode | u32::from(surface.culls) << 2 | u32::from(mesh.cards) << 3,
                ]
                .into_iter()
                .flat_map(u32::to_le_bytes),
            );
            floats(bytes, [cutoff, surface.normal_scale]);
        }
        if mapped {
            for (item, input) in scene.instances.iter().zip(&self.inputs) {
                for texture in &input.textures[..3] {
                    bytes.extend(texture.as_ref().map_or(0, |t| t.id).to_le_bytes());
                }
                let wrap = item.surface.wrap;
                let sampler = wrap.u as u32 | (wrap.v as u32) << 2;
                bytes.extend(sampler.to_le_bytes());
                bytes.extend(0u32.to_le_bytes());
            }
        }
        if has_alpha {
            bytes.extend((self.alpha.len() as u32).to_le_bytes());
            bytes.extend(self.alpha.iter().flat_map(|v| v.1.to_le_bytes()));
        }
        if emission {
            for item in &scene.instances {
                let surface = &item.surface;
                let id = surface.emission_texture.as_ref().map_or(0, |t| t.id);
                bytes.extend(id.to_le_bytes());
                floats(bytes, surface.emission);
                let wrap = surface.emission_wrap;
                let sampler = wrap.u as u32 | (wrap.v as u32) << 2;
                bytes.extend(sampler.to_le_bytes());
                bytes.extend(0u64.to_le_bytes());
            }
        }
        if let Some(params) = tilt {
            floats(bytes, params);
        }
        if scene.view.linear {
            for item in &scene.instances {
                linear_surface(bytes, item);
            }
        }
        if has_glyphs {
            bytes.extend((glyphs.len() as u32).to_le_bytes());
            bytes.extend((scalars.len() as u32).to_le_bytes());
            for g in glyphs {
                let live = g.live;
                floats(bytes, [g.cell[0], g.cell[1], g.fill, g.grain]);
                floats(bytes, [g.codes.len() as f32, g.sparse, g.ink, g.weight as f32 + 4. * f32::from(g.water)]);
                bytes.extend_from_slice(&g.codes);
                bytes.resize(bytes.len() + 16 - g.codes.len(), 0);
                floats(bytes, [g.cutout, g.ink_floor, live.light, 0.]);
                floats(bytes, [live.rate, live.motion, live.wind, f32::from(live.enabled())]);
            }
            bytes.extend(scalars.iter().flat_map(|&c| u32::from(c).to_le_bytes()));
        }
        debug_assert_eq!(bytes.len(), size);
        Ok(())
    }

    pub fn ascii(
        &mut self, grid: [[usize; 2]; 3], fog: u32, scene: &Scene, rects: &[[f32; 4]],
        level: usize, style: impl FnOnce(&mut Vec<u8>),
    ) -> Result<(), Error> {
        let sets = &scene.ascii_sets;
        let count = if sets.count > 1 { sets.count } else { 0 };
        if rects.len() > 32 || !(2..=4).contains(&level) {
            return Err(Error::Limit);
        }
        let space = 388 + (rects.len() + count * 2) * 16;
        if self.bytes.len() > MAX_BUFFER - space || grid.iter().flatten().any(|&v| !(1..=crate::MAX_SIDE).contains(&v)) {
            return Err(Error::Limit);
        }
        self.bytes.try_reserve(space).map_err(|_| Error::Limit)?;
        self.bytes.extend(grid.into_iter().flatten().flat_map(|v| (v as u32).to_le_bytes()));
        self.bytes.extend(fog.to_le_bytes());
        self.bytes.extend((scene.detail.time as f32).to_le_bytes());
        let header = (level << 16 | rects.len() << 8 | count) as u32;
        self.bytes.extend(header.to_le_bytes());
        for vectors in [rects, &sets.sets[..count], &sets.tints[..count]] {
            floats(&mut self.bytes, vectors.iter().flatten().copied());
        }
        style(&mut self.bytes);
        if self.bytes.len() > MAX_BUFFER {
            self.bytes.clear();
            return Err(Error::Limit);
        }
        Ok(())
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn resource(&self, generation: u64, index: usize, slot: u32) -> Option<Vec<u8>> {
        if generation != self.generation {
            return None;
        }
        let input = self.inputs.get(index)?;
        let mesh = &input.mesh.0;
        let mut bytes = Vec::new();
        match slot {
            0 => {
                let stride = if mesh.model.is_some() { 64 } else { 20 };
                let size = mesh.vertices.len().checked_mul(stride)?;
                if size > MAX_BUFFER {
                    return None;
                }
                bytes.try_reserve_exact(size).ok()?;
                for (i, vertex) in mesh.vertices.iter().enumerate() {
                    floats(&mut bytes, vertex.position);
                    if let Some(bindings) = &mesh.model {
                        let binding = &bindings[i];
                        floats(&mut bytes, [vertex.uv[0]]);
                        floats(&mut bytes, vector(vertex.normal, vertex.uv[1]));
                        floats(&mut bytes, binding.weights);
                        bytes.extend(binding.joints.into_iter().flat_map(u16::to_le_bytes));
                        bytes.extend(binding.card.into_iter().flat_map(i16::to_le_bytes));
                        bytes.extend((!vertex.color).to_le_bytes());
                    } else {
                        bytes.extend(vertex.normal.map(|v| (v.clamp(-1., 1.) * 127.).round() as i8 as u8));
                        bytes.push(0);
                        bytes.extend(vertex.color.to_le_bytes());
                    }
                }
            }
            1 => {
                bytes.try_reserve_exact(mesh.indices.len().checked_mul(4)?).ok()?;
                bytes.extend(mesh.indices.iter().flat_map(|i| i.to_le_bytes()));
            }
            2..=5 => {
                let texture = input.textures[(slot - 2) as usize].as_ref()?;
                bytes.extend((texture.width() as u32).to_le_bytes());
                bytes.extend((texture.height() as u32).to_le_bytes());
                bytes.extend_from_slice(texture.rgba());
            }
            _ => return None,
        }
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Binding, Instance, PointLight, Vertex};
    use std::sync::Arc;

    fn word(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    #[test]
    fn model_buffers_share_geometry_and_keep_joints_and_materials_separate() {
        let mut scene = Scene::default();
        let vertex = Vertex { position: [2., 3., 4.], normal: [0., -1., 0.], color: 0x80402010, uv: [0.5, 0.25] };
        let binding = Binding { joints: [0, 1, 0, 0], weights: [0.25, 0.75, 0., 0.], card: [-17, 22] };
        let mesh = Mesh::model(vec![vertex; 3], vec![0, 1, 2], vec![binding; 3]).unwrap();
        let mut bone = IDENTITY;
        bone[3][0] = 9.;
        let mut surface = Surface::new(2, 137, 87);
        surface.culls = false;
        surface.wrap = crate::Wrap { u: crate::WrapMode::Clamp, v: crate::WrapMode::Mirror };
        surface.texture = Some(Texture::new(1, 1, vec![11, 22, 33, 255]).unwrap());
        scene.instances.push(Instance {
            mesh: mesh.posed(Arc::from([IDENTITY, bone])).unwrap(),
            transform: IDENTITY,
            color: 0x87654321,
            surface,
        });
        scene.instances.push(Instance {
            mesh: mesh.posed(Arc::from([bone])).unwrap(),
            transform: bone,
            color: 0xffcdef12,
            surface: Surface::new(1, 0, 0),
        });
        scene.view.light.points.push(PointLight { position: [3., 2., 1.], range: 42., color: [0.5; 3] });
        let mut draw = Draw::default();
        draw.encode(&scene, [40, 50], None).unwrap();
        let bytes = draw.bytes();
        let start = 32 + UNIFORMS;
        let joints = start + 160;
        let records = joints + 192;
        assert_eq!(bytes.len(), records + 128);
        assert_eq!(word(bytes, 20) & 4, 4);
        let texture = &bytes[records + 64..records + 72];
        assert_ne!(texture, [0; 8]);
        assert_eq!(word(bytes, records + 88), 1 | 2 << 2);
        assert_eq!(&bytes[records + 96..records + 120], &[0; 24]);
        assert_eq!(word(bytes, 32 + 14 * 16 + 12), 42f32.to_bits());
        assert_eq!(word(bytes, 32 + 18 * 16), 0.5f32.to_bits());
        assert_eq!(word(bytes, start + 68), 2 | 4 | 8 | 16 | 32 | 137 << 8 | 87 << 16);
        assert_eq!(word(bytes, start + 76), 2);
        assert_eq!(word(bytes, start + 80 + 72), 2);
        assert_eq!(word(bytes, start + 80 + 76), 1);
        assert_eq!(word(bytes, joints + 64 + 48), 9f32.to_bits());
        assert_eq!(bytes[records..records + 8], bytes[records + 32..records + 40]);
        let vertices = draw.resource(draw.generation, 0, 0).unwrap();
        assert_eq!(vertices.len(), 3 * 64);
        assert_eq!(word(&vertices, 12), 0.5f32.to_bits());
        assert_eq!(word(&vertices, 28), 0.25f32.to_bits());
        assert_eq!(word(&vertices, 36), 0.75f32.to_bits());
        assert_eq!(word(&vertices, 48), 1 << 16);
        assert_eq!(word(&vertices, 56), 22 << 16 | 0xffef);
        assert_eq!(word(&vertices, 60), !vertex.color);
        assert_eq!(draw.resource(draw.generation, 0, 2).unwrap()[8..], [11, 22, 33, 255]);
        assert_eq!(draw.resource(draw.generation, 1, 2), None);
        let glow = &mut scene.instances[0].surface;
        glow.emission = [1., 2., 3.];
        glow.emission_texture = Some(Texture::new(1, 1, vec![123, 20, 1, 255]).unwrap());
        glow.emission_wrap = glow.wrap;
        glow.coverage = Coverage::Blend;
        draw.encode(&scene, [40, 50], None).unwrap();
        let bytes = draw.bytes();
        assert_eq!(word(bytes, 20), 4 | 8 | 16);
        let start = records + 128 + 8;
        assert_eq!(bytes.len(), start + 64);
        assert_ne!(&bytes[start..start + 8], &[0; 8]);
        assert_eq!(word(bytes, start + 16), 3f32.to_bits());
        assert_eq!(word(bytes, start + 20), 1 | 2 << 2);
        assert_eq!(&bytes[start + 32..start + 52], &[0; 20]);
        assert_eq!(draw.resource(draw.generation, 0, 5).unwrap()[8..], [123, 20, 1, 255]);
        assert_eq!(draw.resource(draw.generation, 1, 5), None);
    }

    #[test]
    fn transparent_models_sort_by_transformed_centers_and_keep_tie_order() {
        let vertex = Vertex { position: [0., 0., 2.], normal: [0., 1., 0.], color: 0xffffffff, uv: [0.; 2] };
        let mesh = Mesh::model(vec![vertex; 3], vec![0, 1, 2], vec![Binding::default(); 3]).unwrap();
        let mut scene = Scene::default();
        scene.view.eye = [0.; 3];
        for z in [-3., 0., 0., 1.] {
            let mut transform = IDENTITY;
            transform[3][2] = z;
            let mut surface = Surface::new(1, 1, 1);
            surface.coverage = Coverage::Blend;
            scene.instances.push(Instance { mesh: mesh.clone(), transform, color: 0x7fffffff, surface });
        }
        let mut draw = Draw::default();
        draw.encode(&scene, [50, 50], None).unwrap();
        let bytes = draw.bytes();
        assert_eq!(word(bytes, 20), 8);
        let offset = 32 + UNIFORMS + 4 * 112;
        assert_eq!([0, 1, 2, 3, 4].map(|i| word(bytes, offset + i * 4)), [4, 3, 1, 2, 0]);
    }

    #[test]
    fn glyph_table_follows_tilt_and_keeps_extended_letters_and_light() {
        let mut scene = Scene::default();
        let mut glyph = crate::GlyphMaterial::default();
        glyph.codes = vec![35, 128];
        glyph.weight = 2;
        glyph.live.light = 0.25;
        scene.detail.glyphs.push(glyph);
        let mut draw = Draw::default();
        assert!(draw.encode(&scene, [32, 32], None).is_err());
        draw.encode_with_glyphs(&scene, [32, 32], Some([1.; 4]), &['Ж']).unwrap();
        let bytes = draw.bytes();
        assert_eq!(word(bytes, 20), 96);
        let table = 32 + UNIFORMS + 16;
        assert_eq!(bytes.len(), table + 92);
        assert_eq!(word(bytes, table), 1);
        assert_eq!(word(bytes, table + 4), 1);
        assert_eq!(word(bytes, table + 36), 2f32.to_bits());
        assert_eq!(word(bytes, table + 40), 0x8023);
        assert_eq!(word(bytes, table + 64), 0.25f32.to_bits());
        assert_eq!(word(bytes, table + 84), 1f32.to_bits());
        assert_eq!(word(bytes, table + 88), u32::from('Ж'));
    }

    #[test]
    fn primitives_use_signed_normals_and_pack_the_original_material_bytes() {
        let mut scene = Scene::default();
        let vertex = Vertex { position: [2., 3., 4.], normal: [0.5, -1., 1.], color: 0xff402010, uv: [0.; 2] };
        let mesh = Mesh::new(vec![vertex; 3], vec![2, 0, 1]).unwrap();
        for i in 0..=255u8 {
            let surface = Surface::new(1, i, 255 - i);
            scene.instances.push(Instance { mesh: mesh.clone(), transform: IDENTITY, color: 3, surface });
        }
        let mut draw = Draw::default();
        draw.encode(&scene, [32, 32], None).unwrap();
        for i in 0..=255u32 {
            let value = word(draw.bytes(), 32 + UNIFORMS + i as usize * 80 + 68);
            assert_eq!(value, 1 | 4 | 8 | i << 8 | (255 - i) << 16);
        }
        let vertices = draw.resource(draw.generation, 0, 0).unwrap();
        assert_eq!(vertices.len(), 60);
        assert_eq!(&vertices[12..16], &[64, 129, 127, 0]);
        assert_eq!(word(&vertices, 16), vertex.color);
        assert_eq!(draw.resource(draw.generation, 0, 1).unwrap(), [2, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]);
    }
}
