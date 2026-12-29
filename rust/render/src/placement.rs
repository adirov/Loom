#[path = "checkmark.rs"]
mod checkmark;
use crate::{
    Frame,
    geometry::Affine,
    list::{BoxShape, ColorStop, Command, DisplayList, Error, Gradient, Layer, Picture, Quad, frame_ok},
    runtime::Size,
};
pub use checkmark::checkbox_size;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Placement {
    #[default]
    Fit,
    Fill,
    Stretch,
    Center,
    Slice([f64; 4]),
    Viewport(Frame),
}

impl Placement {
    pub fn parse(mode: &str) -> Option<Self> {
        match mode {
            "fit" | "aspect" => Some(Self::Fit),
            "fill" | "aspectFill" => Some(Self::Fill),
            "stretch" | "resize" => Some(Self::Stretch),
            "center" => Some(Self::Center),
            _ => {
                let mut v = [0.; 4];
                if let Some(args) = mode.strip_prefix("viewport") {
                    let mut fields = args
                        .split(|c: char| c.is_whitespace() || c == ',')
                        .filter(|f| !f.is_empty());
                    for dst in &mut v {
                        *dst = fields.next()?.parse::<f64>().ok()?
                    }
                    let [x, y, width, height] = v;
                    if fields.next().is_some()
                        || !v.iter().all(|n| n.is_finite())
                        || width <= 0.
                        || height <= 0.
                    {
                        return None;
                    }
                    return Some(Self::Viewport(Frame {
                        x,
                        y,
                        width,
                        height,
                    }));
                }
                let args = mode
                    .strip_prefix("slice")
                    .or_else(|| mode.strip_prefix("nine"))?;
                let mut count = 0;
                for value in args.split([' ', ',']).filter_map(|s| s.parse::<f64>().ok()) {
                    if count == 4 {
                        return Some(Self::Slice([0.; 4]));
                    }
                    v[count] = value.max(0.);
                    count += 1;
                }
                Some(Self::Slice(match count {
                    1 => [v[0]; 4],
                    2 => [v[0], v[1], v[0], v[1]],
                    4 => v,
                    _ => [0.; 4],
                }))
            }
        }
    }

    pub fn clips(self) -> bool {
        matches!(self, Self::Fill | Self::Center)
    }

    pub fn parts(
        self,
        source: Size,
        frame: Frame,
        place: Affine,
        scale: f64,
        viewport: Option<Affine>,
        mut visit: impl FnMut(Frame, Frame),
    ) -> Result<(), Error> {
        if !frame_ok(frame)
            || !place.is_finite()
            || !source.width.is_finite()
            || !source.height.is_finite()
            || !scale.is_finite()
            || scale <= 0.
        {
            return Err(Error::Geometry);
        }
        if let Self::Viewport(attached) = self {
            let mut image = frame;
            if let Some(scroll) = viewport.and_then(Affine::inverse) {
                let area = place.then(scroll).bounds(frame);
                if area.width > 0. && area.height > 0. {
                    let x = frame.width / area.width;
                    let y = frame.height / area.height;
                    image = Frame {
                        x: frame.x - (area.x - attached.x) * x,
                        y: frame.y - (area.y - attached.y) * y,
                        width: attached.width * x,
                        height: attached.height * y,
                    };
                }
            }
            if !frame_ok(image) {
                return Err(Error::Geometry);
            }
            visit(frame, image);
            return Ok(());
        }
        let Size {
            width: w,
            height: h,
        } = source;
        if w <= 0. || h <= 0. || self == Self::Stretch {
            visit(frame, frame);
            return Ok(());
        }
        let Self::Slice([top, left, bottom, right]) = self else {
            let x = frame.width / w;
            let y = frame.height / h;
            let ratio = match self {
                Self::Fit => x.min(y),
                Self::Center => 1.,
                _ => x.max(y),
            };
            let (width, height) = (w * ratio, h * ratio);
            let image = Frame {
                x: frame.x + frame.width / 2. - width / 2.,
                y: frame.y + frame.height / 2. - height / 2.,
                width,
                height,
            };
            if !frame_ok(image) {
                return Err(Error::Geometry);
            }
            visit(frame, image);
            return Ok(());
        };
        if [top, left, bottom, right]
            .iter()
            .any(|v| v.is_nan() || *v < 0.)
        {
            return Err(Error::Geometry);
        }
        let left = left.min(w);
        let right = right.min(w - left);
        let top = top.min(h);
        let bottom = bottom.min(h - top);
        let sx = [0., left, w - right, w];
        let sy = [0., top, h - bottom, h];
        let x = frame.x;
        let y = frame.y;
        let far_x = x + frame.width;
        let far_y = y + frame.height;
        let near = place.snapped(x + left, y + top, scale);
        let far = place.snapped(far_x - right, far_y - bottom, scale);
        let dx = [
            x,
            if left > 0. { x.max(near.0) } else { x },
            if right > 0. { far_x.min(far.0) } else { far_x },
            far_x,
        ];
        let dy = [
            y,
            if top > 0. { y.max(near.1) } else { y },
            if bottom > 0. { far_y.min(far.1) } else { far_y },
            far_y,
        ];
        for row in 0..3 {
            for col in 0..3 {
                let (sw, sh) = (sx[col + 1] - sx[col], sy[row + 1] - sy[row]);
                let (width, height) = (dx[col + 1] - dx[col], dy[row + 1] - dy[row]);
                if sw <= 0. || sh <= 0. || width <= 0. || height <= 0. {
                    continue;
                }
                let (kx, ky) = (width / sw, height / sh);
                let target = Frame {
                    x: dx[col],
                    y: dy[row],
                    width,
                    height,
                };
                let image = Frame {
                    x: dx[col] - sx[col] * kx,
                    y: dy[row] - sy[row] * ky,
                    width: w * kx,
                    height: h * ky,
                };
                if !frame_ok(target) || !frame_ok(image) {
                    return Err(Error::Geometry);
                }
                visit(target, image);
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct ImageDrawing {
    pictures: Vec<Picture>,
    placeholder: Option<Box<(Quad, [ColorStop; 2])>>,
    attached: Vec<(usize, Frame)>,
    commands: Vec<Command>,
    layers: Vec<Layer>,
    sampling: crate::sampling::Sampling,
}

impl ImageDrawing {
    pub fn prepare(
        &mut self,
        bitmap: Picture,
        mode: Placement,
        source: Size,
        place: Affine,
        scale: f64,
        viewport: Option<Affine>,
    ) -> Result<(), Error> {
        self.clear();
        self.append(bitmap, mode, source, place, scale, viewport)
    }

    pub(crate) fn prepare_region(&mut self, handle: u32, size: Size, part: Frame, frame: Frame) -> Result<(), Error> {
        self.clear();
        if !frame_ok(part) || part.width <= 0. || part.height <= 0. || part.x < 0. || part.y < 0.
            || part.x + part.width > size.width || part.y + part.height > size.height
        {
            return Ok(());
        }
        let (x, y) = (frame.width / part.width, frame.height / part.height);
        let image = Frame { x: frame.x - part.x * x, y: frame.y - part.y * y, width: size.width * x, height: size.height * y };
        if !frame_ok(image) { return Ok(()); }
        self.sampling = crate::sampling::Sampling::Nearest;
        self.pictures.push(Picture { handle, time: 0., shape: BoxShape { frame, ..Default::default() }, image, tint: None, opacity: 1., grows: 0. });
        self.commands.push(Command::Picture(0));
        self.list().validate()
    }

    pub(crate) fn set_time(&mut self, handle: u32, time: f64) -> bool {
        let mut found = false;
        for picture in &mut self.pictures {
            if picture.handle == handle {
                picture.time = time;
                found = true;
            }
        }
        found
    }

    pub(crate) fn prepare_gradient(&mut self, mut shape: BoxShape, [top, bottom]: [u32; 2]) -> Result<(), Error> {
        self.clear();
        if shape.radii == [0.; 4] && (shape.frame.width - shape.frame.height).abs() < 1. {
            shape.radii = [(shape.frame.width / 2.) as f32; 4];
        }
        let gradient = Gradient { angle: 180., stops: crate::TableRange { start: 0, count: 2 } };
        self.placeholder = Some(Box::new((
            Quad { shape, gradient: Some(gradient), ..Default::default() },
            [ColorStop { at: 0., color: top }, ColorStop { at: 1., color: bottom }],
        )));
        self.commands.push(Command::Quad(0));
        self.list().validate()
    }

    pub(crate) fn clear(&mut self) {
        self.placeholder = None;
        self.pictures.clear();
        self.attached.clear();
        self.commands.clear();
        self.layers.clear();
        self.sampling = Default::default();
    }

    pub(crate) fn crossfade(
        &mut self,
        progress: f32,
        mut paint: impl FnMut(&mut Self, bool) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.clear();
        if progress < 1. {
            paint(self, true)?;
        }
        let before = self.commands.len() as u32;
        if progress > 0. {
            paint(self, false)?;
        }
        if progress > 0. && progress < 1. && !self.commands.is_empty() {
            self.commands.insert(
                0,
                Command::Group {
                    layer: self.layers.len() as u32,
                    children: self.commands.len() as u32,
                },
            );
            self.layers.push(Layer::CrossFade { before, progress });
        }
        self.list().validate()
    }

    pub(crate) fn append(
        &mut self,
        bitmap: Picture,
        mode: Placement,
        source: Size,
        place: Affine,
        scale: f64,
        viewport: Option<Affine>,
    ) -> Result<(), Error> {
        let start = self.commands.len();
        let shape = bitmap.shape;
        let sliced = matches!(mode, Placement::Slice(_)) && source.width > 0.;
        mode.parts(
            source,
            shape.frame,
            place,
            scale,
            viewport,
            |target, image| {
                let shape = if sliced {
                    BoxShape {
                        frame: target,
                        ..Default::default()
                    }
                } else {
                    shape
                };
                if let Placement::Viewport(area) = mode {
                    self.attached.push((self.pictures.len(), area));
                }
                self.commands
                    .push(Command::Picture(self.pictures.len() as u32));
                self.pictures.push(Picture {
                    shape,
                    image,
                    ..bitmap
                });
            },
        )?;
        if sliced && self.commands.len() > start {
            self.commands.insert(
                start,
                Command::Group {
                    layer: self.layers.len() as u32,
                    children: (self.commands.len() - start) as u32,
                },
            );
            self.layers.push(if shape.radii == [0.; 4] {
                Layer::Clip(shape.frame)
            } else {
                Layer::RoundedClip(shape)
            });
        }
        self.list().validate()
    }

    pub(crate) fn sample(&mut self, sampling: crate::sampling::Sampling, mode: Placement) {
        if !matches!(mode, Placement::Slice(_)) {
            self.sampling = sampling;
        }
    }

    pub fn list(&self) -> DisplayList<'_> {
        DisplayList {
            commands: &self.commands,
            pictures: &self.pictures,
            quads: self.placeholder.as_deref().map_or(&[], |(quad, _)| std::slice::from_ref(quad)),
            stops: self.placeholder.as_deref().map_or(&[], |(_, stops)| stops.as_slice()),
            sampling: self.sampling,
            attached: &self.attached,
            layers: &self.layers,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_portraits_round_only_square_frames_without_explicit_corners() {
        let mut drawing = ImageDrawing::default();
        let colors = [0x82b1ffff, 0x665fffff];
        for (height, radius, expected) in [(24., 0., 12.), (25., 0., 0.), (24., 3., 3.)] {
            let frame = Frame { x: 2., y: 5., width: 24., height };
            let shape = BoxShape { frame, radii: [radius; 4], smooth: true };
            drawing.prepare_gradient(shape, colors).unwrap();
            let list = drawing.list();
            assert_eq!(list.quads[0].shape.radii, [expected; 4]);
            assert_eq!(list.quads[0].gradient.unwrap().angle, 180.);
            assert_eq!([list.stops[0].color, list.stops[1].color], colors);
            assert!(list.pictures.is_empty());
        }
        drawing.clear();
        assert!(drawing.list().quads.is_empty());
        assert!(drawing.list().stops.is_empty());
    }

    #[test]
    fn attachments_refer_to_a_picture_with_a_finite_positive_viewport() {
        let mut drawing = ImageDrawing::default();
        let area = Frame { x: 0., y: 0., width: 32., height: 32. };
        let draw = |drawing: &mut ImageDrawing, width| drawing.prepare(
            Picture {
                handle: 1,
                time: 0.,
                shape: BoxShape { frame: Frame { width, ..area }, ..Default::default() },
                image: area,
                tint: None,
                opacity: 1.,
                grows: 0.,
            },
            Placement::Viewport(area),
            Size::default(),
            Affine::IDENTITY,
            1.,
            None,
        );
        assert_eq!(draw(&mut drawing, -1.), Err(Error::Geometry));
        assert!(drawing.list().attached.is_empty());
        draw(&mut drawing, 16.).unwrap();
        let list = drawing.list();
        assert_eq!(DisplayList { attached: &[(1, area)], ..list }.validate(), Err(Error::Index));
        for width in [0., -1., f64::NAN, f64::INFINITY] {
            let invalid = Frame { width, ..area };
            assert_eq!(DisplayList { attached: &[(0, invalid)], ..list }.validate(), Err(Error::Geometry));
        }
    }

    #[test]
    fn fade_keeps_both_nine_slice_clips_intact_and_releases_the_old_image() {
        let mut drawing = ImageDrawing::default();
        let frame = Frame {
            x: 4.,
            y: 7.,
            width: 32.,
            height: 48.,
        };
        let paint = |drawing: &mut ImageDrawing, old| {
            drawing.append(
                Picture {
                    handle: if old { 1 } else { 2 },
                    time: 0.,
                    shape: BoxShape {
                        frame,
                        ..Default::default()
                    },
                    image: frame,
                    tint: None,
                    opacity: 1.,
                    grows: 0.,
                },
                Placement::Slice([3.; 4]),
                Size {
                    width: 16.,
                    height: 16.,
                },
                Affine::IDENTITY,
                2.,
                None,
            )
        };
        drawing.crossfade(0., paint).unwrap();
        assert!(drawing.pictures.iter().all(|p| p.handle == 1));
        drawing.crossfade(0.5, paint).unwrap();
        assert!(matches!(
            drawing.layers.as_slice(),
            [
                Layer::Clip(_),
                Layer::Clip(_),
                Layer::CrossFade {
                    before: 10,
                    progress: 0.5
                }
            ]
        ));
        assert_eq!(drawing.pictures.len(), 18);
        drawing.crossfade(1., paint).unwrap();
        assert_eq!(drawing.pictures.len(), 9);
        assert!(drawing.pictures.iter().all(|p| p.handle == 2));
    }
}
