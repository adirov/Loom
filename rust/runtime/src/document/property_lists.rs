use super::*;

#[derive(Clone, Copy, Default)]
struct Entry {
    start: u32,
    length: u32,
    constants: u32,
    properties: TableRange,
}

pub(super) struct PropertyLists {
    recent: Vec<[u32; 2]>,
    slots: Vec<u32>,
    entries: Vec<Entry>,
    missed: usize,
    #[cfg(test)]
    hits: usize,
}

impl PropertyLists {
    pub(super) fn new(nodes: usize) -> Self {
        let count = nodes.clamp(8, 1024).next_power_of_two();
        Self {
            recent: vec![[0; 2]; count],
            slots: vec![0; (nodes * 2).max(16).next_power_of_two()],
            entries: vec![Entry::default()],
            missed: 0,
            #[cfg(test)]
            hits: 0,
        }
    }

    #[inline(always)]
    pub(super) fn read(
        &mut self,
        r: &mut Reader<'_>,
        at: &mut Cursor<'_>,
        c: &Counts,
        out: &mut Vec<Property>,
    ) -> Result<TableRange> {
        let start = at.position;
        let count = at.uint(64)?;
        if count == 0 {
            return Ok(TableRange::default());
        }
        let bucket = bucket(&at.input[start..], count as usize, self.recent.len());
        if let Some((id, length, cost)) = recall(at.input, start, r.values_left, &mut self.missed, &mut self.recent[bucket], |id| {
            let e = self.entries[id as usize];
            Some([e.start, e.length, e.constants])
        }) {
            at.position = start + length;
            r.values_left -= cost;
            #[cfg(test)]
            { self.hits += 1; }
            return Ok(self.entries[id as usize].properties);
        }
        r.apart(at, |r| self.learn(r, c, out, start, count, bucket))
    }

    #[inline(never)]
    fn learn(
        &mut self,
        r: &mut Reader<'_>,
        c: &Counts,
        out: &mut Vec<Property>,
        start: usize,
        count: u32,
        bucket: usize,
    ) -> Result<TableRange> {
        let mut properties = TableRange {
            start: out.len() as u32,
            count,
        };
        let before = r.values_left;
        r.properties(c, count, out)?;
        let mut known = locate(&mut self.slots, &r.input[start..r.position], self.entries.len() as u32, |id| {
            let e = self.entries[id as usize];
            let position = e.start as usize;
            &r.input[position..position + e.length as usize]
        });
        if known == 0 {
            known = self.entries.len() as u32;
            self.entries.push(Entry {
                start: start as u32,
                length: (r.position - start) as u32,
                constants: (before - r.values_left) as u32,
                properties,
            });
        } else {
            out.truncate(properties.start as usize);
            properties = self.entries[known as usize].properties;
        }
        let recent = &mut self.recent[bucket];
        recent[1] = recent[0];
        recent[0] = known;
        Ok(properties)
    }
}

#[inline(always)]
pub fn bucket(input: &[u8], count: usize, pairs: usize) -> usize {
    let Some(last) = count.checked_sub(1).and_then(|n| n.checked_mul(3))
        .and_then(|last| input.get(last..)).and_then(|s| s.first_chunk()) else {
        return 0;
    };
    let Some(first) = input.first_chunk() else { return 0; };
    let bits = u64::from(u32::from_le_bytes(*first)) << 32 | u64::from(u32::from_le_bytes(*last));
    (bits.wrapping_mul(0x9e3779b97f4a7c15) >> 54) as usize & pairs.saturating_sub(1)
}

#[inline(always)]
pub fn recall(
    input: &[u8], start: usize, budget: usize, missed: &mut usize, recent: &mut [u32; 2],
    entry: impl Fn(u32) -> Option<[u32; 3]>,
) -> Option<(u32, usize, usize)> {
    if *missed >= 2048 {
        return None;
    }
    for i in 0..2 {
        let id = recent[i];
        if id == 0 { return None; }
        let [position, length, cost] = entry(id)?;
        let n = length as usize;
        if cost as usize > budget || n > input.len().checked_sub(start)? {
            continue;
        }
        let previous = input.get(..(position as usize).checked_add(n)?)?;
        let same = same_at_end(previous, &input[..start + n], n);
        if same < n {
            *missed += same.min(2048);
            continue;
        }
        *missed = missed.saturating_sub(n);
        recent.swap(0, i);
        return Some((id, n, cost as usize));
    }
    None
}

#[inline(always)]
pub fn locate<'a>(slots: &mut [u32], data: &[u8], next: u32, previous: impl Fn(u32) -> &'a [u8]) -> u32 {
    use std::hash::Hasher;
    let Some(mask) = slots.len().checked_sub(1) else { return 0; };
    let mut hasher = crate::hashing::WordHasher::default();
    if let Some(last) = data.last_chunk::<8>() {
        hasher.write_u64(data.len() as u64);
        for word in data[..data.len() - 1].as_chunks::<8>().0 {
            hasher.write_u64(u64::from_le_bytes(*word));
        }
        hasher.write_u64(u64::from_le_bytes(*last));
    } else {
        hasher.write(data);
    }
    let spread = hasher.finish().wrapping_mul(0x9e3779b97f4a7c15);
    let mut slot = (spread >> 32) as usize & mask;
    for _ in 0..16 {
        let id = slots[slot];
        if id == 0 {
            slots[slot] = next;
            break;
        }
        if previous(id) == data {
            return id;
        }
        slot = (slot + 1) & mask;
    }
    0
}

#[inline(always)]
fn same_at_end(mut first: &[u8], mut second: &[u8], length: usize) -> usize {
    let mut left = length;
    loop {
        let (Some((first_rest, x)), Some((second_rest, y))) = (first.split_last_chunk(), second.split_last_chunk()) else {
            let pairs = first.iter().rev().zip(second.iter().rev());
            return length - left + pairs.take(left).take_while(|(x, y)| x == y).count();
        };
        let difference = u64::from_le_bytes(*x) ^ u64::from_le_bytes(*y);
        if difference != 0 {
            return length - left + left.min(difference.leading_zeros() as usize / 8);
        }
        if left <= 8 {
            return length;
        }
        left -= 8;
        first = first_rest;
        second = second_rest;
        if left > 24 && left + 8 == length && first[first.len() - left..] == second[second.len() - left..] {
            return length;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COUNTS: Counts = Counts {
        slots: 0,
        functions: 0,
        expressions: 0,
        actions: 0,
    };

    fn reader(input: &[u8]) -> Reader<'_> {
        Reader::new(input, DecodeProfile::Standard).unwrap()
    }

    fn read(pool: &mut PropertyLists, r: &mut Reader<'_>, out: &mut Vec<Property>) -> Result<TableRange> {
        let mut at = r.cursor;
        let range = pool.read(r, &mut at, &COUNTS, out)?;
        r.position = at.position;
        Ok(range)
    }

    #[test]
    fn lists_that_differ_at_the_tail_stay_reusable() {
        let mut slots = [0; 2048];
        let mut entries = vec![[0; 23]];
        for n in 64_u16..1000 {
            let mut data = [0; 23];
            data[21] = (n << 1) as u8 | 128;
            data[22] = (n >> 6) as u8;
            let next = entries.len() as u32;
            assert_eq!(locate(&mut slots, &data, next, |id| &entries[id as usize]), 0);
            entries.push(data);
        }
        let mut reused = 0;
        for (index, data) in entries.iter().enumerate().skip(1) {
            let found = locate(&mut slots, data, index as u32, |id| &entries[id as usize]);
            if found != 0 {
                assert_eq!(found as usize, index);
                reused += 1;
            }
        }
        assert!(reused >= 900);
    }

    #[test]
    fn equal_bytes_at_the_end_are_counted_like_one_by_one() {
        for length in 1..60 {
            for wrong in 0..=length {
                let earlier: Vec<u8> = (0..70).collect();
                let mut later = earlier.clone();
                if wrong < length {
                    later[70 - length + wrong] ^= 128;
                }
                later[..70 - length].fill(255);
                let expected = earlier[70 - length..].iter().rev().zip(later.iter().rev()).take_while(|(x, y)| x == y).count();
                assert_eq!(same_at_end(&earlier, &later, length), expected, "{length} {wrong}");
                assert_eq!(same_at_end(&earlier[70 - length..], &later, length), expected, "{length} {wrong}");
            }
        }
    }

    #[test]
    fn lists_with_shared_prefixes_keep_distinct_values_and_share_equal_ranges() {
        let mut bytes = b"LOOM\x04\0\0".to_vec();
        for i in 0..1500 {
            bytes.extend([2, 10, 0, 3, ((i * 31) % 80) as u8, 11, 0, 3, 6]);
            bytes.push(0);
        }
        let mut r = reader(&bytes);
        let mut pool = PropertyLists::new(3000);
        let mut out = Vec::new();
        let mut first = [None; 80];
        for i in 0..1500 {
            let index = (i * 31) % 80;
            let range = read(&mut pool, &mut r, &mut out).unwrap();
            assert_eq!(*first[index].get_or_insert(range), range);
            assert_eq!(
                range.slice(&out).unwrap()[0].value,
                PropertyValue::Constant(Value::Int((index as i64 >> 1) ^ -(index as i64 & 1)))
            );
            assert_eq!(read(&mut pool, &mut r, &mut out).unwrap().count, 0);
        }
        assert_eq!(out.len(), 160);
        assert_eq!(r.values_left, (1 << 20) - 3000);
        assert_eq!(r.position, bytes.len());
    }

    #[test]
    fn recall_requires_all_encoded_bytes_and_the_whole_value_budget() {
        let list = [1, 10, 0, 6, 2, 3, 2, 3, 4];
        let mut bytes = b"LOOM\x04\0\0".to_vec();
        bytes.extend(list);
        let second = bytes.len();
        bytes.extend(list);
        for end in second..=bytes.len() {
            for budget in 0..=3 {
                let mut r = reader(&bytes[..end]);
                let mut pool = PropertyLists::new(2);
                let mut out = Vec::new();
                let first = read(&mut pool, &mut r, &mut out).unwrap();
                r.values_left = budget;
                let got = read(&mut pool, &mut r, &mut out);
                let mut direct = reader(&bytes[..end]);
                direct.position = second;
                direct.values_left = budget;
                let expected = read(&mut PropertyLists::new(1), &mut direct, &mut Vec::new());
                if end == bytes.len() && budget == 3 {
                    assert_eq!(got.unwrap(), first);
                    assert_eq!(out.len(), 1);
                } else {
                    assert_eq!(got.unwrap_err(), expected.unwrap_err());
                }
                assert_eq!(r.values_left, direct.values_left);
                assert_eq!(r.position, direct.position);
            }
        }
    }
    #[test]
    fn the_two_newest_lists_with_matching_headers_are_recalled_with_bounded_work() {
        fn recalled(sequence: &[u8], suffix: usize) -> Vec<bool> {
            let mut bytes = b"LOOM\x04\0\0".to_vec();
            for &n in sequence {
                bytes.extend([
                    1,
                    10,
                    0,
                    6,
                    ((suffix + 1) as u8 & 127) | 128,
                    ((suffix + 1) >> 7) as u8,
                    3,
                    n,
                ]);
                bytes.extend(std::iter::repeat_n(1, suffix));
            }
            let mut r = reader(&bytes);
            let mut pool = PropertyLists::new(sequence.len());
            let mut out = Vec::new();
            sequence
                .iter()
                .map(|_| {
                    let hits = pool.hits;
                    let before = r.values_left;
                    read(&mut pool, &mut r, &mut out).unwrap();
                    assert_eq!(r.values_left, before - suffix - 2);
                    pool.hits > hits
                })
                .collect()
        }
        assert_eq!(
            recalled(&[8, 10, 12, 10, 14, 10, 12], 8),
            [false, false, false, true, false, true, false]
        );
        assert_eq!(recalled(&[8, 10, 8], 2000), [false, false, true]);
        assert_eq!(recalled(&[8, 10, 8], 2100), [false, false, false]);
        assert_eq!(
            recalled(&[8, 10, 8, 10, 8, 10], 1000),
            [false, false, true, true, true, true]
        );
    }
}
