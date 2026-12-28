use crate::{FAILED_ANSWER, LoomBridgeAnswer, REFUSED_ANSWER, keep};
use loom_audio_payload::{Error, Limits, decode_file, decode_wave};

#[repr(C)]
pub struct LoomAudioBounds {
    max_file_bytes: i64,
    max_seconds: f64,
    max_payload_bytes: i64,
    min_sample_rate: i64,
    max_sample_rate: i64,
    max_channels: i64,
}

#[repr(C)]
pub struct LoomAudioResult {
    samples: LoomBridgeAnswer,
    rate: i64,
    channels: i64,
    error: u32,
}

impl LoomAudioResult {
    pub const FAILED: Self = Self {
        samples: FAILED_ANSWER,
        rate: 0,
        channels: 0,
        error: 4,
    };

    fn refused(error: Error) -> Self {
        Self {
            samples: REFUSED_ANSWER,
            error: match error {
                Error::Truncated => 1,
                Error::BadMagic => 2,
                Error::UnsupportedVersion => 3,
                Error::BadFormat => 4,
                Error::LimitExceeded => 5,
                Error::BadSamples => 6,
                Error::TrailingBytes => 7,
            },
            ..Self::FAILED
        }
    }
}

pub fn decode(input: &[u8], bounds: LoomAudioBounds, wave_only: bool) -> LoomAudioResult {
    let limits = Limits {
        max_file_bytes: bounds.max_file_bytes,
        max_seconds: bounds.max_seconds,
        max_payload_bytes: bounds.max_payload_bytes,
        min_sample_rate: bounds.min_sample_rate,
        max_sample_rate: bounds.max_sample_rate,
        max_channels: bounds.max_channels,
    };
    let decode = if wave_only { decode_wave } else { decode_file };
    match decode(input, limits) {
        Ok(payload) => LoomAudioResult {
            rate: payload.rate,
            channels: payload.channels,
            samples: keep(Vec::len, || Some(payload.samples)),
            error: 0,
        },
        Err(error) => LoomAudioResult::refused(error),
    }
}
