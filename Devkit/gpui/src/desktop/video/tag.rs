use std::{
    fs::File,
    io::{Read, Result, Seek, SeekFrom, Write},
    ops::Range,
};

pub const SIZE: u64 = 19;
const LARGEST_INDEX: u64 = 1 << 26;
const PRIMARIES: &[(u32, u16)] = &[(2, 1), (3, 4), (4, 5), (5, 6), (8, 6), (6, 7), (7, 22), (9, 9), (11, 11)];
const TRANSFERS: &[(u32, u16)] =
    &[(5, 1), (5, 6), (4, 4), (8, 5), (6, 7), (1, 8), (7, 13), (12, 14), (13, 15), (15, 16), (16, 18)];
const MATRICES: &[(u32, u16)] = &[(1, 1), (2, 5), (2, 6), (3, 7), (4, 9), (5, 9)];
const FULL_RANGE: u32 = 1;
const VIDEO_RANGE: u32 = 2;

fn size(data: &[u8], start: usize) -> Option<usize> {
    let size = u32::from_be_bytes(data.get(start..start + 4)?.try_into().ok()?) as usize;
    (size >= 8 && start + size <= data.len()).then_some(size)
}

fn picture(data: &[u8], range: Range<usize>, parents: &mut Vec<usize>) -> Option<Range<usize>> {
    let mut start = range.start;
    while start < range.end {
        let end = start + size(&data[..range.end], start)?;
        parents.push(start);
        let inner = match &data[start + 4..start + 8] {
            b"avc1" | b"hvc1" | b"hev1" => return (start + 86 <= end).then_some(start + 86..end),
            b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" => start + 8..end,
            b"stsd" => start + 16..end,
            _ => end..end,
        };
        if let Some(found) = picture(data, inner, parents) {
            return Some(found);
        }
        parents.pop();
        start = end;
    }
    None
}

fn told(data: &[u8], range: Range<usize>) -> Option<&[u8]> {
    let mut start = range.start;
    while start < range.end {
        let end = start + size(&data[..range.end], start)?;
        if let Some(colors) = data[start + 4..end].strip_prefix(b"colrnclx") {
            return Some(colors);
        }
        start = end;
    }
    None
}

fn colr([primaries, transfer, matrix, range]: [u32; 4]) -> Vec<u8> {
    let code = |codes: &[(u32, u16)], value| {
        let known = codes.iter().find(|(name, _)| *name == value);
        known.map_or(2, |(_, code)| *code).to_be_bytes()
    };
    let codes = [code(PRIMARIES, primaries), code(TRANSFERS, transfer), code(MATRICES, matrix)];
    let range = if range == FULL_RANGE { 0x80 } else { 0 };
    [b"\0\0\0\x13colrnclx", codes.as_flattened(), &[range]].concat()
}

fn tell(index: &mut Vec<u8>, colors: [u32; 4]) -> bool {
    let mut parents = Vec::new();
    let Some(entry) = picture(index, 0..index.len(), &mut parents) else {
        return false;
    };
    if told(index, entry.clone()).is_some() {
        return false;
    }
    let colr = colr(colors);
    for parent in parents {
        let size = u32::from_be_bytes([0, 1, 2, 3].map(|byte| index[parent + byte]));
        index[parent..parent + 4].copy_from_slice(&(size + colr.len() as u32).to_be_bytes());
    }
    index.splice(entry.end..entry.end, colr);
    true
}

fn index(file: &mut File) -> Result<Option<(u64, Vec<u8>)>> {
    let length = file.metadata()?.len();
    let mut start = 0;
    while start + 16 <= length {
        let mut header = [0; 16];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut header)?;
        let words = header.as_chunks::<4>().0;
        let size = match u32::from_be_bytes(words[0]) {
            0 => length - start,
            1 => u64::from(u32::from_be_bytes(words[2])) << 32 | u64::from(u32::from_be_bytes(words[3])),
            size => u64::from(size),
        };
        if size < 8 || size > length - start {
            break;
        }
        if words[1] == *b"moov" {
            if size > LARGEST_INDEX {
                break;
            }
            let mut index = vec![0; size as usize];
            file.seek(SeekFrom::Start(start))?;
            file.read_exact(&mut index)?;
            return Ok(Some((start, index)));
        }
        start += size;
    }
    Ok(None)
}

// Windows 10 writes no colors into an mp4 file, and players then guess them from its height
pub fn tell_colors(path: &str, colors: [u32; 4]) -> Result<()> {
    let mut file = File::options().read(true).write(true).open(path)?;
    if let Some((start, mut index)) = index(&mut file)?
        && start + index.len() as u64 == file.metadata()?.len()
        && tell(&mut index, colors)
    {
        file.seek(SeekFrom::Start(start))?;
        file.write_all(&index)?;
    }
    Ok(())
}

pub fn told_colors(path: &str) -> Option<[u32; 4]> {
    let (_, index) = index(&mut File::open(path).ok()?).ok()??;
    let entry = picture(&index, 0..index.len(), &mut Vec::new())?;
    let &[a, b, c, d, e, f, range, ..] = told(&index, entry)? else {
        return None;
    };
    let name = |codes: &[(u32, u16)], code| {
        let known = codes.iter().find(|(_, known)| *known == u16::from_be_bytes(code));
        known.map_or(0, |(name, _)| *name)
    };
    let range = if range & 0x80 == 0 { VIDEO_RANGE } else { FULL_RANGE };
    Some([name(PRIMARIES, [a, b]), name(TRANSFERS, [c, d]), name(MATRICES, [e, f]), range])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32 + 8).to_be_bytes(), name.as_slice(), body].concat()
    }

    fn index(children: &[Vec<u8>]) -> Vec<u8> {
        let track = |entry: &[u8]| {
            let table = part(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1], entry].concat());
            let tables = part(b"stbl", &[table, part(b"stco", &[7; 12])].concat());
            part(b"trak", &part(b"mdia", &part(b"minf", &tables)))
        };
        let picture = part(b"avc1", &[vec![0; 78], children.concat()].concat());
        let sound = track(&part(b"mp4a", &[0; 28]));
        part(b"moov", &[part(b"mvhd", &[0; 100]), sound, track(&picture), part(b"udta", &[])].concat())
    }

    #[test]
    fn colors_are_told_once_and_every_size_around_them_grows() {
        let codec = part(b"avcC", &[1; 30]);
        let bt709 = part(b"colr", &[b"nclx".as_slice(), &[0, 1, 0, 1, 0, 1, 0]].concat());
        let mut told = index(&[codec.clone()]);
        assert!(tell(&mut told, [2, 5, 1, 2]));
        assert_eq!(told, index(&[codec.clone(), bt709]));
        let before = told.clone();
        assert!(!tell(&mut told, [5, 5, 2, 2]));
        assert_eq!(told, before);
        assert_eq!(colr([5, 5, 2, 1])[12..], [0, 6, 0, 1, 0, 5, 0x80]);
        assert_eq!(colr([9, 15, 4, 2])[12..], [0, 9, 0, 16, 0, 9, 0]);
    }

    #[test]
    fn colors_of_a_file_are_read_as_they_were_told() {
        let path = std::env::temp_dir().join(format!("loom-colors-{}.mp4", std::process::id()));
        let name = path.to_str().unwrap();
        let film = |after: &[u8]| [part(b"mdat", &[3; 50]), index(&[part(b"avcC", &[1; 30])]), after.to_vec()].concat();
        for colors in [[2, 5, 1, 2], [5, 5, 2, 1], [9, 15, 4, 2]] {
            std::fs::write(&path, film(&[])).unwrap();
            assert_eq!(told_colors(name), None);
            tell_colors(name, colors).unwrap();
            assert_eq!(told_colors(name), Some(colors));
        }
        let moved = film(&part(b"mdat", &[4; 50]));
        std::fs::write(&path, &moved).unwrap();
        tell_colors(name, [2, 5, 1, 2]).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), moved);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(told_colors(name), None);
    }

    #[test]
    fn a_damaged_or_foreign_index_stays_as_it_is() {
        let whole = index(&[part(b"avcC", &[1; 30])]);
        for end in 0..whole.len() {
            let mut cut = whole[..end].to_vec();
            assert!(!tell(&mut cut, [2, 5, 1, 2]), "{end}");
            assert_eq!(cut, whole[..end]);
        }
    }
}
