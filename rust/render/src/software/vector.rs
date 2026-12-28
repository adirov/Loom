//! `Op::Vector`: the drawing of an inline vector picture. The window plans
//! the picture into a list of clipped, faded groups and paths in the page's
//! points; the list is drawn here by the same painter, cut by the frame of the
//! picture, with the opacity of its layer.

use super::{Edges, PaintError, Painter};
use crate::{
    list::{DisplayList, Error},
    picture_layer::PictureLayer,
    runtime::{DisplayLayer, Op},
    vector::VectorDrawing,
};

impl Painter<'_> {
    pub(super) fn vector(
        &self,
        image: &mut PictureLayer,
        layer: &DisplayLayer,
        op: Op,
        clip: Edges,
    ) -> Result<(), PaintError> {
        let Op::Vector { frame, picture, color, tint } = op else {
            return Err(Error::Resource.into());
        };
        let resources = self.runtime.resources;
        let plan;
        let shades;
        let (list, vector_shades) = if let Some((sources, trust)) = resources.vector_source(layer) {
            let source = sources.get(picture as usize).ok_or(Error::Index)?;
            let stroke = resources
                .layout()
                .map(|layout| layout.vector_stroke(layer.element))
                .unwrap_or_default();
            let area = image.area();
            let bounds = Edges {
                left: area.columns.start as f64,
                top: area.rows.start as f64,
                right: area.columns.end as f64,
                bottom: area.rows.end as f64,
            };
            let mut planned_shades = crate::vector::Shades::in_bounds(bounds, self.scale, self.effects);
            let mut drawing = VectorDrawing::plan(
                source,
                frame,
                color,
                tint,
                trust,
                stroke,
                Some(&mut planned_shades),
            )?;
            drawing.trim_strokes(stroke.trim.unwrap_or([0., 1.]))?;
            plan = drawing;
            shades = planned_shades;
            (plan.list(), Some(&shades))
        } else {
            (resources.vector(layer, frame, picture, color, tint)?, None)
        };
        let part = clip.intersect(Edges::frame(frame).device(self.scale, !self.rounded_clip));
        if !part.positive() || layer.opacity <= 0. {
            return Ok(());
        }
        list.validate()?;
        self.listed(image, list, part, layer.opacity as f32, vector_shades)
    }

    /// A list drawn inside `part` with an opacity of its own.
    fn listed(
        &self,
        image: &mut PictureLayer,
        list: DisplayList<'_>,
        part: Edges,
        opacity: f32,
        shades: Option<&crate::vector::Shades<'_>>,
    ) -> Result<(), PaintError> {
        let nested = Painter {
            list,
            runtime: self.runtime,
            glyphs: self.glyphs,
            pictures: self.pictures,
            shades,
            scale: self.scale,
            fade: self.fade,
            rounded_clip: self.rounded_clip,
            transformed: self.transformed,
            projected: self.projected,
            depth: self.depth,
            effects: self.effects,
            flat_frost: self.flat_frost,
            behind: self.behind,
        };
        if opacity == 1. {
            return nested.draw(image, list.commands, part);
        }
        let mut group = PictureLayer::covering(part.points(1.))?;
        let area = group.area();
        let whole = Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        nested.draw(&mut group, list.commands, whole.intersect(part))?;
        image.composite(&group, opacity)?;
        Ok(())
    }
}

pub fn vector_pixels(
    surface: crate::list::Surface,
    source: &crate::vector::VectorPicture<'_>,
    frame: crate::Frame,
    color: crate::runtime::Rgba,
    tint: Option<crate::runtime::Rgba>,
    trust: crate::list::Trust,
) -> Result<Vec<u8>, PaintError> {
    vector_pixels_stroked(surface, source, frame, color, tint, trust, Default::default())
}

pub fn vector_pixels_stroked(
    surface: crate::list::Surface,
    source: &crate::vector::VectorPicture<'_>,
    frame: crate::Frame,
    color: crate::runtime::Rgba,
    tint: Option<crate::runtime::Rgba>,
    trust: crate::list::Trust,
    stroke: crate::vector::VectorStroke<'_>,
) -> Result<Vec<u8>, PaintError> {
    surface.validate()?;
    let mut shades = crate::vector::Shades::new(surface);
    let mut drawing = VectorDrawing::plan(source, frame, color, tint, trust, stroke, Some(&mut shades))?;
    drawing.trim_strokes(stroke.trim.unwrap_or([0., 1.]))?;
    let runtime = crate::runtime::RuntimeFrame { display: &Default::default(), resources: &() };
    let list = drawing.list();
    let layer = super::render(surface, list, runtime, None, None, None, Some(&shades))?;
    let mut pixels = layer.bgra().to_vec();
    if shades.paths.is_empty() && shades.effects.is_empty() && let Some(path) = list.paths.first()
        && path.color >> 8 != 0 && list.paths.iter().all(|p| p.color >> 8 == path.color >> 8)
    {
        let [r, g, b, _] = path.color.to_be_bytes();
        for pixel in pixels.chunks_exact_mut(4) {
            let alpha = u16::from(pixel[3]);
            pixel[..3].copy_from_slice(&[b, g, r].map(|c| ((u16::from(c) * alpha + 127) / 255) as u8));
        }
    }
    Ok(pixels)
}

impl crate::vector::Shade<'_> {
    pub(super) fn apply(&self, layer: &mut PictureLayer, scale: f64) -> Result<(), PaintError> {
        let inverse = self.place.inverse().ok_or(Error::Geometry)?;
        let g = self.gradient;
        let (places, colors): (Vec<_>, Vec<_>) = g.stops.iter().map(|&(at, ink)| {
            let [r, g, b, a] = ink.to_be_bytes().map(|v| f64::from(v) / 255.);
            let [r, g, b, opacity] = self.tint.unwrap_or([r, g, b, 1.]);
            (f64::from(at), [b, g, r, a * opacity * self.alpha].map(|v| v as f32))
        }).unzip();
        let [x, y, u, v, w, h] = g.coordinates.map(f64::from);
        let (fx, fy, dx, dy, r, dr) = if g.is_radial {
            (v, w, x - v, y - w, h, u - h)
        } else {
            (x, y, u - x, v - y, 0., 0.)
        };
        let length = dx * dx + dy * dy;
        layer.ink().canvas_mut().shade_alpha(&colors, &places, |column, row| {
            let (px, py) = inverse.apply(column / scale, row / scale);
            let (x, y) = (px - fx, py - fy);
            let dot = x * dx + y * dy;
            let t = if g.is_radial {
                radius_parameter(length - dr * dr, dot + r * dr, x * x + y * y - r * r, r, dr)?
            } else if length > 0. {
                dot / length
            } else {
                return Some(1.);
            };
            Some(match g.spread {
                1 => 1. - (t.rem_euclid(2.) - 1.).abs(),
                2 => t - t.floor(),
                _ => t,
            })
        });
        Ok(())
    }
}

fn radius_parameter(a: f64, b: f64, c: f64, r: f64, dr: f64) -> Option<f64> {
    if a == 0. {
        return if b == 0. { Some(1.) } else { Some(c / (2. * b)).filter(|t| r + t * dr >= 0.) };
    }
    let discriminant = b * b - a * c;
    if discriminant < 0. {
        return None;
    }
    let root = discriminant.sqrt().copysign(a);
    [(b + root) / a, (b - root) / a].into_iter().find(|t| r + t * dr >= 0.)
}
