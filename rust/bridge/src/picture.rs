#![forbid(unsafe_code)]

use crate::{LoomBridgeAnswer, find, keep};
use loom_render::picture::PictureBitmap;

pub(crate) fn vector(
    width: usize,
    height: usize,
    current: u32,
    tint: u64,
    source: &[u8],
) -> Option<Vec<u8>> {
    use loom_render::{
        Frame,
        list::{Surface, Trust},
        software,
        vector::{VectorLimits, VectorPicture},
    };

    let surface = Surface {
        width: width as f32,
        height: height as f32,
        scale: 1.,
        effects: true,
    };
    surface.validate().ok()?;
    let frame = Frame {
        width: width as f64,
        height: height as f64,
        ..Default::default()
    };
    let rgba = |value: u32| value.to_be_bytes().map(|b| f64::from(b) / 255.);
    let tint = u32::try_from(tint).ok().map(rgba);
    let vector = VectorPicture::decode(source, &VectorLimits::APP).ok()?;
    software::vector_pixels(surface, &vector, frame, rgba(current), tint, Trust::App).ok()
}

pub(crate) fn upload(
    width: usize,
    height: usize,
    stride: usize,
    data: Option<&[u8]>,
) -> LoomBridgeAnswer {
    keep(
        |bitmap: &PictureBitmap| bitmap.bgra().len(),
        || {
            let data = data?;
            let count = PictureBitmap::byte_count([width, height]).ok()?;
            let row = width * 4;
            if stride < row || height.checked_mul(stride)? != data.len() {
                return None;
            }
            let mut pixels = Vec::with_capacity(count);
            if stride == row {
                pixels.extend_from_slice(data);
            } else {
                for line in data.chunks_exact(stride) {
                    pixels.extend_from_slice(&line[..row]);
                }
            }
            PictureBitmap::from_bgra(width, height, row, pixels).ok()
        },
    )
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ClipBounds {
    pub first_column: usize,
    pub end_column: usize,
    pub first_row: usize,
    pub end_row: usize,
    pub crisp: bool,
}

pub(crate) enum Destination<'a> {
    Empty(usize, usize),
    Clipped(u64, ClipBounds, Option<&'a [f32]>),
}

pub(crate) fn draw(
    destination: Destination,
    opaque: bool,
    program: Option<&[f64]>,
    handles: Option<&[u64]>,
) -> LoomBridgeAnswer {
    keep(
        |bitmap: &PictureBitmap| bitmap.bgra().len(),
        || {
            let program = program?;
            let handles = handles?;
            with_images(handles, |images| match destination {
                Destination::Empty(w, h) => {
                    PictureBitmap::draw([w, h], opaque, program, images, None).ok()
                }
                Destination::Clipped(id, bounds, mask) => {
                    let bitmap = find::<PictureBitmap>(id)?;
                    let [w, h] = bitmap.size();
                    if bounds.end_column > w
                        || bounds.first_column > bounds.end_column
                        || bounds.end_row > h
                        || bounds.first_row > bounds.end_row
                        || mask.is_some_and(|m| m.len() != w * h)
                    {
                        return None;
                    }
                    let clip = loom_render::picture::PictureClip {
                        columns: bounds.first_column..bounds.end_column,
                        rows: bounds.first_row..bounds.end_row,
                        is_crisp: bounds.crisp,
                        mask,
                    };
                    bitmap.painted(opaque, program, images, &clip).ok()
                }
            })?
        },
    )
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Rows {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
}

impl Rows {
    pub(crate) fn holds(self, length: usize) -> bool {
        PictureBitmap::byte_count([self.width, self.height]).is_ok()
            && self.stride >= self.width * 4
            && self.height.checked_mul(self.stride) == Some(length)
    }

    pub(crate) fn draw(
        self,
        opaque: bool,
        program: &[f64],
        images: &[loom_render::picture::PictureImage<'_>],
        output: &mut [u8],
    ) -> bool {
        PictureBitmap::draw_into(
            [self.width, self.height],
            self.stride,
            opaque,
            program,
            images,
            output,
        )
        .is_ok()
    }
}

pub(crate) fn with_images<T>(
    ids: &[u64],
    work: impl FnOnce(&[loom_render::picture::PictureImage<'_>]) -> T,
) -> Option<T> {
    let owners = ids
        .iter()
        .map(|&id| find::<PictureBitmap>(id))
        .collect::<Option<Vec<_>>>()?;
    let images: Vec<_> = owners.iter().map(|image| image.image()).collect();
    Some(work(&images))
}

pub fn with_decoded_picture<T>(id: u64, read: impl FnOnce(&PictureBitmap) -> T) -> Option<T> {
    let bitmap = find::<PictureBitmap>(id)?;
    Some(read(&bitmap))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_pixels_preserve_the_clip_tint_and_row_order() {
        let svg =
            r#"<svg viewBox="0 0 4 4"><rect width="2" height="2" fill="currentColor"/></svg>"#;
        let source = loom_svg::compile(svg, &loom_svg::Limits::APP)
            .unwrap()
            .vector
            .encoded();
        let pixels = vector(4, 4, 0xff0000ff, u64::MAX, &source).unwrap();
        assert_eq!(pixels.len(), 64);
        assert_eq!(&pixels[..4], &[0, 0, 255, 255]);
        assert_eq!(&pixels[12..16], &[0; 4]);
        assert_eq!(&pixels[48..52], &[0; 4]);
        let tinted = vector(8, 8, 0xff0000ff, 0x0000ff80, &source).unwrap();
        assert_eq!(&tinted[..4], &[128, 0, 0, 128]);
        assert!(vector(4, 4, 0, 0, &source[..source.len() - 1]).is_none());
        assert!(vector(usize::MAX, 1, 0, 0, &source).is_none());
    }

    #[test]
    fn vector_pixels_repeat_and_reflect_gradients_in_user_space() {
        for (kind, geometry) in [
            ("linearGradient", r#"x1="0" x2="20""#),
            ("radialGradient", r#"cx="0" cy="5" r="20""#),
        ] {
            for (spread, middle) in [("repeat", [0, 0, 255, 255]), ("reflect", [255, 0, 0, 255])] {
                let svg = format!(
                    r##"<svg viewBox="0 0 60 10"><defs><{kind} id="g" gradientUnits="userSpaceOnUse" {geometry} spreadMethod="{spread}"><stop offset=".25" stop-color="#ff0000"/><stop offset=".5" stop-color="#0000ff"/></{kind}></defs><rect width="60" height="10" fill="url(#g)"/></svg>"##
                );
                let source = loom_svg::compile(&svg, &loom_svg::Limits::APP)
                    .unwrap()
                    .vector
                    .encoded();
                let pixels = vector(60, 10, 0, u64::MAX, &source).unwrap();
                let at = |x: usize| {
                    let i = (5 * 60 + x) * 4;
                    &pixels[i..i + 4]
                };
                assert_eq!(at(2), [0, 0, 255, 255]);
                assert_eq!(at(17), [255, 0, 0, 255]);
                assert_eq!(at(22), middle);
                assert_eq!(at(42), [0, 0, 255, 255]);
            }
        }
    }

    #[test]
    fn vector_pixels_round_a_uniform_ink_once_after_compositing() {
        let svg = r##"<svg viewBox="0 0 12 10"><circle cx="5" cy="5" r="3.4" fill="#3366cc"/><path d="M1 9 L11 1" fill="none" stroke="#3366cc" stroke-opacity="0.5" stroke-width="1.3"/></svg>"##;
        let source = loom_svg::compile(svg, &loom_svg::Limits::APP)
            .unwrap()
            .vector
            .encoded();
        let pixels = vector(24, 20, 0, u64::MAX, &source).unwrap();
        assert!(pixels.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
        for pixel in pixels.chunks_exact(4) {
            let alpha = f64::from(pixel[3]) / 255.;
            assert_eq!(
                pixel[..3],
                [204., 102., 51.].map(|c| (c * alpha).round() as u8)
            );
        }
    }

    #[test]
    fn shared_upload_pins_the_bitmap_for_the_duration_of_the_read() {
        let pixels = [3, 4, 5, 255];
        let handle = upload(1, 1, 4, Some(&pixels)).id;
        let read = with_decoded_picture(handle, |bitmap| {
            assert!(crate::free(handle));
            assert_eq!(bitmap.bgra(), pixels);
            bitmap.size()
        });
        assert_eq!(read, Some([1, 1]));
        assert!(with_decoded_picture(handle, |_| ()).is_none());
    }
}
