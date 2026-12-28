#![forbid(unsafe_code)]

use crate::{LoomBridgeAnswer, find, keep};
use loom_render::picture::PictureBitmap;

pub(crate) fn quote(
    width: usize,
    height: usize,
    points: [f64; 2],
    radius: f64,
    bar_width: f64,
    header_height: f64,
    fill: u32,
    header: u32,
    tint: u32,
    secondary: u64,
    tertiary: u64,
) -> Option<Vec<u8>> {
    quote_slice(width, height, points, radius, bar_width, header_height, fill, header, tint, secondary, tertiary,
                [0., 0., points[0], points[1]])
}

pub(crate) fn quote_slice(
    width: usize,
    height: usize,
    points: [f64; 2],
    radius: f64,
    bar_width: f64,
    header_height: f64,
    fill: u32,
    header: u32,
    tint: u32,
    secondary: u64,
    tertiary: u64,
    clip: [f64; 4],
) -> Option<Vec<u8>> {
    use loom_render::{
        Frame, geometry::Affine, list::Error,
        picture_layer::{Cap, CornerClip, Element, Join, Pen, PictureLayer},
        quote_bar::QuoteBar,
    };
    let [x, y, wide, tall] = clip;
    if !points.into_iter().all(|v| v.is_finite() && v > 0. && v < 1_000_000.)
        || ![x, y].into_iter().all(|v| v.is_finite() && v >= 0.)
        || ![wide, tall].into_iter().all(|v| v.is_finite() && v > 0. && v <= 8192.)
        || x + wide > points[0] + 1e-6 || y + tall > points[1] + 1e-6
        || ![radius, bar_width, header_height].into_iter().all(|v| v.is_finite() && (0. ..=8192.).contains(&v))
        || bar_width == 0.
    {
        return None;
    }
    let mut image = PictureLayer::covering(Frame {
        width: width as f64, height: height as f64, ..Default::default()
    }).ok()?;
    let transform = Affine {
        a: width as f64 / wide,
        d: height as f64 / tall,
        tx: -x * width as f64 / wide,
        ty: -y * height as f64 / tall,
        ..Affine::IDENTITY
    };
    if !transform.is_finite() {
        return None;
    }
    let color = |rgba: u32| rgba.to_be_bytes().map(|v| f64::from(v) / 255.);
    let ink = |[r, g, b, a]: [f64; 4]| [b * a, g * a, r * a, a].map(|v| v as f32);
    let frame = Frame { width: points[0], height: points[1], ..Default::default() };
    let body = CornerClip { frame, radius, corners: [true; 4], smooth: false };
    if fill & 255 != 0 {
        image.fill_round(body, None, transform, ink(color(fill))).ok()?;
    }
    if header_height > 0. && header & 255 != 0 {
        let top = CornerClip {
            frame: Frame { height: header_height.min(frame.height), ..frame },
            corners: [true, true, false, false],
            ..body
        };
        image.fill_round(top, None, transform, ink(color(header))).ok()?;
    }
    let mark = QuoteBar::new(
        color(tint),
        u32::try_from(secondary).ok().map(color),
        u32::try_from(tertiary).ok().map(color),
    );
    let bar = Frame { width: bar_width, ..frame };
    let r = radius.min(bar_width).min(frame.height / 2.);
    let h = frame.height;
    let k = r * (1. - 0.5522847498307936);
    let pen = Pen { width: 0., cap: Cap::Butt, join: Join::Round, miter_limit: 1. };
    let mut path = vec![
        Element::Move([0., r]),
        Element::Curve([0., k], [k, 0.], [r, 0.]),
        Element::Line([bar_width, 0.]),
        Element::Line([bar_width, h]),
        Element::Line([r, h]),
        Element::Curve([k, h], [0., h - k], [0., h - r]),
        Element::Close,
    ];
    let mut draw = |path: &[Element], tint| image.draw_path(path, transform, ink(tint), false, [0.; 4], &pen, 0. ..1., &[]);
    draw(&path, mark.color).ok()?;
    mark.stripes_in(bar, r, y..y + tall, |tint, points| {
        if let Some((&start, rest)) = points.split_first() {
            path.clear();
            path.push(Element::Move(start));
            path.extend(rest.iter().copied().map(Element::Line));
            path.push(Element::Close);
            draw(&path, tint)?;
        }
        Ok::<_, Error>(())
    }).ok()?;
    Some(image.bgra().to_vec())
}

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
    fn quote_background_header_and_stripes_keep_top_left_coordinates_at_both_scales() {
        for scale in [1, 2] {
            let w = 64 * scale;
            let data = super::quote(
                w, 60 * scale, [64., 60.], 3., 3., 22., 0x00ff0040, 0xff000080, 0x0000ffff,
                0xff0000ff, u64::MAX,
            ).unwrap();
            let at = |x: usize, y: usize| &data[(y * w + x) * scale * 4..][..4];
            assert_eq!(at(1, 20), [255, 0, 0, 255]);
            assert_eq!(at(1, 10), [0, 0, 255, 255]);
            assert_eq!(at(30, 43), [0, 64, 0, 64]);
            assert!(at(30, 8)[2] >= 127 && at(30, 8)[3] > at(30, 43)[3]);
            assert!(at(0, 0)[3] < at(0, 20)[3]);
        }
    }

    #[test]
    fn a_scrolled_quote_keeps_the_stripe_phase_without_a_full_height_surface() {
        for scale in [1, 2] {
            let row = 8 * scale;
            let render = |height: f64, y: f64, rows: usize| super::quote_slice(
                row, rows * scale, [8., height], 3., 3., 10., 0x00ff0040, 0xff000080,
                0x0000ffff, 0xff0000ff, 0x00ff00ff, [0., y, 8., rows as f64],
            ).unwrap();
            let full = render(100., 0., 100);
            let strip = render(25000., 18. * 600. + 20., 32);
            assert_eq!(&full[20 * scale * row * 4..52 * scale * row * 4], strip);
        }
    }

    #[test]
    fn quote_slice_clips_the_header_and_stripes_without_changing_their_alignment() {
        for scale in [1, 2] {
            let render = |w: usize, h: usize, view| super::quote_slice(
                w * scale, h * scale, [32., 96.], 3., 3., 13., 0x11447740, 0x006622ff,
                0x0000ffff, 0xff0000ff, 0x00ff00ff, view,
            );
            let full = render(32, 96, [0., 0., 32., 96.]).unwrap();
            for (x, y) in [(0, 0), (1, 9), (2, 64), (16, 64)] {
                let slice = render(16, 32, [x as f64, y as f64, 16., 32.]).unwrap();
                for row in 0..32 * scale {
                    let start = ((y * scale + row) * 32 + x) * scale * 4;
                    let width = 16 * scale * 4;
                    assert_eq!(&full[start..start + width], &slice[row * width..(row + 1) * width]);
                }
            }
            for view in [
                [-1., 0., 16., 32.], [0., 65., 16., 32.],
                [0., 0., f64::NAN, 32.], [0., 0., 16., 0.],
                [0., f64::INFINITY, 16., 32.], [0., 0., f64::MIN_POSITIVE, 32.],
            ] {
                assert!(render(16, 32, view).is_none());
            }
        }
    }

    #[test]
    fn quote_rejects_invalid_dimensions_and_handles_monochrome_ink() {
        let bar = |w, h, points| super::quote(
            w, h, points, 3., 3., 0., 0, 0, 0x0000ffff, 0x0000ff33, 0x00ff00ff,
        );
        assert!(bar(8193, 4, [3., 60.]).is_none());
        assert!(bar(3, 60, [3., f64::NAN]).is_none());
        assert!(bar(3, 60, [0., 60.]).is_none());
        let data = bar(3, 60, [3., 60.]).unwrap();
        assert!(data.chunks_exact(4).any(|p| p[3] == 51));
        assert!(data.chunks_exact(4).any(|p| p[3] == 255));
        assert!(data.chunks_exact(4).all(|p| p[0] == p[3] && p[1] == 0 && p[2] == 0));
    }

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
    fn vector_pixels_scale_dash_offsets_per_path_and_apply_stroke_overrides() {
        use loom_render::{
            Frame, list::{Surface, Trust}, software,
            vector::{VectorLimits, VectorPicture, VectorStroke},
        };
        let svg = r##"<svg viewBox="0 0 32 16"><path d="M0 4H32" stroke="#ff0000" stroke-width="4" stroke-dasharray="4 4" stroke-dashoffset="4"/><path d="M0 12H32" stroke="#ff0000" stroke-width="4" stroke-dasharray="4 4"/></svg>"##;
        let data = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let original = vector(64, 32, 0, u64::MAX, &data).unwrap();
        let source = VectorPicture::decode(&data, &VectorLimits::APP).unwrap();
        let alpha = |pixels: &[u8], x: usize, y: usize| pixels[4 * (y * 64 + x) + 3];
        for x in [4, 20, 36, 52] {
            assert_eq!(alpha(&original, x, 8), 0);
            assert_eq!(alpha(&original, x + 8, 8), 255);
            assert_eq!(alpha(&original, x, 24), 255);
            assert_eq!(alpha(&original, x + 8, 24), 0);
        }
        let stroke = VectorStroke { trim: Some([0., 0.5]), width: Some(2.), dash: &[8., 8.], ..Default::default() };
        let sampled = software::vector_pixels_stroked(
            Surface { width: 64., height: 32., scale: 1., effects: true },
            &source,
            Frame { width: 64., height: 32., ..Default::default() },
            [0.; 4], None, Trust::App, stroke,
        ).unwrap();
        for y in [8, 24] {
            assert_eq!(alpha(&sampled, 4, y), 255);
            assert_eq!(alpha(&sampled, 4, y - 3), 0);
            assert_eq!(alpha(&sampled, 12, y), 0);
            assert_eq!(alpha(&sampled, 20, y), 255);
            assert_eq!(alpha(&sampled, 36, y), 0);
        }
    }

    #[test]
    fn vector_pixels_apply_scaled_shadows_before_group_opacity() {
        let svg = r##"<svg viewBox="0 0 32 16"><defs><filter id="f"><feDropShadow dx="10" dy="2" stdDeviation="0" flood-color="#0000ff"/></filter></defs><g opacity="0.5" filter="url(#f)"><rect x="2" y="2" width="6" height="6" fill="#ff0000"/></g></svg>"##;
        let clipped = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let pixels = vector(64, 32, 0, u64::MAX, &clipped).unwrap();
        assert_eq!(pixels[(12 * 64 + 30) * 4 + 3], 0);
        let svg = svg.replace(
            r#"<filter id="f">"#,
            r#"<filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="32" height="16">"#,
        );
        let content = loom_svg::compile(&svg, &loom_svg::Limits::APP).unwrap().vector;
        assert_eq!(content.effects.len(), 1);
        let source = content.encoded();
        let pixels = vector(64, 32, 0, u64::MAX, &source).unwrap();
        let at = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..(y * 64 + x + 1) * 4];
        assert_eq!(at(8, 8), [0, 0, 128, 128]);
        assert_eq!(at(19, 9), [0; 4]);
        assert_eq!(at(30, 6), [0; 4]);
        assert_eq!(at(30, 12), [128, 0, 0, 128]);
        assert_eq!(at(40, 12), [0; 4]);
    }

    #[test]
    fn vector_pixels_blur_the_composited_group_and_preserve_adjacent_ink() {
        let svg = r##"<svg viewBox="0 0 64 32"><defs><filter id="f"><feGaussianBlur stdDeviation="2"/></filter></defs><g filter="url(#f)"><rect x="8" y="8" width="8" height="16" fill="#ff0000"/><rect x="16" y="8" width="8" height="16" fill="#ff0000"/></g><rect x="48" y="8" width="8" height="8" fill="#00ff00"/></svg>"##;
        let source = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let pixels = vector(64, 32, 0, u64::MAX, &source).unwrap();
        let at = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..(y * 64 + x + 1) * 4];
        assert_eq!(at(16, 16), [0, 0, 255, 255]);
        let edge = at(7, 16);
        assert!(edge[3] > 0 && edge[3] < 128);
        assert_eq!(edge[2], edge[3]);
        assert_eq!(at(47, 12), [0; 4]);
        assert_eq!(at(48, 12), [0, 255, 0, 255]);
    }

    #[test]
    fn vector_pixels_union_disjoint_clip_outlines_and_keep_their_holes() {
        let svg = r##"<svg viewBox="0 0 64 32"><defs><clipPath id="c"><path clip-rule="evenodd" d="M2 2H26V26H2Z M10 10H18V18H10Z"/><circle cx="44" cy="14" r="10"/></clipPath></defs><g clip-path="url(#c)" opacity=".5"><rect width="64" height="32" fill="#ff0000"/><rect x="30" width="34" height="32" fill="#0000ff"/></g></svg>"##;
        let data = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let pixels = vector(64, 32, 0, u64::MAX, &data).unwrap();
        let at = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..(y * 64 + x + 1) * 4];
        assert_eq!(at(6, 14), [0, 0, 128, 128]);
        assert_eq!(at(14, 14), [0; 4]);
        assert_eq!(at(30, 14), [0; 4]);
        assert_eq!(at(44, 14), [128, 0, 0, 128]);
        assert_eq!(at(35, 5), [0; 4]);
        assert_eq!(at(56, 14), [0; 4]);
    }

    #[test]
    fn vector_pixels_keep_gradient_coordinates_inside_a_relative_clip() {
        let svg = r##"<svg viewBox="0 0 60 30"><defs><linearGradient id="g"><stop stop-color="#ff0000"/><stop offset="1" stop-color="#0000ff"/></linearGradient><clipPath id="c" clipPathUnits="objectBoundingBox"><circle cx="0.5" cy="0.5" r="0.35"/></clipPath></defs><rect x="10" y="5" width="40" height="20" clip-path="url(#c)" fill="url(#g)"/></svg>"##;
        let data = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let pixels = vector(60, 30, 0, u64::MAX, &data).unwrap();
        let at = |x: usize, y: usize| &pixels[(y * 60 + x) * 4..(y * 60 + x + 1) * 4];
        assert_eq!(at(12, 15), [0; 4]);
        assert_eq!(at(20, 8), [0; 4]);
        assert!(at(20, 15)[2] > at(20, 15)[0]);
        assert!(at(40, 15)[2] < at(40, 15)[0]);
        assert!(at(30, 15)[3] == 255);
        assert_eq!(at(46, 15), [0; 4]);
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
