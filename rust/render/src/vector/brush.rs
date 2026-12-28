use super::{VectorPaint, VectorPicture, affine, path_bounds};
use crate::{
    Frame, TableRange,
    geometry::Affine,
    list::{ColorStop, Error, Gradient},
    runtime::{Rgba, packed},
};

pub(crate) type Shades<'a> = std::collections::BTreeMap<usize, Shade<'a>>;

pub(crate) struct Shade<'a> {
    pub gradient: &'a super::VectorGradient,
    pub place: Affine,
    pub alpha: f64,
    pub tint: Option<Rgba>,
}

pub(super) struct Brush<'a, 's> {
    pub source: &'s VectorPicture<'s>,
    pub transform: Affine,
    pub verbs: &'a [u8],
    pub points: &'a [f32],
    pub tint: Option<Rgba>,
    pub current: Rgba,
    pub stops: &'a mut Vec<ColorStop>,
}

fn rgba(value: u32) -> Rgba {
    value.to_be_bytes().map(|value| f64::from(value) / 255.)
}

impl<'s> Brush<'_, 's> {
    pub fn resolve(
        &mut self,
        paint: VectorPaint,
        alpha: f64,
        path: usize,
        shades: Option<&mut Shades<'s>>,
    ) -> Result<Option<(u32, Option<Gradient>)>, Error> {
        let solid = |ink| Ok(Some((packed(ink, alpha), None)));
        let index = match paint {
            VectorPaint::None => return Ok(None),
            VectorPaint::Current => return solid(self.tint.unwrap_or(self.current)),
            VectorPaint::Color(v) => {
                let original = rgba(v);
                if let Some(mut tint) = self.tint {
                    tint[3] *= original[3];
                    return solid(tint);
                }
                return solid(original);
            }
            VectorPaint::Gradient(index) => index as usize,
        };
        let g = self.source.gradients.get(index).ok_or(Error::Index)?;
        let Some(&(_, last)) = g.stops.last() else {
            return Ok(None);
        };
        let Some(bounds) = path_bounds(self.verbs, self.points, Affine::IDENTITY, true)? else {
            return Ok(None);
        };
        let mut place = affine(self.source, g.transform);
        if !g.is_user_space {
            if bounds.width <= 0. || bounds.height <= 0. {
                return Ok(None);
            }
            place = place.then(Affine {
                a: bounds.width,
                d: bounds.height,
                tx: bounds.x,
                ty: bounds.y,
                ..Affine::IDENTITY
            });
        }
        if let Some(shades) = shades {
            shades.insert(
                path,
                Shade {
                    gradient: g,
                    place: place.then(self.transform),
                    alpha,
                    tint: self.tint,
                },
            );
            return Ok(Some((u32::MAX, None)));
        }
        if let Some(tint) = self.tint {
            if g.stops.iter().any(|&(_, v)| v & 255 != 255) {
                return Err(Error::Effect);
            }
            return solid(tint);
        }
        if g.is_radial || g.spread != 0 {
            return Err(Error::Effect);
        }
        let place = place.then(self.transform);
        let [x1, y1, x2, y2, ..] = g.coordinates;
        let x = f64::from(x2 - x1);
        let y = f64::from(y2 - y1);
        let along = (place.a * x + place.c * y, place.b * x + place.d * y);
        let across = (place.c * x - place.a * y, place.d * x - place.b * y);
        if (along.0 * across.0 + along.1 * across.1).abs()
            > 1e-4 * along.0.hypot(along.1) * across.0.hypot(across.1)
        {
            return Err(Error::Effect);
        }
        let from = place.apply(x1.into(), y1.into());
        let to = place.apply(x2.into(), y2.into());
        let ink = packed(rgba(last), alpha);
        let gradient = linear(
            self.transform.bounds(bounds),
            from,
            to,
            &g.stops,
            alpha,
            self.stops,
        )?;
        Ok(Some((ink, gradient)))
    }
}

fn linear(
    area: Frame,
    from: (f64, f64),
    to: (f64, f64),
    source: &[(f32, u32)],
    alpha: f64,
    stops: &mut Vec<ColorStop>,
) -> Result<Option<Gradient>, Error> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length = dx.hypot(dy);
    if length == 0. {
        return Ok(None);
    }
    if stops.len() + source.len() > 1 << 20 {
        return Err(Error::Limit);
    }
    let (ux, uy) = (dx / length, dy / length);
    let span = ux.abs() * area.width + uy.abs() * area.height;
    let start = (area.x + area.width / 2.) * ux + (area.y + area.height / 2.) * uy - span / 2.;
    let offset = from.0 * ux + from.1 * uy - start;
    let range = TableRange {
        start: stops.len() as u32,
        count: source.len() as u32,
    };
    stops.extend(source.iter().map(|&(at, color)| ColorStop {
        at: ((offset + f64::from(at) * length) / span.max(0.001)) as f32,
        color: packed(rgba(color), alpha),
    }));
    Ok(Some(Gradient {
        angle: (dy.atan2(dx) * 180. / std::f64::consts::PI + 90.) as f32,
        stops: range,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagonal_and_zero_length_gradients() {
        let area = Frame {
            x: 0.,
            y: 0.,
            width: 20.,
            height: 20.,
        };
        let source = [(0., 0xaabbccff), (1., 0x11223380)];
        let mut stops = Vec::new();
        assert!(
            linear(area, (5., 5.), (5., 5.), &source, 1., &mut stops)
                .unwrap()
                .is_none()
        );
        assert!(stops.is_empty());
        let g = linear(area, (5., 5.), (15., 15.), &source, 0.5, &mut stops)
            .unwrap()
            .unwrap();
        assert_eq!(g.angle, 135.);
        assert_eq!(stops[0].at, 0.25);
        assert_eq!(stops[1].at, 0.75);
        assert_eq!(stops[0].color, 0xaabbcc80);
        assert_eq!(stops[1].color, 0x11223340);
    }
}
