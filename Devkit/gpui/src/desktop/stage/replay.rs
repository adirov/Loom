use super::{Fill, Frame, Group, Item, KeyHasher, Pattern, Shape, Stage, stage};
use crate::desktop::{media::Draw, window::loom_host_redraw};
use gpui::{Bounds, ImageId, Pixels, Point, RenderImage, point, px};
use safer_ffi::prelude::*;
use std::{collections::HashSet, hash::BuildHasherDefault, rc::Rc, sync::Arc};

pub(super) type Pictures = HashSet<ImageId, BuildHasherDefault<KeyHasher>>;

#[derive(Default)]
pub(super) struct Replay {
    number: u32,
    pub(super) last: Option<Rc<Frame>>,
    open: Option<Open>,
    pictures: Pictures,
}

struct Open {
    start: usize,
    depth: usize,
    outer: Bounds<Pixels>,
    is_whole: bool,
    is_cut: bool,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomStretch {
    pub start: u32,
    pub end: u32,
    pub whole: bool,
    pub cut: bool,
}

impl Replay {
    pub(super) fn begin(&mut self) {
        self.number = self.number.wrapping_add(1);
        self.open = None;
    }

    pub(super) fn keep(&mut self, frame: Option<Rc<Frame>>) -> Option<Rc<Frame>> {
        self.open = None;
        std::mem::replace(&mut self.last, frame)
    }

    pub(super) fn lose(&mut self) {
        if let Some(open) = &mut self.open {
            open.is_whole = false;
        }
    }

    pub(super) fn look_behind(&mut self, item: usize) {
        if self.open.as_ref().is_some_and(|open| item < open.start) {
            self.lose();
        }
    }

    pub(super) fn cut(&mut self, whole: &Bounds<Pixels>, clip: &Bounds<Pixels>) {
        if let Some(open) = &mut self.open {
            open.is_cut |= *clip == open.outer && (!is_within(whole, clip) || whole == clip);
        }
    }

    pub(super) fn cull(&mut self, clip: Option<&Bounds<Pixels>>) {
        match (&mut self.open, clip) {
            (Some(open), Some(clip)) => open.is_cut |= *clip == open.outer,
            (_, None) => self.lose(),
            _ => {}
        }
    }
}

fn is_within(inner: &Bounds<Pixels>, outer: &Bounds<Pixels>) -> bool {
    inner.left() >= outer.left() && inner.top() >= outer.top() && inner.right() <= outer.right() && inner.bottom() <= outer.bottom()
}

fn moves(item: &Item) -> bool {
    match &item.shape {
        Shape::Quad(..) | Shape::Shadow(..) | Shape::Path(..) | Shape::Text(..) | Shape::Image(_) => true,
        Shape::Group(group, _) => matches!(group, Group::Keep { .. } | Group::Mask),
        _ => false,
    }
}

fn translate_glass(effect: &gpui::BackdropEffect, by: Point<gpui::ScaledPixels>) -> Option<gpui::BackdropEffect> {
    use gpui::{EffectBinding, EffectStep, EffectTarget};

    const CAPTURE_ORIGIN: usize = 9;
    const CANVAS_ORIGIN: usize = 134;
    const FRAME_ORIGIN: usize = 76;
    const AUX_ORIGIN: usize = 78;
    const TARGET_ORIGIN: usize = 80;
    const FOREGROUND_ORIGIN: usize = 22;

    let fractional = (by.x.as_f32() - by.x.as_f32().round()).abs() > 1e-4
        || (by.y.as_f32() - by.y.as_f32().round()).abs() > 1e-4;
    let shift = |binding: &mut EffectBinding, at: usize, sign: f32| {
        if let EffectBinding::Uniform(values) = binding {
            let pair = &mut Rc::make_mut(values)[at..at + 2];
            pair[0] += sign * by.x.as_f32();
            pair[1] += sign * by.y.as_f32();
        }
    };
    let mut steps = effect.steps.clone();
    for step in &mut steps {
        match step {
            EffectStep::Compute { entry: "lg_capture", bindings, .. } if matches!(bindings[0], EffectBinding::Frame) => shift(&mut bindings[2], CAPTURE_ORIGIN, -1.),
            EffectStep::Draw { target, area, fragment, bindings, .. } => {
                let frame = *target == EffectTarget::Frame;
                if matches!(*fragment, "keep_frag" | "mix_frag") {
                    if fractional {
                        return None;
                    }
                    let whole = point(gpui::ScaledPixels(by.x.as_f32().round()), gpui::ScaledPixels(by.y.as_f32().round()));
                    if let (true, Some(bounds)) = (frame, area) {
                        *bounds = *bounds + whole;
                    }
                    if let EffectBinding::Uniform(values) = &mut bindings[2] {
                        let pair = &mut Rc::make_mut(values)[0..2];
                        pair[0] += whole.x.as_f32();
                        pair[1] += whole.y.as_f32();
                    }
                    continue;
                }
                if let (true, Some(bounds)) = (frame, area) {
                    *bounds = *bounds + by;
                }
                match *fragment {
                    "group_frag" | "over_frag" => shift(&mut bindings[6], AUX_ORIGIN, 1.),
                    "vibrant_frag" | "displace_frag" => {
                        shift(&mut bindings[6], FRAME_ORIGIN, -1.);
                        if !frame { shift(&mut bindings[6], TARGET_ORIGIN, 1.); }
                        if *fragment == "displace_frag" { shift(&mut bindings[6], AUX_ORIGIN, 1.); }
                    }
                    "clip_frag" => {
                        shift(&mut bindings[2], CANVAS_ORIGIN, -1.);
                        shift(&mut bindings[6], TARGET_ORIGIN, 1.);
                    }
                    "glass_frag" | "tint_frag" | "rim_frag" | "foreground_frag" => {
                        if frame { shift(&mut bindings[2], CANVAS_ORIGIN, -1.); }
                        if *fragment == "foreground_frag" && matches!(bindings[0], EffectBinding::Frame) {
                            shift(&mut bindings[3], FOREGROUND_ORIGIN, -1.);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    Some(gpui::BackdropEffect { bounds: effect.bounds + by, textures: effect.textures.clone(), steps })
}

pub(super) fn place_glass(glass: &crate::desktop::glass::Glass, by: Point<Pixels>, scale: f32) -> Option<crate::desktop::glass::Glass> {
    if by == Point::default() {
        return Some(glass.clone());
    }
    let key = [f32::from(by.x).to_bits(), f32::from(by.y).to_bits(), scale.to_bits()];
    glass.place(key, |effect| translate_glass(effect, by.scale(scale)))
}

pub(super) fn fade_glass(glass: &mut crate::desktop::glass::Glass, factor: f64) -> bool {
    use gpui::{BackdropEffect, EffectBinding, EffectBlend, EffectContents, EffectFormat, EffectImage, EffectStep, EffectTarget, EffectTexture, ScaledPixels, size};

    let alpha = factor.clamp(0., 1.) as f32;
    if alpha >= 1. {
        return true;
    }
    let effect = &glass.effect;
    if effect.steps.iter().any(|s| matches!(s, EffectStep::Draw { fragment: "mix_frag", .. })) {
        let mut steps = effect.steps.clone();
        for step in &mut steps {
            if let EffectStep::Draw { fragment: "mix_frag", bindings, .. } = step
                && let Some(EffectBinding::Uniform(values)) = bindings.get_mut(2)
            {
                Rc::make_mut(values)[2] *= alpha;
            }
        }
        glass.replace_effect(Rc::new(BackdropEffect { bounds: effect.bounds, textures: effect.textures.clone(), steps }), alpha);
        return true;
    }
    let Some(area) = effect.steps.iter().filter_map(|step| match step {
        EffectStep::Draw { target: EffectTarget::Frame, area, .. } => *area,
        _ => None,
    }).reduce(|whole, part| whole.union(&part)) else {
        return false;
    };
    let x0 = area.left().as_f32().floor().max(0.);
    let y0 = area.top().as_f32().floor().max(0.);
    let w = (area.right().as_f32().ceil() - x0) as i32;
    let h = (area.bottom().as_f32().ceil() - y0) as i32;
    if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
        return false;
    }
    let Some((shader, _)) = crate::glass::program(7, 21) else {
        return false;
    };
    let mut textures = effect.textures.clone();
    let kept = textures.len();
    textures.push(EffectTexture { size: [w as u32, h as u32], format: EffectFormat::Rgba8Unorm, mip_levels: 1 });
    let uniform: Rc<[f32]> = Rc::from([x0, y0, alpha, 0.]);
    let blank = Rc::new(EffectImage {
        texture: EffectTexture { size: [1, 1], format: EffectFormat::Rgba8Unorm, mip_levels: 1 },
        contents: EffectContents::Pixels(vec![0; 4]),
    });
    let mut steps = Vec::with_capacity(effect.steps.len() + 2);
    steps.push(EffectStep::Draw {
        shader,
        vertex: "area_vert",
        fragment: "keep_frag",
        bindings: vec![EffectBinding::Frame, EffectBinding::Image(blank), EffectBinding::Uniform(uniform.clone())],
        target: EffectTarget::Texture { index: kept, mip: 0 },
        blend: EffectBlend::Replace,
        vertices: 0..3,
        area: None,
    });
    steps.extend(effect.steps.iter().cloned());
    steps.push(EffectStep::Draw {
        shader,
        vertex: "area_vert",
        fragment: "mix_frag",
        bindings: vec![EffectBinding::Frame, EffectBinding::Texture(kept), EffectBinding::Uniform(uniform)],
        target: EffectTarget::Frame,
        blend: EffectBlend::Replace,
        vertices: 0..3,
        area: Some(Bounds::new(point(ScaledPixels(x0), ScaledPixels(y0)), size(ScaledPixels(w as f32), ScaledPixels(h as f32)))),
    });
    glass.replace_effect(Rc::new(BackdropEffect { bounds: effect.bounds, textures, steps }), alpha);
    true
}

pub(super) fn moved(shape: &Shape, by: Point<Pixels>, stops: impl FnOnce(u32, u16) -> u32) -> Option<Shape> {
    let filled = |fill: &Fill| match *fill {
        Fill::Gradient { angle, start, len } => Fill::Gradient { angle, start: stops(start, len), len },
        solid => solid,
    };
    Some(match shape {
        Shape::Quad(bounds, radii, fill, border, color) => Shape::Quad(*bounds + by, *radii, filled(fill), *border, *color),
        Shape::Blend(blend, bounds, radii, fill) => Shape::Blend(*blend, *bounds + by, *radii, filled(fill)),
        Shape::Path(outline, fill) if by == Point::default() => Shape::Path(outline.clone(), filled(fill)),
        Shape::Shadow(bounds, radii, shadow) => Shape::Shadow(*bounds + by, *radii, shadow.clone()),
        Shape::Text(id, line, x, baseline, scale, zooms, opacity, ink) => {
            Shape::Text(*id, *line, x + f32::from(by.x), baseline + f32::from(by.y), *scale, *zooms, *opacity, *ink)
        }
        Shape::Image(draw) => Shape::Image(Draw { bounds: draw.bounds + by, image: draw.image + by, radii: draw.radii, opacity: draw.opacity, data: Arc::clone(&draw.data) }),
        Shape::Pattern(pattern) => Shape::Pattern(Box::new(Pattern { bounds: pattern.bounds + by, tile: pattern.tile + by, ..(**pattern).clone() })),
        Shape::Group(group, bounds) => Shape::Group(*group, *bounds + by),
        Shape::Backdrop(drop) => {
            let mut drop = drop.clone();
            drop.place(drop.bounds + by, 1., 1.);
            Shape::Backdrop(drop)
        }
        _ => return None,
    })
}

pub(super) fn set_down(shape: &Shape, by: Point<Pixels>, outer: &Bounds<Pixels>, scale: f32, stops: impl FnOnce(u32, u16) -> u32) -> Option<Shape> {
    match shape {
        Shape::Group(group, bounds) => Some(Shape::Group(*group, (*bounds + by).intersect(outer))),
        Shape::Glass(glass) => place_glass(glass, by, scale).map(Shape::Glass),
        Shape::Turned(t) if by == Point::default() => Some(Shape::Turned(t.clone())),
        Shape::Turned(t) => Some(Shape::Turned(Rc::new(super::Turned {
            id: t.id,
            place: t.place.moved(by.x.into(), by.y.into()),
            reach: t.reach + by,
            picture: t.picture.clone(),
            clips: t.clips.iter().map(|(clip, radii)| (*clip + by, *radii)).collect(),
            opacity: t.opacity,
        }))),
        Shape::Masked(inner, bands) => {
            let inner = set_down(inner, by, outer, scale, stops)?;
            let bands = if by == Point::default() { bands.clone() } else { bands.iter().map(|band| *band + by).collect() };
            Some(Shape::Masked(Box::new(inner), bands))
        }
        shape => moved(shape, by, stops),
    }
}

impl Stage {
    pub(super) fn is_layered(&self) -> bool {
        self.depth() > 0 || self.layers.is_open()
    }

    fn replay(&mut self, start: usize, end: usize, by: Point<Pixels>) -> Option<LoomStretch> {
        let outer = *self.clips.last()?;
        let last = self.replay.last.clone()?;
        let items = last.items.get(start..end)?;
        if self.is_layered() || self.replay.open.is_some() || self.blend.is_some() || self.frame.items.len() + items.len() > super::MAX_ITEMS {
            return None;
        }
        if items.iter().any(|item| matches!(&item.shape, Shape::Path(outline, _) if by != Point::default() || self.keeps_steps(&outline.area))) {
            return None;
        }
        let from = self.frame.items.len();
        for item in items {
            let mut shape = moved(&item.shape, by, |start, len| {
                let at = self.frame.stops.len() as u32;
                self.frame.stops.extend_from_slice(&last.stops[start as usize..start as usize + len as usize]);
                at
            })?;
            let clip = if item.clip == outer { outer } else { item.clip + by };
            if clip != outer && !is_within(&clip, &outer) {
                return None;
            }
            match &mut shape {
                Shape::Text(_, _, _, _, scale, zooms, ..) => *zooms = self.zooms(*scale),
                Shape::Path(outline, _) => {
                    if let Some(cached) = self.long_path(outline.key) {
                        *outline = cached.shown(Some(&clip));
                    }
                }
                Shape::Image(draw) => {
                    self.replay.pictures.insert(draw.data.id);
                }
                _ => {}
            }
            self.frame.items.push(Item { clip, shape, curve: item.curve });
        }
        Some(LoomStretch { start: from as u32, end: self.frame.items.len() as u32, whole: true, cut: false })
    }

    pub(super) fn sweep_pictures(&mut self, mut free: impl FnMut(Arc<RenderImage>)) {
        let repeated = &mut self.replay.pictures;
        if !repeated.is_empty() {
            self.conics.keep(repeated);
            self.drawings.keep(repeated);
            self.layers.keep(repeated);
            repeated.clear();
        }
        self.conics.sweep(&mut free);
        self.drawings.sweep(&mut free);
        self.layers.sweep(free);
    }
}

#[ffi_export]
pub fn loom_replay_number() -> u32 {
    stage(|s| s.replay.number)
}

#[ffi_export]
pub fn loom_record_begin() {
    stage(|s| {
        let outer = s.clips.last().copied().unwrap_or_default();
        let is_whole = !s.is_layered() && s.blend.is_none() && s.stops.is_empty() && !outer.is_empty();
        s.replay.open = Some(Open { start: s.frame.items.len(), depth: s.clips.len(), outer, is_whole, is_cut: false });
    });
}

#[ffi_export]
pub fn loom_record_end() -> LoomStretch {
    stage(|s| {
        let Some(open) = s.replay.open.take() else { return LoomStretch::default() };
        let items = s.frame.items.get(open.start..).unwrap_or_default();
        let whole = open.is_whole && open.depth == s.clips.len() && s.clips.last() == Some(&open.outer) && !s.is_layered() && items.iter().all(moves);
        LoomStretch { start: open.start as u32, end: s.frame.items.len() as u32, whole, cut: open.is_cut }
    })
}

#[ffi_export]
pub fn loom_replay(number: u32, start: u32, end: u32, dx: f32, dy: f32) -> LoomStretch {
    let (shown, zooms) = stage(|s| {
        if s.replay.number != number.wrapping_add(1) {
            return (LoomStretch::default(), false);
        }
        let (items, stops, scales) = (s.frame.items.len(), s.frame.stops.len(), s.text_scales[0].len());
        let Some(shown) = s.replay(start as usize, end as usize, point(px(dx), px(dy))) else {
            s.frame.items.truncate(items);
            s.frame.stops.truncate(stops);
            s.text_scales[0].truncate(scales);
            return (LoomStretch::default(), false);
        };
        (shown, s.frame.items[items..].iter().any(|item| matches!(item.shape, Shape::Text(_, _, _, _, _, true, ..))))
    });
    if zooms {
        loom_host_redraw();
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::stage::{
        LoomSpeck, Scene, begin, conic::{LoomConic, loom_conic}, drawing::{loom_drawing_begin, loom_drawing_end, loom_drawing_paint}, end, layer::{loom_fade_begin, loom_fade_end, loom_round_begin, loom_round_end}, loom_clip_pop, loom_clip_push, loom_gradient, loom_gradient_stop, loom_group_begin,
        loom_group_end, loom_group_next, loom_path_begin, loom_path_close, loom_path_fill, loom_path_line, loom_path_move, loom_quad, loom_specks, loom_text_paint, rect, reset, soft::{loom_shade_begin, loom_shade_end},
    };
    use crate::desktop::{glass::set_window_effects, media::tests::exclusive, text};

    fn frame(record: impl FnOnce()) -> Scene {
        begin(rect(0., 0., 200., 200.), 1.);
        loom_quad(0., 0., 200., 200., 0., 0., 0., 0., 0x101010ff, 0., 0);
        record();
        end()
    }

    fn row(y: f32) {
        loom_quad(10., y, 100., 40., 6., 6., 6., 6., 0x3390ecff, 0., 0);
        loom_clip_push(20., y + 5., 50., 20.);
        loom_quad(15., y, 80., 30., 0., 0., 0., 0., 0xff0000ff, 0., 0);
        loom_clip_pop();
    }

    fn recorded(paint: impl FnOnce()) -> LoomStretch {
        loom_record_begin();
        paint();
        loom_record_end()
    }

    fn places(scene: &Scene) -> Vec<(Bounds<Pixels>, Bounds<Pixels>)> {
        scene
            .items()
            .iter()
            .map(|item| match &item.shape {
                Shape::Quad(bounds, ..) => (item.clip, *bounds),
                _ => panic!("only quads are recorded here"),
            })
            .collect()
    }

    #[test]
    fn nested_groups_are_set_down_at_the_place_of_their_page() {
        let _guard = exclusive();
        reset();
        set_window_effects(true);
        let page = frame(|| {
            assert!(loom_group_begin(20., 20., 100., 80., true));
            assert!(loom_group_begin(30., 30., 40., 40., true));
            loom_quad(30., 30., 40., 40., 0., 0., 0., 0., 0xff0000ff, 0., 0);
            assert!(loom_group_end(1, 0.5));
            assert!(loom_group_end(1, 1.));
        });
        set_window_effects(false);
        let (by, outer) = (point(px(13.5), px(7.)), rect(0., 0., 120., 90.));
        let groups: Vec<_> = page
            .items()
            .iter()
            .filter_map(|item| match set_down(&item.shape, by, &outer, 1., |start, _| start) {
                Some(Shape::Group(_, bounds)) => Some((bounds, (item.clip + by).intersect(&outer))),
                Some(_) => None,
                None => panic!("an item of the page stays behind"),
            })
            .collect();
        assert_eq!(groups.len(), 4);
        assert!(groups.iter().all(|(bounds, clip)| bounds == clip));
        assert_eq!(groups[0].0, rect(33.5, 27., 86.5, 63.));
        assert_eq!(groups[1].0, rect(43.5, 37., 40., 40.));
    }

    #[test]
    fn turned_text_a_picture_and_a_mask_move_with_the_page() {
        use crate::desktop::stage::{image, loom_shadow, soft::{loom_reveal_begin, loom_reveal_end, loom_turn_begin, loom_turn_clip, loom_turn_end}};

        let _guard = exclusive();
        reset();
        text::reset();
        text::tests::install_bundled();
        set_window_effects(true);
        let page = frame(|| {
            assert!(loom_turn_begin());
            text::loom_text_begin();
            text::loom_text_span(c"Turn".into(), c"IBM Plex Sans".into(), 14., 400., 0, 0xff, 0., 0.);
            text::loom_text_line(0, u32::MAX, false, 0, 0);
            loom_text_paint(text::loom_text_end(), 0, 10., 24., 1., 1., false, 0);
            loom_turn_clip(10., 10., 40., 40., 4., 4., 4., 4.);
            assert!(loom_turn_end(0., 1., -1., 0., 50., 0., 1.));
            assert!(loom_turn_begin());
            image(Draw::whole(rect(10., 10., 40., 30.), crate::desktop::media::tests::dummy_image(4, 3)));
            assert!(loom_turn_end(0., 1., -1., 0., 100., 0., 0.5));
            loom_reveal_begin();
            loom_shadow(0., 60., 40., 40., 0., 0., 0., 0., 0., 0., 3., 0., true, 0x000000ff);
            assert!(loom_reveal_end(20., 20., 8., false, 1., 0., 0., 1., 10., 70.));
        });
        set_window_effects(false);
        text::reset();
        let outer = rect(0., 0., 200., 200.);
        let offsets = [Point::default(), point(px(12.), px(8.))];
        let placements = offsets.map(|by| page.items().iter().map(|item| set_down(&item.shape, by, &outer, 1., |start, _| start)).collect::<Vec<_>>());
        for (by, placed) in offsets.into_iter().zip(placements) {
            let [Some(_), Some(Shape::Turned(text)), Some(Shape::Turned(picture)), Some(Shape::Masked(inner, bands))] = &placed[..] else {
                panic!("the turned text, picture or mask was left behind at {by:?}");
            };
            for (item, next) in page.items()[1..3].iter().zip([text, picture]) {
                let Shape::Turned(first) = &item.shape else { panic!() };
                assert_eq!(Rc::ptr_eq(first, next), by == Point::default());
                assert!(Rc::ptr_eq(&first.picture, &next.picture));
                assert!(next.place == first.place.moved(by.x.into(), by.y.into()));
                assert_eq!(next.reach, first.reach + by);
                assert_eq!(next.opacity, first.opacity);
            }
            assert_eq!(text.clips, [(rect(10., 10., 40., 40.) + by, [4.; 4])]);
            let Shape::Masked(_, original) = &page.items()[3].shape else { panic!() };
            assert_eq!(Arc::ptr_eq(original, bands), by == Point::default());
            assert!(!bands.is_empty() && bands.iter().copied().eq(original.iter().map(|b| *b + by)));
            assert!(matches!(**inner, Shape::Shadow(bounds, ..) if bounds == rect(0., 60., 40., 40.) + by));
        }
        reset();
    }

    #[test]
    fn page_placement_moves_glass_in_device_pixels_and_updates_equality() {
        use crate::desktop::glass;
        use gpui::{EffectBinding, EffectStep, EffectTarget};

        reset();
        let program = include_bytes!("../../glass/fixtures/regular-pill-day-0.bin");
        let viewport = rect(0., 0., 200., 200.);
        begin(viewport, 2.);
        let row = recorded(|| {
            loom_clip_push(10., 40., 100., 60.);
            assert!(glass::loom_glass(program.as_slice().into()));
            loom_clip_pop();
        });
        let original = end();
        let Shape::Glass(before) = &original.items()[0].shape else { panic!() };
        assert!(!row.whole);
        assert!(moved(&original.items()[0].shape, point(px(3.5), px(-4.)), |_, _| 0).is_none());
        let Some(Shape::Glass(same)) = set_down(&original.items()[0].shape, Point::default(), &viewport, 2., |_, _| 0) else { panic!() };
        assert!(Rc::ptr_eq(&before.effect, &same.effect));
        let delta = point(px(3.5), px(-4.));
        let Some(Shape::Glass(after)) = set_down(&original.items()[0].shape, delta, &viewport, 2., |_, _| 0) else { panic!() };
        let Some(Shape::Glass(again)) = set_down(&original.items()[0].shape, delta, &viewport, 2., |_, _| 0) else { panic!() };
        assert!(Rc::ptr_eq(&after.effect, &again.effect));
        let Some(other) = set_down(&original.items()[0].shape, point(px(9.), px(-4.)), &viewport, 2., |_, _| 0) else { panic!() };
        assert!(Item { clip: viewport, shape: Shape::Glass(after.clone()), curve: Default::default() } != Item { clip: viewport, shape: other, curve: Default::default() });
        assert_eq!(after.effect.bounds, before.effect.bounds + delta.scale(2.));
        assert_eq!(after.painted(2.).unwrap(), before.painted(2.).unwrap() + delta);
        let mut origins = Vec::new();
        for step in &after.effect.steps {
            let at = match step {
                EffectStep::Compute { entry: "lg_capture", .. } => 9,
                EffectStep::Draw { target: EffectTarget::Frame, fragment: "glass_frag", .. } => 134,
                _ => continue,
            };
            let EffectBinding::Uniform(values) = &step.bindings()[2] else { panic!() };
            origins.push([values[at], values[at + 1]]);
        }
        assert_eq!(origins, [[-7., 8.], [-7., 8.]]);
        reset();
    }

    #[test]
    fn replay_keeps_segment_textures_local_and_samples_the_new_frame() {
        use crate::desktop::glass::Glass;
        use gpui::{EffectBinding, EffectStep, EffectTarget};
        use loom_render::{Frame, drawing::SegmentTitles, scene_lens::segment_program};

        let titles = SegmentTitles { labels: vec!["One".into(), "Two".into()], glass: Some("xl".into()), ..Default::default() };
        let frame = Frame { x: 20., y: 30., width: 216., height: 44. };
        let viewport = Frame { width: 256., height: 128., ..Default::default() };
        let bytes = segment_program(&titles, frame, viewport, 1., 1., false, true, |_, _, _, _, _| Some((40., None))).unwrap();
        let glass = Glass::with_content(&bytes).unwrap();
        let by = point(px(7.), px(-8.));
        let Some(Shape::Glass(placed)) = set_down(&Shape::Glass(glass.clone()), by, &rect(0., 0., 256., 128.), 1., |_, _| 0) else { panic!() };
        let mut controls = 0;
        for (old, new) in glass.effect.steps.iter().zip(&placed.effect.steps) {
            let EffectStep::Draw { target, area, fragment, bindings, .. } = new else { continue };
            let EffectStep::Draw { area: original, .. } = old else { panic!() };
            assert_eq!(*area, original.map(|rect| if *target == EffectTarget::Frame { rect + by.scale(1.) } else { rect }));
            if matches!(*fragment, "vibrant_frag" | "displace_frag") {
                let EffectBinding::Uniform(values) = &bindings[6] else { panic!() };
                assert_eq!(&values[76..78], &[-7., 8.]);
                controls += 1;
            }
        }
        assert!(controls > 0);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn replay_moves_both_opacity_samples() {
        use crate::desktop::glass::Glass;
        let glass = Glass::with_content(&crate::glass::tests::shift_program(32, 2.)).unwrap();
        assert!(set_down(&Shape::Glass(glass.clone()), point(px(0.5), px(0.)), &rect(0., 0., 128., 128.), 1., |_, _| 0).is_none());
        let Some(Shape::Glass(placed)) = set_down(&Shape::Glass(glass), point(px(6.), px(4.)), &rect(0., 0., 128., 128.), 1., |_, _| 0) else { panic!() };
        let offsets = placed.effect.steps.iter().map(|step| {
            let gpui::EffectBinding::Uniform(values) = &step.bindings()[2] else { panic!() };
            [values[0], values[1]]
        }).collect::<Vec<_>>();
        assert_eq!(offsets, [[8., 4.], [6., 4.]]);
    }

    #[test]
    fn a_replayed_row_matches_a_painted_one() {
        reset();
        let (mut row_at, mut number) = (LoomStretch::default(), 0);
        frame(|| {
            row_at = recorded(|| row(50.));
            number = loom_replay_number();
        });
        assert!(row_at.whole);
        let replayed = frame(|| assert!(loom_replay(number, row_at.start, row_at.end, 0., -20.).whole));
        let painted = frame(|| row(30.));
        assert_eq!(places(&replayed), places(&painted));
        assert_eq!(places(&replayed).len(), 3);
        reset();
    }

    fn pictures() {
        loom_gradient(0.);
        loom_gradient_stop(0., 0xffffffff);
        loom_gradient_stop(1., 0x1060c0ff);
        assert!(loom_conic(10., 10., 40., 30., LoomConic::default()));
        for opacity in [1., 0.5] {
            let paint = || loom_drawing_paint(7, 60., 10., 8., 8., 60., 10., 8., 8., 0., 0., 0., 0., opacity);
            if !paint() {
                assert!(loom_drawing_begin(8, 8) && loom_drawing_end(7, 0) && paint());
            }
        }
        loom_shade_begin();
        loom_quad(100., 10., 40., 40., 0., 0., 0., 0., 0xff0000ff, 0., 0);
        assert!(loom_shade_end(0., 5., 2., 0x000000ff));
    }

    fn swept() -> usize {
        let mut freed = 0;
        stage(|s| s.sweep_pictures(|_| freed += 1));
        freed
    }

    fn repeat_pictures(times: usize) -> Scene {
        reset();
        let (mut row, mut number) = (LoomStretch::default(), 0);
        let first = frame(|| {
            row = recorded(pictures);
            number = loom_replay_number();
        });
        assert_eq!(first.items().iter().filter(|item| matches!(item.shape, Shape::Image(_))).count(), 4);
        assert_eq!(swept(), 0);
        for _ in 0..times {
            let again = frame(|| {
                row = loom_replay(number, row.start, row.end, 0., 0.);
                number = loom_replay_number();
            });
            assert!(row.whole && again == first);
            assert_eq!(swept(), 0);
        }
        first
    }

    #[test]
    fn a_repeated_row_shows_the_same_pictures_when_it_is_painted_again() {
        let _guard = exclusive();
        let first = repeat_pictures(5);
        assert!(frame(pictures) == first);
        assert_eq!(swept(), 0);
        reset();
    }

    #[test]
    fn a_repeated_row_that_left_frees_its_pictures() {
        let _guard = exclusive();
        repeat_pictures(5);
        frame(|| {});
        assert_eq!(swept(), 4);
        assert!(stage(|s| s.replay.pictures.is_empty()));
        reset();
    }

    #[test]
    fn a_backdrop_moves_with_its_page_and_keeps_its_look() {
        use crate::desktop::backdrop::{LoomBackdrop, loom_backdrop};
        reset();
        set_window_effects(true);
        let look = LoomBackdrop { blur: 6., saturation: 1.8, edge: -40., opacity: 0.5, tone: 0x1e1e1e99, ..Default::default() };
        let levels = [0.25; 32];
        let paint = |x, y| frame(|| assert!(loom_backdrop(x, y, 100., 60., 1., 2., 3., 4., look, levels[..].into())));
        let (first, second) = (paint(10., 50.), paint(17., 30.));
        let [_, below] = first.items() else { panic!("a quad and a backdrop") };
        let carried = moved(&below.shape, point(px(7.), px(-20.)), |start, _| start);
        assert!(carried.as_ref() == Some(&second.items()[1].shape));
        assert!(carried.as_ref() != Some(&below.shape));
        reset();
    }

    #[test]
    fn a_replayed_picture_keeps_its_opacity() {
        reset();
        let pixels = gpui::BgraImage::from_bgra(1, 1, vec![0, 0, 255, 255]).unwrap();
        let data = Arc::new(gpui::RenderImage::from_frames([gpui::ImageFrame { image: pixels, delay: std::time::Duration::ZERO }]));
        let picture = |y: f32| {
            let whole = rect(10., y, 40., 40.);
            crate::desktop::stage::image(Draw { opacity: 0.5, ..Draw::whole(whole, data.clone()) });
        };
        let (mut row_at, mut number) = (LoomStretch::default(), 0);
        frame(|| {
            row_at = recorded(|| picture(50.));
            number = loom_replay_number();
        });
        let replayed = frame(|| assert!(loom_replay(number, row_at.start, row_at.end, 0., -20.).whole));
        let painted = frame(|| picture(30.));
        assert!(replayed.items()[1].shape == painted.items()[1].shape);
        reset();
    }

    #[test]
    fn a_blended_box_moves_with_its_page() {
        let blend = crate::desktop::stage::Blend::new(2, false).unwrap();
        let mixed = |y: f32, start: u32| Shape::Blend(blend, rect(10., y, 40., 40.), Default::default(), Fill::Gradient { angle: 90., start, len: 2 });
        assert!(moved(&mixed(50., 3), point(px(0.), px(-20.)), |start, _| start + 4) == Some(mixed(30., 7)));
    }

    #[test]
    fn a_path_is_replayed_only_where_it_was() {
        let icon = |y: f32| {
            loom_path_begin();
            loom_path_move(20., y);
            loom_path_line(60., y + 10.);
            loom_path_line(30., y + 40.);
            loom_path_close();
            loom_gradient(90.);
            loom_gradient_stop(0., 0xff0000ff);
            loom_gradient_stop(1., 0x0000ffff);
            loom_path_fill(0, false);
        };
        reset();
        let (mut row_at, mut number) = (LoomStretch::default(), 0);
        let painted = frame(|| {
            row_at = recorded(|| icon(50.));
            number = loom_replay_number();
        });
        assert!(row_at.whole);
        let replayed = frame(|| {
            loom_gradient(0.);
            loom_gradient_stop(0., 0x00ff00ff);
            loom_gradient_stop(1., 0x00ff00ff);
            loom_quad(0., 0., 5., 5., 0., 0., 0., 0., 0, 0., 0);
            row_at = loom_replay(number, row_at.start, row_at.end, 0., 0.);
            number = loom_replay_number();
        });
        assert!(row_at.whole);
        let (Shape::Path(before, _), Shape::Path(after, Fill::Gradient { start, len, .. })) = (&painted.items()[1].shape, &replayed.items()[2].shape) else { panic!() };
        assert!(before == after);
        assert_eq!(before.area, after.area);
        assert!(replayed.stops()[*start as usize..*start as usize + usize::from(*len)] == *painted.stops());
        let scrolled = frame(|| {
            loom_quad(0., 0., 5., 5., 0., 0., 0., 0., 0x00ff00ff, 0., 0);
            assert!(!loom_replay(number, row_at.start, row_at.end, 0., -20.).whole);
        });
        assert_eq!((scrolled.items().len(), scrolled.stops().len()), (2, 0));
        reset();
    }

    #[test]
    fn a_long_path_is_kept_as_long_as_its_row_is_replayed() {
        use crate::desktop::stage::{loom_path_again, loom_path_kept};

        reset();
        let next = |record: &mut dyn FnMut()| {
            frame(record);
            stage(|s| {
                s.sweep_long_paths();
                s.earlier_long_paths.len()
            })
        };
        let (mut row_at, mut number) = (LoomStretch::default(), 0);
        let kept = next(&mut || {
            row_at = recorded(|| {
                loom_path_begin();
                loom_path_move(20., 50.);
                (0..100).for_each(|step| loom_path_line(20. + step as f32, 60. + (step % 7) as f32));
                loom_path_close();
                loom_path_fill(0xff0000ff, false);
            });
            number = loom_replay_number();
        });
        assert_eq!(kept, 1);
        for _ in 0..3 {
            let kept = next(&mut || {
                row_at = loom_replay(number, row_at.start, row_at.end, 0., 0.);
                number = loom_replay_number();
            });
            assert!(row_at.whole);
            assert_eq!(kept, 1);
        }
        assert_eq!(next(&mut || assert!(loom_path_again(loom_path_kept(), 0xff0000ff))), 1);
        assert_eq!(next(&mut || {}), 0);
        reset();
    }

    #[test]
    fn a_row_that_cuts_its_long_path_is_replayed() {
        reset();
        let row = || {
            for clip in [200., 30.] {
                loom_clip_push(0., 0., clip, 200.);
                loom_path_begin();
                loom_path_move(20., 50.);
                (0..100).for_each(|step| loom_path_line(20. + step as f32, 60. + (step % 7) as f32));
                loom_path_close();
                loom_path_fill(0xff0000ff, false);
                loom_clip_pop();
            }
        };
        let (mut row_at, mut number, mut replayed) = (LoomStretch::default(), 0, Vec::new());
        for _ in 0..4 {
            frame(|| {
                if row_at.whole {
                    row_at = loom_replay(number, row_at.start, row_at.end, 0., 0.);
                }
                replayed.push(row_at.whole);
                if !row_at.whole {
                    row_at = recorded(row);
                }
                number = loom_replay_number();
            });
            stage(|s| s.sweep_long_paths());
        }
        assert_eq!(replayed, [false, true, true, true]);
        reset();
    }

    #[test]
    fn only_the_last_frame_is_replayed() {
        reset();
        let (mut row_at, mut number) = (LoomStretch::default(), 0);
        frame(|| {
            row_at = recorded(|| row(50.));
            number = loom_replay_number();
        });
        frame(|| {});
        let scene = frame(|| assert!(!loom_replay(number, row_at.start, row_at.end, 0., 0.).whole));
        assert_eq!(scene.items().len(), 1);
        reset();
    }

    #[test]
    fn a_row_cut_by_the_window_is_replayed_in_its_place() {
        for y in [-10., 300.] {
            reset();
            let (mut row_at, mut number) = (LoomStretch::default(), 0);
            let painted = frame(|| {
                row_at = recorded(|| row(y));
                number = loom_replay_number();
            });
            assert!(row_at.whole && row_at.cut);
            let replayed = frame(|| assert!(loom_replay(number, row_at.start, row_at.end, 0., 0.).whole));
            assert_eq!(places(&replayed), places(&painted));
        }
        reset();
    }

    #[test]
    fn a_row_in_a_full_frame_is_not_whole() {
        reset();
        frame(|| {
            assert!(!recorded(|| (0..=crate::desktop::stage::MAX_ITEMS).for_each(|_| row(50.))).whole);
        });
        reset();
    }

    #[test]
    fn a_row_with_a_shape_past_the_window_is_cut() {
        reset();
        let row = |shape: &dyn Fn()| {
            recorded(|| {
                loom_quad(10., 160., 100., 30., 0., 0., 0., 0., 0x3390ecff, 0., 0);
                shape();
            })
        };
        frame(|| assert!(!row(&|| {}).cut));
        frame(|| assert!(row(&|| loom_quad(10., 205., 30., 12., 0., 0., 0., 0., 0xff0000ff, 0., 0)).cut));
        frame(|| assert!(row(&|| {
            loom_gradient_stop(0., 0xff0000ff);
            loom_gradient_stop(1., 0x0000ffff);
            loom_conic(10., 205., 30., 12., LoomConic::default());
        }).cut));
        frame(|| assert!(row(&|| assert!(!loom_group_begin(10., 205., 30., 12., true))).cut));
        frame(|| assert!(row(&|| loom_specks((&[LoomSpeck { x: 20., y: 220., w: 4., h: 4., color: 0xff0000ff }][..]).into())).cut));
        reset();
    }

    #[test]
    fn a_group_cut_by_the_window_is_cut() {
        let grouped = |y: f32| {
            recorded(|| {
                assert!(loom_group_begin(10., y, 60., 40., true));
                loom_quad(20., y + 5., 20., 20., 0., 0., 0., 0., 0xff0000ff, 0., 0);
                loom_group_next();
                loom_quad(20., y + 5., 20., 10., 0., 0., 0., 0., 0xffffffff, 0., 0);
                loom_group_end(0, 1.);
            })
        };
        reset();
        frame(|| assert!(!grouped(50.).cut));
        frame(|| assert!(grouped(170.).cut));
        reset();
    }

    #[test]
    fn a_row_moved_across_the_edge_is_painted_again() {
        reset();
        let (mut row_at, mut number) = (LoomStretch::default(), 0);
        frame(|| {
            row_at = recorded(|| row(50.));
            number = loom_replay_number();
        });
        let scene = frame(|| assert!(!loom_replay(number, row_at.start, row_at.end, 0., -60.).whole));
        assert_eq!(scene.items().len(), 1);
        reset();
    }

    #[test]
    fn a_fade_that_takes_the_color_behind_the_row_is_not_whole() {
        let faded = || {
            assert!(loom_fade_begin());
            loom_quad(20., 50., 20., 20., 0., 0., 0., 0., 0xff0000ff, 0., 0);
            loom_quad(30., 60., 20., 20., 0., 0., 0., 0., 0xff0000ff, 0., 0);
            assert!(loom_fade_end(0.5));
        };
        reset();
        frame(|| assert!(!recorded(faded).whole));
        frame(|| {
            assert!(recorded(|| {
                loom_quad(10., 40., 100., 60., 0., 0., 0., 0., 0x203040ff, 0., 0);
                faded();
            }).whole);
        });
        reset();
    }

    #[test]
    fn a_row_with_a_picture_of_a_zooming_text_is_painted_again() {
        let _guard = exclusive();
        let kept = |effects: bool, open: fn(), close: fn()| {
            reset();
            text::reset();
            text::tests::install_bundled();
            set_window_effects(effects);
            text::loom_text_begin();
            text::loom_text_span(c"o".into(), c"IBM Plex Sans".into(), 14., 400., 0, 0xff, 0., 0.);
            text::loom_text_line(0, u32::MAX, false, 0, 0);
            let id = text::loom_text_end();
            [0.9, 0.95, 0.95, 0.95, 1.].map(|scale| {
                let mut row_at = LoomStretch::default();
                frame(|| row_at = recorded(|| {
                    loom_quad(60., 60., 80., 80., 0., 0., 0., 0., 0x203040ff, 0., 0);
                    loom_quad(60., 60., 40., 80., 0., 0., 0., 0., 0x304050ff, 0., 0);
                    open();
                    loom_quad(80., 80., 40., 40., 0., 0., 0., 0., 0x3390ecff, 0., 0);
                    loom_text_paint(id, 0, 96., 104., scale, 1., false, 0);
                    close();
                }));
                row_at.whole
            })
        };
        let cut = || loom_round_end(80., 80., 40., 40., 12., 12., 12., 12., true);
        assert_eq!(kept(false, || assert!(loom_fade_begin()), || assert!(loom_fade_end(0.5))), [false, false, true, true, true]);
        assert_eq!(kept(false, || loom_round_begin(), cut), [false, false, true, true, true]);
        assert_eq!(kept(true, || loom_round_begin(), cut), [true; 5]);
        assert_eq!(kept(false, || {}, || {}), [true; 5]);
        reset();
        text::reset();
    }

    #[test]
    fn a_picture_hidden_by_an_inner_clip_keeps_the_row_whole() {
        reset();
        frame(|| {
            let kept = recorded(|| {
                loom_clip_push(20., 50., 20., 20.);
                loom_quad(100., 50., 20., 20., 0., 0., 0., 0., 0xff0000ff, 0., 0);
                loom_clip_pop();
            });
            assert!(kept.whole && !kept.cut);
        });
        reset();
    }
}
