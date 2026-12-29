#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Malformed,
    LimitExceeded,
    Empty,
}

mod animation;
mod morph;
mod surface;
pub use animation::{Clip, Event, Joint, Track, clip_key};
pub use morph::{MorphClip, MorphTrack, Target};
pub use surface::Surface;

use Error::{Empty, LimitExceeded, Malformed};

#[derive(Clone, Copy, Debug)]
pub struct ModelLimits<N> {
    pub file_bytes: N,
    pub meshes: N,
    pub materials: N,
    pub textures: N,
    pub vertices: N,
    pub triangles: N,
    pub texture_dimension: N,
    pub texture_bytes: N,
    pub payload_bytes: N,
    pub joints: N,
    pub clips: N,
    pub keys_per_track: N,
    pub total_keys: N,
    pub events: N,
    pub name_bytes: N,
    pub duration: f32,
}

pub type Limits = ModelLimits<usize>;
pub type SignedLimits = ModelLimits<i64>;

impl From<Limits> for SignedLimits {
    fn from(value: Limits) -> Self {
        let signed = |n| i64::try_from(n).unwrap_or(i64::MAX);
        Self {
            file_bytes: signed(value.file_bytes),
            meshes: signed(value.meshes),
            materials: signed(value.materials),
            textures: signed(value.textures),
            vertices: signed(value.vertices),
            triangles: signed(value.triangles),
            texture_dimension: signed(value.texture_dimension),
            texture_bytes: signed(value.texture_bytes),
            payload_bytes: signed(value.payload_bytes),
            joints: signed(value.joints),
            clips: signed(value.clips),
            keys_per_track: signed(value.keys_per_track),
            total_keys: signed(value.total_keys),
            events: signed(value.events),
            name_bytes: signed(value.name_bytes),
            duration: value.duration,
        }
    }
}

impl Limits {
    pub const UNTRUSTED: Self = Self {
        file_bytes: 2 << 20,
        meshes: 64,
        materials: 32,
        textures: 4,
        vertices: 25_000,
        triangles: 35_000,
        texture_dimension: 256,
        texture_bytes: 4 << 20,
        payload_bytes: 8 << 20,
        joints: 64,
        clips: 16,
        keys_per_track: 2048,
        total_keys: 16384,
        events: 32,
        name_bytes: 128,
        duration: 300.0,
    };
    pub const PLUGIN: Self = Self {
        file_bytes: 4 << 20,
        meshes: 256,
        materials: 128,
        textures: 8,
        vertices: 100_000,
        triangles: 150_000,
        texture_dimension: 512,
        texture_bytes: 8 << 20,
        payload_bytes: 16 << 20,
        joints: 128,
        clips: 64,
        keys_per_track: 4096,
        total_keys: 65536,
        events: 64,
        name_bytes: 128,
        duration: 600.0,
    };
    pub const STANDARD: Self = Self {
        file_bytes: 64 << 20,
        meshes: 4096,
        materials: 1024,
        textures: 32,
        vertices: 1_500_000,
        triangles: 2_000_000,
        texture_dimension: 1024,
        texture_bytes: 48 << 20,
        payload_bytes: 128 << 20,
        joints: 256,
        clips: 64,
        keys_per_track: 16384,
        total_keys: 500000,
        events: 256,
        name_bytes: 256,
        duration: 3600.0,
    };
}

#[derive(Clone, Copy, Debug)]
pub struct Words<'a>(&'a [[u8; 4]]);

impl<'a> Words<'a> {
    pub fn from_little_endian_words(words: &'a [[u8; 4]]) -> Self {
        Self(words)
    }

    pub fn little_endian_bytes(self) -> &'a [u8] {
        self.0.as_flattened()
    }

    pub fn integers(self) -> impl ExactSizeIterator<Item = u32> + 'a {
        self.0.iter().copied().map(u32::from_le_bytes)
    }
    pub fn floats(self) -> impl ExactSizeIterator<Item = f32> + 'a {
        self.integers().map(f32::from_bits)
    }
    pub fn rows<const N: usize>(self) -> &'a [[[u8; 4]; N]] {
        self.0.as_chunks().0
    }
    fn finite(self) -> bool {
        self.integers().map(|n| n & 0x7fff_ffff).max().unwrap_or(0) < f32::INFINITY.to_bits()
    }
}

#[derive(Debug)]
pub struct Material<'a> {
    pub surface: Surface,
    pub normal: Option<(u32, f32)>,
    pub finish: Option<u32>,
    pub name: &'a str,
    pub color: [f32; 4],
    pub metalness: f32,
    pub roughness: f32,
    pub texture: i32,
    pub lighting: u32,
    pub double_sided: bool,
}

#[derive(Debug)]
pub struct Texture<'a> {
    pub width: usize,
    pub height: usize,
    pub rgba: &'a [u8],
}

#[derive(Debug)]
pub struct Mesh<'a> {
    pub colors: &'a [u8],
    pub targets: Vec<Target<'a>>,
    pub morph_weights: Words<'a>,
    pub name: &'a str,
    pub joint_indices: &'a [[u8; 2]],
    pub joint_weights: Words<'a>,
    pub cards: Words<'a>,
    pub positions: Words<'a>,
    pub normals: Words<'a>,
    pub texcoords: Words<'a>,
    pub material: i32,
    pub indices: Words<'a>,
}

#[derive(Debug)]
pub struct Model<'a> {
    encoded_size: usize,
    morph_clips: Vec<MorphClip<'a>>,
    materials: Vec<Material<'a>>,
    joints: Vec<Joint<'a>>,
    clips: Vec<Clip<'a>>,
    textures: Vec<Texture<'a>>,
    meshes: Vec<Mesh<'a>>,
}

impl<'a> Model<'a> {
    pub fn rigged(
        materials: Vec<Material<'a>>,
        textures: Vec<Texture<'a>>,
        meshes: Vec<Mesh<'a>>,
        joints: Vec<Joint<'a>>,
        clips: Vec<Clip<'a>>,
    ) -> Self {
        Self {
            encoded_size: 0,
            morph_clips: Vec::new(),
            materials,
            joints,
            clips,
            textures,
            meshes,
        }
    }

    pub fn morph_clips(&self) -> &[MorphClip<'a>] {
        &self.morph_clips
    }
    pub fn joints(&self) -> &[Joint<'a>] {
        &self.joints
    }
    pub fn clips(&self) -> &[Clip<'a>] {
        &self.clips
    }
    pub fn encoded(&self) -> Vec<u8> {
        fn name(bytes: &mut Vec<u8>, text: &str) {
            word(bytes, text.len() as u32);
            bytes.extend_from_slice(text.as_bytes());
        }
        fn word(bytes: &mut Vec<u8>, value: u32) {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let mut bytes = Vec::with_capacity(self.encoded_size);
        let has_morphs = self.meshes.iter().any(|m| !m.targets.is_empty());
        let surfaces = has_morphs
            || self.meshes.iter().any(|m| !m.colors.is_empty())
            || self
                .materials
                .iter()
                .any(|m| m.surface.extended() || m.normal.is_some() || m.finish.is_some());
        let skinned = surfaces
            || !self.joints.is_empty()
            || self.materials.iter().any(|m| !m.name.is_empty())
            || self
                .meshes
                .iter()
                .any(|m| !m.name.is_empty() || !m.cards.0.is_empty());
        for value in [
            0x334d4754,
            if surfaces {
                3
            } else if skinned {
                2
            } else {
                1
            },
            self.materials.len() as u32,
            self.textures.len() as u32,
            self.meshes.len() as u32,
        ] {
            word(&mut bytes, value);
        }
        if skinned {
            for count in [self.joints.len(), self.clips.len(), 0] {
                word(&mut bytes, count as u32);
            }
        }
        for material in &self.materials {
            for value in material
                .color
                .into_iter()
                .chain([material.metalness, material.roughness])
            {
                word(&mut bytes, value.to_bits());
            }
            word(&mut bytes, material.texture as u32);
            word(&mut bytes, material.lighting);
            word(
                &mut bytes,
                u32::from(material.double_sided)
                    | (u32::from(!material.name.is_empty()) << 1)
                    | u32::from(material.surface.extended()) << 2
                    | u32::from(material.normal.is_some()) << 8
                    | u32::from(material.finish.is_some()) << 9,
            );
            if !material.name.is_empty() {
                name(&mut bytes, material.name)
            }
            if material.surface.extended() {
                material.surface.write(&mut bytes);
            }
            if let Some((index, scale)) = material.normal {
                word(&mut bytes, index);
                word(&mut bytes, scale.to_bits());
            }
            if let Some(index) = material.finish {
                word(&mut bytes, index);
            }
        }
        for texture in &self.textures {
            word(&mut bytes, texture.width as u32);
            word(&mut bytes, texture.height as u32);
            bytes.extend_from_slice(texture.rgba);
        }
        for mesh in &self.meshes {
            word(&mut bytes, (mesh.positions.0.len() / 3) as u32);
            word(&mut bytes, (mesh.indices.0.len() / 3) as u32);
            let flags = u32::from(!mesh.normals.0.is_empty())
                | (u32::from(!mesh.texcoords.0.is_empty()) << 1)
                | (u32::from(!mesh.joint_indices.is_empty()) << 2)
                | (u32::from(!mesh.name.is_empty()) << 3)
                | (u32::from(!mesh.cards.0.is_empty()) << 4)
                | u32::from(!mesh.colors.is_empty()) << 5
                | u32::from(!mesh.targets.is_empty()) << 6;
            word(&mut bytes, flags);
            word(&mut bytes, mesh.material as u32);
            if !mesh.name.is_empty() {
                name(&mut bytes, mesh.name)
            }
            for section in [mesh.positions, mesh.normals, mesh.texcoords] {
                bytes.extend_from_slice(section.0.as_flattened());
            }
            bytes.extend_from_slice(mesh.joint_indices.as_flattened());
            for section in [mesh.joint_weights, mesh.cards] {
                bytes.extend_from_slice(section.0.as_flattened());
            }
            bytes.extend_from_slice(mesh.colors);
            if !mesh.targets.is_empty() {
                word(&mut bytes, mesh.targets.len() as u32);
                bytes.extend_from_slice(mesh.morph_weights.0.as_flattened());
                for target in &mesh.targets {
                    word(
                        &mut bytes,
                        u32::from(!target.positions.0.is_empty())
                            | u32::from(!target.normals.0.is_empty()) << 1,
                    );
                    bytes.extend_from_slice(target.positions.0.as_flattened());
                    bytes.extend_from_slice(target.normals.0.as_flattened());
                }
            }
            bytes.extend_from_slice(mesh.indices.0.as_flattened());
        }
        for joint in &self.joints {
            name(&mut bytes, joint.name);
            word(&mut bytes, joint.parent as u32);
            bytes.extend_from_slice(joint.transform.0.as_flattened());
        }
        for clip in &self.clips {
            name(&mut bytes, clip.name);
            word(&mut bytes, clip.duration.to_bits());
            word(&mut bytes, clip.tracks.len() as u32);
            word(&mut bytes, clip.events.len() as u32);
            for track in &clip.tracks {
                word(&mut bytes, track.joint);
                word(&mut bytes, track.times.0.len() as u32);
                let flags = u32::from(!track.translations.0.is_empty())
                    | u32::from(!track.rotations.0.is_empty()) << 1
                    | u32::from(!track.scales.0.is_empty()) << 2;
                word(&mut bytes, flags);
                for section in [
                    track.times,
                    track.translations,
                    track.rotations,
                    track.scales,
                ] {
                    bytes.extend_from_slice(section.0.as_flattened());
                }
            }
            for event in &clip.events {
                word(&mut bytes, event.time.to_bits());
                name(&mut bytes, event.name);
            }
        }
        if has_morphs {
            word(&mut bytes, self.morph_clips.len() as u32);
            for clip in &self.morph_clips {
                name(&mut bytes, clip.name);
                word(&mut bytes, clip.duration.to_bits());
                word(&mut bytes, clip.tracks.len() as u32);
                for track in &clip.tracks {
                    word(&mut bytes, track.mesh);
                    word(&mut bytes, track.times.0.len() as u32);
                    bytes.extend_from_slice(track.times.0.as_flattened());
                    bytes.extend_from_slice(track.weights.0.as_flattened());
                }
            }
        }
        bytes
    }

    pub fn materials(&self) -> &[Material<'a>] {
        &self.materials
    }
    pub fn textures(&self) -> &[Texture<'a>] {
        &self.textures
    }
    pub fn meshes(&self) -> &[Mesh<'a>] {
        &self.meshes
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], Error> {
        let (prefix, rest) = self.0.split_at_checked(count).ok_or(Malformed)?;
        self.0 = rest;
        Ok(prefix)
    }
    fn name(&mut self, limits: SignedLimits) -> Result<&'a str, Error> {
        let size = self.word()? as usize;
        if exceeds(size, limits.name_bytes) {
            return Err(LimitExceeded);
        }
        let bytes = self.take(size)?;
        if bytes.is_empty() || bytes.contains(&0) {
            return Err(Malformed);
        }
        std::str::from_utf8(bytes).map_err(|_| Malformed)
    }
    fn word(&mut self) -> Result<u32, Error> {
        let (word, rest) = self.0.split_first_chunk::<4>().ok_or(Malformed)?;
        self.0 = rest;
        Ok(u32::from_le_bytes(*word))
    }
    fn words(&mut self, count: usize, bytes_per_item: usize) -> Result<Words<'a>, Error> {
        let bytes = self.take(count.checked_mul(bytes_per_item).ok_or(Malformed)?)?;
        Ok(Words(bytes.as_chunks::<4>().0))
    }
    fn check_size(&self, sections: &[(usize, usize)]) -> Result<(), Error> {
        sections
            .iter()
            .try_fold(self.0.len(), |remaining, (count, size)| {
                remaining.checked_sub(count.checked_mul(*size)?)
            })
            .map(|_| ())
            .ok_or(Malformed)
    }
}

fn exceeds(count: usize, limit: i64) -> bool {
    i64::try_from(count).map_or(true, |count| count > limit)
}

fn consume(budget: &mut i64, count: usize) -> Result<(), Error> {
    let count = i64::try_from(count).map_err(|_| LimitExceeded)?;
    if count > *budget {
        return Err(LimitExceeded);
    }
    *budget -= count;
    Ok(())
}

fn valid_index(index: i32, count: usize) -> bool {
    index == -1 || usize::try_from(index).is_ok_and(|i| i < count)
}

pub fn decode(input: &[u8], limits: Limits) -> Result<Model<'_>, Error> {
    decode_with_signed_limits(input, limits.into())
}

pub fn decode_with_signed_limits(
    input: &[u8],
    mut limits: SignedLimits,
) -> Result<Model<'_>, Error> {
    if exceeds(input.len(), limits.payload_bytes) {
        return Err(LimitExceeded);
    }
    let mut reader = Reader(input);
    if reader.word()? != 0x334d4754 {
        return Err(Malformed);
    }
    let version = reader.word()?;
    if !(1..=3).contains(&version) {
        return Err(Malformed);
    }
    let extended = version >= 2;
    let material_flags = match version {
        1 => 1,
        2 => 3,
        _ => 0x307,
    };
    let mesh_flags = match version {
        1 => 3,
        2 => 31,
        _ => 127,
    };
    let material_count = reader.word()? as usize;
    let texture_count = reader.word()? as usize;
    let mesh_count = reader.word()? as usize;
    let (joint_count, clip_count) = if extended {
        let counts = (reader.word()? as usize, reader.word()? as usize);
        if reader.word()? != 0 {
            return Err(Malformed);
        }
        counts
    } else {
        (0, 0)
    };
    if exceeds(joint_count, limits.joints)
        || joint_count > u16::MAX as usize
        || exceeds(clip_count, limits.clips)
        || exceeds(material_count, limits.materials)
        || exceeds(texture_count, limits.textures)
        || exceeds(mesh_count, limits.meshes)
    {
        return Err(LimitExceeded);
    }
    reader.check_size(&[
        (material_count, 36),
        (texture_count, 12),
        (mesh_count, 16),
        (joint_count, 112),
        (clip_count, 16),
    ])?;
    if mesh_count == 0 {
        return Err(Empty);
    }
    if clip_count > 0 && joint_count == 0 {
        return Err(Malformed);
    }
    let mut valid = true;
    let mut materials = Vec::with_capacity(material_count);
    for _ in 0..material_count {
        let mut values = [0.0; 6];
        for value in &mut values {
            *value = f32::from_bits(reader.word()?);
            valid &= (0.0..=1.0).contains(value);
        }
        let texture = reader.word()? as i32;
        let lighting = reader.word()?;
        let flags = reader.word()?;
        if !valid_index(texture, texture_count) || lighting > 4 || flags & !material_flags != 0 {
            return Err(Malformed);
        }
        let [r, g, b, a, metalness, roughness] = values;
        let name = if flags & 2 != 0 {
            reader.name(limits)?
        } else {
            ""
        };
        let surface = if flags & 4 != 0 {
            Surface::read(&mut reader, texture_count, &mut valid)?
        } else {
            Surface::default()
        };
        let normal = if flags & 256 != 0 {
            let index = reader.word()?;
            let scale = f32::from_bits(reader.word()?);
            if (index as i32) < 0 || !scale.is_finite() {
                return Err(Malformed);
            }
            Some((index, scale))
        } else {
            None
        };
        let finish = if flags & 512 != 0 {
            Some(reader.word()?)
        } else {
            None
        };
        if normal.is_some_and(|(index, _)| index as usize >= texture_count)
            || finish.is_some_and(|index| (index as i32) < 0 || index as usize >= texture_count)
        {
            return Err(Malformed);
        }
        materials.push(Material {
            color: [r, g, b, a],
            metalness,
            roughness,
            texture,
            lighting,
            double_sided: flags & 1 != 0,
            name,
            surface,
            normal,
            finish,
        });
    }
    let mut textures = Vec::with_capacity(texture_count);
    for _ in 0..texture_count {
        let width = reader.word()? as usize;
        let height = reader.word()? as usize;
        if width == 0 || height == 0 || exceeds(width.max(height), limits.texture_dimension) {
            return Err(LimitExceeded);
        }
        let size = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .ok_or(LimitExceeded)?;
        consume(&mut limits.texture_bytes, size)?;
        textures.push(Texture {
            width,
            height,
            rgba: reader.take(size)?,
        });
    }
    let mut meshes = Vec::with_capacity(mesh_count);
    for _ in 0..mesh_count {
        let vertices = reader.word()? as usize;
        let triangles = reader.word()? as usize;
        let flags = reader.word()?;
        let material = reader.word()? as i32;
        if vertices == 0
            || triangles == 0
            || flags & !mesh_flags != 0
            || !valid_index(material, material_count)
        {
            return Err(Malformed);
        }
        let name = if flags & 8 != 0 {
            reader.name(limits)?
        } else {
            ""
        };
        let skin = flags & 4 != 0;
        if skin && joint_count == 0 {
            return Err(Malformed);
        }
        consume(&mut limits.vertices, vertices)?;
        consume(&mut limits.triangles, triangles)?;
        let normal_size = if flags & 1 != 0 { 12 } else { 0 };
        let uv_size = if flags & 2 != 0 { 8 } else { 0 };
        let card_size = if flags & 16 != 0 { 8 } else { 0 };
        let color_size = if flags & 32 != 0 { 4 } else { 0 };
        let skin_size = if skin { 24 } else { 0 };
        reader.check_size(&[
            (
                vertices,
                12 + normal_size + uv_size + card_size + skin_size + color_size,
            ),
            (triangles, 12),
        ])?;
        let positions = reader.words(vertices, 12)?;
        let normals = reader.words(vertices, normal_size)?;
        let texcoords = reader.words(vertices, uv_size)?;
        let skin_vertices = if skin { vertices } else { 0 };
        let joint_indices = reader
            .take(skin_vertices.checked_mul(8).ok_or(Malformed)?)?
            .as_chunks::<2>()
            .0;
        let joint_weights = reader.words(skin_vertices, 16)?;
        let cards = reader.words(vertices, card_size)?;
        if !cards.floats().all(|c| c.abs() <= 30.0) {
            return Err(Malformed);
        }
        valid &= joint_indices
            .iter()
            .all(|i| usize::from(u16::from_le_bytes(*i)) < joint_count);
        valid &= joint_weights.0.as_chunks::<4>().0.iter().all(|q| {
            let values = q.map(f32::from_le_bytes);
            values.iter().all(|v| (0.0..=1.01).contains(v))
                && (values.into_iter().sum::<f32>() - 1.0).abs() <= 0.02
        });
        let colors = reader.take(vertices.checked_mul(color_size).ok_or(Malformed)?)?;
        let (targets, morph_weights) = if flags & 64 != 0 {
            morph::targets(&mut reader, vertices, normal_size != 0, &mut valid)?
        } else {
            (Vec::new(), Words(&[]))
        };
        let indices = reader.words(triangles, 12)?;
        valid &= positions.finite()
            && normals.finite()
            && texcoords.finite()
            && indices
                .integers()
                .max()
                .is_some_and(|i| (i as usize) < vertices);
        meshes.push(Mesh {
            colors,
            targets,
            morph_weights,
            joint_indices,
            joint_weights,
            cards,
            name,
            positions,
            normals,
            texcoords,
            material,
            indices,
        });
    }
    let joints = animation::joints(&mut reader, joint_count, limits, &mut valid)?;
    let clips = animation::clips(&mut reader, clip_count, joint_count, limits, &mut valid)?;
    let morph_clips = if meshes.iter().any(|m| !m.targets.is_empty()) {
        morph::clips(&mut reader, &meshes, limits)?
    } else {
        Vec::new()
    };
    if !reader.0.is_empty() {
        return Err(Malformed);
    }
    if limits.name_bytes < 0 {
        return Err(LimitExceeded);
    }
    if !valid {
        return Err(Malformed);
    }
    morph::validate(&morph_clips, &meshes, limits)?;
    Ok(Model {
        morph_clips,
        encoded_size: input.len(),
        joints,
        clips,
        materials,
        textures,
        meshes,
    })
}
