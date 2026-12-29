mod ascii;
pub use ascii::AsciiStyle;
pub(super) use ascii::AsciiNode;
mod deformed_mesh;
mod geometry;
pub(crate) mod gloss;
pub(crate) mod glyphs;
mod rigid;
pub(crate) mod soft_scene;
pub(crate) mod material;
mod navigation;
pub(crate) mod particles;
pub(crate) mod shaders;
mod terrain;
use super::*;
use loom_runtime::layout::style::key;
use loom_runtime::model::Value;
use loom_runtime::page::Snapshot as PageSnapshot;
use loom_runtime::session::{EvaluatedProperty, Instance, Session};
use loom_runtime::values::Values;
use loom_terrain_particles::{Mesh, primitives::Primitive};
pub use navigation::GameAnswer;
use std::collections::HashMap;

impl EmitterSpec {
    pub fn from_value(values: Values<'_>, value: Value) -> Self {
        Record::new(values, value).emitter()
    }
}

#[derive(Clone, Copy)]
struct Record<'a> {
    values: Values<'a>,
    fields: (&'a [loom_runtime::model::StringId], &'a [Value]),
}
impl<'a> Record<'a> {
    fn new(values: Values<'a>, value: Value) -> Self {
        let fields = match value {
            Value::Record(id) => values.record(id).ok(),
            _ => None,
        };
        Self {
            values,
            fields: fields.unwrap_or((&[], &[])),
        }
    }
    fn get(self, name: &str) -> Option<Value> {
        self.fields
            .0
            .iter()
            .position(|k| self.values.string(*k) == Ok(name))
            .and_then(|i| self.fields.1.get(i).copied())
    }
    fn text(self, name: &str) -> Option<&'a str> {
        if let Value::String(id) = self.get(name)? {
            self.values.string(id).ok()
        } else {
            None
        }
    }
    fn list(self, name: &str) -> Option<&'a [Value]> {
        if let Value::List(range) = self.get(name)? {
            self.values.list(range).ok()
        } else {
            None
        }
    }
    fn number(self, value: Option<Value>, fallback: f32) -> f32 {
        value
            .and_then(|v| self.values.double(v))
            .map_or(fallback, |d| scalar(d, fallback))
    }
    fn float(self, name: &str, fallback: f32) -> f32 {
        self.number(self.get(name), fallback)
    }
    fn boolean(self, name: &str, fallback: bool) -> bool {
        self.get(name)
            .and_then(|v| self.values.truth(v).ok())
            .unwrap_or(fallback)
    }
    fn vector(self, name: &str, fallback: V) -> V {
        self.get(name)
            .map_or(fallback, |v| self.vector_value(v, fallback))
    }
    fn camera_vector(self, value: Value) -> Option<V> {
        let Value::List(range) = value else { return None };
        let [x, y, z] = self.values.list(range).ok()? else { return None };
        let point = [x, y, z].map(|&v| self.number(Some(v), f32::NAN));
        point.iter().all(|v| v.is_finite()).then_some(point)
    }
    fn vector_value(self, value: Value, fallback: V) -> V {
        if let Some(n) = self.values.double(value).filter(|v| v.is_finite()) {
            return [scalar(n, 0.); 3];
        }
        let list = if let Value::List(r) = value {
            self.values.list(r).ok()
        } else {
            None
        };
        list.filter(|l| l.len() >= 3).map_or(fallback, |l| {
            std::array::from_fn(|i| self.number(Some(l[i]), fallback[i]))
        })
    }
    fn range(self, name: &str, fallback: [f32; 2]) -> [f32; 2] {
        if let Some(l) = self.list(name).filter(|l| l.len() >= 2) {
            return std::array::from_fn(|i| self.number(Some(l[i]), fallback[i]));
        }
        self.get(name)
            .and_then(|v| self.values.double(v))
            .filter(|n| n.is_finite())
            .map_or(fallback, |n| [scalar(n, 0.); 2])
    }
    fn curve(self, name: &str, values: impl Fn(Value) -> Option<V4>) -> Option<Keys> {
        let mut keys = Vec::new();
        for v in self.list(name)?.iter().take(16) {
            if let Value::List(pair) = v {
                if let Ok([t, value]) = self.values.list(*pair) {
                    if let Some(value) = values(*value) {
                        keys.push((self.number(Some(*t), 0.), value));
                    }
                }
            }
        }
        Keys::new(&keys)
    }
    fn emitter(self) -> EmitterSpec {
        let mut spec = EmitterSpec::default();
        if let Some(image) = self.text("image") {
            spec.image = image.chars().take(200).collect();
        }
        if let Some(l) = self.list("frames").filter(|l| l.len() == 2) {
            spec.frames = std::array::from_fn(|i| self.number(Some(l[i]), 1.).clamp(1., 64.) as i32)
        }
        spec.fps = self.float("fps", 0.);
        spec.rate = self.float("rate", 10.);
        spec.life = self.range("life", spec.life);
        spec.velocity = self.range("velocity", spec.velocity);
        spec.direction = (self.text("direction") != Some("random"))
            .then(|| self.vector("direction", [0., 1., 0.]));
        spec.across = self
            .list("across")
            .filter(|l| l.len() == 2)
            .map(|l| std::array::from_fn(|i| self.vector_value(l[i], [0.; 3])));
        spec.spread = self.float("spread", 0.);
        spec.area = self.vector("area", [0.; 3]);
        spec.volume = self.text("from") == Some("volume");
        spec.gravity = if self
            .get("gravity")
            .and_then(|v| self.values.double(v))
            .is_some()
        {
            [0., self.float("gravity", 0.), 0.]
        } else {
            self.vector("gravity", [0.; 3])
        };
        for &v in self.list("fields").unwrap_or(&[]).iter().take(4) {
            let r = Record::new(self.values, v);
            if let Some(field) = Field::new(
                r.text("kind").unwrap_or(""),
                r.vector("at", [0.; 3]),
                r.vector("axis", [0., 1., 0.]),
                r.float("strength", 1.),
                r.get("size").map(|_| r.vector("size", [1.; 3])),
            ) {
                spec.fields.push(field);
            }
        }
        spec.size = self.range("size", spec.size);
        let number = |v| {
            self.values
                .double(v)
                .map(|x| [scalar(x, 0.).clamp(-100., 100.); 4])
        };
        spec.size_curve = self.curve("sizeCurve", number);
        spec.opacity_curve = self.curve("opacityCurve", number);
        spec.color_curve = self.curve("colorCurve", |v| {
            Some(linear(self.color(Some(v), u32::MAX)))
        });
        spec.color = self.color(self.get("color"), u32::MAX);
        if let Some(l) = self.list("variation").filter(|l| l.len() >= 3) {
            spec.variation = std::array::from_fn(|i| self.number(l.get(i).copied(), 0.))
        }
        spec.intensity = self.range("intensity", spec.intensity);
        spec.angle = self.range("angle", spec.angle);
        spec.stretch = self.float("stretch", 0.);
        spec.facing = self.list("facing").map(|_| self.vector("facing", [0.; 3]));
        spec.additive = self.text("blend") == Some("additive");
        spec.warm_up = self.float("warmUp", 0.);
        spec.speed = self.float("speed", 1.);
        spec.seed = self.float("seed", 1.) as i32 as u32;
        spec
    }
    fn color(self, value: Option<Value>, fallback: u32) -> u32 {
        self.packed(value, fallback, 0)
    }
    fn packed(self, value: Option<Value>, fallback: u32, clear: u32) -> u32 {
        let Some(value) = value else { return fallback };
        let rgb = if let Value::String(id) = value {
            let Ok(name) = self.values.string(id) else {
                return fallback;
            };
            let name = name.strip_prefix('#').unwrap_or(name);
            match name {
                "clear" => return clear,
                "white" => 0xffffff,
                "black" => 0,
                "red" => 0xe5484d,
                "green" => 0x30a46c,
                "blue" => 0x0091ff,
                "yellow" => 0xf5d90a,
                "orange" => 0xf76808,
                "gray" | "grey" => 0x8b8d98,
                _ => match (name.len(), u32::from_str_radix(name, 16)) {
                    (3, Ok(n)) if name.bytes().all(|c| c.is_ascii_hexdigit()) => {
                        ((n >> 8) << 16 | (n >> 4 & 15) << 8 | (n & 15)) * 17
                    }
                    (6, Ok(n)) => n,
                    (8, Ok(n)) => return n.swap_bytes(),
                    _ => return fallback,
                },
            }
        } else {
            let Some(n) = self
                .values
                .integer(value)
                .filter(|v| (0..=0xffffff).contains(v))
            else {
                return fallback;
            };
            n as u32
        };
        (rgb.swap_bytes() >> 8) | 0xff000000
    }
}
fn property(props: &[EvaluatedProperty], key: u16) -> Value {
    props
        .iter()
        .find(|p| p.key == key)
        .map_or(Value::Null, |p| p.value)
}

#[derive(Debug, PartialEq, Eq)]
pub enum DocumentError {
    MissingScene,
    TrustMismatch,
    Unsupported(String),
    InvalidGeometry,
}
#[derive(Clone, Copy)]
struct Element {
    index: usize,
    key: u64,
    parent: Option<u64>,
    shown: bool,
    node: bool,
    target: bool,
    panel: bool,
}
struct CachedVoxel {
    size: [usize; 3],
    palette: Vec<u32>,
    grid: String,
    scale: u32,
    bounds: Bounds,
    mesh: loom_raster_3d::Mesh,
}

pub struct DocumentScene {
    grid_sources: navigation::GridSources,
    layers: rigid::Layers,
    voxel_cache: std::collections::VecDeque<CachedVoxel>,
    mesh_slots: HashMap<u64, u32>,
    free_meshes: Vec<u32>,
    next_mesh: u32,
    model_names: HashMap<String, u32>,
    pub driver: Driver,
    trust: Trust,
    stamp: Option<(u64, u64, u64)>,
    pub hover_paused: bool,
    scope: Vec<Element>,
    next: Vec<Element>,
    geometry: [Option<Bounds>; 4],
    updates: Vec<AuthoredNode>,
    programs: shaders::Programs,
    emitters: Vec<(u64, EmitterSpec)>,
}
impl DocumentScene {
    pub fn containers(
        session: &Session<'_>,
        root: usize,
        primary: Option<u64>,
        limit: usize,
    ) -> Vec<usize> {
        let instances = session.instances();
        let Some(subtree) = instances.get(root..) else {
            return vec![];
        };
        if limit == 0 {
            return vec![];
        }
        let is_scene = |instance: &Instance| {
            instance.kind == 24
                && instance
                    .properties
                    .slice(session.properties())
                    .is_some_and(|p| property(p, key::SCENE3D) != Value::Null)
        };
        let mut found = Vec::new();
        for (i, instance) in subtree.iter().enumerate() {
            if i != 0 && instance.parent.is_none_or(|p| (p as usize) < root) {
                break;
            }
            if !is_scene(instance) {
                continue;
            }
            if primary == Some(instance.identity.0) {
                if found.len() == limit {
                    found.pop();
                }
                found.insert(0, root + i);
                if found.len() == limit {
                    break;
                }
            } else if found.len() < limit {
                found.push(root + i);
                if primary.is_none() && found.len() == limit {
                    break;
                }
            }
        }
        found
    }
    pub fn tilt_shift(session: &Session<'_>, index: usize, scale: f32) -> Option<[f32; 4]> {
        let props = session.instances().get(index)?.properties.slice(session.properties())?;
        let r = Record::new(session.values(), property(props, key::SCENE3D));
        let &[focus, band, blur] = r.list("tiltShift")? else { return None };
        let focus = r.number(Some(focus), 0.5).clamp(0., 1.);
        let band = r.number(Some(band), 0.1).clamp(0., 0.5);
        let blur = r.number(Some(blur), 0.).clamp(0., 24.);
        (blur > 0. && (focus > band || focus + band < 1.)).then_some([focus, band, blur, scale])
    }

    pub fn supports_native(session: &Session<'_>, supports_ascii: bool) -> bool {
        let mut ascii = false;
        let mut models = false;
        let mut count = 0;
        let mut glyphs = 0;
        let mut linear = false;
        for n in session.instances() {
            let Some(props) = n.properties.slice(session.properties()) else { continue };
            let config = property(props, key::SCENE3D);
            if config != Value::Null {
                let r = Record::new(session.values(), config);
                count += 1;
                linear |= r.boolean("linear", false);
                ascii |= r.ascii_style().is_some();
                if count > Driver::MAX_SCENES || (ascii && !supports_ascii) {
                    return false;
                }
            }
            let value = property(props, key::NODE3D);
            if value == Value::Null { continue; }
            let node = Record::new(session.values(), value);
            match node.text("kind") {
                Some("mesh" | "voxels" | "terrain") => {
                    let material = Record::new(node.values, node.get("material").unwrap_or(Value::Null));
                    match material.text("case").or_else(|| node.text("material")) {
                        Some("shader" | "gloss" | "water") => return false,
                        Some("glyphs") => glyphs += 1,
                        _ => (),
                    }
                }
                Some("model") => {
                    models = true;
                    if ["material", "mix", "locomotion", "events", "part", "lookAt", "ik", "spring"]
                        .iter().any(|k| node.get(k).is_some()) {
                        return false;
                    }
                }
                Some("group" | "light" | "navgrid") => (),
                _ => return false,
            }
        }
        count > 0 && glyphs <= 128 && (!linear || glyphs == 0)
            && (!ascii || (!models && !linear && glyphs == 0))
    }

    pub fn visit_files(session: &Session<'_>, mut request: impl FnMut(&str, bool)) {
        for n in session.instances() {
            let Some(props) = n.properties.slice(session.properties()) else { continue };
            let node = Record::new(session.values(), property(props, key::NODE3D));
            match node.text("kind") {
                Some("model") => if let Some(name) = node.text("asset") { request(name, true) },
                Some("emitter") => {
                    let spec = Record::new(node.values, node.get("emitter").unwrap_or(Value::Null));
                    if let Some(name) = spec.text("image") { request(name, false) }
                }
                _ => {}
            }
        }
    }

    pub fn needs_files(session: &Session<'_>, root: usize) -> bool {
        let subtree = session.instances().get(root..).unwrap_or_default();
        let inside = subtree
            .iter()
            .enumerate()
            .take_while(|(i, n)| *i == 0 || n.parent.is_some_and(|p| p as usize >= root));
        inside.filter_map(|(_, n)| n.properties.slice(session.properties())).any(|props| {
            let node = Record::new(session.values(), property(props, key::NODE3D));
            matches!(node.text("kind"), Some("model" | "emitter"))
        })
    }
    pub fn holds_panels(doc: &loom_runtime::document::Document<'_>) -> bool {
        doc.tree.properties.iter().any(|p| p.key == 165)
    }
    pub fn new(trust: Trust) -> Self {
        Self {
            grid_sources: Default::default(),
            layers: Default::default(),
            voxel_cache: Default::default(),
            mesh_slots: Default::default(),
            free_meshes: Vec::new(),
            next_mesh: 4,
            model_names: HashMap::new(),
            driver: Driver::new(trust),
            trust,
            stamp: None,
            hover_paused: false,
            scope: vec![],
            next: vec![],
            geometry: [None; 4],
            updates: vec![],
            programs: Default::default(),
            emitters: vec![],
        }
    }
    pub fn emitter_images(&self) -> impl Iterator<Item = &str> {
        self.driver
            .scene
            .emitters()
            .map(|emitter| emitter.spec().image.as_str())
            .filter(|name| !name.is_empty())
    }

    pub fn gloss_images(&self) -> impl Iterator<Item = &str> {
        let visible = self.trust == Trust::App && self.driver.picture.scene.view.linear;
        self.driver.picture.gloss.values().filter(move |_| visible).flat_map(gloss::Material::names)
    }

    pub fn model_resource(
        &mut self,
        name: &str,
        resource: Option<std::sync::Arc<ModelResource>>,
    ) -> Result<(), loom_raster_3d::Error> {
        let id = self.model_id(name)?;
        self.driver.model_resource(id, resource)
    }
    pub fn model_asset(
        &mut self,
        name: &str,
        asset: Option<ModelAsset<'_>>,
    ) -> Result<(), loom_raster_3d::Error> {
        let id = self.model_id(name)?;
        self.driver.model_asset(id, asset)
    }
    fn model_id(&mut self, name: &str) -> Result<u32, loom_raster_3d::Error> {
        if let Some(id) = self.model_names.get(name) {
            return Ok(*id);
        }
        let id = u32::try_from(self.model_names.len()).map_err(|_| loom_raster_3d::Error::Limit)?;
        self.model_names.insert(name.to_owned(), id);
        Ok(id)
    }
    fn primitive(&mut self, name: &str) -> Result<(u32, Bounds), DocumentError> {
        let (index, primitive) = match name {
            "sphere" => (
                1,
                Primitive::Sphere {
                    segments: 24,
                    rings: 16,
                },
            ),
            "plane" => (2, Primitive::Plane),
            "cylinder" => (3, Primitive::Cylinder { segments: 24 }),
            _ => (0, Primitive::Box),
        };
        if let Some(b) = self.geometry[index] {
            return Ok((index as u32, b));
        }
        let mut mesh = Mesh::default();
        primitive
            .build(&mut mesh)
            .map_err(|_| DocumentError::InvalidGeometry)?;
        let b = Bounds {
            lo: mesh.lo,
            hi: mesh.hi,
        };
        let asset = generated_mesh(mesh, self.trust).map_err(|_| DocumentError::InvalidGeometry)?;
        self.driver.mesh(index as u32, Some(&asset));
        self.geometry[index] = Some(b);
        Ok((index as u32, b))
    }
    fn release_mesh(&mut self, key: u64) {
        if let Some(slot) = self.mesh_slots.remove(&key) {
            self.driver.mesh(slot, None);
            self.free_meshes.push(slot);
        }
    }
    fn voxel(&mut self, key: u64, r: Record<'_>) -> Option<(u32, Bounds)> {
        let dimensions = r.list("size")?;
        let colors = r.list("palette")?;
        if dimensions.len() != 3 || !(1..=64).contains(&colors.len()) {
            return None;
        }
        let mut size = [0; 3];
        for (n, &d) in size.iter_mut().zip(dimensions) {
            *n = r.values.integer(d).filter(|v| (1..=64).contains(v))? as usize;
        }
        let grid = r.text("grid")?;
        if grid.len() > size.iter().product::<usize>() * 8 {
            return None;
        }
        let mut palette = [0; 64];
        for (p, &c) in palette.iter_mut().zip(colors) {
            *p = r.values.integer(c)? as u32;
        }
        let palette = &palette[..colors.len()];
        let scale = r.float("scale", 1. / 16.);
        let existing = self.voxel_cache.iter().position(|v| {
            v.size == size && v.grid == grid && v.scale == scale.to_bits() && v.palette == palette
        });
        let index = if let Some(i) = existing {
            i
        } else {
            let model = loom_terrain_particles::primitives::VoxelModel::decode(
                size,
                palette,
                grid.as_bytes(),
                scale,
            )?;
            let data = voxel_mesh(size, model.cells(), model.palette(), model.scale(), true);
            let bounds = Bounds {
                lo: data.lo,
                hi: data.hi,
            };
            let mesh = generated_mesh(data, self.trust).ok()?;
            if self.voxel_cache.len() >= 128 {
                self.voxel_cache.pop_front();
            }
            self.voxel_cache.push_back(CachedVoxel {
                size,
                palette: palette.to_vec(),
                grid: grid.to_owned(),
                scale: scale.to_bits(),
                bounds,
                mesh,
            });
            self.voxel_cache.len() - 1
        };
        let slot = self.mesh_slot(key)?;
        let asset = self.voxel_cache.get(index)?;
        self.driver.mesh(slot, Some(&asset.mesh));
        Some((slot, asset.bounds))
    }
    fn mesh_slot(&mut self, key: u64) -> Option<u32> {
        let slot = if let Some(&slot) = self.mesh_slots.get(&key) {
            slot
        } else {
            let n = if let Some(n) = self.free_meshes.pop() {
                n
            } else {
                let n = self.next_mesh;
                self.next_mesh = n.checked_add(1)?;
                n
            };
            self.mesh_slots.insert(key, n);
            n
        };
        Some(slot)
    }
    fn upload(&mut self, key: u64, data: Mesh) -> Option<(u32, Bounds)> {
        let bounds = Bounds {
            lo: data.lo,
            hi: data.hi,
        };
        let mesh = generated_mesh(data, self.trust).ok()?;
        let slot = self.mesh_slot(key)?;
        self.driver.mesh(slot, Some(&mesh));
        Some((slot, bounds))
    }
    fn read(
        &mut self,
        element: Element,
        r: Record<'_>,
        props: &[EvaluatedProperty],
    ) -> Result<AuthoredNode, DocumentError> {
        use loom_runtime::display::MotionLimits;
        let limits = if self.trust == Trust::Untrusted {
            MotionLimits::UNTRUSTED
        } else {
            MotionLimits::TRUSTED
        };
        let mut item = AuthoredNode {
            key: element.key,
            parent: element.parent,
            node: Node {
                pose: Pose {
                    position: r.vector("position", [0.; 3]),
                    rotation: r.vector("rotation", [0.; 3]),
                    scale: r.vector("scale", [1.; 3]),
                },
                size: r.vector("size", [1.; 3]),
                visible: r.boolean("visible", true),
                shape: None,
            },
            motion: None,
            animation: limits.scene_animation(r.values, props),
            surface: None,
            model: None,
            panel: None,
            navigation_order: r.boolean("navmesh", false).then_some(element.index),
            emitter: r.text("kind") == Some("emitter"),
            light: None,
        };
        let color = r.color(r.get("color"), u32::MAX);
        let custom = r.text("kind") == Some("mesh")
            && !matches!(r.get("geometry"), None | Some(Value::Null));
        if !custom && !matches!(r.text("kind"), Some("voxels" | "terrain")) {
            self.release_mesh(element.key);
        }
        let filters = self.layers.filters(r);
        self.driver.deformables.track(element.key, r, props, item.node.size, filters);
        let links = r.constraints(self.trust);
        let specs = &mut self.driver.scene.bodies().constraints.specs;
        if links.is_empty() {
            specs.remove(&element.key);
        } else {
            specs.insert(element.key, links);
        }
        let wheels = &mut self.driver.scene.bodies().wheels;
        if let Some(spec) = r.wheel() {
            wheels.insert(element.key,spec);
        } else {
            wheels.remove(&element.key);
        }
        if let Some(form) = r.mesh_form() {
            self.driver.scene.bodies().forms.insert(element.key, form);
        } else {
            self.driver.scene.bodies().forms.remove(&element.key);
        }
        if let Some(spec) = r.rigid(item.node, self.trust, filters, self.driver.scene.bodies().contacts) {
            self.driver.scene.bodies().specs.insert(element.key, spec);
        } else {
            self.driver.scene.bodies().specs.remove(&element.key);
        }
        if let Some(style) = r.ascii_node() {
            self.driver.ascii_nodes.insert(element.key, style);
        } else {
            self.driver.ascii_nodes.remove(&element.key);
        }
        self.driver.grass.remove(element.key);
        self.driver.lettering.remove(&element.key);
        self.driver.clouds.remove(&element.key);
        self.driver.materials.remove(&element.key);
        if self.driver.picture.gloss.remove(&element.key).is_some() {
            self.driver.picture.changed_material.push(element.key);
        }
        self.driver.sprites.remove(&element.key);
        let kind = r.text("kind").unwrap_or("group");
        if kind != "model" { self.driver.play(element.key, None); }
        match kind {
            "sprites" => {
                let r = Record::new(r.values, r.get("sprites").unwrap_or(Value::Null));
                if let Some(spec) =
                    shaders::Sprites::read(element.index, r, &mut self.programs, self.trust)
                {
                    self.driver.sprites.insert(element.key, spec);
                }
            }
            "grass" => {
                self.driver.grass.read(element, r, self.driver.picture.scene.detail.limits.grass, &mut self.driver.glyphs);
            }
            "particles" => {
                let spec = Record::new(r.values, r.get("particles").unwrap_or(Value::Null));
                self.driver.clouds.insert(
                    element.key,
                    particles::Cloud::read(element.index, spec, &mut self.driver.glyphs),
                );
            }
            "group" | "navgrid" => (),
            "panel" => {
                let pr = Record::new(r.values, property(props, key::PANEL3D));
                let mat = Record::new(r.values, r.get("material").unwrap_or(Value::Null));
                item.panel = Some(PanelStyle {
                    element: element.index,
                    width: pr.float("width", 0.).clamp(0., 1000.),
                    bevel: pr.float("bevel", 0.).clamp(0., 1000.),
                    shade: pr.float("shade", 1.).clamp(0., 1.),
                    depth: match pr.text("depth") {
                        Some("front") => 1,
                        Some("back") => 2,
                        _ => 0,
                    },
                    texture: pr.text("mode") == Some("texture"),
                    color: r.color(mat.get("_0").or_else(|| mat.get("color")), color),
                    lit: mat.text("case").or_else(|| r.text("material")) != Some("unlit"),
                    casts: r.boolean("castShadow", true),
                    receives: r.boolean("receiveShadow", true),
                });
            }
            "emitter" => {
                let r = Record::new(r.values, r.get("emitter").unwrap_or(Value::Null));
                self.emitters.push((element.key, r.emitter()));
            }
            "model" => {
                if let Some(name) = r.text("asset").filter(|s| !s.is_empty()) {
                    item.model = Some(
                        self.model_id(name)
                            .map_err(|_| DocumentError::InvalidGeometry)?,
                    );
                }
                let requested = item.model.and_then(|asset| {
                    let spec = Record::new(r.values, r.get("play")?);
                    let clip = spec.text("clip").or_else(|| r.text("play"))?;
                    Some((asset, Play {
                        clip: clip.to_owned(),
                        looped: spec.boolean("loop", true),
                        blend: spec.float("blend", 0.),
                        speed: r.float("speed", spec.float("speed", 1.)),
                        start: r.get("time").or_else(|| spec.get("time")).map(|v| r.number(Some(v), 0.)),
                        stopped: r.boolean("stop", false),
                    }))
                });
                self.driver.play(element.key, requested);
            }
            kind @ ("voxels" | "mesh" | "terrain") => {
                let geometry = if kind == "voxels" {
                    self.voxel(
                        element.key,
                        Record::new(r.values, r.get("model").unwrap_or(Value::Null)),
                    )
                } else if kind == "terrain" {
                    let terrain = Record::new(r.values, r.get("terrain").unwrap_or(Value::Null));
                    let mesh = terrain::terrain(terrain, self.trust)
                        .ok_or(DocumentError::InvalidGeometry)?;
                    Some(
                        self.upload(element.key, mesh)
                            .ok_or(DocumentError::InvalidGeometry)?,
                    )
                } else if custom {
                    geometry::custom(r).and_then(|data| self.upload(element.key, data))
                } else {
                    Some(self.primitive(r.text("shape").unwrap_or("box"))?)
                };
                let Some((mesh, b)) = geometry else {
                    self.release_mesh(element.key);
                    return Ok(item);
                };
                item.node.shape = Some(b);
                let mat = Record::new(r.values, r.get("material").unwrap_or(Value::Null));
                let kind = mat
                    .text("case")
                    .or_else(|| r.text("material"))
                    .unwrap_or("lambert");
                if kind == "shader" {
                    if let Some(program) = material::MaterialProgram::read(mat, &mut self.programs)
                    {
                        self.driver.materials.insert(element.key, program);
                    }
                } else if kind == "glyphs" {
                    self.driver.lettering.insert(element.key, glyphs::material(mat, &mut self.driver.glyphs));
                } else if kind == "gloss" {
                    self.driver.picture.gloss.insert(element.key, gloss::Material::read(mat));
                    self.driver.picture.changed_material.push(element.key);
                } else if kind == "water" {
                    return Err(DocumentError::Unsupported(kind.to_owned()));
                }
                let has_record = matches!(r.get("material"), Some(Value::Record(_)));
                item.surface = Some(Surface {
                    casts: r.boolean("castShadow", true),
                    receives: r.boolean("receiveShadow", true),
                    mesh,
                    material: Material::resolve(kind, "", false, self.trust),
                    shader: None,
                    color: r.color(mat.get("_0").or_else(|| mat.get("color")), color),
                    roughness: if has_record {
                        (mat.float("roughness", 0.5).clamp(0., 1.) * 255.) as u8
                    } else {
                        128
                    },
                    metalness: (mat.float("metalness", 0.).clamp(0., 1.) * 255.) as u8,
                });
            }
            "light" => {
                let kind = match r.text("light") {
                    Some("ambient") => LightKind::Ambient,
                    Some("point") => LightKind::Point {
                        range: r.float("range", 8.).max(0.01),
                    },
                    _ => LightKind::Sun {
                        direction: r.vector("direction", [-0.4, -1., -0.3]),
                        shadows: r.boolean("shadow", true),
                    },
                };
                item.light = Some(Lamp {
                    kind,
                    color,
                    intensity: r.float(
                        "intensity",
                        if kind == LightKind::Ambient { 0.4 } else { 1. },
                    ),
                });
            }
            kind => return Err(DocumentError::Unsupported(kind.into())),
        }
        let velocity = r.vector("move", [0.; 3]);
        let spin = r.vector("spin", [0.; 3]);
        if velocity != [0.; 3] || spin != [0.; 3] {
            let wrap = r
                .list("wrap")
                .filter(|l| l.len() == 2)
                .map_or([0.; 2], |l| {
                    [r.number(Some(l[0]), 0.), r.number(Some(l[1]), 0.)]
                });
            item.motion = Some(Motion {
                velocity,
                spin,
                wrap,
            });
        }
        Ok(item)
    }
    fn configure(&mut self, r: Record<'_>, camera: Record<'_>, target: Option<u64>, follow: bool) {
        let d = &mut self.driver;
        let kind = camera
            .text("case")
            .or_else(|| r.text("camera"))
            .unwrap_or("perspective");
        let ortho = kind == "ortho";
        let mut c = Camera::default();
        c.target = camera.vector("target", [0.; 3]);
        c.position = camera.vector("position", if ortho { [10.; 3] } else { c.position });
        c.fov = camera
            .number(
                camera.get("fov").or_else(|| camera.get("_0")),
                if follow { 45. } else { 50. },
            )
            .clamp(1., 170.);
        if ortho || follow && camera.get("size").is_some() {
            c.ortho_size = Some(
                camera
                    .number(camera.get("size").or_else(|| camera.get("_0")), 10.)
                    .max(0.01),
            );
        }
        if let Some(l) = camera.list("shift").filter(|l| l.len() == 2) {
            c.shift = std::array::from_fn(|i| camera.number(Some(l[i]), 0.).clamp(-4., 4.));
        }
        d.camera.camera = c;
        d.follow_instance = follow.then(|| {
            (
                target,
                camera.vector("offset", [0., 7., 7.]),
                camera.float("smoothing", 0.15).clamp(0., 5.),
            )
        });
        if !follow {
            d.camera.follow = None;
        }
        let rig = &mut d.camera.rig;
        let vector = |name| camera.get(name).and_then(|v| camera.camera_vector(v));
        let dead_zone = vector("deadZone");
        let look_ahead = vector("lookAhead").or_else(|| {
            let n = camera.values.double(camera.get("lookAhead")?)?;
            n.is_finite().then(|| [n.clamp(0., 10.) as f32; 3])
        });
        let bounds = camera.list("bounds").and_then(|pair| {
            let [a, b] = pair else { return None };
            let a = camera.camera_vector(*a)?;
            let b = camera.camera_vector(*b)?;
            Some(([0, 1, 2].map(|i| a[i].min(b[i])), [0, 1, 2].map(|i| a[i].max(b[i]))))
        });
        (rig.bounds_min, rig.bounds_max) = bounds.unzip();
        rig.dead_zone = dead_zone.unwrap_or_default().map(f32::abs);
        rig.look_ahead = look_ahead.unwrap_or_default();
        rig.look_ahead_smoothing = camera.float("lookAheadSmoothing", 0.3).clamp(0., 5.);
        rig.shake_amplitude = [camera.float("shake", 0.25).clamp(0., 100.); 3];
        rig.shake_decay = camera.float("shakeDecay", 1.6).clamp(0.01, 20.);
        d.camera.rigged = follow && (dead_zone.is_some() || look_ahead.is_some() || bounds.is_some());
        d.ascii = r.ascii_style();
        let cfg = &mut d.config;
        cfg.ascii = d.ascii.is_some();
        cfg.seed = r.get("seed").and_then(|v| r.values.double(v)).unwrap_or(1.);
        rig.seed(cfg.effective(60.).seed as u64);
        cfg.background = r.color(r.get("background"), 0);
        cfg.fog_color = r.get("fogColor").map(|v| r.color(Some(v), u32::MAX));
        cfg.fog = r
            .list("fog")
            .filter(|l| l.len() == 2)
            .map(|l| [r.number(Some(l[0]), 10.), r.number(Some(l[1]), 40.)]);
        cfg.contacts = r.boolean("contactShadows", true);
        cfg.linear = r.boolean("linear", false);
        cfg.frost = r.float("frost", 0.);
        cfg.gust = r.float("gust", 1.);
        cfg.wetness = r.float("wetness", 0.);
        cfg.vignette = r.float("vignette", 0.);
        cfg.idle_fps = r
            .get("idleFps")
            .and_then(|v| r.values.double(v))
            .unwrap_or(0.);
        d.scene.fixed_timing(
            r.get("timeScale").and_then(|v| r.values.double(v)).unwrap_or(1.),
            r.get("tickHz").and_then(|v| r.values.double(v)).unwrap_or(60.),
        );
        cfg.tick_fps = r
            .get("tickFps")
            .and_then(|v| r.values.double(v))
            .unwrap_or(0.);
        cfg.atmosphere.mist = r.float("mist", 0.).clamp(0., 1.);
        let cloud = r.get("cloudShadows").unwrap_or(Value::Null);
        let clouds = Record::new(r.values, cloud);
        cfg.atmosphere.clouds =
            if matches!(cloud, Value::Record(_)) || r.boolean("cloudShadows", false) {
                [
                    clouds.float("coverage", 0.5),
                    clouds.float("scale", 12.),
                    clouds.float("softness", 0.5),
                    clouds.float("darkness", 0.6),
                ]
            } else {
                [0.; 4]
            };
        cfg.atmosphere.velocity = clouds
            .list("speed")
            .filter(|v| v.len() >= 2)
            .map(|v| std::array::from_fn(|i| r.number(Some(v[i]), 0.).clamp(-100., 100.)));
        let mut wind = [0.; 3];
        for &field in r.list("fields").unwrap_or(&[]).iter().take(16) {
            let field = Record::new(r.values, field);
            if field.text("case") == Some("wind") {
                wind = add(
                    wind,
                    scale(
                        field.vector("vector", [0.; 3]),
                        field.float("strength", 1.).clamp(-100., 100.),
                    ),
                )
            }
        }
        d.wind = wind.map(|v| v.clamp(-100., 100.));
        d.paused = r.boolean("paused", false);
        self.hover_paused = r.boolean("hoverPaused", false);
        d.ticking = r.boolean("ticks", true);
        d.shadows = r.boolean("shadows", true);
        d.shadow_strength = r.float("shadowStrength", 0.65).clamp(0., 1.);
        d.shadow_ambient = r.float("shadowAmbient", 1.).clamp(0., 1.);
        d.budget.budget_ms = TickBudget::new(
            self.trust,
            r.get("tickBudget")
                .and_then(|v| r.values.double(v))
                .unwrap_or(f64::NAN),
        )
        .budget_ms;
    }
    pub fn frame(
        &mut self,
        page: &PageSnapshot<'_, '_>,
        root: usize,
        elapsed: f64,
        size: [f32; 2],
        physics: &mut impl Physics,
        poses: &mut impl ModelPoses,
    ) -> Result<Frame<'_>, DocumentError> {
        self.frame_layout(
            Some(page.layout),
            page.session,
            page.session_id,
            root,
            elapsed,
            size,
            physics,
            poses,
        )
    }
    pub fn mount(&mut self, session_id: u64) {
        if let Some(stamp) = &mut self.stamp { stamp.0 = session_id; }
    }

    pub fn frame_session(
        &mut self,
        session: &Session<'_>,
        session_id: u64,
        root: usize,
        elapsed: f64,
        size: [f32; 2],
        physics: &mut impl Physics,
        poses: &mut impl ModelPoses,
    ) -> Result<Frame<'_>, DocumentError> {
        self.frame_layout(
            None, session, session_id, root, elapsed, size, physics, poses,
        )
    }
    fn frame_layout(
        &mut self,
        layout: Option<&loom_runtime::layout::page::PageLayout>,
        session: &Session<'_>,
        session_id: u64,
        root: usize,
        elapsed: f64,
        size: [f32; 2],
        physics: &mut impl Physics,
        poses: &mut impl ModelPoses,
    ) -> Result<Frame<'_>, DocumentError> {
        self.driver.scene.bodies().contacts = session.has_handler("collide3d");
        let required = match self.trust {
            Trust::App => loom_runtime::model::Trust::App,
            Trust::User => loom_runtime::model::Trust::User,
            Trust::Untrusted => loom_runtime::model::Trust::Untrusted,
        };
        if session.trust() < required {
            return Err(DocumentError::TrustMismatch);
        }
        let instances = session.instances();
        let owner = instances.get(root).ok_or(DocumentError::MissingScene)?;
        let properties =
            |i: &Instance| i.properties.slice(session.properties()).unwrap_or_default();
        let fields = property(properties(owner), key::SCENE3D);
        if fields == Value::Null {
            return Err(DocumentError::MissingScene);
        }
        let stamp = (session_id, owner.identity.0, session.revision());
        if self.stamp == Some(stamp) {
            return Ok(self
                .driver
                .frame_layout(layout, elapsed, size, &[], physics, poses));
        }
        self.driver.grass.reclaim(&mut self.driver.picture.scene.detail);
        self.updates.clear();
        self.emitters.clear();
        let mut changes = Vec::new();
        let values = session.values();
        if self.stamp.is_none_or(|s| s.0 != session_id) {
            self.programs.begin(values, session.document().meta);
            self.driver.glyphs.clear();
            self.layers = Default::default();
        }
        let dirty = session.changed().filter(|_| {
            self.stamp.is_some_and(|(s, k, r)| {
                s == stamp.0 && k == stamp.1 && r.checked_add(1) == Some(stamp.2)
            })
        });
        let record = Record::new(values, fields);
        self.layers.configure(record);
        self.driver.scene.bodies().gravity = self.driver.deformables.configure(record);
        let camera = Record::new(values, record.get("camera").unwrap_or(Value::Null));
        let follow = camera.text("case") == Some("follow");
        let name = if follow {
            camera
                .text("_0")
                .or_else(|| camera.text("id"))
                .unwrap_or("")
        } else {
            ""
        };
        let target = |props: &[EvaluatedProperty]| {
            !name.is_empty()
                && matches!(property(props,48), Value::String(id) if values.string(id)==Ok(name))
        };
        let config_changed = dirty.is_none_or(|d| d.contains(&(root as u32)));
        let mut full = true;
        if let Some(dirty) = dirty.filter(|_| !config_changed || !follow) {
            full = false;
            for &i in dirty {
                let i = i as usize;
                let Some(j) = i.checked_sub(root + 1) else {
                    continue;
                };
                let Some(element) = self.scope.get(j).copied() else {
                    continue;
                };
                let Some(instance) = instances.get(i) else {
                    full = true;
                    break;
                };
                let props = properties(instance);
                let value = property(props, key::NODE3D);
                let hidden = values.truth(property(props, key::HIDDEN)).unwrap_or(false);
                if element.panel != (property(props, key::PANEL3D) != Value::Null)
                    || element.target != target(props)
                    || element.key != instance.identity.0
                    || hidden
                    || !element.shown
                    || element.node != (value != Value::Null)
                {
                    full = true;
                    break;
                }
                if element.node {
                    let r = Record::new(values, value);
                    self.grid_sources.track(i, element.key, props, r);
                    let item = self.read(element, r, props)?;
                    self.updates.push(item);
                }
            }
        }
        if full {
            self.grid_sources.reset();
            self.driver.grass.reclaim(&mut self.driver.picture.scene.detail);
        self.updates.clear();
            self.emitters.clear();
            self.next.clear();
            let cap = self.trust.limits().nodes;
            for (index, instance) in instances.iter().enumerate().skip(root + 1) {
                let Some(i) = instance.parent.map(|n| n as usize).filter(|p| *p >= root) else {
                    break;
                };
                let (parent, open) = if i == root {
                    (None, true)
                } else {
                    let e = self
                        .next
                        .get(i - root - 1)
                        .ok_or(DocumentError::MissingScene)?;
                    (
                        if e.node { Some(e.key) } else { e.parent },
                        e.shown && !e.panel,
                    )
                };
                let props = properties(instance);
                let value = property(props, key::NODE3D);
                let shown = open
                    && !values.truth(property(props, key::HIDDEN)).unwrap_or(false)
                    && self.updates.len() < cap;
                let element = Element {
                    index,
                    key: instance.identity.0,
                    parent,
                    shown,
                    node: shown && value != Value::Null,
                    target: target(props),
                    panel: property(props, key::PANEL3D) != Value::Null,
                };
                self.next.push(element);
                if element.node {
                    let r = Record::new(values, value);
                    self.grid_sources.track(index, element.key, props, r);
                    let item = self.read(element, r, props)?;
                    self.updates.push(item)
                }
            }
            let next: HashMap<_, _> = self
                .next
                .iter()
                .filter(|e| e.node)
                .map(|e| (e.key, e.parent))
                .collect();
            let same = self
                .stamp
                .is_some_and(|(s, k, _)| s == stamp.0 && k == stamp.1);
            if same {
                for e in self.scope.iter().filter(|e| e.node) {
                    if next.get(&e.key).is_some_and(|p| *p != e.parent) {
                        changes.push(Command::Detach(e.key))
                    }
                }
            }
            for e in self.scope.iter().rev().filter(|e| e.node) {
                if !same || !next.contains_key(&e.key) {
                    changes.push(Command::Forget(e.key))
                }
            }
            let bodies = self.driver.scene.bodies();
            bodies.constraints.specs.retain(|k, _| next.contains_key(k));
            bodies.wheels.retain(|k, _| next.contains_key(k));
            bodies.forms.retain(|k, _| next.contains_key(k));
            bodies.specs.retain(|k, _| next.contains_key(k));
            self.driver.deformables.retain(&next);
            self.driver.retain_players(|key| next.contains_key(key));
            self.driver.ascii_nodes.retain(|k, _| next.contains_key(k));
            self.driver.materials.retain(|k, _| next.contains_key(k));
            self.driver.picture.gloss.retain(|k, _| next.contains_key(k));
            self.driver.sprites.retain(|k, _| next.contains_key(k));
            self.driver.grass.retain(|k| next.contains_key(&k));
            self.driver.lettering.retain(|k, _| next.contains_key(k));
            self.driver.clouds.retain(|k, _| next.contains_key(k));
            let expired: Vec<u64> = self
                .mesh_slots
                .keys()
                .copied()
                .filter(|k| !next.contains_key(k))
                .collect();
            for key in expired {
                self.release_mesh(key);
            }
            std::mem::swap(&mut self.scope, &mut self.next);
            self.driver.picture.order.extend(self.scope.iter().filter(|e| e.node).map(|e| e.key));
        }
        self.resolve_body_targets();
        if full || config_changed {
            let key = if follow {
                self.scope
                    .iter()
                    .find(|e| e.node && e.target)
                    .map(|e| e.key)
            } else {
                None
            };
            self.configure(record, camera, key, follow && !name.is_empty());
        }
        changes.extend(self.updates.iter().map(Command::Sync));
        changes.extend(
            self.emitters
                .iter()
                .map(|(key, spec)| Command::AuthoredEmitter(*key, spec)),
        );
        self.stamp = Some(stamp);
        Ok(self
            .driver
            .frame_layout(layout, elapsed, size, &changes, physics, poses))
    }
}
