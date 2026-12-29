use crate::{Frame, list::Error, picture_layer::PictureLayer};
use loom_pixels::{Image, bytes, convolve, floats, kernel};
use std::ops::Range;

pub(super) struct Soft {
    bgra: Vec<u8>,
    size: [usize; 2],
    pub frame: Frame,
}

impl Soft {
    pub fn new(layer: &PictureLayer, sigma: f32, scale: f64, interpolate: bool, tint: impl Fn(&mut [f32; 4])) -> Result<Option<Self>, Error> {
        let (whole, used) = (layer.area(), layer.used());
        if used.columns.is_empty() || used.rows.is_empty() {
            return Ok(None);
        }
        let axis = |used: &Range<i64>, whole: &Range<i64>| {
            let size = (whole.end - whole.start) as f64;
            let side = ((size / scale) * scale).ceil().max(1.) as f32;
            let weights = kernel(sigma * scale as f32 * size as f32 / side);
            let reach = (weights.len() / 2) as i64 + i64::from(interpolate);
            let area = used.start.saturating_sub(reach).max(whole.start)..used.end.saturating_add(reach).min(whole.end);
            (area, weights)
        };
        let (columns, across) = axis(&used.columns, &whole.columns);
        let (rows, down) = axis(&used.rows, &whole.rows);
        let [width, height] = [&columns, &rows].map(|side| (side.end - side.start) as usize);
        let stride = (whole.columns.end - whole.columns.start) as usize * 4;
        let first = (rows.start - whole.rows.start) as usize * stride + (columns.start - whole.columns.start) as usize * 4;
        let mut pixels = floats(&layer.bgra()[first..], width, height, stride).ok_or(Error::Geometry)?;
        let drawn = [used.rows.start, used.rows.end].map(|row| (row - rows.start) as usize * width * 4);
        let lines = &mut pixels[drawn[0]..drawn[1]];
        lines.as_chunks_mut::<4>().0.iter_mut().for_each(tint);
        convolve(lines, width, lines.len() / (width * 4), true, &across, false);
        convolve(&mut pixels, width, height, false, &down, false);
        Ok(Some(Self {
            bgra: bytes(&pixels),
            size: [width, height],
            frame: Frame { x: columns.start as f64, y: rows.start as f64, width: width as f64, height: height as f64 },
        }))
    }

    pub fn image(&self) -> Result<Image<'_>, Error> {
        let [width, height] = self.size;
        Image::new(&self.bgra, width, height, width * 4).ok_or(Error::Geometry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{geometry::Affine, picture_layer::CornerClip};
    use loom_pixels::{Blur, blur};

    fn drawn(boxes: &[Frame]) -> PictureLayer {
        let mut layer = PictureLayer::covering(Frame { x: -5., y: 3., width: 48., height: 40. }).unwrap();
        for &frame in boxes {
            let shape = CornerClip { frame, radius: 1.5, corners: [true; 4], smooth: false };
            layer.fill_round(shape, None, Affine::IDENTITY, [0.2, 0.5, 0.1, 0.7]).unwrap();
        }
        layer
    }

    #[test]
    fn a_blur_covers_only_what_is_drawn_and_has_the_pixels_of_the_whole_layer() {
        let small = Frame { x: 18., y: 20., width: 4., height: 3. };
        let corner = Frame { x: -5., y: 3., width: 6., height: 2. };
        let end = Frame { x: 40.5, y: 38.25, width: 9., height: 9. };
        for (boxes, sigma, size) in [
            (&[small][..], 1.5, [4 + 10, 3 + 10]),
            (&[corner], 1.5, [6 + 5, 2 + 5]),
            (&[end], 0.4, [3 + 2, 5 + 2]),
            (&[small, corner], 2., [27 + 6, 20 + 6]),
            (&[small], 0., [4, 3]),
            (&[small], 90., [48, 40]),
        ] {
            let layer = drawn(boxes);
            let mut whole = floats(layer.bgra(), 48, 40, 48 * 4).unwrap();
            let look = Blur {
                radius: sigma,
                radius_y: sigma,
                within: None,
                extends_edges: false,
                linear_light: false,
                size: [48., 40.],
                scale: 1.,
            };
            assert!(blur(&mut whole, 48, 40, &look));
            let soft = Soft::new(&layer, sigma, 1., false, |_| ()).unwrap().unwrap();
            assert_eq!(soft.size, size, "{sigma}");
            let mut shown = layer.empty();
            shown.draw_pixels(soft.image().unwrap(), soft.frame, Affine::IDENTITY, true, None, None).unwrap();
            assert!(shown.bgra() == bytes(&whole), "{sigma}");
        }
        assert!(Soft::new(&drawn(&[]), 4., 1., false, |_| ()).unwrap().is_none());
    }

    #[test]
    fn fractional_shadows_match_a_translated_whole_layer() {
        let layer = drawn(&[Frame { x: 8., y: 17., width: 12., height: 8. }]);
        let moved = Affine { tx: 0.25, ty: -1.5, ..Affine::IDENTITY };
        for (radius, scale) in [(0., 1.), (0.4, 1.25), (1.2, 2.), (1.5, 1.1)] {
            let mut whole = floats(layer.bgra(), 48, 40, 48 * 4).unwrap();
            let look = Blur {
                radius, radius_y: radius, within: None, extends_edges: false, linear_light: false,
                size: [48. / scale, 40. / scale], scale,
            };
            assert!(blur(&mut whole, 48, 40, &look));
            let pixels = bytes(&whole);
            let image = Image::new(&pixels, 48, 40, 48 * 4).unwrap();
            let mut expected = layer.empty();
            let frame = Frame { x: -5., y: 3., width: 48., height: 40. };
            expected.draw_pixels(image, frame, moved, false, None, None).unwrap();
            let soft = Soft::new(&layer, radius, scale, true, |_| ()).unwrap().unwrap();
            let mut shown = layer.empty();
            shown.draw_pixels(soft.image().unwrap(), soft.frame, moved, false, None, None).unwrap();
            assert!(shown.bgra() == expected.bgra(), "{radius} at {scale}");
        }
    }
}
