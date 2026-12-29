use super::defaults::Named;
use super::motion::FRAME;
use super::paint::Paint;
use super::theme::{Ink, Rgba};
use crate::identity::InstanceId;
use crate::layout::box_model::{Insets, Size};
use crate::layout::page::PageLayout;
use crate::layout::style::{Align, flag};
use crate::layout::tree::{Kind, NIL, bit};
use crate::model::Frame;
use std::ops::Range;

pub(super) const MAX_LAYERS: usize = 200_000;
pub(super) const MAX_DEPTH: usize = 512;
const THIN: f64 = 1.0 / 1024.0;
const MANY: usize = 8;
const REST: u32 = 63;

#[inline(never)]
fn blank_scene() -> Box<super::Scene> {
    Default::default()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub factor: f64,
    pub backing: f64,
}

impl Default for Grid {
    fn default() -> Self {
        Self { factor: 1.0, backing: 1.0 }
    }
}

impl Grid {
    pub fn density(self) -> f64 {
        self.backing * self.factor
    }

    pub fn snapped(self, frame: Frame) -> Frame {
        let edge = |v: f64| (v * self.density()).round() / self.density();
        let (x, y) = (edge(frame.x), edge(frame.y));
        Frame {
            x,
            y,
            width: (edge(frame.x + frame.width) - x).max(0.),
            height: (edge(frame.y + frame.height) - y).max(0.),
        }
    }

    fn ends_inside_pixel(self, length: f64) -> bool {
        (length * self.density()).fract() != 0.0
    }

    fn stroke(self, width: f64) -> f64 {
        if width <= 0.0 { 0.0 } else { width.max(1.0 / self.density()) }
    }

    pub(super) fn line(self, width: f64) -> f64 {
        if width <= 0.0 {
            return width;
        }
        let pixels = if width <= 1.0 / self.backing { 1.0 } else { (width * self.density() - 0.501).ceil().max(1.0) };
        pixels / self.density()
    }

    fn divider(self, mut ink: Frame, vertical: bool) -> Frame {
        let side = if vertical { &mut ink.width } else { &mut ink.height };
        *side = self.line(*side);
        ink
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Fill {
        frame: Frame,
        color: Rgba,
        radius: f64,
        ellipse: bool,
    },
    Corners {
        frame: Frame,
        color: Rgba,
    },
    Stroke {
        frame: Frame,
        color: Rgba,
        width: f64,
        radius: f64,
    },
    Text {
        frame: Frame,
        color: Rgba,
        align: Align,
    },
    Picture {
        frame: Frame,
        radius: f64,
    },
    Vector {
        frame: Frame,
        picture: u32,
        color: Rgba,
        tint: Option<Rgba>,
    },
}

impl Op {
    pub fn frame(&self) -> Frame {
        match *self {
            Self::Fill { frame, .. }
            | Self::Corners { frame, .. }
            | Self::Stroke { frame, .. }
            | Self::Text { frame, .. }
            | Self::Picture { frame, .. }
            | Self::Vector { frame, .. } => frame,
        }
    }

    fn put(&mut self, x: f64, y: f64) {
        let (Op::Fill { frame, .. }
        | Op::Corners { frame, .. }
        | Op::Stroke { frame, .. }
        | Op::Text { frame, .. }
        | Op::Picture { frame, .. }
        | Op::Vector { frame, .. }) = self;
        frame.x = x;
        frame.y = y;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayLayer {
    pub element: u32,
    pub instance: u32,
    pub frame: Frame,
    pub clip: Frame,
    pub opacity: f64,
    pub ops: u32,
}

#[derive(Clone, Copy)]
struct Place {
    at: [f64; 2],
    clipper: u32,
    insets: bool,
}

#[derive(Clone, Copy)]
struct Seen {
    element: u32,
    first: u32,
    end: u32,
    ink: Ink,
    local: [f64; 2],
    chain: [u64; 2],
    even: [bool; 2],
    view: [f64; 4],
    inside: [bool; 2],
    clips: bool,
}

#[derive(Default)]
struct Written {
    layers: Vec<DisplayLayer>,
    ops: Vec<Op>,
    places: Vec<Place>,
    seen: Vec<Seen>,
}

#[derive(Default)]
pub struct Display {
    pub(crate) flights: Vec<super::FlightGroup>,
    pub layers: Vec<DisplayLayer>,
    pub ops: Vec<Op>,
    drawing: Option<Box<super::Scene>>,
    thumbs: Vec<(InstanceId, super::ThumbLook)>,
    pub(super) presenting: bool,
    pub(crate) scene_only: bool,
    pub(crate) exits: super::Exits,
    pub(crate) flat_dirty: bool,
    pub(crate) skip_field_labels: bool,
    places: Vec<Place>,
    seen: Vec<Seen>,
    last: Written,
    above: Vec<[f64; 2]>,
    order: Vec<u32>,
    breaks: usize,
    uneven: [usize; 2],
    clips: usize,
    kept: usize,
    rests: u32,
    renumbered: bool,
    overflow: bool,
    pictures: usize,
    turn: u64,
    shown: Option<([u64; 5], Size, Grid)>,
}

impl Display {
    pub fn panel(layout: &PageLayout, instance: usize, grid: Grid) -> Option<Self> {
        let root = layout.element(instance)?;
        let (size, drawing) = layout.panel_scene(root, grid)?;
        Some(Self {
            drawing: Some(Box::new(drawing)),
            shown: Some(([0; 5], size, grid)),
            ..Self::default()
        })
    }

    fn is_visible(&self, at: usize) -> bool {
        self.ops(at).iter().any(|op| match *op {
            Op::Fill { color, .. } | Op::Corners { color, .. } | Op::Stroke { color, .. } => color[3] > 0.,
            Op::Text { .. } | Op::Picture { .. } | Op::Vector { .. } => true,
        })
    }

    pub fn show_texture(&mut self, layout: &PageLayout, source: u32, grid: Grid) -> Option<Size> {
        let mut drawing = self.drawing.take().unwrap_or_default();
        let size = layout.texture_scene(source, grid, &mut drawing);
        self.shown = size.map(|size| ([0; 5], size, grid));
        self.drawing = Some(drawing);
        size
    }

    pub fn project(&self, layout: &PageLayout, previous: Option<&mut Self>, includes: impl Fn(u32) -> bool) -> Option<Self> {
        if !self.scene_only { return None; }
        let source = self.drawing()?;
        let mut drawing = blank_scene();
        drawing.session_id = source.session_id;
        if let Some(last) = previous.and_then(Self::drawing_mut) {
            drawing.commands = std::mem::take(&mut last.commands);
            drawing.commands.clear();
        }
        if !source.copy_visible(&mut drawing, &includes)
            && (!layout.project_scene(self, &mut drawing, Some(&includes))
                || drawing.commands.iter().chain(&drawing.entering_media).any(|item| !includes(item.instance)))
        {
            return None;
        }
        Some(Self { drawing: Some(drawing), shown: self.shown, presenting: self.presenting, ..Self::default() })
    }

    pub fn drawing(&self) -> Option<&super::Scene> {
        self.drawing.as_deref()
    }

    pub(crate) fn drawing_mut(&mut self) -> Option<&mut super::Scene> {
        self.drawing.as_deref_mut()
    }

    pub fn set_timer_wall(&mut self, wall: Option<f64>) {
        self.drawing.get_or_insert_default().set_timer_wall(wall);
    }

    pub(crate) fn show_thumbs(&mut self, thumbs: Vec<(InstanceId, super::ThumbLook)>) -> bool {
        let changed = self.thumbs != thumbs;
        self.thumbs = thumbs;
        changed
    }

    pub fn thumb(&self, id: InstanceId) -> Option<super::ThumbLook> {
        self.thumbs.iter().find(|t| t.0 == id).map(|t| t.1)
    }

    pub fn ops(&self, layer: usize) -> &[Op] {
        let first = self.layers[layer].ops as usize;
        let end = self.layers.get(layer + 1).map_or(self.ops.len(), |next| next.ops as usize);
        &self.ops[first..end]
    }

    pub fn surface(&self) -> Option<(Size, Grid)> {
        self.shown.map(|(_, size, grid)| (size, grid))
    }

    pub fn is_complete(&self) -> bool {
        !self.overflow && self.drawing.as_ref().is_none_or(|scene| scene.is_complete())
    }

    pub fn kept_layers(&self) -> usize {
        self.kept
    }

    fn turn_over(&mut self, keeps: bool) {
        if keeps {
            std::mem::swap(&mut self.layers, &mut self.last.layers);
            std::mem::swap(&mut self.ops, &mut self.last.ops);
            std::mem::swap(&mut self.places, &mut self.last.places);
            std::mem::swap(&mut self.seen, &mut self.last.seen);
        } else {
            self.last.seen.clear();
        }
        self.layers.clear();
        self.ops.clear();
        self.places.clear();
        self.seen.clear();
        self.above.clear();
        self.order.clear();
        self.kept = 0;
        self.overflow = false;
    }
}

pub(crate) fn crossing(a: Frame, b: Frame) -> Frame {
    let (x, width) = crossing_axis(a.x, a.width, b.x, b.width);
    let (y, height) = crossing_axis(a.y, a.height, b.y, b.height);
    Frame { x, y, width, height }
}

fn pads(kind: Kind) -> bool {
    matches!(kind, Kind::Divider | Kind::Image | Kind::Svg)
}

fn layer_clip(frame: Frame) -> Frame {
    let right = frame.x + frame.width;
    let bottom = frame.y + frame.height;
    Frame { width: right - frame.x, height: bottom - frame.y, ..frame }
}

fn crossing_axis(a: f64, a_size: f64, b: f64, b_size: f64) -> (f64, f64) {
    let a_end = a + a_size;
    let b_end = b + b_size;
    let start = a.max(b);
    let end = a_end.min(b_end);
    const SMALLEST_POSITIVE: f64 = f64::from_bits(1);
    let keep_a = (a >= b) & (a_end <= b_end);
    let keep_b = (b >= a) & (b_end <= a_end);
    let size = if keep_b { b_size } else { end - start };
    let size = if keep_a { a_size } else { size };
    let size = if end > start { size.max(SMALLEST_POSITIVE) } else { 0.0 };
    (start, size)
}

#[cfg(test)]
mod crossing_tests {
    use super::{crossing, empty};
    use crate::model::Frame;

    #[test]
    fn layer_clip_uses_the_distance_between_absolute_edges() {
        let viewport = Frame { x: 0., y: 0., width: 1024., height: 2048. };
        let frame = Frame { x: 590., y: 1235., width: 180. * 0.33, height: 12.6 };
        let bounded = crossing(viewport, frame);
        assert_eq!(bounded.width.to_bits(), frame.width.to_bits());
        let clip = super::layer_clip(bounded);
        assert_eq!(clip.width.to_bits(), (649.4_f64 - 590.).to_bits());
        assert_eq!(clip.height.to_bits(), (1247.6_f64 - 1235.).to_bits());
    }

    #[test]
    fn crossing_preserves_the_smallest_positive_width() {
        let a = Frame { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };
        let b = Frame { width: f64::from_bits(1), ..a };
        assert_eq!(crossing(a, b).width.to_bits(), b.width.to_bits());
    }

    #[test]
    fn crossing_preserves_a_contained_size_on_each_axis() {
        let a = Frame { x: 10.2, y: 0.0, width: 3.4, height: 12.0 };
        let b = Frame { x: 0.0, y: 6.1, width: 20.0, height: 2.3 };

        for result in [crossing(a, b), crossing(b, a)] {
            assert_eq!(result.x.to_bits(), a.x.to_bits());
            assert_eq!(result.y.to_bits(), b.y.to_bits());
            assert_eq!(result.width.to_bits(), a.width.to_bits());
            assert_eq!(result.height.to_bits(), b.height.to_bits());
        }
    }

    #[test]
    fn crossing_subtracts_only_a_partially_clipped_size() {
        let a = Frame { x: 0.0, y: 0.0, width: 12.0, height: 12.0 };
        let b = Frame { x: 10.2, y: 6.1, width: 3.4, height: 2.3 };
        let result = crossing(a, b);

        assert_eq!(result.width.to_bits(), (12.0_f64 - b.x).to_bits());
        assert_eq!(result.height.to_bits(), b.height.to_bits());
    }

    #[test]
    fn crossing_keeps_empty_intervals_empty() {
        let a = Frame { x: 0.0, y: 0.0, width: 12.0, height: 12.0 };
        for x in [12.0, 13.0] {
            let b = Frame { x, y: 6.1, width: 3.4, height: 2.3 };
            assert!(empty(crossing(a, b)));
        }

        let a = Frame { x: 9_007_199_254_740_992.0, y: 0.0, width: 4.0, height: 12.0 };
        let b = Frame { x: a.x, y: 0.0, width: 0.5, height: 12.0 };
        assert!(empty(crossing(a, b)));
    }
}

pub(super) fn empty(frame: Frame) -> bool {
    !(frame.width > 0.0 && frame.height > 0.0)
}

pub(super) fn inset(frame: Frame, by: Insets) -> Frame {
    Frame {
        x: frame.x + by.leading,
        y: frame.y + by.top,
        width: (frame.width - (by.leading + by.trailing)).max(0.0),
        height: (frame.height - (by.top + by.bottom)).max(0.0),
    }
}

pub(super) const NOWHERE: [f32; 4] = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
pub(super) const EVERYWHERE: [f32; 4] = [f32::NEG_INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::INFINITY];

fn is_dyadic(value: f64) -> bool {
    let bits = value.to_bits() & !(1 << 63);
    if bits < (1.0_f64 / 1024.0).to_bits() {
        return bits == 0;
    }
    if bits >= 1e9_f64.to_bits() {
        return false;
    }
    let exponent = (bits >> 52) as u32;
    let fractional = 1023 + 52 - 10 - exponent;
    bits.trailing_zeros() >= fractional
}

fn below(value: f64) -> f32 {
    (value - value.abs() * 1e-6 - 0.01) as f32
}

fn beyond(value: f64) -> f32 {
    (value + value.abs() * 1e-6 + 0.01) as f32
}

pub(super) fn around(frame: Frame) -> [f32; 4] {
    let (right, bottom) = (frame.x + frame.width, frame.y + frame.height);
    let sides = [below(frame.x), below(frame.y), beyond(right), beyond(bottom)];
    if sides.iter().any(|side| side.is_nan()) { EVERYWHERE } else { sides }
}

pub(super) fn joined(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

pub(super) fn moved(reach: [f32; 4], by: [f64; 2]) -> [f32; 4] {
    if reach == NOWHERE || by == [0.0; 2] {
        return reach;
    }
    let [left, top, right, bottom] = reach.map(f64::from);
    let sides = [
        below(left + by[0]),
        below(top + by[1]),
        beyond(right + by[0]),
        beyond(bottom + by[1]),
    ];
    if sides.iter().any(|side| side.is_nan()) { EVERYWHERE } else { sides }
}

pub(super) fn widened([left, top, right, bottom]: [f32; 4], by: f64) -> [f32; 4] {
    let by = by as f32;
    [left - by, top - by, right + by, bottom + by]
}

pub(super) fn framed(reach: [f32; 4]) -> Frame {
    let [x, y, right, bottom] = reach.map(f64::from);
    Frame { x, y, width: right - x, height: bottom - y }
}

#[derive(Clone, Copy)]
pub(crate) struct Reach {
    pub(super) sides: [f32; 4],
    pub(super) drawn: [f32; 4],
    pub(super) still: [f32; 4],
    pub(super) nap: u32,
    seen: u32,
    pub(super) scene_seen: u32,
    pub(super) layered: bool,
    pub(super) ordered: bool,
    pub(super) masked: bool,
    stirs: Option<bool>,
}

impl Reach {
    pub(crate) const UNKNOWN: Self = Self {
        sides: NOWHERE,
        drawn: NOWHERE,
        still: EVERYWHERE,
        nap: NIL,
        seen: NIL,
        scene_seen: NIL,
        layered: false,
        ordered: false,
        masked: false,
        stirs: None,
    };

    pub(crate) fn forget_seen(&mut self) {
        (self.seen, self.scene_seen, self.nap) = (NIL, NIL, NIL);
    }
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    pinned: &'a [u32],
    clip: Frame,
    ink: Ink,
    chosen: Option<u32>,
    clipper: u32,
    base: usize,
    outer: [f64; 2],
    local: [f64; 2],
    chain: [u64; 2],
    even: [bool; 2],
    view: [f64; 4],
    exact: bool,
    flies: bool,
    skips: bool,
    keeps: bool,
}

impl Scope<'_> {
    fn look(&mut self) {
        let x = self.clip.x - (self.outer[0] + self.local[0]);
        let y = self.clip.y - (self.outer[1] + self.local[1]);
        self.view = [x, y, x + self.clip.width, y + self.clip.height];
    }
}

fn along(mut at: [f64; 2], above: &[[f64; 2]]) -> [f64; 2] {
    for by in above.iter().rev() {
        at = [at[0] + by[0], at[1] + by[1]];
    }
    at
}

fn linked(chain: u64, by: f64) -> u64 {
    let mixed = u128::from(chain ^ by.to_bits()) * 0x9e37_79b9_7f4a_7c15;
    (mixed >> 64) as u64 ^ mixed as u64 ^ chain.rotate_left(23)
}

fn is_steady(a: Frame, b: Frame) -> bool {
    let across = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let down = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    across.min(down) >= THIN || across.min(down) <= -THIN
}

impl PageLayout {
    pub fn insets(&self, e: u32) -> Insets {
        let tree = &self.layout.tree;
        let mut padding = tree.style(e).padding;
        if tree.n(e).has(bit::RTL) {
            std::mem::swap(&mut padding.leading, &mut padding.trailing);
        }
        padding
    }

    pub(crate) fn text_align(&self, e: u32) -> Align {
        let paint = self.paint(e);
        match paint.align {
            align if paint.natural || !self.layout.tree.n(e).has(bit::RTL) => align,
            Align::Start => Align::End,
            Align::End => Align::Start,
            align => align,
        }
    }

    pub fn raised_in_scrolls(&self) -> &[(InstanceId, usize)] {
        &self.raised_in_scrolls
    }

    pub fn paint(&self, e: u32) -> &Paint {
        &self.paints[e as usize]
    }

    pub fn display_at(&mut self, stage: super::Stage, viewport: Size, grid: Grid, into: &mut Display) -> bool {
        let mut drawing = into.drawing.take();
        let mut entrance_wake = None;
        self.tick_rows(stage.time);
        self.matching.begin(stage, viewport, grid);
        self.entrances.hosted = self.entrances.retained && self.native_loops && into.exits == super::Exits::Hosted;
        self.matching.hosted = self.entrances.hosted;
        self.begin_entrances(Some(stage), viewport, grid, &mut entrance_wake);
        let flights = self.has_entrances() || !self.row_flights.is_empty() || !into.flights.is_empty();
        if flights {
            into.shown = None;
        }
        let skip_flat = into.scene_only && !self.matching.watches();
        let ticks = self.text_morphs.tick(stage)
            | self.uncovered_texts.tick(stage)
            | self.counters.tick(stage)
            | self.text_paths.tick(stage, &self.movers.clocks, &self.layout.tree)
            | self.text_rolls.tick(stage, &self.movers.clocks, &self.layout.tree)
            | self.image_fades.tick(stage)
            | self.step_scales.tick(&self.layout.tree, stage, &self.charts)
            | self.tick_charts(&stage)
            | self.tick_answers(&stage)
            | self.tick_signs(&stage, viewport.width);
        let flat = if skip_flat {
            let shown = Some((self.stamp(), viewport, grid));
            if into.shown != shown || !into.presenting {
                into.presenting = true;
                into.shown = shown;
                into.layers.clear();
                into.ops.clear();
                into.flights.clear();
                into.overflow = false;
                into.flat_dirty = true;
            }
            ticks
        } else {
            into.flat_dirty = false;
            self.write_display(viewport, grid, into, true) | ticks
        };
        self.matching.end();
        if !skip_flat {
            let transformed_container = self.poses.keys().any(|&e| {
                let node = self.layout.tree.n(e);
                node.kids.count != 0 && self.posed(e, node.frame).is_some()
            });
            if self.outline.is_none() && self.host_layers.is_empty() && self.row_flights.is_empty() && self.row_drag.is_none() && !self.answers.shows() && self.signs.is_empty() && self.concealed.is_empty() && !self.scrollers.shows() && self.search_turns.is_empty() && self.tabs.element().is_none() && !self.text_morphing() && !self.counters_moving() && self.watched.is_empty() && (into.exits == super::Exits::Skipped || !self.has_exit_styles()) && !drawing.as_ref().is_some_and(|s| s.exits.holds_items()) && self.effects.is_empty() && !transformed_container && into.flights.iter().all(|group| group.opacity == 1. && group.blur == 0.) && !into.layers.iter().enumerate().any(|(at, layer)| {
                let node = self.layout.tree.n(layer.element);
                let paint = &self.paints[layer.element as usize];
                matches!(node.kind, Kind::CodeField | Kind::StepSlider | Kind::TimePicker | Kind::Spinner | Kind::Scene3D | Kind::Chart | Kind::ChartPreview | Kind::ChartLegend)
                    || (node.kind == Kind::Media && self.is_fractional(layer.element) && super::scene::off_grid(layer.frame, grid.backing.max(1.)))
                    || (paint.opacity > super::scene::UNSEEN && into.is_visible(at) && self.stands_between_pixels(layer.element, layer.frame, grid.density()))
                    || (node.kind == Kind::Text && (paint.clips || self.layout.tree.style(layer.element).has(flag::FRACTIONAL) || self.dusts_words(layer.element)))
                    || (node.kids.count != 0 && (paint.opacity != 1.
                        || paint.border > 0.
                        || (paint.radius > 0. && self.clips_children(layer.element, node.kind))))
                    || (matches!(node.kind, Kind::Scroll | Kind::HScroll) && {
                        let offset = self.layout.tree.offset(layer.element);
                        grid.ends_inside_pixel(offset.x) || grid.ends_inside_pixel(offset.y)
                    })
            }) {
                self.movers.time = Some(stage.time);
                return flat || drawing.is_some();
            }
        }
        if self.row_flights.iter().any(|row| row.moving()) {
            entrance_wake = Some(entrance_wake.map_or(FRAME, |wake: f64| wake.min(FRAME)));
        }
        let scene = drawing.get_or_insert_with(blank_scene);
        scene.set_reduced_transparency(self.reduces_transparency);
        let changed = self.stage_scene(Some(stage), viewport, grid, scene, Some(entrance_wake), flights, into.exits);
        into.drawing = drawing;
        changed || flat
    }

    pub fn display(&mut self, viewport: Size, grid: Grid, into: &mut Display) -> bool {
        into.flat_dirty = false;
        self.write_display(viewport, grid, into, false)
    }

    pub(crate) fn ensure_flat_display(&mut self, viewport: Size, grid: Grid, into: &mut Display) -> bool {
        if !into.flat_dirty {
            return false;
        }
        let drawing = into.drawing.take();
        into.shown = None;
        into.flat_dirty = false;
        let changed = self.write_display(viewport, grid, into, true);
        into.drawing = drawing;
        changed
    }

    fn write_display(&mut self, viewport: Size, grid: Grid, into: &mut Display, presenting: bool) -> bool {
        into.drawing = None;
        if into.presenting != presenting {
            into.shown = None;
            into.presenting = presenting;
        }
        let stamp = self.stamp();
        let shown = Some((stamp, viewport, grid));
        if into.shown == shown {
            return false;
        }
        let moves = into.shown.is_some_and(|(mut old, size, on)| {
            old[3] = stamp[3];
            (old, size, on) == (stamp, viewport, grid)
        });
        let same = into.shown.is_some_and(|(old, _, on)| (old[0], old[2], on) == (stamp[0], stamp[2], grid));
        let flies = self.flies();
        let records = !flies && (moves || into.shown.is_some() && into.rests == 0);
        into.rests = into.rests.saturating_sub(1);
        let known = same && into.turn == self.turn && into.pictures == self.pictures;
        let keeps = records && known && !into.overflow;
        if keeps && !into.skip_field_labels {
            into.discard_field_labels(|e| self.layout.tree.nodes.get(e as usize).map(|node| node.kind));
        }
        into.turn_over(keeps);
        self.refresh_defaults();
        into.renumbered = into.shown.is_none_or(|(old, ..)| old[1] != stamp[1]);
        into.shown = shown;
        into.flights.clear();
        into.pictures = self.pictures;
        self.turn += 1;
        into.turn = self.turn;
        let clip = Frame {
            x: 0.0,
            y: 0.0,
            width: viewport.width,
            height: viewport.height,
        };
        if self.root() != NIL {
            self.reaches.resize(self.paints.len(), Reach::UNKNOWN);
            let mut scope = Scope {
                pinned: &[],
                clip,
                ink: Ink::NONE,
                chosen: None,
                clipper: NIL,
                base: 0,
                outer: [0.0; 2],
                local: [0.0; 2],
                chain: [0; 2],
                even: [true; 2],
                view: [0.0; 4],
                exact: true,
                flies,
                skips: true,
                keeps: records,
            };
            scope.look();
            self.show_element(self.root(), &scope, grid, into);
            if !into.last.seen.is_empty() && into.kept * 4 < into.layers.len() {
                into.rests = REST;
            }
            debug_assert!(self.shows_everything(scope, grid, into));
        }
        if into.last.layers.capacity() / 4 > into.layers.len().max(256) {
            into.last = Written::default();
        }
        true
    }

    fn shows_everything(&mut self, scope: Scope, grid: Grid, shown: &Display) -> bool {
        let mut all = Display { presenting: shown.presenting, ..Default::default() };
        self.show_element(self.root(), &Scope { skips: false, keeps: false, ..scope }, grid, &mut all);
        all.overflow || all.layers == shown.layers && all.ops == shown.ops
    }

    fn show_element(&mut self, e: u32, scope: &Scope, grid: Grid, into: &mut Display) {
        if !scope.flies {
            return self.show_body(e, scope, grid, into);
        }
        let mut entrance = self.entrances.pose(e);
        if entrance.is_some() || self.matching.named(e) || self.row_flight(e).is_some() {
            let mut frame = self.layout.tree.n(e).frame;
            for by in into.above.iter().rev() {
                frame.x += by[0];
                frame.y += by[1];
            }
            if scope.skips && self.matching.named(e) {
                let own = self.layout.tree.n(e).frame;
                let origin = [frame.x - own.x, frame.y - own.y];
                let lean = self.turn(e).offset;
                let moves = self.effects.get(&e).and_then(|fx| fx.motions.as_ref()).and_then(|m| m.moves());
                let curve = moves.or_else(|| self.movers.updates.coming().map(|update| self.limits.curve(update.curve)));
                let slack = self.scroll_slack(e, grid);
                if self.matching.sample(e, origin, slack, lean, own, curve) {
                    self.entrances.arrived(e);
                    entrance = None;
                }
            }
            let mut matched = self.matching.transform(e);
            if let Some(swipe) = self.row_flight(e) {
                let instance = self.instance_of(e);
                swipe.buttons(frame, |super::row_flight::ShownButton { clip, shell, color, .. }| {
                    if into.layers.len() >= MAX_LAYERS { into.overflow=true; return; }
                    into.layers.push(DisplayLayer {element:e,instance,frame:shell.frame,clip:layer_clip(crossing(scope.clip,clip)),opacity:1.,ops:into.ops.len() as u32});
                    into.ops.push(Op::Fill {frame:shell.frame,color,radius:shell.radii[0],ellipse:false});
                });
                let shift=super::Affine::moved(swipe.offset(),0.);
                matched=Some(matched.map_or(shift,|t|t.then(shift)));
            }
            if entrance.is_none() && matched.is_none() {
                return self.show_body(e, scope, grid, into);
            }
            let first = into.layers.len() as u32;
            let index = into.flights.len();
            let mut group = self.flight_group(e, entrance.unwrap_or(loom_motion::element_transition::Pose { opacity:1., scale:1.,offset:Default::default(),blur_own:1.,blur_radius:0. }), frame, first);
            if let Some(t) = matched { group.transform = group.transform.then(t); }
            into.flights.push(group);
            self.show_body(e, scope, grid, into);
            let count = into.layers.len() as u32 - first;
            if count == 0 {
                into.flights.truncate(index);
            } else {
                into.flights[index].count = count;
                into.flights[index].next = into.flights.len();
            }
        } else {
            self.show_body(e, scope, grid, into);
        }
    }

    fn show_body(&mut self, e: u32, scope: &Scope, grid: Grid, into: &mut Display) {
        if self.layout.tree.style(e).has(flag::HIDDEN) {
            return;
        }
        if into.layers.len() >= MAX_LAYERS || into.above.len() >= MAX_DEPTH {
            into.overflow = true;
            return;
        }
        if !scope.skips {
            return self.write_element(e, scope, grid, into);
        }
        let node = self.layout.tree.n(e);
        let (transparent, leaf) = (node.kind.transparent(), node.kids.count == 0);
        if scope.flies {
            if leaf
                || self.entrances.affects_reach(e)
                || self.reaches_view(e, scope.view)
                || self.matching.watches() && self.layout.tree.n(e).has(bit::ROAMS)
            {
                self.write_element(e, scope, grid, into);
            }
            return;
        }
        if leaf && !scope.keeps && !node.has(bit::REACHED) {
            return self.write_element(e, scope, grid, into);
        }
        let &Reach { sides, drawn, .. } = self.reached(e, 0);
        let ([left, top, right, bottom], [x, y, across, down]) = (sides.map(f64::from), scope.view);
        if right < x || bottom < y || left > across || top > down {
            return;
        }
        let [left, top, right, bottom] = drawn.map(f64::from);
        let inside = [left >= x && right <= across, top >= y && bottom <= down];
        if leaf
            || inside == [false; 2]
            || !scope.keeps
            || transparent && (scope.chosen.is_some() || self.has_inside(e, scope.pinned))
        {
            return self.write_element(e, scope, grid, into);
        }
        let first = into.layers.len();
        let (breaks, uneven, clips) = (into.breaks, into.uneven, into.clips);
        if !self.keep_element(e, scope, inside, into) {
            self.write_element(e, scope, grid, into);
        }
        if into.breaks == breaks {
            self.reaches[e as usize].seen = into.seen.len() as u32;
            into.seen.push(Seen {
                element: e,
                first: first as u32,
                end: into.layers.len() as u32,
                ink: scope.ink,
                local: scope.local,
                chain: scope.chain,
                even: [0, 1].map(|at| scope.even[at] && into.uneven[at] == uneven[at]),
                view: scope.view,
                inside,
                clips: into.clips != clips,
            });
        }
    }

    fn keep_element(&self, e: u32, scope: &Scope, inside: [bool; 2], into: &mut Display) -> bool {
        let last = &into.last;
        let Some(seen) = last.seen.get(self.reaches[e as usize].seen as usize) else {
            return false;
        };
        let (first, end) = (seen.first as usize, seen.end as usize);
        let fits = |at: usize| {
            let rests = scope.chain[at] == seen.chain[at];
            let looks = scope.view[at] == seen.view[at] && scope.view[at + 2] == seen.view[at + 2];
            (rests || scope.even[at] && seen.even[at])
                && (inside[at] && seen.inside[at] || rests && looks)
        };
        if seen.element != e
            || seen.ink != scope.ink
            || !fits(0)
            || !fits(1)
            || into.layers.len() + (end - first) >= MAX_LAYERS
        {
            return false;
        }
        let ops_at = |at: usize| last.layers.get(at).map_or(last.ops.len(), |l| l.ops as usize);
        let (from, until) = (ops_at(first), ops_at(end));
        let (held, start) = (into.layers.len(), into.ops.len());
        into.layers.extend_from_slice(&last.layers[first..end]);
        into.places.extend_from_slice(&last.places[first..end]);
        into.ops.extend_from_slice(&last.ops[from..until]);
        let shift = |at: usize| {
            if scope.chain[at] == seen.chain[at] { -0.0 } else { scope.local[at] - seen.local[at] }
        };
        let by = [shift(0), shift(1)];
        let outer = [scope.outer];
        let exact = scope.exact && seen.even == [true; 2];
        let above = if exact { &outer[..] } else { &into.above[..scope.base] };
        let mut below = &mut into.ops[start..];
        let mut ends = last.layers[first..end].iter().skip(1).map(|l| l.ops as usize);
        let mut op = from;
        for (layer, place) in into.layers[held..].iter_mut().zip(&mut into.places[held..]) {
            place.at = [place.at[0] + by[0], place.at[1] + by[1]];
            let [x, y] = along(place.at, above);
            (layer.frame.x, layer.frame.y, layer.clip) = (x, y, layer_clip(scope.clip));
            layer.ops = (op - from + start) as u32;
            if into.renumbered {
                layer.instance = self.instance_of(layer.element);
            }
            let next = ends.next().unwrap_or(until);
            let (own, rest) = below.split_at_mut(next - op);
            (below, op) = (rest, next);
            own.iter_mut().for_each(|op| op.put(x, y));
            if place.insets {
                self.inset_ops(layer.element, [x, y], own);
            }
        }
        if seen.clips {
            let mut last_clipper = NIL;
            let mut clip = layer_clip(scope.clip);
            for at in held..into.layers.len() {
                let clipper = into.places[at].clipper;
                if clipper == NIL || (clipper as usize) < first {
                    into.places[at].clipper = scope.clipper;
                } else {
                    let parent = clipper as usize - first + held;
                    debug_assert!(parent < at);
                    if clipper != last_clipper {
                        let around = into.layers[parent];
                        clip = layer_clip(crossing(around.clip, around.frame));
                        last_clipper = clipper;
                    }
                    into.places[at].clipper = parent as u32;
                    into.layers[at].clip = clip;
                }
            }
        } else if scope.clipper != NIL {
            into.places[held..].iter_mut().for_each(|place| place.clipper = scope.clipper);
        }
        into.clips += usize::from(seen.clips);
        for at in 0..2 {
            into.uneven[at] += usize::from(!seen.even[at]);
        }
        into.kept += end - first;
        true
    }

    fn inset_ops(&self, e: u32, [x, y]: [f64; 2], ops: &mut [Op]) {
        let insets = self.insets(e);
        let divides = self.layout.tree.n(e).kind == Kind::Divider;
        for (at, op) in ops.iter_mut().enumerate() {
            if divides && at == 0 || matches!(op, Op::Picture { .. } | Op::Vector { .. }) {
                op.put(x + insets.leading, y + insets.top);
            }
        }
    }

    fn write_element(&mut self, e: u32, scope: &Scope, grid: Grid, into: &mut Display) {
        let node = self.layout.tree.n(e);
        let (kind, own, count) = (node.kind, node.frame, node.kids.len());
        let (place, at) = if scope.exact && is_dyadic(own.x) && is_dyadic(own.y) {
            let place = [own.x + scope.local[0], own.y + scope.local[1]];
            (place, [place[0] + scope.outer[0], place[1] + scope.outer[1]])
        } else {
            let place = along([own.x, own.y], &into.above[scope.base..]);
            (place, along(place, &into.above[..scope.base]))
        };
        let frame = Frame { x: at[0], y: at[1], ..own };
        let clip = scope.clip;
        let paint = &self.paints[e as usize];
        let foreground = paint.foreground.or(scope.ink);
        let transparent = kind.transparent();
        if !transparent && !empty(frame)
            && (!empty(crossing(frame, clip)) || into.presenting && self.layout.tree.ink_in_range(e, frame, clip)) {
            into.layers.push(DisplayLayer {
                element: e,
                instance: self.instance_of(e),
                frame,
                clip: layer_clip(clip),
                opacity: paint.opacity,
                ops: into.ops.len() as u32,
            });
            self.draw(e, kind, paint, frame, foreground, grid, &mut into.ops);
            if scope.keeps {
                into.places.push(Place {
                    at: place,
                    clipper: scope.clipper,
                    insets: pads(kind),
                });
            }
        }
        if scope.keeps && !transparent && !empty(own) {
            into.breaks += usize::from(!is_steady(frame, clip));
            into.uneven[0] += usize::from(!is_dyadic(own.x));
            into.uneven[1] += usize::from(!is_dyadic(own.y));
        }
        if count == 0 {
            return;
        }
        let scrolls = matches!(kind, Kind::Scroll | Kind::HScroll);
        let clips = paint.clips || scrolls;
        if clips {
            into.clips += 1;
            into.breaks += usize::from(scrolls || transparent);
        }
        let next = if clips { self.seen_through(e, clip, frame) } else { clip };
        if empty(next) {
            return;
        }
        let sticks = into.presenting && self.layout.tree.is_lazy(e) && self.has_headers(e);
        let pin = if sticks { self.pinned_views_inline(e) } else { None };
        into.breaks += usize::from(sticks);
        let mut inner = Scope {
            pinned: match &pin {
                Some((views, _)) => views.as_slice(),
                None if transparent => scope.pinned,
                None => &[],
            },
            clip: next,
            ink: foreground,
            chosen: match kind {
                Kind::Fits => Some(self.layout.tree.chosen(e)),
                _ if transparent => scope.chosen,
                _ => None,
            },
            ..*scope
        };
        if !transparent {
            let offset = if scrolls { self.layout.tree.offset(e) } else { Default::default() };
            let by = [own.x - offset.x, own.y - offset.y];
            into.above.push(by);
            inner.exact &= by.into_iter().all(is_dyadic);
            let local = [scope.local[0] + by[0], scope.local[1] + by[1]];
            if clips {
                inner.clipper = into.layers.len() as u32 - 1;
            }
            if scrolls {
                inner.outer = [scope.outer[0] + local[0], scope.outer[1] + local[1]];
                (inner.local, inner.chain, inner.even) = ([0.0; 2], [0; 2], [true; 2]);
                inner.base = into.above.len();
            } else {
                inner.local = local;
            }
            if scope.keeps && !scrolls {
                for (at, &by) in by.iter().enumerate() {
                    inner.chain[at] = linked(scope.chain[at], by);
                    inner.even[at] &= is_dyadic(by);
                    into.uneven[at] += usize::from(!is_dyadic(by));
                }
            }
        }
        inner.look();
        let known = scope.skips && count > MANY && self.layout.tree.n(e).has(bit::REACHED);
        let (layered, ordered) = if known {
            let reach = &self.reaches[e as usize];
            (reach.layered, reach.ordered && !reach.layered && inner.chosen.is_none() && !scope.flies)
        } else {
            (self.is_layered(e), false)
        };
        let pages = if into.presenting { self.layout.tree.attached_slides(e) } else { None };
        let first = into.order.len();
        let seen = if layered || pages.is_some() {
            self.stack_children(e, pages.as_ref().map(|(ids, len)| &ids[..*len]), &mut into.order);
            0..into.order.len() - first
        } else if ordered {
            self.in_view(e, inner.view)
        } else {
            0..count
        };
        for at in seen {
            let child = if layered || pages.is_some() {
                into.order[first + at]
            } else {
                self.layout.tree.children(e)[at]
            };
            if !inner.pinned.contains(&child) && inner.chosen.is_none_or(|chosen| self.holds(child, chosen)) {
                let ink = if layered { self.inherited_ink(child, e, inner.ink) } else { inner.ink };
                if ink == inner.ink {
                    self.show_element(child, &inner, grid, into);
                } else {
                    self.show_element(child, &Scope { ink, ..inner }, grid, into);
                }
            }
        }
        into.order.truncate(first);
        if let Some((views, dy)) = &pin {
            inner.pinned = &[];
            inner.local[1] += dy;
            inner.exact &= is_dyadic(*dy);
            inner.chain[1] = linked(inner.chain[1], *dy);
            inner.even[1] &= is_dyadic(*dy);
            inner.look();
            into.above.push([0.0, *dy]);
            for &child in views.as_slice() {
                self.show_element(child, &inner, grid, into);
            }
            into.above.pop();
        }
        if !transparent {
            into.above.pop();
        }
    }

    pub(super) fn only_wraps(&self, e: u32, kind: Kind) -> bool {
        let tree = &self.layout.tree;
        let children = tree.children(e);
        kind.transparent() && children.len() <= 4 && children.iter().any(|&child| tree.n(child).kids.count > 0)
    }

    pub(super) fn has_inside(&self, e: u32, pinned: &[u32]) -> bool {
        let tree = &self.layout.tree;
        let Some(mut at) = pinned.first().map(|&view| tree.n(view).parent) else { return false };
        while at != NIL && at != e && tree.n(at).kind.transparent() {
            at = tree.n(at).parent;
        }
        at == e
    }

    pub(super) fn reaches_into(&mut self, e: u32, clip: Frame, origin: [f64; 2]) -> bool {
        let [x, y] = [clip.x - origin[0], clip.y - origin[1]];
        self.reaches_view(e, [x, y, x + clip.width, y + clip.height])
    }

    fn reaches_view(&mut self, e: u32, [x, y, across, down]: [f64; 4]) -> bool {
        let [left, top, right, bottom] = self.reached(e, 0).sides.map(f64::from);
        !(right < x || bottom < y || left > across || top > down)
    }

    pub(super) fn flies(&self) -> bool {
        self.matching.watches() || self.entrances.moves() || !self.row_flights.is_empty()
    }

    pub(super) fn in_view(&self, e: u32, [_, y, _, down]: [f64; 4]) -> Range<usize> {
        let children = self.layout.tree.children(e);
        let sides = |e: u32| self.reaches[e as usize].sides.map(f64::from);
        let first = children.partition_point(|&child| sides(child)[3] < y);
        let seen = children[first..].partition_point(|&child| sides(child)[1] <= down);
        first..first + seen
    }

    fn is_ordered(&self, e: u32) -> bool {
        let children = self.layout.tree.children(e);
        let finite_unwatched = |c: u32| {
            let sides = self.reaches[c as usize].sides;
            sides[1].is_finite()
                && sides[3].is_finite()
                && (self.watched.is_empty() || !empty(self.layout.tree.n(c).frame) || !self.watched.contains_key(&c))
        };
        children.first().is_some_and(|&c| finite_unwatched(c))
            && children.windows(2).all(|pair| {
                let [above, below] = [0, 1].map(|at| self.reaches[pair[at] as usize].sides);
                finite_unwatched(pair[1]) && below[1] >= above[1] && below[3] >= above[3]
            })
    }

    #[inline(always)]
    pub(crate) fn is_layered(&self, e: u32) -> bool {
        self.raised != 0 && self.layers_children(e)
    }

    fn layers_children(&self, e: u32) -> bool {
        self.has_raised_child(e, 0) || self.lifts_child(e)
    }

    pub(super) fn groups_depth(&self, e: u32) -> bool {
        self.native_loops && self.raised != 0 && !self.layout.tree.n(e).kind.transparent() && self.has_raised_child(e, 0)
    }

    fn has_raised_child(&self, e: u32, level: usize) -> bool {
        let tree = &self.layout.tree;
        level < MAX_DEPTH && tree.children(e).iter().any(|&child| {
            self.paints[child as usize].depth != 0.0
                || tree.n(child).kind.transparent() && self.has_raised_child(child, level + 1)
        })
    }

    fn gather_children(&self, e: u32, level: usize, order: &mut Vec<u32>) {
        let tree = &self.layout.tree;
        for &child in tree.children(e) {
            if level < MAX_DEPTH && tree.n(child).kind.transparent() && self.paints[child as usize].depth == 0.0 {
                if !tree.style(child).has(flag::HIDDEN) && !self.concealed.holds(child) {
                    self.gather_children(child, level + 1, order);
                }
            } else {
                order.push(child);
            }
        }
    }

    pub(crate) fn inherited_ink(&self, child: u32, under: u32, fallback: Ink) -> Ink {
        let tree = &self.layout.tree;
        let mut at = tree.n(child).parent;
        while at != NIL && at != under {
            let foreground = self.paints[at as usize].foreground;
            if !foreground.is_none() {
                return foreground;
            }
            at = tree.n(at).parent;
        }
        fallback
    }

    pub fn platform_paint_order(&self) -> Vec<u32> {
        let mut order = Vec::new();
        self.visit_paint_order(|kind, instance| {
            if matches!(kind, Kind::Media | Kind::TextField) {
                order.push(instance);
            }
        });
        order
    }

    pub fn visit_paint_order(&self, mut visit: impl FnMut(Kind, u32)) {
        if self.root() == NIL {
            return;
        }
        let mut stack = vec![self.root()];
        while let Some(element) = stack.pop() {
            if let Some(at) = self.instance(element) {
                visit(self.layout.tree.n(element).kind, at);
            }
            let start = stack.len();
            self.stack_children(element, None, &mut stack);
            stack[start..].reverse();
        }
    }

    pub(crate) fn stack_children(&self, e: u32, pages: Option<&[u32]>, order: &mut Vec<u32>) {
        let first = order.len();
        if let Some(pages) = pages {
            order.extend_from_slice(pages);
        } else if self.layout.tree.is_pager(e) {
            order.extend_from_slice(self.layout.tree.children(e));
        } else {
            self.gather_children(e, 0, order);
        }
        let slice = &mut order[first..];
        if slice.len() > 1 {
            let mut needs_depth_sort = false;
            let mut prev = self.paints[slice[0] as usize].depth;
            for &id in &slice[1..] {
                let d = self.paints[id as usize].depth;
                if d != prev {
                    if !matches!(prev.partial_cmp(&d), Some(std::cmp::Ordering::Less)) {
                        needs_depth_sort = true;
                        break;
                    }
                    prev = d;
                }
            }
            if needs_depth_sort {
                slice.sort_by(|&a, &b| {
                    let depth = |id: u32| self.paints[id as usize].depth;
                    depth(a).partial_cmp(&depth(b)).unwrap_or(std::cmp::Ordering::Equal)
                });
            }
            if self.has_lifts() {
                let mut seen_lifted = false;
                let mut needs_lift_sort = false;
                for &id in slice.iter() {
                    if self.is_lifted(id) {
                        seen_lifted = true;
                    } else if seen_lifted {
                        needs_lift_sort = true;
                        break;
                    }
                }
                if needs_lift_sort {
                    slice.sort_by_key(|&id| self.is_lifted(id));
                }
            }
        }
    }

    pub(crate) fn repaint(&mut self, e: u32) {
        let mut at = e;
        while at != NIL {
            if let Some(reach) = self.reaches.get_mut(at as usize) {
                reach.forget_seen();
            }
            at = self.layout.tree.n(at).parent;
        }
    }

    #[inline(always)]
    pub(super) fn may_stir(&self, e: u32) -> bool {
        !self.movers.is_settled || self.reaches[e as usize].stirs != Some(false)
    }

    pub(super) fn stirs(&mut self, e: u32) -> bool {
        if !self.movers.is_settled {
            return true;
        }
        self.reached(e, 0);
        self.holds_motion(e, 0)
    }

    /// Whether a ring turns somewhere under a view that clips to an empty frame.
    /// Swift paints it, so its clock starts, while nothing of it shows.
    fn holds_ring(&self, e: u32) -> bool {
        self.paints[e as usize].clips && !self.layout.tree.style(e).has(flag::HIDDEN) && self.below_ring(e, 0)
    }

    fn below_ring(&self, e: u32, depth: usize) -> bool {
        let tree = &self.layout.tree;
        depth < MAX_DEPTH
            && (0..tree.children(e).len()).any(|at| {
                let child = tree.children(e)[at];
                let ring = tree.n(child).kind == Kind::InfiniteProgress && self.effects.get(&child).is_some_and(|fx| fx.ring().is_some());
                !tree.style(child).has(flag::HIDDEN) && (ring || self.below_ring(child, depth + 1))
            })
    }

    fn holds_motion(&mut self, e: u32, depth: usize) -> bool {
        let node = self.layout.tree.n(e);
        let (kind, is_known) = (node.kind, node.has(bit::REACHED));
        if is_known && let Some(stirs) = self.reaches[e as usize].stirs {
            return stirs;
        }
        let stirs = depth >= MAX_DEPTH
            || matches!(kind, Kind::Scroll | Kind::HScroll)
            || self.effects.get(&e).is_some_and(|effects| effects.motions.is_some() || effects.timing().is_some() || effects.ring().is_some())
            || (0..self.layout.tree.children(e).len()).any(|at| {
                let child = self.layout.tree.children(e)[at];
                self.holds_motion(child, depth + 1)
            });
        if is_known {
            self.reaches[e as usize].stirs = Some(stirs);
        }
        stirs
    }

    #[inline(always)]
    pub(super) fn reached(&mut self, e: u32, depth: usize) -> &Reach {
        if !self.layout.tree.n(e).has(bit::REACHED) {
            self.reach(e, depth);
        }
        &self.reaches[e as usize]
    }

    fn reach(&mut self, e: u32, depth: usize) {
        let node = self.layout.tree.n(e);
        let (kind, frame, count) = (node.kind, node.frame, node.kids.len());
        if depth >= MAX_DEPTH {
            self.reaches[e as usize] = Reach { sides: EVERYWHERE, drawn: EVERYWHERE, ..Reach::UNKNOWN };
            return;
        }
        let hidden = self.layout.tree.style(e).has(flag::HIDDEN);
        let scrolls = matches!(kind, Kind::Scroll | Kind::HScroll);
        let transparent = kind.transparent();
        let initial_effects = if hidden || transparent || self.effects.is_empty() {
            None
        } else {
            self.effects.get(&e).map(std::sync::Arc::as_ref)
        };
        let draws_empty = kind == Kind::InfiniteProgress || kind == Kind::Media && frame.width > 0. || initial_effects
            .and_then(|fx| fx.slider())
            .is_some_and(super::slider::Slider::is_linear);
        let swaps_words = || {
            kind == Kind::Text
                && !self.watched.is_empty()
                && matches!(self.watched.get(&e), Some(super::Watched::Text { style, .. }) if style.as_ref() != "stream")
        };
        let changes_letters = || {
            !self.native_loops
                && (kind == Kind::Text && self.text_morphs.holds(e)
                    || matches!(kind, Kind::Text | Kind::PieChart) && self.counters.holds(e))
        };
        let mut sides = if hidden || transparent || empty(frame) && !draws_empty && !swaps_words() && !changes_letters() && !self.holds_ring(e) {
            NOWHERE
        } else if draws_empty && empty(frame) || empty(frame) && self.holds_ring(e) {
            widened(around(frame), 60.0)
        } else {
            let margin = crate::layout::slides::ink_margin(kind, frame);
            margin.map_or(around(frame), |margin| widened(around(frame), margin))
        };
        let mut drawn = if matches!(kind, Kind::Image | Kind::Media) && sides != NOWHERE && !empty(frame) { around(frame) } else { sides };
        let (mut roams, mut ordered) = (false, false);
        let rows = kind == Kind::ForEach && count > 0 && !self.layout.tree.is_lazy(e);
        let mut masked = rows || initial_effects.is_some_and(|effects| effects.mask().is_some());
        let mut still = if hidden || transparent { NOWHERE } else { joined(sides, around(frame)) };
        let mut far = false;
        let layered = count > MANY && self.is_layered(e);
        let effects = if !hidden
            && !scrolls
            && kind != Kind::Scene3D
            && !(self.paints[e as usize].clips && self.clips_children_with(e, kind, initial_effects))
            && count > 0
        {
            let had_effects = initial_effects.is_some();
            let by = if transparent { [0.0; 2] } else { [frame.x, frame.y] };
            if by == [0.0; 2] {
                for at in 0..count {
                    let child = self.layout.tree.children(e)[at];
                    let Reach { sides: inner, drawn: seen, still: rest, masked: cut, .. } = *self.reached(child, depth + 1);
                    masked = if rows { masked && cut } else { masked || cut };
                    roams |= self.layout.tree.n(child).has(bit::ROAMS);
                    sides = joined(sides, inner);
                    drawn = joined(drawn, seen);
                    far |= rest == EVERYWHERE;
                    if inner != NOWHERE && rest != EVERYWHERE {
                        still = joined(still, rest);
                    }
                }
            } else {
                for at in 0..count {
                    let child = self.layout.tree.children(e)[at];
                    let Reach { sides: inner, drawn: seen, still: rest, masked: cut, .. } = *self.reached(child, depth + 1);
                    masked = if rows { masked && cut } else { masked || cut };
                    roams |= self.layout.tree.n(child).has(bit::ROAMS);
                    let moved_sides = moved(inner, by);
                    let moved_drawn = if seen == inner { moved_sides } else { moved(seen, by) };
                    sides = joined(sides, moved_sides);
                    drawn = joined(drawn, moved_drawn);
                    far |= rest == EVERYWHERE;
                    if inner != NOWHERE && rest != EVERYWHERE {
                        let moved_still = if rest == inner {
                            moved_sides
                        } else if rest == seen {
                            moved_drawn
                        } else {
                            moved(rest, by)
                        };
                        still = joined(still, moved_still);
                    }
                }
            }
            ordered = count > MANY && self.is_ordered(e);
            if (had_effects || transparent) && !self.effects.is_empty() {
                self.effects.get(&e).map(std::sync::Arc::as_ref)
            } else {
                None
            }
        } else if transparent && !hidden && !self.effects.is_empty() {
            self.effects.get(&e).map(std::sync::Arc::as_ref)
        } else {
            initial_effects
        };
        let covers = !hidden && self.movers.covers(e);
        roams |= !hidden && (covers || effects.is_some_and(|effects| effects.roams()));
        if !roams && !transparent && sides != NOWHERE {
            if let Some(effects) = effects {
                let spread = effects.spread();
                (sides, drawn) = (widened(sides, spread), widened(drawn, spread));
            }
            if !self.poses.is_empty() && let Some(pose) = self.posed(e, frame) {
                let posed = |sides| joined(sides, around(pose.bounds(framed(sides))));
                (sides, drawn) = (posed(sides), posed(drawn));
            }
        }
        let still = match (roams, far) {
            (false, _) => sides,
            (true, true) => EVERYWHERE,
            (true, false) => self.still_with(e, sides, still, effects, covers),
        };
        self.layout.tree.has_reached = true;
        let node = self.layout.tree.m(e);
        node.bits = node.bits & !bit::ROAMS | bit::REACHED | if roams { bit::ROAMS } else { 0 };
        let only_moved = std::mem::take(&mut node.only_moved) && !self.movers.has_motion(e);
        let scene_seen = if only_moved { self.reaches[e as usize].scene_seen } else { NIL };
        self.reaches[e as usize] = Reach { sides, drawn, still, layered, ordered, masked, stirs: None, seen: NIL, scene_seen, nap: NIL };
    }

    pub(crate) fn holds(&self, e: u32, chosen: u32) -> bool {
        let tree = &self.layout.tree;
        e == chosen
            || tree.n(e).kind.transparent()
                && !tree.style(e).has(flag::HIDDEN)
                && tree.children(e).iter().any(|&child| self.holds(child, chosen))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        e: u32,
        kind: Kind,
        paint: &Paint,
        frame: Frame,
        foreground: Ink,
        grid: Grid,
        ops: &mut Vec<Op>,
    ) {
        if matches!(kind, Kind::SearchField | Kind::TokenField) && self.layout.tree.style(e).has(flag::BARE_SEARCH) {
            return;
        }
        let theme = &self.theme;
        let r = frame;
        let half = r.width.min(r.height) / 2.0;
        let shown = |ink: Ink| ink.shown().map(|ink| theme.rgba(ink));
        let radius = if paint.radius == 0.0 {
            crate::controls::field_display::default_radius(kind, frame)
        } else {
            paint.radius
        };
        match kind {
            Kind::Circle | Kind::Rect => {
                if let Some(color) = shown(paint.background.or(paint.foreground)) {
                    let circle = kind == Kind::Circle;
                    ops.push(Op::Fill {
                        frame: r,
                        color,
                        radius: if circle { half } else { paint.radius },
                        ellipse: circle && r.width == r.height,
                    });
                }
            }
            Kind::TextField if self.fields.hosts_text_fields && !paint.has_state => {}
            Kind::Divider if !paint.has_state => ops.extend(self.content_op(e, kind, paint, frame, foreground, grid)),
            _ => {
                let color = crate::controls::field_display::surface(kind, paint.background, theme)
                    .or_else(|| shown(paint.background));
                if let Some(color) = color {
                    ops.push(if paint.corners {
                        Op::Corners { frame: r, color }
                    } else {
                        Op::Fill {
                            frame: r,
                            color,
                            radius,
                            ellipse: false,
                        }
                    });
                }
            }
        }
        if kind != Kind::Divider || paint.has_state {
            ops.extend(self.content_op(e, kind, paint, frame, foreground, grid));
        }
        if paint.border > 0.0 {
            ops.push(Op::Stroke {
                frame: r,
                color: self.color(paint.border_ink, Named::Separator),
                width: grid.stroke(paint.border),
                radius: if kind == Kind::Circle { half } else { radius },
            });
        }
    }

    #[inline(always)]
    pub(super) fn content_op(
        &self,
        e: u32,
        kind: Kind,
        paint: &Paint,
        frame: Frame,
        foreground: Ink,
        grid: Grid,
    ) -> Option<Op> {
        let theme = &self.theme;
        Some(match kind {
            Kind::Divider => {
                let row = matches!(
                    self.layout.tree.host_kind(e),
                    Some(Kind::HStack | Kind::Button | Kind::HList | Kind::HScroll)
                );
                Op::Fill {
                    frame: grid.divider(inset(frame, self.insets(e)), row),
                    color: self.color(paint.foreground.or(paint.background), Named::Separator),
                    radius: 0.0,
                    ellipse: false,
                }
            }
            Kind::Text => Op::Text {
                frame,
                color: self.color(foreground, Named::Text),
                align: self.text_align(e),
            },
            Kind::Image => {
                let frame = inset(frame, self.insets(e));
                let half = frame.width.min(frame.height) / 2.0;
                Op::Picture { frame, radius: if paint.clips { paint.radius.min(half) } else { 0.0 } }
            }
            Kind::Svg if (paint.vector as usize) < self.pictures => Op::Vector {
                frame: inset(frame, self.insets(e)),
                picture: paint.vector,
                color: self.color(foreground, Named::Text),
                tint: paint.tint.shown().map(|ink| theme.rgba(ink)),
            },
            _ => return None,
        })
    }
}

#[cfg(test)]
#[path = "list_moves.rs"]
mod moves_tests;

#[test]
fn rebuilding_the_display_reuses_its_storage_without_a_second_list() {
    let mut display = Display::default();
    display.layers.reserve(2048);
    display.ops.reserve(1024);
    let capacity = (display.layers.capacity(), display.ops.capacity());
    display.turn_over(false);
    assert_eq!((display.layers.capacity(), display.ops.capacity()), capacity);
    assert_eq!(display.last.layers.capacity(), 0);
    display.turn_over(true);
    assert_eq!((display.last.layers.capacity(), display.last.ops.capacity()), capacity);
    PageLayout::default().display(Size::default(), Grid::default(), &mut display);
    assert_eq!(display.last.layers.capacity(), 0);
    assert_eq!(display.last.ops.capacity(), 0);
}

#[test]
fn a_divider_is_equally_thick_on_every_row() {
    for (density, pixels) in [(1., 1.), (1.1, 1.), (1.25, 1.), (1.5, 1.), (1.75, 2.), (2., 2.), (2.25, 2.)] {
        let grid = Grid { factor: 1., backing: density };
        for step in 0..400 {
            let row = Frame { x: 21., y: f64::from(step) / 4., width: 300., height: 1. };
            let ink = grid.snapped(grid.divider(row, false)).height * density;
            assert!((ink - pixels).abs() < 1e-9, "{density} {} {ink}", row.y);
        }
    }
}

#[test]
fn a_zoomed_border_keeps_its_width_but_never_less_than_a_pixel() {
    for (factor, backing, asked, width) in [
        (1., 1., 0.5, 1.),
        (1., 2., 0.25, 0.5),
        (1., 2., 1.25, 1.25),
        (2., 1., 1., 1.),
        (2., 1., 1.25, 1.25),
        (2., 1., 0.25, 0.5),
        (0.5, 2., 1.5, 1.5),
        (1.5, 1., 0., 0.),
    ] {
        assert_eq!(Grid { factor, backing }.stroke(asked), width, "{factor} {backing} {asked}");
    }
}
