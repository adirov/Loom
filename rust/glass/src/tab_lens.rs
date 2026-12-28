use crate::displacement::Displacement;
use crate::numbers::Number;
use crate::rect_ops;
use crate::scene::Scene;
use crate::{Rect, Size, control_scenes, swift_max, swift_min};
use std::f64::consts::{FRAC_PI_2, PI};

const LIFT: f64 = 16.0;

const RESTING: [(Number, f64); 19] = [
    (Number::BleedDistance0, 0.0),
    (Number::BlurDistance0, 0.0),
    (Number::FaceOpacity, 0.0),
    (Number::InnerRefractionAmount, 0.0),
    (Number::InnerRefractionHeight, 0.0),
    (Number::KeyFillHighlightAmount, 0.4),
    (Number::KeyFillHighlightEffectOffset, 0.0),
    (Number::KeyFillHighlightHeight, 0.0),
    (Number::KeyFillHighlightSpread, 5.0 * PI / 12.0),
    (Number::KeyFillHighlightSpreadSdr, 5.0 * PI / 12.0),
    (Number::MaxHeadroom, 1.2),
    (Number::RefractionDistance0, 0.0),
    (Number::RingShadowBlurRadius, 1.0),
    (Number::RingShadowMask, 1.0),
    (Number::RingShadowOffset, 0.0),
    (Number::RingShadowOpacity, 0.0),
    (Number::RingShadowStrokeWidth, 0.0),
    (Number::ShadowAmount, 0.0),
    (Number::ShadowRadius, 0.0),
];

fn clamp01(x: f64) -> f64 {
    swift_min(1.0, swift_max(0.0, x))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabLens {
    pub rect: Rect,
    pub size: Size,
    pub full_height: f64,
    pub optics: f64,
    pub progress: f64,
}

impl TabLens {
    pub const LIFT: f64 = LIFT;

    pub fn new(rect: Rect, size: Size, optics: f64, progress: f64) -> Self {
        let (optics, progress) = (clamp01(optics), clamp01(progress));
        Self {
            rect,
            size,
            full_height: size.height + LIFT * (1.0 - progress),
            optics,
            progress,
        }
    }

    pub fn icon_opacity(&self) -> f64 {
        swift_min(1.0, 4.0 * self.optics)
    }

    pub fn magnification(&self) -> f64 {
        1.0 + 0.16 * self.progress
    }

    pub fn inner_shadow(&self) -> (f64, f64, f64) {
        (7.0 * self.optics, 3.0 * self.optics, 0.06 * self.optics)
    }

    pub fn whole_pixels(rect: Rect, scale: f64) -> [i64; 4] {
        let first = |v: f64| (v * scale - 0.5 - 1e-6).ceil() as i64;
        [
            first(rect_ops::min_x(rect)),
            first(rect_ops::min_y(rect)),
            first(rect_ops::max_x(rect)),
            first(rect_ops::max_y(rect)),
        ]
    }

    pub fn missed_edges(
        &self,
        scale: f64,
        origin: [i64; 2],
        size: [i64; 2],
    ) -> impl Iterator<Item = [i64; 4]> {
        let p = Self::whole_pixels(self.rect, scale);
        let (x0, y0, x1, y1) = (
            p[0] - origin[0],
            p[1] - origin[1],
            p[2] - origin[0],
            p[3] - origin[1],
        );
        let (left, top, right, bottom) = (
            (x0 - 1).max(0),
            (y0 - 1).max(0),
            size[0].min(x1 + 1),
            size[1].min(y1 + 1),
        );
        [
            [left, top, x0 - left, bottom - top],
            [x1, top, right - x1, bottom - top],
            [left, top, right - left, y0 - top],
            [left, y1, right - left, bottom - y1],
        ]
        .into_iter()
        .filter(move |e| {
            e[0] >= 0
                && e[1] >= 0
                && e[2] > 0
                && e[3] > 0
                && e[0] + e[2] <= size[0]
                && e[1] + e[3] <= size[1]
        })
    }

    fn mix(&self, from: f64, to: f64) -> f64 {
        from + (to - from) * self.optics
    }

    fn shape(&self, canvas: Size, scale: f64) -> Option<Scene> {
        if !(self.size.width > 0.0 && self.size.height > 0.0) {
            return None;
        }
        let frame = Rect::new(self.rect.x, self.rect.y, self.size.width, self.size.height);
        let mut s = control_scenes::lens(frame, canvas, scale)?;
        s.shape_transform = Some(crate::ShapeTransform {
            origin: crate::Point::new(rect_ops::min_x(self.rect), rect_ops::min_y(self.rect)),
            scale: Size::new(
                rect_ops::width(self.rect) / self.size.width,
                rect_ops::height(self.rect) / self.size.height,
            ),
        });
        s.render_options.pyramid_covers_stretch = true;
        Some(s)
    }

    pub fn scene(&self, canvas: Size, scale: f64) -> Option<Scene> {
        let mut s = self.shape(canvas, scale)?;
        let h = self.full_height;
        let r = h / 2.0;
        let numbers = &mut s.inputs.numbers;
        numbers.set(Number::InnerRefractionAmount, -0.15 * h);
        numbers.set(Number::InnerRefractionHeight, 0.10 * h);
        numbers.set(Number::ShadowAmount, 0.25 * h);
        numbers.set(
            Number::KeyFillHighlightEffectOffset,
            -2.0 / swift_max(2.0, scale),
        );
        for (number, start) in RESTING {
            let end = numbers.get(number).unwrap_or(start);
            numbers.set(number, self.mix(start, end));
        }
        if let Some(fill) = s.inputs.colors.shadow.as_mut() {
            fill.a *= self.optics;
        }
        s.inputs.shadow_offset = Some(crate::Point::new(0.0, self.mix(8.0, 7.0)));
        if let Some(rim) = s.rim.as_mut() {
            rim.diffuse_amount_scale *= self.optics;
            rim.diffuse_height_scale *= self.optics;
            rim.diffuse_spread_scale *= self.optics;
            rim.key_color.a *= self.optics;
            rim.fill_color.a *= self.optics;
            rim.opacity *= self.optics;
        }
        if let Some(f) = s.foreground.as_mut() {
            f.refraction_height = swift_max(1e-3, self.mix(16.0, 0.0));
            f.refraction_offset = self.mix(-3.3, 0.0);
            f.aberration_amount = self.mix(0.0, h / 19.0);
            f.aberration_height = swift_max(1e-3, self.mix(6.6, 0.0));
            f.aberration_offset = self.mix(0.0, r / 0.9);
            f.aberration_angle = self.mix(FRAC_PI_2, f.aberration_angle);
            f.edge_start = self.mix(0.0, -0.4 * r);
            f.edge_opacity_end = self.mix(1.0, 0.0);
        }
        Some(s)
    }

    #[inline(never)]
    fn displacement(
        &self,
        amount: f64,
        height: f64,
        ovalization: f64,
        canvas: Size,
        scale: f64,
    ) -> Option<Displacement> {
        if height.partial_cmp(&0.0).is_none_or(|order| order.is_le()) {
            return None;
        }
        let mut s = self.shape(canvas, scale)?;
        s.elements[0].gradient_ovalization = ovalization;
        Some(Displacement::new(
            s,
            self.rect,
            height,
            (amount * scale) as f32,
            1.0,
        ))
    }

    pub fn backdrop(&self, canvas: Size, scale: f64) -> Option<Displacement> {
        if self
            .progress
            .partial_cmp(&0.0)
            .is_none_or(|order| order.is_le())
        {
            return None;
        }
        let mut step = self.displacement(
            9.0 * self.progress,
            self.full_height * 36.0 / 70.0,
            0.5,
            canvas,
            scale,
        )?;
        step.inside = true;
        Some(step)
    }

    pub fn icons(&self, canvas: Size, scale: f64) -> Vec<Displacement> {
        if self
            .optics
            .partial_cmp(&0.0)
            .is_none_or(|order| order.is_le())
        {
            return Vec::new();
        }
        let r = self.full_height / 2.0;
        [
            (-17.5 * self.optics, 11.2, 0.5),
            (-0.4 * r * self.optics, 0.32 * r * self.optics, 0.0),
        ]
        .into_iter()
        .filter_map(|(amount, height, oval)| self.displacement(amount, height, oval, canvas, scale))
        .collect()
    }
}
