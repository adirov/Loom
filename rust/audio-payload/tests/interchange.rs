use loom_audio_payload::{Error, Limits, decode_interchange};

fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut bytes = name.to_vec();
    bytes.extend(u32::try_from(body.len()).unwrap().to_be_bytes());
    bytes.extend(body);
    if body.len() % 2 != 0 {
        bytes.push(0);
    }
    bytes
}

fn file(codec: &[u8; 4], width: u16, channels: u16, frames: u32, raw: &[u8]) -> Vec<u8> {
    let mut common = channels.to_be_bytes().to_vec();
    common.extend(frames.to_be_bytes());
    common.extend(width.to_be_bytes());
    common.extend(0x400bu16.to_be_bytes());
    common.extend((8000u64 << 51).to_be_bytes());
    common.extend(codec);
    let mut sound = vec![0; 8];
    sound.extend(raw);
    let mut form = b"AIFC".to_vec();
    form.extend(chunk(b"SSND", &sound));
    form.extend(chunk(b"COMM", &common));
    chunk(b"FORM", &form)
}

#[test]
fn aifc_uses_complete_frames_in_channel_order() {
    let input = file(b"sowt", 16, 2, 3, &[0, 128, 255, 127, 255, 255, 0, 0, 0]);
    let p = decode_interchange(&input, Limits::PLUGIN).unwrap();
    assert_eq!((p.rate, p.channels, p.frames), (8000, 2, 2));
    assert_eq!(p.samples, [-1.0, -1.0 / 32768.0, 32767.0 / 32768.0, 0.0]);
    let mut extended = input;
    extended.extend([1, 2, 3]);
    assert_eq!(decode_interchange(&extended, Limits::PLUGIN).unwrap(), p);
}

#[test]
fn preserves_law_codes_and_rejects_nonfinite_float_samples() {
    for (codec, samples, expected) in [
        (b"alaw", [0x55, 0xd5], [-8.0 / 32768.0, 8.0 / 32768.0]),
        (
            b"ULAW",
            [0x80, 0x00],
            [32124.0 / 32768.0, -32124.0 / 32768.0],
        ),
    ] {
        let p = decode_interchange(&file(codec, 8, 1, 2, &samples), Limits::UNTRUSTED).unwrap();
        assert_eq!(p.samples, expected);
    }
    for value in [f64::INFINITY, f64::NAN, 4.0f64.next_up()] {
        assert_eq!(
            decode_interchange(
                &file(b"FL64", 8, 1, 1, &value.to_be_bytes()),
                Limits::PLUGIN
            ),
            Err(Error::BadSamples)
        );
    }
}

#[test]
fn preserves_signed_swift_counts_and_truncating_header_fields() {
    let mut payload = loom_audio_payload::Payload {
        rate: 8000,
        channels: 1,
        frames: i64::MAX,
        samples: vec![0.0],
    };
    assert_eq!(payload.validate(Limits::STANDARD), Err(Error::BadFormat));
    payload.frames = -1;
    payload.channels = -1;
    assert_eq!(payload.validate(Limits::STANDARD), Err(Error::BadFormat));
    let bytes = payload.encode().unwrap();
    assert_eq!(bytes[6], 255);
    assert_eq!(bytes[12..16], [255; 4]);
}
