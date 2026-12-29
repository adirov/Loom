use super::super::super::swap;
use crate::desktop::{media::runtime_samples::{copy, dimensions}, shader_fill};
use super::super::{Batch, DisplayList, Stage, runtime_batch, soft::panel};
use super::{Error, NativePage, Prepared, resources::{DecodedPicture, Face, NamedPictures, ShapedText}};
use crate::desktop::media::named_pictures::StandIns;
use loom_render::{
    Kind,
    bindings::SceneEffect,
    drawing::Step,
    list::TextLine,
    runtime::{Display, Grid, packed},
    scene_pictures::{AtlasCell, FillPicture, GlyphAtlas, NamedTexture, PanelTexture, ShaderGlyphAtlas, ShownTexture},
};
use loom_render::{runtime::Snapshot, scene_pictures::ScenePictures};
use std::sync::Arc;

const MOST_EFFECT_WORK: f32 = 2e7;
const MOST_TEXTURE_BYTES: usize = 32 << 20;
const MOST_NESTED_TEXTURES: usize = 4;

struct Program {
    id: u32,
    words: Vec<u32>,
}

impl Drop for Program {
    fn drop(&mut self) {
        shader_fill::loom_program_close(self.id);
    }
}

struct HeldTexture {
    source: u64,
    is_reduced: bool,
    display: Display,
    page: NativePage,
    panel: panel::KeptPanel,
    picture: Option<FillPicture>,
    turn: u64,
    changed: Option<u64>,
}

struct HeldAsset {
    name: String,
    is_reduced: bool,
    image: (u32, u32),
    picture: Option<FillPicture>,
    turn: u64,
}

#[derive(Default)]
struct ElementTextures {
    held: Vec<HeldTexture>,
    turn: u64,
    depth: usize,
}

#[derive(Default)]
pub(super) struct DesktopScenes {
    elements: ElementTextures,
    assets: Vec<HeldAsset>,
    programs: Vec<Program>,
    pub(super) frames: ScenePictures,
    textures: Vec<(DecodedPicture, Arc<[u8]>)>,
    shader_blocks: Vec<ShapedText>,
    uploaded: bool,
    refined: bool,
    generation: u64,
}

impl NativePage {
    pub fn proof_with_model(name: &str, data: &[u8]) -> Result<Self, String> {
        use loom_render::scene_pictures::{ModelLibrary, Trust};
        let model = ModelLibrary::default().asset(name, None, Some(data), Trust::App)
            .map_err(|error| format!("model {name}: {error:?}"))?;
        let mut page = Self { empty_secret_host: true, ..Self::default() };
        page.scenes.frames.models.push((name.to_owned(), model));
        Ok(page)
    }
}

impl DesktopScenes {
    pub fn restarted(&mut self) -> Self {
        let mut scenes = Self::default();
        scenes.elements.depth = self.elements.depth;
        scenes.frames.models = std::mem::take(&mut self.frames.models);
        scenes
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn parts(&self, snapshot: &Snapshot<'_, '_>, mut add: impl FnMut(usize, u32, f64)) {
        for (index, (texture, _)) in self.textures.iter().enumerate() {
            if let Some(delay) = self.frames.independent(snapshot, index) && let Ok(id) = texture.handle() {
                add(index, id, delay);
            }
        }
    }

    pub(super) fn step(&mut self, snapshot: &Snapshot<'_, '_>, index: usize, now: f64) -> Option<(u32, f64)> {
        let wait = self.frames.step(snapshot, index, now)?;
        let image = self.frames.images().get(index)?;
        let (texture, shown) = self.textures.get_mut(index)?;
        if !Arc::ptr_eq(shown, &image.pixels) {
            texture.replace(image.width as u32, image.height as u32, &image.pixels).ok()?;
            *shown = image.pixels.clone();
            self.generation = self.generation.wrapping_add(1);
        }
        Some((texture.handle().ok()?, wait))
    }

    pub fn refining(&self) -> bool {
        self.frames.refining()
    }

    pub fn awaits(&self) -> bool {
        self.frames.awaits()
    }

    pub fn prepare(
        &mut self,
        capture: bool,
        snapshot: &Snapshot<'_, '_>,
        pictures: &mut NamedPictures,
        handles: &mut Vec<(u32, u32)>,
        shader_text: &mut Vec<(u32, Vec<TextLine>)>,
        effects: &mut Vec<SceneEffect>,
        missing: &mut Option<String>,
    ) -> Result<(), Error> {
        let scale = snapshot.display.surface().ok_or(Error::Surface)?.1.density();
        #[cfg(feature = "capture")]
        { self.frames.draw_seconds = crate::desktop::window::SCENE_DRAW_SECONDS.get(); }
        self.frames.glyph_mask = Some(glyph_mask);
        self.frames.glyph_atlas = Some(glyph_atlas);
        self.frames.direct_glyph_atlas = true;
        let missing = std::cell::RefCell::new(missing);
        let (elements, assets) = (&mut self.elements, &mut self.assets);
        elements.turn += 1;
        let turn = elements.turn;
        let stands_in = pictures.stands_in.clone();
        let accent = packed(snapshot.layout.theme.token("accent"), 1.);
        let pictures = std::cell::RefCell::new(pictures);
        let mut awaiting = false;
        let updated =
            self.frames
                .prepare_with_sprites(
                    snapshot,
                    scale,
                    capture || !crate::desktop::window::plays_scenes(),
                    |instance, backing| {
                        texture(snapshot, instance, [scale, backing], capture, stands_in.clone(), &mut missing.borrow_mut()).map(Some)
                    },
                    |name| {
                        pictures
                            .borrow_mut()
                            .sprite(name, &mut awaiting)
                            .and_then(|(w, h, rgba)| PanelTexture::sprite(w, h, rgba).ok())
                    },
                    |asked| {
                        if let Some(size) = asked.asset {
                            let image = pictures.borrow_mut().texture(asked.id, size, scale, accent);
                            return Ok(Some(app_picture(assets, asked, image, turn)));
                        }
                        match elements.texture(snapshot, asked, scale, capture, stands_in.clone()) {
                            Err((name, error)) if capture => {
                                **missing.borrow_mut() = Some(name);
                                Err(error)
                            }
                            found => Ok(found.unwrap_or_default()),
                        }
                    },
                )?;
        if awaiting { self.frames.await_sprite(); }
        if self.textures.first().is_some_and(|(texture, _)| texture.handle().is_err()) {
            self.textures.clear();
            self.uploaded = false;
        }
        if !updated {
            elements.turn -= 1;
            if self.uploaded {
                return Ok(());
            }
        }
        elements.close();
        assets.retain(|held| held.turn == elements.turn);
        self.uploaded = false;
        effects.clear();
        let mut programs_changed = false;
        for (index, effect) in self.frames.effects().iter().enumerate() {
            let changed = self.programs.get(index).is_none_or(|program| program.words != effect.words);
            if changed {
                self.programs.truncate(index);
                self.programs.push(Program {
                    id: shader_fill::loom_program_open(effect.words.as_slice().into()),
                    words: effect.words.clone(),
                });
            }
            let program = self.programs[index].id;
            if program > 0 && shader_fill::loom_program_cost(program) <= MOST_EFFECT_WORK {
                programs_changed |= changed;
                effects.push(SceneEffect {
                    name: effect.name.clone(),
                    program,
                    words: effect.words.as_slice().into(),
                    reaches: effect.reaches,
                });
            }
        }
        self.programs.truncate(self.frames.effects().len());
        handles.clear();
        shader_text.clear();
        self.shader_blocks.clear();
        if let Some(scene) = snapshot.display.drawing() {
            for cmd in &scene.commands {
                let Step::Shader { shell, shader } = cmd.step else {
                    continue;
                };
                let program = scene.shaders.get(shader as usize).ok_or(Error::Index)?;
                if &*program.name != "atlas" || program.textures[0].is_some() {
                    continue;
                }
                let (Some(atlas), Some(instances)) = (
                    program.glyph_atlas.as_ref().filter(|spec| !spec.outline),
                    program.instances.as_deref(),
                ) else {
                    continue;
                };
                let arg = program.arguments[0];
                let ink = if arg[3] > 0. {
                    arg.map(f64::from)
                } else {
                    [1., 1., 1., 1.]
                };
                let tint = packed(ink, 1.);
                let face = atlas_face(atlas, tint);
                let mut glyph_handles: std::collections::HashMap<&str, u32> = std::collections::HashMap::new();
                let mut lines = Vec::new();
                for instance in instances {
                    let v = instance.values;
                    let scale = f64::from(v[4]);
                    let opacity = f64::from(v[6]).clamp(0., 1.);
                    if opacity <= 0.
                        || scale != 1.
                        || v[2] != 0.
                        || v[3] != 0.
                        || v[5] != 0.
                        || !v[..7].iter().all(|c| c.is_finite() && f64::from(*c).abs() <= 1_000_000.)
                    {
                        continue;
                    }
                    let glyph = if let Some(name) = instance.glyph.as_deref() {
                        if !atlas.glyphs.iter().any(|known| &**known == name) {
                            continue;
                        }
                        name
                    } else {
                        let Some(name) = atlas.glyphs.get(usize::from(instance.cell)) else {
                            continue;
                        };
                        &**name
                    };
                    let block = if let Some(&handle) = glyph_handles.get(glyph) {
                        handle
                    } else {
                        let shaped = super::desktop_counter::single(glyph, face, 0.)?;
                        let handle = shaped.handle();
                        self.shader_blocks.push(shaped);
                        glyph_handles.insert(glyph, handle);
                        handle
                    };
                    lines.push(TextLine {
                        block,
                        line: 0,
                        x: (shell.frame.x + f64::from(v[0])) as f32,
                        baseline: (shell.frame.y + f64::from(v[1])) as f32,
                        scale: 1.,
                        opacity: opacity as f32,
                        tint: Some(tint),
                    });
                }
                if !lines.is_empty() {
                    shader_text.push((cmd.instance, lines));
                }
            }
        }
        let refines = self.frames.refining();
        let in_strips = std::mem::replace(&mut self.refined, refines) || refines;
        let images = self.frames.images();
        for (index, image) in images.iter().enumerate() {
            let [w, h] = [image.width as u32, image.height as u32];
            let show = |texture: &DecodedPicture| match in_strips {
                true => texture.replace_in_strips(w, h, &image.pixels),
                false => texture.replace(w, h, &image.pixels),
            };
            if let Some((texture, shown)) = self.textures.get_mut(index) {
                if !Arc::ptr_eq(shown, &image.pixels) {
                    show(texture)?;
                    *shown = image.pixels.clone();
                }
            } else {
                let texture = DecodedPicture::create();
                show(&texture)?;
                self.textures.push((texture, image.pixels.clone()));
            }
            handles.push((image.instance, self.textures[index].0.handle()?));
        }
        self.textures.truncate(images.len());
        self.uploaded = true;
        if !handles.is_empty() || !shader_text.is_empty() || programs_changed {
            self.generation = self.generation.wrapping_add(1);
        }
        Ok(())
    }
}

struct PanelStage(Stage);

impl Drop for PanelStage {
    fn drop(&mut self) {
        swap(&mut self.0);
    }
}

impl HeldTexture {
    fn draw(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        element: u32,
        scale: f64,
        capture: bool,
        stands_in: Option<StandIns>,
        depth: usize,
    ) -> Result<Option<panel::PanelPicture>, (String, Error)> {
        let failed = |error| ("element texture".to_owned(), error);
        let Some(size) = self.display.show_texture(snapshot.layout, element, Grid { factor: 1., backing: scale }) else {
            return Err(failed(Error::Limit));
        };
        let [width, height] = [size.width, size.height].map(|side| (side * scale).ceil());
        if !(width >= 1. && height >= 1.) || !FillPicture::fits(width as usize, height as usize) {
            return Ok(None);
        }
        if holds_scene(&self.display) {
            return Err(failed(Error::Resource));
        }
        if self.page.empty_secret_host != capture {
            self.page = NativePage { empty_secret_host: capture, ..NativePage::default() };
        }
        self.page.scenes.elements.depth = depth + 1;
        self.page.pictures.stands_in = stands_in;
        let inner = Snapshot { display: &self.display, ..*snapshot };
        self.page.prepare_resources(&inner, capture)?;
        let prepared = self.page.resources.scene(&inner, Prepared::default());
        let mut stage = PanelStage(Stage { scale: scale as f32, ..Stage::default() });
        swap(&mut stage.0);
        self.panel.begin((width / scale) as f32, (height / scale) as f32);
        let mut batch = Batch::new(DisplayList::default(), false);
        runtime_batch::submit(prepared.frame(), &mut batch, None).map_err(failed)?;
        Ok(self.panel.finish(scale as f32))
    }
}

impl ElementTextures {
    fn texture(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        asked: NamedTexture<'_>,
        scale: f64,
        capture: bool,
        stands_in: Option<StandIns>,
    ) -> Result<Option<ShownTexture>, (String, Error)> {
        let Some(element) = snapshot.layout.texture_source(asked.consumer, asked.id).filter(|_| self.depth < MOST_NESTED_TEXTURES)
        else {
            return Ok(None);
        };
        let source = snapshot.layout.identity(element).0;
        let known = self.held.iter().position(|held| held.source == source && held.is_reduced == asked.is_reduced);
        let at = known.unwrap_or_else(|| {
            self.held.push(HeldTexture {
                source,
                is_reduced: asked.is_reduced,
                display: Display::default(),
                page: NativePage::default(),
                panel: panel::KeptPanel::default(),
                picture: None,
                turn: 0,
                changed: None,
            });
            self.held.len() - 1
        });
        let held = &mut self.held[at];
        let mut is_moving = false;
        if held.turn != self.turn {
            held.turn = self.turn;
            match held.draw(snapshot, element, scale, capture, stands_in, self.depth) {
                Ok(Some(panel::PanelPicture::Unchanged)) => {}
                Ok(Some(panel::PanelPicture::Drawn(width, height, rgba))) => {
                    held.picture = FillPicture::new(width, height, &rgba, asked.is_reduced);
                    is_moving = held.changed.is_some_and(|changed| changed + 1 >= self.turn);
                    held.changed = Some(self.turn);
                }
                failed => {
                    (held.picture, held.panel) = Default::default();
                    failed?;
                }
            }
            let mut bytes = 0;
            for held in &mut self.held {
                bytes += held.picture.as_ref().map_or(0, FillPicture::bytes);
                if bytes > MOST_TEXTURE_BYTES {
                    (held.picture, held.panel) = Default::default();
                }
            }
        }
        Ok(self.held[at].picture.clone().map(|picture| ShownTexture { picture: Some(picture), is_moving, is_awaited: false }))
    }

    fn close(&mut self) {
        self.held.retain(|held| held.turn == self.turn);
    }
}

fn app_picture(assets: &mut Vec<HeldAsset>, asked: NamedTexture<'_>, image: Option<(u32, u32)>, turn: u64) -> ShownTexture {
    let Some(image) = image else { return ShownTexture { is_awaited: true, ..ShownTexture::default() } };
    let is_same = |held: &HeldAsset| held.name == asked.id && held.is_reduced == asked.is_reduced;
    let mut at = assets.iter().position(|held| is_same(held) && held.image == image);
    let mut is_awaited = false;
    if at.is_none() {
        let size @ [width, height] = dimensions(image.0);
        let fits = FillPicture::fits(width, height);
        let pixels = if fits { copy(image.0, size) } else { None };
        is_awaited = pixels.is_none() && (fits || width == 0 || height == 0);
        if is_awaited {
            at = assets.iter().rposition(is_same);
        } else {
            let picture = pixels.and_then(|mut pixels| {
                pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
                FillPicture::new(width, height, &pixels, asked.is_reduced)
            });
            at = Some(assets.len());
            assets.push(HeldAsset { name: asked.id.to_owned(), is_reduced: asked.is_reduced, image, picture, turn });
        }
    }
    let picture = at.and_then(|at| {
        assets[at].turn = turn;
        assets[at].picture.clone()
    });
    ShownTexture { picture, is_moving: false, is_awaited }
}

fn holds_scene(display: &Display) -> bool {
    let is_scene = |step| matches!(step, Step::Control { kind: Kind::Scene3D, .. });
    display.drawing().is_some_and(|drawing| drawing.commands.iter().any(|command| is_scene(command.step)))
}

fn texture(
    snapshot: &Snapshot<'_, '_>,
    instance: usize,
    [scale, backing]: [f64; 2],
    capture: bool,
    stands_in: Option<StandIns>,
    missing: &mut Option<String>,
) -> Result<PanelTexture, Error> {
    let grid = Grid {
        factor: 1.,
        backing,
    };
    let display = Display::panel(snapshot.layout, instance, grid).ok_or(Error::Resource)?;
    if holds_scene(&display) {
        return Err(Error::Resource);
    }
    let (size, _) = display.surface().ok_or(Error::Surface)?;
    let inner = Snapshot {
        display: &display,
        ..*snapshot
    };
    let mut page = NativePage::default();
    page.pictures.stands_in = stands_in;
    page.prepare_resources(&inner, capture)
        .map_err(|(name, error)| {
            *missing = Some(name);
            error
        })?;
    if page.guarded {
        return Err(Error::Resource);
    }
    let prepared = page.resources.scene(&inner, Prepared::default());
    let mut stage = PanelStage(Stage {
        scale: scale as f32,
        ..Stage::default()
    });
    swap(&mut stage.0);
    panel::loom_panel_begin(size.width as f32, size.height as f32);
    let mut batch = Batch::new(DisplayList::default(), false);
    runtime_batch::submit(prepared.frame(), &mut batch, None)?;
    let (width, height, pixels) = panel::finish_texture(backing as f32).ok_or(Error::Resource)?;
    PanelTexture::new(width, height, pixels).map_err(|_| Error::Resource)
}

fn glyph_mask(c: char, [width, height]: [usize; 2], bold: bool) -> Option<Vec<u8>> {
    use crate::desktop::{glass, text};
    if !(2..=256).contains(&width)
        || !(2..=256).contains(&height)
        || c.len_utf16() != 1
        || c.is_control()
    {
        return None;
    }
    if c == ' ' {
        return Some(vec![0; width * height]);
    }
    if c.is_whitespace()
        || matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{200b}'..='\u{200f}' | '\u{feff}')
    {
        return None;
    }
    let mut face = super::resources::Face {
        family: super::desktop_text::monospaced(),
        size: 10.,
        weight: if bold { 600. } else { 500. },
        flags: 0,
        color: u32::MAX,
    };
    let probe = text::batch::metrics(face);
    let clusters = text::batch::shape("M", face, 0.);
    if probe.ascent <= 0. || clusters.len() != 1 {
        return None;
    }
    let advance = (clusters[0].advance / 10.).max(0.4);
    let line = ((probe.ascent + probe.descent) / 10.).max(0.8);
    face.size = (width as f32 / advance).min(height as f32 / line).max(1.);
    let metrics = text::batch::metrics(face);
    let baseline =
        height as f32 - ((height as f32 - metrics.ascent + metrics.descent) / 2.).round();
    let mut buf = [0; 4];
    let made = glass::label_mask(
        c.encode_utf8(&mut buf),
        face.family,
        face.size,
        face.weight,
        0,
        1.,
        [0., baseline],
        true,
    );
    let (w, h) = (made.width as usize, made.height as usize);
    if !(1..=512).contains(&w) || !(1..=512).contains(&h) || !(0.0..=512.).contains(&made.advance) {
        return None;
    }
    let x = made.x as i64 + ((width as f32 - made.advance) / 2.).round() as i64;
    let y = made.y as i64;
    let (left, right) = (x.max(0), (x + w as i64).min(width as i64));
    let (top, bottom) = (y.max(0), (y + h as i64).min(height as i64));
    if left >= right || top >= bottom {
        return None;
    }
    let mut pixels = vec![0; w * h];
    if !glass::loom_label_mask_read(pixels.as_mut_slice().into()) {
        return None;
    }
    let mut cell = vec![0; width * height];
    let n = (right - left) as usize;
    for row in top..bottom {
        let start = (row - y) as usize * w + (left - x) as usize;
        let to = row as usize * width + left as usize;
        cell[to..to + n].copy_from_slice(&pixels[start..start + n]);
    }
    Some(cell)
}

struct InkMask {
    x: i32,
    y: i32,
    width: usize,
    height: usize,
    bytes: Vec<u8>,
    bounds: [f64; 4],
}

fn glyph_ink(
    glyph: &str,
    face: super::resources::Face<'_>,
    scale: f64,
    centered: bool,
) -> Option<(InkMask, f64)> {
    use crate::desktop::{glass, text};
    let clusters = text::batch::shape(glyph, face, 0.);
    if clusters.is_empty() || clusters.iter().any(|c| c.color) {
        return None;
    }
    let advance: f64 = clusters.iter().map(|c| f64::from(c.advance)).sum();
    let start = if centered { (-advance / 2.) as f32 } else { 0. };
    let made = glass::label_mask(
        glyph,
        face.family,
        face.size,
        face.weight,
        face.flags,
        scale as f32,
        [start, 0.],
        true,
    );
    let (w, h) = (made.width as usize, made.height as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let mut bytes = vec![0; w * h];
    if !glass::loom_label_mask_read(bytes.as_mut_slice().into()) {
        return None;
    }
    let edge = glass::label_mask(
        glyph,
        face.family,
        face.size,
        face.weight,
        face.flags,
        8.,
        [start, 0.],
        true,
    );
    if edge.width == 0 || edge.height == 0 {
        return None;
    }
    Some((
        InkMask {
            x: made.x,
            y: made.y,
            width: w,
            height: h,
            bytes,
            bounds: [
                f64::from(edge.x) / 8.,
                f64::from(edge.y) / 8.,
                f64::from(edge.width) / 8.,
                f64::from(edge.height) / 8.,
            ],
        },
        advance,
    ))
}

fn atlas_grid(count: usize, width: usize, height: usize) -> Option<(usize, usize)> {
    const LIMIT: usize = 2048;
    const PIXELS: usize = 1_048_576;
    if count == 0 || width == 0 || width > LIMIT || height == 0 || height > LIMIT {
        return None;
    }
    let columns = count.min(LIMIT / width).min(16);
    let rows = 1 + (count - 1) / columns;
    let total_w = columns.checked_mul(width)?;
    let total_h = rows.checked_mul(height)?;
    if total_w > LIMIT || total_h > LIMIT || total_w.checked_mul(total_h)? > PIXELS {
        return None;
    }
    Some((columns, rows))
}

fn blit_ink(
    alpha: &mut [u8],
    atlas_width: usize,
    cell: [usize; 4],
    origin: [f64; 2],
    ink: &InkMask,
) {
    let x = ink.x + origin[0].round() as i32;
    let y = ink.y + origin[1].round() as i32;
    let cw = cell[2] as i32;
    let ch = cell[3] as i32;
    for row in 0..ink.height {
        let dy = y + row as i32;
        if dy < 0 || dy >= ch {
            continue;
        }
        for col in 0..ink.width {
            let dx = x + col as i32;
            if dx < 0 || dx >= cw {
                continue;
            }
            let dst = (cell[1] + dy as usize) * atlas_width + cell[0] + dx as usize;
            alpha[dst] = ink.bytes[row * ink.width + col];
        }
    }
}

fn atlas_face(spec: &ShaderGlyphAtlas, color: u32) -> Face<'static> {
    use crate::desktop::text;
    let (base_size, base_weight) = spec
        .style
        .as_deref()
        .and_then(super::desktop_text::style)
        .or_else(|| super::desktop_text::style("body"))
        .unwrap_or((13., 400.));
    let weight = spec
        .weight
        .as_deref()
        .map_or(base_weight, |w| super::desktop_text::weight(w).unwrap_or(400.));
    let mut flags = if spec.digits { 8 } else { 0 };
    if !spec.features.is_empty() {
        let tags: Vec<&str> = spec.features.iter().map(|s| &**s).collect();
        flags |= text::batch::feature_set(&tags) << 16;
    }
    Face {
        family: super::desktop_text::family(spec.design.as_deref(), weight),
        size: spec.size.unwrap_or(base_size).clamp(1., 200.),
        weight,
        flags,
        color,
    }
}

fn glyph_atlas(spec: &ShaderGlyphAtlas, raw_scale: f64) -> Option<GlyphAtlas> {
    use crate::desktop::text;
    use std::{collections::HashMap, sync::Arc};
    if spec.glyphs.is_empty() || !raw_scale.is_finite() {
        return None;
    }
    let scale = raw_scale.clamp(1., 4.);
    let face = atlas_face(spec, u32::MAX);
    if spec.outline {
        struct Outline {
            glyph: Arc<str>,
            ink: InkMask,
            rect: [f64; 4],
            width: usize,
            height: usize,
        }
        let mut outlines = Vec::with_capacity(spec.glyphs.len());
        let (mut max_w, mut max_h) = (1usize, 1usize);
        for glyph in spec.glyphs.iter() {
            let Some((ink, _)) = glyph_ink(glyph, face, scale, true) else {
                continue;
            };
            let b = ink.bounds;
            let (ix, iy, iw, ih) = (
                b[0] - 2. / scale,
                b[1] - 2. / scale,
                b[2] + 4. / scale,
                b[3] + 4. / scale,
            );
            let rect = [
                (ix * scale).floor() / scale,
                (iy * scale).floor() / scale,
                (iw * scale + 1.).ceil() / scale,
                (ih * scale + 1.).ceil() / scale,
            ];
            let mid_x = (rect[0] + rect[2] / 2.) as f32;
            let mid_y = (rect[1] + rect[3] / 2.) as f32;
            if !mid_x.is_finite() || !mid_y.is_finite() {
                continue;
            }
            let w = ((rect[2] * scale).round() as usize).max(1);
            let h = ((rect[3] * scale).round() as usize).max(1);
            max_w = max_w.max(w);
            max_h = max_h.max(h);
            outlines.push(Outline {
                glyph: glyph.clone(),
                ink,
                rect,
                width: w,
                height: h,
            });
        }
        if outlines.is_empty() || max_w > 2046 || max_h > 2046 {
            return None;
        }
        let (cw, ch) = (max_w + 2, max_h + 2);
        let (columns, rows) = atlas_grid(outlines.len(), cw, ch)?;
        let (pixel_w, pixel_h) = (columns * cw, rows * ch);
        let mut alpha = vec![0_u8; pixel_w * pixel_h];
        let mut by_glyph = HashMap::with_capacity(outlines.len());
        let mut ordered = Vec::with_capacity(outlines.len());
        let (wf, hf) = (pixel_w as f32, pixel_h as f32);
        for (i, item) in outlines.iter().enumerate() {
            let cx = (i % columns) * cw;
            let cy = (i / columns) * ch;
            blit_ink(
                &mut alpha,
                pixel_w,
                [cx, cy, cw, ch],
                [1. - item.rect[0] * scale, 1. - item.rect[1] * scale],
                &item.ink,
            );
            let cell = AtlasCell {
                uv: [
                    (cx + 1) as f32 / wf,
                    (cy + 1) as f32 / hf,
                    item.width as f32 / wf,
                    item.height as f32 / hf,
                ],
                size: [item.rect[2] as f32, item.rect[3] as f32],
                offset: [
                    (item.rect[0] + item.rect[2] / 2.) as f32,
                    (item.rect[1] + item.rect[3] / 2.) as f32,
                ],
            };
            by_glyph.insert(item.glyph.clone(), cell.clone());
            ordered.push(cell);
        }
        return Some(GlyphAtlas {
            width: pixel_w,
            height: pixel_h,
            alpha: alpha.into(),
            by_glyph,
            ordered,
        });
    }
    let metrics = text::batch::metrics(face);
    let (ascent, descent) = (f64::from(metrics.ascent), f64::from(metrics.descent));
    if !ascent.is_finite() || !descent.is_finite() {
        return None;
    }
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    let mut lines = Vec::with_capacity(spec.glyphs.len());
    for glyph in spec.glyphs.iter() {
        let got = glyph_ink(glyph, face, scale, false);
        let advance = match &got {
            Some((_, adv)) => *adv,
            None => text::batch::shape(glyph, face, 0.)
                .iter()
                .map(|c| f64::from(c.advance))
                .sum(),
        };
        if !advance.is_finite() {
            return None;
        }
        let ink = got.map(|(m, _)| m);
        if let Some(ref m) = ink {
            let b = m.bounds;
            min_x = min_x.min(b[0]);
            max_x = max_x.max(advance).max(b[0] + b[2]);
            min_y = min_y.min(-descent).min(-(b[1] + b[3]));
            max_y = max_y.max(ascent).max(-b[1]);
        } else {
            min_x = min_x.min(0.);
            max_x = max_x.max(advance);
            min_y = min_y.min(-descent);
            max_y = max_y.max(ascent);
        }
        lines.push(ink);
    }
    let left = ((-min_x + 1.) * scale).ceil() as usize;
    let top = ((max_y + 1.) * scale).ceil() as usize;
    let right = ((max_x + 1.) * scale).ceil() as usize;
    let bottom = ((-min_y + 1.) * scale).ceil() as usize;
    if left.max(right).max(top).max(bottom) > 2048 {
        return None;
    }
    let (cw, ch) = (left + right, top + bottom);
    let (columns, rows) = atlas_grid(spec.glyphs.len(), cw, ch)?;
    let (pixel_w, pixel_h) = (columns * cw, rows * ch);
    let mut alpha = vec![0_u8; pixel_w * pixel_h];
    for (i, ink) in lines.iter().enumerate() {
        if let Some(ink) = ink {
            blit_ink(
                &mut alpha,
                pixel_w,
                [(i % columns) * cw, (i / columns) * ch, cw, ch],
                [left as f64, top as f64],
                ink,
            );
        }
    }
    let (wf, hf) = (pixel_w as f32, pixel_h as f32);
    let size = [cw as f32 / scale as f32, ch as f32 / scale as f32];
    let offset = [
        size[0] / 2. - left as f32 / scale as f32,
        size[1] / 2. - top as f32 / scale as f32,
    ];
    let mut by_glyph = HashMap::with_capacity(spec.glyphs.len());
    let mut ordered = Vec::with_capacity(spec.glyphs.len());
    for (i, glyph) in spec.glyphs.iter().enumerate() {
        let cx = (i % columns) * cw;
        let cy = (i / columns) * ch;
        let cell = AtlasCell {
            uv: [cx as f32 / wf, cy as f32 / hf, cw as f32 / wf, ch as f32 / hf],
            size,
            offset,
        };
        by_glyph.insert(glyph.clone(), cell.clone());
        ordered.push(cell);
    }
    Some(GlyphAtlas {
        width: pixel_w,
        height: pixel_h,
        alpha: alpha.into(),
        by_glyph,
        ordered,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{
        media::{loom_image_stamp, reset, tests::{Photo, exclusive, wait_until}},
        stage::runtime_render::DesktopMeasurer,
    };
    use loom_render::{
        list::Trust,
        runtime::{Page, PageSurface, Size},
    };

    #[test]
    fn a_picture_of_the_app_is_read_once_until_it_changes() {
        let _guard = exclusive();
        let shown = |color| DecodedPicture::rgba(1, 1, color).unwrap();
        let (red, blue) = (shown(&[255, 0, 0, 255]), shown(&[0, 0, 255, 255]));
        let mut assets = Vec::new();
        let asked = NamedTexture { consumer: 0, id: "gift", is_reduced: false, asset: Some([1.; 2]) };
        let mut read = |asked, picture: &DecodedPicture, stamp| {
            app_picture(&mut assets, asked, Some((picture.handle().unwrap(), stamp)), 1).picture.unwrap()
        };
        let first = read(asked, &red, 1);
        assert_eq!(first, read(asked, &red, 1));
        assert_ne!(first, read(asked, &red, 2));
        assert_ne!(first, read(asked, &blue, 1));
        assert_ne!(first, read(NamedTexture { is_reduced: true, ..asked }, &red, 1));
        assert_eq!(assets.len(), 4);
    }

    #[test]
    fn a_picture_that_is_not_there_yet_is_asked_for_again_and_the_last_one_stays() {
        let _guard = exclusive();
        reset();
        let photo = Photo::new("texture", 80, 60);
        let mut assets = Vec::new();
        let asked = NamedTexture { consumer: 0, id: "gift", is_reduced: false, asset: Some([1.; 2]) };
        let mut turn = 0;
        let mut shown = |id: Option<u32>| {
            turn += 1;
            let found = app_picture(&mut assets, asked, id.map(|id| (id, loom_image_stamp(id))), turn);
            (found.picture, found.is_awaited)
        };
        assert_eq!(shown(None), (None, true));
        let file = photo.open();
        assert_eq!(shown(Some(file)), (None, true));
        wait_until(|| !shown(Some(file)).1);
        let first = shown(Some(file));
        assert!(first.0.is_some() && !first.1);
        let next = DecodedPicture::create();
        assert_eq!(shown(next.handle().ok()), (first.0.clone(), true));
        next.replace(1, 1, &[0, 0, 255, 255]).unwrap();
        let second = shown(next.handle().ok());
        assert!(second.0.is_some() && second != first && !second.1);
        let large = DecodedPicture::rgba(2048, 513, &vec![0; 2048 * 513 * 4]).unwrap();
        assert_eq!(shown(large.handle().ok()), (None, false));
        drop((next, large));
        reset();
    }

    #[test]
    fn panel_texture_uses_page_scale_for_radial_gradients() {
        let _guard = exclusive();
        let hex = "4c4f4f4d0600130006636f6c6f72730573746f707304747970650923303030303030363609233030303030303238092330303030303030300672616469616c046b696e640570616e656c046d6f646505776964746807746578747572650663616d65726107736861646f7773046361736508706f736974696f6e0473697a65056f7274686f05030102030108020a0b020d0e030f10110000000000031200034b000800060305040505050606030300047b14ae47e17ad43f04c3f5285c8fc2e53f05070a000384010b0003840100020002a30008010509a5000802050c03040100180004a2000803080405120603030003000314030801a500020a000380020b000380020101020000070000";
        let data: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let mut measure = DesktopMeasurer::new(2.);
        let surface = PageSurface {
            viewport: Size { width: 128., height: 128. },
            grid: Grid { factor: 1., backing: 2. },
            ..PageSurface::default()
        };
        let page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.snapshot().unwrap();
        let instance = (0..snapshot.session.instances().len())
            .find(|&i| {
                Display::panel(snapshot.layout, i, Grid { factor: 1., backing: 2. })
                    .and_then(|d| d.drawing().map(|s| !s.commands.iter().any(|c| matches!(c.step, Step::Control { kind: Kind::Scene3D, .. }))))
                    == Some(true)
            })
            .unwrap();
        let mut missing = None;
        let at_page_scale = texture(&snapshot, instance, [2., 2.], true, None, &mut missing).unwrap();
        let at_unit_scale = texture(&snapshot, instance, [1., 2.], true, None, &mut missing).unwrap();
        assert_eq!([at_page_scale.width(), at_page_scale.height()], [132, 132]);
        assert_ne!(at_page_scale.rgba(), at_unit_scale.rgba());
        let mut scenes = DesktopScenes::default();
        let mut pictures = super::super::resources::NamedPictures::default();
        let (mut handles, mut shader_text, mut effects) = (Vec::new(), Vec::new(), Vec::new());
        scenes
            .prepare(true, &snapshot, &mut pictures, &mut handles, &mut shader_text, &mut effects, &mut missing)
            .unwrap();
        assert_eq!(handles.len(), 1);
        let prepared = scenes.frames.images()[0].pixels.clone();
        let mut expected = loom_render::scene_pictures::ScenePictures::default();
        expected
            .prepare_panels(&snapshot, 2., true, |_, _| Ok(Some(at_page_scale.clone())))
            .unwrap();
        assert_eq!(&*prepared, &*expected.images()[0].pixels);
    }

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
    }

    fn page(data: &[u8], height: f64) -> Page<'_> {
        let surface = PageSurface { viewport: Size { width: 40., height }, ..PageSurface::default() };
        Page::open_bytes(data, Trust::App, &[], &[], surface, &mut DesktopMeasurer::new(1.)).unwrap()
    }

    #[test]
    fn a_model_given_for_a_picture_is_in_the_picture() {
        let _guard = exclusive();
        let data = bytes(concat!(
            "4c4f4f4d06000e0009696e74656e73697479046b696e64056c6967687407616d6269656e740561737365740673616d706c65",
            "056d6f64656c0663616d657261046361736508706f736974696f6e0473697a6506746172676574056f7274686f0403010203",
            "020502010804090a0b0c000000000003110001a300080003020503050400020001a30008010506050700180003a200080208",
            "03050d0603030003000308030206030300030003000a0003500b000350020001020000070000",
        ));
        let page = page(&data, 40.);
        let snapshot = page.snapshot().unwrap();
        let mut words = vec![0x334d4754, 1, 1, 0, 1, 1f32.to_bits(), 0, 0, 1f32.to_bits(), 0, 0.5f32.to_bits(), u32::MAX, 1, 1, 3, 1, 0, 0];
        words.extend([-1f32, -1., 0., 1., -1., 0., 0., 1., 0.].map(f32::to_bits));
        words.extend([0, 1, 2]);
        let model: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
        let drawn = |mut native: NativePage| {
            native.proof_scene(&snapshot).unwrap();
            let pixels = &native.scenes.frames.images()[0].pixels;
            pixels.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] == 255).count()
        };
        assert_eq!(drawn(NativePage::default()), 0);
        assert!(drawn(NativePage::proof_with_model("sample", &model).unwrap()) > 200);
    }

    #[test]
    fn views_that_show_each_other_end_in_a_picture_where_they_end_in_the_window() {
        let _guard = exclusive();
        let data = bytes(include_str!("tests/fixtures/shown-in-turn.txt").trim_end());
        let page = page(&data, 80.);
        let snapshot = page.snapshot().unwrap();
        let (mut window, mut picture) = (NativePage::default(), NativePage::default());
        window.prepare(&snapshot, |_| false).unwrap();
        picture.proof_scene(&snapshot).unwrap();
        let shown = |native: &NativePage| native.scenes.elements.held.iter().map(|held| format!("{:?}", held.picture.as_ref().unwrap())).collect::<Vec<_>>();
        assert_eq!(shown(&window).len(), 2);
        assert!(shown(&window) == shown(&picture));
        let mut depth = 0;
        let mut inner = &picture;
        while let Some(held) = inner.scenes.elements.held.first() {
            (inner, depth) = (&held.page, depth + 1);
        }
        assert_eq!(depth, MOST_NESTED_TEXTURES);
    }
}
