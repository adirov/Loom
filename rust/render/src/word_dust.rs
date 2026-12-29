use crate::{Frame, geometry::Affine, list::Error, runtime::Size};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    hash::{BuildHasherDefault, Hasher},
};

pub const SIDE: f64 = 10. / 9.;
pub const MAX_SPECKS: usize = 6001;
pub const MAX_STREAMS: usize = 32;
const MAX_TOTAL_SEEDS: usize = 16_384;
const MAX_CLOUD_ENTRIES: usize = 128;
const MAX_CLOUD_SPECKS: usize = 32_768;

#[derive(Default)]
struct DustHash(u64);

impl Hasher for DustHash {
    fn finish(&self) -> u64 {
        let mut h = self.0;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^ (h >> 33)
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for chunk in bytes.chunks_exact(8) {
            let w = u64::from_le_bytes([
                chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
            ]);
            h = (h ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        let rem = bytes.chunks_exact(8).remainder();
        if !rem.is_empty() {
            let mut w = 0u64;
            for (i, &b) in rem.iter().enumerate() {
                w |= u64::from(b) << (i * 8);
            }
            h = (h ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = h;
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0 ^ value).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_u32(&mut self, value: u32) {
        self.write_u64(u64::from(value));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct CloudKey {
    stream: u64,
    width: u64,
    height: u64,
    rate: u64,
    time: u64,
    color_a: u64,
    opacity: u64,
    rgb: u32,
}

#[derive(Clone, Copy)]
struct LocalSpeck {
    lx: f64,
    ly: f64,
    color: u32,
}

#[derive(Default)]
struct CloudCache {
    index: HashMap<CloudKey, (u32, u32), BuildHasherDefault<DustHash>>,
    specks: Vec<LocalSpeck>,
}

impl CloudCache {
    fn emit<T>(
        &self,
        key: &CloudKey,
        word: Frame,
        dots: &mut Vec<T>,
        make: impl Fn(f64, f64, u32) -> T,
    ) -> Option<usize> {
        let &(start, count) = self.index.get(key)?;
        let start = start as usize;
        let cached = &self.specks[start..start + count as usize];
        dots.reserve(cached.len());
        let wx = word.x;
        let wy = word.y;
        for &speck in cached {
            let x = wx + speck.lx;
            let y = wy + speck.ly;
            dots.push(make(x, y, speck.color));
        }
        Some(cached.len())
    }

    fn begin_insert(&mut self, needed: usize) -> usize {
        if self.index.len() >= MAX_CLOUD_ENTRIES || self.specks.len() + needed > MAX_CLOUD_SPECKS {
            self.index.clear();
            self.specks.clear();
        }
        self.specks.reserve(needed.min(MAX_CLOUD_SPECKS));
        self.specks.len()
    }

    fn finish_insert(&mut self, key: CloudKey, start: usize) {
        let count = self.specks.len() - start;
        if count <= MAX_CLOUD_SPECKS {
            self.index.insert(key, (start as u32, count as u32));
        } else {
            self.specks.truncate(start);
        }
    }
}

pub struct Random(u64);

impl Random {
    pub fn new(stream: u64, number: i64) -> Self {
        Self(
            stream.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (number as u64).wrapping_mul(0xd1b5_4a32_d192_ed03),
        )
    }

    pub fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / 9007199254740992.
    }
}

#[derive(Clone, Copy)]
struct Seed {
    u0: f64,
    u1: f64,
    vel: f64,
    base_alpha: f64,
    sin: f64,
    cos: f64,
}

impl Seed {
    #[inline]
    fn new(stream: u64, number: i64) -> Self {
        let mut random = Random::new(stream, number);
        let u0 = random.unit();
        let u1 = random.unit();
        let angle = random.unit() * std::f64::consts::TAU;
        let vel = (random.unit() * 2. - 1.) * 10.;
        let base_alpha = random.unit() + 0.5;
        let (sin, cos) = angle.sin_cos();
        Self {
            u0,
            u1,
            vel,
            base_alpha,
            sin,
            cos,
        }
    }

    #[inline(always)]
    fn unit_vector(&self) -> (f64, f64) {
        (self.sin, self.cos)
    }
}

#[derive(Default)]
struct StreamRing {
    start: i64,
    seeds: VecDeque<Seed>,
}

#[derive(Default)]
struct SeedCache {
    streams: Vec<StreamRing>,
    total: usize,
}

impl SeedCache {
    fn clear_others(&mut self, keep: usize) {
        for (index, ring) in self.streams.iter_mut().enumerate() {
            if index != keep && !ring.seeds.is_empty() {
                self.total -= ring.seeds.len();
                ring.seeds.clear();
            }
        }
    }

    fn prepare(
        &mut self,
        stream: u64,
        from: i64,
        last: i64,
    ) -> (&mut VecDeque<Seed>, usize, usize) {
        let index = (stream - 1) as usize;
        if self.streams.len() <= index {
            self.streams.resize_with(index + 1, StreamRing::default);
        }
        let needed = (last - from + 1) as usize;
        let ring = &self.streams[index];
        let extra = if ring.seeds.is_empty() {
            needed
        } else {
            let ring_end = ring.start.saturating_add(ring.seeds.len() as i64);
            if last < ring.start.saturating_sub(1) || from > ring_end {
                needed.saturating_sub(ring.seeds.len())
            } else {
                let front = ring.start.saturating_sub(from).max(0) as usize;
                let back = (last + 1).saturating_sub(ring_end).max(0) as usize;
                (ring.seeds.len() + front + back)
                    .min(MAX_SPECKS)
                    .saturating_sub(ring.seeds.len())
            }
        };
        if self.total + extra > MAX_TOTAL_SEEDS {
            self.clear_others(index);
        }
        let ring = &mut self.streams[index];
        if ring.seeds.is_empty() {
            ring.start = from;
            ring.seeds.reserve(needed);
            for number in from..=last {
                ring.seeds.push_back(Seed::new(stream, number));
            }
            self.total += needed;
            return (&mut ring.seeds, 0, needed);
        }
        let ring_end = ring.start.saturating_add(ring.seeds.len() as i64);
        if last < ring.start.saturating_sub(1) || from > ring_end {
            self.total -= ring.seeds.len();
            ring.seeds.clear();
            ring.start = from;
            ring.seeds.reserve(needed);
            for number in from..=last {
                ring.seeds.push_back(Seed::new(stream, number));
            }
            self.total += needed;
            return (&mut ring.seeds, 0, needed);
        }
        if from < ring.start {
            let prepend = (ring.start - from) as usize;
            if ring.seeds.len() + prepend > MAX_SPECKS {
                let drop = ring.seeds.len() + prepend - MAX_SPECKS;
                let keep = ring.seeds.len().saturating_sub(drop);
                self.total -= ring.seeds.len() - keep;
                ring.seeds.truncate(keep);
            }
            for number in (from..ring.start).rev() {
                ring.seeds.push_front(Seed::new(stream, number));
            }
            self.total += prepend;
            ring.start = from;
        }
        let ring_end = ring.start + ring.seeds.len() as i64;
        if last >= ring_end {
            let append = (last - ring_end + 1) as usize;
            if ring.seeds.len() + append > MAX_SPECKS {
                let drop = ring.seeds.len() + append - MAX_SPECKS;
                ring.seeds.drain(..drop);
                self.total -= drop;
                ring.start += drop as i64;
            }
            for number in ring_end..=last {
                ring.seeds.push_back(Seed::new(stream, number));
            }
            self.total += append;
        }
        let offset = (from - ring.start) as usize;
        (&mut ring.seeds, offset, needed)
    }
}

thread_local! {
    static SEEDS: RefCell<SeedCache> = RefCell::new(SeedCache::default());
    static CLOUDS: RefCell<CloudCache> = RefCell::new(CloudCache::default());
}

#[inline]
pub fn twinkle(age: f64) -> f64 {
    if age < 0.25 {
        0.
    } else if age < 0.5 {
        (age - 0.25) * 4.
    } else {
        1. - (age - 0.5) * 4.
    }
}

#[inline]
pub fn area(word: Frame) -> f64 {
    (word.width - 4.) * (word.height - 4.)
}

fn for_each_seed_slice<E>(
    seeds: &mut VecDeque<Seed>,
    offset: usize,
    count: usize,
    from: i64,
    mut visit: impl FnMut(&mut [Seed], i64) -> Result<(), E>,
) -> Result<(), E> {
    let (a, b) = seeds.as_mut_slices();
    let end = offset + count;
    if end <= a.len() {
        visit(&mut a[offset..end], from)
    } else if offset >= a.len() {
        visit(&mut b[offset - a.len()..end - a.len()], from)
    } else {
        let first_len = a.len() - offset;
        visit(&mut a[offset..], from)?;
        visit(&mut b[..count - first_len], from + first_len as i64)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn emit_identity_inside<T>(
    word: Frame,
    stream: u64,
    rate: f64,
    time: f64,
    rgb: u32,
    color_a: f64,
    opacity: f64,
    dots: &mut Vec<T>,
    make: impl Fn(f64, f64, u32) -> T,
) -> Result<usize, Error> {
    let births = area(word) * rate;
    let last = (time * births).floor() as i64;
    let first = ((time - 1.) * births).floor() as i64;
    if first >= last {
        return Ok(0);
    }
    if last.saturating_sub(first) > MAX_SPECKS as i64 {
        return Err(Error::Limit);
    }
    let key = CloudKey {
        stream,
        width: word.width.to_bits(),
        height: word.height.to_bits(),
        rate: rate.to_bits(),
        time: time.to_bits(),
        color_a: color_a.to_bits(),
        opacity: opacity.to_bits(),
        rgb,
    };
    if let Some(emitted) = CLOUDS.with_borrow(|cache| cache.emit(&key, word, dots, &make)) {
        return Ok(emitted);
    }
    let from = first + 1;
    let count = (last - first) as usize;
    dots.reserve(count);
    let span_w = word.width - 4.;
    let span_h = word.height - 4.;
    let word_right = word.x + word.width;
    let word_bottom = word.y + word.height;
    let before = dots.len();
    let base_x = word.x + 2.;
    let base_y = word.y + 2.;
    let half_side = SIDE / 2.;
    CLOUDS.with_borrow_mut(|clouds| {
        let start = clouds.begin_insert(count);
        let mut run_slice = |slice: &mut [Seed], start_num: i64| {
            let mut number = start_num;
            for seed in slice.iter() {
                let age = time - number as f64 / births;
                number += 1;
                let alpha = (seed.base_alpha + twinkle(age)).min(1.);
                if alpha <= 0. {
                    continue;
                }
                let left = base_x + seed.u0 * span_w;
                let top = base_y + seed.u1 * span_h;
                let travel = seed.vel * age;
                let (sin, cos) = seed.unit_vector();
                let x = left + cos * travel - half_side;
                let y = top + sin * travel - half_side;
                if x >= word.x && y >= word.y && x + SIDE <= word_right && y + SIDE <= word_bottom {
                    let ink = rgb | u32::from((color_a * (alpha * opacity) * 255.).round() as u8);
                    dots.push(make(x, y, ink));
                    clouds.specks.push(LocalSpeck {
                        lx: x - word.x,
                        ly: y - word.y,
                        color: ink,
                    });
                }
            }
            Ok::<(), Error>(())
        };
        let res = if stream >= 1 && stream <= MAX_STREAMS as u64 {
            SEEDS.with_borrow_mut(|cache| {
                let (seeds, offset, count) = cache.prepare(stream, from, last);
                for_each_seed_slice(seeds, offset, count, from, |slice, start_num| {
                    run_slice(slice, start_num)
                })
            })
        } else {
            let mut err = Ok(());
            for number in from..=last {
                let mut seed = Seed::new(stream, number);
                if let Err(e) = run_slice(std::slice::from_mut(&mut seed), number) {
                    err = Err(e);
                    break;
                }
            }
            err
        };
        if res.is_ok() {
            clouds.finish_insert(key, start);
        } else {
            clouds.specks.truncate(start);
        }
        res
    })?;
    Ok(dots.len() - before)
}

pub fn specks(
    word: Frame,
    stream: u64,
    rate: f64,
    time: f64,
    mut draw: impl FnMut(f64, f64, f64) -> Result<(), Error>,
) -> Result<(), Error> {
    let births = area(word) * rate;
    HostedWord {
        rect: [word.x + 2., word.y + 2., word.width - 4., word.height - 4.],
        births,
        stream,
        from: f64::NEG_INFINITY,
        until: f64::INFINITY,
    }.specks(time, |x, y, alpha| {
        if x >= word.x && y >= word.y && x + SIDE <= word.x + word.width && y + SIDE <= word.y + word.height {
            draw(x, y, alpha)?;
        }
        Ok(())
    })
}

#[derive(Clone, PartialEq)]
pub struct HostedWord {
    pub rect: [f64; 4],
    pub births: f64,
    pub stream: u64,
    pub from: f64,
    pub until: f64,
}

#[derive(PartialEq)]
pub struct HostedDust {
    pub size: [f64; 2],
    pub time: f64,
    pub color: u32,
    pub words: Vec<HostedWord>,
}

impl HostedWord {
    fn range(&self, time: f64) -> Result<(i64, i64, usize), Error> {
        let start = ((time - 1.).max(self.from) * self.births).floor() as i64;
        let last = (time.min(self.until) * self.births).floor() as i64;
        let count = last.saturating_sub(start).max(0);
        if count > MAX_SPECKS as i64 { return Err(Error::Limit); }
        Ok((start.saturating_add(1), last, count as usize))
    }

    pub fn specks(&self, time: f64, mut draw: impl FnMut(f64, f64, f64) -> Result<(), Error>) -> Result<(), Error> {
        let (first, last, count) = self.range(time)?;
        if count == 0 { return Ok(()); }
        let [x, y, width, height] = self.rect;
        let mut emit = |seed: &Seed, number| {
            let age = time - number as f64 / self.births;
            let alpha = (seed.base_alpha + twinkle(age)).min(1.);
            if alpha > 0. {
                let travel = seed.vel * age;
                let (sin, cos) = seed.unit_vector();
                draw(x + seed.u0 * width + cos * travel - SIDE / 2., y + seed.u1 * height + sin * travel - SIDE / 2., alpha)?;
            }
            Ok(())
        };
        if (1..=MAX_STREAMS as u64).contains(&self.stream) {
            return SEEDS.with_borrow_mut(|cache| {
                let (seeds, offset, count) = cache.prepare(self.stream, first, last);
                for_each_seed_slice(seeds, offset, count, first, |slice, start| {
                    for (i, seed) in slice.iter().enumerate() { emit(seed, start + i as i64)?; }
                    Ok(())
                })
            });
        }
        for number in first..=last { emit(&Seed::new(self.stream, number), number)?; }
        Ok(())
    }
}

impl HostedDust {
    pub fn count(&self) -> Result<usize, Error> {
        let mut total = 0;
        for word in &self.words {
            total += word.range(self.time)?.2;
            if total > MAX_SPECKS + self.words.len() { return Err(Error::Limit); }
        }
        Ok(total)
    }

    pub fn draw(&self, frame: Frame, mut draw: impl FnMut(Frame, u32) -> Result<(), Error>) -> Result<(), Error> {
        let [width, height] = self.size;
        let [sx, sy] = [frame.width / width, frame.height / height];
        for word in &self.words {
            word.specks(self.time, |x, y, alpha| {
                if x < 0. || y < 0. || x + SIDE > width || y + SIDE > height { return Ok(()); }
                let dot = Frame { x: frame.x + x * sx, y: frame.y + y * sy, width: SIDE * sx, height: SIDE * sy };
                let color = self.color & !255 | (f64::from(self.color & 255) * alpha).round() as u32;
                draw(dot, color)
            })?;
        }
        Ok(())
    }
}

pub fn visible_words(
    words: &[Frame],
    transform: Affine,
    size: Size,
) -> (impl Iterator<Item = Frame> + '_, f64, f64) {
    let is_identity = transform == Affine::IDENTITY;
    let visible = words.iter().copied().filter(move |word| {
        let rect = if is_identity {
            *word
        } else {
            transform.bounds(*word)
        };
        word.width > 4.
            && word.height > 4.
            && rect.x < size.width
            && rect.y < size.height
            && rect.x + rect.width > 0.
            && rect.y + rect.height > 0.
    });
    let total: f64 = visible.clone().map(area).sum();
    let rate = (6000. / total.max(1.)).min(0.35);
    (visible, total, rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word() -> HostedWord {
        HostedWord { rect: [10., 10., 40., 20.], births: 100., stream: 1, from: 0., until: 1. }
    }

    #[test]
    fn hosted_words_keep_their_own_birth_and_expiry_times() {
        let word = word();
        assert_eq!(word.range(0.).unwrap().2, 0);
        assert_eq!(word.range(0.25).unwrap(), (1, 25, 25));
        assert_eq!(word.range(1.).unwrap(), (1, 100, 100));
        assert_eq!(word.range(1.75).unwrap(), (76, 100, 25));
        assert_eq!(word.range(2.).unwrap().2, 0);
        let oversized = HostedWord { births: MAX_SPECKS as f64 + 1., ..word };
        assert_eq!(oversized.range(1.), Err(Error::Limit));
    }

    #[test]
    fn adding_another_word_keeps_the_original_specks_in_place() {
        let mut dust = HostedDust { size: [160., 40.], time: 0.75, color: 0xfe000080, words: vec![word()] };
        let presented = |dust: &HostedDust| {
            let mut points = Vec::new();
            dust.draw(Frame { x: 8., y: 10., width: 320., height: 80. }, |rect, ink| {
                assert_eq!(rect.width, 2. * SIDE);
                assert_eq!(ink >> 8, 0xfe0000);
                assert!(ink & 255 <= 128);
                if rect.x < 160. { points.push((rect, ink)); }
                Ok(())
            }).unwrap();
            points
        };
        let first = presented(&dust);
        assert!(!first.is_empty());
        dust.words.insert(0, HostedWord { stream: 2, rect: [100., 10., 40., 20.], ..word() });
        assert_eq!(first, presented(&dust));
    }
}
