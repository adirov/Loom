use super::{
    MAX_DURATION, Media, Size, Source,
    colors::Colors,
    frames::Frames,
    premultiply, shown_for,
    still::widen_in_place,
    vp8::{chunks, decode_anmf},
};
use image::{ImageDecoder, codecs::webp};
use image_webp::WebPDecoder;
use std::{
    io::Cursor,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex},
};

const MAX_FILM_FRAMES: usize = 15_000;
const MAX_FILM_PIXELS: usize = 1 << 30;

struct AnmfFrame {
    offset: usize,
    len: usize,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    delay: u64,
    dispose: bool,
    blend: bool,
}

struct FastDecoder {
    data: Arc<[u8]>,
    frames: Vec<AnmfFrame>,
    index: usize,
    has_alpha: bool,
    canvas: Vec<u8>,
    scratch: Vec<u8>,
    prev_dispose: Option<[usize; 4]>,
}

enum Decoder {
    Fast(FastDecoder),
    Fallback(WebPDecoder<Cursor<Arc<[u8]>>>),
}

fn u24(bytes: &[u8]) -> Option<usize> {
    let &[a, b, c] = bytes.first_chunk()?;
    Some(u32::from_le_bytes([a, b, c, 0]) as usize)
}

fn parse_anmf(data: &[u8], size: Size) -> Option<Vec<AnmfFrame>> {
    let (head, _) = data.split_first_chunk::<12>()?;
    let riff_end = (u32::from_le_bytes(*head[4..].first_chunk()?) as usize).checked_add(8)?;
    let _ = data.get(12..riff_end)?;
    let base = data.as_ptr() as usize;
    let mut frames = Vec::new();
    let mut found_anim = false;
    let mut ended = false;
    let mut last_end = 12;
    for (name, body) in chunks(data)? {
        last_end = (body.as_ptr() as usize - base) + body.len().next_multiple_of(2);
        if name == b"ANIM" {
            found_anim = true;
            continue;
        }
        if name != b"ANMF" {
            if !frames.is_empty() {
                if name != b"EXIF" && name != b"XMP " {
                    return None;
                }
                ended = true;
            }
            continue;
        }
        if !found_anim || ended || body.len() < 32 || !body.len().is_multiple_of(2) {
            return None;
        }
        if frames.len() == MAX_FILM_FRAMES {
            return None;
        }
        let x = u24(&body[0..3])?.checked_mul(2)?;
        let y = u24(&body[3..6])?.checked_mul(2)?;
        let width = u24(&body[6..9])?.checked_add(1)?;
        let height = u24(&body[9..12])?.checked_add(1)?;
        let ms = u24(&body[12..15])? as u64;
        let flags = body[15];
        if x.checked_add(width)? > size.width as usize
            || y.checked_add(height)? > size.height as usize
        {
            return None;
        }
        let payload = &body[16..];
        if payload.get(..4) != Some(b"VP8L") {
            return None;
        }
        let offset = payload.as_ptr() as usize - base;
        frames.push(AnmfFrame {
            offset,
            len: payload.len(),
            x,
            y,
            width,
            height,
            delay: shown_for(ms * 1000),
            dispose: flags & 1 != 0,
            blend: flags & 2 == 0,
        });
    }
    (last_end == riff_end && frames.len() >= 2).then_some(frames)
}

fn blend_pixel(dst: &mut [u8; 4], src: [u8; 4]) {
    let sa = u32::from(src[3]);
    if sa == 255 {
        *dst = src;
        return;
    }
    if sa == 0 {
        return;
    }
    let da = u32::from(dst[3]);
    if da == 0 {
        *dst = src;
        return;
    }
    let v = da * (255 - sa);
    let dfa = (((v + 0x80) >> 8) + v + 0x80) >> 8;
    let ba = sa + dfa;
    let scale = (1u32 << 24) / ba + 1;
    let ch = |s: u8, d: u8| (((u32::from(s) * sa + u32::from(d) * dfa) * scale) >> 24) as u8;
    *dst = [
        ch(src[0], dst[0]),
        ch(src[1], dst[1]),
        ch(src[2], dst[2]),
        ba as u8,
    ];
}

struct Film {
    size: Size,
    num_frames: usize,
    decoder: Decoder,
    colors: Option<Colors>,
    spare: Vec<u8>,
}

impl Film {
    fn new(data: &[u8]) -> Option<Self> {
        let mut header = webp::WebPDecoder::new(Cursor::new(data)).ok()?;
        if !header.has_animation() {
            return None;
        }
        let (width, height) = header.dimensions();
        let size = Size::new(width, height)?;
        let has_alpha = header.color_type() == image::ColorType::Rgba8;
        let colors = Colors::of::<4>(&mut header);
        if let Some(frames) = parse_anmf(data, size) {
            let num_frames = frames.len();
            return Some(Self {
                size,
                num_frames,
                decoder: Decoder::Fast(FastDecoder {
                    data: Arc::from(data),
                    frames,
                    index: 0,
                    has_alpha,
                    canvas: vec![0; size.bytes],
                    scratch: Vec::new(),
                    prev_dispose: None,
                }),
                colors,
                spare: Vec::new(),
            });
        }
        let mut decoder = WebPDecoder::new(Cursor::new(Arc::from(data))).ok()?;
        decoder.set_background_color([0; 4]).ok()?;
        let num_frames = decoder.num_frames() as usize;
        Some(Self {
            size,
            num_frames,
            decoder: Decoder::Fallback(decoder),
            colors,
            spare: Vec::new(),
        })
    }

    fn read_fallback(
        decoder: &mut WebPDecoder<Cursor<Arc<[u8]>>>,
        size: Size,
        spare: &mut Vec<u8>,
        colors: Option<&Colors>,
    ) -> Option<(u64, Vec<u8>)> {
        let mut pixels = std::mem::take(spare);
        pixels.resize(size.bytes, 0);
        let stored = pixels.get_mut(..decoder.output_buffer_size()?)?;
        let decode = AssertUnwindSafe(|| decoder.read_frame(stored));
        let milliseconds = catch_unwind(decode).ok()?.ok()?;
        if !decoder.has_alpha() {
            widen_in_place::<3>(pixels.as_chunks_mut().0);
        }
        if let Some(colors) = colors {
            colors.apply::<4>(&mut pixels);
        }
        Some((shown_for(u64::from(milliseconds) * 1000), pixels))
    }

    fn read(&mut self) -> Option<(u64, Vec<u8>)> {
        match &mut self.decoder {
            Decoder::Fallback(decoder) => {
                Self::read_fallback(decoder, self.size, &mut self.spare, self.colors.as_ref())
            }
            Decoder::Fast(fast) => {
                let frame = fast.frames.get(fast.index)?;
                let payload = &fast.data[frame.offset..frame.offset + frame.len];
                let canvas_w = self.size.width as usize;
                let canvas_h = self.size.height as usize;
                let (fx, fy, fw, fh) = (frame.x, frame.y, frame.width, frame.height);
                let full_size = fx == 0 && fy == 0 && fw == canvas_w && fh == canvas_h;
                let direct = !frame.blend && full_size;
                let decoded = if direct {
                    decode_anmf(payload, [fw, fh], &mut fast.canvas)
                } else {
                    decode_anmf(payload, [fw, fh], &mut fast.scratch)
                };
                if decoded.is_none() {
                    let target = fast.index;
                    let data = Arc::clone(&fast.data);
                    let mut fallback = WebPDecoder::new(Cursor::new(data)).ok()?;
                    fallback.set_background_color([0; 4]).ok()?;
                    self.spare.resize(self.size.bytes, 0);
                    let discard = self.spare.get_mut(..fallback.output_buffer_size()?)?;
                    for _ in 0..target {
                        let decode = AssertUnwindSafe(|| fallback.read_frame(discard));
                        catch_unwind(decode).ok()?.ok()?;
                    }
                    let frame = Self::read_fallback(
                        &mut fallback,
                        self.size,
                        &mut self.spare,
                        self.colors.as_ref(),
                    )?;
                    self.decoder = Decoder::Fallback(fallback);
                    return Some(frame);
                }
                if let Some([px, py, pw, ph]) = fast.prev_dispose.take() {
                    if !direct {
                        if px == 0 && py == 0 && pw == canvas_w && ph == canvas_h {
                            fast.canvas.fill(0);
                        } else {
                            for row in py..py + ph {
                                let start = (row * canvas_w + px) * 4;
                                fast.canvas[start..start + pw * 4].fill(0);
                            }
                        }
                    }
                }
                if !direct {
                    if frame.blend {
                        let src_rows = fast.scratch.as_chunks::<4>().0.chunks_exact(fw);
                        for (row_i, src_row) in src_rows.enumerate() {
                            let start = ((fy + row_i) * canvas_w + fx) * 4;
                            let dst_row = fast.canvas[start..start + fw * 4].as_chunks_mut::<4>().0;
                            for (dst, &src) in dst_row.iter_mut().zip(src_row) {
                                blend_pixel(dst, src);
                            }
                        }
                    } else {
                        for (row_i, src_row) in fast.scratch.chunks_exact(fw * 4).enumerate() {
                            let start = ((fy + row_i) * canvas_w + fx) * 4;
                            fast.canvas[start..start + fw * 4].copy_from_slice(src_row);
                        }
                    }
                }
                if frame.dispose {
                    fast.prev_dispose = Some([fx, fy, fw, fh]);
                }
                let delay = frame.delay;
                fast.index += 1;
                let mut pixels = std::mem::take(&mut self.spare);
                pixels.resize(self.size.bytes, 0);
                if fast.has_alpha {
                    pixels.copy_from_slice(&fast.canvas);
                } else {
                    for (dst, &[r, g, b, _]) in pixels
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(fast.canvas.as_chunks::<4>().0)
                    {
                        *dst = [r, g, b, 255];
                    }
                }
                if let Some(colors) = &self.colors {
                    colors.apply::<4>(&mut pixels);
                }
                Some((delay, pixels))
            }
        }
    }

    fn rewind(&mut self) {
        match &mut self.decoder {
            Decoder::Fallback(decoder) => decoder.reset_animation(),
            Decoder::Fast(fast) => {
                fast.index = 0;
                fast.canvas.fill(0);
                fast.prev_dispose = None;
            }
        }
    }

    fn read_all(&mut self) -> Option<Media> {
        let mut frames = Frames::new(self.size);
        let (mut starts, mut duration) = (Vec::new(), 0);
        while let Some((delay, pixels)) = self.read() {
            starts.push(duration);
            duration += delay;
            if duration > MAX_DURATION {
                return None;
            }
            self.spare = frames.push(pixels)?;
        }
        if starts.len() < 2 {
            return None;
        }
        Media::animation(starts, duration, frames)
    }
}

struct Cached {
    film: Option<Film>,
    frames: Frames,
}

impl Cached {
    fn reach(&mut self, index: usize) -> Option<usize> {
        while let Some(film) = &mut self.film
            && self.frames.len() <= index
        {
            let is_last = match film.read() {
                Some((_, pixels)) => {
                    film.spare = self.frames.push(pixels)?;
                    self.frames.len() == film.num_frames
                }
                None => true,
            };
            if is_last {
                let empty = Frames::new(film.size);
                self.film = None;
                self.frames = std::mem::replace(&mut self.frames, empty).finish();
            }
        }
        Some(index.min(self.frames.len().checked_sub(1)?))
    }
}

struct Stream {
    film: Film,
    drawn: usize,
    pixels: Vec<u8>,
}

impl Stream {
    fn reach(&mut self, index: usize) -> Option<&[u8]> {
        if index + 1 < self.drawn {
            self.film.rewind();
            self.drawn = 0;
        }
        let start = self.drawn;
        while self.drawn <= index && self.drawn < self.film.num_frames {
            let Some((_, pixels)) = self.film.read() else {
                self.film.num_frames = self.drawn;
                break;
            };
            self.film.spare = std::mem::replace(&mut self.pixels, pixels);
            self.drawn += 1;
        }
        if self.drawn > start {
            premultiply(&mut self.pixels);
        }
        (self.drawn > 0).then_some(&self.pixels)
    }
}

enum Player {
    Cached(Cached),
    Stream(Stream),
}

pub(super) struct Webp(Mutex<Player>);

impl Webp {
    pub(super) fn take(&self, index: usize) -> Option<Vec<u8>> {
        match &mut *self.0.lock().ok()? {
            Player::Cached(player) => {
                let index = player.reach(index)?;
                Some(player.frames.take(index))
            }
            Player::Stream(stream) => Some(stream.reach(index)?.to_vec()),
        }
    }

    pub(super) fn render(&self, index: usize, out: &mut [u8]) -> Option<()> {
        match &mut *self.0.lock().ok()? {
            Player::Cached(player) => {
                let index = player.reach(index)?;
                player.frames.render(index, out);
            }
            Player::Stream(stream) => out.copy_from_slice(stream.reach(index)?),
        }
        Some(())
    }
}

fn delays(data: &[u8]) -> Option<Vec<u64>> {
    let frames = chunks(data)?.skip_while(|(name, _)| *name != b"ANMF");
    let frames = frames.map_while(|(name, frame)| {
        let &[low, middle, high] = frame.get(12..)?.first_chunk()?;
        let milliseconds = u32::from_le_bytes([low, middle, high, 0]);
        (name == b"ANMF" && frame.len().is_multiple_of(2))
            .then(|| shown_for(u64::from(milliseconds) * 1000))
    });
    Some(frames.collect())
}

pub(super) fn animation(data: &[u8]) -> Option<Media> {
    let mut film = Film::new(data)?;
    let count = film.num_frames;
    let size = film.size;
    if !(2..=MAX_FILM_FRAMES).contains(&count)
        || count.checked_mul(size.bytes / 4)? > MAX_FILM_PIXELS
    {
        return None;
    }
    let Some(delays) = delays(data).filter(|delays| delays.len() == count) else {
        return film.read_all();
    };
    let mut duration = 0;
    let starts = delays.iter().map(|delay| {
        let start = duration;
        duration += delay;
        start
    });
    let starts: Vec<u64> = starts.collect();
    if duration > MAX_DURATION {
        return None;
    }
    let frames = Frames::new(size);
    let player = if count.checked_mul(size.bytes).is_some() && frames.fits(count) {
        let mut player = Cached {
            film: Some(film),
            frames,
        };
        player.reach(0)?;
        Player::Cached(player)
    } else {
        let mut stream = Stream {
            film,
            drawn: 0,
            pixels: Vec::new(),
        };
        stream.reach(0)?;
        Player::Stream(stream)
    };
    Some(Media {
        size,
        starts,
        duration,
        source: Source::Webp(Webp(Mutex::new(player))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MAX_FRAMES, MAX_OUTPUT};
    use image::{AnimationDecoder, Rgba};
    use image_webp::{ColorType, EncoderParams, WebPEncoder};
    use moxcms::ColorProfile;
    use std::thread;

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, count: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as usize % count
        }

        fn is_one_of(&mut self, count: usize) -> bool {
            self.below(count) == 0
        }
    }

    fn chunk(name: &[u8], body: &[u8]) -> Vec<u8> {
        let size = (body.len() as u32).to_le_bytes();
        [name, &size, body, &[0][..body.len() % 2]].concat()
    }

    fn short(value: usize) -> [u8; 3] {
        let [low, middle, high, ..] = value.to_le_bytes();
        [low, middle, high]
    }

    fn picture(rng: &mut Rng, width: usize, height: usize) -> Vec<u8> {
        let (color, depth) = if rng.is_one_of(2) {
            (ColorType::Rgb8, 3)
        } else {
            (ColorType::Rgba8, 4)
        };
        let (shades, change) = (1 + rng.below(30), 1 + rng.below(12));
        let mut pixel = [0; 4];
        let mut pixels = Vec::new();
        for _ in 0..width * height {
            if rng.is_one_of(change) {
                pixel = pixel.map(|_| (rng.below(shades) * 255 / shades) as u8);
                pixel[3] = [0, 255, pixel[3]][rng.below(3)];
            }
            pixels.extend(&pixel[..depth]);
        }
        let mut params = EncoderParams::default();
        params.use_lossy = rng.is_one_of(2);
        params.lossy_quality = rng.below(101) as u8;
        encode(&pixels, width, height, color, params)
    }

    fn encode(
        pixels: &[u8],
        width: usize,
        height: usize,
        color: ColorType,
        params: EncoderParams,
    ) -> Vec<u8> {
        let mut file = Vec::new();
        let mut encoder = WebPEncoder::new(&mut file);
        encoder.set_params(params);
        encoder
            .encode(pixels, width as u32, height as u32, color)
            .unwrap();
        let header = if &file[12..16] == b"VP8X" { 30 } else { 12 };
        file.split_off(header)
    }

    fn frame(rng: &mut Rng, [across, down]: [usize; 2], milliseconds: usize) -> Vec<u8> {
        let is_whole = rng.is_one_of(3);
        let mut side = |side: usize| {
            if is_whole {
                return (0, side);
            }
            let start = rng.below(side.div_ceil(2));
            (start, 1 + rng.below(side - 2 * start))
        };
        let ((left, width), (top, height)) = (side(across), side(down));
        let place = [left, top, width - 1, height - 1, milliseconds].map(short);
        let rules = rng.below(4) as u8;
        let mut body = [place.as_flattened(), &[rules], &picture(rng, width, height)].concat();
        if rng.is_one_of(4) {
            body.extend(chunk(b"MORE", &[7; 5]));
        }
        chunk(b"ANMF", &body)
    }

    fn file(size: [usize; 2], frames: &[Vec<u8>], rng: &mut Rng) -> Vec<u8> {
        let (has_profile, has_alpha) = (rng.is_one_of(3), rng.is_one_of(2));
        let flags = 2 | u8::from(has_alpha) << 4 | u8::from(has_profile) << 5;
        let size = size.map(|side| short(side - 1));
        let header = [&[flags, 0, 0, 0][..], size.as_flattened()].concat();
        let mut body = [&b"WEBP"[..], &chunk(b"VP8X", &header)].concat();
        if has_profile {
            let profile = ColorProfile::new_display_p3().encode().unwrap();
            body.extend(chunk(b"ICCP", &profile));
        }
        body.extend(chunk(b"ANIM", &[rng.below(256) as u8; 6]));
        body.extend(frames.concat());
        if rng.is_one_of(3) {
            body.extend(chunk(b"EXIF", &[3; 9]));
        }
        chunk(b"RIFF", &body)
    }

    fn sample(rng: &mut Rng, most: usize) -> Vec<u8> {
        let size = [1 + rng.below(most), 1 + rng.below(most)];
        let frames = (0..1 + rng.below(6)).map(|_| {
            let milliseconds = [0, 10, 11, 40, 70_000][rng.below(5)];
            frame(rng, size, milliseconds)
        });
        let frames: Vec<_> = frames.collect();
        file(size, &frames, rng)
    }

    fn read_at_once(data: &[u8]) -> Option<Media> {
        let mut decoder = webp::WebPDecoder::new(Cursor::new(data)).ok()?;
        if !decoder.has_animation() {
            return None;
        }
        let (width, height) = decoder.dimensions();
        let size = Size::new(width, height)?;
        decoder.set_background_color(Rgba([0; 4])).ok()?;
        let colors = Colors::of::<4>(&mut decoder);
        let mut frames = Frames::new(size);
        let (mut starts, mut duration) = (Vec::new(), 0);
        let mut decoded = decoder.into_frames();
        while let Ok(Some(Ok(frame))) = catch_unwind(AssertUnwindSafe(|| decoded.next())) {
            let (milliseconds, parts) = frame.delay().numer_denom_ms();
            starts.push(duration);
            duration += shown_for(u64::from(milliseconds) * 1000 / u64::from(parts.max(1)));
            if duration > MAX_DURATION {
                return None;
            }
            let mut pixels = frame.into_buffer().into_raw();
            if let Some(colors) = &colors {
                colors.apply::<4>(&mut pixels);
            }
            frames.push(pixels)?;
        }
        if starts.len() < 2 {
            return None;
        }
        Media::animation(starts, duration, frames)
    }

    fn shown(media: &Media, index: usize) -> Vec<u8> {
        let start = media.starts[index] as f64 / 1e6;
        media.take(start, u32::MAX).unwrap().2
    }

    fn read(media: &Media) -> (usize, bool) {
        let Source::Webp(webp) = &media.source else {
            panic!("read at once")
        };
        let Player::Cached(player) = &*webp.0.lock().unwrap() else {
            panic!("not cached")
        };
        (player.frames.len(), player.film.is_some())
    }

    #[test]
    fn frames_in_any_order_are_those_of_a_file_that_is_read_at_once() {
        let (mut rng, mut played) = (Rng(7), 0);
        for _ in 0..300 {
            let data = sample(&mut rng, 40);
            let expected = read_at_once(&data);
            let media = animation(&data);
            assert_eq!(media.is_some(), expected.is_some());
            let Some((media, expected)) = media.zip(expected) else {
                continue;
            };
            assert_eq!(read(&media), (1, true));
            assert_eq!(media.starts, expected.starts);
            assert_eq!(media.duration, expected.duration);
            let count = media.starts.len();
            thread::scope(|scope| {
                for seed in [rng.below(9999), rng.below(9999)] {
                    let (media, expected) = (&media, &expected);
                    scope.spawn(move || {
                        let mut rng = Rng(seed as u64);
                        for _ in 0..2 * count {
                            let index = rng.below(count);
                            assert!(shown(media, index) == shown(expected, index));
                        }
                    });
                }
            });
            played += 1;
        }
        assert!(played > 150, "{played}");
    }

    #[test]
    fn frames_are_read_when_they_are_asked_for_and_then_kept() {
        let mut rng = Rng(1);
        let frames: Vec<_> = (0..5).map(|_| frame(&mut rng, [9, 7], 40)).collect();
        let data = file([9, 7], &frames, &mut rng);
        let (media, expected) = (animation(&data).unwrap(), read_at_once(&data).unwrap());
        for (index, seen) in [
            (0, (1, true)),
            (2, (3, true)),
            (1, (3, true)),
            (4, (5, false)),
            (0, (5, false)),
        ] {
            assert!(shown(&media, index) == shown(&expected, index));
            assert_eq!(read(&media), seen);
        }
    }

    #[test]
    fn a_cut_file_shows_the_frames_that_are_left() {
        let (mut rng, mut played) = (Rng(5), 0);
        for _ in 0..20 {
            let data = sample(&mut rng, 9);
            for length in 0..data.len() {
                let data = &data[..length];
                let (media, expected) = (animation(data), read_at_once(data));
                assert_eq!(media.is_some(), expected.is_some(), "{length}");
                let Some((media, expected)) = media.zip(expected) else {
                    continue;
                };
                assert_eq!(media.starts, expected.starts);
                assert_eq!(media.duration, expected.duration);
                for index in 0..media.starts.len() {
                    assert!(shown(&media, index) == shown(&expected, index));
                }
                played += 1;
            }
        }
        assert!(played > 1000, "{played}");
    }

    #[test]
    fn a_cut_file_is_read_until_it_is_too_long() {
        let mut rng = Rng(4);
        let frames = [200_000, 100_000, 10, 40, 40].map(|time| frame(&mut rng, [9, 7], time));
        let data = file([9, 7], &frames, &mut rng);
        let data = &data[..data.len() - 1];
        assert!(animation(data).is_none());
        let mut film = Film::new(data).unwrap();
        assert!(film.read_all().is_none());
        assert_eq!(film.read().map(|(delay, _)| delay), Some(40_000));
    }

    #[test]
    fn the_frame_before_a_damaged_one_stays_until_the_end() {
        let (mut rng, mut held) = (Rng(2), 0);
        for _ in 0..1000 {
            let mut data = sample(&mut rng, 12);
            let at = rng.below(data.len());
            data[at] ^= 1 << rng.below(8);
            let (media, expected) = (animation(&data), read_at_once(&data));
            let Some(media) = media else {
                assert!(expected.is_none(), "{at}");
                continue;
            };
            let good = expected
                .as_ref()
                .map_or(1, |expected| expected.starts.len());
            if let Some(expected) = &expected {
                assert!(media.starts.starts_with(&expected.starts));
                assert!(media.duration >= expected.duration);
            }
            let first = shown(&media, 0);
            for index in 0..media.starts.len() {
                let expected = expected
                    .as_ref()
                    .map(|expected| shown(expected, index.min(good - 1)));
                assert!(shown(&media, index) == *expected.as_ref().unwrap_or(&first));
            }
            held += usize::from(media.starts.len() > good);
        }
        assert!(held > 100, "{held}");
    }

    #[test]
    fn a_long_animation_rewinds_and_holds_the_last_good_frame() {
        let size = [3, 1];
        let dot = |left, pixel: [u8; 4], flags, lossy| {
            let place = [left, 0, 0, 0, 20].map(short);
            let mut params = EncoderParams::default();
            params.use_lossy = lossy;
            let data = encode(&pixel, 1, 1, ColorType::Rgba8, params);
            chunk(b"ANMF", &[place.as_flattened(), &[flags], &data].concat())
        };
        for lossy in [false, true] {
            let mut frames = vec![
                dot(0, [200, 0, 0, 128], 2, false),
                dot(0, [0, 110, 0, 128], 1, lossy),
                dot(1, [0, 0, 222, 127], 2, false),
            ];
            let expected = read_at_once(&file(size, &frames, &mut Rng(2))).unwrap();
            frames.resize(MAX_FRAMES + 1, frames[2].clone());
            for broken in [false, true] {
                if broken {
                    let payload = &mut frames[2][24..];
                    assert_eq!(&payload[..4], b"VP8L");
                    payload[8] = 0;
                }
                let media = Media::open(&file(size, &frames, &mut Rng(2))).unwrap();
                assert_eq!(media.starts.len(), frames.len());
                assert_eq!(media.duration, frames.len() as u64 * 20_000);
                for index in [0, 1, MAX_FRAMES, MAX_FRAMES, 0, 2, 1, MAX_FRAMES] {
                    let reference = shown(&expected, index.min(if broken { 1 } else { 2 }));
                    assert_eq!(shown(&media, index), reference);
                    let mut out = [255; 12];
                    media.render(index as f64 / 50.0, &mut out).unwrap();
                    assert_eq!(out.as_slice(), reference);
                }
            }
        }
    }

    #[test]
    fn an_animation_over_the_limits_is_left_to_the_still_reader() {
        let mut rng = Rng(3);
        let one = frame(&mut rng, [1, 1], 11);
        for (count, side, plays) in [
            (MAX_FRAMES, 1, true),
            (MAX_FRAMES + 1, 1, true),
            (MAX_OUTPUT / (512 * 512 * 4), 512, true),
            (MAX_OUTPUT / (512 * 512 * 4) + 1, 512, true),
            (15_000, 1, true),
            (15_001, 1, false),
            (1024, 1024, true),
            (1025, 1024, false),
        ] {
            let data = file([side, side], &vec![one.clone(); count], &mut rng);
            assert_eq!(animation(&data).is_some(), plays, "{count}");
            let expected = if plays { count } else { 1 };
            assert_eq!(Media::open(&data).unwrap().starts.len(), expected);
        }
        let slow = frame(&mut rng, [1, 1], 500);
        assert!(animation(&file([1, 1], &vec![slow; MAX_FRAMES + 1], &mut rng)).is_none());
    }

    #[test]
    fn partial_prev_dispose_before_full_blended_frame_preserves_canvas() {
        let size = [6, 4];
        let full_w = size[0];
        let full_h = size[1];
        let patch = [2, 2, 2, 2];

        let make_frame = |x: usize, y: usize, w: usize, h: usize, pixel: [u8; 4], flags: u8| {
            let pixels = pixel.repeat(w * h);
            let data = encode(&pixels, w, h, ColorType::Rgba8, EncoderParams::default());
            let place = [x / 2, y / 2, w - 1, h - 1, 40].map(short);
            chunk(b"ANMF", &[place.as_flattened(), &[flags], &data].concat())
        };

        let frames = [
            make_frame(0, 0, full_w, full_h, [0, 0, 255, 255], 2),
            make_frame(patch[0], patch[1], patch[2], patch[3], [255, 0, 0, 255], 3),
            make_frame(0, 0, full_w, full_h, [0, 255, 0, 128], 0),
        ];

        let header = [
            &[2u8 | (1 << 4), 0, 0, 0][..],
            [full_w - 1, full_h - 1].map(short).as_flattened(),
        ]
        .concat();
        let mut body = [&b"WEBP"[..], &chunk(b"VP8X", &header)].concat();
        body.extend(chunk(b"ANIM", &[0; 6]));
        body.extend(frames.concat());
        let data = chunk(b"RIFF", &body);

        let mut fast = Film::new(&data).unwrap();
        assert!(matches!(fast.decoder, Decoder::Fast(_)));

        let blue = [0, 0, 255, 255];
        let red = [255, 0, 0, 255];
        let green = [0, 255, 0, 128];
        let mut blended = blue;
        blend_pixel(&mut blended, green);
        assert_eq!(blended[3], 255);
        assert!(blended[2] > 0);

        let (_, frame0) = fast.read().unwrap();
        let (_, frame1) = fast.read().unwrap();
        let (_, frame2) = fast.read().unwrap();

        for y in 0..full_h {
            for x in 0..full_w {
                let in_patch = (patch[0]..patch[0] + patch[2]).contains(&x)
                    && (patch[1]..patch[1] + patch[3]).contains(&y);
                let off = (y * full_w + x) * 4;
                assert_eq!(&frame0[off..off + 4], &blue, "frame 0 ({x}, {y})");
                let expected1 = if in_patch { red } else { blue };
                assert_eq!(&frame1[off..off + 4], &expected1, "frame 1 ({x}, {y})");
                let expected2 = if in_patch { green } else { blended };
                assert_eq!(&frame2[off..off + 4], &expected2, "frame 2 ({x}, {y})");
            }
        }
    }
}
