use crate::{Container, Error, Limits, Payload, alac::Alac, bits::Bits, pcmfile::Encoding};

pub fn decode_caf(input: &[u8], limits: Limits) -> Result<Payload, Error> {
    if !i64::try_from(input.len()).is_ok_and(|n| n <= limits.max_file_bytes) {
        return Err(Error::LimitExceeded);
    }
    if Container::sniff(input) != Some(Container::Caf) {
        return Err(Error::BadMagic);
    }
    let mut rest = &input[8..];
    let (mut desc, mut audio, mut cookie, mut table) = (None, None, None, None);
    while !rest.is_empty() {
        let (header, tail) = rest.split_first_chunk::<12>().ok_or(Error::Truncated)?;
        let size = u64::from_be_bytes(header[4..].try_into().map_err(|_| Error::Truncated)?);
        let id = &header[..4];
        let size = if id == b"data" && size == u64::MAX {
            tail.len()
        } else {
            u32::try_from(size).map_err(|_| Error::Truncated)? as usize
        };
        let (body, tail) = tail.split_at_checked(size).ok_or(Error::Truncated)?;
        let slot = match id {
            b"desc" => Some(&mut desc),
            b"data" => Some(&mut audio),
            b"kuki" => Some(&mut cookie),
            b"pakt" => Some(&mut table),
            _ => None,
        };
        if slot.is_some_and(|slot| slot.replace(body).is_some()) {
            return Err(Error::BadFormat);
        }
        rest = tail;
    }
    let mut desc = Bits::new(
        desc.and_then(|d| d.first_chunk::<32>())
            .ok_or(Error::BadFormat)?,
    )?;
    let audio = audio
        .and_then(|b| b.get(4..))
        .filter(|b| !b.is_empty())
        .ok_or(Error::BadFormat)?;
    let exact = f64::from_bits((desc.read(32) << 32) | desc.read(32));
    if !(exact > 0.0 && exact < 9223372036854775808.0 && exact.trunc() == exact) {
        return Err(Error::BadFormat);
    }
    let rate = exact as i64;
    let format = (desc.read(32) as u32).to_be_bytes();
    let flags = desc.read(32);
    let packet_bytes = desc.read(32) as usize;
    let packet_frames = desc.read(32);
    let channels = desc.read(32) as usize;
    let depth = desc.read(32) as usize;
    if &format == b"lpcm" {
        let little = flags & 2 != 0;
        let width = depth / 8;
        let encoding = match (flags & 1, depth) {
            (1, 32 | 64) => Encoding::Float { width, little },
            (0, 8 | 16 | 24 | 32) => Encoding::Integer { width, little },
            _ => return Err(Error::BadFormat),
        };
        if packet_frames != 1
            || !(1..=2).contains(&channels)
            || packet_bytes != channels * width
            || !limits.allows_format(rate, channels)
            || audio.len() % packet_bytes != 0
        {
            return Err(Error::BadFormat);
        }
        return encoding.decode(audio, audio.len() / packet_bytes, channels, rate, limits);
    }
    let cookie = cookie.ok_or(Error::BadFormat)?;
    let table = table.ok_or(Error::BadFormat)?;
    if &format != b"alac" {
        return Err(Error::BadFormat);
    }
    let wrapped = cookie.len() >= 48 && &cookie[4..8] == b"frma";
    let mut decoder = Alac::new(if wrapped { &cookie[24..] } else { cookie })?;
    if decoder.channels != channels || i64::from(decoder.rate) != rate {
        return Err(Error::BadFormat);
    }
    let mut bits = Bits::new(table)?;
    if table.len() < 24 || bits.read(32) != 0 {
        return Err(Error::BadFormat);
    }
    let count = bits.read(32) as usize;
    if count > audio.len() / 4 {
        return Err(Error::Truncated);
    }
    let valid_high = bits.read(32);
    let valid = ((valid_high << 32) | bits.read(32)) as usize;
    let skipped = bits.signed(32);
    bits.skip(32);
    let mut packets = Vec::new();
    packets
        .try_reserve_exact(count)
        .map_err(|_| Error::LimitExceeded)?;
    let mut remaining = audio;
    for _ in 0..count {
        let mut size = packet_bytes;
        if size == 0 {
            loop {
                let byte = bits.read(8) as usize;
                size = size
                    .checked_mul(128)
                    .and_then(|n| n.checked_add(byte & 127))
                    .ok_or(Error::Truncated)?;
                if byte < 128 || size > audio.len() {
                    break;
                }
            }
        }
        bits.require(0)?;
        let (packet, tail) = remaining.split_at_checked(size).ok_or(Error::Truncated)?;
        if size < 4 {
            return Err(Error::BadFormat);
        }
        packets.push(packet);
        remaining = tail;
    }
    if valid_high >= 0x7fff_ffff
        || skipped < 0
        || valid == 0
        || !limits.allows_format(rate, channels)
    {
        return Err(Error::BadFormat);
    }
    let longest = ((limits.max_seconds * rate as f64) as i64)
        .max(0)
        .min(limits.max_payload_bytes.saturating_sub(16).max(0) / 4 / channels as i64)
        as usize;
    let mut unheard = skipped as usize;
    if unheard > longest {
        return Err(Error::LimitExceeded);
    }
    let mut planes = vec![Vec::new(); channels];
    for packet in packets {
        decoder.decode(packet, &mut planes)?;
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
    Ok(Payload {
        rate,
        channels: channels as i64,
        frames: frames as i64,
        samples,
    })
}
