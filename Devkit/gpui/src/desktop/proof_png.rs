use safer_ffi::prelude::*;
use std::{fs::File, io::BufReader};

#[derive_ReprC]
#[repr(C)]
pub struct ProofImage {
    width: usize,
    height: usize,
    stride: usize,
    pixels: c_slice::Box<u8>,
}

fn read_png(input: impl std::io::BufRead + std::io::Seek) -> Option<ProofImage> {
    let mut decoder = png::Decoder::new(input);
    decoder.set_transformations(png::Transformations::IDENTITY);
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let (width, height) = (info.width as usize, info.height as usize);
    if info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
        || info.animation_control.is_some()
        || !(1..=8192).contains(&width)
        || !(1..=8192).contains(&height)
        || width * height > 16_777_216
    {
        return None;
    }
    let stride = width * 4;
    let mut pixels = vec![0; stride * height];
    let frame = reader.next_frame(&mut pixels).ok()?;
    if (frame.width as usize, frame.height as usize, frame.line_size) != (width, height, stride) {
        return None;
    }
    reader.finish().ok()?;
    Some(ProofImage {
        width,
        height,
        stride,
        pixels: pixels.into_boxed_slice().into(),
    })
}

#[ffi_export]
pub fn loom_proof_png(path: char_p::Ref<'_>) -> ProofImage {
    File::open(path.to_str())
        .ok()
        .and_then(|file| read_png(BufReader::new(file)))
        .unwrap_or_else(|| ProofImage {
            width: 0,
            height: 0,
            stride: 0,
            pixels: Box::<[u8]>::default().into(),
        })
}

#[ffi_export]
pub fn loom_proof_png_free(image: ProofImage) {
    drop(image);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn encode(color: png::ColorType, depth: png::BitDepth, bytes: &[u8]) -> Vec<u8> {
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, 2, 2);
        encoder.set_color(color);
        encoder.set_depth(depth);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(bytes)
            .unwrap();
        data
    }

    #[test]
    fn exact_straight_rgba_only() {
        use png::{BitDepth::*, ColorType::*};
        let bytes = [
            237, 13, 71, 0, 11, 250, 77, 255, 233, 18, 99, 64, 1, 2, 3, 1,
        ];
        let png = encode(Rgba, Eight, &bytes);
        let image = read_png(Cursor::new(&png)).unwrap();
        assert_eq!((image.width, image.height, image.stride), (2, 2, 8));
        assert_eq!(&*image.pixels, &bytes);
        assert!(read_png(Cursor::new(&png[..png.len() - 12])).is_none());
        assert!(read_png(Cursor::new(encode(Rgb, Eight, &[0; 12]))).is_none());
        assert!(read_png(Cursor::new(encode(Rgba, Sixteen, &[0; 32]))).is_none());
        assert!(read_png(Cursor::new(b"invalid")).is_none());
    }
}
