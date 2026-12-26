use crate::{Error, bits::Bits};

pub(crate) struct Alac {
    pub(crate) rate: u32,
    pub(crate) channels: usize,
    frame_length: usize,
    depth: u32,
    multiplier: u64,
    history: u64,
    rice_limit: u32,
    planes: Vec<Vec<i32>>,
    residuals: Vec<i32>,
    low: Vec<i32>,
}

impl Alac {
    pub(crate) fn new(cookie: &[u8]) -> Result<Self, Error> {
        let header = cookie.first_chunk::<24>().ok_or(Error::BadFormat)?;
        let frame_length =
            u32::from_be_bytes(header[..4].try_into().map_err(|_| Error::BadFormat)?) as usize;
        let depth = u32::from(header[5]);
        let channels = usize::from(header[9]);
        let rice_limit = u32::from(header[8]);
        if header[4] != 0
            || !(1..=16384).contains(&frame_length)
            || !matches!(depth, 16 | 20 | 24 | 32)
            || !(1..=2).contains(&channels)
            || rice_limit > 16
        {
            return Err(Error::BadFormat);
        }
        Ok(Self {
            rate: u32::from_be_bytes(header[20..].try_into().map_err(|_| Error::BadFormat)?),
            channels,
            frame_length,
            depth,
            multiplier: header[6].into(),
            history: header[7].into(),
            rice_limit,
            planes: vec![vec![0; frame_length]; channels],
            residuals: vec![0; frame_length],
            low: vec![0; frame_length * channels],
        })
    }

    pub(crate) fn decode(&mut self, packet: &[u8], output: &mut [Vec<f32>]) -> Result<(), Error> {
        let mut bits = Bits::new(packet)?;
        let mut channel = 0;
        let mut frames = None;
        loop {
            let element = bits.read(3);
            bits.require(0)?;
            match element {
                0 | 1 => {
                    let count = element as usize + 1;
                    if channel + count > self.channels {
                        return Err(Error::BadFormat);
                    }
                    let decoded = self.element(&mut bits, channel, count)?;
                    if frames.is_some_and(|n| n != decoded) {
                        return Err(Error::BadFormat);
                    }
                    frames = Some(decoded);
                    channel += count;
                }
                4 => {
                    bits.skip(4);
                    let align = bits.read(1) != 0;
                    let mut bytes = bits.read(8) as usize;
                    if bytes == 255 {
                        bytes += bits.read(8) as usize;
                    }
                    if align {
                        bits.skip(bits.position.wrapping_neg() & 7);
                    }
                    bits.skip(bytes * 8);
                }
                6 => {
                    let mut bytes = bits.read(4) as usize;
                    if bytes == 15 {
                        bytes = 14 + bits.read(8) as usize;
                    }
                    bits.skip(bytes * 8);
                }
                7 => {
                    let n = frames.ok_or(Error::BadFormat)?;
                    if channel != self.channels || output.len() != channel {
                        return Err(Error::BadFormat);
                    }
                    for (dest, plane) in output.iter_mut().zip(&self.planes) {
                        dest.try_reserve(n).map_err(|_| Error::LimitExceeded)?;
                        dest.extend(
                            plane[..n]
                                .iter()
                                .map(|&v| (v << (32 - self.depth)) as f32 / 2_147_483_648.0),
                        );
                    }
                    return Ok(());
                }
                _ => return Err(Error::BadFormat),
            }
        }
    }

    fn element(
        &mut self,
        bits: &mut Bits<'_>,
        channel: usize,
        count: usize,
    ) -> Result<usize, Error> {
        bits.skip(4);
        if bits.read(12) != 0 {
            return Err(Error::BadFormat);
        }
        let partial = bits.read(1) != 0;
        let shift = bits.read(2) as u32 * 8;
        let raw = bits.read(1) != 0;
        let frames = if partial {
            bits.read(32) as usize
        } else {
            self.frame_length
        };
        let width = if raw {
            self.depth
        } else {
            (self.depth + count as u32 - 1)
                .checked_sub(shift)
                .ok_or(Error::BadFormat)?
        };
        if !(1..=self.frame_length).contains(&frames) || shift >= 24 || !(1..=32).contains(&width) {
            return Err(Error::BadFormat);
        }
        if raw {
            bits.require(frames * count * width as usize)?;
            for frame in 0..frames {
                for plane in &mut self.planes[channel..channel + count] {
                    plane[frame] = bits.signed(width);
                }
            }
            return Ok(frames);
        }
        let mix_shift = bits.read(8) as u32;
        let mix_weight = bits.signed(8);
        if mix_shift >= 32 {
            return Err(Error::BadFormat);
        }
        let predictors: Vec<_> = (0..count).map(|_| Predictor::read(bits)).collect();
        if shift > 0 {
            bits.require(frames * count * shift as usize)?;
            for low in &mut self.low[..frames * count] {
                *low = bits.read(shift) as i32;
            }
        }
        for (index, predictor) in predictors.into_iter().enumerate() {
            residuals(
                bits,
                &mut self.residuals[..frames],
                width,
                self.multiplier * predictor.scale / 4,
                self.history,
                self.rice_limit,
            )?;
            predictor.restore(
                &mut self.residuals[..frames],
                &mut self.planes[channel + index][..frames],
                width,
            );
        }
        if count == 2 && mix_weight != 0 {
            let (left, right) = self.planes.split_at_mut(channel + 1);
            for (a, b) in left[channel][..frames].iter_mut().zip(&mut right[0]) {
                let sum = a
                    .wrapping_add(*b)
                    .wrapping_sub(mix_weight.wrapping_mul(*b) >> mix_shift);
                (*a, *b) = (sum, sum.wrapping_sub(*b));
            }
        }
        if shift > 0 {
            for (index, plane) in self.planes[channel..channel + count].iter_mut().enumerate() {
                for (sample, low) in plane[..frames]
                    .iter_mut()
                    .zip(self.low.iter().skip(index).step_by(count))
                {
                    *sample = (*sample << shift) | low;
                }
            }
        }
        Ok(frames)
    }
}

fn rice(bits: &mut Bits<'_>, order: u32, scale: u64, width: u32) -> u64 {
    let window = bits.window();
    let ones = window.leading_ones();
    if ones >= 9 {
        bits.skip((9 + width) as usize);
        return (window << 9) >> (64 - width);
    }
    let tail = (window << (ones + 1)).checked_shr(64 - order).unwrap_or(0);
    bits.skip((ones + if tail < 2 { order.max(1) } else { order + 1 }) as usize);
    u64::from(ones) * scale + tail.saturating_sub(1)
}

fn residuals(
    bits: &mut Bits<'_>,
    output: &mut [i32],
    width: u32,
    multiplier: u64,
    mut history: u64,
    limit: u32,
) -> Result<(), Error> {
    let mut index = 0;
    let mut was_zero = 0;
    while index < output.len() {
        bits.require(0)?;
        let order = ((history >> 9) + 3).ilog2().min(limit);
        let value = rice(bits, order, (1 << order) - 1, width);
        let folded = value + was_zero;
        output[index] = (folded >> 1) as i32 ^ -(folded as i32 & 1);
        index += 1;
        history = if value > 65535 {
            65535
        } else {
            multiplier * folded + history - ((multiplier * history) >> 9)
        };
        was_zero = 0;
        if history < 128 && index < output.len() {
            let order = history.leading_zeros() - 56 + ((history + 16) >> 6) as u32;
            let run = rice(bits, order, ((1 << order) - 1) & ((1 << limit) - 1), 16) as usize;
            if run > output.len() - index {
                return Err(Error::BadFormat);
            }
            output[index..index + run].fill(0);
            index += run;
            was_zero = u64::from(run < 65535);
            history = 0;
        }
    }
    bits.require(0)
}

struct Predictor {
    mode: u64,
    shift: u32,
    scale: u64,
    taps: Vec<i32>,
}

impl Predictor {
    fn read(bits: &mut Bits<'_>) -> Self {
        let mode = bits.read(4);
        let shift = bits.read(4) as u32;
        let scale = bits.read(3);
        let count = bits.read(5);
        let taps = (0..count).map(|_| bits.signed(16)).collect();
        Self {
            mode,
            shift,
            scale,
            taps,
        }
    }
    fn sum(values: &mut [i32], spare: u32) {
        for i in 1..values.len() {
            values[i] = (values[i].wrapping_add(values[i - 1]) << spare) >> spare;
        }
    }
    fn restore(mut self, residuals: &mut [i32], output: &mut [i32], width: u32) {
        let spare = 32 - width;
        if self.mode != 0 {
            Self::sum(residuals, spare);
        }
        let count = self.taps.len();
        if count == 0 || count == 31 {
            output.copy_from_slice(residuals);
            if count == 31 {
                Self::sum(output, spare);
            }
            return;
        }
        output[0] = residuals[0];
        for i in 1..(count + 1).min(output.len()) {
            output[i] = (residuals[i].wrapping_add(output[i - 1]) << spare) >> spare;
        }
        let half = (1i32 << self.shift) / 2;
        for i in count + 1..output.len() {
            let base = output[i - count - 1];
            let mut sum = half;
            for (k, tap) in self.taps.iter().enumerate() {
                sum = sum.wrapping_add(tap.wrapping_mul(output[i - 1 - k].wrapping_sub(base)));
            }
            let mut error = residuals[i];
            output[i] =
                (error.wrapping_add(base).wrapping_add(sum >> self.shift) << spare) >> spare;
            let sign = error.signum();
            if sign == 0 {
                continue;
            }
            for k in (0..count).rev() {
                let delta = base.wrapping_sub(output[i - 1 - k]);
                let step = delta.signum() * sign;
                self.taps[k] = i32::from(self.taps[k].wrapping_sub(step) as i16);
                error = error.wrapping_sub(
                    ((count - k) as i32).wrapping_mul(step.wrapping_mul(delta) >> self.shift),
                );
                if error.wrapping_mul(sign) <= 0 {
                    break;
                }
            }
        }
    }
}

impl Alac {
    pub(crate) fn track(
        &mut self,
        packets: Vec<&[u8]>,
        skipped: usize,
        end: usize,
        file_size: usize,
        limits: crate::Limits,
    ) -> Result<crate::Payload, Error> {
        let rate = i64::from(self.rate);
        let channels = self.channels;
        if skipped >= end
            || channels as i64 > limits.max_channels
            || rate < limits.min_sample_rate
            || rate > limits.max_sample_rate
        {
            return Err(Error::BadFormat);
        }
        let total = packets
            .iter()
            .try_fold(0usize, |n, packet| n.checked_add(packet.len()))
            .ok_or(Error::BadFormat)?;
        if total > file_size {
            return Err(Error::BadFormat);
        }
        let valid = end - skipped;
        let longest = ((limits.max_seconds * rate as f64) as i64)
            .max(0)
            .min(limits.max_payload_bytes.saturating_sub(16).max(0) / 4 / channels as i64)
            as usize;
        let mut unheard = skipped;
        if unheard > longest {
            return Err(Error::LimitExceeded);
        }
        let mut planes = vec![Vec::new(); channels];
        for packet in packets {
            self.decode(packet, &mut planes)?;
            let silent = unheard.min(planes[0].len());
            if silent != 0 {
                for plane in &mut planes {
                    plane.drain(..silent);
                }
                unheard -= silent;
            }
            if planes[0].len().min(valid) > longest {
                return Err(Error::LimitExceeded);
            }
            if planes[0].len() >= valid {
                break;
            }
        }
        let frames = planes[0].len().min(valid);
        if frames == 0 {
            return Err(Error::BadFormat);
        }
        let mut iter = planes.into_iter();
        let mut samples = iter.next().ok_or(Error::BadFormat)?;
        samples.truncate(frames);
        samples
            .try_reserve_exact(
                frames
                    .checked_mul(channels - 1)
                    .ok_or(Error::LimitExceeded)?,
            )
            .map_err(|_| Error::LimitExceeded)?;
        for plane in iter {
            samples.extend_from_slice(&plane[..frames]);
        }
        Ok(crate::Payload {
            rate,
            channels: channels as i64,
            frames: frames as i64,
            samples,
        })
    }
}
