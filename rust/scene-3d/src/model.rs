use super::*;
use loom_model_payload::{Error, Limits as PayloadLimits, Model};
use loom_terrain_particles::skeleton::Skeleton;
use std::collections::HashMap;
pub trait ModelPoses {
    fn evaluate(&mut self, dt: f32, models: &[(Id, u32)], changes: &mut Vec<(Id, Bounds)>);
}
#[derive(Default)]
pub struct Rest;
impl ModelPoses for Rest {
    fn evaluate(&mut self, _: f32, _: &[(Id, u32)], _: &mut Vec<(Id, Bounds)>) {}
}
pub struct ModelAsset<'a> {
    pub clip_names: Vec<&'a str>,
    pub joint_names: Vec<&'a str>,
    pub materials: Vec<ModelMaterial<'a>>,
    pub textures: Vec<(usize, usize, &'a [u8])>,
    skeleton: Skeleton,
    by_name: HashMap<std::borrow::Cow<'a, str>, usize>,
    pub meshes: Vec<Submesh<'a>>,
    pub bounds: Option<Bounds>,
    pub triangles: usize,
}
pub struct Submesh<'a> {
    offsets: Vec<usize>,
    parts: Vec<Option<Bounds>>,
    pub name: &'a str,
    pub positions: Vec<V>,
    pub normals: Vec<V>,
    pub indices: Vec<u32>,
    pub material: i32,
    pub bounds: Bounds,
    pub uv: Vec<[f32; 2]>,
    pub colors: &'a [u8],
    pub cards: Vec<u32>,
    pub weights: Vec<V4>,
    pub joints: &'a [[u8; 2]],
}
impl Trust {
    pub fn payload_limits(self) -> PayloadLimits {
        match self {
            Self::Untrusted => PayloadLimits::UNTRUSTED,
            Self::User => PayloadLimits::PLUGIN,
            Self::App => PayloadLimits::STANDARD,
        }
    }
}
fn tuples<const N: usize>(mut words: impl ExactSizeIterator<Item = f32>) -> Vec<[f32; N]> {
    (0..words.len() / N)
        .map(|_| std::array::from_fn(|_| words.next().unwrap_or_default()))
        .collect()
}
impl<'a> ModelAsset<'a> {
    pub fn prepare(payload: &Model<'a>, trust: Trust) -> Result<Self, Error> {
        Self::prepare_with_bounds(payload, trust, |_, _, p| Bounds { lo: p, hi: p })
    }

    pub fn prepare_with_bounds(
        payload: &Model<'a>,
        trust: Trust,
        vertex_bounds: impl Fn(usize, usize, V) -> Bounds,
    ) -> Result<Self, Error> {
        let limits = trust.payload_limits();
        if payload.meshes().len() > limits.meshes
            || payload.materials().len() > limits.materials
            || payload.textures().len() > limits.textures
            || payload.joints().len() > limits.joints
            || payload.clips().len() > limits.clips
        {
            return Err(Error::LimitExceeded);
        }
        let mut bytes = 0usize;
        let mut textures = vec![];
        for tex in payload.textures() {
            bytes = bytes.saturating_add(tex.rgba.len());
            if bytes > limits.texture_bytes || tex.width.max(tex.height) > limits.texture_dimension
            {
                return Err(Error::LimitExceeded);
            }
            textures.push((tex.width, tex.height, tex.rgba))
        }
        let materials = payload
            .materials()
            .iter()
            .map(ModelMaterial::from)
            .collect();
        let mut by_name = HashMap::new();
        let mut parents = Vec::with_capacity(payload.joints().len());
        for (i, joint) in payload.joints().iter().enumerate() {
            by_name
                .entry(loom_model_payload::clip_key(joint.name))
                .or_insert(i);
            if let Some(key) = leaf(joint.name).filter(|&key| key != joint.name) {
                by_name
                    .entry(loom_model_payload::clip_key(key))
                    .or_insert(i);
            }
            parents.push(usize::try_from(joint.parent).ok());
        }
        let skeleton = Skeleton::new(&parents).map_err(|_| Error::Malformed)?;
        let mut clip_names = payload.clips().iter().map(|c| c.name).collect::<Vec<_>>();
        let joint_clips: std::collections::HashSet<_> = clip_names.iter().copied().collect();
        clip_names.extend(
            payload
                .morph_clips()
                .iter()
                .map(|c| c.name)
                .filter(|n| !joint_clips.contains(n)),
        );
        let mut out = Self {
            clip_names,
            joint_names: payload.joints().iter().map(|j| j.name).collect(),
            skeleton,
            by_name,
            textures,
            materials,
            meshes: vec![],
            bounds: None,
            triangles: 0,
        };
        let mut vertices = 0;
        for (mesh_index, m) in payload.meshes().iter().enumerate() {
            vertices += m.positions.floats().len() / 3;
            out.triangles += m.indices.integers().len() / 3;
            if vertices > limits.vertices || out.triangles > limits.triangles {
                return Err(Error::LimitExceeded);
            }
            let bounds = |i, p| vertex_bounds(mesh_index, i, p);
            let mut sub = Submesh::with_cards(
                tuples(m.positions.floats()),
                tuples(m.normals.floats()),
                m.indices.integers().collect(),
                || m.cards.floats(),
                trust,
                bounds,
            )?;
            sub.material = m.material;
            sub.name = m.name;
            sub.colors = m.colors;
            sub.uv = tuples(m.texcoords.floats());
            sub.joints = m.joint_indices;
            sub.weights = tuples(m.joint_weights.floats());
            out.bounds = Some(out.bounds.map_or(sub.bounds, |b| b.union(sub.bounds)));
            sub.sort(&out.skeleton, bounds);
            out.meshes.push(sub)
        }
        Ok(out)
    }
}
impl Submesh<'_> {
    pub fn new(
        positions: Vec<V>,
        normals: Vec<V>,
        indices: Vec<u32>,
        trust: Trust,
    ) -> Result<Self, Error> {
        Self::with_bounds(positions, normals, indices, trust, |_, p| Bounds {
            lo: p,
            hi: p,
        })
    }

    pub fn with_cards<I: ExactSizeIterator<Item = f32>>(
        positions: Vec<V>,
        normals: Vec<V>,
        indices: Vec<u32>,
        values: impl Fn() -> I,
        trust: Trust,
        bounds: impl Fn(usize, V) -> Bounds,
    ) -> Result<Self, Error> {
        let mut cards = values();
        let has_cards = cards.len() == positions.len() * 2 && values().any(|x| x != 0.);
        let mut packed = Vec::new();
        let mut sub = Self::with_bounds(positions, normals, indices, trust, |i, p| {
            let b = bounds(i, p);
            if !has_cards {
                return b;
            }
            let [x, y] = std::array::from_fn(|_| cards.next().unwrap_or_default());
            let [u, v] =
                [x, y].map(|v| (v * 1024.).round().clamp(-32767., 32767.) as i16 as u16 as u32);
            packed.push(u | (v << 16));
            let side = [x.abs().max(y.abs()); 3];
            b.union(Bounds {
                lo: super::sub(b.lo, side),
                hi: add(b.hi, side),
            })
        })?;
        sub.cards = packed;
        Ok(sub)
    }

    fn with_bounds(
        positions: Vec<V>,
        mut normals: Vec<V>,
        indices: Vec<u32>,
        trust: Trust,
        mut vertex_bounds: impl FnMut(usize, V) -> Bounds,
    ) -> Result<Self, Error> {
        let n = positions.len();
        let limits = trust.payload_limits();
        if n > limits.vertices || indices.len() > limits.triangles * 3 {
            return Err(Error::LimitExceeded);
        }
        let sequential = triangle_order(&indices, n)?;
        let mut bounds = Bounds {
            lo: [f32::MAX; 3],
            hi: [-f32::MAX; 3],
        };
        for (i, &p) in positions.iter().enumerate() {
            if !p.into_iter().all(f32::is_finite) {
                return Err(Error::Malformed);
            }
            bounds = bounds.union(vertex_bounds(i, p))
        }
        if n == 0 {
            bounds = Bounds {
                lo: [0.; 3],
                hi: [0.; 3],
            }
        }
        if normals.len() == n {
            for v in &mut normals {
                let l = length(*v);
                *v = if l > 1e-6 {
                    v.map(|x| x / l)
                } else {
                    [0., 1., 0.]
                }
            }
        } else {
            normals = generated_normals(&positions, &indices, sequential)
        }
        Ok(Self {
            parts: vec![],
            offsets: vec![],
            name: "",
            positions,
            normals,
            indices,
            material: 0,
            bounds,
            uv: vec![],
            colors: &[],
            cards: vec![],
            weights: vec![],
            joints: &[],
        })
    }
}
fn triangle_order(indices: &[u32], n: usize) -> Result<bool, Error> {
    let sequential = indices.len() == n
        && indices
            .iter()
            .enumerate()
            .fold(0u32, |difference, (i, &index)| {
                difference | (index ^ i as u32)
            })
            == 0;
    if indices.len() % 3 != 0 || (!sequential && indices.iter().any(|i| *i as usize >= n)) {
        return Err(Error::Malformed);
    }
    Ok(sequential)
}

fn generated_normals(positions: &[V], indices: &[u32], sequential: bool) -> Vec<V> {
    smooth(positions, indices, sequential).unwrap_or_else(|| precise(positions, indices))
}

fn smooth(p: &[V], indices: &[u32], sequential: bool) -> Option<Vec<V>> {
    if sequential {
        let mut normals = Vec::with_capacity(p.len());
        for &[a, b, c] in p.as_chunks::<3>().0 {
            let (n, m) = area_normal(a, b, c)?;
            let normal = if m > 0. {
                n.map(|v| (0. + v) / m)
            } else {
                [0., 1., 0.]
            };
            normals.extend([normal; 3]);
        }
        return Some(normals);
    }
    let mut sums = vec![[0.; 3]; p.len()];
    let mut area = vec![0.; p.len()];
    for face in indices.chunks_exact(3) {
        let [a, b, c] = [face[0], face[1], face[2]].map(|i| p[i as usize]);
        let (n, m) = area_normal(a, b, c)?;
        for &i in face {
            let i = i as usize;
            sums[i] = add(sums[i], n);
            area[i] += m
        }
    }
    for (v, m) in sums.iter_mut().zip(area) {
        let l = length(*v);
        if !l.is_finite() || !m.is_finite() || l == 0. && *v != [0.; 3] {
            return None;
        }
        *v = if l > 1e-6 * m {
            v.map(|x| x / l)
        } else {
            [0., 1., 0.]
        }
    }
    Some(sums)
}
fn area_normal(a: V, b: V, c: V) -> Option<(V, f32)> {
    let n = cross(sub(b, a), sub(c, a));
    let m = length(n);
    if !m.is_finite()
        || m == 0. && (n != [0.; 3] || a != b && a != c && b != c && wide(a, b, c) != [0.; 3])
    {
        return None;
    }
    Some((n, m))
}
fn wide(a: V, b: V, c: V) -> [f64; 3] {
    let delta = |v: V| std::array::from_fn(|i| v[i] as f64 - a[i] as f64);
    let [x, y, z] = delta(b);
    let [u, v, w] = delta(c);
    if cfg!(all(target_arch = "aarch64", target_vendor = "apple")) {
        [
            y.mul_add(w, -z * v),
            z.mul_add(u, -x * w),
            x.mul_add(v, -y * u),
        ]
    } else {
        [y * w - z * v, z * u - x * w, x * v - y * u]
    }
}
fn precise(p: &[V], indices: &[u32]) -> Vec<V> {
    let mut sums = vec![[0f64; 4]; p.len()];
    let norm = |x: f64, y: f64, z: f64| (x * x + y * y + z * z).sqrt();
    for f in indices.chunks_exact(3) {
        let [x, y, z] = wide(p[f[0] as usize], p[f[1] as usize], p[f[2] as usize]);
        let m = norm(x, y, z);
        for &i in f {
            for (v, n) in sums[i as usize].iter_mut().zip([x, y, z, m]) {
                *v += n
            }
        }
    }
    sums.into_iter()
        .map(|[x, y, z, m]| {
            let l = norm(x, y, z);
            if l > 1e-6 * m {
                [x, y, z].map(|n| (n / l) as f32)
            } else {
                [0., 1., 0.]
            }
        })
        .collect()
}
pub struct ModelMaterial<'a> {
    pub glyph_key: String,
    pub packed: u32,
    pub metalness: u8,
    pub roughness: u8,
    pub kind: Material,
    pub source: &'a str,
    pub texture: i32,
    pub normal: Option<(u32, f32)>,
    pub finish: Option<u32>,
    pub surface: loom_model_payload::Surface,
    pub double_sided: bool,
}
impl<'a> From<&loom_model_payload::Material<'a>> for ModelMaterial<'a> {
    fn from(m: &loom_model_payload::Material<'a>) -> Self {
        let byte = |v: f32| (v * 255.).round() as u8;
        let mut glyph_key = m
            .name
            .to_lowercase()
            .trim_matches(|c: char| {
                c == '\t'
                    || (c.is_whitespace() && !c.is_control() && c != '\u{2028}' && c != '\u{2029}')
            })
            .to_owned();
        if let Some((before, after)) = glyph_key.rsplit_once('.') {
            if !after.is_empty() && after.bytes().all(|x| x.is_ascii_digit()) {
                glyph_key.truncate(before.len())
            }
        }
        Self {
            glyph_key,
            source: m.name,
            packed: u32::from_le_bytes(m.color.map(byte)),
            metalness: byte(m.metalness),
            roughness: byte(m.roughness),
            kind: match m.lighting {
                4 => Material::Unlit,
                1 => Material::Pbr,
                _ => Material::Lambert,
            },
            texture: m.texture,
            normal: m.normal,
            finish: m.finish,
            surface: m.surface,
            double_sided: m.double_sided,
        }
    }
}
fn leaf(name: &str) -> Option<&str> {
    name.rsplit('/').find(|s| !s.is_empty())
}
pub struct Part {
    pub joint: usize,
    pub pieces: Vec<(usize, std::ops::Range<usize>)>,
    pub triangles: usize,
    pub bounds: Bounds,
}
impl ModelAsset<'_> {
    pub fn take_rig(&mut self) -> Result<ModelAsset<'static>, Error> {
        let empty = Skeleton::new(&[]).map_err(|_| Error::Malformed)?;
        Ok(ModelAsset {
            skeleton: std::mem::replace(&mut self.skeleton, empty),
            by_name: std::mem::take(&mut self.by_name).into_iter()
                .map(|(key, id)| (std::borrow::Cow::Owned(key.into_owned()), id)).collect(),
            bounds: self.bounds,
            clip_names: vec![],
            joint_names: vec![],
            materials: vec![],
            textures: vec![],
            meshes: vec![],
            triangles: 0,
        })
    }

    pub fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }

    pub fn subtree(&self, joint: usize) -> Option<&[usize]> {
        let order = self.skeleton.order();
        order.get(joint)?;
        Some(&order[self.skeleton.subtree(joint)])
    }

    pub fn joint(&self, name: &str) -> Option<usize> {
        let lookup = |s: &str| {
            self.by_name
                .get(loom_model_payload::clip_key(s).as_ref())
                .copied()
        };
        lookup(name).or_else(|| lookup(leaf(name)?))
    }

    pub fn part(&self, name: &str) -> Option<Part> {
        let joint = self.joint(name)?;
        let std::ops::Range {
            start: first,
            end: last,
        } = self.skeleton.subtree(joint);
        let mut pieces = vec![];
        let mut triangles = 0;
        let mut bounds: Option<Bounds> = None;
        for (i, m) in self.meshes.iter().enumerate() {
            if m.offsets.len() <= last {
                continue;
            }
            let range = m.offsets[first]..m.offsets[last];
            if range.is_empty() {
                continue;
            }
            triangles += range.len() / 3;
            pieces.push((i, range));
            for b in m.parts[first..last].iter().flatten() {
                bounds = Some(bounds.map_or(*b, |a| a.union(*b)))
            }
        }
        Some(Part {
            joint,
            pieces,
            triangles,
            bounds: bounds.unwrap_or(Bounds {
                lo: [0.; 3],
                hi: [0.; 3],
            }),
        })
    }
}
impl Submesh<'_> {
    pub fn rank_bounds(&self) -> &[Option<Bounds>] {
        &self.parts
    }

    pub fn triangle_offsets(&self) -> impl Iterator<Item = u32> + '_ {
        self.offsets.iter().map(|n| (n / 3) as u32)
    }

    pub fn sort(&mut self, skeleton: &Skeleton, bounds: impl Fn(usize, V) -> Bounds) {
        let n = skeleton.order().len();
        if n == 0
            || self.indices.is_empty()
            || self.weights.len() != self.positions.len()
            || self.joints.len() != self.positions.len() * 4
        {
            return;
        }
        self.offsets.resize(n + 1, 0);
        self.parts.resize(n, None);
        let mut groups = Vec::with_capacity(self.indices.len() / 3);
        for tri in self.indices.chunks_exact(3) {
            let i = tri[0] as usize;
            let w = self.weights[i];
            let k = (1..4).fold(0, |k, j| if w[j] > w[k] { j } else { k });
            let joint = u16::from_le_bytes(self.joints[i * 4 + k]) as usize;
            let r = skeleton.subtree(joint).start;
            groups.push(r);
            self.offsets[r + 1] += 3;
            for &idx in tri {
                let p = self.positions[idx as usize];
                let b = bounds(idx as usize, p);
                self.parts[r] = Some(self.parts[r].map_or(b, |x| x.union(b)));
            }
        }
        for i in 0..n {
            self.offsets[i + 1] += self.offsets[i]
        }
        let mut at = self.offsets.clone();
        let mut sorted = vec![0; self.indices.len()];
        for (tri, r) in self.indices.chunks_exact(3).zip(groups) {
            sorted[at[r]..at[r] + 3].copy_from_slice(tri);
            at[r] += 3;
        }
        self.indices = sorted
    }
}
