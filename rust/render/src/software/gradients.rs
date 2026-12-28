use super::{
    Affine, Area, BoxShape, CornerClip, Edges, Error, Frame, PaintError, Painter, PictureLayer,
    Place, Quad, Round, RoundedRect, corners, integral, polygon_coverage, round_coverage,
};
use crate::list::{ColorStop, Gradient, GradientPicture, frame_ok};
use loom_pixels::{Gradient as Ramp, Spread};

impl Painter<'_> {
    pub(super) fn gradient_quad(
        &self,
        image: &mut PictureLayer,
        mut quad: Quad,
        gradient: Gradient,
        clip: Edges,
    ) -> Result<(), PaintError> {
        let stops = gradient.stops.slice(self.list.stops).ok_or(Error::Index)?;
        quad.gradient = None;
        match stops {
            [] => {}
            [stop] => quad.color = stop.color,
            [first, .., last] if first.at >= last.at => quad.color = last.color,
            [first, .., last] => {
                self.fill_gradient(image, quad.shape, clip, stops, |[width, height]| {
                    let [cos, sin] = direction(f64::from(gradient.angle % 360.) / 360.);
                    let (dx, dy) = (width * sin, -height * cos);
                    let scale = (dx.abs() + dy.abs()) / (dx * dx + dy * dy);
                    let at = |stop: f32| {
                        let t = (f64::from(stop) - 0.5) * scale;
                        [0.5 + dx * t, 0.5 + dy * t]
                    };
                    (Spread::Axial, at(first.at), at(last.at))
                })?;
                if quad.border == 0. || quad.border_color & 255 == 0 {
                    return Ok(());
                }
                quad.color = 0;
            }
        }
        self.quad(image, quad, clip)
    }

    pub(super) fn gradient_picture(
        &self,
        image: &mut PictureLayer,
        picture: GradientPicture,
        clip: Edges,
    ) -> Result<(), PaintError> {
        let stops = picture
            .gradient
            .stops
            .slice(self.list.stops)
            .ok_or(Error::Index)?;
        if stops.is_empty() {
            return Ok(());
        }
        let Some(place) = picture.placement(Affine::IDENTITY, 1.) else {
            return Ok(());
        };
        let start = place.center.map(f64::from);
        let (spread, delta) = if picture.radius.is_some() {
            (Spread::Radial, place.radius.map(f64::from))
        } else {
            let turns = picture.gradient.angle / std::f32::consts::TAU;
            (Spread::Conic, direction(f64::from(turns)))
        };
        let end = [start[0] + delta[0], start[1] + delta[1]];
        self.fill_gradient(image, picture.shape, clip, stops, |_| (spread, start, end))
    }

    fn fill_gradient(
        &self,
        image: &mut PictureLayer,
        bounds: BoxShape,
        clip: Edges,
        stops: &[ColorStop],
        axis: impl FnOnce([f64; 2]) -> (Spread, [f64; 2], [f64; 2]),
    ) -> Result<(), PaintError> {
        let shape = if bounds.radii == [0.; 4] && !self.rounded_clip {
            let rect = Edges::frame(bounds.frame).device(self.scale, true);
            if !frame_ok(rect.points(1.)) {
                return Err(Error::Geometry.into());
            }
            RoundedRect {
                rect,
                ..RoundedRect::default()
            }
        } else {
            self.shape(bounds)?
        };
        let part = shape.rect.intersect(clip);
        if !part.positive() {
            return Ok(());
        }
        let frame = shape.rect.points(1.);
        let size = [frame.width, frame.height];
        let (spread, start, end) = axis(size);
        let pixels = if spread == Spread::Axial {
            size
        } else {
            let Some(pixels) = texture_size(bounds.frame) else {
                return Ok(());
            };
            pixels
        };
        let mut colors = [[0.; 4]; 256];
        let mut places = [0.; 256];
        let first = f64::from(stops[0].at);
        let span = f64::from(stops[stops.len() - 1].at) - first;
        let mut previous = 0.;
        for (i, stop) in stops.iter().enumerate() {
            let [r, g, b, a] = stop.color.to_be_bytes().map(|v| f32::from(v) / 255.);
            colors[i] = [b, g, r, a];
            let at = f64::from(stop.at);
            let t = if spread == Spread::Axial {
                (at - first) / span
            } else {
                at
            };
            previous = t.clamp(previous, 1.);
            places[i] = previous;
        }
        let gradient = Ramp {
            spread,
            size: pixels,
            start,
            end,
            colors: &colors[..stops.len()],
            places: Some(&places[..stops.len()]),
        };
        self.paint_gradient(image, bounds, shape, part, &gradient)
    }

    fn paint_gradient(
        &self,
        image: &mut PictureLayer,
        bounds: BoxShape,
        shape: RoundedRect,
        part: Edges,
        gradient: &Ramp<'_>,
    ) -> Result<(), PaintError> {
        let frame = shape.rect.points(1.);
        let size = [frame.width, frame.height];
        let resample = gradient.size != size;
        let fractional = !integral(part);
        let [tl, tr, br, bl] = shape.radii;
        let radii = [tl, tr, bl, br];
        let radius = radii.into_iter().fold(0., f64::max);
        let masked = bounds.needs_contour() || radii.iter().any(|&r| r != radius && r != 0.) || (fractional && radius > 0.);
        let clip = CornerClip {
            frame,
            radius,
            corners: radii.map(|r| r == radius),
            smooth: shape.smooth,
        };
        let area = Area {
            columns: part.left.floor() as i64..part.right.ceil() as i64,
            rows: part.top.floor() as i64..part.bottom.ceil() as i64,
        };
        let inverse = Place {
            a: 1.,
            b: 0.,
            c: 0.,
            d: 1.,
            tx: -frame.x,
            ty: -frame.y,
        };
        let round = Round {
            middle: size.map(|n| n / 2.),
            ..clip.coverage(1.)
        };
        let paint = |layer: &mut PictureLayer| -> Result<(), PaintError> {
            if resample {
                return draw_texture(layer, gradient, &area, shape.rect);
            }
            let round = if fractional || masked {
                let left = area.columns.start as f64 - frame.x;
                let top = area.rows.start as f64 - frame.y;
                let width = (area.columns.end - area.columns.start) as f64;
                let height = (area.rows.end - area.rows.start) as f64;
                Round {
                    middle: [left + width / 2., top + height / 2.],
                    size: [width, height],
                    radius: 0.,
                    corners: [false; 4],
                    continuous: false,
                    unit: 1.,
                }
            } else {
                round
            };
            layer
                .ink()
                .canvas_mut()
                .draw_gradient(gradient, &area, &inverse, &round);
            Ok(())
        };
        if !masked && !fractional && !(resample && radius > 0.) {
            return paint(image);
        }
        let mut layer = PictureLayer::covering(part.points(1.))?;
        paint(&mut layer)?;
        if masked {
            let mut mask = layer.empty();
            self.quad(
                &mut mask,
                Quad {
                    shape: bounds,
                    color: 0xffffffff,
                    ..Quad::default()
                },
                part,
            )?;
            layer.keep_alpha(&mask)?;
        } else {
            let mut coverage = if fractional {
                polygon_coverage(&[corners(part)], false, layer.area())
            } else {
                round_coverage(layer.area(), &inverse, &round, None)
            };
            for run in &mut coverage.runs {
                run.value = (run.value * 255.).round() / 255.;
            }
            layer.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&layer, 1.)?;
        Ok(())
    }
}

fn direction(turns: f64) -> [f64; 2] {
    match turns.rem_euclid(1.) {
        0. => [1., 0.],
        0.25 => [0., 1.],
        0.5 => [-1., 0.],
        0.75 => [0., -1.],
        turn => {
            let (sin, cos) = (turn * std::f64::consts::TAU).sin_cos();
            [cos, sin]
        }
    }
}

fn texture_size(frame: Frame) -> Option<[f64; 2]> {
    let source = Edges::frame(frame).device(1., false);
    if !source.positive() {
        return None;
    }
    let source = source.points(1.);
    let scale = (2048. / source.width.max(source.height))
        .min((1_048_576. / (source.width * source.height)).sqrt())
        .min(1.);
    Some([source.width, source.height].map(|n| (n * scale).floor().max(1.)))
}

fn draw_texture(
    layer: &mut PictureLayer,
    gradient: &Ramp<'_>,
    area: &Area,
    rect: Edges,
) -> Result<(), PaintError> {
    let frame = Frame {
        width: gradient.size[0],
        height: gradient.size[1],
        ..Frame::default()
    };
    let mut texture = PictureLayer::covering(frame)?;
    texture.draw_gradient(
        gradient,
        CornerClip {
            frame,
            radius: 0.,
            corners: [false; 4],
            smooth: false,
        },
        Affine::IDENTITY,
    )?;
    let place = [rect.left, rect.top, rect.right, rect.bottom].map(|v| v as f32);
    let pixels = texture.image().ok_or(Error::Geometry)?;
    layer
        .ink()
        .canvas_mut()
        .draw_bilinear(pixels, area, place, 1.);
    Ok(())
}
