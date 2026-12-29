use super::Size;
use image::{
    ColorType, ImageDecoder, ImageError, ImageFormat, ImageResult, error::DecodingError,
    metadata::Orientation,
};
use zune_jpeg::{
    JpegDecoder, JpegScale,
    zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
};

pub(super) const MAX_FILE_PIXELS: usize = 48 << 20;
const MAX_PHOTO_PIXELS: usize = 100_000_000;
const MAX_COEFFICIENT_BYTES: usize = 160 << 20;
pub(super) const PIXELS_PER_BYTE: usize = 256;

pub(super) fn fits_file(pixels: usize, bytes: usize) -> bool {
    pixels <= MAX_FILE_PIXELS && pixels / PIXELS_PER_BYTE <= bytes
}

pub(super) struct Jpeg<'a> {
    decoder: JpegDecoder<ZCursor<&'a [u8]>>,
    scale: Option<JpegScale>,
    size: (u32, u32),
    is_gray: bool,
}

impl<'a> Jpeg<'a> {
    pub(super) fn new(data: &'a [u8]) -> Option<Self> {
        let options = DecoderOptions::default()
            .set_strict_mode(false)
            .set_max_width(u16::MAX.into())
            .set_max_height(u16::MAX.into());
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
        decoder.decode_headers().ok()?;
        let (width, height) = decoder.dimensions()?;
        let size = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
        let (scale, size) = match Size::new(size.0, size.1) {
            Some(_) => (None, size),
            None => {
                let (scale, size) = reduced(&mut decoder, data)?;
                (Some(scale), size)
            }
        };
        let is_gray = decoder.input_colorspace()? == ColorSpace::Luma;
        let shown = if is_gray {
            ColorSpace::Luma
        } else {
            ColorSpace::RGB
        };
        decoder.set_options(options.jpeg_set_out_colorspace(shown));
        Some(Self {
            decoder,
            scale,
            size,
            is_gray,
        })
    }
}

fn reduced(
    decoder: &mut JpegDecoder<ZCursor<&[u8]>>,
    data: &[u8],
) -> Option<(JpegScale, (u32, u32))> {
    let (width, height) = decoder.dimensions()?;
    let pixels = width.checked_mul(height)?;
    if pixels > MAX_PHOTO_PIXELS || pixels / PIXELS_PER_BYTE > data.len() {
        return None;
    }
    let info = decoder.info()?;
    let read = usize::try_from(decoder.inner_reader().position().ok()?).ok()?;
    let decodes_in_rows =
        info.sof.is_sequential_dct() && scan_channels(data.get(..read)?) == Some(info.components);
    let samples: usize = decoder
        .raw_output()
        .layout()?
        .iter()
        .map(|plane| plane.byte_size)
        .sum();
    if !decodes_in_rows && samples * 2 > MAX_COEFFICIENT_BYTES {
        return None;
    }
    [JpegScale::Half, JpegScale::Quarter, JpegScale::Eighth]
        .into_iter()
        .find_map(|scale| {
            let (width, height) = decoder.scaled_dimensions(scale)?;
            let size = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
            Size::new(size.0, size.1).map(|_| (scale, size))
        })
}

fn scan_channels(read: &[u8]) -> Option<u8> {
    (1..=4).find(|channels| {
        let size = 6 + 2 * channels;
        let header = read.len().checked_sub(2 + usize::from(size));
        header.is_some_and(|start| read[start..].starts_with(&[0xff, 0xda, 0, size, *channels]))
    })
}

impl ImageDecoder for Jpeg<'_> {
    fn dimensions(&self) -> (u32, u32) {
        self.size
    }

    fn color_type(&self) -> ColorType {
        if self.is_gray {
            ColorType::L8
        } else {
            ColorType::Rgb8
        }
    }

    fn icc_profile(&mut self) -> ImageResult<Option<Vec<u8>>> {
        Ok(self.decoder.icc_profile())
    }

    fn orientation(&mut self) -> ImageResult<Orientation> {
        let exif = self.decoder.exif();
        let orientation = exif.and_then(|exif| Orientation::from_exif_chunk(exif));
        Ok(orientation.unwrap_or(Orientation::NoTransforms))
    }

    fn read_image(mut self, pixels: &mut [u8]) -> ImageResult<()> {
        let read = match self.scale {
            Some(scale) => self.decoder.decode_scaled_into(scale, pixels),
            None => self.decoder.decode_into(pixels),
        };
        read.map_err(|error| {
            ImageError::Decoding(DecodingError::new(ImageFormat::Jpeg.into(), error))
        })
    }

    fn read_image_boxed(self: Box<Self>, pixels: &mut [u8]) -> ImageResult<()> {
        (*self).read_image(pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::Jpeg;
    use crate::Media;
    use image::{GrayImage, ImageEncoder, ImageFormat, Rgb, RgbImage, codecs::jpeg::JpegEncoder};
    use moxcms::ColorProfile;

    const SIDES: (u32, u32) = (8064, 6048);
    const TURNED: [u8; 26] = [
        b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
    ];

    fn encoded(side: (u32, u32), color: impl Fn(u32) -> [u8; 3], turned: bool) -> Vec<u8> {
        let image = RgbImage::from_fn(side.0, side.1, |x, _| Rgb(color(x)));
        let mut data = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut data, 90);
        let profile = ColorProfile::new_display_p3().encode().unwrap();
        encoder.set_icc_profile(profile).unwrap();
        if turned {
            encoder.set_exif_metadata(TURNED.to_vec()).unwrap();
        }
        image.write_with_encoder(encoder).unwrap();
        data
    }

    fn claiming(mut data: Vec<u8>, width: u16, height: u16) -> Vec<u8> {
        let frame = data
            .windows(2)
            .position(|pair| pair == [0xff, 0xc0])
            .unwrap();
        data[frame + 5..frame + 7].copy_from_slice(&height.to_be_bytes());
        data[frame + 7..frame + 9].copy_from_slice(&width.to_be_bytes());
        data
    }

    #[test]
    fn photos_have_the_pixels_of_the_image_crate_also_when_cut_off() {
        let photos: [&[u8]; 4] = [
            include_bytes!("../fixtures/sample.jpg"),
            include_bytes!("../fixtures/progressive.jpg"),
            include_bytes!("../fixtures/cmyk.jpg"),
            include_bytes!("../fixtures/rgb.jpg"),
        ];
        let cuts = photos
            .iter()
            .flat_map(|data| (4..=data.len()).rev().step_by(7).map(|end| &data[..end]));
        let mut shown = 0;
        for data in cuts {
            let expected = image::load_from_memory_with_format(data, ImageFormat::Jpeg);
            let media = Media::open(data);
            assert_eq!(media.is_some(), expected.is_ok(), "{} bytes", data.len());
            let (Some(media), Ok(expected)) = (media, expected) else {
                continue;
            };
            let mut pixels = vec![0; media.size.bytes];
            media.render(0., &mut pixels).unwrap();
            assert!(
                pixels == expected.into_rgba8().into_raw(),
                "{} bytes",
                data.len()
            );
            shown += 1;
        }
        assert!(shown > 500, "only {shown} photos opened");
    }

    #[test]
    fn a_photo_of_48_megapixels_opens_at_half_its_size_in_its_colors() {
        let color = |x: u32| {
            if x < SIDES.0 / 2 {
                [230, 120, 60]
            } else {
                [40, 140, 70]
            }
        };
        for turned in [false, true] {
            let media = Media::open(&encoded(SIDES, color, turned)).unwrap();
            let size = (media.size.width, media.size.height);
            assert_eq!(size, if turned { (3024, 4032) } else { (4032, 3024) });
            let mut pixels = vec![0; media.size.bytes];
            media.render(0., &mut pixels).unwrap();
            let at = |x: usize, y: usize| &pixels[(y * size.0 as usize + x) * 4..][..4];
            let ends = [
                at(100, 100),
                at(size.0 as usize - 100, size.1 as usize - 100),
            ];
            for (shown, right) in ends
                .into_iter()
                .zip([[247, 112, 38, 255], [0, 142, 61, 255]])
            {
                assert!(
                    shown.iter().zip(right).all(|(a, b)| a.abs_diff(b) <= 3),
                    "{shown:?}"
                );
            }
        }
    }

    #[test]
    fn photos_open_up_to_100_megapixels() {
        let small = encoded((64, 64), |_| [9, 9, 9], false);
        for (width, height, shown) in [
            (9248, 6944, Some((4624, 3472))),
            (9504, 6336, Some((4752, 3168))),
            (11_552, 8656, Some((2888, 2164))),
            (12_000, 9000, None),
            (1440, 20_000, Some((360, 5000))),
            (65_535, 1500, Some((8192, 188))),
            (65_535, 1600, None),
        ] {
            let data = [claiming(small.clone(), width, height), vec![0; 2 << 20]].concat();
            assert_eq!(Jpeg::new(&data).map(|photo| photo.size), shown);
        }
    }

    #[test]
    fn a_large_gray_photo_opens() {
        let mut data = Vec::new();
        GrayImage::from_pixel(9000, 100, image::Luma([90]))
            .write_with_encoder(JpegEncoder::new(&mut data))
            .unwrap();
        let media = Media::open(&data).unwrap();
        assert_eq!((media.size.width, media.size.height), (4500, 50));
    }

    #[test]
    fn a_long_screenshot_opens_from_its_first_row_to_its_last() {
        for (width, height, shown) in [
            (32, 20_000, (8, 5000)),
            (16, 65_535, (2, 8192)),
            (65_535, 16, (8192, 2)),
        ] {
            let middle = width.max(height) / 2;
            let mut data = Vec::new();
            GrayImage::from_fn(width, height, |x, y| {
                image::Luma([if x.max(y) <= middle { 40 } else { 200 }])
            })
            .write_with_encoder(JpegEncoder::new(&mut data))
            .unwrap();
            let media = Media::open(&data).unwrap();
            assert_eq!((media.size.width, media.size.height), shown);
            let mut pixels = vec![0; media.size.bytes];
            media.render(0., &mut pixels).unwrap();
            let middle = shown.0.max(shown.1) as usize / 2;
            for (at, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let place = (at % shown.0 as usize).max(at / shown.0 as usize);
                let level: u8 = if place < middle { 40 } else { 200 };
                assert!(
                    place.abs_diff(middle) < 4 || pixel[0].abs_diff(level) <= 3,
                    "{width}x{height} at {place}: {pixel:?}"
                );
            }
        }
    }

    #[test]
    fn photos_that_need_all_coefficients_at_once_have_a_lower_limit() {
        let small = encoded((64, 64), |_| [9, 9, 9], false);
        let large = |width, height, change: fn(&mut Vec<u8>)| {
            let mut data = claiming(small.clone(), width, height);
            change(&mut data);
            data.resize(2 << 20, 0);
            Jpeg::new(&data).is_some()
        };
        let progressive = |data: &mut Vec<u8>| {
            let frame = data
                .windows(2)
                .position(|pair| pair == [0xff, 0xc0])
                .unwrap();
            data[frame + 1] = 0xc2;
        };
        let one_channel_a_scan = |data: &mut Vec<u8>| {
            let scan = data
                .windows(2)
                .position(|pair| pair == [0xff, 0xda])
                .unwrap();
            data.splice(scan + 2..scan + 14, [0, 8, 1, 1, 0, 0, 63, 0]);
        };
        assert!(large(8064, 6048, |_| ()));
        assert!(!large(8064, 6048, progressive));
        assert!(!large(8064, 6048, one_channel_a_scan));
        assert!(large(5000, 4000, progressive));
        assert!(large(5000, 4000, one_channel_a_scan));
    }

    #[test]
    fn a_small_file_that_claims_a_large_photo_is_refused() {
        let small = encoded((64, 64), |_| [9, 9, 9], false);
        assert!(Media::open(&small).is_some());
        for (width, height) in [
            (8064, 6048),
            (9000, 5000),
            (16_000, 16_000),
            (65_535, 65_535),
        ] {
            assert!(Media::open(&claiming(small.clone(), width, height)).is_none());
        }
        let filled = [small, vec![0; 2 << 20]].concat();
        assert!(Media::open(&claiming(filled, 16_000, 16_000)).is_none());
    }
}
