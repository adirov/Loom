use crate::{
    Frame,
    geometry::Affine,
    list::{Error, frame_ok},
    picture::PictureBitmap,
};
use loom_pixels::{Area, Canvas, Ink, Look, Place, Round, round_coverage};
pub use loom_pixels::{Cap, Element, Gradient, Join, Pen, Spread};

#[derive(Clone, Copy)]
pub struct CornerClip {
    pub frame: Frame,
    pub radius: f64,
    pub corners: [bool; 4],
    /// The corners follow the continuous curve.
    pub smooth: bool,
}

impl CornerClip {
    pub fn is_valid(self) -> bool {
        frame_ok(self.frame) && self.radius.is_finite()
    }

    fn round(self, unit: f64) -> Result<Round, Error> {
        self.is_valid()
            .then(|| self.coverage(unit))
            .ok_or(Error::Geometry)
    }

    pub fn coverage(self, unit: f64) -> Round {
        let f = self.frame;
        Round {
            middle: [f.x + f.width / 2., f.y + f.height / 2.],
            size: [f.width, f.height],
            radius: self.radius,
            corners: self.corners,
            unit,
            continuous: self.smooth,
        }
    }
}

#[derive(Clone)]
pub struct PictureLayer(Ink);

impl PictureLayer {
    pub fn covering(frame: Frame) -> Result<Self, Error> {
        if !frame_ok(frame) {
            return Err(Error::Geometry);
        }
        let x = frame.x.floor();
        let y = frame.y.floor();
        let width = (frame.x + frame.width).ceil() - x;
        let height = (frame.y + frame.height).ceil() - y;
        if x.abs() >= 1e9
            || y.abs() >= 1e9
            || !(1. ..=8192.).contains(&width)
            || !(1. ..=8192.).contains(&height)
            || width * height > (16 << 20) as f64
        {
            return Err(Error::Limit);
        }
        Canvas::new(x as i64, y as i64, width as usize, height as usize)
            .map(Self::from_canvas)
            .ok_or(Error::Limit)
    }

    fn from_canvas(canvas: Canvas) -> Self {
        let area = canvas.whole().clone();
        Self(Ink::new(canvas, &area))
    }

    pub fn ink(&mut self) -> &mut Ink {
        &mut self.0
    }

    pub fn bgra(&self) -> &[u8] {
        self.0.canvas().bytes()
    }

    pub fn area(&self) -> &Area {
        self.0.canvas().whole()
    }

    pub fn used(&self) -> &Area {
        self.0.canvas().used()
    }

    pub fn image(&self) -> Option<loom_pixels::Image<'_>> {
        let area = self.area();
        let width = usize::try_from(area.columns.end - area.columns.start).ok()?;
        let height = usize::try_from(area.rows.end - area.rows.start).ok()?;
        loom_pixels::Image::new(self.bgra(), width, height, width.checked_mul(4)?)
    }

    pub fn empty(&self) -> Self {
        Self::from_canvas(self.0.canvas().empty())
    }

    fn covered(&self, bounds: Frame) -> Area {
        let whole = self.area();
        let axis = |first: f64, extent: f64, range: &std::ops::Range<i64>| {
            let lo = (first.floor() as i64).clamp(range.start, range.end);
            if extent <= 0. {
                return lo..lo;
            }
            lo..(((first + extent).ceil() as i64).clamp(lo, range.end))
        };
        Area {
            columns: axis(bounds.x, bounds.width, &whole.columns),
            rows: axis(bounds.y, bounds.height, &whole.rows),
        }
    }

    pub fn draw_image(
        &mut self,
        image: &PictureBitmap,
        frame: Frame,
        transform: Affine,
        nearest: bool,
        tint: Option<u32>,
        clip: Option<CornerClip>,
    ) -> Result<(), Error> {
        let tint = tint.map(|rgba| {
            let [r, g, b, a] = rgba.to_be_bytes().map(|v| f32::from(v) / 255.);
            [b * a, g * a, r * a, a]
        });
        self.draw_tinted(image, frame, transform, nearest, tint, clip)
    }

    pub fn draw_tinted(
        &mut self,
        image: &PictureBitmap,
        frame: Frame,
        transform: Affine,
        nearest: bool,
        tint: Option<[f32; 4]>,
        clip: Option<CornerClip>,
    ) -> Result<(), Error> {
        if clip.is_some_and(|c| !c.is_valid()) {
            return Err(Error::Geometry);
        }
        self.draw_pixels(image.image(), frame, transform, nearest, tint, clip)
    }

    pub fn draw_pixels(
        &mut self,
        image: loom_pixels::Image<'_>,
        frame: Frame,
        transform: Affine,
        nearest: bool,
        tint: Option<[f32; 4]>,
        clip: Option<CornerClip>,
    ) -> Result<(), Error> {
        if !frame_ok(frame) || !transform.is_finite() {
            return Err(Error::Geometry);
        }
        let Some((inverse, unit)) = device_inverse(transform) else {
            return Ok(());
        };
        let area = self.covered(transform.bounds(frame));
        if area.columns.is_empty() || area.rows.is_empty() {
            return Ok(());
        }
        let inside = CornerClip {
            frame,
            radius: 0.,
            corners: [false; 4],
            smooth: false,
        }
        .round(unit)?;
        let clip = clip.map(|c| c.coverage(unit));
        let look = Look {
            image,
            corner: [frame.x, frame.y],
            size: [frame.width, frame.height],
            is_nearest: nearest,
            tint,
        };
        self.0
            .canvas_mut()
            .draw_image(&look, &area, &inverse, &inside, clip.as_ref());
        Ok(())
    }

    pub fn draw_gradient(
        &mut self,
        gradient: &Gradient<'_>,
        clip: CornerClip,
        transform: Affine,
    ) -> Result<(), Error> {
        let f = Frame {
            x: 0.,
            y: 0.,
            width: gradient.size[0],
            height: gradient.size[1],
        };
        if !transform.is_finite() || !frame_ok(f) {
            return Err(Error::Geometry);
        }
        let Some((inverse, unit)) = device_inverse(transform) else {
            return Ok(());
        };
        let area = self.covered(transform.bounds(f));
        self.0
            .canvas_mut()
            .draw_gradient(gradient, &area, &inverse, &clip.round(unit)?);
        Ok(())
    }

    pub fn draw_path(
        &mut self,
        elements: &[Element],
        transform: Affine,
        fill: [f32; 4],
        even_odd: bool,
        stroke: [f32; 4],
        pen: &Pen,
        kept: std::ops::Range<f64>,
        dash: &[f64],
    ) -> Result<(), Error> {
        if !transform.is_finite() {
            return Err(Error::Geometry);
        }
        let t = transform;
        let place = Place {
            a: t.a,
            b: t.b,
            c: t.c,
            d: t.d,
            tx: t.tx,
            ty: t.ty,
        };
        let unit = (t.a * t.d - t.b * t.c).abs().sqrt();
        self.0
            .canvas_mut()
            .fill_path(elements, fill, even_odd, &place, unit);
        self.0
            .canvas_mut()
            .stroke_path(elements, stroke, pen, kept, dash, &place, unit);
        Ok(())
    }

    pub fn keep_corners(&mut self, clip: CornerClip, transform: Affine) -> Result<(), Error> {
        self.keep_corners_with(clip, transform, loom_pixels::EdgeWidth::Fixed)
    }

    pub(crate) fn keep_corners_with(&mut self, clip: CornerClip, transform: Affine, edge: loom_pixels::EdgeWidth) -> Result<(), Error> {
        if !transform.is_finite() || !frame_ok(clip.frame) {
            return Err(Error::Geometry);
        }
        let area = self.area().clone();
        let Some((inverse, unit)) = device_inverse(transform) else {
            *self = self.empty();
            return Ok(());
        };
        let coverage = edge.coverage(&area, &inverse, &clip.round(unit)?, None);
        self.0.canvas_mut().keep(&coverage);
        Ok(())
    }

    pub fn fill_round(
        &mut self,
        outer: CornerClip,
        inner: Option<CornerClip>,
        transform: Affine,
        color: [f32; 4],
    ) -> Result<(), Error> {
        if !transform.is_finite() || !frame_ok(outer.frame) {
            return Err(Error::Geometry);
        }
        let Some((inverse, unit)) = device_inverse(transform) else {
            return Ok(());
        };
        let area = self.covered(transform.bounds(outer.frame));
        let outer = outer.round(unit)?;
        let inner = inner.map(|clip| clip.round(unit)).transpose()?;
        self.0.canvas_mut().fill(
            color,
            &round_coverage(&area, &inverse, &outer, inner.as_ref()),
        );
        Ok(())
    }

    pub fn cross(&mut self, old: &Self, part: f32) -> Result<(), Error> {
        if self.area() != old.area() || !(0. ..=1.).contains(&part) {
            return Err(Error::Geometry);
        }
        self.0.canvas_mut().cross(old.0.canvas(), part);
        Ok(())
    }

    pub fn keep_alpha(&mut self, mask: &Self) -> Result<(), Error> {
        if self.area() != mask.area() {
            return Err(Error::Geometry);
        }
        self.0.canvas_mut().keep_alpha(mask.0.canvas());
        Ok(())
    }

    pub fn composite(&mut self, layer: &Self, opacity: f32) -> Result<(), Error> {
        if !(0. ..=1.).contains(&opacity) {
            return Err(Error::Geometry);
        }
        self.0.canvas_mut().composite(layer.0.canvas(), opacity);
        Ok(())
    }
}

fn device_inverse(t: Affine) -> Option<(Place, f64)> {
    let determinant = t.a * t.d - t.b * t.c;
    if determinant == 0. {
        return None;
    }
    let (a, b, c, d) = (
        t.d / determinant,
        -t.b / determinant,
        -t.c / determinant,
        t.a / determinant,
    );
    Some((
        Place {
            a,
            b,
            c,
            d,
            tx: if determinant.is_subnormal() {
                -(a * t.tx + c * t.ty)
            } else {
                (t.c * t.ty - t.d * t.tx) / determinant
            },
            ty: if determinant.is_subnormal() {
                -(b * t.tx + d * t.ty)
            } else {
                (t.b * t.tx - t.a * t.ty) / determinant
            },
        },
        determinant.abs().sqrt(),
    ))
}
