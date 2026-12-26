use crate::{Error, Limits, Payload};

struct Bits<'a> {
    bytes: &'a [u8],
    position: usize,
    end: usize,
}

impl<'a> Bits<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self, Error> {
        Ok(Self {
            bytes,
            position: 0,
            end: bytes.len().checked_mul(8).ok_or(Error::LimitExceeded)?,
        })
    }

    fn require(&self, length: usize) -> Result<(), Error> {
        if self.position <= self.end && length <= self.end - self.position {
            Ok(())
        } else {
            Err(Error::Truncated)
        }
    }

    fn read(&mut self, count: u32) -> u64 {
        let start = self.position / 8;
        let available = self.bytes.get(start..).unwrap_or_default();
        let word = if let Some(word) = available.first_chunk::<8>() {
            u64::from_be_bytes(*word)
        } else {
            let mut padded = [0; 8];
            padded[..available.len()].copy_from_slice(available);
            u64::from_be_bytes(padded)
        };
        let window = word << (self.position % 8);
        self.position = self.position.saturating_add(count as usize);
        window.checked_shr(64 - count).unwrap_or(0)
    }

    fn signed(&mut self, count: u32) -> i32 {
        if count == 0 {
            return 0;
        }
        ((self.read(count) << (64 - count)) as i64 >> (64 - count)) as i32
    }

    fn zeros(&mut self) -> Result<usize, Error> {
        let start = self.position;
        while self.position < self.end {
            let old = self.position;
            let count = (self.end - old).min(32) as u32;
            let word = self.read(count);
            if word != 0 {
                let leading = word.leading_zeros() - (64 - count);
                self.position = old + leading as usize + 1;
                return Ok(self.position - start - 1);
            }
        }
        Err(Error::Truncated)
    }
}

fn metadata(mut input: &[u8]) -> Result<(&[u8; 34], &[u8]), Error> {
    if let Some(head) = input.first_chunk::<10>() {
        if &head[..3] == b"ID3" {
            let n = head[6..10]
                .iter()
                .fold(0usize, |size, b| size << 7 | usize::from(b & 127));
            input = input
                .get(n + if head[5] & 16 == 0 { 10 } else { 20 }..)
                .unwrap_or_default();
        }
    }
    input = input.strip_prefix(b"fLaC").ok_or(Error::BadMagic)?;
    let mut stream = None;
    loop {
        let (head, rest) = input.split_first_chunk::<4>().ok_or(Error::Truncated)?;
        let kind = head[0] & 127;
        if kind == 127 || (kind == 0) != stream.is_none() {
            return Err(Error::BadFormat);
        }
        let size = u32::from_be_bytes([0, head[1], head[2], head[3]]) as usize;
        let (body, rest) = rest.split_at_checked(size).ok_or(Error::Truncated)?;
        if kind == 0 {
            stream = Some(body);
        }
        if head[0] & 128 != 0 {
            return Ok((
                stream
                    .ok_or(Error::BadFormat)?
                    .try_into()
                    .map_err(|_| Error::BadFormat)?,
                rest,
            ));
        }
        input = rest;
    }
}

const RATES: [u32; 11] = [
    88200, 176400, 192000, 8000, 16000, 22050, 24000, 32000, 44100, 48000, 96000,
];
const DEPTHS: [u32; 8] = [0, 8, 12, 0, 16, 20, 24, 32];

fn header_crc(bytes: &[u8]) -> u8 {
    let mut value = 0u8;
    for byte in bytes {
        value ^= byte;
        for _ in 0..8 {
            value = (value << 1) ^ if value & 128 != 0 { 7 } else { 0 };
        }
    }
    value
}

const FRAME_CRC: [u16; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < table.len() {
        let mut value = (i as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            value = (value << 1) ^ if value & 0x8000 != 0 { 0x8005 } else { 0 };
            bit += 1;
        }
        table[i] = value;
        i += 1;
    }
    table
};

struct Header {
    number: u64,
    by_sample: bool,
    count: usize,
    layout: usize,
}

impl Header {
    fn parse(
        bits: &mut Bits<'_>,
        rate: u32,
        channels: usize,
        depth: u32,
        max_block: usize,
    ) -> Result<Self, Error> {
        bits.require(48)?;
        if bits.read(15) != 0x7ffc {
            return Err(Error::BadFormat);
        }
        let by_sample = bits.read(1) != 0;
        let size = bits.read(4);
        let speed = bits.read(4) as usize;
        let layout = bits.read(4) as usize;
        let width = bits.read(3) as usize;
        if bits.read(1) != 0 {
            return Err(Error::BadFormat);
        }
        let first = bits.read(8) as u8;
        if first & 0xc0 == 0x80 || first == 255 {
            return Err(Error::BadFormat);
        }
        let more = first.leading_ones().saturating_sub(1);
        let mut number = u64::from(if more == 0 {
            first
        } else {
            first & (63 >> more)
        });
        for _ in 0..more {
            if bits.read(2) != 2 {
                return Err(Error::BadFormat);
            }
            number = number << 6 | bits.read(6);
        }
        let count = match size {
            0 => return Err(Error::BadFormat),
            1 => 192,
            2..=5 => 144 << size,
            6 => bits.read(8) as usize + 1,
            7 => bits.read(16) as usize + 1,
            _ => 1 << size,
        };
        let found = match speed {
            0 => rate,
            12 => bits.read(8) as u32 * 1000,
            13 => bits.read(16) as u32,
            14 => bits.read(16) as u32 * 10,
            15 => return Err(Error::BadFormat),
            _ => RATES[speed - 1],
        };
        bits.require(8)?;
        let crc = header_crc(&bits.bytes[..bits.position / 8]);
        if u64::from(crc) != bits.read(8)
            || found != rate
            || (width != 0 && DEPTHS[width] != depth)
            || (if layout < 8 { layout + 1 } else { 2 }) != channels
            || layout > 10
            || count > max_block
        {
            return Err(Error::BadFormat);
        }
        Ok(Self {
            number,
            by_sample,
            count,
            layout,
        })
    }

    fn follows(&self, previous: &Self) -> bool {
        self.number
            .checked_sub(previous.number)
            .is_some_and(|step| step == previous.count as u64 || (step == 1 && !previous.by_sample))
    }
}

fn residuals(bits: &mut Bits<'_>, output: &mut [i32], order: usize) -> Result<(), Error> {
    let method = bits.read(2) as u32;
    let parts = 1usize << bits.read(4);
    let length = output.len() / parts;
    if method > 1 || output.len() % parts != 0 || length < order {
        return Err(Error::BadFormat);
    }
    let width = 4 + method;
    let escape = (1 << width) - 1;
    let mut start = order;
    for part in 1..=parts {
        let end = part * length;
        let parameter = bits.read(width) as u32;
        if parameter == escape {
            let width = bits.read(5) as u32;
            bits.require((end - start) * width as usize)?;
            for sample in &mut output[start..end] {
                *sample = bits.signed(width);
            }
        } else {
            let mut overflow = false;
            for sample in &mut output[start..end] {
                let zeros = bits.zeros()? as u64;
                let folded = (zeros << parameter) | bits.read(parameter);
                overflow |= zeros > u64::from(u32::MAX >> parameter);
                *sample = (folded >> 1) as i32 ^ -(folded as i32 & 1);
            }
            if overflow {
                return Err(Error::BadFormat);
            }
            bits.require(0)?;
        }
        start = end;
    }
    Ok(())
}

fn channel(bits: &mut Bits<'_>, output: &mut [i32], full_depth: u32) -> Result<(), Error> {
    if bits.read(1) != 0 {
        return Err(Error::BadFormat);
    }
    let kind = bits.read(6) as usize;
    let wasted = if bits.read(1) == 1 {
        bits.zeros()? + 1
    } else {
        0
    };
    if wasted >= full_depth as usize {
        return Err(Error::BadFormat);
    }
    let depth = full_depth - wasted as u32;
    match kind {
        0 => output.fill(bits.signed(depth)),
        1 => {
            bits.require(output.len() * depth as usize)?;
            for sample in output.iter_mut() {
                *sample = bits.signed(depth);
            }
        }
        8..=12 | 32..=63 => {
            let order = if kind < 32 { kind - 8 } else { kind - 31 };
            if order > output.len() {
                return Err(Error::BadFormat);
            }
            for sample in &mut output[..order] {
                *sample = bits.signed(depth);
            }
            let mut taps = [0i32; 32];
            let (shift, narrow) = if kind < 32 {
                let weights: &[i32] = match order {
                    0 => &[],
                    1 => &[1],
                    2 => &[-1, 2],
                    3 => &[1, -3, 3],
                    _ => &[-1, 4, -6, 4],
                };
                taps[..order].copy_from_slice(weights);
                (0, true)
            } else {
                let precision = bits.read(4) as u32 + 1;
                let shift = bits.signed(5);
                if precision == 16 || shift < 0 {
                    return Err(Error::BadFormat);
                }
                for tap in taps[..order].iter_mut().rev() {
                    *tap = bits.signed(precision);
                }
                (shift as u32, depth + precision + order.ilog2() <= 32)
            };
            residuals(bits, output, order)?;
            for index in order..output.len() {
                let window = &output[index - order..index];
                let sum = window.iter().zip(&taps[..order]).fold(0i64, |a, (&x, &w)| {
                    a.wrapping_add(i64::from(x) * i64::from(w))
                });
                let predicted = if narrow {
                    (sum as i32) >> shift
                } else {
                    (sum >> shift) as i32
                };
                output[index] = output[index].wrapping_add(predicted);
            }
        }
        _ => return Err(Error::BadFormat),
    }
    bits.require(0)?;
    if wasted > 0 {
        for sample in output {
            *sample <<= wasted;
        }
    }
    Ok(())
}

fn is_tail(bytes: &[u8]) -> bool {
    bytes.starts_with(b"APETAGEX")
        || bytes.len() == 128 && bytes.starts_with(b"TAG")
        || bytes.iter().all(|b| *b == 0)
}

pub fn decode_flac(input: &[u8], limits: Limits) -> Result<Payload, Error> {
    if !i64::try_from(input.len()).is_ok_and(|n| n <= limits.max_file_bytes) {
        return Err(Error::LimitExceeded);
    }
    let (info, mut audio) = metadata(input)?;
    let block = u16::from_be_bytes([info[2], info[3]]) as usize;
    let format = u64::from_be_bytes(info[10..18].try_into().map_err(|_| Error::BadFormat)?);
    let rate = (format >> 44) as u32;
    let channels = ((format >> 41) & 7) as usize + 1;
    let depth = ((format >> 36) & 31) as u32 + 1;
    let total = (format & 0xf_ffff_ffff) as usize;
    if block < 16
        || !(4..=24).contains(&depth)
        || channels as i64 > limits.max_channels
        || i64::from(rate) < limits.min_sample_rate
        || i64::from(rate) > limits.max_sample_rate
    {
        return Err(Error::BadFormat);
    }
    let max_frames = ((limits.max_seconds * f64::from(rate)) as i64).max(0);
    let budget = limits.max_payload_bytes.saturating_sub(16).max(0) / 4 / channels as i64;
    let longest = max_frames.min(budget) as usize;
    if total > longest {
        return Err(Error::LimitExceeded);
    }
    let mut planes: Vec<Vec<f32>> = (0..channels).map(|_| Vec::new()).collect();
    let mut scratch = vec![vec![0i32; block]; channels];
    let mut last: Option<Header> = None;
    while if total > 0 {
        planes[0].len() < total
    } else {
        !is_tail(audio)
    } {
        let mut bits = Bits::new(audio)?;
        let head = Header::parse(&mut bits, rate, channels, depth, block)?;
        if last.as_ref().is_some_and(|prev| !head.follows(prev)) {
            return Err(Error::BadFormat);
        }
        if head.count > longest - planes[0].len() {
            return Err(Error::LimitExceeded);
        }
        for (index, buf) in scratch.iter_mut().enumerate() {
            let side = if head.layout == 9 {
                index == 0
            } else {
                head.layout >= 8 && index == 1
            };
            channel(&mut bits, &mut buf[..head.count], depth + u32::from(side))?;
        }
        let end = bits.position.div_ceil(8);
        let (frame, rest) = audio.split_at_checked(end).ok_or(Error::Truncated)?;
        let (expected, rest) = rest.split_first_chunk::<2>().ok_or(Error::Truncated)?;
        let checksum = frame.iter().fold(0u16, |sum, b| {
            (sum << 8) ^ FRAME_CRC[((sum >> 8) as u8 ^ b) as usize]
        });
        if checksum != u16::from_be_bytes(*expected) {
            return Err(Error::BadFormat);
        }
        if head.layout >= 8 {
            let (first, second) = scratch.split_at_mut(1);
            for (a, b) in first[0][..head.count].iter_mut().zip(&mut second[0]) {
                match head.layout {
                    8 => *b = a.wrapping_sub(*b),
                    9 => *a = a.wrapping_add(*b),
                    _ => {
                        let sum = (*a << 1) | (*b & 1);
                        (*a, *b) = (sum.wrapping_add(*b) >> 1, sum.wrapping_sub(*b) >> 1);
                    }
                }
            }
        }
        for (plane, decoded) in planes.iter_mut().zip(&scratch) {
            plane
                .try_reserve(head.count)
                .map_err(|_| Error::LimitExceeded)?;
            plane.extend(
                decoded[..head.count]
                    .iter()
                    .map(|&sample| (sample << (32 - depth)) as f32 / 2_147_483_648.0),
            );
        }
        audio = rest;
        last = Some(head);
    }
    let frames = planes[0].len();
    if frames == 0 || total != 0 && frames != total {
        return Err(Error::BadFormat);
    }
    let mut planes = planes.into_iter();
    let mut samples = planes.next().ok_or(Error::BadFormat)?;
    samples
        .try_reserve_exact(
            frames
                .checked_mul(channels - 1)
                .ok_or(Error::LimitExceeded)?,
        )
        .map_err(|_| Error::LimitExceeded)?;
    for plane in planes {
        samples.extend(plane);
    }
    Ok(Payload {
        rate: rate.into(),
        channels: channels as i64,
        frames: frames as i64,
        samples,
    })
}
