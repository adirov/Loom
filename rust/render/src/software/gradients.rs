use super::{
    Affine, Area, CornerClip, Edges, Error, PaintError, Painter, PictureLayer, Place, Quad, Round,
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
                let shape = if quad.shape.radii == [0.; 4] && !self.rounded_clip {
                    let rect = Edges::frame(quad.shape.frame).device(self.scale, true);
                    if !frame_ok(rect.points(1.)) {
                        return Err(Error::Geometry.into());
                    }
                    RoundedRect {
                        rect,
                        ..RoundedRect::default()
                    }
                } else {
                    self.shape(quad.shape)?
                };
                let part = shape.rect.intersect(clip);
                if !part.positive() {
                    return Ok(());
                }
                let frame = shape.rect.points(1.);
                let (dx, dy) = match gradient.angle.rem_euclid(360.) {
                    0. => (0., -frame.height),
                    90. => (frame.width, 0.),
                    180. => (0., frame.height),
                    270. => (-frame.width, 0.),
                    angle => {
                        let (sin, cos) = f64::from(angle).to_radians().sin_cos();
                        (frame.width * sin, -frame.height * cos)
                    }
                };
                let scale = (dx.abs() + dy.abs()) / (dx * dx + dy * dy);
                let at = |stop: f32| {
                    let t = (f64::from(stop) - 0.5) * scale;
                    [0.5 + dx * t, 0.5 + dy * t]
                };
                draw(
                    image,
                    shape,
                    part,
                    stops,
                    Spread::Axial,
                    at(first.at),
                    at(last.at),
                )?;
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
        let shape = self.shape(picture.shape)?;
        let stops = picture
            .gradient
            .stops
            .slice(self.list.stops)
            .ok_or(Error::Index)?;
        let part = shape.rect.intersect(clip);
        if stops.is_empty() || !part.positive() {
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
        draw(image, shape, part, stops, spread, start, end)
    }
}

fn draw(
    image: &mut PictureLayer,
    shape: RoundedRect,
    part: Edges,
    stops: &[ColorStop],
    spread: Spread,
    start: [f64; 2],
    end: [f64; 2],
) -> Result<(), PaintError> {
    let frame = shape.rect.points(1.);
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
        size: [frame.width, frame.height],
        start,
        end,
        colors: &colors[..stops.len()],
        places: Some(&places[..stops.len()]),
    };
    let [tl, tr, br, bl] = shape.radii;
    let radii = [tl, tr, bl, br];
    let radius = radii.into_iter().fold(0., f64::max);
    let round = Round {
        middle: gradient.size.map(|v| v / 2.),
        size: gradient.size,
        radius,
        corners: radii.map(|r| r == radius),
        unit: 1.,
    };
    let paint = |layer: &mut PictureLayer| {
        layer
            .ink()
            .canvas_mut()
            .draw_gradient(&gradient, &area, &inverse, &round);
    };
    if radii.iter().all(|&r| r == radius || r == 0.) {
        paint(image);
    } else {
        let mut layer = PictureLayer::covering(part.points(1.))?;
        paint(&mut layer);
        for (i, &r) in radii.iter().enumerate() {
            if r > 0. && r != radius && !radii[..i].contains(&r) {
                layer.keep_corners(
                    CornerClip {
                        frame,
                        radius: r,
                        corners: radii.map(|v| v == r),
                    },
                    Affine::IDENTITY,
                )?;
            }
        }
        image.composite(&layer, 1.)?;
    }
    Ok(())
}
