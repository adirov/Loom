use crate::{
    Frame,
    geometry::Edges,
    list::{Error, Revision},
    runtime::Snapshot,
    turns::OpenTurns,
};
use loom_raster_3d::Renderer;
pub use loom_raster_3d::{GrassBlade, Texture as PanelTexture};
pub use loom_scene_3d::{Alphabet, ParticleSettings, particle_budget};
pub use loom_scene_3d::{Dust, Meadow};
pub use loom_runtime::display::ShaderGlyphAtlas;
use loom_runtime::{
    display::{Effect, ShaderTexture, Step, TextureFilter, TextureSource},
    layout::tree::Kind,
    model::Value,
    session::Session,
    values::Values,
};
pub use loom_scene_3d::{Emitter, EmitterSpec, Instance as EmitterInstance, Terrain, demo_model, Submesh};
pub type ModelLibrary = loom_scene_3d::Assets<loom_model_poses::Model<'static>>;
pub use loom_scene_3d::{AtlasCell, FillPicture, GlyphAtlas, ModelResource, DocumentScene, Trust};
use loom_scene_3d::{Driver, FillPictures, NoPhysics, Rest};
use std::sync::{Arc, Mutex};
mod world;
pub mod metal;
mod preview;
pub use preview::model_pixels;
mod ascii;
pub use ascii::GlyphMask;
use world::{Live, World};

pub type GlyphAtlasBuilder = fn(&ShaderGlyphAtlas, f64) -> Option<GlyphAtlas>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NamedTexture<'a> {
    pub consumer: u32,
    pub id: &'a str,
    pub is_reduced: bool,
    pub asset: Option<[f64; 2]>,
}

#[derive(Default)]
pub struct ShownTexture {
    pub picture: Option<FillPicture>,
    pub is_moving: bool,
    pub is_awaited: bool,
}

pub struct SceneImage {
    pub instance: u32,
    pub width: usize,
    pub height: usize,
    pub pixels: Arc<[u8]>,
}

#[derive(Default)]
struct SceneInputs(Vec<u8>);

impl SceneInputs {
    fn push(&mut self, bytes: &[u8]) -> Option<()> {
        if bytes.len() > (1 << 20) - self.0.len() {
            return None;
        }
        self.0.extend_from_slice(bytes);
        Some(())
    }

    fn string(&mut self, text: &str) -> Option<()> {
        self.push(&text.len().to_le_bytes())?;
        self.push(text.as_bytes())
    }

    fn value(&mut self, values: Values<'_>, value: Value, depth: usize) -> Option<()> {
        if depth == 0 {
            return None;
        }
        match value {
            Value::Null => self.push(&[0]),
            Value::Bool(b) => self.push(&[1, b as u8]),
            Value::Int(n) => {
                self.push(&[2])?;
                self.push(&n.to_le_bytes())
            }
            Value::Double(n) => {
                self.push(&[3])?;
                self.push(&n.to_le_bytes())
            }
            Value::String(id) => {
                self.push(&[4])?;
                self.string(values.string(id).ok()?)
            }
            Value::List(range) => {
                let items = values.list(range).ok()?;
                self.push(&[5])?;
                self.push(&items.len().to_le_bytes())?;
                for &item in items {
                    self.value(values, item, depth - 1)?;
                }
                Some(())
            }
            Value::Record(id) => {
                let (keys, fields) = values.record(id).ok()?;
                self.push(&[6])?;
                self.push(&keys.len().to_le_bytes())?;
                for (&key, &item) in keys.iter().zip(fields) {
                    self.string(values.string(key).ok()?)?;
                    self.value(values, item, depth - 1)?;
                }
                Some(())
            }
            Value::Spans(_) => None,
        }
    }

    fn capture(&mut self, snapshot: &Snapshot<'_, '_>, root: usize) -> Option<()> {
        self.0.clear();
        self.push(&[snapshot.layout.theme.dark as u8])?;
        let session = snapshot.session;
        for (index, instance) in session.instances().iter().enumerate().skip(root) {
            if index != root && instance.parent.is_none_or(|p| (p as usize) < root) {
                break;
            }
            self.push(&instance.identity.0.to_le_bytes())?;
            let parent = if index == root {
                u32::MAX
            } else {
                instance
                    .parent
                    .map_or(u32::MAX, |p| (p as usize).saturating_sub(root) as u32)
            };
            self.push(&parent.to_le_bytes())?;
            self.push(&[instance.kind])?;
            let props = instance.properties.slice(session.properties())?;
            if index == root {
                let value = props
                    .iter()
                    .rev()
                    .find(|p| p.key == loom_runtime::layout::style::key::SCENE3D && p.action.is_none())
                    .map_or(Value::Null, |p| p.value);
                self.value(session.values(), value, 64)?;
            } else {
                self.push(&props.len().to_le_bytes())?;
                for prop in props {
                    if prop.key == loom_runtime::layout::style::key::PANEL3D {
                        return None;
                    }
                    self.push(&prop.key.to_le_bytes())?;
                    self.value(session.values(), prop.value, 64)?;
                }
            }
        }
        Some(())
    }
}

struct SceneClock {
    last: f64,
    interval: f64,
}

impl SceneClock {
    fn tick(&mut self, now: f64) -> f64 {
        let elapsed = now - self.last;
        if elapsed < self.interval * 0.9 {
            return 0.;
        }
        self.last = now;
        elapsed
    }

    fn painted(&mut self, now: f64, seconds: f64, capture: bool) {
        let limit = if capture { 60. } else { 0.5 / seconds.max(1e-6) };
        let rate = [60., 30., 20., 10.]
            .into_iter()
            .find(|&rate| rate <= limit)
            .unwrap_or_else(|| 10. / (10. / limit).ceil());
        if self.interval != 1. / rate {
            self.interval = 1. / rate;
            self.last = now;
        }
    }
}

#[inline(never)]
fn new_document(trust: Trust) -> Box<DocumentScene> {
    Box::new(DocumentScene::new(trust))
}

fn new_scene(session: &Session<'_>) -> Live {
    let trust = match session.trust() {
        loom_runtime::model::Trust::App => Trust::App,
        loom_runtime::model::Trust::User => Trust::User,
        loom_runtime::model::Trust::Untrusted => Trust::Untrusted,
    };
    Live {
        document: new_document(trust),
        draw: None,
        clock: SceneClock { last: 0., interval: 0. },
        size: [0.; 2],
        moved: false,
        lively: false,
        raster_motion: false,
        more: false,
        host_ticks: false,
        pending: None,
        fixed: None,
        origin: [0.; 2],
        press: None,
        hover: String::new(),
    }
}

pub fn opening_scene(session: &Session<'_>, instance: usize, frame: Frame) -> Option<Arc<dyn loom_runtime::host::SceneHost>> {
    if frame.width <= 0. || frame.height <= 0. { return None; }
    let mut world = new_scene(session);
    world.size = [frame.width as f32, frame.height as f32];
    world.document.frame_session(session, 0, instance, 0., world.size, &mut NoPhysics, &mut Rest).ok()?;
    Some(Arc::new(World(Mutex::new(world))))
}

struct Retained {
    visible: bool,
    inputs: SceneInputs,
    drawn: Option<Drawn>,
    identity: u64,
    world: Arc<World>,
    alone: bool,
    raster: Renderer,
    ascii: Option<Box<ascii::Pass>>,
    sprites: Vec<String>,
    models: usize,
    dark: bool,
}

struct Drawn {
    pixels: Arc<[u8]>,
    time: f64,
    is_rough: bool,
}

pub struct DocumentEffect {
    pub name: Arc<str>,
    pub words: Vec<u32>,
    pub reaches: bool,
}

#[derive(Default)]
pub struct ScenePictures {
    pub glyph_mask: Option<GlyphMask>,
    pub glyph_atlas: Option<GlyphAtlasBuilder>,
    pub direct_glyph_atlas: bool,
    pub draw_seconds: Option<f64>,
    pub leaves_files: bool,
    pub models: Vec<(String, Arc<ModelResource>)>,
    revision: Option<(Revision, u64)>,
    session: Option<u64>,
    has_scene3d: bool,
    native_3d: bool,
    fills_active: bool,
    awaits: bool,
    sharpens: bool,
    retained: Vec<Retained>,
    scratch: SceneInputs,
    fills: loom_scene_3d::DocumentFills,
    atlases: Vec<(ShaderGlyphAtlas, u64, Option<GlyphAtlas>)>,
    images: Vec<SceneImage>,
    effects: Vec<DocumentEffect>,
}

fn dimensions(frame: Frame, scale: f64) -> Option<[usize; 2]> {
    let w = frame.width * scale;
    let h = frame.height * scale;
    if !w.is_finite() || !h.is_finite() || w < 1. || h < 1. {
        return None;
    }
    let fit = (2048. / w.max(h)).min(1.);
    Some([w, h].map(|n| (n * fit).round().max(1.) as usize))
}

impl ScenePictures {
    pub fn raster_bytes(&self) -> usize {
        self.retained.iter().map(|scene| scene.raster.bytes()).sum()
    }

    pub fn images(&self) -> &[SceneImage] {
        &self.images
    }

    pub fn effects(&self) -> &[DocumentEffect] {
        &self.effects
    }

    pub fn scene_effects(&self) -> Vec<crate::bindings::SceneEffect> {
        self.effects
            .iter()
            .filter_map(|effect| {
                let program = crate::shader_code::Program::new(&effect.words)?;
                (program.work_per_pixel() <= crate::shader_code::MOST_EFFECT_WORK).then(|| {
                    crate::bindings::SceneEffect {
                        name: effect.name.clone(),
                        program: 0,
                        words: effect.words.as_slice().into(),
                        reaches: effect.reaches,
                    }
                })
            })
            .collect()
    }

    fn keep_effect(&mut self, session: &Session<'_>, name: &Arc<str>) {
        if self.effects.iter().any(|effect| effect.name == *name) {
            return;
        }
        let (words, reaches) = self.fills.effect(session, name).unwrap_or_default();
        self.effects.push(DocumentEffect { name: name.clone(), words, reaches });
    }

    pub fn independent(&self, snapshot: &Snapshot<'_, '_>, index: usize) -> Option<f64> {
        let instance = self.images.get(index)?.instance as usize;
        let identity = snapshot.session.instances().get(instance)?.identity.0;
        let state = self.retained.iter().find(|r| r.identity == identity && r.alone)?;
        let world = state.world.0.lock().ok()?;
        (world.lively && !world.document.driver.paused && !world.moved && !state.raster.refining())
            .then_some(world.clock.interval)
    }

    pub fn step(&mut self, snapshot: &Snapshot<'_, '_>, index: usize, now: f64) -> Option<f64> {
        if !now.is_finite() || self.revision?.0 != Revision::from(snapshot) { return None; }
        let interval = self.independent(snapshot, index);
        let image = self.images.get_mut(index)?;
        let instance = image.instance as usize;
        let identity = snapshot.session.instances().get(instance)?.identity.0;
        let state = self.retained.iter_mut().find(|r| r.identity == identity)?;
        let mut world = state.world.0.lock().ok()?;
        if !world.lively { return Some(f64::INFINITY); }
        let interval = interval?;
        let elapsed = world.clock.tick(now);
        if elapsed <= 0. { return Some(interval); }
        let size = world.size;
        let drawn = world.document.frame(snapshot, instance, elapsed, size, &mut NoPhysics, &mut Rest).ok()?;
        let start = std::time::Instant::now();
        let time = drawn.picture.detail.time;
        let lively = drawn.lively;
        let next = state.raster.draw_progressive(drawn.picture, image.width, image.height).ok()?;
        image.pixels = Arc::from(next.pixels);
        state.drawn = Some(Drawn { pixels: image.pixels.clone(), time, is_rough: state.raster.refining() });
        world.clock.painted(now, self.draw_seconds.unwrap_or_else(|| start.elapsed().as_secs_f64()), false);
        world.lively = lively;
        Some(if lively { world.clock.interval } else { f64::INFINITY })
    }

    pub fn needs_draw(&self) -> bool {
        self.retained.iter().any(|r| r.world.0.lock().is_ok_and(|w| w.moved))
    }

    pub fn refining(&self) -> bool {
        self.sharpens || self.retained.iter().any(|r| r.raster.refining())
    }

    pub fn await_sprite(&mut self) {
        self.revision = None;
        self.awaits = true;
    }

    pub fn awaits(&self) -> bool {
        self.awaits
    }

    pub fn prepare(&mut self, snapshot: &Snapshot<'_, '_>, scale: f64) -> Result<bool, Error> {
        self.prepare_frame(snapshot, scale, false)
    }

    pub fn prepare_frame(&mut self, snapshot: &Snapshot<'_, '_>, scale: f64, capture: bool) -> Result<bool, Error> {
        self.prepare_panels(snapshot, scale, capture, |_, _| Ok(None))
    }

    pub fn prepare_panels(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        scale: f64,
        capture: bool,
        panel: impl FnMut(usize, f64) -> Result<Option<PanelTexture>, Error>,
    ) -> Result<bool, Error> {
        self.prepare_with_sprites(snapshot, scale, capture, panel, |_| None, |_| Ok(None))
    }

    fn atlas(&mut self, spec: &ShaderGlyphAtlas, scale: f64) -> Option<GlyphAtlas> {
        let builder = self.glyph_atlas?;
        let key_scale = scale.to_bits();
        if let Some(pos) = self
            .atlases
            .iter()
            .position(|(cached, s, _)| *s == key_scale && cached == spec)
        {
            return self.atlases[pos].2.clone();
        }
        let built = builder(spec, scale);
        if self.atlases.len() >= 64 {
            self.atlases.remove(0);
        }
        self.atlases.push((spec.clone(), key_scale, built.clone()));
        built
    }

    pub fn prepare_with_sprites(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        scale: f64,
        capture: bool,
        mut panel: impl FnMut(usize, f64) -> Result<Option<PanelTexture>, Error>,
        mut sprite: impl FnMut(&str) -> Option<PanelTexture>,
        mut named_texture: impl FnMut(NamedTexture<'_>) -> Result<Option<ShownTexture>, Error>,
    ) -> Result<bool, Error> {
        let stamp = (Revision::from(snapshot), scale.to_bits());
        let native = snapshot.session.native_3d() && !capture;
        if self.revision == Some(stamp) && self.native_3d == native && !self.refining() && !self.needs_draw() {
            return Ok(false);
        }
        self.revision = None;
        self.awaits = false;
        self.sharpens = false;
        self.images.clear();
        self.native_3d = native;
        for state in &mut self.retained {
            state.visible = false;
        }
        if self.session != Some(snapshot.session_id) {
            self.retained.clear();
            self.fills = Default::default();
            self.effects.clear();
            self.session = Some(snapshot.session_id);
            self.has_scene3d = snapshot
                .session
                .document()
                .tree
                .nodes
                .iter()
                .any(|node| node.kind == Kind::Scene3D as u8);
            self.fills_active = false;
        }
        if let Some(scene) = snapshot.display.drawing() {
            if scene.shaders.is_empty() && !self.has_scene3d {
                if self.fills_active {
                    self.fills.begin(snapshot.session);
                    self.fills_active = false;
                }
            } else {
                let mut turns = OpenTurns::default();
                let window = Edges { left: 0., top: 0., right: snapshot.viewport.width, bottom: snapshot.viewport.height };
                let mut containers = None;
                let mut composed_until = 0;
                if !scene.shaders.is_empty() || self.fills_active {
                    self.fills.begin(snapshot.session);
                    self.fills_active = !scene.shaders.is_empty();
                }
                let mut prepare = |index: usize, cmd: &loom_runtime::display::Command| -> Result<(), Error> {
                if let Step::Group { effect: Effect::Shader { shader, .. }, .. } = cmd.step {
                    self.keep_effect(snapshot.session, &scene.shaders.get(shader as usize).ok_or(Error::Index)?.name);
                }
                turns.enter(scene, index);
                if let Step::Group { effect, end } = cmd.step && !matches!(effect,
                    Effect::Transform(_) | Effect::Viewport(_) | Effect::Clip(_)) {
                    composed_until = composed_until.max(end as usize);
                }
                if let Step::Shader { shell, shader } = cmd.step {
                    let magnitude = turns.scale(scene, snapshot.layout, window, scale);
                    let program = scene.shaders.get(shader as usize).ok_or(Error::Index)?;
                    if self.direct_glyph_atlas
                        && &*program.name == "atlas"
                        && program.glyph_atlas.as_ref().is_some_and(|spec| !spec.outline)
                        && program.textures[0].is_none()
                    {
                        return Ok(());
                    }
                    let size = [shell.frame.width, shell.frame.height];
                    let atlas = program
                        .glyph_atlas
                        .as_ref()
                        .and_then(|spec| self.atlas(spec, scale));
                    let element = snapshot.session.instances().get(cmd.instance as usize).map(|v| v.identity);
                    let mut pictures = FillPictures::default();
                    let mut shows_element = false;
                    for (shown, texture) in pictures.shown.iter_mut().zip(&program.textures) {
                        let Some(ShaderTexture { source, filter, .. }) = texture else { continue };
                        let (id, asset) = match source {
                            TextureSource::Element(id) => (id, None),
                            TextureSource::Asset(name) => (name, Some(FillPicture::asked(size, magnitude))),
                            TextureSource::Numbers { .. } => continue,
                        };
                        let is_reduced = *filter == TextureFilter::Trilinear;
                        if let Some(found) = named_texture(NamedTexture { consumer: cmd.element, id, is_reduced, asset })? {
                            *shown = found.picture;
                            pictures.is_moving |= found.is_moving;
                            self.awaits |= found.is_awaited;
                            shows_element |= asset.is_none();
                        }
                    }
                    if shows_element && self.fills.changes(element, program, size, magnitude, &pictures) {
                        pictures.is_moving = true;
                    }
                    self.sharpens |= shows_element && pictures.is_moving && !program.moving;
                    let before = self.fills.draws;
                    if let Some(image) = self.fills.render_with_pictures(
                        snapshot.session,
                        element,
                        program,
                        size,
                        magnitude,
                        atlas.as_ref(),
                        &pictures,
                    ) {
                        if before != self.fills.draws {
                            scene.fill_draws.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                        self.images.push(SceneImage {
                            instance: cmd.instance,
                            width: image.width,
                            height: image.height,
                            pixels: image.pixels,
                        });
                    }
                    return Ok(());
                }
                let Step::Control {
                    kind: Kind::Scene3D,
                    frame,
                } = cmd.step
                else {
                    return Ok(());
                };
                if self.leaves_files && DocumentScene::needs_files(snapshot.session, cmd.instance as usize) {
                    return Ok(());
                }
                let magnitude = turns.scale(scene, snapshot.layout, window, scale);
                let Some([width, height]) = dimensions(frame, magnitude) else {
                    return Ok(());
                };
                let roots = containers.get_or_insert_with(|| {
                    DocumentScene::containers(
                        snapshot.session,
                        0,
                        self.retained.first().map(|r| r.identity),
                        Driver::MAX_SCENES,
                    )
                });
                self.retained.retain(|r| roots.iter().any(|&i| {
                    snapshot.session.instances().get(i).is_some_and(|v| v.identity.0 == r.identity)
                }));
                if !roots.contains(&(cmd.instance as usize)) {
                    return Ok(());
                }
                let identity = snapshot
                    .session
                    .instances()
                    .get(cmd.instance as usize)
                    .ok_or(Error::Index)?
                    .identity
                    .0;
                let now = scene.frame_time().unwrap_or(0.);
                let slot = self.retained.iter().position(|r| r.identity == identity);
                let i = slot.unwrap_or_else(|| {
                    let origin = snapshot.layout.element_origin(cmd.element);
                    let world = snapshot.session.opening_scene(identity)
                        .and_then(|world| (world as Arc<dyn std::any::Any + Send + Sync>).downcast::<World>().ok())
                        .unwrap_or_else(|| Arc::new(World(Mutex::new(new_scene(snapshot.session)))));
                    if let Ok(mut live) = world.0.lock() {
                        live.document.mount(snapshot.session_id);
                        live.clock.last = now;
                        live.origin = origin;
                    }
                    self.retained.push(Retained {
                        visible: false,
                        inputs: SceneInputs::default(),
                        alone: false,
                        drawn: None,
                        identity,
                        raster: Renderer::default(),
                        ascii: None,
                        sprites: Vec::new(),
                        models: 0,
                        dark: snapshot.layout.theme.dark,
                        world,
                    });
                    self.retained.len() - 1
                });
                let state = &mut self.retained[i];
                state.visible = true;
                let mut world = state.world.0.lock().map_err(|_| Error::Resource)?;
                let world = &mut *world;
                if native && state.drawn.take().is_some() {
                    state.raster = Renderer::default();
                    state.ascii = None;
                }
                if !native {
                    world.draw = None;
                }
                let size = [frame.width as f32, frame.height as f32];
                for (name, model) in self.models.iter().skip(state.models) {
                    world.document.model_resource(name, Some(model.clone())).map_err(|_| Error::Resource)?;
                    world.moved = true;
                }
                state.models = self.models.len();
                let elapsed = world.clock.tick(now);
                let mut is_captured = false;
                let is_same = !std::mem::take(&mut world.moved)
                    && !state.inputs.0.is_empty()
                    && (elapsed == 0. || !world.lively)
                    && size == world.size
                    && world.document.driver.raster_size == Some([width, height])
                    && {
                        is_captured = self.scratch.capture(snapshot, cmd.instance as usize).is_some();
                        is_captured
                    }
                    && self.scratch.0 == state.inputs.0;
                world.document.driver.native_surface = native;
                world.document.driver.glyphs_available = native || self.glyph_mask.is_some();
                world.document.driver.glyph_mask = self.glyph_mask;
                world.document.driver.raster_size = Some([width, height]);
                world.size = size;
                world.origin = snapshot.layout.element_origin(cmd.element);
                let panels: Vec<_> = {
                    let drawn = world
                        .document
                        .frame(
                            snapshot,
                            cmd.instance as usize,
                            elapsed,
                            size,
                            &mut NoPhysics,
                            &mut Rest,
                        )
                        .map_err(|_| Error::Resource)?;
                    drawn
                        .panels
                        .iter()
                        .filter(|v| v.pixels.is_some())
                        .map(|v| (v.id, v.element, v.scale))
                        .collect()
                };
                if state.dark != snapshot.layout.theme.dark {
                    for old in state.sprites.drain(..) {
                        world.document.driver.texture(&old, None);
                    }
                    state.dark = snapshot.layout.theme.dark;
                }
                let mut wanted: Vec<String> = Vec::new();
                for name in world.document.emitter_images().chain(world.document.gloss_images()) {
                    if !wanted.iter().any(|existing| existing == name) {
                        wanted.push(name.to_owned());
                    }
                }
                let mut has_other_sprites = false;
                state.sprites.retain(|old| {
                    let keep = wanted.iter().any(|name| name == old);
                    if !keep {
                        world.document.driver.texture(old, None);
                        has_other_sprites = true;
                    }
                    keep
                });
                for name in wanted {
                    if !state.sprites.iter().any(|loaded| loaded == &name)
                        && let Some(tex) = sprite(&name)
                    {
                        world.document.driver.texture(&name, Some(&tex));
                        state.sprites.push(name);
                        has_other_sprites = true;
                    }
                }
                let independent = index >= composed_until && panels.is_empty() && state.sprites.is_empty() && state.models == 0 && world.fixed.is_none() && !world.host_ticks;
                if !panels.is_empty() {
                    let mut pictures = Vec::with_capacity(panels.len());
                    for (id, element, scale) in panels {
                        pictures.push((id, panel(element, scale)?));
                    }
                    for (id, picture) in &pictures {
                        world.document.driver.panel_pictures(&[(*id, picture.as_ref())]);
                    }
                }
                let drawn = world
                    .document
                    .frame(
                        snapshot,
                        cmd.instance as usize,
                        0.,
                        size,
                        &mut NoPhysics,
                        &mut Rest,
                    )
                    .map_err(|_| Error::Resource)?;
                let start = std::time::Instant::now();
                let lively = drawn.lively;
                state.alone = independent && !drawn.snapshot.has_bodies() && !drawn.picture.view.ascii && !drawn.reads_time &&
                    !["tick", "fixedTick", "animationEvent", "hover3d", "contact3d", "collision3d"].iter().any(|h| snapshot.session.has_handler(h));
                let is_same = is_same && (elapsed == 0. || !lively);
                if native {
                    let picture = drawn.picture;
                    let motion = picture.view.clouds_moving && picture.view.light.clouds.is_some()
                        || picture.detail.grass.iter().any(|field| field.sway != 0.);
                    world.lively = lively || motion;
                    world.raster_motion = motion;
                    if is_same && world.draw.is_some() && !has_other_sprites && !drawn.reads_time {
                        return Ok(());
                    }
                    let draw = world.draw.get_or_insert_with(Default::default);
                    let tilt = if picture.view.ascii { None } else {
                        DocumentScene::tilt_shift(snapshot.session, cmd.instance as usize, width as f32 / size[0])
                    };
                    draw.encode_with_glyphs(picture, [width, height], tilt, drawn.glyph_scalars)
                        .map_err(|_| Error::Resource)?;
                    if picture.view.ascii {
                        let ascii = drawn.ascii.ok_or(Error::Resource)?;
                        let grid = ascii.grid;
                        draw.ascii([grid.cell, grid.size, grid.scene], ascii.fog, picture, &ascii.rects, ascii.level, |bytes| {
                            ascii.style.write(bytes)
                        }).map_err(|_| Error::Resource)?;
                    }
                    world.clock.painted(now, self.draw_seconds.unwrap_or_else(|| start.elapsed().as_secs_f64()), capture);
                    state.inputs.0.clear();
                    if is_captured || self.scratch.capture(snapshot, cmd.instance as usize).is_some() {
                        std::mem::swap(&mut state.inputs, &mut self.scratch);
                    }
                    return Ok(());
                }
                let refine = is_same && state.raster.refining() && !drawn.picture.view.ascii;
                let time = drawn.picture.detail.time;
                let kept = state.drawn.as_ref().filter(|old| {
                    is_same
                        && !refine
                        && !has_other_sprites
                        && (old.is_rough || !drawn.reads_time || old.time == time)
                });
                let is_kept = kept.is_some();
                let pixels = if let Some(old) = kept {
                    old.pixels.clone()
                } else if drawn.picture.view.ascii {
                    state.ascii.get_or_insert_with(Default::default).draw(
                        &mut state.raster, drawn.picture, [width, height],
                        drawn.ascii.ok_or(Error::Resource)?,
                        self.glyph_mask.ok_or(Error::Resource)?,
                    )?
                } else {
                    state.ascii = None;
                    let image = if refine {
                        state.raster.refine_with_sprites(drawn.picture)
                    } else {
                        state.raster.draw_progressive(drawn.picture, width, height)
                    }
                    .map_err(|_| Error::Resource)?;
                    Arc::from(image.pixels)
                };
                let duration = start.elapsed().as_secs_f64();
                world.raster_motion = state.raster.animates_grass() || state.raster.animates_clouds();
                world.lively = lively || world.raster_motion;
                if !is_kept && (!refine || state.raster.refining()) {
                    world.clock.painted(now, self.draw_seconds.unwrap_or(duration), capture);
                }
                if !is_kept {
                    let is_rough = refine || state.raster.refining();
                    state.drawn = Some(Drawn { pixels: pixels.clone(), time, is_rough });
                }
                if !refine && !is_kept {
                    state.inputs.0.clear();
                    if is_captured || self.scratch.capture(snapshot, cmd.instance as usize).is_some() {
                        std::mem::swap(&mut state.inputs, &mut self.scratch);
                    }
                }
                    self.images.push(SceneImage {
                        instance: cmd.instance,
                        width,
                        height,
                        pixels,
                    });
                Ok(())
                };
                let mut failure = None;
                for (index, cmd) in scene.commands.iter().enumerate() {
                    if let Err(error) = prepare(index, cmd) {
                        failure.get_or_insert(error);
                    }
                }
                if let Some(error) = failure { return Err(error); }
            }
        }
        self.retained.retain(|r| r.visible);
        if let Some((first, others)) = self.retained.split_first() {
            let hosts = self.retained.iter().map(|state| {
                (state.identity, Arc::downgrade(&state.world) as std::sync::Weak<dyn loom_runtime::host::SceneHost>)
            }).collect();
            snapshot.session.bind_scenes(hosts).map_err(|_| Error::Resource)?;
            let more = self.refining() || others.iter().any(|other| {
                other.world.0.lock().is_ok_and(|w| w.lively && !w.document.driver.paused)
            });
            first.world.0.lock().map_err(|_| Error::Resource)?.more = more;
        }
        self.revision = (!self.awaits).then_some(stamp);
        Ok(true)
    }
}

#[test]
fn scene_clock_tracks_the_drawing_budget_and_keeps_fractional_steps() {
    let mut clock = SceneClock { last: 0., interval: 0. };
    for (seconds, rate) in [(0.008, 60.), (0.010, 30.), (0.020, 20.), (0.035, 10.), (0.120, 10. / 3.)] {
        clock.painted(1., seconds, false);
        assert_eq!(clock.interval, 1. / rate);
        assert_eq!(clock.tick(1. + 0.89 / rate), 0.);
        assert!((clock.tick(1. + 0.91 / rate) - 0.91 / rate).abs() < 1e-12);
    }
}

#[test]
fn capture_uses_the_frame_clock_independently_of_drawing_speed() {
    let mut clock = SceneClock { last: 0., interval: 0. };
    clock.painted(0., 0.25, true);
    assert_eq!(clock.tick(1. / 120.), 0.);
    assert_eq!(clock.tick(1. / 60.), 1. / 60.);
}
