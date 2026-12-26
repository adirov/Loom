use crate::{Error, Limits, Payload};

pub fn decode_wave(input: &[u8], limits: Limits) -> Result<Payload, Error> {
    if !i64::try_from(input.len()).is_ok_and(|n| n <= limits.max_file_bytes) {
        return Err(Error::LimitExceeded);
    }
    let (header, mut chunks) = input.split_first_chunk::<12>().ok_or(Error::Truncated)?;
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Err(Error::BadMagic);
    }
    let declared = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    match declared.cmp(&(input.len() - 8)) {
        std::cmp::Ordering::Less => return Err(Error::TrailingBytes),
        std::cmp::Ordering::Greater => return Err(Error::Truncated),
        _ => {}
    }
    let mut format = None;
    let mut audio = None;
    while !chunks.is_empty() {
        let (head, rest) = chunks.split_first_chunk::<8>().ok_or(Error::Truncated)?;
        let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let (body, rest) = rest.split_at_checked(length).ok_or(Error::Truncated)?;
        match &head[..4] {
            b"fmt " if format.is_none() => format = Some(Format::parse(body, limits)?),
            b"data" if format.is_some() && audio.is_none() => audio = Some(body),
            b"fmt " | b"data" => return Err(Error::BadFormat),
            _ => {}
        }
        chunks = rest.get(length % 2..).ok_or(Error::Truncated)?;
    }
    format
        .ok_or(Error::BadFormat)?
        .decode(audio.ok_or(Error::BadFormat)?, limits)
}

struct Format {
    rate: u32,
    channels: u8,
    width: usize,
    float: bool,
    padding_mask: u32,
}

impl Format {
    fn parse(bytes: &[u8], limits: Limits) -> Result<Self, Error> {
        let (header, extension) = bytes.split_first_chunk::<16>().ok_or(Error::BadFormat)?;
        let mut tag = u16::from_le_bytes([header[0], header[1]]);
        let channels = u16::from_le_bytes([header[2], header[3]]);
        let rate = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        let bandwidth = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        let stride = u16::from_le_bytes([header[12], header[13]]);
        let bits = u16::from_le_bytes([header[14], header[15]]);
        let width = bits / 8;
        if !(1..=2).contains(&channels)
            || !limits.allows_format(rate.into(), channels.into())
            || channels * width != stride
            || rate.checked_mul(stride.into()) != Some(bandwidth)
        {
            return Err(Error::BadFormat);
        }
        let mut precision = bits;
        if tag == 0xfffe {
            let ext: &[u8; 24] = extension.try_into().map_err(|_| Error::BadFormat)?;
            let mask = u32::from_le_bytes([ext[4], ext[5], ext[6], ext[7]]);
            if ext[..2] != [22, 0]
                || (mask != 0 && mask != if channels == 1 { 4 } else { 3 })
                || ext[10..] != [0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113]
            {
                return Err(Error::BadFormat);
            }
            precision = u16::from_le_bytes([ext[2], ext[3]]);
            tag = u16::from_le_bytes([ext[8], ext[9]]);
        } else if !extension.is_empty() && extension != [0, 0] {
            return Err(Error::BadFormat);
        }
        let padding_mask = match tag {
            1 if matches!(bits, 8 | 16 | 24 | 32) && (1..=bits).contains(&precision) => {
                (1u32 << (bits - precision)) - 1
            }
            3 if matches!(bits, 32 | 64) && precision == bits => 0,
            _ => return Err(Error::BadFormat),
        };
        Ok(Self {
            rate,
            channels: channels as u8,
            width: width.into(),
            float: tag == 3,
            padding_mask,
        })
    }

    fn decode(&self, audio: &[u8], limits: Limits) -> Result<Payload, Error> {
        let channels = usize::from(self.channels);
        let stride = channels * self.width;
        if audio.is_empty() || audio.len() % stride != 0 {
            return Err(Error::BadFormat);
        }
        let frames = audio.len() / stride;
        limits.payload_size(self.rate.into(), channels, frames)?;
        let count = audio.len() / self.width;
        let mut samples = Vec::new();
        samples
            .try_reserve_exact(count)
            .map_err(|_| Error::LimitExceeded)?;
        for channel in 0..channels {
            for word in audio
                .chunks_exact(self.width)
                .skip(channel)
                .step_by(channels)
            {
                samples.push(self.sample(word)?);
            }
        }
        Ok(Payload {
            rate: self.rate.into(),
            channels: self.channels.into(),
            frames: i64::try_from(frames).map_err(|_| Error::LimitExceeded)?,
            samples,
        })
    }

    fn sample(&self, word: &[u8]) -> Result<f32, Error> {
        let mut bytes = [0; 8];
        bytes[..word.len()].copy_from_slice(word);
        let raw = u64::from_le_bytes(bytes);
        if self.float {
            let value = if self.width == 4 {
                f64::from(f32::from_bits(raw as u32))
            } else {
                f64::from_bits(raw)
            };
            return if value.abs() <= 4.0 {
                Ok(value as f32)
            } else {
                Err(Error::BadSamples)
            };
        }
        let value = raw as u32 ^ if self.width == 1 { 128 } else { 0 };
        if value & self.padding_mask != 0 {
            return Err(Error::BadSamples);
        }
        Ok(((value << (32 - self.width * 8)) as i32) as f32 / 2_147_483_648.0)
    }
}
