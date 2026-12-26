use crate::{Error, Limits, Payload};

#[derive(Clone, Copy)]
enum Encoding {
    Integer { width: usize, little: bool },
    Float { width: usize },
    Unsigned,
    ALaw,
    MuLaw,
}

impl Encoding {
    fn new(bits: u16, codec: &[u8]) -> Result<Self, Error> {
        Ok(match codec {
            b"NONE" | b"twos" | b"sowt" if (1..=32).contains(&bits) => Self::Integer {
                width: usize::from(bits.div_ceil(8)),
                little: codec == b"sowt",
            },
            b"in24" => Self::Integer {
                width: 3,
                little: false,
            },
            b"in32" => Self::Integer {
                width: 4,
                little: false,
            },
            b"fl32" | b"FL32" => Self::Float { width: 4 },
            b"fl64" | b"FL64" => Self::Float { width: 8 },
            b"raw " => Self::Unsigned,
            b"alaw" | b"ALAW" => Self::ALaw,
            b"ulaw" | b"ULAW" => Self::MuLaw,
            _ => return Err(Error::BadFormat),
        })
    }

    fn width(self) -> usize {
        match self {
            Self::Integer { width, .. } | Self::Float { width } => width,
            _ => 1,
        }
    }

    fn sample(self, bytes: &[u8]) -> Result<f32, Error> {
        Ok(match self {
            Self::Integer { width, little } => {
                let mut word = [0; 4];
                if little {
                    word[4 - width..].copy_from_slice(bytes);
                    i32::from_le_bytes(word) as f32 / 2_147_483_648.0
                } else {
                    word[..width].copy_from_slice(bytes);
                    i32::from_be_bytes(word) as f32 / 2_147_483_648.0
                }
            }
            Self::Float { width } => {
                let value = if width == 4 {
                    f64::from(f32::from_be_bytes(
                        bytes.try_into().map_err(|_| Error::BadFormat)?,
                    ))
                } else {
                    f64::from_be_bytes(bytes.try_into().map_err(|_| Error::BadFormat)?)
                };
                if !(value.abs() <= 4.0) {
                    return Err(Error::BadSamples);
                }
                value as f32
            }
            Self::Unsigned => (f32::from(bytes[0]) - 128.0) / 128.0,
            Self::ALaw => {
                let value = bytes[0] ^ 0x55;
                let segment = (value >> 4) & 7;
                let low = i32::from(value & 15) << 4;
                let magnitude = if segment == 0 {
                    low + 8
                } else {
                    (low + 264) << (segment - 1)
                };
                (if value & 128 != 0 {
                    magnitude
                } else {
                    -magnitude
                }) as f32
                    / 32768.0
            }
            Self::MuLaw => {
                let value = !bytes[0];
                let segment = (value >> 4) & 7;
                let magnitude = (((i32::from(value & 15) << 3) + 132) << segment) - 132;
                (if value & 128 != 0 {
                    -magnitude
                } else {
                    magnitude
                }) as f32
                    / 32768.0
            }
        })
    }
}

fn rate(exponent: u16, mantissa: u64) -> Result<i64, Error> {
    if !(1..0x7fff).contains(&exponent) || mantissa == 0 {
        return Err(Error::BadFormat);
    }
    let shift = i32::from(exponent) - 16383 - 63;
    let value = if shift >= 0 {
        if shift >= 64 || mantissa > (u64::MAX >> shift) {
            return Err(Error::BadFormat);
        }
        mantissa << shift
    } else {
        let drop = -shift;
        if drop >= 64 {
            return Err(Error::BadFormat);
        }
        (mantissa >> drop) + ((mantissa >> (drop - 1)) & 1)
    };
    if value == 0 {
        return Err(Error::BadFormat);
    }
    i64::try_from(value).map_err(|_| Error::BadFormat)
}

pub fn decode_interchange(input: &[u8], limits: Limits) -> Result<Payload, Error> {
    if !i64::try_from(input.len()).is_ok_and(|n| n <= limits.max_file_bytes) {
        return Err(Error::LimitExceeded);
    }
    let (head, mut chunks) = input.split_first_chunk::<12>().ok_or(Error::BadMagic)?;
    if &head[..4] != b"FORM" || !matches!(&head[8..], b"AIFF" | b"AIFC") {
        return Err(Error::BadMagic);
    }
    let mut common = None;
    let mut sound = None;
    while !chunks.is_empty() {
        let complete = common.is_some() && sound.is_some();
        let Some((header, rest)) = chunks.split_first_chunk::<8>() else {
            if complete {
                break;
            }
            return Err(Error::Truncated);
        };
        let id = &header[..4];
        let size = u32::from_be_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if size > rest.len() && id != b"SSND" && !complete {
            return Err(Error::Truncated);
        }
        let (body, tail) = rest.split_at(size.min(rest.len()));
        match id {
            b"COMM" if common.replace(body).is_some() => return Err(Error::BadFormat),
            b"SSND" if sound.replace(body).is_some() => return Err(Error::BadFormat),
            _ => {}
        }
        chunks = if size % 2 != 0 && !tail.is_empty() {
            &tail[1..]
        } else {
            tail
        };
    }
    let common = common.ok_or(Error::BadFormat)?;
    let sound = sound.ok_or(Error::BadFormat)?;
    let (fields, rest) = common.split_first_chunk::<18>().ok_or(Error::BadFormat)?;
    let codec = if &head[8..] == b"AIFC" {
        rest.first_chunk::<4>().ok_or(Error::BadFormat)?
    } else {
        b"NONE"
    };
    let channels = u16::from_be_bytes([fields[0], fields[1]]) as usize;
    let requested = u32::from_be_bytes([fields[2], fields[3], fields[4], fields[5]]) as usize;
    let bits = u16::from_be_bytes([fields[6], fields[7]]);
    let exponent = u16::from_be_bytes([fields[8], fields[9]]);
    let mantissa = u64::from_be_bytes(fields[10..].try_into().map_err(|_| Error::BadFormat)?);
    let rate = rate(exponent, mantissa)?;
    let encoding = Encoding::new(bits, codec)?;
    if !limits.allows_format(rate, channels) || requested == 0 {
        return Err(Error::BadFormat);
    }
    let (header, samples) = sound.split_first_chunk::<8>().ok_or(Error::Truncated)?;
    let skip = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
    let audio = samples.get(skip..).ok_or(Error::Truncated)?;
    let width = encoding.width();
    let stride = channels.checked_mul(width).ok_or(Error::BadFormat)?;
    let frames = requested.min(audio.len() / stride);
    if frames == 0 {
        return Err(Error::Truncated);
    }
    let size = limits.payload_size(rate, channels, frames)?;
    let mut samples = Vec::new();
    samples
        .try_reserve_exact((size - 16) / 4)
        .map_err(|_| Error::LimitExceeded)?;
    for channel in 0..channels {
        for word in audio
            .chunks_exact(width)
            .skip(channel)
            .step_by(channels)
            .take(frames)
        {
            samples.push(encoding.sample(word)?);
        }
    }
    Ok(Payload {
        rate,
        channels: channels as i64,
        frames: frames as i64,
        samples,
    })
}
