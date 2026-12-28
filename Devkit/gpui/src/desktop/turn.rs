use super::{blend::{area, paint_effect}, stage::rect};
use gpui::{Bounds, EffectBinding, EffectImage, EffectShader, Pixels, Window, px};
use std::{
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};
use tiny_skia::Transform;

pub const MAX_CLIPS: usize = 4;

const NEAR: f32 = 1e-3;
const FAR: f32 = 1e5;

const SHADER: EffectShader = EffectShader { label: "turn", source: include_str!("turn.wgsl"), half_source: None };

static NEXT_TURNED_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_id() -> u64 {
    NEXT_TURNED_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq)]
pub struct Placement {
    pub flat: Transform,
    pub depth: [f32; 3],
}

impl Placement {
    pub fn is_flat(&self) -> bool {
        self.depth == [0., 0., 1.]
    }

    pub fn is_finite(&self) -> bool {
        self.flat.is_finite() && self.depth.iter().all(|v| v.is_finite())
    }

    pub fn apply(&self, [x, y]: [f32; 2]) -> Option<[f32; 2]> {
        let (t, [p, q, r]) = (self.flat, self.depth);
        let w = p * x + q * y + r;
        (w > NEAR).then(|| [(t.sx * x + t.kx * y + t.tx) / w, (t.ky * x + t.sy * y + t.ty) / w])
    }

    pub fn area(&self, [left, top, right, bottom]: [f32; 4]) -> Option<Bounds<Pixels>> {
        let corners = [self.apply([left, top])?, self.apply([right, top])?, self.apply([right, bottom])?, self.apply([left, bottom])?];
        let span = |axis: usize| corners.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), p| (low.min(p[axis]), high.max(p[axis])));
        let ((left, right), (top, bottom)) = (span(0), span(1));
        [left, top, right, bottom].iter().all(|edge| edge.abs() < FAR).then(|| rect(left, top, right - left, bottom - top))
    }

    pub fn moved(&self, x: f32, y: f32) -> Self {
        let (t, [p, q, r]) = (self.flat, self.depth);
        Self { flat: Transform::from_row(t.sx + x * p, t.ky + y * p, t.kx + x * q, t.sy + y * q, t.tx + x * r, t.ty + y * r), depth: self.depth }
    }

    pub fn then(&self, [a, b, c, d, x, y]: [f32; 6]) -> Self {
        let (t, [p, q, r]) = (self.flat, self.depth);
        let flat = Transform::from_row(
            a * t.sx + c * t.ky + x * p,
            b * t.sx + d * t.ky + y * p,
            a * t.kx + c * t.sy + x * q,
            b * t.kx + d * t.sy + y * q,
            a * t.tx + c * t.ty + x * r,
            b * t.tx + d * t.ty + y * r,
        );
        Self { flat, depth: self.depth }
    }

    pub fn bits(&self) -> [u32; 9] {
        let (t, [p, q, r]) = (self.flat, self.depth);
        [t.sx, t.kx, t.ky, t.sy, t.tx, t.ty, p, q, r].map(f32::to_bits)
    }

    pub fn on_grid(&self, left: f32, top: f32, scale: f32) -> Self {
        let [p, q, r] = self.depth;
        Self { flat: self.flat.pre_translate(left, top).pre_scale(1. / scale, 1. / scale), depth: [p / scale, q / scale, p * left + q * top + r] }
    }

    pub fn back(&self, zoom: f32, [w, h]: [f32; 2]) -> Option<[[f32; 3]; 3]> {
        let (t, zoom) = (self.flat, f64::from(zoom));
        let [a, b, c, d, x, y] = [t.sx, t.ky, t.kx, t.sy, t.tx, t.ty].map(|v| f64::from(v) * zoom);
        let [p, q, r] = self.depth.map(f64::from);
        let rows = [[d * r - q * y, q * x - c * r, c * y - d * x], [p * y - b * r, a * r - p * x, b * x - a * y], [b * q - p * d, p * c - a * q, a * d - b * c]];
        let whole = a * rows[0][0] + c * rows[1][0] + x * rows[2][0];
        let sides = [f64::from(w), f64::from(h), 1.];
        let back: [[f32; 3]; 3] = std::array::from_fn(|i| rows[i].map(|v| (v / (whole * sides[i])) as f32));
        back.as_flattened().iter().all(|v| v.is_finite()).then_some(back)
    }
}

#[derive(Clone)]
pub struct Turned {
    pub id: u64,
    pub place: Placement,
    pub reach: Bounds<Pixels>,
    pub picture: Rc<EffectImage>,
    pub clips: Vec<(Bounds<Pixels>, [f32; 4])>,
    pub opacity: f32,
}

impl PartialEq for Turned {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.place == other.place && self.clips == other.clips && self.opacity == other.opacity && Rc::ptr_eq(&self.picture, &other.picture)
    }
}

impl Turned {
    pub fn new(id: u64, place: Placement, picture: Rc<EffectImage>, clips: Vec<(Bounds<Pixels>, [f32; 4])>, opacity: f32, clip: Bounds<Pixels>) -> Self {
        let [w, h] = picture.texture.size.map(|side| side as f32);
        Self { id, place, reach: place.area([0., 0., w, h]).unwrap_or(clip), picture, clips, opacity }
    }

    pub fn bounds(&self) -> Bounds<Pixels> {
        self.reach
    }

    pub fn paint(&self, window: &mut Window) {
        let scale = window.scale_factor();
        let Some(area) = area(self.bounds().dilate(px(1. / scale)), scale) else { return };
        let mut params = if self.place.is_flat() {
            let [w, h] = self.picture.texture.size.map(|side| side as f32);
            let Some(back) = self.place.flat.post_scale(scale, scale).invert().map(|t| t.post_scale(1. / w, 1. / h)) else { return };
            vec![back.sx, back.kx, back.tx, self.clips.len() as f32, back.ky, back.sy, back.ty, self.opacity, 0., 0., 0., 0.]
        } else {
            let Some([across, down, depth]) = self.place.back(scale, self.picture.texture.size.map(|side| side as f32)) else { return };
            [(across, self.clips.len() as f32), (down, self.opacity), (depth, 1.)].iter().flat_map(|([x, y, z], last)| [*x, *y, *z, *last]).collect()
        };
        for (clip, radii) in &self.clips {
            params.extend([clip.left(), clip.top(), clip.right(), clip.bottom()].map(|edge| f32::from(edge) * scale));
            params.extend(radii.map(|radius| radius * scale));
        }
        params.resize(12 + 8 * MAX_CLIPS, 0.);
        let bindings = vec![EffectBinding::Uniform(params.into()), EffectBinding::Image(Rc::clone(&self.picture)), EffectBinding::LinearSampler];
        paint_effect(SHADER, "turn_vert", "turn_frag", area, bindings, window);
    }
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::super::{
        blend::capture::{near, quad, shot},
        stage::{loom_clip_pop, loom_clip_push, soft::{loom_turn_begin, loom_turn_clip, loom_turn_depth, loom_turn_end}},
    };

    fn corner(turn: fn() -> bool) {
        quad(0., 0., 60., 0xffffffff);
        assert!(loom_turn_begin());
        loom_clip_push(10., 10., 20., 20.);
        quad(10., 10., 20., 0xff0000ff);
        quad(20., 10., 10., 0x0000ffff);
        loom_clip_pop();
        assert!(turn());
    }

    #[test]
    fn the_whole_picture_turns_and_mirrors_under_the_clip() {
        let quarter = shot("quarter", 60., || corner(|| loom_turn_end(0., 1., -1., 0., 60., 0., 1.)));
        for (x, y, color) in [(45., 25., 0x0000ff), (35., 25., 0xff0000), (45., 15., 0xff0000), (25., 25., 0xffffff), (55., 15., 0xffffff)] {
            near(&quarter, x, y, color, 1).unwrap();
        }
        let mirrored = shot("mirrored", 60., || corner(|| loom_turn_end(-1., 0., 0., 1., 60., 0., 1.)));
        for (x, y, color) in [(35., 15., 0x0000ff), (45., 15., 0xff0000), (35., 25., 0xff0000), (25., 15., 0xffffff)] {
            near(&mirrored, x, y, color, 1).unwrap();
        }
        let clipped = shot("clipped", 60., || {
            loom_clip_push(0., 0., 40., 60.);
            corner(|| loom_turn_end(-1., 0., 0., 1., 60., 0., 1.));
            loom_clip_pop();
        });
        near(&clipped, 35., 15., 0x0000ff, 1).unwrap();
        near(&clipped, 45., 15., 0xff0000, 100).unwrap_err();
    }

    #[test]
    fn a_rounded_clip_around_the_view_cuts_the_picture() {
        let round = || {
            quad(0., 0., 60., 0xffffffff);
            assert!(loom_turn_begin());
            loom_clip_push(0., 0., 60., 60.);
            quad(0., 0., 60., 0xff0000ff);
            loom_clip_pop();
            loom_turn_clip(0., 0., 60., 60., 20., 0., 30., 0.);
            assert!(loom_turn_end(0., 1., -1., 0., 60., 0., 1.));
        };
        let flat = shot("rounded", 60., round);
        for (x, y, color) in [(1., 1., 0xffffff), (59., 1., 0xff0000), (55., 55., 0xffffff), (1., 59., 0xff0000), (7., 7., 0xff0000), (45., 45., 0xff0000)] {
            near(&flat, x, y, color, 1).unwrap();
        }
        let nested = shot("nested", 60., || {
            quad(0., 0., 60., 0xffffffff);
            assert!(loom_turn_begin());
            assert!(loom_turn_begin());
            loom_clip_push(0., 0., 60., 60.);
            quad(0., 0., 60., 0xff0000ff);
            loom_clip_pop();
            loom_turn_clip(0., 0., 60., 60., 20., 0., 0., 0.);
            assert!(loom_turn_end(0., 1., -1., 0., 60., 0., 1.));
            assert!(loom_turn_end(-1., 0., 0., 1., 60., 0., 1.));
        });
        for (x, y, color) in [(59., 1., 0xffffff), (1., 1., 0xff0000), (59., 59., 0xff0000)] {
            near(&nested, x, y, color, 1).unwrap();
        }
    }

    fn trapezoid() -> bool {
        loom_turn_depth(0.02, 0., 1.);
        loom_turn_end(1., 0., 0., 1., 0., 0., 1.)
    }

    fn tilted(turn: fn() -> bool) {
        quad(0., 0., 60., 0xffffffff);
        assert!(loom_turn_begin());
        quad(0., 0., 50., 0xff0000ff);
        quad(25., 0., 25., 0x0000ffff);
        quad(25., 25., 25., 0x0000ffff);
        assert!(turn());
    }

    #[test]
    fn a_picture_with_depth_is_a_trapezoid() {
        let flat = shot("trapezoid", 60., || tilted(trapezoid));
        for (x, y, color) in [(4., 20., 0xff0000), (14., 10., 0xff0000), (20., 6., 0x0000ff), (20., 20., 0x0000ff), (24., 30., 0xffffff), (28., 10., 0xffffff), (4., 44., 0xff0000), (4., 50., 0xffffff)] {
            near(&flat, x, y, color, 1).unwrap();
        }
        let nested = shot("nested trapezoid", 60., || {
            quad(0., 0., 60., 0xffffffff);
            assert!(loom_turn_begin());
            tilted(trapezoid);
            assert!(loom_turn_end(-1., 0., 0., 1., 60., 0., 1.));
        });
        for (x, y) in (0..60).flat_map(|x| (0..60).map(move |y| (x, y))) {
            let color = flat.get_pixel(2 * x, 2 * y).0;
            near(&nested, 59.5 - x as f32, y as f32, u32::from_be_bytes([0, color[0], color[1], color[2]]), 3).unwrap();
        }
    }

    #[test]
    fn a_depth_without_a_picture_is_forgotten() {
        let straight = shot("straight", 60., || {
            loom_turn_depth(0.02, 0., 1.);
            assert!(!loom_turn_end(1., 0., 0., 1., 0., 0., 1.));
            corner(|| loom_turn_end(0.8, 0.6, -0.6, 0.8, 18., -10., 1.));
        });
        near(&straight, 33.2, 16.4, 0x0000ff, 1).unwrap();
    }

    #[test]
    fn what_is_behind_the_eye_is_not_drawn() {
        let wide = shot("wide", 60., || tilted(|| {
            loom_turn_depth(-0.04, 0., 1.);
            loom_turn_end(1., 0., 0., 1., 10., 0., 1.)
        }));
        for (x, color) in [(12., 0xff0000), (58., 0xff0000), (4., 0xffffff)] {
            near(&wide, x, 20., color, 1).unwrap();
        }
        let behind = shot("behind", 60., || tilted(|| {
            loom_turn_depth(-0.04, 0., 1.);
            loom_turn_end(1., 0., 0., 1., -60., -50., 1.)
        }));
        near(&behind, 20., 20., 0xffffff, 1).unwrap();
        let nested = shot("nested behind", 60., || {
            quad(0., 0., 60., 0xffffffff);
            assert!(loom_turn_begin());
            loom_clip_push(0., 0., 60., 60.);
            tilted(|| {
                loom_turn_depth(-0.04, 0., 1.);
                loom_turn_end(1., 0., 0., 1., -60., -50., 1.)
            });
            loom_clip_pop();
            assert!(loom_turn_end(-1., 0., 0., 1., 60., 0., 1.));
        });
        assert!(nested.pixels().all(|pixel| pixel.0 == [255; 4]));
    }

    #[test]
    fn a_nested_picture_follows_its_depth() {
        fn nested(depth: fn() -> bool) {
            quad(0., 0., 60., 0xffffffff);
            assert!(loom_turn_begin());
            tilted(depth);
            assert!(loom_turn_end(-1., 0., 0., 1., 60., 0., 1.));
        }
        let deep = shot("deep", 60., || nested(trapezoid));
        assert_eq!(deep, shot("deep again", 60., || nested(trapezoid)));
        let deeper = shot("deeper", 60., || nested(|| {
            loom_turn_depth(0.03, 0., 1.);
            loom_turn_end(1., 0., 0., 1., 0., 0., 1.)
        }));
        assert_ne!(deep, deeper);
    }

    #[test]
    fn a_slanted_edge_is_smooth() {
        let slanted = shot("slanted", 60., || corner(|| loom_turn_end(0.8, 0.6, -0.6, 0.8, 18., -10., 1.)));
        near(&slanted, 18., 15., 0xff0000, 1).unwrap();
        let mixed = slanted.pixels().filter(|p| p[0] == 255 && (20..235).contains(&p[1])).count();
        assert!(mixed > 20, "{mixed}");
    }
}
