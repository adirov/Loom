use crate::{Error, Limits, Payload};

#[derive(Clone, Copy)]
pub(crate) enum Encoding {
    Integer { width: usize, little: bool },
    Float { width: usize, little: bool },
    Unsigned,
    ALaw,
    MuLaw,
}

impl Encoding {
    pub(crate) fn width(self) -> usize {
        match self {
            Self::Integer { width, .. } | Self::Float { width, .. } => width,
            _ => 1,
        }
    }

    fn sample(self, bytes: &[u8]) -> Result<f32, Error> {
        Ok(match self {
            Self::Integer { .. } => return Err(Error::BadFormat),
            Self::Float { width, little } => {
                let value = if width == 4 {
                    let word = bytes.try_into().map_err(|_| Error::BadFormat)?;
                    f64::from(if little {
                        f32::from_le_bytes(word)
                    } else {
                        f32::from_be_bytes(word)
                    })
                } else {
                    let word = bytes.try_into().map_err(|_| Error::BadFormat)?;
                    if little {
                        f64::from_le_bytes(word)
                    } else {
                        f64::from_be_bytes(word)
                    }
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

impl Encoding {
    pub(crate) fn decode(
        self,
        audio: &[u8],
        frames: usize,
        channels: usize,
        rate: i64,
        limits: Limits,
    ) -> Result<Payload, Error> {
        let size = limits.payload_size(rate, channels, frames)?;
        let mut samples = Vec::new();
        samples
            .try_reserve_exact((size - 16) / 4)
            .map_err(|_| Error::LimitExceeded)?;
        match self {
            Self::Integer { width, little } => {
                let count = (size - 16) / 4;
                let bytes = audio
                    .get(..count.checked_mul(width).ok_or(Error::LimitExceeded)?)
                    .ok_or(Error::BadFormat)?;
                match (width, little) {
                    (1, _) => planes(bytes, channels, &mut samples, |[b]: [u8; 1]| {
                        (b as i8) as f32 / 128.0
                    }),
                    (2, false) => planes(bytes, channels, &mut samples, |w| {
                        i16::from_be_bytes(w) as f32 / 32768.0
                    }),
                    (2, true) => planes(bytes, channels, &mut samples, |w| {
                        i16::from_le_bytes(w) as f32 / 32768.0
                    }),
                    (3, false) => planes(bytes, channels, &mut samples, |[a, b, c]| {
                        i32::from_be_bytes([a, b, c, 0]) as f32 / 2_147_483_648.0
                    }),
                    (3, true) => planes(bytes, channels, &mut samples, |[a, b, c]| {
                        i32::from_le_bytes([0, a, b, c]) as f32 / 2_147_483_648.0
                    }),
                    (4, false) => planes(bytes, channels, &mut samples, |w| {
                        i32::from_be_bytes(w) as f32 / 2_147_483_648.0
                    }),
                    (4, true) => planes(bytes, channels, &mut samples, |w| {
                        i32::from_le_bytes(w) as f32 / 2_147_483_648.0
                    }),
                    _ => return Err(Error::BadFormat),
                }
            }
            _ => {
                for channel in 0..channels {
                    for word in audio
                        .chunks_exact(self.width())
                        .skip(channel)
                        .step_by(channels)
                        .take(frames)
                    {
                        samples.push(self.sample(word)?);
                    }
                }
            }
        }
        Ok(Payload {
            rate,
            channels: channels as i64,
            frames: frames as i64,
            samples,
        })
    }
}

fn planes<const WIDTH: usize>(
    bytes: &[u8],
    channels: usize,
    samples: &mut Vec<f32>,
    convert: impl Fn([u8; WIDTH]) -> f32,
) {
    let words = bytes.as_chunks::<WIDTH>().0;
    match channels {
        1 => samples.extend(words.iter().copied().map(convert)),
        2 => {
            let stereo = words.as_chunks::<2>().0;
            samples.extend(stereo.iter().map(|pair| convert(pair[0])));
            samples.extend(stereo.iter().map(|pair| convert(pair[1])));
        }
        _ => {
            for channel in 0..channels {
                samples.extend(
                    words
                        .iter()
                        .skip(channel)
                        .step_by(channels)
                        .map(|w| convert(*w)),
                );
            }
        }
    }
}
