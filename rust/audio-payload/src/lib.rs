#![forbid(unsafe_code)]

mod alac;
mod bits;
mod caf;
mod container;
mod flac;
mod interchange;
mod movie;
mod pcmfile;
mod wave;

pub use caf::decode_caf;
pub use container::Container;
pub use flac::decode_flac;
pub use interchange::decode_interchange;
pub use movie::decode_movie;
pub use wave::decode_wave;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Truncated,
    BadMagic,
    UnsupportedVersion,
    BadFormat,
    LimitExceeded,
    BadSamples,
    TrailingBytes,
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_file_bytes: i64,
    pub max_seconds: f64,
    pub max_payload_bytes: i64,
    pub min_sample_rate: i64,
    pub max_sample_rate: i64,
    pub max_channels: i64,
}

impl Limits {
    pub const STANDARD: Self = Self {
        max_file_bytes: 32 << 20,
        max_seconds: 600.0,
        max_payload_bytes: 240 << 20,
        min_sample_rate: 8000,
        max_sample_rate: 48000,
        max_channels: 2,
    };
    pub const PLUGIN: Self = Self {
        max_file_bytes: 2 << 20,
        max_seconds: 60.0,
        max_payload_bytes: 24 << 20,
        ..Self::STANDARD
    };
    pub const UNTRUSTED: Self = Self {
        max_file_bytes: 512 << 10,
        max_seconds: 8.0,
        max_payload_bytes: 4 << 20,
        ..Self::STANDARD
    };

    fn allows_format(&self, rate: i64, channels: usize) -> bool {
        rate > 0
            && rate >= self.min_sample_rate
            && rate <= self.max_sample_rate
            && channels > 0
            && i64::try_from(channels).is_ok_and(|c| c <= self.max_channels)
    }

    fn payload_size(&self, rate: i64, channels: usize, frames: usize) -> Result<usize, Error> {
        let max_frames = (self.max_seconds * rate as f64) as i64;
        let length = frames
            .checked_mul(channels)
            .and_then(|n| n.checked_mul(4))
            .and_then(|n| n.checked_add(16))
            .ok_or(Error::LimitExceeded)?;
        if i64::try_from(frames).is_ok_and(|n| n <= max_frames)
            && i64::try_from(length).is_ok_and(|n| n <= self.max_payload_bytes)
        {
            Ok(length)
        } else {
            Err(Error::LimitExceeded)
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Payload {
    pub rate: i64,
    pub channels: i64,
    pub frames: i64,
    pub samples: Vec<f32>,
}

impl Payload {
    pub fn duration(&self) -> f64 {
        self.frames as f64 / self.rate as f64
    }

    pub fn channel(&self, index: i64) -> &[f32] {
        let Ok(frames) = usize::try_from(self.frames) else {
            return &[];
        };
        let Ok(channel) = usize::try_from(index) else {
            return &[];
        };
        if index >= self.channels || frames == 0 || channel >= self.samples.len() / frames {
            return &[];
        }
        let start = channel * frames;
        &self.samples[start..start + frames]
    }

    pub fn validate(&self, limits: Limits) -> Result<(), Error> {
        let frames = usize::try_from(self.frames).map_err(|_| Error::BadFormat)?;
        let channels = usize::try_from(self.channels).map_err(|_| Error::BadFormat)?;
        if !limits.allows_format(self.rate, channels)
            || frames == 0
            || frames.checked_mul(channels) != Some(self.samples.len())
        {
            return Err(Error::BadFormat);
        }
        limits.payload_size(self.rate, channels, frames)?;
        if self
            .samples
            .iter()
            .any(|x| x.to_bits() & 0x7fff_ffff > 4.0f32.to_bits())
        {
            return Err(Error::BadSamples);
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let count = self
            .samples
            .len()
            .checked_add(4)
            .ok_or(Error::LimitExceeded)?;
        let mut words = Vec::new();
        words
            .try_reserve_exact(count)
            .map_err(|_| Error::LimitExceeded)?;
        words.extend([
            *b"TGA1",
            [1, 0, self.channels as u8, 0],
            (self.rate as u32).to_le_bytes(),
            (self.frames as u32).to_le_bytes(),
        ]);
        words.extend(self.samples.iter().map(|sample| sample.to_le_bytes()));
        Ok(words.into_flattened())
    }
}

#[derive(Debug)]
pub struct Pcm<'a> {
    rate: u32,
    channels: u8,
    frames: u32,
    samples: &'a [u8],
}

impl<'a> Pcm<'a> {
    pub fn parse(bytes: &'a [u8], limits: Limits) -> Result<Self, Error> {
        let header = bytes.first_chunk::<16>().ok_or(Error::Truncated)?;
        if &header[..4] != b"TGA1" {
            return Err(Error::BadMagic);
        }
        if header[4..6] != [1, 0] {
            return Err(Error::UnsupportedVersion);
        }
        let channels = header[6];
        let rate = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        let frames = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
        if header[7] != 0 || frames == 0 || !limits.allows_format(rate.into(), channels.into()) {
            return Err(Error::BadFormat);
        }
        let size = limits.payload_size(rate.into(), channels.into(), frames as usize)?;
        match bytes.len().cmp(&size) {
            std::cmp::Ordering::Less => return Err(Error::Truncated),
            std::cmp::Ordering::Greater => return Err(Error::TrailingBytes),
            _ => {}
        }
        let samples = &bytes[16..];
        let peak = samples.as_chunks::<4>().0.iter().fold(0u32, |peak, b| {
            peak.max(u32::from_le_bytes(*b) & 0x7fff_ffff)
        });
        if peak > 4.0f32.to_bits() {
            return Err(Error::BadSamples);
        }
        Ok(Self {
            rate,
            channels,
            frames,
            samples,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }
    pub fn channels(&self) -> u8 {
        self.channels
    }
    pub fn frames(&self) -> u32 {
        self.frames
    }

    pub fn read(&self, channel: usize, first: usize, output: &mut [f32]) {
        let frames = self.frames as usize;
        if channel >= usize::from(self.channels) || first > frames || output.len() > frames - first
        {
            return;
        }
        let words = self.samples.as_chunks::<4>().0;
        let start = channel * frames + first;
        for (sample, word) in output.iter_mut().zip(&words[start..]) {
            *sample = f32::from_le_bytes(*word);
        }
    }

    pub fn decode(&self) -> Result<Payload, Error> {
        let words = self.samples.as_chunks::<4>().0;
        let mut samples = Vec::new();
        samples
            .try_reserve_exact(words.len())
            .map_err(|_| Error::LimitExceeded)?;
        samples.extend(words.iter().map(|word| f32::from_le_bytes(*word)));
        Ok(Payload {
            rate: self.rate.into(),
            channels: self.channels.into(),
            frames: self.frames.into(),
            samples,
        })
    }
}
