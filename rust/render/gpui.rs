#![forbid(unsafe_code)]

use super::{
    Fill, Item, LoomSpeck, Scene, Shape, Stage, corners, finite, layer, rect, soft, stage,
};
use crate::desktop::{glass, media, text};
use gpui::{App, CornerCurve, Edges, Window, px, rgba};
pub use loom_render::{Frame, TableRange, list::*, presentation};
pub use super::ScrollBand;
pub(in crate::desktop) use super::part::DustPage;
pub use crate::desktop::window::{release_scroll, scroll_sample};

pub use loom_render::runtime::{Bindings, Display, DisplayLayer, Input, Op, RuntimeFrame};
pub use soft::with_glyphs;
use loom_render::drawing::EffectFrames;
use loom_render::software::{Bitmap, EdgeWidth, PaintError, PictureSource};
use std::sync::Arc;

pub struct DesktopPictures;

impl PictureSource for DesktopPictures {
    fn filter_across_enlarged_crops(&self) -> bool {
        true
    }

    fn edge_width(&self) -> EdgeWidth {
        if cfg!(target_os = "macos") { EdgeWidth::Projected } else { EdgeWidth::Fixed }
    }

    fn pixels(
        &self,
        handle: u32,
        draw: &mut dyn FnMut(Bitmap<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError> {
        use PaintError::Unsupported;
        if media::loom_image_frame_count(handle) > 1 || media::loom_image_duration(handle) > 0. {
            return Err(Unsupported("animated picture"));
        }
        let image = media::still(handle).ok_or(Unsupported("missing picture"))?;
        let size = image.size(0);
        let (w, h) = (size.width.0 as usize, size.height.0 as usize);
        if w != media::loom_image_width(handle) as usize
            || h != media::loom_image_height(handle) as usize
        {
            return Err(Unsupported("reduced picture"));
        }
        if !image.is_premultiplied(0) {
            return Err(Unsupported("straight alpha picture"));
        }
        let bytes = image.as_bytes(0).ok_or(Error::Resource)?;
        draw(Bitmap::new(bytes, w, h, w * 4).ok_or(Error::Resource)?)
    }
}

#[cfg(feature = "capture")]
#[path = "capture.rs"]
mod capture;
#[cfg(feature = "capture")]
pub use capture::{Capture, CaptureHistory};

thread_local! {
    static AWAITS_PICTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    #[cfg(test)]
    pub(crate) static DAMAGE_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[path = "desktop_dust.rs"]
mod desktop_dust;
#[path = "runtime_batch.rs"]
mod runtime_batch;
use runtime_batch::desktop_field;
pub(super) use runtime_batch::DustStep;
#[path = "token_batch.rs"]
mod token_batch;
#[path = "scene_batch.rs"]
mod scene_batch;
pub(super) use scene_batch::{ParticleStep, SweepStep};

use loom_render::{clip::RoundedRect, planes::{self, CONTENT, Part}};

#[path = "desktop_page.rs"]
mod desktop_page;
#[cfg(all(test, feature = "capture"))]
pub(crate) use desktop_page::desktop_text::{loom_host_page_inline_media, loom_host_page_inline_reply};
pub(crate) use desktop_page::{DesktopPages, Placing, Split};
#[cfg(all(test, feature = "capture"))]
use desktop_page::DesktopPage;
#[cfg(any(feature = "capture", feature = "desktop-tools"))]
pub use desktop_page::{DesktopMeasurer, NativePage};

pub(super) use desktop_page::desktop_edit_menu::HostedMenu;

pub(in crate::desktop) fn queue_edit_menus(handle: u64, edits: Option<&crate::desktop::window::LoomHostEditMenus<'_>>, place: [f32; 3], alpha: f64) {
    let menus = edits.and_then(|edits| HostedMenu::from_host(handle, edits, place, alpha).ok()).unwrap_or_default();
    stage(|s| {
        s.edit_menus.retain(|menu| menu.handle != handle);
        s.edit_menus.extend(menus);
    });
}

pub(super) fn draw_edit_menus() {
    for mut menu in stage(|s| std::mem::take(&mut s.edit_menus)) {
        let start = stage(|s| s.frame.items.len());
        let wait = draw_edit_menu(&mut menu, 0.);
        if wait.is_finite() {
            stage(|s| s.keep_edit_menu(start, menu, wait));
        }
    }
}

pub(super) fn draw_edit_menu(menu: &mut HostedMenu, elapsed: f64) -> f64 {
    if !loom_bridge::is_kept(menu.handle) { return f64::INFINITY; }
    let Some(wait) = menu.advance(elapsed) else { return f64::INFINITY };
    let list = menu.drawing.list();
    let mut retained = text::batch::Retained::default();
    retained.replace(list.text.iter().map(|line| line.block));
    let mut batch = Batch::new(list, false);
    let single = stage(|s| std::mem::replace(&mut s.is_single, true));
    let drawn = batch.exact(menu.drawing.transform.then(menu.transform), batch.list.commands, menu.drawing.opacity * menu.alpha);
    stage(|s| s.is_single = single);
    if drawn.is_err() { return f64::INFINITY; }
    stage(|s| s.frame.page_text.push(std::rc::Rc::new(retained)));
    wait
}

pub(super) use desktop_page::desktop_tooltip::Overlay;

pub(in crate::desktop) fn queue_tooltip(handle: u64, text: &str, at: [f64; 2], viewport: [f32; 2], colors: [u32; 3]) {
    if text.is_empty() {
        stage(|s| {
            if s.tooltip.as_ref().is_some_and(|tip| tip.handle == handle) {
                s.tooltip = None;
            }
        });
        return;
    }
    let mut overlay = stage(|s| s.tooltip.take()).unwrap_or_default();
    if overlay.prepare(handle, text, at, viewport, colors).is_ok() {
        stage(|s| s.tooltip = Some(overlay));
    }
}

pub(super) fn draw_tooltip() {
    let Some(tip) = stage(|s| s.tooltip.take()) else { return };
    if !tip.active || !loom_bridge::is_kept(tip.handle) { return; }
    let Some(drawing) = &tip.drawing else { return };
    let list = drawing.list();
    let mut retained = text::batch::Retained::default();
    retained.replace(list.text.iter().map(|line| line.block));
    if Batch::new(list, false).submit().is_ok() {
        stage(|s| {
            s.frame.page_text.push(std::rc::Rc::new(retained));
            s.tooltip = Some(tip);
        });
    }
}

#[path = "cut.rs"]
mod cut;
#[path = "exit_groups.rs"]
mod exit_groups;
#[path = "swap_groups.rs"]
mod swap_groups;

#[path = "rings.rs"]
mod rings;

#[path = "transform.rs"]
mod transform;

#[path = "damage.rs"]
mod damage;
pub use damage::Damage;

#[path = "resources.rs"]
pub mod resources;

#[derive(Default)]
pub struct PageContent<'a> {
    pub bindings: loom_render::bindings::Prepared<'a>,
    pub children: &'a [(u32, Revision)],
}

pub fn with_page_scene<'a, T>(
    handle: u64,
    clock: &mut loom_render::bindings::HostedRevisions,
    prepare: impl FnOnce(&loom_render::runtime::Snapshot<'_, 'static>) -> Result<PageContent<'a>, Error>,
    draw: impl FnOnce(&loom_render::bindings::PageScene<'_>) -> Result<T, Error>,
) -> Result<T, Error> {
    loom_bridge::with_page_snapshot(handle, |snapshot| {
        let content = prepare(&snapshot)?;
        let scene = loom_render::bindings::PageScene::new(&snapshot, content.bindings)
            .track_children(clock, content.children)?;
        draw(&scene)
    })
    .ok_or(Error::Resource)?
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Pose {
    t: loom_render::geometry::Affine,
    alpha: f64,
    flat: bool,
}

impl Default for Pose {
    fn default() -> Self {
        Self { t: loom_render::geometry::Affine::IDENTITY, alpha: 1., flat: false }
    }
}

fn failure_reason(error: Error) -> &'static str {
    match error {
        Error::Effect | Error::SegmentsGlass => "unsupported effect",
        Error::Geometry => "invalid geometry",
        Error::Index => "invalid reference",
        Error::Limit => "display limit",
        Error::Group => "invalid group",
        Error::Surface => "invalid surface",
        Error::Resource => "unavailable resource",
    }
}

#[derive(Clone, Copy)]
struct Omission {
    scope: loom_render::recovery::Scope,
    at: usize,
    end: usize,
    element: u32,
    error: Error,
}

#[derive(Default)]
struct Recovery {
    omitted: Vec<Omission>,
    failed: Option<Omission>,
}

impl Recovery {
    fn retry(&mut self) -> bool {
        let Some(item) = self.failed.take() else { return false };
        if self.omitted.len() >= 8 || self.omitted.iter().any(|old| old.at == item.at) { return false; }
        self.omitted.push(item);
        true
    }
}

#[derive(Default)]
pub struct Presenter {
    page_cuts: Option<Box<super::navigation::PageCuts>>,
    recovery: Recovery,
    pose: Pose,
    clips: Vec<RoundedRect>,
    hides: planes::Hidden,
    reads_below: bool,
    awaits: bool,
    turns: bool,
    exits: exit_groups::Groups,
    swaps: swap_groups::Groups,
    samples: resources::Samples,
    grouped_images: std::collections::HashSet<u32>,
    rows: [scene_batch::Rows; 2],
    #[cfg(feature = "capture")]
    retried_media: Vec<loom_render::runtime::DisplayLayer>,
    #[cfg(feature = "capture")]
    swapped_media: Vec<String>,
    stage: Stage,
    scene: Option<Scene>,
    effect_frames: Vec<Arc<EffectFrames>>,
    blocks: std::rc::Rc<text::batch::Retained>,
    last: Option<(Surface, Revision)>,
}

impl Presenter {
    pub fn present_page<'a>(
        &mut self,
        window: &mut Window,
        app: &mut App,
        surface: Surface,
        handle: u64,
        clock: &mut loom_render::bindings::HostedRevisions,
        prepare: impl FnOnce(
            &loom_render::runtime::Snapshot<'_, 'static>,
        ) -> Result<PageContent<'a>, Error>,
    ) -> Result<Damage, Error> {
        with_page_scene(handle, clock, prepare, |scene| {
            self.present(window, app, surface, scene.revision(), scene.frame())
        })
    }

    pub fn present<'a>(
        &mut self,
        window: &mut Window,
        app: &mut App,
        surface: Surface,
        revision: Revision,
        list: impl Into<Input<'a>>,
    ) -> Result<Damage, Error> {
        if self.last == Some((surface, revision)) {
            return Ok(Damage::None);
        }
        text::install(window.text_system().clone());
        media::sweep(app, window);
        let damage = self.update(surface, revision, list);
        media::read_asked();
        if damage.as_ref().is_ok_and(|damage| *damage != Damage::None) {
            self.paint(window, app);
        }
        damage
    }

    pub fn invalidate(&mut self) {
        self.last = None;
    }

    fn pose(&mut self, pose: Pose, clips: impl Iterator<Item = RoundedRect> + Clone) -> bool {
        let changes = self.pose != pose || !clips.clone().eq(self.clips.iter().copied());
        if changes {
            self.pose = pose;
            self.clips.clear();
            self.clips.extend(clips);
            self.last = None;
        }
        changes
    }

    fn back(&self, bounds: gpui::Bounds<gpui::Pixels>, shift: [f64; 2], color: u32, opacity: f64) -> Result<(), Error> {
        let mut batch = Batch::new(DisplayList::default(), glass::loom_glass_supported());
        batch.round(self.clips.iter().map(|clip| clip.moved_back(shift.map(|v| -v))));
        let [x, y, width, height] = [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height].map(|v| f64::from(f32::from(v)));
        let shape = BoxShape { frame: Frame { x, y, width, height }, ..Default::default() };
        stage(|stage| batch.quad(stage, Quad { shape, color, ..Default::default() }, opacity))
    }

    pub fn update<'a>(
        &mut self,
        surface: Surface,
        revision: Revision,
        list: impl Into<Input<'a>>,
    ) -> Result<Damage, Error> {
        self.update_scene(surface, revision, list, Some(damage::changed), None)
    }

    fn update_scene<'a>(
        &mut self,
        surface: Surface,
        revision: Revision,
        list: impl Into<Input<'a>>,
        compare: Option<fn(&Scene, &Scene, Surface) -> Damage>,
        part: Option<Part<'a>>,
    ) -> Result<Damage, Error> {
        if self.last == Some((surface, revision)) {
            return Ok(Damage::None);
        }
        surface.validate()?;
        let list = list.into();
        self.recovery.omitted.clear();
        self.recovery.failed = None;
        loop {
            let result = self.compile_scene(surface, revision, list, compare, part);
            if result.is_ok() || !self.recovery.retry() { return result; }
        }
    }

    fn compile_scene(
        &mut self,
        surface: Surface,
        revision: Revision,
        list: Input<'_>,
        compare: Option<fn(&Scene, &Scene, Surface) -> Damage>,
        part: Option<Part<'_>>,
    ) -> Result<Damage, Error> {
        let solid_clip = list.validated_solid_clip()?;
        let effects = glass::loom_glass_supported();
        glass::set_window_effects(surface.effects);
        let mut navigation = stage(|s| std::mem::take(&mut s.navigation));
        navigation.marks.clear();
        super::swap(&mut self.stage);
        super::expect_single_frame();
        super::begin(rect(0., 0., surface.width, surface.height), surface.scale);
        stage(|s| s.navigation = navigation);
        let mut batch = Batch::new(DisplayList::default(), surface.effects);
        if compare.is_none() { batch.recovery = Some(std::mem::take(&mut self.recovery)); }
        batch.vector_revision = Some((revision.session, revision.resources));
        batch.previous = Some(&self.exits);
        batch.former = Some(&self.swaps);
        (batch.pose, batch.exit_space, batch.part) = (self.pose, self.pose.t, part);
        batch.round(self.clips.iter().copied());
        AWAITS_PICTURE.set(false);
        self.samples.begin_drawing();
        media::runtime_samples::swap(&mut self.samples);
        let [last_rows, rows] = &mut self.rows;
        let compiled = match list {
            Input::Commands(commands) | Input::Composed(_, commands) => {
                batch.list = commands;
                if let Input::Composed(frame, _) = list {
                    batch.runtime = Some(frame);
                }
                batch.submit()
            }
            Input::Runtime(frame) => {
                batch.runtime = Some(frame);
                let is_plain = self.pose == Pose::default() && self.clips.is_empty();
                let scene = frame.display.drawing();
                batch.kept = (is_plain && (scene.is_some() || !frame.resources.hosted_pages().is_empty())).then(|| {
                    scene_batch::KeptWalk::new(scene, frame.resources, last_rows, std::mem::take(rows), surface, revision.session, part)
                });
                batch.next_row = batch.kept.as_ref().map_or(usize::MAX, scene_batch::KeptWalk::first);
                self.exits.submit(frame, &mut batch, solid_clip.filter(|_| is_plain))
            }
        };
        let compiled = compiled.and_then(|()| {
            let Input::Runtime(frame) = list else { return Ok(()) };
            scene_batch::airborne(&mut batch, frame, self.pose.t)?;
            if !batch.draws_content() {
                return Ok(());
            }
            for menu in frame.resources.edit_menus() {
                batch.list = menu.list();
                batch.exact(menu.transform.then(self.pose.t), batch.list.commands, menu.opacity * self.pose.alpha)?;
            }
            if let Some(tip) = frame.resources.tooltip() {
                batch.list = tip;
                if self.pose == Pose::default() {
                    batch.submit()?;
                } else {
                    batch.exact(self.pose.t, tip.commands, self.pose.alpha)?;
                }
            }
            Ok(())
        });
        #[cfg(feature = "capture")]
        {
            self.retried_media = batch.retried_media;
            self.swapped_media = batch.swapped_media;
        }
        if let Some(recovery) = batch.recovery { self.recovery = recovery; }
        self.grouped_images = batch.grouped_images.into_inner();
        let mut effect_frames = batch.effect_frames;
        let (sources, swapped, is_refused) = (batch.sources, batch.swapped, batch.is_refused.get());
        let window_tracks = batch.window_tracks;
        let turns = stage(|s| s.take_turns(is_refused));
        self.reads_below = stage(|s| s.layers.reads_below());
        media::runtime_samples::swap(&mut self.samples);
        *rows = batch.kept.map(scene_batch::KeptWalk::finish).unwrap_or_default();
        self.rows.swap(0, 1);
        let committed = compiled.map(|()| {
            let next = super::end();
            self.turns = !is_refused && window_tracks.is_some_and(|n| n == 0 || n == next.window_track_count())
                && (!turns || next.frame.as_ref().is_some_and(|f| !f.arcs.is_empty() || !f.cycles.is_empty()));
            self.exits.commit(list, &next, sources);
            self.swaps.commit(next.frame.clone(), swapped);
            let same_environment = compare.is_some() && self.last.is_some_and(|(previous, stamp)| {
                previous == surface
                    && stamp.session == revision.session
                    && stamp.resources == revision.resources
            });
            let changed = self
                .scene
                .as_ref()
                .zip(compare)
                .filter(|_| same_environment)
                .map_or(Damage::Full, |(old, compare)| compare(old, &next, surface));
            if std::rc::Rc::strong_count(&self.blocks) != 1 {
                self.blocks = Default::default();
            }
            let blocks = std::rc::Rc::get_mut(&mut self.blocks).unwrap();
            let shown = next.items().iter().filter_map(|item| text_handle(&item.shape));
            blocks.replace(shown.chain(self.swaps.texts()).chain(self.exits.texts()));
            // A replicated view still shows one frame per placement of the picture.
            effect_frames.sort_unstable_by_key(Arc::as_ptr);
            effect_frames.dedup_by(|a, b| Arc::ptr_eq(a, b));
            self.effect_frames = effect_frames;
            self.page_cuts = stage(|s| s.navigation.page_cuts());
            self.scene = Some(next);
            self.awaits = AWAITS_PICTURE.get();
            self.last = (!self.awaits).then_some((surface, revision));
            changed
        });
        super::swap(&mut self.stage);
        stage(|s| s.navigation = std::mem::take(&mut self.stage.navigation));
        glass::set_window_effects(effects);
        super::retire(&mut self.stage);
        if committed.is_err() {
            super::retire(&mut std::mem::take(&mut self.stage));
            self.rows[0].clear();
        }
        committed
    }

    pub fn paint(&mut self, window: &mut Window, app: &mut App) {
        super::sweep(app, window);
        super::swap(&mut self.stage);
        if let Some(scene) = &self.scene {
            scene.paint(window, app);
        }
        super::swap(&mut self.stage);
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        let _ = super::STAGE.try_with(|_| {
            super::swap(&mut self.stage);
            drop(self.scene.take());
            super::swap(&mut self.stage);
            super::retire(&mut self.stage);
        });
    }
}

fn text_handle(shape: &Shape) -> Option<u32> {
    match shape {
        Shape::Text(handle, ..) => Some(*handle),
        Shape::Masked(inner, _) => text_handle(inner),
        _ => None,
    }
}

fn placement(f: Frame) -> [f32; 4] {
    [f.x as f32, f.y as f32, f.width as f32, f.height as f32]
}

fn frosted(shape: BoxShape, frost: loom_render::glass::Frost, opacity: f64) -> bool {
    use crate::desktop::backdrop::{LoomBackdrop, loom_backdrop};
    let [x, y, w, h] = placement(shape.frame);
    let [a, b, c, d] = shape.radii;
    let look = LoomBackdrop {
        blur: frost.blur as f32,
        saturation: frost.saturation as f32,
        brightness: frost.brightness as f32,
        edge: frost.edge as f32,
        opacity: opacity as f32,
        tone: frost.tone,
        darken: frost.darken,
        tint: frost.tint,
    };
    loom_backdrop(x, y, w, h, a, b, c, d, look, loom_render::glass::FADE_LEVELS.as_slice().into())
}

fn faded(color: u32, opacity: f64) -> u32 {
    if opacity == 1. {
        return color;
    }
    let alpha = (f64::from(color & 255) / 255. * opacity * 255.).round() as u32;
    color & !255 | alpha
}

fn solids(clip: Option<Frame>, boxes: impl ExactSizeIterator<Item = (Frame, u32)>) {
    stage(|s| {
        let Some(mut area) = s.visible_clip(None) else {
            return;
        };
        if let Some(clip) = clip {
            let [x, y, w, h] = placement(clip);
            area = area.intersect(&rect(x, y, w, h));
            if area.is_empty() {
                return;
            }
        }
        let mut batch = s.take_specks();
        batch.reserve(boxes.len());
        for (frame, color) in boxes {
            let [x, y, w, h] = placement(frame);
            if rect(x, y, w, h).intersects(&area) {
                batch.push(LoomSpeck { x, y, w, h, color });
            }
        }
        if !batch.is_empty() {
            s.frame.specks += batch.len();
            s.frame.items.push(Item {
                clip: area,
                curve: CornerCurve::Circular,
                shape: Shape::Specks(batch),
            });
        } else {
            s.return_specks(batch);
        }
    });
}

fn flush_specks(batch: &mut Vec<LoomSpeck>) {
    if batch.is_empty() {
        return;
    }
    stage(|s| {
        let Some(area) = s.visible_clip(None) else {
            batch.clear();
            return;
        };
        let mut next = s.take_specks();
        std::mem::swap(batch, &mut next);
        s.frame.specks += next.len();
        s.frame.items.push(Item {
            clip: area,
            curve: CornerCurve::Circular,
            shape: Shape::Specks(next),
        });
    });
}

#[derive(Clone, Copy)]
struct Turn {
    ahead: f64,
    every: f64,
    colors: [u32; 12],
}

struct Batch<'a> {
    grouped_images: std::cell::RefCell<std::collections::HashSet<u32>>,
    effect_frames: Vec<Arc<EffectFrames>>,
    vector_revision: Option<(u64, u64)>,
    kept: Option<scene_batch::KeptWalk<'a>>,
    next_row: usize,
    previous: Option<&'a exit_groups::Groups>,
    scope: Option<std::ops::Range<usize>>,
    row: std::ops::Range<usize>,
    sources: Vec<exit_groups::Source>,
    arrivals: Vec<(usize, usize, std::rc::Rc<exit_groups::Arrival>)>,
    exit_media: std::collections::BTreeMap<usize, exit_groups::Hosted>,
    exit_blurs: Vec<std::rc::Rc<exit_groups::HeldBlur>>,
    exit_paths: std::collections::BTreeMap<usize, std::rc::Rc<exit_groups::VectorFill>>,
    exit_drops: std::collections::BTreeMap<usize, scene_batch::Frost>,
    exit_alphas: exit_groups::Alphas,
    lenses: Vec<(std::rc::Rc<gpui::BackdropEffect>, std::rc::Rc<exit_groups::Lens>)>,
    joined: Vec<exit_groups::Joined>,
    waves: Vec<(usize, exit_groups::Wave)>,
    former: Option<&'a swap_groups::Groups>,
    swapped: Vec<swap_groups::Drawn>,
    old_text_is_drawn: bool,
    turned_swap: bool,
    stretched_swap: bool,
    bending: Option<scene_batch::Bending>,
    has_edge: bool,
    sweeps: Vec<(usize, std::rc::Rc<scene_batch::Sweep>)>,
    stops: Vec<(usize, Frame, f64)>,
    wholes: Vec<exit_groups::Whole>,
    opened: Option<std::rc::Rc<exit_groups::Opened>>,
    blend: Option<super::Blend>,
    keeps_wholes: bool,
    marks: swap_groups::Marks,
    #[cfg(feature = "capture")]
    retrying: bool,
    #[cfg(feature = "capture")]
    retried_media: Vec<loom_render::runtime::DisplayLayer>,
    #[cfg(feature = "capture")]
    swap_depth: usize,
    #[cfg(feature = "capture")]
    swap_media: Vec<String>,
    #[cfg(feature = "capture")]
    swapped_media: Vec<String>,
    runtime: Option<RuntimeFrame<'a>>,
    list: DisplayList<'a>,
    effects: bool,
    remaining: usize,
    turn: std::cell::Cell<Option<Turn>>,
    arc: std::cell::Cell<Option<(loom_render::drawing::Endless, [f64; 2])>>,
    is_refused: std::cell::Cell<bool>,
    window_tracks: Option<usize>,
    recovery: Option<Recovery>,
    hosted_depth: usize,
    host_path: Vec<u32>,
    swap_page: swap_groups::Page,
    airborne: Vec<(Vec<u32>, loom_render::geometry::Affine)>,
    scroll_snap: [f64; 2],
    exit_space: loom_render::geometry::Affine,
    pose: Pose,
    part: Option<Part<'a>>,
    viewport: Option<loom_render::geometry::Affine>,
    labels: Vec<resources::ShapedText>,
    clips: [RoundedRect; MAX_GROUP_DEPTH],
    depth: usize,
}

impl<'a> Batch<'a> {
    fn new(list: DisplayList<'a>, effects: bool) -> Self {
        Self {
            grouped_images: Default::default(),
            effect_frames: Vec::new(),
            #[cfg(feature = "capture")]
            retrying: false,
            vector_revision: None,
            kept: None,
            next_row: usize::MAX,
            previous: None,
            scope: None,
            row: 0..0,
            sources: Vec::new(),
            arrivals: Vec::new(),
            exit_media: Default::default(),
            exit_blurs: Vec::new(),
            exit_paths: Default::default(),
            exit_drops: Default::default(),
            exit_alphas: Default::default(),
            lenses: Vec::new(),
            joined: Vec::new(),
            waves: Vec::new(),
            former: None,
            swapped: Vec::new(),
            old_text_is_drawn: false,
            turned_swap: false,
            stretched_swap: false,
            bending: None,
            has_edge: false,
            sweeps: Vec::new(),
            stops: Vec::new(),
            wholes: Vec::new(),
            opened: None,
            blend: None,
            keeps_wholes: false,
            marks: Default::default(),
            #[cfg(feature = "capture")]
            retried_media: Vec::new(),
            #[cfg(feature = "capture")]
            swap_depth: 0,
            #[cfg(feature = "capture")]
            swap_media: Vec::new(),
            #[cfg(feature = "capture")]
            swapped_media: Vec::new(),
            runtime: None,
            list,
            effects,
            remaining: MAX_COMMANDS * 2,
            turn: Default::default(),
            arc: Default::default(),
            is_refused: Default::default(),
            window_tracks: Some(0),
            recovery: None,
            hosted_depth: 0,
            host_path: Vec::new(),
            swap_page: Default::default(),
            airborne: Vec::new(),
            scroll_snap: [0.; 2],
            exit_space: loom_render::geometry::Affine::IDENTITY,
            pose: Pose::default(),
            part: None,
            viewport: None,
            labels: Vec::new(),
            clips: [RoundedRect::default(); MAX_GROUP_DEPTH],
            depth: 0,
        }
    }

    fn submit(&mut self) -> Result<(), Error> {
        let commands = self.list.commands;
        if commands.len() >= 32
            && commands.iter().all(|cmd| {
                let Command::Quad(i) = *cmd else {
                    return false;
                };
                let q = &self.list.quads[i as usize];
                q.border == 0.
                    && q.gradient.is_none()
                    && q.shape.radii == [0.; 4]
                    && q.color & 255 == 255
            })
        {
            solids(
                None,
                commands.iter().map(|cmd| {
                    let Command::Quad(i) = *cmd else {
                        unreachable!()
                    };
                    let q = &self.list.quads[i as usize];
                    (q.shape.frame, q.color)
                }),
            );
            return Ok(());
        }
        self.draw(commands, 1.)
    }

    fn emit(&self, stage: &mut Stage, q: Quad, opacity: f64, shift: [f64; 2]) {
        let [x, y, w, h] = placement(q.shape.frame);
        let bounds = rect(x, y, w, h);
        let Some(clip) = stage.visible_clip(Some(bounds)) else {
            return;
        };
        let [a, b, c, d] = q.shape.radii;
        let color = |color| rgba(faded(color, opacity)).into();
        let fill = match q
            .gradient
            .and_then(|g| g.stops.slice(self.list.stops).map(|stops| (g.angle, stops)))
        {
            None | Some((_, [])) => Fill::Solid(color(q.color)),
            Some((_, [stop])) => Fill::Solid(color(stop.color)),
            Some((angle, stops)) => {
                let start = stage.frame.stops.len() as u32;
                stage.frame.stops.extend(stops.iter().map(|stop| {
                    (
                        finite((shift[0] + f64::from(stop.at) * shift[1]) as f32),
                        color(stop.color),
                    )
                }));
                Fill::Gradient {
                    angle: finite(angle),
                    start,
                    len: stops.len() as u16,
                }
            }
        };
        let edges = Edges::all(px(finite(q.border).max(0.)));
        let curve = if q.shape.smooth {
            CornerCurve::Continuous
        } else {
            CornerCurve::Circular
        };
        stage.filled_quad(bounds, corners(a, b, c, d), fill, edges, color(q.border_color), clip, curve, self.blend);
    }

    fn draw(&mut self, mut commands: &[Command], opacity: f64) -> Result<(), Error> {
        while let Some((&head, rest)) = commands.split_first() {
            if let Command::Quad(_) = head {
                let count = commands
                    .iter()
                    .take_while(|c| matches!(c, Command::Quad(_)))
                    .count();
                self.spend(count)?;
                stage(|s| {
                    for cmd in &commands[..count] {
                        if let Command::Quad(i) = *cmd {
                            self.quad(s, self.list.quads[i as usize], opacity)?;
                        }
                    }
                    Ok::<_, Error>(())
                })?;
                commands = &commands[count..];
                continue;
            }
            self.spend(1)?;
            commands = rest;
            match head {
                Command::Layers(range) => runtime_batch::layers(
                    self,
                    self.runtime.ok_or(Error::Resource)?,
                    range,
                    opacity,
                    None,
                )?,
                Command::Quad(_) => unreachable!(),
                Command::Path(i) => self.path(self.list.paths[i as usize], opacity, 1.)?,

                Command::Group { layer, children } => {
                    let (inside, after) = rest.split_at(children as usize);
                    self.group(self.list.layers[layer as usize], inside, opacity, None)?;
                    commands = after;
                }
                Command::Shadow(i) => {
                    self.shadow(self.list.shadows[i as usize], opacity);
                }
                Command::Text(i) => {
                    let t = self.list.text[i as usize];
                    self.text(t, opacity)?;
                }
                Command::Picture(i) => {
                    self.list_picture(i, self.sampled(i, 1.), opacity)?;
                }
                Command::Pixels(_) => return Err(Error::Effect),
                Command::ShaderFill(i) => {
                    let fill = self.list.shader_fills[i as usize];
                    let [x, y, w, h] = placement(fill.shape.frame);
                    if w > 0. && h > 0. {
                        let [a, b, c, d] = fill.shape.radii;
                        for [u, v, z, t] in fill.arguments {
                            crate::desktop::shader::loom_shader_argument(u, v, z, t);
                        }
                        crate::desktop::shader::loom_shader_paint(
                            fill.kind as u32,
                            fill.time,
                            x,
                            y,
                            w,
                            h,
                            x,
                            y,
                            w,
                            h,
                            a,
                            b,
                            c,
                            d,
                            opacity as f32,
                        );
                    }
                }
                Command::GradientPicture(i) => {
                    self.gradient_picture(i, loom_render::geometry::Affine::IDENTITY, opacity)?;
                }
                Command::Glass(i) => {
                    let g = self.list.glass[i as usize];
                    if self.effects && g.program.count > 0 {
                        if opacity != 1. {
                            return Err(Error::Effect);
                        }
                        let bytes = g.program.slice(self.list.programs).ok_or(Error::Index)?;
                        if !glass::loom_glass(bytes.into()) {
                            return Err(Error::Effect);
                        }
                    } else {
                        self.panel(g, opacity)?;
                    }
                }
                Command::Backdrop(i) => {
                    let b = self.list.backdrops[i as usize];
                    if !self.effects || !frosted(b.shape, b.frost, opacity) {
                        self.panel(b.plate, opacity)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn panel(&mut self, glass: Glass, opacity: f64) -> Result<(), Error> {
        if let Some(shadow) = glass.shadow() {
            self.shadow(shadow, opacity);
        }
        let mut panel = glass.panel;
        if self.effects && glass.frost.is_some_and(|frost| frosted(panel.shape, frost, opacity)) {
            panel.color = 0;
        }
        stage(|s| self.quad(s, panel, opacity))
    }

    pub(super) fn text_lines(
        &self,
        lines: &[TextLine],
        exact: Option<loom_render::geometry::Affine>,
        opacity: f64,
    ) -> Result<(), Error> {
        if lines.iter().all(|line| line.opacity == 0.) {
            return Ok(());
        }
        if exact.is_none() {
            for line in lines {
                if !line.valid() {
                    return Err(Error::Geometry);
                }
            }
            if text::batch::plain_lines_valid(lines)? {
                let any_zoom = stage(|s| {
                    let mut any_zoom = false;
                    for t in lines {
                        let scale = finite(t.scale);
                        let ink = t.tint.map(|color| rgba(color).into());
                        let zooms = s.zooms(scale);
                        any_zoom |= zooms;
                        s.push(
                            None,
                            Shape::Text(
                                t.block,
                                t.line,
                                finite(t.x),
                                finite(t.baseline),
                                scale,
                                zooms,
                                finite((f64::from(t.opacity) * opacity) as f32),
                                ink,
                            ),
                        );
                    }
                    any_zoom
                });
                if any_zoom {
                    crate::desktop::frame_log::source(113);
                    crate::desktop::window::loom_host_redraw();
                }
                return Ok(());
            }
        }
        for mut line in lines.iter().copied() {
            if let Some(t) = exact {
                line = line.transformed(t)?;
            }
            self.text(line, opacity)?;
        }
        Ok(())
    }

    fn text(&self, t: TextLine, opacity: f64) -> Result<(), Error> {
        let clip = text::batch::line_clip(t.block, t.line)?;
        if let Some(edges) = &clip {
            let scale = f64::from(super::scale());
            let pixel = |edge: f32| {
                ((f64::from(t.x) + f64::from(edge) * f64::from(t.scale)) * scale).round()
            };
            let left = pixel(edges.start);
            let right = pixel(edges.end);
            if left >= right {
                return Ok(());
            }
            super::loom_clip_push(
                ((left + 0.25) / scale) as f32,
                t.baseline - 100_000.,
                ((right - left - 0.5) / scale) as f32,
                200_000.,
            );
        }
        super::loom_text_paint(
            t.block,
            t.line,
            t.x,
            t.baseline,
            t.scale,
            (f64::from(t.opacity) * opacity) as f32,
            t.tint.is_some(),
            t.tint.unwrap_or(0),
        );
        if clip.is_some() {
            super::loom_clip_pop();
        }
        Ok(())
    }

    fn draws_content(&self) -> bool {
        !self.part.is_some_and(|part| part.hides(CONTENT))
    }

    fn round(&mut self, clips: impl Iterator<Item = RoundedRect>) {
        for (slot, clip) in self.clips.iter_mut().zip(clips) {
            *slot = clip;
            self.depth += 1;
        }
    }

    fn departing(&self, picture: Picture) -> Result<(), Error> {
        self.picture(if self.pose.t == loom_render::geometry::Affine::IDENTITY { picture } else { picture.transformed(self.pose.t) }, self.pose.alpha)
    }

    fn list_picture(&self, index: u32, picture: Picture, opacity: f64) -> Result<(), Error> {
        let attached = self.list.attached.iter().any(|&(at, _)| at == index as usize);
        if !attached { return self.picture(picture, opacity); }
        let start = stage(|s| s.preparing.map(|_| s.frame.items.len()));
        self.picture(picture, opacity)?;
        if let Some(start) = start {
            stage(|s| s.viewport_images.extend(start..s.frame.items.len()));
        }
        Ok(())
    }

    fn sampled(&self, index: u32, magnitude: f64) -> Picture {
        let mut p = self.list.pictures[index as usize];
        if self.list.sampling != Default::default() {
            let pixels = magnitude * stage(|s| f64::from(s.scale));
            p.handle = media::runtime_samples::drawn(p.handle, self.list.sampling, [p.image.width * pixels, p.image.height * pixels]);
        }
        p
    }

    fn picture(&self, mut p: Picture, opacity: f64) -> Result<(), Error> {
        #[cfg(feature = "capture")]
        crate::desktop::window::painted_image(p.handle, p.image, opacity * f64::from(p.opacity));
        if p.handle != 0 && (opacity != 1. || p.opacity != 1. || self.blend.is_some() || !stage(|s| s.can_play())) {
            self.grouped_images.borrow_mut().insert(p.handle);
        }
        if self.depth != 0 {
            let scale = stage(|s| f64::from(s.scale));
            p.shape = p.shape.clipped(&self.clips[..self.depth], scale);
        }
        if p.shape.frame.width <= 0. || p.shape.frame.height <= 0. {
            return Ok(());
        }
        if p.handle == 0 && let Some(color) = p.tint {
            let quad = Quad { shape: p.shape, color, border: 0., border_color: 0, gradient: None };
            stage(|s| self.emit(s, quad, opacity * f64::from(p.opacity), [0., 1.]));
            return Ok(());
        }
        let unseen = p.tint.is_some_and(|color| color & 255 == 0);
        let [x, y, w, h] = placement(p.shape.frame);
        let [ix, iy, iw, ih] = placement(p.image);
        let [a, b, c, d] = p.shape.radii;
        super::loom_smooth_corners(p.shape.smooth);
        let drawn = media::loom_image_paint(
            p.handle,
            p.time,
            x,
            y,
            w,
            h,
            ix,
            iy,
            iw,
            ih,
            a,
            b,
            c,
            d,
            p.tint.unwrap_or(0),
            if unseen {
                0.
            } else {
                (f64::from(p.opacity) * opacity) as f32
            },
            p.grows,
            None,
        );
        super::loom_smooth_corners(false);
        scene_batch::note(&p, drawn || unseen);
        if !drawn && !unseen {
            if media::awaits_pixels(p.handle) {
                AWAITS_PICTURE.set(true);
                return Ok(());
            }
            return Err(Error::Resource);
        }
        Ok(())
    }

    fn brush(&self, gradient: Gradient, opacity: f64) -> Result<(), Error> {
        let stops = gradient.stops.slice(self.list.stops).ok_or(Error::Index)?;
        stage(|s| {
            s.stops.clear();
            s.angle = finite(gradient.angle);
            s.stops.extend(
                stops
                    .iter()
                    .map(|stop| (finite(stop.at), rgba(faded(stop.color, opacity)).into())),
            );
        });
        Ok(())
    }

    fn path(&self, path: Path, opacity: f64, scale: f32) -> Result<(), Error> {
        let t = path.transform;
        let verbs = path.verbs.slice(self.list.verbs).ok_or(Error::Index)?;
        let points = path
            .coordinates
            .slice(self.list.coordinates)
            .ok_or(Error::Index)?;
        let dashes = match path.style {
            PathStyle::Fill { .. } => &[][..],
            PathStyle::Stroke { dash, .. } => dash.slice(self.list.dashes).ok_or(Error::Index)?,
        };
        if let Some(gradient) = path.gradient {
            super::loom_path_begin();
            super::loom_path_trace(
                verbs.into(),
                points.into(),
                super::LoomPathPlace {
                    a: t.a,
                    b: t.b,
                    c: t.c,
                    d: t.d,
                    tx: t.tx,
                    ty: t.ty,
                },
            );
            self.brush(gradient, opacity)?;
            let color = faded(path.color, opacity);
            match path.style {
                PathStyle::Fill { even_odd } => super::loom_path_fill(color, even_odd),
                PathStyle::Stroke {
                    width,
                    miter,
                    cap,
                    join,
                    ..
                } => {
                    if !dashes.is_empty() {
                        stage(|s| s.dash.extend(dashes.iter().map(|v| (v * scale).max(0.01))));
                    }
                    super::loom_path_miter(miter);
                    super::loom_path_stroke(color, width, cap, join);
                }
            }
            return Ok(());
        }
        self.path_direct(verbs, points, dashes, t, path.style, path.color, opacity, scale);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn path_direct(
        &self,
        verbs: &[u8],
        points: &[f32],
        dashes: &[f32],
        t: loom_render::geometry::Affine,
        style: PathStyle,
        color: u32,
        opacity: f64,
        scale: f32,
    ) {
        let place = super::LoomPathPlace { a: t.a, b: t.b, c: t.c, d: t.d, tx: t.tx, ty: t.ty };
        super::loom_path_begin();
        super::loom_path_trace(verbs.into(), points.into(), place);
        let color = faded(color, opacity);
        match style {
            PathStyle::Fill { even_odd } => super::loom_path_fill(color, even_odd),
            PathStyle::Stroke {
                width,
                miter,
                cap,
                join,
                ..
            } => {
                if !dashes.is_empty() {
                    stage(|s| s.dash.extend(dashes.iter().map(|v| (v * scale).max(0.01))));
                }
                super::loom_path_miter(miter);
                let color = self.turn.take().map_or(color, |turn| {
                    super::cycle::cycle_path(&turn.colors, turn.ahead, turn.every).unwrap_or_else(|| {
                        self.is_refused.set(true);
                        color
                    })
                });
                let is_arc = self.arc.take().is_some_and(|(path, offset)| stage(|s| s.begin_arc(path, offset, place)));
                super::loom_path_stroke(color, width, cap, join);
                if is_arc && stage(|s| s.arc.take().is_some()) {
                    self.is_refused.set(true);
                }
            }
        }
    }

    fn spend(&mut self, count: usize) -> Result<(), Error> {
        self.remaining = self.remaining.checked_sub(count).ok_or(Error::Limit)?;
        Ok(())
    }

    fn shadow(&self, s: Shadow, opacity: f64) {
        let [x, y, w, h] = placement(s.shape.frame);
        let [a, b, c, d] = s.shape.radii;
        super::loom_smooth_corners(s.shape.smooth);
        super::loom_shadow(
            x,
            y,
            w,
            h,
            a,
            b,
            c,
            d,
            s.offset[0],
            s.offset[1],
            s.blur,
            s.spread,
            s.inset,
            faded(s.color, opacity),
        );
        super::loom_smooth_corners(false);
    }

    fn group(
        &mut self,
        layer: Layer,
        children: &[Command],
        opacity: f64,
        exact: Option<loom_render::geometry::Affine>,
    ) -> Result<(), Error> {
        let draw = |batch: &mut Self, items: &[Command], alpha| match exact {
            Some(t) => batch.exact(t, items, alpha),
            None => batch.draw(items, alpha),
        };
        match layer {
            Layer::Opacity(0.) => Ok(()),
            Layer::Opacity(1.) | Layer::Blur(0.) => draw(self, children, opacity),
            Layer::Opacity(alpha) => {
                if let Some(Command::Group { layer, children: n }) = children.first()
                    && *n as usize + 1 == children.len()
                    && matches!(self.list.layers[*layer as usize], Layer::Cut { .. })
                {
                    return draw(self, children, opacity * f64::from(alpha));
                }
                if (children.len() > 1 || matches!(children, [Command::Layers(_)]))
                    && layer::loom_fade_begin()
                {
                    draw(self, children, 1.)?;
                    if layer::loom_fade_end((opacity * f64::from(alpha)) as f32) {
                        return Ok(());
                    }
                }
                draw(self, children, opacity * f64::from(alpha))
            }
            Layer::Blend { mode, linear } => {
                if !layer::loom_fade_begin() {
                    return Err(Error::Effect);
                }
                draw(self, children, 1.)?;
                if !layer::loom_mix_end(mode, linear, opacity as f32) {
                    return Err(Error::Effect);
                }
                Ok(())
            }
            Layer::Composite(bounds) | Layer::Cut { bounds, .. } | Layer::Mask { bounds, .. } => {
                let clears = !matches!(layer, Layer::Mask { .. });
                let scale = stage(|s| f64::from(s.scale));
                let area = loom_render::geometry::Edges::frame(bounds).device(scale, false);
                if !area.positive() {
                    return Ok(());
                }
                let x = ((area.left - 1.) / scale) as f32;
                let y = ((area.top - 1.) / scale) as f32;
                let width = ((area.right - area.left + 2.) / scale) as f32;
                let height = ((area.bottom - area.top + 2.) / scale) as f32;
                if !super::loom_group_begin(x, y, width, height, clears) {
                    let visible = stage(|s| {
                        s.clips
                            .last()
                            .is_some_and(|clip| clip.intersects(&rect(x, y, width, height)))
                    });
                    return if visible { Err(Error::Effect) } else { Ok(()) };
                }
                if matches!(layer, Layer::Composite(_)) {
                    draw(self, children, opacity)?;
                    return super::loom_group_end(1, 1.)
                        .then_some(())
                        .ok_or(Error::Effect);
                }
                if let Layer::Cut { mode, .. } = layer {
                    let alpha = if matches!(mode, Cutout::DestinationOut) {
                        opacity
                    } else {
                        1.
                    };
                    draw(self, children, alpha)?;
                    let kind = if matches!(mode, Cutout::SourceOut) {
                        3
                    } else {
                        2
                    };
                    if !super::loom_group_end(kind, 1.) {
                        return Err(Error::Effect);
                    }
                    if matches!(mode, Cutout::Copy) {
                        draw(self, children, opacity)?
                    }
                    return Ok(());
                }
                let Layer::Mask { content, .. } = layer else {
                    unreachable!()
                };
                let (body, stencil) = children.split_at(content as usize);
                draw(self, body, opacity)?;
                super::loom_group_next();
                let saved = self.clips;
                let depth = self.depth;
                self.depth = 0;
                draw(self, stencil, 1.)?;
                self.clips = saved;
                self.depth = depth;
                if !super::loom_group_end(0, 1.) {
                    return Err(Error::Effect);
                }
                Ok(())
            }
            Layer::Strips { content } => {
                let (body, strips) = children.split_at(content as usize);
                for &strip in strips {
                    let Command::Quad(strip) = strip else { return Err(Error::Group) };
                    let Quad { shape, color, .. } = self.list.quads[strip as usize];
                    let [x, y, w, h] = placement(shape.frame);
                    super::loom_clip_push(x, y, w, h);
                    let drawn = draw(self, body, opacity * f64::from(color & 255) / 255.);
                    super::loom_clip_pop();
                    drawn?;
                }
                Ok(())
            }
            Layer::CrossFade { before, progress } => {
                let (old, new) = children.split_at(before as usize);
                swap_groups::dissolved(self, progress, opacity, |batch, leaving, opacity| {
                    draw(batch, if leaving { old } else { new }, opacity)
                })
            }
            Layer::Clip(f) => {
                let [x, y, w, h] = placement(f);
                super::loom_clip_push(x, y, w, h);
                draw(self, children, opacity)?;
                super::loom_clip_pop();
                Ok(())
            }
            Layer::RoundedClip(s) => {
                let scale = stage(|stage| f64::from(stage.scale));
                let clip = RoundedRect::pixels(s, scale);
                if !clip.rect.positive() {
                    return Ok(());
                }
                let shape = clip.points(scale);
                let [x, y, w, h] = placement(shape.frame);
                let [a, b, c, d] = shape.radii;
                super::loom_clip_push(x, y, w, h);
                layer::loom_round_begin();
                *self.clips.get_mut(self.depth).ok_or(Error::Limit)? = clip;
                self.depth += 1;
                draw(self, children, opacity)?;
                self.depth -= 1;
                layer::loom_round_end(x, y, w, h, a, b, c, d, s.smooth);
                super::loom_clip_pop();
                Ok(())
            }
            Layer::Transform(t) | Layer::Place(t) if self.direct_translation(t, children, opacity) => self.exact(t, children, opacity),
            Layer::Transform(t) | Layer::Place(t) => {
                if !soft::loom_turn_begin() {
                    return Err(Error::Effect);
                }
                self.draw(children, 1.)?;
                if !soft::loom_turn_end(
                    t.a as f32,
                    t.b as f32,
                    t.c as f32,
                    t.d as f32,
                    t.tx as f32,
                    t.ty as f32,
                    opacity as f32,
                ) {
                    return self.exact(t, children, opacity);
                }
                Ok(())
            }
            Layer::Project(projection) => {
                if !soft::loom_turn_begin() {
                    return Err(Error::Effect);
                }
                let result = self.draw(children, 1.);
                let [a, b, p, c, d, q, tx, ty, r] = projection.0.map(|v| v as f32);
                soft::loom_turn_depth(p, q, r);
                let alpha = if result.is_ok() { opacity as f32 } else { f32::NAN };
                soft::loom_turn_end(a, b, c, d, tx, ty, alpha);
                result
            }
            Layer::ContentShadow {
                offset,
                sigma,
                color,
            } => {
                soft::loom_shade_begin();
                draw(self, children, opacity)?;
                soft::loom_shade_end(offset[0], offset[1], sigma, color);
                Ok(())
            }
            Layer::Blur(sigma) => {
                soft::loom_blur_begin();
                draw(self, children, opacity)?;
                soft::loom_blur_end(sigma);
                Ok(())
            }
            Layer::AlphaFilter { bounds, filter } => {
                let reach = filter.radius.abs() + 3. * filter.blur;
                soft::loom_effect_begin(
                    bounds.x as f32,
                    bounds.y as f32,
                    bounds.width as f32,
                    bounds.height as f32,
                    reach,
                );
                let result = draw(self, children, opacity);
                let [r, g, b, a] = filter.tint;
                let arguments = [
                    [filter.radius, filter.blur, filter.gain, filter.bias],
                    [r, g, b, a],
                    [if filter.invert { 1. } else { 0. }, 0., 0., 0.],
                    [0.; 4],
                    [0.; 4],
                    [0.; 4],
                    [0.; 4],
                    [0.; 4],
                ];
                for v in arguments {
                    crate::desktop::shader::loom_shader_argument(v[0], v[1], v[2], v[3]);
                }
                let _ = soft::loom_effect_end(
                    9,
                    0.,
                    bounds.x as f32,
                    bounds.y as f32,
                    bounds.width as f32,
                    bounds.height as f32,
                    bounds.width as f32,
                    bounds.height as f32,
                    [].as_slice().into(),
                    0,
                );
                result
            }
            Layer::Shader { bounds, shader } => {
                let effect = &self.list.shaders[shader as usize];
                let starts = effect.starts.slice(self.list.shader_floats).ok_or(Error::Index)?;
                let passes = effect.passes.slice(self.list.shader_floats).ok_or(Error::Index)?;
                let (code, temporary) = match effect.kind {
                    loom_render::list::ShaderKind::Builtin(kind) => (kind.code(), 0),
                    loom_render::list::ShaderKind::Program { id, words } => {
                        let (program, temporary) = if id > 0 {
                            (id, 0)
                        } else {
                            let words = words.slice(self.list.shader_words).ok_or(Error::Index)?;
                            let opened = crate::desktop::shader_fill::loom_program_open(words.into());
                            (opened, opened)
                        };
                        if program == 0 {
                            return draw(self, children, opacity);
                        }
                        ((1u32 << 16) + program, temporary)
                    }
                };
                soft::loom_effect_begin(
                    bounds.x as f32,
                    bounds.y as f32,
                    bounds.width as f32,
                    bounds.height as f32,
                    effect.reach,
                );
                let result = draw(self, children, opacity);
                for v in effect.arguments {
                    crate::desktop::shader::loom_shader_argument(v[0], v[1], v[2], v[3]);
                }
                for pass in passes.chunks_exact(loom_render::passes::VALUES) {
                    soft::loom_effect_pass(pass[0], pass[1], pass[2] as u32, pass[3], pass[4], pass[5], pass[6]);
                }
                crate::desktop::shader_texture::bind(&effect.inputs);
                let _ = soft::loom_effect_end(
                    code,
                    effect.time,
                    bounds.x as f32,
                    bounds.y as f32,
                    bounds.width as f32,
                    bounds.height as f32,
                    bounds.width as f32,
                    bounds.height as f32,
                    starts.into(),
                    effect.columns,
                );
                if temporary > 0 {
                    crate::desktop::shader_fill::loom_program_close(temporary);
                }
                result
            }
            Layer::FillBlur { shape, passes } => {
                let values = passes.slice(self.list.shader_floats).ok_or(Error::Index)?;
                let [x, y, w, h] = placement(shape.frame);
                let [a, b, c, d] = shape.radii;
                soft::loom_fill_begin(x, y, w, h);
                let result = draw(self, children, 1.);
                for chunk in values.chunks_exact(loom_render::passes::VALUES + 2) {
                    soft::loom_fill_pass(
                        chunk[0],
                        chunk[1],
                        chunk[2] as u32,
                        chunk[3],
                        chunk[4],
                        chunk[5],
                        chunk[6],
                        chunk[7],
                        chunk[8],
                    );
                }
                let _ = soft::loom_fill_end(x, y, w, h, a, b, c, d, opacity as f32, w, h);
                result
            }
        }
    }
}

#[cfg(all(test, feature = "capture"))]
#[path = "gpui_tests.rs"]
mod tests;
#[cfg(all(test, feature = "capture"))]
#[path = "backdrop_blur_blend_tests.rs"]
mod backdrop_blur_blend_tests;
#[cfg(all(test, feature = "capture", any(target_os = "linux", target_os = "windows")))]
#[path = "hosted_page_tests.rs"]
mod hosted_page_tests;

pub fn window_surface(window: &Window) -> Surface {
    let size = window.viewport_size();
    Surface {
        width: size.width.into(),
        height: size.height.into(),
        scale: window.scale_factor(),
        effects: window.supports_backdrop_effects()
            && glass::is_allowed()
            && window
                .gpu_specs()
                .is_some_and(|gpu| !gpu.is_software_emulated),
    }
}
