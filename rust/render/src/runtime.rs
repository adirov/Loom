use crate::{
    Frame,
    list::{BoxShape, DisplayList, Error, MAX_COMMANDS, Picture, Quad, TextLine, frame_ok},
};
use loom_runtime::display::ThumbGlass;
pub use loom_runtime::controls::field_capture::{classification, classify_properties, empty_host_slot, texture_source};
pub use loom_runtime::{
    access::{AccessHost, SpokenField},
    controls::{
        Point,
        actions::Tap,
        batch::{Input as PageInput, TimedInput},
        wheel::Phase as WheelPhase,
    },
    display::{Display, DisplayLayer, FlightGroup, Grid, KeptRange, Op, Pose, Rgba, Speck, TextReveal, Theme},
    identity::InstanceId,
    layout::page::PageLayout,
    layout::style::Align,
    model::SlotId,
    page::{AccessAction, Page, Scroll, Snapshot, Surface as PageSurface, effects, hosted::recolor_animation},
    session::{Event as PageEvent, Input as StateInput},
};

#[derive(Clone, Copy)]
pub struct HostedPage<'a> {
    pub instance: u32,
    pub page: RuntimeFrame<'a>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct HostedBlink {
    pub color: u32,
    pub elapsed: f64,
    pub interval: f64,
}

impl HostedBlink {
    pub fn sample(self, after: f64) -> (bool, f64) {
        let turns = (self.elapsed + after).max(0.) / self.interval;
        (turns.floor() % 2. == 0., (1. - turns.fract()) * self.interval + 0.01)
    }
}

pub trait Bindings {
    fn background(&self) -> u32 { 0 }
    fn presented_origin(&self) -> [f64; 2] { [0.; 2] }
    fn blinks(&self) -> &[(u32, HostedBlink)] { &[] }
    fn hosted_blink(&self, instance: u32) -> Option<HostedBlink> {
        let layers = self.blinks();
        layers.binary_search_by_key(&instance, |p| p.0).ok().map(|i| layers[i].1)
    }
    fn dust_layers(&self) -> &[(u32, &crate::word_dust::HostedDust)] { &[] }
    fn hosted_dust(&self, instance: u32) -> Option<&crate::word_dust::HostedDust> {
        let layers = self.dust_layers();
        layers.binary_search_by_key(&instance, |p| p.0).ok().map(|i| layers[i].1)
    }
    fn token_field(&self, _instance: u32) -> Option<&crate::token_field::Layer> {
        None
    }
    fn keeps(&self, _commands: std::ops::Range<u32>) -> bool { false }
    fn particle_art(&self, _art: u32) -> Option<&crate::page_images::ImageAsset> { None }
    fn pattern_image(&self, _pattern: u32) -> Option<&crate::page_images::ImageAsset> { None }
    fn row_icon(&self, _label: u32) -> Option<&crate::page_images::ImageAsset> { None }
    fn mask_image(&self, _operand: u32) -> Option<&crate::page_images::ImageAsset> { None }
    fn segment_icon(&self, _element: u32, _index: usize) -> Option<&crate::page_images::ImageAsset> { None }
    fn previous_chart(&self, _instance: u32) -> Option<(DisplayList<'_>, f64)> { None }
    fn step_fills(&self, _instance: u32) -> Option<DisplayList<'_>> { None }
    fn raises_thumbs(&self) -> bool { false }
    fn raised_thumb(&self, _instance: u32) -> Option<(ThumbGlass, DisplayList<'_>)> { None }
    fn tooltip(&self) -> Option<DisplayList<'_>> { None }
    fn edit_menus(&self) -> &[crate::edit_menu::EditMenuDrawing] { &[] }

    fn scene_picture(&self, _instance: u32) -> Option<u32> { None }
    fn shader_text(&self, _instance: u32) -> Option<&[TextLine]> { None }
    fn effect(&self, _name: &str) -> Option<&crate::bindings::SceneEffect> { None }

    fn scene_shape(&self, instance: u32, element: u32, frame: Frame) -> Result<BoxShape, Error> {
        let mut shape = BoxShape { frame, ..Default::default() };
        if let Some(layout) = self.layout() {
            if layout.element(instance as usize) != Some(element)
                || layout.layout.tree.nodes.get(element as usize).is_none()
            {
                return Err(Error::Index);
            }
            if layout.paint(element).clips {
                let layer = DisplayLayer { instance, element, frame, clip: frame, opacity: 1., ops: 0 };
                (shape.radii, shape.smooth) = self.corners(&layer)?;
            }
        }
        Ok(shape)
    }

    fn grouped_media(&self) -> &[(u64, crate::hosted_exit::MediaFrame)] {
        &[]
    }

    fn departing_pictures(&self) -> &[Picture] {
        &[]
    }

    fn departing_before(&self) -> &[(u32, Picture)] {
        &[]
    }

    fn hosted_pictures(&self) -> &[(u32, Picture)] {
        &[]
    }

    fn hosted_sampling(&self, _instance: u32) -> crate::sampling::Sampling {
        crate::sampling::Sampling::Linear
    }

    fn blurs_itself(&self, _picture: u32) -> bool {
        true
    }

    fn cuts_blur(&self, _instance: u32) -> bool {
        true
    }

    fn hosted_part(&self, _instance: u32) -> Option<crate::planes::Part<'_>> {
        None
    }

    fn hosted_pages(&self) -> &[HostedPage<'_>] {
        &[]
    }

    fn hosted_clip(&self, layer: &DisplayLayer) -> Result<Option<BoxShape>, Error> {
        if self.layout().is_none() || self.hosted_pages().binary_search_by_key(&layer.instance, |h| h.instance).is_err() {
            return Ok(None);
        }
        let (radii, smooth) = self.corners(layer)?;
        Ok((radii != [0.; 4]).then_some(BoxShape { frame: layer.frame, radii, smooth }))
    }

    fn media_source(&self, _layer: &DisplayLayer) -> Option<String> {
        None
    }

    fn layout(&self) -> Option<&PageLayout> {
        None
    }

    fn border(&self, _layer: &DisplayLayer) -> Result<Option<DisplayList<'_>>, Error> {
        Ok(None)
    }

    fn corners(&self, _layer: &DisplayLayer) -> Result<([f32; 4], bool), Error> {
        Err(Error::Resource)
    }
    fn text_layer(
        &self,
        _layer: &DisplayLayer,
    ) -> Option<Result<crate::page_text::TextLayer<'_>, Error>> {
        None
    }
    fn text(
        &self,
        _layer: &DisplayLayer,
        _frame: Frame,
        _rgba: Rgba,
        _align: Align,
    ) -> Result<&[TextLine], Error> {
        Err(Error::Resource)
    }
    fn letters(&self, _instance: u32, _copy: u8) -> Result<crate::page_text::ShownLetters<'_>, Error> {
        Err(Error::Resource)
    }
    fn text_clip(&self, _layer: &DisplayLayer) -> Result<Option<crate::Frame>, Error> {
        Ok(None)
    }
    fn text_emoji(&self, _layer: &DisplayLayer) -> Result<usize, Error> {
        Ok(0)
    }
    fn text_backgrounds(&self, _layer: &DisplayLayer) -> Result<&[crate::page_text::TextBackground], Error> {
        Ok(&[])
    }
    fn text_spoilers(&self, _layer: &DisplayLayer) -> Result<&[crate::Frame], Error> {
        Ok(&[])
    }
    fn text_display(&self) -> Option<&Display> {
        None
    }
    fn text_quotes(&self, _layer: &DisplayLayer) -> Result<&[crate::page_text::QuoteBox], Error> {
        Ok(&[])
    }
    fn attachments(&self, _layer: &DisplayLayer) -> Result<&[Picture], Error> {
        Ok(&[])
    }
    fn search_shift(&self, _layer: &DisplayLayer) -> Result<f64, Error> {
        Ok(0.)
    }
    fn text_parts(&self, _layer: &DisplayLayer) -> Result<crate::page_text::TextParts<'_>, Error> {
        Ok(Default::default())
    }
    fn text_icons(&self, _layer: &DisplayLayer) -> Result<&[crate::search_icon::IconMark], Error> {
        Ok(&[])
    }
    fn reveal_bands(&self, _instance: u32) -> Result<Option<&[Frame]>, Error> {
        Ok(None)
    }
    fn placed_picture(&self, _layer: &DisplayLayer) -> Result<Option<DisplayList<'_>>, Error> {
        Ok(None)
    }
    fn picture(&self, _layer: &DisplayLayer, _frame: Frame) -> Result<Picture, Error> {
        Err(Error::Resource)
    }
    fn vector_source(
        &self,
        _layer: &DisplayLayer,
    ) -> Option<(&[crate::vector::VectorPicture<'_>], crate::list::Trust)> {
        None
    }
    fn vector(
        &self,
        _layer: &DisplayLayer,
        _frame: Frame,
        _id: u32,
        _color: Rgba,
        _tint: Option<Rgba>,
    ) -> Result<DisplayList<'_>, Error> {
        Err(Error::Resource)
    }
    fn segment_label(
        &self,
        _text: &str,
        _font: f32,
        _scale: f32,
        _point: [f32; 2],
        _light: bool,
        _read: bool,
    ) -> Option<(f32, Option<crate::scene_lens::Coverage>)> {
        None
    }
}

impl Bindings for () {}

impl Bindings for PageLayout {
    fn layout(&self) -> Option<&PageLayout> {
        Some(self)
    }
}

pub fn resolved_pose(mut pose: Pose, right_to_left: bool) -> Pose {
    if pose.flips && right_to_left {
        pose.scale[1] = -pose.scale[1];
    }
    pose.flips = false;
    pose
}

pub fn layer_pose(layout: &PageLayout, layer: &DisplayLayer) -> Pose {
    let pose = layout.pose(layer.element);
    if !pose.flips {
        return pose;
    }
    let rtl = layout
        .layout
        .tree
        .nodes
        .get(layer.element as usize)
        .is_some_and(|node| node.has(loom_runtime::layout::tree::bit::RTL));
    resolved_pose(pose, rtl)
}

pub fn transform(frame: Frame, pose: Pose) -> Result<crate::geometry::Affine, Error> {
    use crate::geometry::Affine;
    let x = frame.x + frame.width * 0.5;
    let y = frame.y + frame.height * 0.5;
    let angle = pose.rotation * std::f64::consts::PI / 180.;
    let (sin, cos) = angle.sin_cos();
    let t = Affine {
        tx: -x,
        ty: -y,
        ..Affine::IDENTITY
    }
    .then(Affine {
        a: cos,
        b: sin,
        c: -sin,
        d: cos,
        ..Affine::IDENTITY
    })
    .then(Affine {
        a: pose.scale[0] * pose.scale[1],
        d: pose.scale[0] * pose.scale[2],
        ..Affine::IDENTITY
    })
    .then(Affine {
        tx: x + pose.offset[0],
        ty: y + pose.offset[1],
        ..Affine::IDENTITY
    });
    if t.is_finite() {
        Ok(t)
    } else {
        Err(Error::Geometry)
    }
}

#[derive(Clone, Copy)]
pub struct RuntimeFrame<'a> {
    pub display: &'a Display,
    pub resources: &'a dyn Bindings,
}

impl<'a> RuntimeFrame<'a> {
    pub fn has_hosted_content(&self, instance: u32) -> bool {
        self.hosted(instance).is_some() || self.hosted_picture(instance).is_some() || self.resources.hosted_dust(instance).is_some() || self.resources.hosted_blink(instance).is_some()
    }

    pub fn hosted_picture(&self, instance: u32) -> Option<Picture> {
        let pictures = self.resources.hosted_pictures();
        let index = pictures.binary_search_by_key(&instance, |p| p.0).ok()?;
        Some(pictures[index].1)
    }

    pub fn hosted(&self, instance: u32) -> Option<RuntimeFrame<'a>> {
        let hosts = self.resources.hosted_pages();
        hosts
            .binary_search_by_key(&instance, |h| h.instance)
            .ok()
            .map(|i| hosts[i].page)
    }

    pub fn compose(self, commands: DisplayList<'a>) -> Input<'a> {
        Input::Composed(self, commands)
    }
}

#[derive(Clone, Copy)]
pub enum Input<'a> {
    Runtime(RuntimeFrame<'a>),
    Composed(RuntimeFrame<'a>, DisplayList<'a>),
    Commands(DisplayList<'a>),
}

impl<'a> From<DisplayList<'a>> for Input<'a> {
    fn from(value: DisplayList<'a>) -> Self {
        Self::Commands(value)
    }
}
impl<'a> From<RuntimeFrame<'a>> for Input<'a> {
    fn from(value: RuntimeFrame<'a>) -> Self {
        Self::Runtime(value)
    }
}
impl<'a> From<&'a Display> for Input<'a> {
    fn from(display: &'a Display) -> Self {
        Self::Runtime(RuntimeFrame {
            display,
            resources: &(),
        })
    }
}

fn color_ok(color: Rgba) -> bool {
    color.into_iter().fold(true, |ok, v| ok & v.is_finite())
}

#[inline]
pub fn packed([r, g, b, a]: Rgba, opacity: f64) -> u32 {
    u32::from_be_bytes([r, g, b, a * opacity].map(|v| (v * 255.).round() as u8))
}

impl Input<'_> {
    pub fn validate(&self) -> Result<(), Error> {
        self.validated_solid_clip().map(|_| ())
    }

    pub fn validated_solid_clip(&self) -> Result<Option<Frame>, Error> {
        let frame = match self {
            Self::Commands(list) => return list.validate().map(|_| None),
            Self::Runtime(frame) => frame,
            Self::Composed(frame, commands) => {
                commands.validate_layers(frame.display.layers.len())?;
                frame
            }
        };
        let display = frame.display;
        if !display.is_complete()
            || display.layers.len() > MAX_COMMANDS
            || display.ops.len() > MAX_COMMANDS
        {
            return Err(Error::Limit);
        }
        if display
            .layers
            .first()
            .map_or(!display.ops.is_empty(), |l| l.ops != 0)
        {
            return Err(Error::Index);
        }
        let departing = frame.resources.departing_pictures();
        if departing.len() > MAX_COMMANDS || departing.iter().any(|p| !p.valid()) {
            return Err(Error::Resource);
        }
        let departing_before = frame.resources.departing_before();
        if departing_before.len() > MAX_COMMANDS || departing_before.iter().any(|(_, p)| !p.valid()) {
            return Err(Error::Resource);
        }
        let pictures = frame.resources.hosted_pictures();
        if pictures.len() > MAX_COMMANDS
            || pictures.windows(2).any(|p| p[0].0 >= p[1].0)
            || pictures.iter().any(|(_, p)| !p.valid())
        {
            return Err(Error::Resource);
        }
        let hosts = frame.resources.hosted_pages();
        if hosts.len() > MAX_COMMANDS || hosts.windows(2).any(|p| p[0].instance >= p[1].instance) {
            return Err(Error::Index);
        }
        let mut clip = display
            .layers
            .first()
            .filter(|_| {
                pictures.is_empty()
                    && departing.is_empty()
                    && departing_before.is_empty()
                    && hosts.is_empty()
                    && display.flight_groups().is_empty()
                    && display.ops.len() >= 32
                    && matches!(self, Self::Runtime(_))
            })
            .map(|l| l.clip);
        let layout = frame.resources.layout();
        let mut last = 0;
        for layer in &display.layers {
            if layout.is_some_and(|p| p.element(layer.instance as usize) != Some(layer.element)) {
                return Err(Error::Index);
            }
            if layer.ops < last || layer.ops as usize > display.ops.len() {
                return Err(Error::Index);
            }
            if !(frame_ok(layer.frame) & frame_ok(layer.clip) & layer.opacity.is_finite()) {
                return Err(Error::Geometry);
            }
            if let Some(first) = clip
                && (layer.opacity != 1.
                    || first != layer.clip
                    || layout.is_some_and(|l| layer_pose(l, layer) != Pose::default()))
            {
                clip = None;
            }
            last = layer.ops;
        }
        for &op in &display.ops {
            if !matches!(op, Op::Fill {radius:0., ellipse:false, color, ..} if color[3] == 1.) {
                clip = None;
            }
            let ok = match op {
                Op::Fill {
                    frame,
                    color,
                    radius,
                    ..
                } => frame_ok(frame) & color_ok(color) & (radius as f32).is_finite(),
                Op::Stroke {
                    frame,
                    color,
                    radius,
                    width,
                } => {
                    frame_ok(frame)
                        && color_ok(color)
                        && (radius as f32).is_finite()
                        && (width as f32).is_finite()
                        && width >= 0.
                }
                Op::Corners { frame, color } | Op::Text { frame, color, .. } => {
                    frame_ok(frame) && color_ok(color)
                }
                Op::Picture { frame, radius } => frame_ok(frame) && (radius as f32).is_finite(),
                Op::Vector {
                    frame, color, tint, ..
                } => frame_ok(frame) && color_ok(color) && tint.is_none_or(color_ok),
            };
            if !ok {
                return Err(Error::Geometry);
            }
        }
        Ok(clip)
    }
}

pub fn rectangle(op: Op, opacity: f64) -> Option<Quad> {
    let (frame, radius, color, border, border_color) = match op {
        Op::Fill {
            frame,
            color,
            radius,
            ellipse,
        } => {
            let radius = if ellipse {
                frame.width.min(frame.height) * 0.5
            } else {
                radius
            };
            (frame, radius, packed(color, opacity), 0., 0)
        }
        Op::Stroke {
            frame,
            color,
            radius,
            width,
        } => (frame, radius, 0, width as f32, packed(color, opacity)),
        _ => return None,
    };
    let radius = radius.clamp(0., frame.width.min(frame.height).max(0.) * 0.5) as f32;
    Some(Quad {
        shape: BoxShape {
            frame,
            radii: [radius; 4],
            smooth: false,
        },
        color,
        border,
        border_color,
        gradient: None,
    })
}

pub use loom_runtime::layout::box_model::Size;

pub struct DisplayCache {
    display: Display,
    revision: crate::list::Revision,
}

impl DisplayCache {
    pub fn new(session: u64) -> Self {
        Self {
            display: Display::default(),
            revision: crate::list::Revision {
                session,
                display: 0,
                resources: 0,
            },
        }
    }

    pub fn refresh(
        &mut self,
        layout: &mut PageLayout,
        viewport: Size,
        grid: Grid,
        resources: u64,
    ) -> Result<bool, Error> {
        if !viewport.width.is_finite()
            || !viewport.height.is_finite()
            || viewport.width < 0.
            || viewport.height < 0.
            || grid.factor <= 0.
            || grid.backing <= 0.
            || !(grid.factor * grid.backing).is_finite()
            || grid.factor * grid.backing == 0.
        {
            return Err(Error::Surface);
        }
        let rebuilt = layout.display(viewport, grid, &mut self.display);
        if !self.display.is_complete() {
            return Err(Error::Limit);
        }
        let changed = rebuilt || resources != self.revision.resources;
        if rebuilt {
            self.revision.display = self.revision.display.wrapping_add(1);
        }
        self.revision.resources = resources;
        Ok(changed)
    }

    pub fn revision(&self) -> crate::list::Revision {
        self.revision
    }
    pub fn display(&self) -> &Display {
        &self.display
    }
    pub fn frame<'a>(&'a self, resources: &'a dyn Bindings) -> RuntimeFrame<'a> {
        RuntimeFrame {
            display: &self.display,
            resources,
        }
    }
}
