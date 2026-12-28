use crate::numbers::Number;
use crate::pyramid::{Capture, PyramidPlan};
use crate::scene::Scene;
use crate::sdf::{group_clamp, group_image_rect};
use crate::{Point, Rect, Size, swift_max, swift_min};
use std::sync::Arc;

const MAX_SIDE: i64 = 8192;
const MAX_PIXELS: i64 = 16_777_216;

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub root: Arc<Scene>,
    pub pyramid: PyramidPlan,
    pub geometry: Capture,
    pub canvas: [f64; 4],
    pub origin_pixels: [i64; 2],
    pub root_pixels: [i64; 2],
    pub width: i64,
    pub height: i64,
}

fn canvas_pixels(scene: &Scene) -> [i64; 2] {
    let k = scene.scale;
    [
        (scene.canvas.width * k).round() as i64,
        (scene.canvas.height * k).round() as i64,
    ]
}

impl Plan {
    pub fn new(scene: &Scene, pad: f64) -> Option<Self> {
        let k = scene.scale;
        let pyramid = PyramidPlan::new(scene);
        let u = scene.union_frame();
        let m = scene.margin_width + pad;
        let low = |v: f64| (((v - m) * k).floor() as i64 & !1).max(0);
        let (x0, y0) = (low(u.x), low(u.y));
        let root_pixels = canvas_pixels(scene);
        let x1 = root_pixels[0].min((((u.x + u.width + m) * k).ceil()) as i64);
        let y1 = root_pixels[1].min((((u.y + u.height + m) * k).ceil()) as i64);
        let (width, height) = (x1 - x0, y1 - y0);
        if width <= 0
            || height <= 0
            || width > MAX_SIDE
            || height > MAX_SIDE
            || width * height > MAX_PIXELS
        {
            return None;
        }
        let (ox, oy) = (x0 as f64 / k, y0 as f64 / k);
        let mut geometry = pyramid.geometry();
        geometry.origin_points =
            Point::new(geometry.origin_points.x - ox, geometry.origin_points.y - oy);
        let canvas = Size::new(width as f64 / k, height as f64 / k);
        Some(Self {
            root: Arc::new(scene.clone()),
            pyramid,
            geometry,
            canvas: [ox, oy, canvas.width, canvas.height],
            origin_pixels: [x0, y0],
            root_pixels,
            width,
            height,
        })
    }

    pub fn sharing_canvas(
        scene: &Scene,
        canvas: [f64; 4],
        origin_pixels: [i64; 2],
        root_pixels: [i64; 2],
        width: i64,
        height: i64,
    ) -> Self {
        let pyramid = PyramidPlan::new(scene);
        let mut geometry = pyramid.geometry();
        geometry.origin_points = Point::new(
            geometry.origin_points.x - canvas[0],
            geometry.origin_points.y - canvas[1],
        );
        Self {
            root: Arc::new(scene.clone()),
            pyramid,
            geometry,
            canvas,
            origin_pixels,
            root_pixels,
            width,
            height,
        }
    }

    pub fn sharing(&self, scene: &Scene) -> Self {
        Self::sharing_canvas(
            scene,
            self.canvas,
            self.origin_pixels,
            self.root_pixels,
            self.width,
            self.height,
        )
    }

    pub fn local_scene(&self) -> Scene {
        let [x, y, width, height] = self.canvas;
        self.root.offset(x, y, Size::new(width, height))
    }

    pub fn root_rect(&self, r: [f64; 4]) -> [f64; 4] {
        [r[0] + self.canvas[0], r[1] + self.canvas[1], r[2], r[3]]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupLayout {
    pub clamp: f64,
    pub rects: Vec<Rect>,
    pub rect: Rect,
}

fn extreme(values: impl Iterator<Item = f64>, pick: fn(f64, f64) -> f64) -> f64 {
    values.reduce(pick).unwrap_or(0.0)
}

impl GroupLayout {
    pub fn new(boxes: &[Rect], spacing: f64, dark: bool) -> Self {
        let x0 = extreme(boxes.iter().map(|b| b.x), swift_min);
        let y0 = extreme(boxes.iter().map(|b| b.y), swift_min);
        let x1 = extreme(boxes.iter().map(|b| b.x + b.width), swift_max);
        let y1 = extreme(boxes.iter().map(|b| b.y + b.height), swift_max);
        let m = swift_min(x1 - x0, y1 - y0);
        let rects: Vec<Rect> = boxes
            .iter()
            .map(|b| group_image_rect(*b, m, spacing, dark))
            .collect();
        let left = extreme(rects.iter().map(|r| r.x), swift_min);
        let top = extreme(rects.iter().map(|r| r.y), swift_min);
        let right = extreme(rects.iter().map(|r| r.x + r.width), swift_max);
        let bottom = extreme(rects.iter().map(|r| r.y + r.height), swift_max);
        Self {
            clamp: group_clamp(m, spacing, dark),
            rects,
            rect: Rect::new(left, top, right - left, bottom - top),
        }
    }
}

impl Scene {
    pub fn tune_group(&mut self, inner_minimum: f64) {
        if self
            .inputs
            .numbers
            .get(Number::InnerRefractionAmount)
            .is_none()
        {
            return;
        }
        self.inputs.numbers.set(
            Number::InnerRefractionAmount,
            -swift_min(60.0, inner_minimum / 2.0),
        );
        self.inputs.numbers.set(
            Number::InnerRefractionHeight,
            swift_min(20.0, inner_minimum / 4.0),
        );
    }
}
