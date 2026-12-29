use crate::{adler32, crc32};

fn chunk(output: &mut Vec<u8>, kind: &[u8; 4], bytes: &[u8]) -> Option<()> {
    output.extend(u32::try_from(bytes.len()).ok()?.to_be_bytes());
    let start = output.len();
    output.extend(kind);
    output.extend(bytes);
    output.extend(crc32(&output[start..]).to_be_bytes());
    Some(())
}

pub fn encode(width: u32, height: u32, bgra: &[u8]) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
        return None;
    }
    let stride = (width as usize).checked_mul(4)?;
    if stride.checked_mul(height as usize)? != bgra.len() {
        return None;
    }
    let raw_size = stride.checked_add(1)?.checked_mul(height as usize)?;
    let mut raw = Vec::new();
    raw.try_reserve_exact(raw_size).ok()?;
    for row in bgra.chunks_exact(stride) {
        raw.push(0);
        for &[b, g, r, a] in row.as_chunks::<4>().0 {
            let divisor = u32::from(a).max(1);
            let straight =
                |value| ((u32::from(value) * 255 + divisor / 2) / divisor).min(255) as u8;
            raw.extend([straight(r), straight(g), straight(b), a]);
        }
    }

    let block_size = usize::from(u16::MAX);
    let blocks = raw.chunks(block_size);
    let size = raw
        .len()
        .checked_add(blocks.len().checked_mul(5)?)?
        .checked_add(6)?;
    let mut header = [0; 13];
    header[..4].copy_from_slice(&width.to_be_bytes());
    header[4..8].copy_from_slice(&height.to_be_bytes());
    header[8..].copy_from_slice(&[8, 6, 0, 0, 0]);
    let mut output = Vec::new();
    output.try_reserve_exact(size.checked_add(57)?).ok()?;
    output.extend(b"\x89PNG\r\n\x1a\n");
    chunk(&mut output, b"IHDR", &header)?;
    output.extend(u32::try_from(size).ok()?.to_be_bytes());
    let start = output.len();
    output.extend(b"IDAT");
    output.extend([0x78, 0x01]);
    let last = blocks.len() - 1;
    for (index, block) in blocks.enumerate() {
        let len = block.len() as u16;
        output.push(u8::from(index == last));
        output.extend(len.to_le_bytes());
        output.extend((!len).to_le_bytes());
        output.extend(block);
    }
    output.extend(adler32(&raw).to_be_bytes());
    output.extend(crc32(&output[start..]).to_be_bytes());
    chunk(&mut output, b"IEND", &[])?;
    Some(output)
}
