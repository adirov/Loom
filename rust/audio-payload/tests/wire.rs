use loom_audio_payload::{Error, Limits, Pcm, decode_wave};

const GOLDEN: [u8; 32] = [
    0x54, 0x47, 0x41, 0x31, 1, 0, 2, 0, 0x40, 0x1f, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0x80, 0, 0, 0x80,
    0x40, 0, 0, 0x80, 0xc0, 1, 0, 0, 0,
];

#[test]
fn pcm_preserves_sample_bits_and_layout_for_a_slice() {
    let mut framed = vec![7, 8, 9];
    framed.extend_from_slice(&GOLDEN);
    framed.push(10);
    let pcm = Pcm::parse(&framed[3..35], Limits::UNTRUSTED).unwrap();
    let payload = pcm.decode().unwrap();
    assert_eq!(
        (pcm.sample_rate(), pcm.channels(), pcm.frames()),
        (8000, 2, 2)
    );
    assert_eq!(payload.encode().unwrap(), GOLDEN);
    assert_eq!(payload.validate(Limits::UNTRUSTED), Ok(()));
    let mut out = [1.0; 4];
    pcm.read(1, 0, &mut out[1..3]);
    assert_eq!(
        out.map(f32::to_bits),
        [1.0f32.to_bits(), 0xc0800000, 1, 1.0f32.to_bits()]
    );
    let previous = out;
    pcm.read(usize::MAX, 0, &mut out);
    pcm.read(0, usize::MAX, &mut out);
    assert_eq!(out, previous);
}

#[test]
fn pcm_preserves_error_order_and_budget_edges() {
    let refuse = |data: &[u8], limits, expected| {
        assert_eq!(Pcm::parse(data, limits).unwrap_err(), expected);
    };
    for end in 0..GOLDEN.len() {
        refuse(&GOLDEN[..end], Limits::UNTRUSTED, Error::Truncated);
    }
    for (index, value, expected) in [
        (0, 0, Error::BadMagic),
        (4, 0, Error::UnsupportedVersion),
        (6, 0, Error::BadFormat),
        (7, 1, Error::BadFormat),
        (12, 0, Error::BadFormat),
    ] {
        let mut bytes = GOLDEN;
        bytes[index] = value;
        refuse(&bytes, Limits::UNTRUSTED, expected);
    }
    let limit = Limits {
        max_payload_bytes: 31,
        ..Limits::UNTRUSTED
    };
    refuse(&GOLDEN[..16], limit, Error::LimitExceeded);
    refuse(
        &GOLDEN,
        Limits {
            max_seconds: f64::NAN,
            ..Limits::STANDARD
        },
        Error::LimitExceeded,
    );
    let mut bytes = GOLDEN.to_vec();
    bytes.extend([0]);
    refuse(&bytes, Limits::PLUGIN, Error::TrailingBytes);
    for bits in [
        0x40800001u32,
        0xc0800001,
        0x7f800000,
        0xff800000,
        0x7fc00000,
    ] {
        for offset in [16, 28] {
            let mut bytes = GOLDEN;
            bytes[offset..offset + 4].copy_from_slice(&bits.to_le_bytes());
            refuse(&bytes, Limits::STANDARD, Error::BadSamples);
        }
    }
}

fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut chunk = id.to_vec();
    chunk.extend_from_slice(&u32::try_from(body.len()).unwrap().to_le_bytes());
    chunk.extend_from_slice(body);
    if body.len() % 2 == 1 {
        chunk.push(0);
    }
    chunk
}

fn wave(tag: u16, bits: u16, channels: u16, samples: &[u8]) -> Vec<u8> {
    let stride = channels * (bits / 8);
    let mut fmt = tag.to_le_bytes().to_vec();
    fmt.extend(channels.to_le_bytes());
    fmt.extend(8000u32.to_le_bytes());
    fmt.extend((8000u32 * u32::from(stride)).to_le_bytes());
    fmt.extend(stride.to_le_bytes());
    fmt.extend(bits.to_le_bytes());
    let mut chunks = b"WAVE".to_vec();
    chunks.extend(chunk(b"JUNK", &[1]));
    chunks.extend(chunk(b"fmt ", &fmt));
    chunks.extend(chunk(b"data", samples));
    chunk(b"RIFF", &chunks)
}

#[test]
fn wave_checks_padding_budgets_and_planar_order() {
    let input = wave(1, 8, 2, &[0, 128, 64, 192, 255, 1]);
    let limits = Limits {
        max_seconds: 3.0 / 8000.0,
        max_payload_bytes: 40,
        max_file_bytes: input.len() as i64,
        ..Limits::PLUGIN
    };
    let decoded = decode_wave(&input, limits).unwrap();
    assert_eq!(
        decoded.samples,
        [-1.0, -0.5, 127.0 / 128.0, 0.0, 0.5, -127.0 / 128.0]
    );
    for end in 0..input.len() {
        assert_eq!(decode_wave(&input[..end], limits), Err(Error::Truncated));
    }
    for smaller in [
        Limits {
            max_file_bytes: limits.max_file_bytes - 1,
            ..limits
        },
        Limits {
            max_payload_bytes: 39,
            ..limits
        },
        Limits {
            max_seconds: 0.00037,
            ..limits
        },
    ] {
        assert_eq!(decode_wave(&input, smaller), Err(Error::LimitExceeded));
    }
}

#[test]
fn wave_checks_double_amplitude_before_narrowing() {
    for x in [
        f64::NAN,
        f64::INFINITY,
        4.0f64.next_up(),
        (-4.0f64).next_down(),
    ] {
        assert_eq!(
            decode_wave(&wave(3, 64, 1, &x.to_le_bytes()), Limits::PLUGIN),
            Err(Error::BadSamples)
        );
    }
    for x in [-0.0f64, std::f64::consts::PI, -4.0, 4.0] {
        let decoded = decode_wave(&wave(3, 64, 1, &x.to_le_bytes()), Limits::PLUGIN).unwrap();
        assert_eq!(decoded.samples[0].to_bits(), (x as f32).to_bits());
    }
}
