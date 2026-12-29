#![forbid(unsafe_code)]

mod blend;
mod block;
mod brush;
mod cards;
mod emitter;
mod geometry;
mod gloss;
mod glyph;
mod grass;
mod lane;
mod layers;
mod lighting;
mod material;
mod materials;
pub mod math;
pub mod metal;
mod model;
mod panel;
#[cfg(test)]
mod plain;
mod pool;
mod shader;
mod shadow;
pub use shader::{MaterialPoint, MaterialShader};
mod terrain;
mod texture;
mod vignette;
mod water;

use geometry::{Frame, Projected, Triangle};
use lane::Lane;
use std::{fmt, sync::Arc, thread};

pub use cards::{DetailLimits, Details, ParticleCard};
pub use emitter::{Emission, Emitter, SpriteLayer};
pub use gloss::{Gloss, GlossMap};
pub use glyph::{Glyph, GlyphMaterial, LiveGlyphs};
pub use grass::{GrassBlade, GrassField, Phases};
pub use lighting::{Clouds, Contact, Light, PointLight, Relief};
pub use materials::MaterialFrame;
pub use math::{IDENTITY, Matrix};
pub use model::Binding;
pub use panel::Panel;
pub use shadow::{ShadowMap, ShadowProjection};
pub use texture::{Filter, ScalarTexture, Texture, Wrap, WrapMode};
pub use water::Water;

pub const MAX_SIDE: usize = 16_384;
pub const MAX_LANES: usize = 6;
const BAND: usize = 16;
const MAX_TRIANGLES: usize = 4_000_000;
const DEFAULT_SET: [f32; 4] = [1., 0., 0., 1.];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidSize,
    InvalidMesh,
    InvalidTexture,
    Limit,
    Worker,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

#[derive(Debug, Clone, Copy)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: u32,
    pub uv: [f32; 2],
}

#[derive(Debug)]
struct MeshData {
    id: u64,
    center: std::sync::OnceLock<[f32; 3]>,
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    model: Option<Vec<Binding>>,
    cards: bool,
    flat_color: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct Mesh(Arc<MeshData>, Option<Arc<[Matrix]>>);

impl Mesh {
    pub fn new(vertices: Vec<Vertex>, indices: Vec<u32>) -> Result<Self, Error> {
        Self::validate(&vertices, &indices)?;
        let flat_color = vertices.first().map(|v| v.color).filter(|color| {
            vertices.iter().all(|v| v.color == *color && v.position.iter().chain(&v.normal).all(|c| c.abs() <= 1e12))
        });
        Ok(Self(Arc::new(MeshData { id: metal::next_resource(), center: Default::default(), vertices, indices, model: None, cards: false, flat_color }), None))
    }
    fn validate(vertices: &[Vertex], indices: &[u32]) -> Result<(), Error> {
        if vertices.len() > MAX_TRIANGLES * 3 || indices.len() > MAX_TRIANGLES * 3 {
            return Err(Error::Limit);
        }
        if !indices.len().is_multiple_of(3) || indices.iter().any(|&i| i as usize >= vertices.len()) {
            return Err(Error::InvalidMesh);
        }
        Ok(())
    }
    pub fn vertices(&self) -> &[Vertex] {
        &self.0.vertices
    }
    pub fn indices(&self) -> &[u32] {
        &self.0.indices
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Coverage {
    #[default]
    Opaque,
    Mask(f32),
    Blend,
}

#[derive(Clone, Debug)]
pub struct Surface {
    pub shader: Option<Arc<dyn MaterialShader>>,
    pub kind: u8,
    pub metalness: f32,
    pub gloss: f32,
    pub shininess: f32,
    pub highlight_edge: f32,
    pub culls: bool,
    pub flips_back: bool,
    pub casts: bool,
    pub receives: bool,
    pub ascii_style: u8,
    pub ascii_set: u8,
    pub texture: Option<Texture>,
    pub normal_map: Option<Texture>,
    pub normal_scale: f32,
    pub finish_map: Option<Texture>,
    pub coverage: Coverage,
    pub wrap: Wrap,
    pub emission: [f32; 3],
    pub emission_texture: Option<Texture>,
    pub emission_wrap: Wrap,
    pub linear: Option<Gloss>,
    pub glyph: Option<usize>,
    pub motion: f32,
    pub shader_range: Option<std::ops::Range<u32>>,
}

impl Surface {
    pub fn new(kind: u8, roughness: u8, metalness: u8) -> Self {
        let gloss = 1. - roughness as f32 / 255.;
        let shininess = (10. * gloss + 1.).exp2();
        Self {
            shader: None,
            kind: kind & 3,
            metalness: metalness as f32 / 255.,
            gloss,
            shininess,
            highlight_edge: (-20. / shininess).exp2(),
            culls: true,
            flips_back: false,
            casts: true,
            receives: true,
            ascii_style: 0,
            ascii_set: 0,
            texture: None,
            normal_map: None,
            normal_scale: 1.,
            finish_map: None,
            coverage: Coverage::Opaque,
            wrap: Wrap::default(),
            emission: [0.; 3],
            emission_texture: None,
            emission_wrap: Wrap::default(),
            linear: None,
            glyph: None,
            motion: 0.,
            shader_range: None,
        }
    }
}
impl Default for Surface {
    fn default() -> Self {
        Self::new(0, 128, 0)
    }
}

#[derive(Clone, Debug)]
pub struct Instance {
    pub mesh: Mesh,
    pub transform: Matrix,
    pub color: u32,
    pub surface: Surface,
}

#[derive(Clone, Debug)]
pub struct View {
    pub view_proj: Matrix,
    pub eye: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub background: u32,
    pub ascii: bool,
    pub triangles: usize,
    pub light: Light,
    pub vignette: f32,
    pub clouds_moving: bool,
    pub linear: bool,
}
impl Default for View {
    fn default() -> Self {
        Self {
            view_proj: IDENTITY,
            eye: [0.; 3],
            right: [1., 0., 0.],
            up: [0., 1., 0.],
            background: 0,
            ascii: false,
            triangles: MAX_TRIANGLES,
            light: Light::default(),
            vignette: 0.,
            clouds_moving: false,
            linear: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AsciiSets {
    sets: [[f32; 4]; 8],
    tints: [[f32; 4]; 8],
    count: usize,
}
impl Default for AsciiSets {
    fn default() -> Self {
        Self { sets: [DEFAULT_SET; 8], tints: [[0.; 4]; 8], count: 1 }
    }
}
impl AsciiSets {
    pub fn index_node(&mut self, key: [f32; 4], tint: [f32; 4]) -> u8 {
        if key == DEFAULT_SET && tint[3] == 0. { 0 } else { self.index(key, tint) }
    }
    pub fn bits(&mut self, key: [f32; 4], tint: [f32; 4]) -> u32 {
        let index = u32::from(self.index(key, tint));
        (index & 3) << 26 | (index >> 2) << 31
    }
    pub fn index(&mut self, key: [f32; 4], tint: [f32; 4]) -> u8 {
        if let Some(id) = (0..self.count).find(|&i| self.sets[i] == key && self.tints[i] == tint) {
            return id as u8;
        }
        if self.count == 8 {
            return 0;
        }
        let id = self.count;
        self.sets[id] = key;
        self.tints[id] = tint;
        self.count += 1;
        id as u8
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub view: View,
    pub instances: Vec<Instance>,
    pub ascii_sets: AsciiSets,
    pub detail: Details,
}

#[derive(Debug)]
pub struct Image<'a> {
    pub width: usize,
    pub height: usize,
    pub pixels: &'a [u8],
    pub depth: &'a [f32],
    pub info: &'a [[u8; 4]],
    pub sets: &'a [[f32; 4]],
    pub tints: &'a [[f32; 4]],
}

pub struct Target<'a> {
    pub bands: Option<std::ops::Range<usize>>,
    pub width: usize,
    pub height: usize,
    pub pixels: &'a mut [u8],
    pub depth: &'a mut [f32],
    pub info: &'a mut [[u8; 4]],
}

struct Pass<'a> {
    frame: &'a Frame,
    scene: &'a Scene,
}

impl std::ops::Deref for Pass<'_> {
    type Target = Frame;
    fn deref(&self) -> &Self::Target {
        self.frame
    }
}

struct Refinement {
    scene: Scene,
    bands: std::ops::Range<usize>,
    per_draw: usize,
    raw: Vec<u8>,
}

#[derive(Default)]
pub struct Renderer {
    refinement: Option<Refinement>,
    frame: Arc<Frame>,
    pool: pool::Pool,
    vignette: vignette::Vignette,
    lanes: Vec<Lane>,
    requested: usize,
    unfiltered: Option<(usize, bool)>,
    cores: Option<usize>,
    pixels: Vec<u8>,
    depth: Vec<f32>,
    info: Vec<[u8; 4]>,
    ascii_sets: AsciiSets,
}

fn resize<T: Clone>(v: &mut Vec<T>, size: usize, value: T) -> Result<(), Error> {
    if size > v.len() {
        v.try_reserve_exact(size - v.len()).map_err(|_| Error::Limit)?;
    }
    v.resize(size, value);
    Ok(())
}

impl Renderer {
    pub fn set_lanes(&mut self, lanes: usize) {
        self.requested = lanes.min(MAX_LANES);
    }
    pub fn animates_clouds(&self) -> bool {
        self.frame.animates_clouds
    }
    pub fn animates_grass(&self) -> bool {
        self.frame.cards.animating
    }
    pub fn bytes(&self) -> usize {
        self.pixels.capacity()
            + self.refinement.as_ref().map_or(0, |r| r.raw.capacity())
            + 4 * (self.depth.capacity() + self.info.capacity())
            + self.vignette.bytes()
            + self.pool.bytes()
            + self.frame.bytes()
            + self.lanes.iter().map(Lane::bytes).sum::<usize>()
    }
    pub fn release(&mut self) {
        *self = Self { requested: self.requested, ..Self::default() };
    }

    pub fn draw(&mut self, scene: &Scene, width: usize, height: usize) -> Result<Image<'_>, Error> {
        self.draw_inner(scene, None, width, height, false)
    }
    pub fn draw_shared(&mut self, scene: &Arc<Scene>, width: usize, height: usize) -> Result<Image<'_>, Error> {
        self.draw_inner(scene, Some(scene), width, height, false)
    }
    pub fn draw_progressive(&mut self, scene: &Scene, width: usize, height: usize) -> Result<Image<'_>, Error> {
        self.draw_inner(scene, None, width, height, true)
    }

    pub fn refining(&self) -> bool {
        self.refinement.is_some()
    }

    pub fn refine_with_sprites(&mut self, scene: &Scene) -> Result<Image<'_>, Error> {
        if let Some(rest) = self.refinement.as_mut() {
            if rest.raw.is_empty() && (scene.detail.sprites_behind.is_some() || scene.detail.sprites_in_front.is_some())
            {
                rest.raw = self.pixels.clone();
                self.unfiltered = None;
            }
            rest.scene.detail.sprites_behind.clone_from(&scene.detail.sprites_behind);
            rest.scene.detail.sprites_in_front.clone_from(&scene.detail.sprites_in_front);
        }
        self.refine()
    }

    pub fn refine(&mut self) -> Result<Image<'_>, Error> {
        let Some(mut rest) = self.refinement.take() else { return Ok(self.image()) };
        let frame = &self.frame;
        let next = (rest.bands.start + rest.per_draw).min(rest.bands.end);
        let top = rest.bands.start * BAND;
        let bottom = (next * BAND).min(frame.height);
        let pass = Pass { frame, scene: &rest.scene };
        let rows = top * frame.width * 4..bottom * frame.width * 4;
        let has_sprites =
            rest.scene.detail.sprites_behind.is_some() || rest.scene.detail.sprites_in_front.is_some();
        if has_sprites {
            if !rest.raw.is_empty() {
                self.pixels.copy_from_slice(&rest.raw);
            }
            self.lanes[0].draw(&pass, top, &mut self.pixels[rows.clone()], &mut [], &mut []);
            if !rest.raw.is_empty() {
                rest.raw[rows.clone()].copy_from_slice(&self.pixels[rows.clone()]);
            }
            Self::finish(&mut self.vignette, &rest.scene, frame.width, frame.height, &mut self.pixels)?;
        } else {
            self.lanes[0].draw(&pass, top, &mut self.pixels[rows.clone()], &mut [], &mut []);
            if !rest.raw.is_empty() {
                rest.raw[rows.clone()].copy_from_slice(&self.pixels[rows.clone()]);
            }
            Self::finish_rows(
                &mut self.vignette,
                &rest.scene,
                frame.width,
                frame.height,
                top,
                bottom,
                &mut self.pixels[rows],
            )?;
        }
        rest.bands.start = next;
        self.refinement = (!rest.bands.is_empty()).then_some(rest);
        Ok(self.image())
    }

    fn draw_inner(
        &mut self,
        scene: &Scene,
        shared: Option<&Arc<Scene>>,
        width: usize,
        height: usize,
        progressive: bool,
    ) -> Result<Image<'_>, Error> {
        self.refinement = None;
        let area = Self::area(scene, width, height)?;
        let ascii = scene.view.ascii;
        resize(&mut self.pixels, area * 4, 0)?;
        if ascii {
            resize(&mut self.depth, area, 1.)?;
            resize(&mut self.info, area, [0; 4])?;
            self.ascii_sets = scene.ascii_sets.clone();
        } else if !self.depth.is_empty() {
            self.depth = Vec::new();
            self.info = Vec::new();
        }
        let mut pixels = std::mem::take(&mut self.pixels);
        let mut depth = std::mem::take(&mut self.depth);
        let mut info = std::mem::take(&mut self.info);
        let output = Target { width, height, bands: None, pixels: &mut pixels, depth: &mut depth, info: &mut info };
        let result = self.render(scene, shared, output, true, progressive);
        (self.pixels, self.depth, self.info) = (pixels, depth, info);
        result?;
        Ok(self.image())
    }

    fn area(scene: &Scene, width: usize, height: usize) -> Result<usize, Error> {
        if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
            return Err(Error::InvalidSize);
        }
        let area = width * height;
        let ascii = scene.view.ascii;
        if area > (256 << 20) / if ascii { 12 } else { 4 } {
            return Err(Error::Limit);
        }
        Ok(area)
    }

    pub fn draw_into(&mut self, scene: &Arc<Scene>, output: Target<'_>) -> Result<(), Error> {
        self.refinement = None;
        let mut area = Self::area(scene, output.width, output.height)?;
        if let Some(bands) = &output.bands {
            if bands.is_empty()
                || bands.end > output.height.div_ceil(BAND)
                || scene.view.vignette > 0.
                || scene.detail.sprites_in_front.is_some()
                || scene.detail.sprites_behind.is_some()
            {
                return Err(Error::InvalidSize);
            }
            area = ((bands.end * BAND).min(output.height) - bands.start * BAND) * output.width;
        }
        if self.frame.linear != scene.view.linear || self.frame.ascii != scene.view.ascii {
            self.release();
        }
        let samples = if scene.view.ascii { area } else { 0 };
        if output.pixels.len() != area * 4 || output.depth.len() != samples || output.info.len() != samples {
            return Err(Error::InvalidSize);
        }
        let result = self.render(scene, Some(scene), output, false, false);
        self.drop_sources();
        result
    }

    pub fn drop_sources(&mut self) {
        if let Some(frame) = Arc::get_mut(&mut self.frame) {
            frame.drop_sources();
        }
    }

    fn render(
        &mut self,
        scene: &Scene,
        shared: Option<&Arc<Scene>>,
        output: Target<'_>,
        owned: bool,
        progressive: bool,
    ) -> Result<(), Error> {
        let Target { width, height, bands, pixels, depth, info } = output;
        let area = pixels.len() / 4;
        let ascii = scene.view.ascii;
        let frame = Arc::get_mut(&mut self.frame).ok_or(Error::Worker)?;
        let previous = self.unfiltered.take();
        let unchanged = frame.prepare(scene, width, height)?;
        frame.animates_clouds = scene.view.clouds_moving && frame.light.clouds.is_some() && frame.receives_sun(scene);
        let mode = (self.requested, shared.is_some());
        let unfiltered = owned
            && !ascii
            && scene.detail.sprites_in_front.is_none()
            && scene.detail.sprites_behind.is_none()
            && scene.view.vignette <= 0.;
        if unchanged && unfiltered && previous == Some(mode) {
            self.unfiltered = previous;
            return Ok(());
        }
        let pooled = bands.is_none() && (owned || !ascii);
        let bands = bands.unwrap_or(0..frame.bands.len());
        let count = if self.requested != 0 {
            self.requested
        } else {
            let cores = *self.cores.get_or_insert_with(|| thread::available_parallelism().map_or(1, usize::from));
            (area / 32768).clamp(1, MAX_LANES).min(cores)
        }
        .min(bands.len());
        if let Some(shared) = shared
            && pooled
            && count > 1
        {
            if let Err(error) = self.parallel(shared, count, pixels, depth, info) {
                self.pool = pool::Pool::default();
                return Err(error);
            }
        } else {
            self.pool.resize(0)?;
            self.lanes.resize_with(count, Lane::default);
            let pass = Pass { frame, scene };
            let frame = &pass;
            if count == 1 {
                self.lanes[0].draw(frame, bands.start * BAND, pixels, depth, info);
            } else {
                let block = width * BAND;
                let mut shares: [Vec<_>; MAX_LANES] = Default::default();
                let mut depth = depth.chunks_mut(block);
                let mut info = info.chunks_mut(block);
                let mut turns = (0..count).cycle();
                for (band, rgba) in bands.zip(pixels.chunks_mut(block * 4)) {
                    let (z, meta) = (depth.next().unwrap_or_default(), info.next().unwrap_or_default());
                    if frame.active(band)
                        && let Some(turn) = turns.next()
                    {
                        shares[turn].push((band * BAND, rgba, z, meta));
                    } else {
                        rgba.as_chunks_mut::<4>().0.fill(frame.clear.to_le_bytes());
                    }
                }
                thread::scope(|scope| -> Result<(), Error> {
                    let (own, others) = self.lanes.split_at_mut(1);
                    let [first, rest @ ..] = shares;
                    let draw = |lane: &mut Lane, share: Vec<_>| {
                        for (top, rgba, z, meta) in share {
                            lane.draw(frame, top, rgba, z, meta);
                        }
                    };
                    for (lane, share) in others.iter_mut().zip(rest).filter(|(_, share)| !share.is_empty()) {
                        thread::Builder::new()
                            .spawn_scoped(scope, move || draw(lane, share))
                            .map_err(|_| Error::Worker)?;
                    }
                    draw(&mut own[0], first);
                    Ok(())
                })?;
            }
        }
        if progressive && !ascii {
            let frame = Arc::get_mut(&mut self.frame).ok_or(Error::Worker)?;
            if let Some((bands, per_draw)) = frame.finer_bands() {
                self.refinement = Some(Refinement {
                    scene: Scene { view: scene.view.clone(), detail: scene.detail.clone(), ..Scene::default() },
                    bands,
                    per_draw,
                    raw: if unfiltered { Vec::new() } else { pixels.to_vec() },
                });
            }
        }
        Self::finish(&mut self.vignette, scene, width, height, pixels)?;
        self.unfiltered = unfiltered.then_some(mode);
        Ok(())
    }

    fn finish_rows(
        vignette: &mut vignette::Vignette,
        scene: &Scene,
        width: usize,
        height: usize,
        top: usize,
        bottom: usize,
        pixels: &mut [u8],
    ) -> Result<(), Error> {
        let ascii = scene.view.ascii;
        if !ascii && scene.view.vignette.is_finite() && scene.view.vignette > 0. {
            if !vignette.apply_rows(scene.view.vignette, width, height, top, bottom, pixels) {
                return Err(Error::Limit);
            }
        } else {
            *vignette = Default::default();
        }
        Ok(())
    }

    fn finish(
        vignette: &mut vignette::Vignette,
        scene: &Scene,
        width: usize,
        height: usize,
        pixels: &mut [u8],
    ) -> Result<(), Error> {
        let ascii = scene.view.ascii;
        if !ascii {
            if let Some(layer) = &scene.detail.sprites_behind {
                layer.composite(pixels, false)?;
            }
            if let Some(layer) = &scene.detail.sprites_in_front {
                layer.composite(pixels, true)?;
            }
        }
        if !ascii && scene.view.vignette.is_finite() && scene.view.vignette > 0. {
            if !vignette.apply(scene.view.vignette, width, height, pixels) {
                return Err(Error::Limit);
            }
        } else {
            *vignette = Default::default();
        }
        Ok(())
    }

    fn image(&self) -> Image<'_> {
        let ascii = self.frame.ascii;
        Image {
            width: self.frame.width,
            height: self.frame.height,
            pixels: &self.pixels,
            depth: &self.depth,
            info: &self.info,
            sets: if ascii { &self.ascii_sets.sets } else { &[] },
            tints: if ascii { &self.ascii_sets.tints } else { &[] },
        }
    }
}

#[inline(always)]
fn ascii_info(style: u8, set: u8, eye: [f32; 3], world: [f32; 3], normal: [f32; 3]) -> [u8; 4] {
    use math::{dot, sub};
    let delta = sub(eye, world);
    let distance = dot(delta, delta).sqrt();
    let length = dot(normal, normal).max(1e-8).sqrt();
    let facing = dot(normal.map(|x| x / length), [0.36, 0.8, 0.48]) * 0.5 + 0.5;
    let byte = |x: f32| (math::part(x) * 255. + 8_388_608.).to_bits() as u8;
    [byte(distance / (distance + 8.)), style, set, byte(facing)]
}
