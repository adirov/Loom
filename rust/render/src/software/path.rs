//! `Command::Path`: a filled or stroked outline. The points are in points; the
//! path's own transform and the page scale put them on the pixels, and the
//! canvas fills or strokes them as the window's painter does.

use super::{PaintError, Painter, bgra};
use crate::{
    geometry::{Affine, Edges},
    Frame,
    list::{ColorStop, Error, Quad},
    path::PathStyle,
    picture_layer::{CornerClip, Gradient, PictureLayer, Spread},
};
use loom_pixels::{Cap, Element, Join, Pen, polygon_coverage};

impl Painter<'_> {
    pub(super) fn path(&self, image: &mut PictureLayer, index: usize, clip: Edges) -> Result<(), PaintError> {
        let path = self.list.paths[index];
        let verbs = path.verbs.slice(self.list.verbs).ok_or(Error::Index)?;
        let points = path.coordinates.slice(self.list.coordinates).ok_or(Error::Index)?;
        let elements = elements(verbs, points).ok_or(Error::Index)?;
        let [r, g, b, a] = path.color.to_be_bytes().map(|v| f32::from(v) / 255.);
        let color = [b * a, g * a, r * a, a];
        let mut lengths = Vec::new();
        let (fill, stroke, even_odd, pen) = match path.style {
            PathStyle::Fill { even_odd } => (color, [0.; 4], even_odd, None),
            PathStyle::Stroke { width, miter, cap, join, dash } => {
                lengths = dash.slice(self.list.dashes).ok_or(Error::Index)?.iter().map(|&v| f64::from(v)).collect();
                let pen = Pen {
                    width: f64::from(width),
                    miter_limit: f64::from(miter),
                    cap: [Cap::Butt, Cap::Round, Cap::Square][cap as usize % 3],
                    join: [Join::Miter, Join::Round, Join::Bevel][join as usize % 3],
                };
                ([0.; 4], color, false, Some(pen))
            }
        };
        if !clip.positive() || (a <= 0. && path.gradient.is_none()) {
            return Ok(());
        }
        let pen = pen.unwrap_or(Pen { width: 0., cap: Cap::Butt, join: Join::Miter, miter_limit: 4. });
        let zoom = self.scale * self.moved.magnitude();
        let device = path.transform.then(self.moved).then(Affine { a: self.scale, d: self.scale, ..Affine::IDENTITY });
        if !device.is_finite() {
            return Err(Error::Geometry.into());
        }
        let bounds = if path.gradient.is_some() {
            crate::extent::path_bounds(verbs, points, device, true)?
                .map(|b| [b.x, b.y, b.x + b.width, b.y + b.height])
        } else {
            control_bounds(&elements, device)
        };
        let Some(bounds) = bounds else {
            return Ok(());
        };
        let is_fill = matches!(path.style, PathStyle::Fill { .. });
        let half = if is_fill { 0. } else { pen.width / 2. * pen.miter_limit.max(1.5) };
        let pad_x = half * device.a.hypot(device.c) + 1.;
        let pad_y = half * device.b.hypot(device.d) + 1.;
        let image_area = image.area();
        let whole = Edges {
            left: image_area.columns.start as f64,
            top: image_area.rows.start as f64,
            right: image_area.columns.end as f64,
            bottom: image_area.rows.end as f64,
        };
        let limit = clip.intersect(whole);
        let region = Edges {
            left: (bounds[0] - pad_x).floor(),
            top: (bounds[1] - pad_y).floor(),
            right: (bounds[2] + pad_x).ceil(),
            bottom: (bounds[3] + pad_y).ceil(),
        }
        .intersect(Edges {
            left: limit.left.floor(),
            top: limit.top.floor(),
            right: limit.right.ceil(),
            bottom: limit.bottom.ceil(),
        })
        .intersect(whole);
        if !region.positive() {
            return Ok(());
        }
        let mut layer = PictureLayer::covering(region.points(1.))?;
        match path.gradient {
            None => layer.draw_path(&elements, device, fill, even_odd, stroke, &pen, 0.0..1.0, &lengths)?,
            Some(gradient) => {
                // The shape is drawn opaque to say where the colours show.
                let white = [1.; 4];
                let (fill, stroke) = if is_fill { (white, [0.; 4]) } else { ([0.; 4], white) };
                layer.draw_path(&elements, device, fill, even_odd, stroke, &pen, 0.0..1.0, &lengths)?;
                let stops = gradient.stops.slice(self.list.stops).ok_or(Error::Index)?;
                let stroke_half = if is_fill { 0. } else { pen.width * zoom / 2. };
                let Some(mut shown) =
                    self.gradient(&layer, bounds, gradient.angle, stops, stroke_half)?
                else {
                    return Ok(());
                };
                shown.keep_alpha(&layer)?;
                layer = shown;
            }
        }
        if let Some(shade) = self.shades.and_then(|shades| shades.paths.get(&index)) {
            shade.apply(&mut layer, self.scale)?;
        }
        let area = layer.area().clone();
        let whole = Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        if clip.intersect(whole) != whole {
            let coverage = polygon_coverage(&[super::corners(clip.intersect(whole))], false, layer.area());
            layer.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&layer, 1.)?;
        Ok(())
    }
}

impl Painter<'_> {
    /// A box whose corners are wider than half its sides, as the window draws
    /// it: the outline of the box with the radii as they are, the arcs as
    /// Bezier curves, filled, and the border as a stroke along the outline
    /// moved in by half of it. The radii are not cut to fit the sides.
    pub(super) fn contoured(&self, image: &mut PictureLayer, quad: Quad, clip: Edges) -> Result<(), PaintError> {
        if !clip.positive() {
            return Ok(());
        }
        let device = Affine { a: self.scale, d: self.scale, ..Affine::IDENTITY };
        let outline = |inset: f64| {
            let frame = quad.shape.frame;
            let inner = Frame {
                x: frame.x + inset,
                y: frame.y + inset,
                width: frame.width - 2. * inset,
                height: frame.height - 2. * inset,
            };
            let mut out = crate::stroke::Stroke::default();
            let radii = quad.shape.radii.map(|r| (f64::from(r) - inset).max(0.));
            crate::border::contour(&mut out, inner, radii, 0.5522847498);
            elements(&out.verbs, &out.points).ok_or(Error::Index)
        };
        let mut layer = image.empty();
        let none = [0.; 4];
        let pen = Pen { width: 0., cap: Cap::Butt, join: Join::Miter, miter_limit: 4. };
        if quad.color & 255 != 0 {
            layer.draw_path(&outline(0.)?, device, bgra(quad.color), false, none, &pen, 0.0..1., &[])?;
        }
        if quad.border > 0. && quad.border_color & 255 != 0 {
            let border = f64::from(quad.border);
            let pen = Pen { width: border, ..pen };
            layer.draw_path(&outline(border / 2.)?, device, none, false, bgra(quad.border_color), &pen, 0.0..1., &[])?;
        }
        let area = layer.area().clone();
        let whole = Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        if clip.intersect(whole) != whole {
            let coverage = polygon_coverage(&[super::corners(clip.intersect(whole))], false, layer.area());
            layer.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&layer, 1.)?;
        Ok(())
    }

    /// The colours of a linear gradient over the bounds of the placed path, as the
    /// window lays them: the axis turns by the angle and is as long as the box
    /// projects on it. `None` when nothing shows.
    fn gradient(
        &self,
        target: &PictureLayer,
        bounds: [f64; 4],
        angle: f32,
        stops: &[ColorStop],
        stroke_half: f64,
    ) -> Result<Option<PictureLayer>, PaintError> {
        let (Some(first), Some(last)) = (stops.first(), stops.last()) else { return Ok(None) };
        let [left, top, right, bottom] = [
            bounds[0] - stroke_half,
            bounds[1] - stroke_half,
            bounds[2] + stroke_half,
            bounds[3] + stroke_half,
        ];
        let (width, height) = (right - left, bottom - top);
        let bgra = |color: u32| {
            let [r, g, b, a] = color.to_be_bytes().map(|v| f32::from(v) / 255.);
            [b, g, r, a]
        };
        let (sin, cos) = f64::from(angle).to_radians().sin_cos();
        let length = (width * sin).abs() + (height * cos).abs();
        let span = f64::from(last.at) - f64::from(first.at);
        let mut layer = target.empty();
        // Without a span or a length the window paints the last colour.
        let flat = !(span > 0. && length > 0.);
        let colors: Vec<[f32; 4]> = if flat { vec![bgra(last.color)] } else { stops.iter().map(|s| bgra(s.color)).collect() };
        let places: Vec<f64> = stops.iter().map(|s| (f64::from(s.at) - f64::from(first.at)) / span).collect();
        // A whole-pixel box around the path, so the gradient adds no soft edge of its own.
        let area = target.area();
        let (l, t) = (area.columns.start as f64, area.rows.start as f64);
        let (w, h) = (
            (area.columns.end - area.columns.start) as f64,
            (area.rows.end - area.rows.start) as f64,
        );
        let at = |v: f64| [(left + right) / 2. + sin * (v - 0.5) * length, (top + bottom) / 2. - cos * (v - 0.5) * length];
        let (start, end) = if flat { ([l, t], [l + 1., t]) } else { (at(f64::from(first.at)), at(f64::from(last.at))) };
        let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
        let q = dx * dx * w * w + dy * dy * h * h;
        let k = if q > 0. { (dx * dx + dy * dy) / q } else { 1. };
        let gradient = Gradient {
            spread: Spread::Axial,
            size: [w, h],
            start: [(start[0] - l) / w, (start[1] - t) / h],
            end: [(start[0] - l) / w + k * dx * w, (start[1] - t) / h + k * dy * h],
            colors: &colors,
            places: (!flat).then_some(&places[..]),
        };
        let frame = CornerClip { frame: Frame { x: 0., y: 0., width: w, height: h }, radius: 0., corners: [false; 4], smooth: false };
        let place = Affine { tx: l, ty: t, ..Affine::IDENTITY };
        layer.draw_gradient(&gradient, frame, place)?;
        Ok(Some(layer))
    }
}

fn control_bounds(elements: &[Element], device: Affine) -> Option<[f64; 4]> {
    let mut bounds = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for element in elements {
        let points: &[[f64; 2]] = match element {
            Element::Move(p) | Element::Line(p) => std::slice::from_ref(p),
            Element::Curve(a, b, c) => &[*a, *b, *c],
            Element::Close => &[],
        };
        for &[x, y] in points {
            let (x, y) = device.apply(x, y);
            bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
        }
    }
    (bounds[0] <= bounds[2] && bounds[1] <= bounds[3]).then_some(bounds)
}

fn elements(verbs: &[u8], points: &[f32]) -> Option<Vec<Element>> {
    let mut at = points.iter().map(|&p| f64::from(p));
    let mut next = || Some([at.next()?, at.next()?]);
    let mut out = Vec::with_capacity(verbs.len());
    let mut here = [0.; 2];
    let mut start = here;
    for verb in verbs {
        out.push(match verb {
            0 => {
                here = next()?;
                start = here;
                Element::Move(here)
            }
            1 => {
                here = next()?;
                Element::Line(here)
            }
            2 => {
                let (c, p) = (next()?, next()?);
                let third = |a: f64, b: f64| a + (b - a) * 2. / 3.;
                let one = [third(here[0], c[0]), third(here[1], c[1])];
                let two = [third(p[0], c[0]), third(p[1], c[1])];
                here = p;
                Element::Curve(one, two, p)
            }
            3 => {
                let (one, two, p) = (next()?, next()?, next()?);
                here = p;
                Element::Curve(one, two, p)
            }
            4 => {
                here = start;
                Element::Close
            }
            _ => return None,
        });
    }
    Some(out)
}
