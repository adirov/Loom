use crate::{
    Result,
    json::{Fields, Object, Value},
};
use loom_wire_bytes::{crc32, decode_base64, decode_zstandard, inflate_raw, inflate_zlib};

fn gunzip(data: &[u8], expected: usize) -> Option<Vec<u8>> {
    if data.len() < 20 || !data.starts_with(&[31, 139, 8]) {
        return None;
    }
    let flags = data[3];
    let (body, trailer) = data.split_at(data.len() - 8);
    if flags & 0xe0 != 0 || u32::from_le_bytes(trailer[4..].try_into().ok()?) as usize != expected {
        return None;
    }
    let mut rest = &body[10..];
    if flags & 4 != 0 {
        let (size, tail) = rest.split_first_chunk()?;
        rest = tail.get(u16::from_le_bytes(*size) as usize..)?;
    }
    for flag in [8, 16] {
        if flags & flag != 0 {
            rest = &rest[rest.iter().position(|&b| b == 0)? + 1..];
        }
    }
    if flags & 2 != 0 {
        let (check, tail) = rest.split_first_chunk()?;
        if u16::from_le_bytes(*check) != crc32(&body[..body.len() - rest.len()]) as u16 {
            return None;
        }
        rest = tail;
    }
    if rest.len() < 2 {
        return None;
    }
    let bytes = inflate_raw(rest, expected)?;
    (crc32(&bytes) == u32::from_le_bytes(trailer[..4].try_into().ok()?)).then_some(bytes)
}
fn unpack(data: Vec<u8>, compression: &str, expected: usize) -> Result<Vec<u8>> {
    match compression {
        "" => Ok(data),
        "zlib" => {
            if data.len() <= 6 {
                return Err("zlib data is truncated".into());
            }
            if data[0] & 15 != 8
                || u16::from_be_bytes([data[0], data[1]]) % 31 != 0
                || data[1] & 32 != 0
            {
                return Err("zlib header is invalid".into());
            }
            inflate_zlib(&data, expected)
                .ok_or_else(|| format!("zlib data does not inflate to {expected} bytes"))
        }
        "gzip" | "zstd" => {
            let result = if compression == "gzip" {
                gunzip(&data, expected)
            } else {
                decode_zstandard(&data, expected)
            };
            result.ok_or_else(|| {
                format!(
                    "invalid {compression} tile layer or incorrect size, expected {expected} bytes"
                )
            })
        }
        _ => Err(format!("compression {compression} is not supported")),
    }
}
static DIGITS: [u8; 256] = {
    let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut table = [0x80; 256];
    let mut value = 0;
    while value < letters.len() {
        table[letters[value] as usize] = value as u8;
        value += 1;
    }
    table
};
fn words(text: &[u8], count: usize) -> Option<Vec<u32>> {
    let groups = count.checked_mul(4)?.div_ceil(3);
    if text.len() != groups.checked_mul(4)? {
        return None;
    }
    let blocks = count / 3;
    let (head, tail) = text.split_at(blocks * 16);
    let mut words = Vec::with_capacity(count);
    let mut seen = 0;
    for block in head.as_chunks::<16>().0 {
        let mut bytes = [0u8; 12];
        for (group, out) in block
            .as_chunks::<4>()
            .0
            .iter()
            .zip(bytes.as_chunks_mut::<3>().0)
        {
            let [a, b, c, d] = group.map(|letter| DIGITS[usize::from(letter)]);
            seen |= a | b | c | d;
            let bits = u32::from(a) << 18 | u32::from(b) << 12 | u32::from(c) << 6 | u32::from(d);
            *out = [(bits >> 16) as u8, (bits >> 8) as u8, bits as u8];
        }
        words.extend(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(u32::from_le_bytes),
        );
    }
    let rest = decode_base64(tail).filter(|_| seen & 0x80 == 0)?;
    if rest.len() != (count - blocks * 3) * 4 {
        return None;
    }
    words.extend(
        rest.as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes),
    );
    Some(words)
}
fn words_filtered(text: &[u8], count: usize) -> Option<Vec<u32>> {
    let mut words = Vec::with_capacity(count);
    let mut block = [0u8; 16];
    let mut filled;
    let mut seen = 0u8;
    let full_blocks = count / 3;
    let mut bytes = text.iter().copied().filter(|b| {
        b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')
    });
    for _ in 0..full_blocks {
        filled = 0;
        while filled < 16 {
            block[filled] = bytes.next()?;
            filled += 1;
        }
        let mut out_bytes = [0u8; 12];
        for (group, out) in block
            .as_chunks::<4>()
            .0
            .iter()
            .zip(out_bytes.as_chunks_mut::<3>().0)
        {
            let [a, b, c, d] = group.map(|letter| DIGITS[usize::from(letter)]);
            seen |= a | b | c | d;
            let bits = u32::from(a) << 18 | u32::from(b) << 12 | u32::from(c) << 6 | u32::from(d);
            *out = [(bits >> 16) as u8, (bits >> 8) as u8, bits as u8];
        }
        if seen & 0x80 != 0 {
            return None;
        }
        words.extend(
            out_bytes
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(u32::from_le_bytes),
        );
    }
    let remaining_groups = (count - full_blocks * 3).checked_mul(4)?.div_ceil(3);
    let tail_len = remaining_groups.checked_mul(4)?;
    let mut tail = [0u8; 16];
    filled = 0;
    for b in bytes {
        if filled >= tail_len || filled >= tail.len() {
            return None;
        }
        tail[filled] = b;
        filled += 1;
    }
    if filled != tail_len {
        return None;
    }
    let rest = decode_base64(&tail[..filled])?;
    if rest.len() != (count - full_blocks * 3) * 4 {
        return None;
    }
    words.extend(
        rest.as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes),
    );
    Some(words)
}
pub fn gids(layer: &Object<'_>, count: usize) -> Result<Vec<u32>> {
    let data = layer.get("data").ok_or("tile layer has no data")?;
    let encoding = layer.text("encoding")?.unwrap_or("csv");
    if encoding == "csv" {
        let len = match data {
            Value::Cells(n, _) => *n,
            Value::Array(v) => v.len(),
            _ => return Err("tile layer data must be an array".into()),
        };
        if len != count {
            return Err(format!("tile layer data has {len} cells, expected {count}"));
        }
        if let Value::Cells(_, v) = data {
            return Ok(v.take());
        }
        return layer
            .list("data")?
            .iter()
            .map(|v| {
                v.number()
                    .filter(|n| *n >= 0.0 && *n <= u32::MAX as f64 && n.fract() == 0.0)
                    .map(|n| n as u32)
                    .ok_or_else(|| "tile layer data holds an invalid gid".into())
            })
            .collect();
    }
    if encoding != "base64" {
        return Err(format!("tile layer encoding {encoding} is not supported"));
    }
    let text = data
        .as_str()
        .ok_or("base64 tile layer data must be a string")?;
    if matches!(layer.text("compression"), Ok(None | Some("")))
        && let Some(words) = words(text.as_bytes(), count)
            .or_else(|| words_filtered(text.as_bytes(), count))
    {
        return Ok(words);
    }
    let data = decode_base64(text.as_bytes())
        .or_else(|| {
            let filtered: Vec<u8> = text
                .bytes()
                .filter(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
                .collect();
            decode_base64(&filtered)
        })
        .ok_or("tile layer data is not valid base64")?;
    let expected = count * 4;
    let bytes = unpack(data, layer.text("compression")?.unwrap_or(""), expected)?;
    if bytes.len() != expected {
        return Err(format!(
            "tile layer data has {} bytes, expected {expected}",
            bytes.len()
        ));
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::words;

    fn encode(bytes: &[u8]) -> Vec<u8> {
        let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut text = Vec::new();
        for chunk in bytes.chunks(3) {
            let bits = chunk
                .iter()
                .enumerate()
                .fold(0u32, |sum, (i, b)| sum | u32::from(*b) << (16 - 8 * i));
            for i in 0..4 {
                text.push(if i <= chunk.len() {
                    letters[(bits >> (18 - 6 * i) & 63) as usize]
                } else {
                    b'='
                });
            }
        }
        text
    }

    #[test]
    fn plain_base64_reads_straight_into_words() {
        let mut state = 0x1234_5678_9abc_def0_u64;
        for count in 0..40usize {
            let expected: Vec<u32> = (0..count)
                .map(|_| {
                    state = state
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    (state >> 32) as u32
                })
                .collect();
            let bytes: Vec<u8> = expected.iter().flat_map(|w| w.to_le_bytes()).collect();
            let text = encode(&bytes);
            assert_eq!(words(&text, count), Some(expected), "{count}");
            assert_eq!(words(&text, count + 1), None);
            if let Some(last) = text.len().checked_sub(1) {
                for at in [0, last / 2, last] {
                    let mut broken = text.clone();
                    broken[at] = b'*';
                    assert_eq!(words(&broken, count), None);
                }
                let mut spaced = text.clone();
                spaced.insert(last / 2, b' ');
                assert_eq!(words(&spaced, count), None);
            }
        }
    }

    #[test]
    fn words_filtered_decodes_wrapped_base64_and_rejects_bad_length() {
        use super::words_filtered;
        let expected: Vec<u32> = vec![1, 2, 3, 4, 5, 6, 7];
        let raw: Vec<u8> = expected.iter().flat_map(|w| w.to_le_bytes()).collect();
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut b64 = String::new();
        for chunk in raw.chunks(3) {
            let b0 = chunk[0];
            let b1 = chunk.get(1).copied().unwrap_or(0);
            let b2 = chunk.get(2).copied().unwrap_or(0);
            let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
            b64.push(alphabet[((n >> 18) & 63) as usize] as char);
            b64.push(alphabet[((n >> 12) & 63) as usize] as char);
            b64.push(if chunk.len() > 1 { alphabet[((n >> 6) & 63) as usize] as char } else { '=' });
            b64.push(if chunk.len() > 2 { alphabet[(n & 63) as usize] as char } else { '=' });
            b64.push('\n');
        }
        assert_eq!(words_filtered(b64.as_bytes(), expected.len()), Some(expected.clone()));
        assert_eq!(words_filtered(b64.as_bytes(), expected.len() + 1), None);
        assert_eq!(words_filtered(b64.as_bytes(), expected.len() - 1), None);
    }
}
