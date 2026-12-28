use super::texture::{Mapping, Textures};
use super::{
    json::Value,
    math::*,
    scene::{sanitize, scalar, vector},
    *,
};
use loom_model_payload::Surface;

struct Material {
    name: String,
    color: V4,
    metal: f32,
    rough: f32,
    lighting: u32,
    double_sided: bool,
    surface: Surface,
    normal: i32,
    scale: f32,
    finish: i32,
    texture: i32,
    mapping: Option<Mapping>,
    optional_uv: bool,
}
impl Default for Material {
    fn default() -> Self {
        Self {
            name: String::new(),
            texture: -1,
            normal: -1,
            scale: 1.,
            finish: -1,
            mapping: None,
            optional_uv: false,
            color: [1.; 4],
            metal: 1.,
            rough: 1.,
            lighting: 1,
            double_sided: false,
            surface: Surface::default(),
        }
    }
}
fn material(
    o: &Object<'_>,
    i: usize,
    options: Options,
    textures: &mut Textures,
    store: &Store,
    resolve: Option<ResourceSource<'_>>,
) -> Result<Material> {
    let mut m = Material::default();
    if let Some(pbr) = o.object("pbrMetallicRoughness") {
        if let Some(v) = pbr.get("baseColorFactor") {
            let [r, g, b, a] = vector(v)
                .ok_or_else(|| Malformed(format!("material {i} baseColorFactor is invalid")))?;
            m.color = [srgb(r), srgb(g), srgb(b), a.clamp(0., 1.)]
        }
        let amount = |key: &str| {
            pbr.get(key)
                .and_then(Value::number)
                .unwrap_or(1.)
                .clamp(0., 1.) as f32
        };
        m.metal = amount("metallicFactor");
        m.rough = amount("roughnessFactor");
        if let Some(v) = pbr.get("baseColorTexture") {
            let what = format!("material {i} baseColorTexture");
            let info = v
                .object()
                .ok_or_else(|| Malformed(format!("{what} is invalid")))?;
            let ti = info.required("index", textures.entries.len(), &what)?;
            m.mapping = Mapping::read(info, &what)?;
            m.texture = textures.load(
                ti,
                store,
                resolve,
                o.string("alphaMode").unwrap_or("OPAQUE") != "OPAQUE",
            )?;
            if m.texture >= 0 {
                m.surface.wrap = textures.wrap(ti)
            }
        }
    }
    let ext = o.object("extensions");
    if ext.is_some_and(|e| e.contains_key("KHR_materials_unlit")) {
        m.lighting = 4
    }
    m.name = sanitize(o.string("name"), "", options.limits.name_bytes);
    m.double_sided = o.boolean("doubleSided").unwrap_or(false);
    match o.string("alphaMode") {
        Some("MASK") => {
            m.surface.coverage = 1;
            m.surface.cutoff = o
                .get("alphaCutoff")
                .and_then(Value::number)
                .unwrap_or(0.5)
                .clamp(0., 1.) as f32;
        }
        Some("BLEND") => m.surface.coverage = 2,
        _ => {}
    }
    Ok(m)
}

fn emission(
    m: &mut Material,
    o: &Object<'_>,
    i: usize,
    textures: &mut Textures,
    store: &Store,
    resolve: Option<ResourceSource<'_>>,
) {
    let ext = o.object("extensions");
    if m.lighting != 4
        && let Some(factor) = o.get("emissiveFactor").and_then(vector::<3>)
        && factor.iter().any(|v| *v > 0.)
    {
        let strength = ext
            .and_then(|e| e.object("KHR_materials_emissive_strength"))
            .and_then(|e| e.get("emissiveStrength"))
            .and_then(Value::number)
            .unwrap_or(1.)
            .clamp(0., 1e6) as f32;
        if let Some(raw) = o.get("emissiveTexture") {
            let Some(info) = raw.object() else { return };
            let Some(ti) = info.index("index").filter(|&i| i < textures.entries.len()) else {
                return;
            };
            let Ok(mapping) = Mapping::read(info, &format!("material {i} emissiveTexture")) else {
                return;
            };
            let mapping = mapping.unwrap_or_default();
            if m.texture < 0 {
                if !textures.provides(i, &mapping.key) {
                    return;
                }
            } else if m.mapping.clone().unwrap_or_default() != mapping {
                return;
            }
            let Ok(id) = textures.load(ti, store, resolve, false) else {
                return;
            };
            if id < 0 {
                return;
            }
            if m.texture < 0 {
                m.mapping = Some(mapping);
                m.optional_uv = true
            }
            m.surface.emission_texture = id;
            m.surface.emission_wrap = textures.wrap(ti);
        }
        m.surface.emission = factor.map(|v| srgb(v * strength))
    }
}

fn average(
    m: &mut Material,
    o: &Object<'_>,
    textures: &mut Textures,
    store: &Store,
    resolve: Option<ResourceSource<'_>>,
) -> Result<()> {
    if let Some(ti) = o
        .object("pbrMetallicRoughness")
        .and_then(|p| p.object("metallicRoughnessTexture"))
        .and_then(|info| info.index("index"))
        && let Some((rough, metal)) = textures.average(ti, store, resolve)?
    {
        m.rough *= rough;
        m.metal *= metal;
    }
    Ok(())
}
fn maps(
    m: &mut Material,
    o: &Object<'_>,
    i: usize,
    textures: &mut Textures,
    store: &Store,
    resolve: Option<ResourceSource<'_>>,
) -> Result<()> {
    if m.lighting != 4 {
        let mut wrap = (m.texture >= 0).then_some(m.surface.wrap);
        let mut select =
            |info: Option<&Object<'_>>, name: &str, tex: &mut Textures| -> Option<usize> {
                let info = info?;
                let ti = info.index("index").filter(|&j| j < tex.entries.len())?;
                let own = Mapping::read(info, &format!("material {i} {name}"))
                    .ok()?
                    .unwrap_or_default();
                if !tex.provides(i, &own.key) {
                    return None;
                }
                let first = m.texture < 0 && !m.optional_uv;
                let w = tex.wrap(ti);
                if (!first && own != m.mapping.clone().unwrap_or_default())
                    || wrap.is_some_and(|n| n != w)
                {
                    return None;
                }
                wrap = Some(w);
                if first {
                    m.mapping = Some(own);
                    m.optional_uv = true
                }
                Some(ti)
            };
        let normals = o.object("normalTexture");
        if let Some(ti) = select(normals, "normalTexture", textures) {
            m.normal = textures.load(ti, store, resolve, false)?;
            if m.normal >= 0 && m.normal != m.texture {
                textures.raise(m.normal as usize)
            }
            m.scale = normals
                .and_then(|n| n.get("scale"))
                .and_then(Value::number)
                .unwrap_or(1.) as f32;
            if !m.scale.is_finite() {
                m.normal = -1
            }
        }
        let gloss = select(
            o.object("pbrMetallicRoughness")
                .and_then(|p| p.object("metallicRoughnessTexture")),
            "metallicRoughnessTexture",
            textures,
        );
        let ao = o.object("occlusionTexture");
        let shade = select(ao, "occlusionTexture", textures);
        let strength = ao
            .and_then(|a| a.get("strength"))
            .and_then(Value::number)
            .unwrap_or(1.)
            .clamp(0., 1.) as f32;
        m.finish = textures.finish(
            shade.filter(|_| strength > 0.),
            strength,
            gloss,
            store,
            resolve,
        )?;
        if let Some(w) = wrap
            && (m.normal >= 0 || m.finish >= 0)
        {
            m.surface.wrap = w
        }
        if m.finish >= 0 && gloss.is_some() {
            return Ok(());
        }
    }
    average(m, o, textures, store, resolve)
}
fn colors(values: &[f32], count: usize, sixteen_bit: bool) -> Vec<u8> {
    if !values.iter().any(|n| *n < 1.) {
        return Vec::new();
    }
    static TABLE: std::sync::OnceLock<[u8; 256]> = std::sync::OnceLock::new();
    let table =
        TABLE.get_or_init(|| std::array::from_fn(|i| (srgb(i as f32 / 255.) * 255. + 0.5) as u8));
    let wide: Option<Vec<u8>> = (sixteen_bit && values.len() >= 1 << 16).then(|| {
        (0..=65535u32)
            .map(|n| (srgb(n as f32 / 65535.) * 255. + 0.5) as u8)
            .collect()
    });
    let channel = |v: f32| {
        let level = v.clamp(0., 1.) * 255.;
        let whole = (level + 0.5) as u8;
        if (level - whole as f32).abs() < 1e-3 {
            table[usize::from(whole)]
        } else if let Some(wide) = &wide {
            wide[usize::from((v * 65535. + 0.5) as u16)]
        } else {
            (srgb(v) * 255. + 0.5) as u8
        }
    };
    let mut out = Vec::with_capacity(count * 4);
    if values.len() == count * 4 {
        for &[r, g, b, a] in values.as_chunks::<4>().0 {
            let alpha = (a.clamp(0., 1.) * 255. + 0.5) as u8;
            out.extend([channel(r), channel(g), channel(b), alpha]);
        }
    } else {
        for &[r, g, b] in values.as_chunks::<3>().0 {
            out.extend([channel(r), channel(g), channel(b), 255]);
        }
    }
    out
}
#[derive(Clone)]
struct Mesh {
    name: String,
    positions: Vec<f32>,
    normals: Vec<f32>,
    uvs: Vec<f32>,
    cards: Vec<f32>,
    colors: Vec<u8>,
    indices: Vec<u32>,
    weights: skin::Weights,
    targets: morph::Targets,
    material: Option<usize>,
}
impl Mesh {
    fn bake(&mut self, m: &Matrix, what: &str) -> Result<()> {
        self.targets.bake(m, &self.normals);
        bake(
            m,
            &mut self.positions,
            &mut self.normals,
            &mut self.cards,
            &mut self.indices,
        );
        self.check_positions(what)
    }
    fn check_positions(&self, what: &str) -> Result<()> {
        if self
            .positions
            .iter()
            .map(|v| v.abs().to_bits())
            .max()
            .unwrap_or(0)
            <= 1e9f32.to_bits()
        {
            return Ok(());
        }
        for v in &self.positions {
            if !v.is_finite() {
                return Err(Malformed(format!("{what} positions are not finite")));
            }
            if v.abs() > 1e9 {
                return Err(LimitExceeded(format!("{what} positions are beyond ±1e+09")));
            }
        }
        Ok(())
    }
}
struct Builder<'a, 'b> {
    scene: &'b Scene,
    morphed: &'b [bool],
    room: usize,
    skeleton: &'b skin::Skeleton,
    store: Store<'a>,
    options: Options,
    vertices: usize,
    triangles: usize,
    materials: usize,
    mappings: Vec<(Option<Mapping>, bool)>,
}
impl Builder<'_, '_> {
    fn attribute(
        &mut self,
        attrs: &Object<'_>,
        key: &str,
        shape: &str,
        count: usize,
        what: &str,
    ) -> Result<Vec<f32>> {
        let Some(i) = attrs.optional(key, self.store.accessors().len(), what)? else {
            return Ok(Vec::new());
        };
        let a = self.store.accessors()[i];
        if a.count() != count {
            return Err(Malformed(format!(
                "{what} {key} count differs from POSITION"
            )));
        }
        if key.starts_with("TEXCOORD_")
            && (a.component == 5125 || a.component == 5126 && a.normalized)
        {
            return Err(Malformed(format!("{what} {key} component type is invalid")));
        }
        self.store.editable(i, &[shape], &format!("{what} {key}"))
    }
    fn primitive(
        &mut self,
        p: &Object<'_>,
        node_index: usize,
        mesh: &Object<'_>,
        mi: usize,
        copies: usize,
        what: &str,
    ) -> Result<Option<Mesh>> {
        let node = &self.scene.nodes[node_index];
        let mode = if p.contains_key("mode") {
            p.index("mode")
                .filter(|&m| m <= 6)
                .ok_or_else(|| Malformed(format!("{what} mode is invalid")))?
        } else {
            4
        };
        if mode < 4 {
            return Ok(None);
        }
        let attrs = p
            .object("attributes")
            .ok_or_else(|| Malformed(format!("{what} has no attributes")))?;
        let n = self.store.accessors().len();
        let pos = attrs.required("POSITION", n, what)?;
        let vc = self.store.accessors()[pos].count();
        if vc > self.vertices / copies {
            return Err(LimitExceeded(format!(
                "more than {} vertices",
                self.options.limits.vertices
            )));
        }
        let ix = p.optional("indices", n, what)?;
        let count = ix.map_or(vc, |i| self.store.accessors()[i].count());
        let tris = if mode == 4 {
            count / 3
        } else {
            count.saturating_sub(2)
        };
        if tris > self.triangles / copies {
            return Err(LimitExceeded(format!(
                "more than {} triangles",
                self.options.limits.triangles
            )));
        }
        self.vertices -= vc * copies;
        self.triangles -= tris * copies;
        self.store.draco(p, attrs, pos, ix, mode, what)?;
        let mut positions = self
            .store
            .editable(pos, &["VEC3"], &format!("{what} POSITION"))?;
        let mut normals = self.attribute(attrs, "NORMAL", "VEC3", vc, what)?;
        let material = p.optional("material", self.materials, what)?;
        let (mapping, optional) = material
            .map(|i| self.mappings[i].clone())
            .unwrap_or_default();
        let key = mapping.as_ref().map_or("TEXCOORD_0", |m| m.key.as_str());
        let result = (|| -> Result<Vec<f32>> {
            let mut uvs = self.attribute(attrs, key, "VEC2", vc, what)?;
            if uvs.is_empty() && mapping.is_some() {
                return Err(Malformed(format!("{what} is missing {key}")));
            }
            for uv in uvs.as_chunks_mut::<2>().0 {
                if let Some(m) = &mapping {
                    m.apply(uv, what)?
                } else {
                    uv[1] = 1. - uv[1]
                }
            }
            Ok(uvs)
        })();
        let uvs = if optional {
            result.unwrap_or_default()
        } else {
            result?
        };
        let cards = self.attribute(attrs, "_CARD", "VEC2", vc, what)?;
        let colors = if let Some(ci) = attrs
            .index("COLOR_0")
            .filter(|&i| i < n && self.store.accessors()[i].count() == vc)
        {
            let accessor = self.store.accessors()[ci];
            let kinds = &["VEC3", "VEC4"];
            let label = format!("{what} COLOR_0");
            if self.store.packed_float_view(ci).is_some() {
                self.store
                    .editable(ci, kinds, &label)
                    .map(|v| colors(&v, vc, false))
            } else {
                self.store
                    .floats(ci, kinds, &label)
                    .map(|v| colors(&v, vc, accessor.component == 5123 && accessor.normalized))
            }
            .unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut retained = morph::Targets::default();
        if let Some(raw) = p.get("targets") {
            let limit = self.options.morph_targets;
            let targets = raw
                .array()
                .filter(|a| a.len() <= limit)
                .ok_or_else(|| Malformed(format!("{what} morph targets are invalid")))?;
            let weights = if let Some(w) = &node.weights {
                w.clone()
            } else if let Some(v) = mesh.get("weights") {
                v.array()
                    .filter(|a| a.len() <= limit)
                    .and_then(|a| a.iter().map(scalar).collect())
                    .ok_or_else(|| Malformed(format!("mesh {mi} weights are invalid")))?
            } else {
                Vec::new()
            };
            for (k, (raw, &w)) in targets.iter().zip(&weights).enumerate() {
                if w == 0. {
                    continue;
                }
                let t = raw
                    .object()
                    .ok_or_else(|| Malformed(format!("{what} morph target is not an object")))?;
                for (key, dst) in [("POSITION", &mut positions), ("NORMAL", &mut normals)] {
                    if dst.is_empty() {
                        continue;
                    }
                    let label = format!("{what} target {k}");
                    if let Some(i) = t.optional(key, n, &label)? {
                        if self.store.accessors()[i].count() != vc {
                            return Err(Malformed(format!("{label} count differs from POSITION")));
                        }
                        let delta = self.store.floats(i, &["VEC3"], &format!("{label} {key}"))?;
                        for (v, d) in dst.iter_mut().zip(delta.iter()) {
                            *v += w * d
                        }
                    }
                }
            }
            if self.morphed[node_index] {
                retained.weights = weights;
            }
            for (key, values) in [("positions", &positions), ("normals", &normals)] {
                if values.iter().any(|v| !v.is_finite()) {
                    return Err(Malformed(format!("{what} morphed {key} are not finite")));
                }
            }
        }
        let indices = if let Some(i) = ix {
            if self.store.accessors()[i].element() != "SCALAR" {
                return Err(Malformed(format!("{what} indices are not scalars")));
            }
            let values = self
                .store
                .uints(i, &["SCALAR"], &format!("{what} indices"))?;
            if values.iter().any(|&v| v as usize >= vc) {
                return Err(Malformed(format!("{what} index is out of range")));
            }
            values
        } else {
            (0..vc as u32).collect()
        };
        let indices = triangles(indices, mode);
        if indices.is_empty() {
            return Ok(None);
        }
        let weights =
            self.skeleton
                .weights(node_index, self.scene, attrs, vc, &mut self.store, what)?;
        if self.morphed[node_index]
            && let Some(list) = p.get("targets").and_then(|v| v.array())
        {
            retained.keep(
                &mut self.store,
                list,
                [positions.len(), normals.len()],
                copies,
                &mut self.room,
                what,
            )?;
        }
        let mut mesh = Mesh {
            targets: retained,
            weights,
            name: node.name.clone(),
            positions,
            normals,
            uvs,
            cards,
            colors,
            indices,
            material,
        };
        if node.instances.is_none() {
            if mesh.weights.skinned {
                for v in &mut mesh.cards {
                    *v = v.clamp(-30., 30.)
                }
                mesh.check_positions(what)?
            } else {
                mesh.bake(&self.skeleton.bind(node_index, self.scene), what)?
            }
        }
        Ok(Some(mesh))
    }
}
impl Instances {
    fn transforms(&self, store: &mut Store<'_>, world: &Matrix) -> Result<Vec<Matrix>> {
        let t = self
            .translation
            .map(|i| store.floats(i, &["VEC3"], "instance TRANSLATION"))
            .transpose()?;
        let q = self
            .rotation
            .map(|i| store.floats(i, &["VEC4"], "instance ROTATION"))
            .transpose()?;
        let s = self
            .scale
            .map(|i| store.floats(i, &["VEC3"], "instance SCALE"))
            .transpose()?;
        let mut out = Vec::with_capacity(self.count);
        for i in 0..self.count {
            let t = t.as_ref().map_or([0.; 3], |v| v.as_chunks::<3>().0[i]);
            let s = s.as_ref().map_or([1.; 3], |v| v.as_chunks::<3>().0[i]);
            let r = if let Some(v) = &q {
                let r = v.as_chunks::<4>().0[i];
                let len = length4(r);
                if (len - 1.).abs() > 0.01 {
                    return Err(Malformed(format!(
                        "instance {i} rotation is not a unit quaternion"
                    )));
                }
                r.map(|n| n / len)
            } else {
                IDENTITY[3]
            };
            let m = product(world, &tqs(t, r, s));
            if !finite(&m) {
                return Err(Malformed(format!("instance {i} transform is not finite")));
            }
            out.push(m);
        }
        Ok(out)
    }
}

fn size_error() -> Error {
    LimitExceeded("model exceeds the payload limits".into())
}
fn word(bytes: &mut Vec<u8>, n: u32) {
    bytes.extend(n.to_le_bytes())
}
fn name(bytes: &mut Vec<u8>, text: &str) {
    word(bytes, text.len() as u32);
    bytes.extend(text.as_bytes());
}
fn floats(bytes: &mut Vec<u8>, values: &[f32]) {
    bytes.extend(values.iter().flat_map(|v| v.to_le_bytes()))
}
pub enum Block {
    F32(Vec<f32>),
    U32(Vec<u32>),
    U16(Vec<u16>),
    U8(Vec<u8>),
}

struct Parts {
    bytes: usize,
    is_apart: bool,
}

impl Parts {
    fn floats(&mut self, out: &mut Vec<u8>, values: &[f32]) {
        if self.is_apart {
            self.bytes += size_of_val(values);
        } else {
            floats(out, values)
        }
    }

    fn indices(&mut self, out: &mut Vec<u8>, values: &[u32]) {
        if self.is_apart {
            self.bytes += size_of_val(values);
        } else {
            out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        }
    }

    fn joints(&mut self, out: &mut Vec<u8>, values: &[u16]) {
        if self.is_apart {
            self.bytes += size_of_val(values);
        } else {
            out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        }
    }

    fn colors(&mut self, out: &mut Vec<u8>, values: &[u8]) {
        if self.is_apart {
            self.bytes += values.len();
        } else {
            out.extend_from_slice(values);
        }
    }
}

fn taken(
    meshes: &mut [Mesh],
    clips: &mut [animation::Clip],
    morphs: &mut [morph::MorphClip],
) -> Vec<Block> {
    fn floats(blocks: &mut Vec<Block>, values: Vec<f32>) {
        if !values.is_empty() {
            blocks.push(Block::F32(values));
        }
    }
    let mut blocks = Vec::new();
    for m in meshes {
        floats(&mut blocks, std::mem::take(&mut m.positions));
        floats(&mut blocks, std::mem::take(&mut m.normals));
        floats(&mut blocks, std::mem::take(&mut m.uvs));
        if !m.weights.joints.is_empty() {
            blocks.push(Block::U16(std::mem::take(&mut m.weights.joints)));
        }
        floats(&mut blocks, std::mem::take(&mut m.weights.values));
        floats(&mut blocks, std::mem::take(&mut m.cards));
        if !m.colors.is_empty() {
            blocks.push(Block::U8(std::mem::take(&mut m.colors)));
        }
        if !m.targets.deltas.is_empty() {
            floats(&mut blocks, std::mem::take(&mut m.targets.weights));
            for [p, n] in std::mem::take(&mut m.targets.deltas) {
                floats(&mut blocks, p);
                floats(&mut blocks, n);
            }
        }
        if !m.indices.is_empty() {
            blocks.push(Block::U32(std::mem::take(&mut m.indices)));
        }
    }
    for clip in clips {
        for (_, t) in &mut clip.tracks {
            floats(&mut blocks, t.times.to_vec());
            if let Some(track) = std::sync::Arc::get_mut(t) {
                for v in &mut track.values {
                    floats(&mut blocks, std::mem::take(v));
                }
            } else {
                for v in &t.values {
                    floats(&mut blocks, v.clone());
                }
            }
        }
    }
    for clip in morphs {
        for (_, track) in &mut clip.tracks {
            floats(&mut blocks, track.times.to_vec());
            if let Some(inner) = std::sync::Arc::get_mut(track) {
                floats(&mut blocks, std::mem::take(&mut inner.weights));
            } else {
                floats(&mut blocks, track.weights.clone());
            }
        }
    }
    blocks
}

fn encode(
    materials: &[Material],
    meshes: &[Mesh],
    textures: &[image::Image],
    scene: &Scene,
    skeleton: &skin::Skeleton,
    clips: &[animation::Clip],
    morphs: &[morph::MorphClip],
    limits: Limits,
    is_apart: bool,
) -> Result<Vec<u8>> {
    let mut parts = Parts { bytes: 0, is_apart };
    let has_targets = meshes.iter().any(|m| !m.targets.deltas.is_empty());
    let extended = has_targets
        || materials
            .iter()
            .any(|m| m.surface != Surface::default() || m.normal >= 0 || m.finish >= 0)
        || meshes.iter().any(|m| !m.colors.is_empty());
    let version = if extended { 3 } else { 2 };
    let mut out = Vec::new();
    for n in [
        0x334d4754,
        version,
        materials.len() as u32,
        textures.len() as u32,
        meshes.len() as u32,
        skeleton.joints.len() as u32,
        clips.len() as u32,
        0,
    ] {
        word(&mut out, n)
    }
    for m in materials {
        floats(&mut out, &m.color);
        floats(&mut out, &[m.metal, m.rough]);
        word(&mut out, m.texture as u32);
        word(&mut out, m.lighting);
        let surface = m.surface;
        let extra = surface != Surface::default();
        word(
            &mut out,
            u32::from(m.double_sided)
                | (u32::from(!m.name.is_empty()) << 1)
                | (u32::from(extra) << 2)
                | (u32::from(m.normal >= 0) << 8)
                | (u32::from(m.finish >= 0) << 9),
        );
        if !m.name.is_empty() {
            name(&mut out, &m.name)
        }
        if extra {
            word(&mut out, surface.coverage);
            word(&mut out, surface.cutoff.to_bits());
            word(&mut out, surface.wrap);
            floats(&mut out, &surface.emission);
            word(&mut out, surface.emission_texture as u32);
            word(&mut out, surface.emission_wrap)
        }
        if m.normal >= 0 {
            word(&mut out, m.normal as u32);
            word(&mut out, m.scale.to_bits())
        }
        if m.finish >= 0 {
            word(&mut out, m.finish as u32)
        }
    }
    let mut apart = 0;
    for image in textures {
        if is_apart {
            let side = 1..=limits.texture_dimension;
            if !side.contains(&image.width) || !side.contains(&image.height) {
                return Err(size_error());
            }
            apart += image.pixels.len();
            for n in [1, 1, 0] {
                word(&mut out, n)
            }
        } else {
            word(&mut out, image.width as u32);
            word(&mut out, image.height as u32);
            out.extend_from_slice(&image.pixels);
        }
    }
    if apart > limits.texture_bytes {
        return Err(size_error());
    }
    for m in meshes {
        let flags = u32::from(!m.normals.is_empty())
            | (u32::from(!m.uvs.is_empty()) << 1)
            | (u32::from(!m.weights.joints.is_empty()) << 2)
            | (u32::from(!m.name.is_empty()) << 3)
            | (u32::from(!m.cards.is_empty()) << 4)
            | (u32::from(!m.colors.is_empty()) << 5)
            | (u32::from(!m.targets.deltas.is_empty()) << 6);
        word(&mut out, (m.positions.len() / 3) as u32);
        word(&mut out, (m.indices.len() / 3) as u32);
        word(&mut out, flags);
        word(&mut out, m.material.map_or(u32::MAX, |n| n as u32));
        if !m.name.is_empty() {
            name(&mut out, &m.name)
        }
        let mut remaining = limits
            .payload_bytes
            .checked_sub(out.len() + apart + parts.bytes)
            .ok_or_else(size_error)?;
        for count in [
            m.positions.len(),
            m.normals.len(),
            m.uvs.len(),
            m.cards.len(),
            m.indices.len(),
            m.weights.joints.len() / 2,
            m.weights.values.len(),
        ] {
            remaining = remaining
                .checked_sub(count.checked_mul(4).ok_or_else(size_error)?)
                .ok_or_else(size_error)?;
        }
        if m.colors.len() > remaining {
            return Err(size_error());
        }
        if !is_apart {
            out.try_reserve(limits.payload_bytes - remaining + m.colors.len() - out.len())
                .map_err(|_| size_error())?;
        }
        for v in [&m.positions, &m.normals, &m.uvs] {
            parts.floats(&mut out, v)
        }
        parts.joints(&mut out, &m.weights.joints);
        parts.floats(&mut out, &m.weights.values);
        parts.floats(&mut out, &m.cards);
        parts.colors(&mut out, &m.colors);
        if !m.targets.deltas.is_empty() {
            word(&mut out, m.targets.deltas.len() as u32);
            parts.floats(&mut out, &m.targets.weights);
            for [p, n] in &m.targets.deltas {
                word(
                    &mut out,
                    u32::from(!p.is_empty()) | u32::from(!n.is_empty()) << 1,
                );
                parts.floats(&mut out, p);
                parts.floats(&mut out, n);
                if out.len() + apart + parts.bytes > limits.payload_bytes {
                    return Err(size_error());
                }
            }
        }
        parts.indices(&mut out, &m.indices);
    }
    for j in &skeleton.joints {
        let n = &scene.nodes[j.node];
        name(&mut out, &j.name);
        word(&mut out, j.parent.map_or(u32::MAX, |i| i as u32));
        floats(&mut out, &n.translation);
        floats(&mut out, &n.rotation);
        floats(&mut out, &n.scale);
        floats(&mut out, j.inverse.as_flattened());
    }
    for clip in clips {
        name(&mut out, &clip.name);
        word(&mut out, clip.duration.to_bits());
        word(&mut out, clip.tracks.len() as u32);
        word(&mut out, 0);
        for (j, t) in &clip.tracks {
            word(&mut out, *j as u32);
            word(&mut out, t.times.len() as u32);
            let mut flags = 0;
            for (i, v) in t.values.iter().enumerate() {
                if !v.is_empty() {
                    flags |= 1 << i
                }
            }
            word(&mut out, flags);
            parts.floats(&mut out, &t.times);
            for v in &t.values {
                parts.floats(&mut out, v)
            }
        }
    }
    if has_targets {
        word(&mut out, morphs.len() as u32);
        for clip in morphs {
            name(&mut out, &clip.name);
            word(&mut out, clip.duration.to_bits());
            word(&mut out, clip.tracks.len() as u32);
            for (mesh, track) in &clip.tracks {
                word(&mut out, *mesh as u32);
                word(&mut out, track.times.len() as u32);
                parts.floats(&mut out, &track.times);
                parts.floats(&mut out, &track.weights);
                if out.len() + apart + parts.bytes > limits.payload_bytes {
                    return Err(size_error());
                }
            }
        }
    }
    if out.len() + apart + parts.bytes > limits.payload_bytes {
        return Err(size_error());
    }
    Ok(out)
}
pub fn encoded_payload(
    data: &[u8],
    options: Options,
    resolve: Option<&Resolver<'_>>,
) -> Result<Vec<u8>> {
    build_payload(data, options, resolve.map(ResourceSource::Local), false).map(|(out, ..)| out)
}

pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

pub fn payload_with_pictures_apart(
    data: &[u8],
    options: Options,
    resolve: Option<&Resolver<'_>>,
) -> Result<(Vec<u8>, Vec<Picture>, Vec<Block>)> {
    build_payload(data, options, resolve.map(ResourceSource::Local), true)
}

pub fn encoded_payload_with_budget(
    data: &[u8],
    options: Options,
    resolve: &BoundedResolver<'_>,
) -> Result<Vec<u8>> {
    build_payload(data, options, Some(ResourceSource::Bounded(resolve)), false).map(|(out, ..)| out)
}

fn build_payload(
    data: &[u8],
    options: Options,
    resolve: Option<ResourceSource<'_>>,
    is_apart: bool,
) -> Result<(Vec<u8>, Vec<Picture>, Vec<Block>)> {
    let Container { root, bin } = container(data, options)?;
    let mut store = Store::new(&root, bin, options, resolve)?;
    let scene = Scene::new(&root, &mut store, options)?;
    let limits = options.limits;
    let animations = animation::Animations::new(&root, scene.nodes.len(), &store, options)?;
    let mesh_list = root.list("meshes", limits.meshes.saturating_mul(4).max(1))?;
    let skeleton = skin::Skeleton::new(&scene, &mesh_list, &animations.animated, limits)?;
    let mut bindings = morph::Bindings::default();
    let material_list = root.list("materials", limits.materials)?;
    let mut textures = Textures::new(&root, options)?;
    let mut materials = material_list
        .iter()
        .enumerate()
        .map(|(i, m)| material(m, i, options, &mut textures, &store, resolve))
        .collect::<Result<Vec<_>>>()?;
    let paintings = textures.decoded.len();
    for (i, (m, &o)) in materials.iter_mut().zip(&material_list).enumerate() {
        emission(m, o, i, &mut textures, &store, resolve)
    }
    for (i, (m, &o)) in materials.iter_mut().zip(&material_list).enumerate() {
        maps(m, o, i, &mut textures, &store, resolve)?
    }
    let mut builder = Builder {
        scene: &scene,
        morphed: &animations.morphed,
        room: options.morph_bytes,
        skeleton: &skeleton,
        mappings: materials
            .iter()
            .map(|m| (m.mapping.clone(), m.optional_uv))
            .collect(),
        store,
        options,
        vertices: limits.vertices,
        triangles: limits.triangles,
        materials: materials.len(),
    };
    let mut meshes = Vec::new();
    let mut default_material = None;
    for hidden in [false, true] {
        if !meshes.is_empty() {
            break;
        }
        for &i in &scene.order {
            let node = &scene.nodes[i];
            if !node.active || node.hidden != hidden {
                continue;
            }
            let Some(mi) = node.mesh else { continue };
            let mesh = mesh_list[mi];
            let primitives = mesh.list("primitives", limits.meshes)?;
            let copies = node.instances.as_ref().map_or(1, |v| v.count);
            let mut transforms = None;
            for (pi, p) in primitives.iter().enumerate() {
                let what = format!("mesh {mi} primitive {pi}");
                let Some(mut m) = builder.primitive(p, i, mesh, mi, copies, &what)? else {
                    continue;
                };
                if copies > limits.meshes - meshes.len() {
                    return Err(LimitExceeded(format!(
                        "more than {} primitives",
                        limits.meshes
                    )));
                }
                if m.material.is_none() {
                    m.material = Some(*default_material.get_or_insert_with(|| {
                        let i = materials.len();
                        materials.push(Material::default());
                        i
                    }));
                }
                if let Some(instances) = &node.instances {
                    if transforms.is_none() {
                        transforms = Some(
                            instances.transforms(&mut builder.store, &skeleton.bind(i, &scene))?,
                        )
                    }
                    for t in transforms.iter().flatten() {
                        let mut copy = m.clone();
                        copy.bake(t, &what)?;
                        bindings.bind(i, copy.targets.deltas.len(), meshes.len(), &what)?;
                        meshes.push(copy);
                    }
                } else {
                    bindings.bind(i, m.targets.deltas.len(), meshes.len(), &what)?;
                    meshes.push(m)
                }
            }
        }
    }
    if meshes.is_empty() {
        return Err(Malformed("model has no triangle meshes".into()));
    }
    let mut clips = animations.clips(&mut builder.store, &skeleton, limits)?;
    let mut morphs = bindings.clips(
        &animations,
        &clips,
        &mut builder.store,
        limits,
        &mut builder.room,
    )?;
    let pack = |materials: &[Material], meshes: &[Mesh], textures: &[image::Image]| {
        encode(
            materials, meshes, textures, &scene, &skeleton, &clips, &morphs, limits, is_apart,
        )
    };
    let out = match pack(&materials, &meshes, &textures.decoded) {
        Ok(bytes) => bytes,
        Err(_) => {
            for (m, &o) in materials.iter_mut().zip(&material_list) {
                if m.finish >= paintings as i32 {
                    average(m, o, &mut textures, &builder.store, resolve)?;
                    m.finish = -1
                }
                if m.normal >= paintings as i32 {
                    m.normal = -1
                }
                if m.surface.emission_texture >= paintings as i32 {
                    m.surface.emission_texture = -1;
                    m.surface.emission = [0.; 3];
                    m.surface.emission_wrap = 0;
                }
            }
            for mesh in &mut meshes {
                mesh.colors.clear()
            }
            textures.decoded.truncate(paintings);
            pack(&materials, &meshes, &textures.decoded)?
        }
    };
    let invalid = || Malformed("model does not form a valid payload".into());
    if materials.len() > limits.materials
        || textures.decoded.len() > limits.textures
        || meshes.len() > limits.meshes
    {
        return Err(size_error());
    }
    if skeleton
        .joints
        .iter()
        .any(|j| j.name.len() > limits.name_bytes)
        || clips.iter().any(|c| c.name.len() > limits.name_bytes)
        || morphs.iter().any(|c| c.name.len() > limits.name_bytes)
    {
        return Err(invalid());
    }
    use loom_model_payload::Error as ModelError;
    if !is_apart {
        loom_model_payload::decode(&out, limits).map_err(|e| match e {
            ModelError::LimitExceeded => size_error(),
            ModelError::Empty => Malformed("model has no triangle meshes".into()),
            ModelError::Malformed => invalid(),
        })?;
    }
    let blocks = if is_apart {
        taken(&mut meshes, &mut clips, &mut morphs)
    } else {
        Vec::new()
    };
    let pictures = if is_apart {
        textures
            .decoded
            .into_iter()
            .map(|image| Picture {
                width: image.width,
                height: image.height,
                pixels: image.pixels,
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok((out, pictures, blocks))
}
