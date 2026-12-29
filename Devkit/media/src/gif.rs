use super::{MAX_DURATION, MAX_PIXELS, Media, Size, Source, frames::Frames, shown_for};
use std::{array, ops::Range, sync::Mutex};

type Word = [u8; 4];

const MAX_CANVAS_AND_FRAME: usize = 2 * MAX_PIXELS;
const MAX_FILM_FRAMES: usize = 15_000;
const MAX_FILM_PIXELS: usize = 1 << 30;

const EXTENSION: u8 = 0x21;
const CONTROL: u8 = 0xf9;
const IMAGE: u8 = 0x2c;
const BACKGROUND: u8 = 2;
const PREVIOUS: u8 = 3;

const MAX_CODES: usize = 4096;
const MAX_CODE_BITS: usize = 12;
const STEP: usize = 16;
const REF_FLAG: u64 = 1 << 63;
const CLEAR_ENTRY: u64 = u64::MAX;
const EOI_ENTRY: u64 = u64::MAX - 1;
const LEN_STEP: u64 = 1 << 56;

struct Lzw {
    table: Vec<u64>,
    clear: usize,
}

impl Lzw {
    fn new() -> Self {
        Self {
            table: Vec::new(),
            clear: 0,
        }
    }

    fn prepare(&mut self, clear: usize) -> &mut [u64; MAX_CODES] {
        if self.table.is_empty() {
            self.table.resize(MAX_CODES, 0);
        }
        if self.clear != clear {
            for (c, slot) in self.table[..clear].iter_mut().enumerate() {
                *slot = u64::from(c as u8) | (1u64 << 56);
            }
            self.table[clear] = CLEAR_ENTRY;
            self.table[clear + 1] = EOI_ENTRY;
            self.clear = clear;
        }
        self.table.as_mut_slice().try_into().unwrap()
    }
}

struct Patch {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    interlaced: bool,
    dispose: u8,
    delay: u64,
    transparent: Option<u8>,
    palette: Range<usize>,
    code_bits: usize,
    blocks: Range<usize>,
    whole: bool,
}

struct Scan<'a> {
    data: &'a [u8],
    at: usize,
    shared: Range<usize>,
}

impl Scan<'_> {
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let bytes = self.data.get(self.at..)?.first_chunk()?;
        self.at += N;
        Some(*bytes)
    }

    fn palette(&mut self, flags: u8) -> Option<Range<usize>> {
        let start = self.at;
        self.at += if flags & 0x80 == 0 {
            0
        } else {
            6 << (flags & 7)
        };
        (self.at <= self.data.len()).then_some(start..self.at)
    }

    fn blocks(&mut self) -> (Range<usize>, bool) {
        let start = self.at;
        while let Some(&length) = self.data.get(self.at) {
            self.at += 1 + usize::from(length);
            if length == 0 {
                return (start..self.at, true);
            }
        }
        self.at = self.data.len();
        (start..self.at, false)
    }

    fn patch(&mut self) -> Option<Patch> {
        let mut control = [0; 4];
        loop {
            let [kind] = self.bytes()?;
            if kind == EXTENSION {
                let [label] = self.bytes()?;
                let (blocks, _) = self.blocks();
                if label == CONTROL
                    && let Some(&[4, ref fields @ ..]) = self.data[blocks].first_chunk::<5>()
                {
                    control = *fields;
                }
                continue;
            }
            if kind != IMAGE {
                return None;
            }
            let place: [u8; 8] = self.bytes()?;
            let [left, top, width, height] =
                array::from_fn(|at| u16::from_le_bytes([place[2 * at], place[2 * at + 1]]).into());
            let [flags] = self.bytes()?;
            let own = self.palette(flags)?;
            let palette = if own.is_empty() {
                self.shared.clone()
            } else {
                own
            };
            let [code_bits] = self.bytes()?;
            let [rules, low, high, index] = control;
            let (blocks, whole) = self.blocks();
            return Some(Patch {
                left,
                top,
                width,
                height,
                interlaced: flags & 0x40 != 0,
                dispose: rules >> 2 & 7,
                delay: shown_for(u64::from(u16::from_le_bytes([low, high])) * 10_000),
                transparent: (rules & 1 != 0).then_some(index),
                palette,
                code_bits: code_bits.into(),
                blocks,
                whole,
            });
        }
    }
}

impl Patch {
    fn is_drawable(&self, area: usize) -> bool {
        area + self.width * self.height <= MAX_CANVAS_AND_FRAME
            && !self.palette.is_empty()
            && (1..MAX_CODE_BITS).contains(&self.code_bits)
    }

    fn colors(&self, data: &[u8]) -> [u32; 256] {
        let mut colors = [0; 256];
        let palette = data[self.palette.clone()].as_chunks().0;
        for (color, &[red, green, blue]) in colors.iter_mut().zip(palette) {
            *color = u32::from_ne_bytes([red, green, blue, 255]);
        }
        if let Some(index) = self.transparent {
            colors[usize::from(index)] = 0;
        }
        colors
    }

    fn area(&self, height: usize) -> Range<usize> {
        self.top.min(height)..(self.top + self.height).min(height)
    }

    fn rows<'a>(
        &self,
        canvas: &'a mut [Word],
        across: usize,
    ) -> impl Iterator<Item = &'a mut [Word]> {
        let left = self.left.min(across);
        let right = (self.left + self.width).min(across);
        let rows = canvas.chunks_exact_mut(across);
        rows.skip(self.top)
            .take(self.height)
            .map(move |row| &mut row[left..right])
    }

    fn stored(&self, row: usize) -> Range<usize> {
        let line = match row % 8 {
            _ if !self.interlaced => row,
            0 => row / 8,
            4 => self.height.div_ceil(8) + row / 8,
            2 | 6 => self.height.div_ceil(4) + row / 4,
            _ => self.height.div_ceil(2) + row / 2,
        };
        line * self.width..(line + 1) * self.width
    }

    fn draw(
        &self,
        colors: &[u32; 256],
        indexes: &[u8],
        canvas: &mut [Word],
        across: usize,
    ) -> Option<Range<usize>> {
        let opaque = !colors.contains(&0);
        let skip = self.transparent.map(|index| u64::from_ne_bytes([index; 8]));
        let mut first_dirty = usize::MAX;
        let mut last_dirty = 0usize;
        for (row, pixels) in self.rows(canvas, across).enumerate() {
            let stored = self.stored(row);
            let end = stored.end.min(indexes.len());
            let indexes = &indexes[stored.start.min(end)..end];
            let len = pixels.len().min(indexes.len());
            if len == 0 {
                continue;
            }
            let pixels = &mut pixels[..len];
            let indexes = &indexes[..len];
            if opaque {
                let (dst_chunks, dst_rest) = pixels.as_chunks_mut::<4>();
                let (idx_chunks, idx_rest) = indexes.as_chunks::<4>();
                for (dst, &[i0, i1, i2, i3]) in dst_chunks.iter_mut().zip(idx_chunks) {
                    dst[0] = colors[usize::from(i0)].to_ne_bytes();
                    dst[1] = colors[usize::from(i1)].to_ne_bytes();
                    dst[2] = colors[usize::from(i2)].to_ne_bytes();
                    dst[3] = colors[usize::from(i3)].to_ne_bytes();
                }
                for (pixel, &index) in dst_rest.iter_mut().zip(idx_rest) {
                    *pixel = colors[usize::from(index)].to_ne_bytes();
                }
                let y = self.top + row;
                first_dirty = first_dirty.min(y);
                last_dirty = y;
            } else {
                let mut dirty = false;
                let (dst_chunks, dst_rest) = pixels.as_chunks_mut::<8>();
                let (idx_chunks, idx_rest) = indexes.as_chunks::<8>();
                for (dst, idx) in dst_chunks.iter_mut().zip(idx_chunks) {
                    if let Some(skip) = skip
                        && u64::from_ne_bytes(*idx) == skip
                    {
                        continue;
                    }
                    for (pixel, &index) in dst.iter_mut().zip(idx) {
                        let color = colors[usize::from(index)];
                        if color != 0 {
                            *pixel = color.to_ne_bytes();
                            dirty = true;
                        }
                    }
                }
                for (pixel, &index) in dst_rest.iter_mut().zip(idx_rest) {
                    let color = colors[usize::from(index)];
                    if color != 0 {
                        *pixel = color.to_ne_bytes();
                        dirty = true;
                    }
                }
                if dirty {
                    let y = self.top + row;
                    first_dirty = first_dirty.min(y);
                    last_dirty = y;
                }
            }
        }
        (first_dirty != usize::MAX).then_some(first_dirty..last_dirty + 1)
    }
}

fn unpack(packed: &[u8], code_bits: usize, area: usize, out: &mut Vec<u8>, lzw: &mut Lzw) -> usize {
    let needed = area + MAX_CODES + STEP;
    if out.len() < needed {
        out.resize(needed, 0);
    }
    let out = &mut out[..needed];
    let clear = 1 << code_bits;
    let table = lzw.prepare(clear);
    let total_bits = packed.len() * 8;
    let mut bits = code_bits + 1;
    let mut mask = (1 << bits) - 1;
    let mut limit_code = 1 << bits;
    let mut next = clear + 2;
    let mut has_last = false;
    let mut last_at = 0usize;
    let mut last_len = 0usize;
    let mut last_entry = 0u64;
    let mut at = 0usize;
    let mut bit = 0usize;
    let mut buf = 0u64;
    let mut have = 0usize;
    while at < area {
        if have < bits {
            let byte = bit >> 3;
            if byte + 8 <= packed.len() {
                let shift = bit & 7;
                let word: [u8; 8] = packed[byte..byte + 8].try_into().unwrap();
                buf = u64::from_le_bytes(word) >> shift;
                have = 64 - shift;
            } else {
                let rem_bits = total_bits.saturating_sub(bit);
                if rem_bits < bits {
                    break;
                }
                let rest = &packed[byte..];
                let mut word = [0u8; 8];
                word[..rest.len()].copy_from_slice(rest);
                buf = u64::from_le_bytes(word) >> (bit & 7);
                have = rem_bits;
            }
        }
        let code = (buf as usize) & mask;
        buf >>= bits;
        have -= bits;
        bit += bits;
        if code < next {
            let entry = table[code];
            if entry < REF_FLAG {
                let len = (entry >> 56) as usize;
                out[at..at + 8].copy_from_slice(&entry.to_le_bytes());
                let first_byte = entry as u8;
                if has_last && next < MAX_CODES {
                    table[next] = if last_len < 7 {
                        (last_entry + LEN_STEP) | (u64::from(first_byte) << (last_len * 8))
                    } else {
                        REF_FLAG
                            | u64::from(last_at as u32)
                            | (((last_len + 1) as u64) << 32)
                            | (u64::from(last_entry as u8) << 48)
                    };
                    next += 1;
                    if next >= limit_code && bits < MAX_CODE_BITS {
                        bits += 1;
                        mask = (1 << bits) - 1;
                        limit_code = 1 << bits;
                    }
                }
                has_last = true;
                last_at = at;
                last_len = len;
                last_entry = entry;
                at += len;
                continue;
            }
            if entry == CLEAR_ENTRY {
                bits = code_bits + 1;
                mask = (1 << bits) - 1;
                limit_code = 1 << bits;
                next = clear + 2;
                has_last = false;
                continue;
            }
            if entry == EOI_ENTRY {
                break;
            }
            let start = entry as u32 as usize;
            let len = ((entry >> 32) & 0xffff) as usize;
            let first_byte = ((entry >> 48) & 0xff) as u8;
            let (done, rest) = out.split_at_mut(at);
            if len <= 16 && start + 16 <= at {
                let chunk: [u8; 16] = done[start..start + 16].try_into().unwrap();
                rest[..16].copy_from_slice(&chunk);
            } else {
                rest[..len].copy_from_slice(&done[start..start + len]);
            }
            if has_last && next < MAX_CODES {
                table[next] = if last_len < 7 {
                    (last_entry + LEN_STEP) | (u64::from(first_byte) << (last_len * 8))
                } else {
                    REF_FLAG
                        | u64::from(last_at as u32)
                        | (((last_len + 1) as u64) << 32)
                        | (u64::from(last_entry as u8) << 48)
                };
                next += 1;
                if next >= limit_code && bits < MAX_CODE_BITS {
                    bits += 1;
                    mask = (1 << bits) - 1;
                    limit_code = 1 << bits;
                }
            }
            has_last = true;
            last_at = at;
            last_len = len;
            last_entry = u64::from(first_byte);
            at += len;
            continue;
        }
        if code == next && has_last && next < MAX_CODES {
            let len = last_len + 1;
            let first_byte = last_entry as u8;
            let cur_entry = if last_len < 7 {
                let combined = (last_entry + LEN_STEP) | (u64::from(first_byte) << (last_len * 8));
                out[at..at + 8].copy_from_slice(&combined.to_le_bytes());
                table[next] = combined;
                combined
            } else {
                let (done, rest) = out.split_at_mut(at);
                rest[..last_len].copy_from_slice(&done[last_at..last_at + last_len]);
                rest[last_len] = first_byte;
                table[next] = REF_FLAG
                    | u64::from(last_at as u32)
                    | ((len as u64) << 32)
                    | (u64::from(first_byte) << 48);
                u64::from(first_byte)
            };
            next += 1;
            if next >= limit_code && bits < MAX_CODE_BITS {
                bits += 1;
                mask = (1 << bits) - 1;
                limit_code = 1 << bits;
            }
            last_at = at;
            last_len = len;
            last_entry = cur_entry;
            at += len;
            continue;
        }
        break;
    }
    at.min(area)
}

struct Film {
    size: Size,
    data: Vec<u8>,
    patches: Vec<Patch>,
    drawn: usize,
    canvas: Vec<Word>,
    covered: Vec<Word>,
    packed: Vec<u8>,
    indexes: Vec<u8>,
    lzw: Lzw,
}

impl Film {
    fn new(data: &[u8]) -> Option<Self> {
        let mut scan = Scan {
            data,
            at: 0,
            shared: 0..0,
        };
        if !matches!(&scan.bytes()?, b"GIF87a" | b"GIF89a") {
            return None;
        }
        let [w0, w1, h0, h1, flags, _, _] = scan.bytes()?;
        let [width, height] = [[w0, w1], [h0, h1]].map(|side| u16::from_le_bytes(side).into());
        let size = Size::new(width, height)?;
        let area = size.bytes / 4;
        scan.shared = scan.palette(flags)?;
        let (mut patches, mut pixels) = (Vec::new(), 0);
        while let Some(patch) = scan.patch().filter(|patch| patch.is_drawable(area)) {
            pixels += patch.width * patch.height;
            if patches.len() == MAX_FILM_FRAMES || pixels > MAX_FILM_PIXELS {
                return None;
            }
            patches.push(patch);
        }
        let mut film = Self {
            size,
            data: data[..scan.at.min(data.len())].to_vec(),
            patches,
            drawn: 0,
            canvas: Vec::new(),
            covered: Vec::new(),
            packed: Vec::new(),
            indexes: Vec::new(),
            lzw: Lzw::new(),
        };
        let last = film.patches.len().checked_sub(1)?;
        if last != 0 && !film.patches[last].whole && !film.is_complete(last) {
            film.patches.pop();
        }
        film.rewind()?;
        film.canvas = vec![[0; 4]; area];
        Some(film)
    }

    fn rewind(&mut self) -> Option<()> {
        self.drawn = 0;
        self.is_complete(0).then_some(())
    }

    fn is_complete(&mut self, index: usize) -> bool {
        self.unpack(index) == self.patches[index].width * self.patches[index].height
    }

    fn unpack(&mut self, index: usize) -> usize {
        let patch = &self.patches[index];
        self.packed.clear();
        self.packed.reserve(patch.blocks.len());
        let mut blocks = &self.data[patch.blocks.clone()];
        while let Some(length) = blocks.split_off_first() {
            let length = blocks.len().min((*length).into());
            self.packed
                .extend_from_slice(blocks.split_off(..length).unwrap_or_default());
        }
        unpack(
            &self.packed,
            patch.code_bits,
            patch.width * patch.height,
            &mut self.indexes,
            &mut self.lzw,
        )
    }

    fn dispose_last(&mut self) -> Option<Range<usize>> {
        let last = &self.patches[self.drawn.checked_sub(1)?];
        let rows = last.rows(&mut self.canvas, self.size.width as usize);
        match last.dispose {
            BACKGROUND => rows.for_each(|row| row.fill([0; 4])),
            PREVIOUS => {
                let mut covered = self.covered.as_slice();
                rows.for_each(|row| {
                    row.copy_from_slice(covered.split_off(..row.len()).unwrap_or_default())
                });
            }
            _ => return None,
        }
        Some(last.area(self.size.height as usize))
    }

    fn draw(&mut self) -> Range<usize> {
        let (disposed, count) = if self.drawn == 0 {
            let first = &self.patches[0];
            (None, first.width * first.height)
        } else {
            (self.dispose_last(), self.unpack(self.drawn))
        };
        let across = self.size.width as usize;
        let patch = &self.patches[self.drawn];
        if patch.dispose == PREVIOUS {
            self.covered.clear();
            patch
                .rows(&mut self.canvas, across)
                .for_each(|row| self.covered.extend_from_slice(row));
        }
        let dirty = patch.draw(
            &patch.colors(&self.data),
            &self.indexes[..count],
            &mut self.canvas,
            across,
        );
        self.drawn += 1;
        match (disposed, dirty) {
            (Some(old), Some(new)) => old.start.min(new.start)..old.end.max(new.end),
            (Some(old), None) => old,
            (None, Some(new)) => new,
            (None, None) => 0..0,
        }
    }

    fn keep(&mut self, rows: Range<usize>, frames: &mut Frames) -> Option<()> {
        let across = self.size.width as usize;
        let first = (rows.start * across).saturating_sub(2);
        let band = first..(rows.end * across + 2).min(self.canvas.len());
        let partial = !rows.is_empty() && rows.len() <= self.size.height as usize / 2;
        let shown = self.canvas.as_flattened();
        if !partial || !frames.can_push_band(band.len()) || !frames.push_band(shown, band) {
            frames.push_premultiplied_slice(shown, self.drawn < self.patches.len())?;
        }
        Some(())
    }
}

struct Player {
    film: Option<Film>,
    kept: Option<Frames>,
}

impl Player {
    fn reach(&mut self, index: usize) -> Option<()> {
        let Some(film) = &mut self.film else {
            return Some(());
        };
        match &mut self.kept {
            Some(frames) => {
                while frames.len() <= index {
                    let rows = film.draw();
                    film.keep(rows, frames)?;
                }
                if frames.len() == film.patches.len() {
                    self.film = None;
                    self.kept = self.kept.take().map(Frames::finish);
                }
            }
            None => {
                if index + 1 < film.drawn {
                    film.canvas.fill([0; 4]);
                    film.rewind()?;
                }
                while film.drawn <= index {
                    film.draw();
                }
            }
        }
        Some(())
    }

    fn canvas(&self, index: usize) -> Option<&[u8]> {
        let film = self.film.as_ref()?;
        (film.drawn == index + 1).then(|| film.canvas.as_flattened())
    }
}

pub(super) struct Gif(Mutex<Player>);

impl Gif {
    pub(super) fn take(&self, index: usize) -> Option<Vec<u8>> {
        let mut player = self.0.lock().ok()?;
        player.reach(index)?;
        match player.canvas(index) {
            Some(canvas) => Some(canvas.to_vec()),
            None => Some(player.kept.as_ref()?.take(index)),
        }
    }

    #[cfg(test)]
    pub(super) fn kept<T>(&self, read: impl FnOnce(&Frames) -> T) -> T {
        read(self.0.lock().unwrap().kept.as_ref().unwrap())
    }

    pub(super) fn render(&self, index: usize, out: &mut [u8]) -> Option<()> {
        let mut player = self.0.lock().ok()?;
        player.reach(index)?;
        match player.canvas(index) {
            Some(canvas) => out.copy_from_slice(canvas),
            None => player.kept.as_ref()?.render(index, out),
        }
        Some(())
    }
}

pub(super) fn decode(data: &[u8]) -> Option<Media> {
    let film = Film::new(data)?;
    let mut duration = 0;
    let starts = film.patches.iter().map(|patch| {
        let start = duration;
        duration += patch.delay;
        start
    });
    let starts: Vec<u64> = starts.collect();
    let (size, count) = (film.size, starts.len());
    let frames = Frames::new(size);
    let kept = frames.fits(count).then_some(frames);
    (duration <= MAX_DURATION).then(|| Media {
        size,
        starts,
        duration,
        source: Source::Gif(Gif(Mutex::new(Player {
            film: Some(film),
            kept,
        }))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::gif::{DisposalMethod, Encoder, Frame};
    use image::{AnimationDecoder, codecs::gif::GifDecoder};
    use std::io::Cursor;

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, count: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as usize % count
        }

        fn palette(&mut self, most: usize) -> Vec<u8> {
            let count = 3 * (1 + self.below(most));
            (0..count).map(|_| self.below(256) as u8).collect()
        }
    }

    struct Sample {
        across: usize,
        down: usize,
        shared: Vec<u8>,
        frames: Vec<Frame<'static>>,
    }

    impl Sample {
        fn new(rng: &mut Rng) -> Self {
            let (across, down) = (1 + rng.below(40), 1 + rng.below(30));
            let shared = rng.palette(16);
            let count = 1 + rng.below(6);
            let frames = (0..count).map(|_| Self::frame(rng, across, down, &shared));
            let frames = frames.collect();
            Self {
                across,
                down,
                shared,
                frames,
            }
        }

        fn frame(rng: &mut Rng, across: usize, down: usize, shared: &[u8]) -> Frame<'static> {
            let whole = rng.below(3) == 0;
            let (width, height) = if whole {
                (across, down)
            } else {
                (1 + rng.below(across + 4), 1 + rng.below(down + 4))
            };
            let own = (rng.below(2) == 0).then(|| rng.palette(16));
            let colors = own.as_deref().unwrap_or(shared).len() / 3;
            Frame {
                delay: rng.below(9) as u16,
                dispose: [
                    DisposalMethod::Any,
                    DisposalMethod::Keep,
                    DisposalMethod::Background,
                    DisposalMethod::Previous,
                ][rng.below(4)],
                transparent: (rng.below(2) == 0).then(|| rng.below(colors) as u8),
                left: if whole {
                    0
                } else {
                    rng.below(across + 2) as u16
                },
                top: if whole { 0 } else { rng.below(down + 2) as u16 },
                width: width as u16,
                height: height as u16,
                interlaced: rng.below(3) == 0,
                palette: own,
                buffer: (0..width * height)
                    .map(|_| rng.below(colors) as u8)
                    .collect(),
                ..Frame::default()
            }
        }

        fn file(&self) -> Vec<u8> {
            let mut data = Vec::new();
            let (across, down) = (self.across as u16, self.down as u16);
            let mut encoder = Encoder::new(&mut data, across, down, &self.shared).unwrap();
            for frame in &self.frames {
                encoder.write_frame(frame).unwrap();
            }
            drop(encoder);
            data
        }

        fn composed(&self) -> Vec<(u64, Vec<u8>)> {
            let mut canvas = vec![[0; 4]; self.across * self.down];
            let compose = |frame: &Frame<'static>| {
                let below = canvas.clone();
                let palette = frame.palette.as_ref().unwrap_or(&self.shared);
                let (width, height) = (usize::from(frame.width), usize::from(frame.height));
                let passes = [(0, 8), (4, 8), (2, 4), (1, 2)];
                let laced = passes
                    .iter()
                    .flat_map(|&(first, step)| (first..height).step_by(step));
                let rows: Vec<usize> = if frame.interlaced {
                    laced.collect()
                } else {
                    (0..height).collect()
                };
                let mut covered = Vec::new();
                for (at, &index) in frame.buffer.iter().enumerate() {
                    let x = usize::from(frame.left) + at % width;
                    let y = usize::from(frame.top) + rows[at / width];
                    if x < self.across && y < self.down {
                        let at = y * self.across + x;
                        covered.push(at);
                        if frame.transparent != Some(index) {
                            let color = &palette[3 * usize::from(index)..][..3];
                            canvas[at] = [color[0], color[1], color[2], 255];
                        }
                    }
                }
                let shown = canvas.concat();
                match frame.dispose {
                    DisposalMethod::Background => {
                        covered.into_iter().for_each(|at| canvas[at] = [0; 4]);
                    }
                    DisposalMethod::Previous => canvas = below,
                    _ => {}
                }
                (shown_for(u64::from(frame.delay) * 10_000), shown)
            };
            self.frames.iter().map(compose).collect()
        }
    }

    fn assert_plays(media: &Media, expected: &[(u64, Vec<u8>)]) {
        assert_eq!(media.starts.len(), expected.len());
        for pass in 0..2 {
            let mut start = 0;
            for (&at, (delay, pixels)) in media.starts.iter().zip(expected) {
                assert_eq!(at, start);
                let (_, _, taken) = media.take(at as f64 / 1e6, u32::MAX).unwrap();
                assert!(taken == *pixels, "pass {pass}, {at}");
                start += delay;
            }
            assert_eq!(media.duration, start);
        }
    }

    fn player<T>(media: &Media, read: impl FnOnce(&Player) -> T) -> T {
        let Source::Gif(gif) = &media.source else {
            panic!("not a GIF")
        };
        read(&gif.0.lock().unwrap())
    }

    #[test]
    fn small_updates_restore_previous_and_clear_background_before_the_next_frame() {
        let frame = |(top, height, dispose)| Frame {
            width: 32,
            height,
            top,
            dispose,
            buffer: (0..32 * height)
                .map(|i| if height == 48 { (i / 4 % 2) as u8 } else { 1 })
                .collect(),
            ..Frame::default()
        };
        let frames = [
            (0, 48, DisposalMethod::Keep),
            (2, 2, DisposalMethod::Keep),
            (5, 2, DisposalMethod::Previous),
            (9, 2, DisposalMethod::Background),
            (12, 1, DisposalMethod::Keep),
            (0, 1, DisposalMethod::Previous),
            (47, 2, DisposalMethod::Background),
            (46, 2, DisposalMethod::Keep),
        ];
        let sample = Sample {
            across: 32,
            down: 48,
            shared: vec![0, 0, 0, 255, 128, 0],
            frames: frames.map(frame).into(),
        };
        assert_plays(&decode(&sample.file()).unwrap(), &sample.composed());
    }

    #[test]
    fn every_valid_file_shows_the_frames_it_was_made_of() {
        let mut rng = Rng(7);
        for _ in 0..600 {
            let sample = Sample::new(&mut rng);
            let (file, composed) = (sample.file(), sample.composed());
            assert_plays(&decode(&file).unwrap(), &composed);
            let from_file = decode(&file).unwrap();
            if let Source::Gif(gif) = &from_file.source {
                gif.0.lock().unwrap().kept = None;
            }
            assert_plays(&from_file, &composed);
        }
    }

    #[test]
    fn every_palette_size_and_run_length_is_read_back() {
        let mut rng = Rng(3);
        for colors in [2, 3, 5, 16, 17, 64, 200, 256] {
            for run in [1, 4, 60, 5000] {
                let mut index = 0;
                let mut next = || {
                    if rng.below(run) == 0 {
                        index = rng.below(colors) as u8;
                    }
                    index
                };
                let sample = Sample {
                    across: 200,
                    down: 120,
                    shared: (0..3 * colors).map(|at| (at * 7) as u8).collect(),
                    frames: vec![Frame {
                        width: 200,
                        height: 120,
                        buffer: (0..200 * 120).map(|_| next()).collect(),
                        ..Frame::default()
                    }],
                };
                assert_plays(&decode(&sample.file()).unwrap(), &sample.composed());
            }
        }
    }

    fn reference(data: &[u8]) -> Vec<Vec<u8>> {
        let Ok(decoder) = GifDecoder::new(Cursor::new(data)) else {
            return Vec::new();
        };
        let mut duration = 0;
        let frames = decoder.into_frames().map_while(Result::ok).map(|frame| {
            duration += shown_for(u64::from(frame.delay().numer_denom_ms().0 * 1000));
            frame.into_buffer().into_raw()
        });
        let frames = frames.collect();
        if duration > MAX_DURATION {
            Vec::new()
        } else {
            frames
        }
    }

    #[test]
    fn a_damaged_file_plays_at_least_as_far_as_the_reference() {
        let (mut rng, mut shown) = (Rng(11), 0);
        for _ in 0..600 {
            let mut data = Sample::new(&mut rng).file();
            let at = 13 + rng.below(data.len() - 13);
            if rng.below(2) == 0 {
                data.truncate(at);
            } else {
                data[at] ^= 1 << rng.below(8);
            }
            let expected = reference(&data);
            let Some(media) = decode(&data) else {
                assert!(expected.is_empty());
                continue;
            };
            shown += 1;
            assert!(media.starts.len() >= expected.len());
            for (&at, pixels) in media.starts.iter().zip(&expected) {
                let (_, _, taken) = media.take(at as f64 / 1e6, u32::MAX).unwrap();
                assert!(taken == *pixels, "{at}");
            }
            media.take(media.duration as f64 / 1e6, u32::MAX).unwrap();
        }
        assert!((100..600).contains(&shown), "{shown}");
    }

    #[test]
    fn a_frame_far_larger_than_the_picture_is_refused() {
        let mut data = include_bytes!("../fixtures/sample.gif").to_vec();
        assert!(decode(&data).is_some());
        let at = data.windows(2).position(|pair| pair == [0, 0x2c]).unwrap() + 2;
        data[at + 4..at + 8].fill(255);
        assert!(decode(&data).is_none());
    }

    fn film(count: usize, side: usize) -> Sample {
        let frame = |at: usize| Frame {
            width: side as u16,
            height: side as u16,
            delay: 2,
            buffer: vec![(at % 3) as u8; side * side].into(),
            ..Frame::default()
        };
        Sample {
            across: side,
            down: side,
            shared: vec![255, 0, 0, 0, 255, 0, 0, 0, 255],
            frames: (0..count).map(frame).collect(),
        }
    }

    #[test]
    fn first_draw_reuses_the_indexes_checked_on_open() {
        let sample = film(1, 8);
        let data = sample.file();
        for cut in [0, 2] {
            let mut opened = Film::new(&data[..data.len() - cut]).unwrap();
            opened.packed.clear();
            opened.draw();
            assert!(opened.packed.is_empty());
            assert_eq!(opened.canvas.as_flattened(), sample.composed()[0].1);
        }
        assert!(Film::new(&data[..data.len() - 5]).is_none());
    }

    #[test]
    fn frames_are_read_when_they_are_asked_for_and_then_kept() {
        let sample = film(5, 4);
        let (media, expected) = (decode(&sample.file()).unwrap(), sample.composed());
        let read = |media: &Media| {
            player(media, |player| {
                (player.kept.as_ref().unwrap().len(), player.film.is_some())
            })
        };
        assert_eq!(read(&media), (0, true));
        for (index, seen) in [
            (0, (1, true)),
            (2, (3, true)),
            (1, (3, true)),
            (4, (5, false)),
        ] {
            let (_, _, taken) = media.take(index as f64 / 50., u32::MAX).unwrap();
            assert!(taken == expected[index].1);
            assert_eq!(read(&media), seen);
        }
        assert_plays(&media, &expected);
    }

    #[test]
    fn a_film_that_does_not_fit_in_memory_plays_from_the_file() {
        for (count, side) in [(crate::MAX_FRAMES + 1, 2), (70, 1000)] {
            let sample = film(count, side);
            let media = decode(&sample.file()).unwrap();
            assert!(player(&media, |player| player.kept.is_none()));
            let mut buffer = vec![9; side * side * 4];
            for index in [0, 1, 0, count - 1, count - 1, 3, 2, 4] {
                media.render(index as f64 / 50., &mut buffer).unwrap();
                let color = &sample.shared[index % 3 * 3..][..3];
                assert!(
                    buffer
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .all(|pixel| pixel[..3] == *color)
                );
                assert_eq!(
                    player(&media, |player| player.film.as_ref().unwrap().drawn),
                    index + 1
                );
            }
        }
    }

    #[test]
    fn a_last_frame_that_is_cut_off_is_left_out() {
        let sample = film(3, 8);
        let data = sample.file();
        let composed = sample.composed();
        for (cut, count) in [(1, 3), (2, 3), (5, 2), (12, 2)] {
            let media = decode(&data[..data.len() - cut]).unwrap();
            assert_plays(&media, &composed[..count]);
        }
    }

    #[test]
    fn films_have_limits() {
        assert!(decode(&film(MAX_FILM_FRAMES + 1, 1).file()).is_none());
        let frame = film(1, 1).file();
        let (header, rest) = frame.split_at(13 + 12);
        let one = &rest[..rest.len() - 1];
        let blocks = |count: usize| [header, &one.repeat(count)].concat();
        assert_eq!(
            decode(&blocks(MAX_FILM_FRAMES)).unwrap().starts.len(),
            MAX_FILM_FRAMES
        );
        let mut wide = one.to_vec();
        let place = wide.iter().position(|&byte| byte == IMAGE).unwrap() + 5;
        wide[place..place + 4].copy_from_slice(&[0, 16, 0, 16]);
        let enough = MAX_FILM_PIXELS / (4096 * 4096);
        for (count, opens) in [(enough - 1, true), (enough, false)] {
            let data = [header, one, &wide.repeat(count)].concat();
            assert_eq!(decode(&data).is_some(), opens, "{count}");
        }
    }

    #[test]
    fn a_damaged_frame_keeps_the_picture_below_it() {
        let sample = film(3, 8);
        let mut data = sample.file();
        let frames: Vec<usize> = data
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| *pair == [0, IMAGE])
            .map(|(at, _)| at + 1)
            .collect();
        let packed = frames[1] + 12;
        data[packed] = 0xff;
        let media = decode(&data).unwrap();
        let pixels: Vec<_> = [0., 0.02, 0.04]
            .map(|at| media.take(at, u32::MAX).unwrap().2)
            .into();
        let composed = sample.composed();
        assert!(pixels[0] == composed[0].1 && pixels[2] == composed[2].1);
        assert!(pixels[1] != composed[1].1 && pixels[1].ends_with(&composed[0].1[..4]));
        data.copy_within(packed..packed + 1, frames[0] + 12);
        assert!(decode(&data).is_none());
    }

    #[test]
    fn changing_code_bits_and_boundary_lzw_lengths_match_reference() {
        let mut pattern = Vec::new();
        for run in 1..=20usize {
            let color = (run % 2) as u8;
            pattern.extend(std::iter::repeat_n(color, run));
        }
        let width = 37usize;
        let height = 29usize;
        let mut wide = Vec::with_capacity(width * height);
        while wide.len() < width * height {
            wide.extend_from_slice(&pattern);
        }
        wide.truncate(width * height);

        let palette = |count: usize, seed: usize| -> Vec<u8> {
            (0..count * 3)
                .map(|i| ((i * 29 + seed * 17) % 256) as u8)
                .collect()
        };
        let frames = vec![
            Frame {
                width: width as u16,
                height: height as u16,
                palette: Some(palette(2, 1)),
                buffer: wide.iter().map(|&b| b % 2).collect::<Vec<_>>().into(),
                ..Frame::default()
            },
            Frame {
                width: width as u16,
                height: height as u16,
                palette: Some(palette(256, 2)),
                buffer: (0..width * height)
                    .map(|i| ((i / 7 + (i % 13)) % 256) as u8)
                    .collect::<Vec<_>>()
                    .into(),
                ..Frame::default()
            },
            Frame {
                width: width as u16,
                height: height as u16,
                palette: Some(palette(4, 3)),
                buffer: wide
                    .iter()
                    .enumerate()
                    .map(|(i, &b)| (b + (i / 11) as u8) % 4)
                    .collect::<Vec<_>>()
                    .into(),
                ..Frame::default()
            },
            Frame {
                width: width as u16,
                height: height as u16,
                palette: Some(palette(16, 4)),
                buffer: (0..width * height)
                    .map(|i| ((i / 6) % 16) as u8)
                    .collect::<Vec<_>>()
                    .into(),
                ..Frame::default()
            },
        ];
        let sample = Sample {
            across: width,
            down: height,
            shared: palette(2, 0),
            frames,
        };
        let file = sample.file();
        let expected = sample.composed();
        assert_plays(&decode(&file).unwrap(), &expected);
        let uncached = decode(&file).unwrap();
        if let Source::Gif(gif) = &uncached.source {
            gif.0.lock().unwrap().kept = None;
        }
        assert_plays(&uncached, &expected);
    }

    #[test]
    fn transparent_deltas_all_transparent_frames_and_odd_widths_match_reference() {
        for (w, h) in [(13usize, 17usize), (15, 24), (31, 40)] {
            let shared: Vec<u8> = (0..16 * 3).map(|i| ((i * 41 + 9) % 256) as u8).collect();
            let base: Vec<u8> = (0..w * h).map(|i| (i % 15) as u8).collect();
            let all_transparent = vec![15u8; w * h];
            let mut single_edge_pixels = vec![15u8; w * h];
            single_edge_pixels[w - 1] = 3;
            single_edge_pixels[(h - 1) * w + w - 1] = 7;
            let mut middle_band = vec![15u8; w * h];
            for x in 0..w {
                middle_band[(h / 2) * w + x] = ((x + 2) % 15) as u8;
            }
            let sample = Sample {
                across: w,
                down: h,
                shared,
                frames: vec![
                    Frame {
                        width: w as u16,
                        height: h as u16,
                        dispose: DisposalMethod::Keep,
                        buffer: base.into(),
                        ..Frame::default()
                    },
                    Frame {
                        width: w as u16,
                        height: h as u16,
                        transparent: Some(15),
                        dispose: DisposalMethod::Keep,
                        buffer: all_transparent.clone().into(),
                        ..Frame::default()
                    },
                    Frame {
                        width: w as u16,
                        height: h as u16,
                        transparent: Some(15),
                        interlaced: true,
                        dispose: DisposalMethod::Previous,
                        buffer: middle_band.clone().into(),
                        ..Frame::default()
                    },
                    Frame {
                        width: w as u16,
                        height: h as u16,
                        transparent: Some(15),
                        dispose: DisposalMethod::Background,
                        buffer: single_edge_pixels.into(),
                        ..Frame::default()
                    },
                    Frame {
                        width: w as u16,
                        height: h as u16,
                        transparent: Some(15),
                        dispose: DisposalMethod::Keep,
                        buffer: all_transparent.into(),
                        ..Frame::default()
                    },
                    Frame {
                        width: w as u16,
                        height: h as u16,
                        transparent: Some(15),
                        dispose: DisposalMethod::Keep,
                        buffer: middle_band.into(),
                        ..Frame::default()
                    },
                ],
            };
            let file = sample.file();
            let expected = sample.composed();
            assert_plays(&decode(&file).unwrap(), &expected);
        }
        let one = film(1, 13);
        let data = one.file();
        let expected = one.composed();
        assert_plays(&decode(&data[..data.len() - 1]).unwrap(), &expected);
    }

    #[test]
    fn code_bits_one_grows_code_width_like_reference() {
        fn push_bits(out: &mut Vec<u8>, acc: &mut u32, used: &mut u32, code: u16, bits: u32) {
            *acc |= u32::from(code) << *used;
            *used += bits;
            while *used >= 8 {
                out.push(*acc as u8);
                *acc >>= 8;
                *used -= 8;
            }
        }

        fn encode_lzw_one(codes: &[(u16, u32)]) -> Vec<u8> {
            let (mut out, mut acc, mut used) = (Vec::new(), 0u32, 0u32);
            for &(code, bits) in codes {
                push_bits(&mut out, &mut acc, &mut used, code, bits);
            }
            if used > 0 {
                out.push(acc as u8);
            }
            out
        }

        fn build_gif(width: u16, height: u16, code_bits: u8, frames: &[Vec<u8>]) -> Vec<u8> {
            let mut data = Vec::new();
            data.extend_from_slice(b"GIF89a");
            data.extend_from_slice(&width.to_le_bytes());
            data.extend_from_slice(&height.to_le_bytes());
            data.extend_from_slice(&[0x80, 0, 0]);
            data.extend_from_slice(&[0, 0, 0, 255, 255, 255]);
            for packed in frames {
                data.push(IMAGE);
                data.extend_from_slice(&[0, 0, 0, 0]);
                data.extend_from_slice(&width.to_le_bytes());
                data.extend_from_slice(&height.to_le_bytes());
                data.extend_from_slice(&[0, code_bits]);
                for chunk in packed.chunks(255) {
                    data.push(chunk.len() as u8);
                    data.extend_from_slice(chunk);
                }
                data.push(0);
            }
            data.push(0x3b);
            data
        }

        let first = encode_lzw_one(&[
            (2, 2),
            (0, 2),
            (1, 2),
            (4, 3),
            (5, 3),
            (6, 3),
            (8, 4),
            (7, 4),
            (8, 4),
            (2, 4),
            (1, 2),
            (0, 2),
            (4, 3),
            (5, 3),
            (6, 3),
            (7, 4),
            (3, 4),
        ]);
        let second = encode_lzw_one(&[
            (0, 2),
            (0, 2),
            (4, 3),
            (6, 3),
            (7, 3),
            (8, 4),
            (9, 4),
            (10, 4),
            (1, 4),
            (0, 4),
            (1, 4),
            (3, 4),
        ]);
        let data = build_gif(8, 4, 1, &[first.clone(), second]);
        let expected = reference(&data);
        assert_eq!(expected.len(), 2);
        let media = decode(&data).unwrap();
        assert_eq!(media.starts.len(), 2);
        for (&at, pixels) in media.starts.iter().zip(&expected) {
            let (_, _, taken) = media.take(at as f64 / 1e6, u32::MAX).unwrap();
            assert_eq!(taken, *pixels, "{at}");
        }
        let uncached = decode(&data).unwrap();
        if let Source::Gif(gif) = &uncached.source {
            gif.0.lock().unwrap().kept = None;
        }
        for (&at, pixels) in uncached.starts.iter().zip(&expected) {
            let (_, _, taken) = uncached.take(at as f64 / 1e6, u32::MAX).unwrap();
            assert_eq!(taken, *pixels, "uncached {at}");
        }
        assert!(decode(&build_gif(8, 4, 0, std::slice::from_ref(&first))).is_none());
        assert!(
            decode(&build_gif(
                8,
                4,
                MAX_CODE_BITS as u8,
                std::slice::from_ref(&first)
            ))
            .is_none()
        );
    }
}
