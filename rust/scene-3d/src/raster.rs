use super::{Id, Snapshot, Surface, Trust};
use loom_raster_3d::{self as raster, Mesh};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Resource {
    Geometry(u32),
    Model(u32),
}
pub(crate) struct Picture {
    pub scene: raster::Scene,
    meshes: HashMap<Resource, Vec<raster::Instance>>,
    trust: Trust,
    pub(crate) slots: Vec<usize>,
    pub(crate) order: Vec<u64>,
    ranks: Vec<usize>,
    textures: HashMap<String, raster::Texture>,
    pub(crate) gloss: std::collections::BTreeMap<u64, super::document::gloss::Material>,
    pub(crate) changed_material: Vec<u64>,
    bindings: Vec<Option<Resource>>,
    users: HashMap<Resource, Vec<usize>>,
    reload: Vec<Resource>,
    dirty_slots: Vec<usize>,
}
impl Trust {
    pub fn detail_limits(self) -> raster::DetailLimits {
        match self {
            Trust::User => raster::DetailLimits::USER,
            Trust::App => raster::DetailLimits::APP,
            Trust::Untrusted => raster::DetailLimits::UNTRUSTED,
        }
    }
}

impl Picture {
    pub fn new(trust: Trust) -> Self {
        let mut scene = raster::Scene::default();
        scene.view.triangles = trust.limits().triangles;
        scene.detail.limits = trust.detail_limits();
        Self {
            scene,
            meshes: HashMap::new(),
            trust,
            slots: Vec::new(),
            order: Vec::new(),
            ranks: Vec::new(),
            textures: HashMap::new(),
            gloss: Default::default(),
            changed_material: Vec::new(),
            bindings: Vec::new(),
            users: HashMap::new(),
            reload: Vec::new(),
            dirty_slots: Vec::new(),
        }
    }
    pub fn mesh(&mut self, id: u32, value: Option<&Mesh>) -> bool {
        let one = value.map(|mesh| {
            vec![raster::Instance {
                mesh: mesh.clone(),
                color: u32::MAX,
                transform: super::IDENTITY,
                surface: raster::Surface::new(1, 128, 0),
            }]
        });
        self.replace(Resource::Geometry(id), one);
        true
    }
    fn replace(&mut self, id: Resource, parts: Option<Vec<raster::Instance>>) {
        if let Some(parts) = parts {
            self.meshes.insert(id, parts);
        } else {
            self.meshes.remove(&id);
        }
        if self.users.contains_key(&id) && !self.reload.contains(&id) {
            self.reload.push(id);
        }
    }
    pub fn model(&mut self, id: u32, asset: Option<&super::ModelResource>) {
        self.replace(Resource::Model(id), asset.map(|r| r.parts.clone()));
    }
    pub(crate) fn pose(&mut self, slot: usize, asset: &super::ModelResource, skin: &std::sync::Arc<[super::Matrix]>) {
        let rank = self.rank(slot);
        let start = self.slots.partition_point(|&i| self.rank(i) < rank);
        for ((&owner, item), &weighted) in self.slots[start..].iter()
            .zip(&mut self.scene.instances[start..]).zip(&asset.weighted) {
            if owner != slot { break; }
            if weighted && let Ok(mesh) = item.mesh.posed(skin.clone()) {
                item.mesh = mesh;
            }
        }
    }
    pub fn animating_sprites(&self, snapshot: &Snapshot<'_>) -> bool {
        snapshot
            .emitters()
            .any(|(_, e)| e.active() && self.textures.contains_key(&e.spec().image))
    }
    pub fn texture(&mut self, name: &str, texture: Option<&raster::Texture>) {
        if self.trust != Trust::App {
            return;
        }
        for (&key, material) in &self.gloss {
            if material.names().any(|asset| asset == name) {
                self.changed_material.push(key);
            }
        }
        if let Some(t) = texture {
            self.textures.insert(name.to_owned(), t.clone());
        } else {
            self.textures.remove(name);
        }
    }
    fn bind(&mut self, slot: usize, mesh: Option<Resource>) {
        let old = self.bindings.get(slot).copied().flatten();
        if old == mesh {
            return;
        }
        if let Some(id) = old {
            if let Some(users) = self.users.get_mut(&id) {
                if let Some(i) = users.iter().position(|&i| i == slot) {
                    users.swap_remove(i);
                }
                if users.is_empty() {
                    self.users.remove(&id);
                }
            }
        }
        if let Some(id) = mesh {
            self.users.entry(id).or_default().push(slot);
        }
        if self.bindings.len() <= slot {
            self.bindings.resize(slot + 1, None);
        }
        self.bindings[slot] = mesh;
    }
    fn rank(&self, slot: usize) -> (usize, usize) {
        (self.ranks.get(slot).copied().unwrap_or(usize::MAX), slot)
    }

    fn sync_order(&mut self, snapshot: &Snapshot<'_>) {
        if self.order.is_empty() {
            return;
        }
        self.ranks.fill(usize::MAX);
        for (rank, key) in self.order.drain(..).enumerate() {
            if let Some(id) = snapshot.authored(key) {
                let slot = id.index as usize;
                if self.ranks.len() <= slot {
                    self.ranks.resize(slot + 1, usize::MAX);
                }
                self.ranks[slot] = rank;
            }
        }
        if !self.slots.is_sorted_by_key(|&i| self.rank(i)) {
            self.slots.dedup();
            self.slots.sort_unstable_by_key(|&i| (self.ranks.get(i).copied().unwrap_or(usize::MAX), i));
            self.dirty_slots.append(&mut self.slots);
            self.scene.instances.clear();
        }
    }

    pub(crate) fn update_slot(
        &mut self,
        slot: usize,
        node: Option<(Id, &super::Placed)>,
        snapshot: &Snapshot<'_>,
    ) {
        let rank = self.rank(slot);
        let start = self.slots.partition_point(|&i| self.rank(i) < rank);
        let end = start + self.slots[start..].partition_point(|i| *i == slot);
        let placed = node.filter(|(_, p)| p.shown && p.bounds.is_some());
        let surface = placed.and_then(|(id, _)| snapshot.surface(id));
        let binding = self.bindings.get(slot).copied().flatten();
        let material = placed.filter(|_| self.scene.view.linear && !self.gloss.is_empty())
            .and_then(|(id, _)| self.gloss.get(&snapshot.key(id)?));
        let gloss = material.and_then(|spec| spec.bind(&self.textures));
        let templates = placed.filter(|_| material.is_none() || gloss.is_some())
            .and_then(|_| binding.and_then(|r| self.meshes.get(&r)))
            .map_or(&[][..], Vec::as_slice);
        let transform = placed.map_or(super::IDENTITY, |(_, p)| p.instance);
        let instances = templates.iter().map(|part| {
            let mut v = part.clone();
            v.transform = transform;
            if let Some(Surface {
                casts,
                receives,
                material,
                roughness,
                metalness,
                color,
                ..
            }) = surface
            {
                v.color = color;
                v.surface = raster::Surface::new(material as u8, roughness, metalness);
                v.surface.casts = casts;
                v.surface.receives = receives;
                v.surface.linear = gloss.clone();
            }
            v
        });
        self.scene.instances.splice(start..end, instances);
        if end - start != templates.len() {
            self.slots
                .splice(start..end, std::iter::repeat_n(slot, templates.len()));
        }
    }
    pub fn sync(&mut self, snapshot: &Snapshot<'_>) {
        self.scene.detail.emitters.clear();
        let mut instances = Vec::new();
        for (_, emitter) in snapshot.emitters() {
            let spec = emitter.spec();
            let Some(texture) = self.textures.get(&spec.image) else {
                continue;
            };
            emitter.instances_into(&mut instances);
            self.scene.detail.emitters.reserve(instances.len());
            for &i in &instances {
                self.scene.detail.emitters.push(raster::Emitter {
                    sprite: texture.clone(),
                    place: i.place,
                    motion: i.motion,
                    color: i.color,
                    extra: i.extra,
                    facing: spec.facing,
                    additive: spec.additive,
                });
            }
        }
        self.dirty_slots.clear();
        self.sync_order(snapshot);
        for mesh in self.reload.drain(..) {
            if let Some(users) = self.users.get(&mesh) {
                self.dirty_slots.extend_from_slice(users);
            }
        }
        for key in self.changed_material.drain(..) {
            if let Some(id) = snapshot.authored(key) {
                self.dirty_slots.push(id.index as usize);
            }
        }
        for id in snapshot.removed {
            let i = id.index as usize;
            self.bind(i, None);
            self.update_slot(i, None, snapshot);
        }
        for &i in snapshot.changed {
            let node = snapshot.at(i);
            self.bind(
                i,
                node.and_then(|(id, _)| {
                    snapshot
                        .model(id)
                        .map(Resource::Model)
                        .or_else(|| snapshot.surface(id).map(|s| Resource::Geometry(s.mesh)))
                }),
            );
            self.update_slot(i, node, snapshot);
        }
        for j in 0..self.dirty_slots.len() {
            let i = self.dirty_slots[j];
            self.update_slot(i, snapshot.at(i), snapshot);
        }
    }
}

pub(crate) fn unpack_normal(packed: u32) -> [f32; 3] {
    let [x, y, z, _] = packed.to_le_bytes();
    [x, y, z].map(|n| (n as i8) as f32 / 127.)
}

pub fn generated_mesh(
    source: loom_terrain_particles::Mesh,
    trust: Trust,
) -> Result<Mesh, raster::Error> {
    let limit = trust.limits().triangles * 3;
    if source.vertices.len() > limit || source.indices.len() > limit {
        return Err(raster::Error::Limit);
    }
    let vertices = source
        .vertices
        .into_iter()
        .map(|v| raster::Vertex {
            position: v.position,
            normal: unpack_normal(v.normal),
            color: v.color,
            uv: [v.position[0] + 0.5, 0.5 - v.position[2]],
        })
        .collect();
    Mesh::new(vertices, source.indices)
}

impl super::Submesh<'_> {
    pub fn into_raster_mesh(self, trust: Trust) -> Result<Mesh, raster::Error> {
        let count = self.positions.len();
        let limits = trust.payload_limits();
        if count > limits.vertices || self.indices.len() > limits.triangles * 3 {
            return Err(raster::Error::Limit);
        }
        if self.normals.len() != count {
            return Err(raster::Error::InvalidMesh);
        }
        let colored = self.colors.len() == count * 4;
        let textured = self.uv.len() == count;
        let skinned = self.weights.len() == count && self.joints.len() == count * 4;
        let mut bindings = Vec::with_capacity(count);
        let mut vertices = Vec::with_capacity(count);
        for (i, (position, normal)) in self.positions.into_iter().zip(self.normals).enumerate() {
            let packed = self.cards.get(i).copied().unwrap_or(0);
            bindings.push(raster::Binding {
                joints: if skinned {
                    std::array::from_fn(|k| u16::from_le_bytes(self.joints[i * 4 + k]))
                } else {
                    [0; 4]
                },
                weights: if skinned {
                    self.weights[i]
                } else {
                    [1., 0., 0., 0.]
                },
                card: [packed as i16, (packed >> 16) as i16],
            });
            vertices.push(raster::Vertex {
                position,
                normal,
                color: if colored {
                    u32::from_le_bytes(std::array::from_fn(|k| self.colors[i * 4 + k]))
                } else {
                    u32::MAX
                },
                uv: if textured { self.uv[i] } else { [0.; 2] },
            });
        }
        Mesh::model(vertices, self.indices, bindings)
    }
}

impl super::ModelAsset<'_> {
    pub(crate) fn into_instances(
        self,
        trust: Trust,
    ) -> Result<Vec<raster::Instance>, raster::Error> {
        let limits = trust.payload_limits();
        if self.textures.len() > limits.textures
            || self.meshes.len() > limits.meshes
            || self.materials.len() > limits.materials
        {
            return Err(raster::Error::Limit);
        }
        let mut bytes = 0usize;
        let mut textures = Vec::with_capacity(self.textures.len());
        for (w, h, rgba) in self.textures {
            bytes = bytes.saturating_add(rgba.len());
            if bytes > limits.texture_bytes || w.max(h) > limits.texture_dimension {
                return Err(raster::Error::Limit);
            }
            if w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(rgba.len()) {
                return Err(raster::Error::InvalidTexture);
            }
            textures.push(raster::Texture::new(w, h, rgba.to_vec())?);
        }
        let texture = |i: i32| {
            usize::try_from(i)
                .ok()
                .and_then(|i| textures.get(i))
                .cloned()
        };
        let wrap = |code: u32| {
            let mode = |v| match v {
                1 => raster::WrapMode::Clamp,
                2 => raster::WrapMode::Mirror,
                _ => raster::WrapMode::Repeat,
            };
            raster::Wrap {
                u: mode(code & 3),
                v: mode(code >> 2),
            }
        };
        let mut result = Vec::with_capacity(self.meshes.len());
        for sub in self.meshes {
            if sub.indices.is_empty() {
                continue;
            }
            let m = usize::try_from(sub.material)
                .ok()
                .and_then(|i| self.materials.get(i));
            let mut surface = m.map_or_else(
                || raster::Surface::new(2, 128, 0),
                |m| raster::Surface::new(m.kind as u8, m.roughness, m.metalness),
            );
            surface.culls = sub.cards.is_empty() && !m.is_some_and(|m| m.double_sided);
            if let Some(m) = m {
                surface.flips_back = m.double_sided;
                surface.texture = texture(m.texture);
                if let Some((index, scale)) = m.normal.filter(|(_, s)| *s != 0.) {
                    surface.normal_map = textures.get(index as usize).cloned();
                    surface.normal_scale = scale;
                }
                surface.finish_map = m.finish.and_then(|i| textures.get(i as usize)).cloned();
                surface.wrap = wrap(m.surface.wrap);
                surface.emission = m.surface.emission;
                surface.emission_texture = texture(m.surface.emission_texture);
                surface.emission_wrap = wrap(m.surface.emission_wrap);
                surface.coverage = match m.surface.coverage {
                    1 => raster::Coverage::Mask(m.surface.cutoff),
                    2 => raster::Coverage::Blend,
                    _ => raster::Coverage::Opaque,
                };
            }
            result.push(raster::Instance {
                mesh: sub.into_raster_mesh(trust)?,
                transform: super::IDENTITY,
                color: m.map_or(u32::MAX, |m| m.packed),
                surface,
            });
        }
        Ok(result)
    }
}
