use super::{
    Affine, Area, BoxShape, Edges, Error, PaintError, Painter, PictureLayer, Place, Quad, Round,
    RoundedRect,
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
                    let (dx, dy) = match gradient.angle.rem_euclid(360.) {
                        0. => (0., -height),
                        90. => (width, 0.),
                        180. => (0., height),
                        270. => (-width, 0.),
                        angle => {
                            let (sin, cos) = f64::from(angle).to_radians().sin_cos();
                            (width * sin, -height * cos)
                        }
                    };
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
            let (y, x) = (f64::from(turns) * std::f64::consts::TAU).sin_cos();
            (Spread::Conic, [x, y])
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
            size,
            start,
            end,
            colors: &colors[..stops.len()],
            places: Some(&places[..stops.len()]),
        };
        let [tl, tr, br, bl] = shape.radii;
        let radii = [tl, tr, bl, br];
        let radius = radii.into_iter().fold(0., f64::max);
        let masked = bounds.needs_contour() || radii.iter().any(|&r| r != radius && r != 0.);
        let round = Round {
            middle: gradient.size.map(|v| v / 2.),
            size: gradient.size,
            radius,
            corners: radii.map(|r| !masked && r == radius),
            continuous: shape.smooth,
            unit: 1.,
        };
        let paint = |layer: &mut PictureLayer| {
            layer
                .ink()
                .canvas_mut()
                .draw_gradient(&gradient, &area, &inverse, &round);
        };
        if masked {
            let mut layer = PictureLayer::covering(part.points(1.))?;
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
            paint(&mut layer);
            layer.keep_alpha(&mask)?;
            image.composite(&layer, 1.)?;
        } else {
            paint(image);
        }
        Ok(())
    }
}
