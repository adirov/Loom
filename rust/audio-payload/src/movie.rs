use crate::{Container, Error, Limits, Payload, alac::Alac};

#[derive(Clone, Copy)]
struct Boxes<'a>(&'a [u8]);

impl<'a> Boxes<'a> {
    fn next(&mut self) -> Result<Option<([u8; 4], Self)>, Error> {
        let Some(head) = self.0.first_chunk::<8>() else {
            return Ok(None);
        };
        let declared = u32::from_be_bytes(head[..4].try_into().map_err(|_| Error::Truncated)?);
        let name = head[4..].try_into().map_err(|_| Error::Truncated)?;
        let (size, header) = match declared {
            0 => (self.0.len(), 8),
            1 => (
                usize::try_from(self.long(8)?).map_err(|_| Error::Truncated)?,
                16,
            ),
            n => (n as usize, 8),
        };
        let (whole, rest) = self.0.split_at_checked(size).ok_or(Error::Truncated)?;
        let body = whole.get(header..).ok_or(Error::Truncated)?;
        self.0 = rest;
        Ok(Some((name, Self(body))))
    }

    fn all(mut self, name: &[u8; 4]) -> Result<Vec<Self>, Error> {
        let mut matches = Vec::new();
        while let Some((kind, body)) = self.next()? {
            if kind == *name {
                matches.try_reserve(1).map_err(|_| Error::LimitExceeded)?;
                matches.push(body);
            }
        }
        Ok(matches)
    }

    fn first(mut self, name: &[u8; 4]) -> Result<Option<Self>, Error> {
        let mut first = None;
        while let Some((kind, body)) = self.next()? {
            if kind == *name && first.is_none() {
                first = Some(body);
            }
        }
        Ok(first)
    }

    fn path(self, path: &[&[u8; 4]]) -> Result<Option<Self>, Error> {
        let mut current = self;
        for name in path {
            let Some(child) = current.first(name)? else {
                return Ok(None);
            };
            current = child;
        }
        Ok(Some(current))
    }

    fn word(self, offset: usize) -> Result<u32, Error> {
        let word = self
            .0
            .get(offset..)
            .and_then(|s| s.first_chunk::<4>())
            .ok_or(Error::Truncated)?;
        Ok(u32::from_be_bytes(*word))
    }

    fn long(self, offset: usize) -> Result<u64, Error> {
        let word = self
            .0
            .get(offset..)
            .and_then(|s| s.first_chunk::<8>())
            .ok_or(Error::Truncated)?;
        Ok(u64::from_be_bytes(*word))
    }

    fn clock(self) -> Result<u32, Error> {
        let speed = self.word(if self.word(0)? >> 24 == 1 { 20 } else { 12 })?;
        if speed == 0 {
            return Err(Error::BadFormat);
        }
        Ok(speed)
    }
}

fn packets<'a>(input: &'a [u8], table: Boxes<'a>) -> Result<Vec<&'a [u8]>, Error> {
    let sizes = table.first(b"stsz")?.ok_or(Error::BadFormat)?;
    let runs = table.first(b"stsc")?.ok_or(Error::BadFormat)?;
    let long = table.first(b"co64")?;
    let places = match long {
        Some(boxes) => boxes,
        None => table.first(b"stco")?.ok_or(Error::BadFormat)?,
    };
    let fixed = sizes.word(4)? as usize;
    let count = sizes.word(8)? as usize;
    let chunks = places.word(4)? as usize;
    let run_count = runs.word(4)? as usize;
    if count == 0
        || count > input.len() / 4
        || chunks > input.len()
        || run_count == 0
        || run_count > chunks
    {
        return Err(Error::BadFormat);
    }
    let mut packets = Vec::new();
    packets
        .try_reserve_exact(count)
        .map_err(|_| Error::LimitExceeded)?;
    let mut run = 0;
    for chunk in 0..chunks {
        if packets.len() == count {
            break;
        }
        if run + 1 < run_count && runs.word(8 + (run + 1) * 12)? as usize == chunk + 1 {
            run += 1;
        }
        if (run == 0 && runs.word(8)? != 1) || runs.word(16 + run * 12)? != 1 {
            return Err(Error::BadFormat);
        }
        let mut offset = if long.is_some() {
            usize::try_from(places.long(8 + chunk * 8)?).map_err(|_| Error::Truncated)?
        } else {
            places.word(8 + chunk * 4)? as usize
        };
        let batch = (runs.word(12 + run * 12)? as usize).min(count - packets.len());
        for _ in 0..batch {
            let size = if fixed == 0 {
                sizes.word(12 + packets.len() * 4)? as usize
            } else {
                fixed
            };
            if size < 4 {
                return Err(Error::BadFormat);
            }
            let end = offset.checked_add(size).ok_or(Error::Truncated)?;
            packets.push(input.get(offset..end).ok_or(Error::Truncated)?);
            offset = end;
        }
    }
    if packets.len() != count {
        return Err(Error::Truncated);
    }
    Ok(packets)
}

fn length(table: Boxes<'_>) -> Result<u64, Error> {
    let times = table.first(b"stts")?.ok_or(Error::BadFormat)?;
    let count = times.word(4)? as usize;
    if count > times.0.len() / 8 {
        return Err(Error::Truncated);
    }
    let mut sum = 0u64;
    for i in 0..count {
        let n = u64::from(times.word(8 + i * 8)?);
        let step = u64::from(times.word(12 + i * 8)?);
        sum = sum
            .checked_add(n * step)
            .filter(|n| *n < 1 << 40)
            .ok_or(Error::LimitExceeded)?;
    }
    Ok(sum)
}

fn edit(movie: Boxes<'_>, track: Boxes<'_>) -> Result<Option<(u64, u64, u32)>, Error> {
    let Some(list) = track.path(&[b"edts", b"elst"])? else {
        return Ok(None);
    };
    let Some(clock) = movie.first(b"mvhd")? else {
        return Ok(None);
    };
    let long = list.word(0)? >> 24 == 1;
    let width = if long { 20 } else { 12 };
    let count = list.word(4)? as usize;
    let scale = clock.clock()?;
    if count > list.0.len() / width {
        return Err(Error::BadFormat);
    }
    let mut found = None;
    let mut multiple = false;
    for i in 0..count {
        let pos = 8 + i * width;
        let span = if long {
            list.long(pos)?
        } else {
            u64::from(list.word(pos)?)
        };
        let start = if long {
            list.long(pos + 8)? as i64
        } else {
            i64::from(list.word(pos + 4)? as i32)
        };
        if start < 0 {
            continue;
        }
        if start >= 1 << 40 || span >= 1 << 40 {
            return Err(Error::LimitExceeded);
        }
        multiple |= found.replace((start as u64, span, scale)).is_some();
    }
    if multiple {
        return Err(Error::BadFormat);
    }
    Ok(found)
}

fn gaps(movie: Boxes<'_>) -> Result<Option<(u64, u64)>, Error> {
    let Some(meta) = movie.path(&[b"udta", b"meta"])? else {
        return Ok(None);
    };
    if meta.0.len() <= 4 {
        return Ok(None);
    }
    let Some(items) = Boxes(&meta.0[4..]).first(b"ilst")? else {
        return Ok(None);
    };
    for item in items.all(b"----")? {
        let Some(name) = item.first(b"name")? else {
            continue;
        };
        if name.0.get(4..) != Some(b"iTunSMPB") {
            continue;
        }
        let Some(text) = item.first(b"data")? else {
            continue;
        };
        if text.0.len() <= 8 {
            continue;
        }
        let words: Vec<_> = text.0[8..]
            .split(|b| *b == 32)
            .filter(|s| !s.is_empty())
            .take(4)
            .collect();
        let read = |i: usize| -> Option<u64> {
            let word = *words.get(i)?;
            if word.len() > 16 || !word.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            u64::from_str_radix(std::str::from_utf8(word).ok()?, 16).ok()
        };
        return Ok(read(1)
            .zip(read(3))
            .filter(|(start, len)| *start < 1 << 40 && *len > 0 && *len < 1 << 40));
    }
    Ok(None)
}

fn convert(ticks: u64, scale: u32, target: u32) -> Result<u64, Error> {
    if scale == target {
        return Ok(ticks);
    }
    let value = (ticks as f64 * f64::from(target) / f64::from(scale)).round();
    if value >= (1u64 << 40) as f64 {
        return Err(Error::LimitExceeded);
    }
    Ok(value as u64)
}

pub fn decode_movie(input: &[u8], limits: Limits) -> Result<Payload, Error> {
    if !i64::try_from(input.len()).is_ok_and(|n| n <= limits.max_file_bytes) {
        return Err(Error::LimitExceeded);
    }
    if Container::sniff(input) != Some(Container::M4a) {
        return Err(Error::BadMagic);
    }
    let file = Boxes(input);
    let movie = file.first(b"moov")?.ok_or(Error::BadFormat)?;
    if movie.first(b"mvex")?.is_some() || file.first(b"moof")?.is_some() {
        return Err(Error::BadFormat);
    }
    let mut sound = None;
    for track in movie.all(b"trak")? {
        if let Some(handler) = track.path(&[b"mdia", b"hdlr"])? {
            if handler.0.get(8..12) == Some(b"soun") && sound.is_none() {
                sound = Some(track);
            }
        }
    }
    let track = sound.ok_or(Error::BadFormat)?;
    let media = track.first(b"mdia")?.ok_or(Error::BadFormat)?;
    let clock = media.first(b"mdhd")?.ok_or(Error::BadFormat)?;
    let table = media.path(&[b"minf", b"stbl"])?.ok_or(Error::BadFormat)?;
    let entry = table.first(b"stsd")?.ok_or(Error::BadFormat)?;
    if entry.word(4)? == 0 {
        return Err(Error::BadFormat);
    }
    let (kind, body) = Boxes(&entry.0[8..]).next()?.ok_or(Error::BadFormat)?;
    let details = Boxes(body.0.get(28..).ok_or(Error::BadFormat)?);
    if &kind != b"alac" {
        return Err(Error::BadFormat);
    }
    let setup = details.first(b"alac")?.ok_or(Error::BadFormat)?;
    let mut decoder = Alac::new(setup.0.get(4..).ok_or(Error::BadFormat)?)?;
    let packets = packets(input, table)?;
    let scale = clock.clock()?;
    let duration = length(table)?;
    let mut end = convert(duration, scale, decoder.rate)?;
    let mut skipped = 0;
    if let Some((start, len, edit_scale)) = edit(movie, track)? {
        skipped = convert(start, scale, decoder.rate)?;
        let stop = start + convert(len, edit_scale, scale)?;
        let slack = u64::from(scale / edit_scale) + 1;
        if len > 0 && stop < duration.saturating_sub(slack) {
            end = convert(stop, scale, decoder.rate)?;
        }
    } else if let Some((start, len)) = gaps(movie)? {
        skipped = start;
        end = start + len;
    }
    decoder.track(packets, skipped as usize, end as usize, input.len(), limits)
}
