use super::Input;
use super::packed::{Rows, WireShapes};
use crate::values::lazy::{
    HUNDREDTHS, TAG_EMPTY_LIST, TAG_EMPTY_STRING, TAG_INT_I16, TAG_INT_U8, TAG_PACKED_F32,
    TAG_PACKED_F64, TAG_PACKED_HUNDREDTHS, TAG_SHORT_STRING,
};

const MAX_VALUES: usize = 2_000_000 - 2;

const MANY_ROWS: usize = 256;
const WHOLE_VALUE: usize = 3;
const BLOCK_BYTES: usize = 32 << 10;

struct Blocks<T> {
    blocks: Vec<Vec<T>>,
    open: usize,
}

impl<T> Default for Blocks<T> {
    fn default() -> Self {
        Self {
            blocks: Vec::new(),
            open: 0,
        }
    }
}

impl<T> Blocks<T> {
    fn with_room(&mut self, n: usize, most: usize) -> usize {
        let largest = BLOCK_BYTES / size_of::<T>();
        let mut previous = 0;
        if let Some(open) = self.blocks.get(self.open) {
            if open.capacity() - open.len() >= n {
                return self.open;
            }
            previous = open.capacity();
        }
        let id = self.blocks.len();
        let mut size = n;
        if n <= largest / 16 {
            size = n.max((previous * 2).min(largest).min(most));
            self.open = id;
        }
        self.blocks.push(Vec::with_capacity(size));
        id
    }
}

#[derive(Default)]
struct Level<'a> {
    items: Blocks<Input<'a>>,
    fields: Blocks<(&'a str, Input<'a>)>,
    groups: Vec<Group>,
    rows: Vec<(Place, Rows<'a>)>,
    below: Option<Box<Level<'a>>>,
}

#[derive(Clone, Copy)]
struct Place {
    record: bool,
    block: u32,
    at: u32,
}

struct Group {
    first: Place,
    count: u32,
    parent: Place,
}

impl Level<'_> {
    fn input(&self, group: &Group) -> Input<'_> {
        let Place { record, block, at } = group.first;
        let range = at as usize..(at + group.count) as usize;
        if record {
            Input::Record(&self.fields.blocks[block as usize][range])
        } else {
            Input::List(&self.items.blocks[block as usize][range])
        }
    }
}

struct Reader<'s, 'a> {
    left: usize,
    recording: bool,
    packs: bool,
    v2: bool,
    shapes: &'s mut WireShapes<'a>,
}

fn take<'a, const N: usize>(data: &mut &'a [u8]) -> Option<&'a [u8; N]> {
    let (item, rest) = data.split_first_chunk()?;
    *data = rest;
    Some(item)
}

fn count(data: &mut &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(*take(data)?) as usize)
}

impl<'a> Reader<'_, 'a> {
    fn text(&self, data: &mut &'a [u8]) -> Option<&'a str> {
        let n = count(data)?;
        (n <= crate::values::STRING_BYTES || self.recording).then_some(())?;
        let (text, rest) = data.split_at_checked(n)?;
        *data = rest;
        std::str::from_utf8(text).ok()
    }

    fn short_text(&self, data: &mut &'a [u8]) -> Option<&'a str> {
        let [n] = *take(data)?;
        let (text, rest) = data.split_at_checked(n as usize)?;
        *data = rest;
        std::str::from_utf8(text).ok()
    }

    #[inline(always)]
    fn node(
        &mut self,
        data: &mut &'a [u8],
        level: &mut Option<Box<Level<'a>>>,
        depth: usize,
        parent: Place,
        inside: bool,
    ) -> Option<Input<'a>> {
        let [tag] = *take(data)?;
        Some(match tag {
            0 => Input::Null,
            1 | 2 => Input::Bool(tag == 2),
            3 => Input::Int(i64::from_le_bytes(*take(data)?)),
            4 => Input::Double(f64::from_le_bytes(*take(data)?)),
            5 => Input::Text(self.text(data)?),
            6 | 7 => {
                let record = tag == 7;
                let n = count(data)?;
                if n == 0 {
                    return Some(if record {
                        Input::Record(&[])
                    } else {
                        Input::List(&[])
                    });
                }
                *data = self.group(data, n, level, depth, record, parent, inside)?;
                Input::Null
            }
            TAG_EMPTY_STRING if self.v2 => Input::Text(""),
            TAG_EMPTY_LIST if self.v2 => Input::List(&[]),
            TAG_INT_U8 if self.v2 => Input::Int((*take::<1>(data)?)[0] as i64),
            TAG_INT_I16 if self.v2 => Input::Int(i16::from_le_bytes(*take(data)?) as i64),
            TAG_SHORT_STRING if self.v2 => Input::Text(self.short_text(data)?),
            TAG_PACKED_F64 if self.v2 => {
                let n = count(data)?;
                if n == 0 {
                    return Some(Input::List(&[]));
                }
                *data = self.packed_numbers(data, n, 8, level, depth, parent)?;
                Input::Null
            }
            TAG_PACKED_F32 if self.v2 => {
                let n = count(data)?;
                if n == 0 {
                    return Some(Input::List(&[]));
                }
                *data = self.packed_numbers(data, n, 4, level, depth, parent)?;
                Input::Null
            }
            TAG_PACKED_HUNDREDTHS if self.v2 => {
                let n = count(data)?;
                if n == 0 {
                    return Some(Input::List(&[]));
                }
                *data = self.packed_numbers(data, n, 1, level, depth, parent)?;
                Input::Null
            }
            17 if self.v2 => {
                let id = count(data)?;
                let n = count(data)?;
                let (next, empty) =
                    self.shaped_record(data, id, Some(n), level, depth, parent, inside)?;
                *data = next;
                if empty {
                    return Some(Input::Record(&[]));
                }
                Input::Null
            }
            18 if self.v2 => {
                let id = count(data)?;
                let (next, empty) =
                    self.shaped_record(data, id, None, level, depth, parent, inside)?;
                *data = next;
                if empty {
                    return Some(Input::Record(&[]));
                }
                Input::Null
            }
            _ => return None,
        })
    }

    #[inline(never)]
    fn shaped_record(
        &mut self,
        mut data: &'a [u8],
        id: usize,
        def_count: Option<usize>,
        level: &mut Option<Box<Level<'a>>>,
        depth: usize,
        parent: Place,
        inside: bool,
    ) -> Option<(&'a [u8], bool)> {
        let n = if let Some(n) = def_count {
            self.left = self.left.checked_sub(n)?;
            let most = data.len() / 5;
            if n > most || (n > 0 && depth == 63) {
                return None;
            }
            let mut names = Vec::with_capacity(n);
            for _ in 0..n {
                names.push(self.text(&mut data)?);
            }
            self.shapes.define(id, names)?;
            n
        } else {
            let n = self.shapes.get(id)?.names.len();
            self.left = self.left.checked_sub(n)?;
            if n > data.len() || (n > 0 && depth == 63) {
                return None;
            }
            n
        };
        if n == 0 {
            return Some((data, true));
        }
        let level = level.get_or_insert_default();
        let inside = inside || depth >= WHOLE_VALUE;
        let most = data.len();
        let block = level.fields.with_room(n, most);
        let mut place = Place {
            record: true,
            block: block as u32,
            at: 0,
        };
        let fields = &mut level.fields.blocks[block];
        let first = fields.len();
        for i in 0..n {
            let name = self.shapes.get(id)?.names[i];
            place.at = (first + i) as u32;
            let value = self.node(&mut data, &mut level.below, depth + 1, place, inside)?;
            fields.push((name, value));
        }
        place.at = first as u32;
        level.groups.push(Group {
            first: place,
            count: n as u32,
            parent,
        });
        Some((data, false))
    }

    #[inline(never)]
    fn packed_numbers(
        &mut self,
        data: &'a [u8],
        n: usize,
        stride: usize,
        level: &mut Option<Box<Level<'a>>>,
        depth: usize,
        parent: Place,
    ) -> Option<&'a [u8]> {
        self.left = self.left.checked_sub(n)?;
        let total = n.checked_mul(stride)?;
        if total > data.len() || depth == 63 {
            return None;
        }
        let (body, rest) = data.split_at(total);
        let level = level.get_or_insert_default();
        let block = level.items.with_room(n, data.len() / stride);
        let items = &mut level.items.blocks[block];
        let first = items.len();
        match stride {
            8 => {
                for chunk in body.chunks_exact(8) {
                    let bytes: [u8; 8] = chunk.try_into().unwrap();
                    items.push(Input::Double(f64::from_le_bytes(bytes)));
                }
            }
            4 => {
                for chunk in body.chunks_exact(4) {
                    let bytes: [u8; 4] = chunk.try_into().unwrap();
                    items.push(Input::Double(f32::from_le_bytes(bytes) as f64));
                }
            }
            _ => {
                for &b in body {
                    items.push(Input::Double(f64::from_bits(HUNDREDTHS[b as usize])));
                }
            }
        }
        level.groups.push(Group {
            first: Place {
                record: false,
                block: block as u32,
                at: first as u32,
            },
            count: n as u32,
            parent,
        });
        Some(rest)
    }

    #[inline(never)]
    fn group(
        &mut self,
        mut data: &'a [u8],
        n: usize,
        level: &mut Option<Box<Level<'a>>>,
        depth: usize,
        record: bool,
        parent: Place,
        inside: bool,
    ) -> Option<&'a [u8]> {
        self.left = self.left.checked_sub(n)?;
        let most = data.len() / if record { 5 } else { 1 };
        let deepest = 63 + usize::from(self.recording);
        if n > most || depth == deepest {
            return None;
        }
        let level = level.get_or_insert_default();
        let whole = self.packs && (inside || depth == WHOLE_VALUE);
        if whole
            && !record
            && n >= MANY_ROWS
            && (data[0] == 7 || (self.v2 && matches!(data[0], 17 | 18)))
        {
            let rows = Rows::read(&mut data, n, depth + 1, &mut self.left, self.shapes, self.v2)?;
            level.rows.push((parent, rows));
            return Some(data);
        }
        let inside = inside || record && depth >= WHOLE_VALUE;
        let block = if record {
            level.fields.with_room(n, most)
        } else {
            level.items.with_room(n, most)
        };
        let mut place = Place {
            record,
            block: block as u32,
            at: 0,
        };
        let first;
        if record {
            let fields = &mut level.fields.blocks[block];
            first = fields.len();
            for at in first..first + n {
                if self.recording && *take(&mut data)? != [5] {
                    return None;
                }
                let name = self.text(&mut data)?;
                place.at = at as u32;
                let value = self.node(&mut data, &mut level.below, depth + 1, place, inside)?;
                fields.push((name, value));
            }
        } else {
            let items = &mut level.items.blocks[block];
            first = items.len();
            for at in first..first + n {
                place.at = at as u32;
                items.push(self.node(&mut data, &mut level.below, depth + 1, place, inside)?);
            }
        }
        place.at = first as u32;
        level.groups.push(Group {
            first: place,
            count: n as u32,
            parent,
        });
        Some(data)
    }

    fn read<T>(mut self, mut data: &'a [u8], work: impl FnOnce(Input<'_>) -> T) -> Option<T> {
        let tree = self.tree(&mut data)?;
        if !self.recording && !data.is_empty() {
            return None;
        }
        tree.visit(work)
    }

    fn tree(&mut self, data: &mut &'a [u8]) -> Option<Tree<'a>> {
        let mut top = None;
        let outside = Place {
            record: false,
            block: 0,
            at: 0,
        };
        let root = self.node(data, &mut top, 0, outside, false)?;
        Some(Tree { root, top })
    }
}

struct Tree<'a> {
    root: Input<'a>,
    top: Option<Box<Level<'a>>>,
}

impl Tree<'_> {
    fn visit<T>(self, work: impl FnOnce(Input<'_>) -> T) -> Option<T> {
        let Some(mut level) = self.top.map(|level| *level) else {
            return Some(work(self.root));
        };
        let mut above = Vec::new();
        while let Some(below) = level.below.take() {
            above.push(level);
            level = *below;
        }
        let (mut work, mut done) = (Some(work), None);
        let whole = visit(above, &level, &mut |root| done = work.take().map(|work| work(root)));
        if whole { done } else { None }
    }
}

fn visit(mut above: Vec<Level<'_>>, level: &Level<'_>, work: &mut dyn FnMut(Input<'_>)) -> bool {
    let Some(mut next) = above.pop() else {
        work(level.input(&level.groups[0]));
        return true;
    };
    let groups = level.groups.iter().map(|group| (group.parent, level.input(group)));
    let rows = level.rows.iter().map(|(parent, rows)| (*parent, Input::Rows(rows)));
    for (Place { record, block, at }, input) in groups.chain(rows) {
        let target = if record {
            &mut next.fields.blocks[block as usize][at as usize].1
        } else {
            &mut next.items.blocks[block as usize][at as usize]
        };
        *target = input;
    }
    visit(above, &next, work) && !level.rows.iter().any(|(_, rows)| rows.is_broken())
}

#[cfg(test)]
pub(super) fn one<T>(data: &mut &[u8], work: impl FnOnce(Input<'_>) -> T) -> Option<T> {
    let mut shapes = WireShapes::default();
    one_with_shapes(data, false, &mut shapes, work)
}

pub(super) fn one_with_shapes<'a, T>(
    data: &mut &'a [u8],
    v2: bool,
    shapes: &mut WireShapes<'a>,
    work: impl FnOnce(Input<'_>) -> T,
) -> Option<T> {
    let mut reader = Reader {
        left: MAX_VALUES,
        recording: false,
        packs: false,
        v2,
        shapes,
    };
    reader.tree(data)?.visit(work)
}

pub fn unpacked<T>(bytes: &[u8], max_values: usize, work: impl FnOnce(Input<'_>) -> T) -> Option<T> {
    let body = bytes.strip_prefix(b"LPI1")?;
    let mut shapes = WireShapes::default();
    Reader {
        left: MAX_VALUES.min(max_values.checked_sub(1)?),
        recording: false,
        packs: false,
        v2: false,
        shapes: &mut shapes,
    }
    .read(body, work)
}

pub fn value<T>(
    bytes: &[u8],
    read: impl FnOnce(crate::values::Values<'_>, crate::model::Value) -> T,
) -> Option<T> {
    page(bytes, |input| {
        let constants = crate::binary::Constants::default();
        let mut arena = crate::values::Arena::default();
        let value = input.value(&constants, &mut arena).ok()?;
        Some(read(crate::values::Values { constants: &constants, arena: &arena }, value))
    })?
}

pub fn page<T>(bytes: &[u8], work: impl FnOnce(Input<'_>) -> T) -> Option<T> {
    if bytes.len() > 16 << 20 {
        return None;
    }
    let (v2, body) = if let Some(rest) = bytes.strip_prefix(b"LPI1") {
        (false, rest)
    } else if let Some(rest) = bytes.strip_prefix(b"LPI2") {
        (true, rest)
    } else {
        return None;
    };
    let mut shapes = WireShapes::default();
    Reader {
        left: MAX_VALUES,
        recording: false,
        packs: true,
        v2,
        shapes: &mut shapes,
    }
    .read(body, work)
}

pub fn recorded<T>(bytes: &[u8], work: impl FnOnce(Input<'_>) -> T) -> Option<T> {
    let mut shapes = WireShapes::default();
    Reader {
        left: MAX_VALUES,
        recording: true,
        packs: false,
        v2: false,
        shapes: &mut shapes,
    }
    .read(bytes, work)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighboring_groups_keep_their_own_children() {
        let mut data = b"LPI1".to_vec();
        data.extend([6, 3, 0, 0, 0, 7, 2, 0, 0, 0, 1, 0, 0, 0, b'a', 0]);
        data.extend([1, 0, 0, 0, b'b', 6, 1, 0, 0, 0, 2, 6, 0, 0, 0, 0]);
        data.extend([6, 2, 0, 0, 0, 1, 7, 0, 0, 0, 0]);
        page(&data, |root| {
            let Input::List([Input::Record(first), Input::List([]), Input::List(last)]) = root
            else {
                panic!();
            };
            assert!(matches!(
                first,
                [("a", Input::Null), ("b", Input::List([Input::Bool(true)]))]
            ));
            assert!(matches!(last, [Input::Bool(false), Input::Record([])]));
        })
        .unwrap();
        for n in 0..data.len() {
            assert!(page(&data[..n], |_| ()).is_none());
        }
        data.push(0);
        assert!(page(&data, |_| ()).is_none());
    }

    #[test]
    fn recorded_keys_have_a_tag_and_the_expected_state_follows_the_argument() {
        let data = [7, 1, 0, 0, 0, 5, 1, 0, 0, 0, b'x', 2, 0];
        assert_eq!(
            recorded(&data, |v| matches!(
                v,
                Input::Record([("x", Input::Bool(true))])
            )),
            Some(true)
        );
        assert_eq!(recorded(&data[..11], |_| ()), None);
    }

    #[test]
    fn sizes_and_depth_are_checked_before_visiting() {
        let mut data = b"LPI1".to_vec();
        data.push(6);
        data.extend((MAX_VALUES as u32 + 1).to_le_bytes());
        data.resize(data.len() + MAX_VALUES + 1, 0);
        assert!(page(&data, |_| ()).is_none());
        let mut deep = b"LPI1".to_vec();
        for _ in 0..64 {
            deep.extend([6, 1, 0, 0, 0]);
        }
        deep.push(0);
        assert!(page(&deep, |_| ()).is_none());
    }
    #[derive(Debug, PartialEq)]
    enum Tree {
        Null,
        Bool(bool),
        Int(i64),
        Double(u64),
        Text(String),
        List(Vec<Tree>),
        Record(Vec<(String, Tree)>),
    }

    fn copy(value: Input<'_>) -> Tree {
        match value {
            Input::Null => Tree::Null,
            Input::Bool(v) => Tree::Bool(v),
            Input::Int(v) => Tree::Int(v),
            Input::Double(v) => Tree::Double(v.to_bits()),
            Input::Text(v) => Tree::Text(v.to_owned()),
            Input::List(v) => Tree::List(v.iter().map(|&v| copy(v)).collect()),
            Input::Rows(rows) => {
                let mut data = rows.bytes();
                Tree::List((0..rows.count()).map(|_| one(&mut data, copy).unwrap()).collect())
            }
            Input::Record(v) => {
                Tree::Record(v.iter().map(|&(k, v)| (k.to_owned(), copy(v))).collect())
            }
        }
    }

    fn plain_text(data: &mut &[u8]) -> Option<String> {
        let n = count(data)?;
        let text = data.get(..n)?.to_vec();
        *data = &data[n..];
        String::from_utf8(text).ok()
    }

    fn plain(data: &mut &[u8], depth: usize, recording: bool) -> Option<Tree> {
        (depth <= 63 + usize::from(recording)).then_some(())?;
        Some(match take::<1>(data)?[0] {
            0 => Tree::Null,
            1 => Tree::Bool(false),
            2 => Tree::Bool(true),
            3 => Tree::Int(i64::from_le_bytes(*take(data)?)),
            4 => Tree::Double(u64::from_le_bytes(*take(data)?)),
            5 => Tree::Text(plain_text(data)?),
            6 => {
                let n = count(data)?;
                let item = |_| plain(data, depth + 1, recording);
                Tree::List((0..n).map(item).collect::<Option<_>>()?)
            }
            7 => {
                let n = count(data)?;
                let field = |_| {
                    if recording && take::<1>(data)? != &[5] {
                        return None;
                    }
                    Some((plain_text(data)?, plain(data, depth + 1, recording)?))
                };
                Tree::Record((0..n).map(field).collect::<Option<_>>()?)
            }
            _ => return None,
        })
    }

    fn compare(data: &[u8]) -> [bool; 2] {
        let mut rest = data;
        let expected = plain(&mut rest, 0, false).filter(|_| rest.is_empty());
        let mut packet = b"LPI1".to_vec();
        packet.extend(data);
        assert_eq!(page(&packet, copy), expected, "{data:?}");
        let recording = plain(&mut &data[..], 0, true);
        assert_eq!(recorded(data, copy), recording, "{data:?}");
        [expected.is_some(), recording.is_some()]
    }

    struct Random(u64);

    impl Random {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as usize % n
        }

        fn group(&mut self, tag: u8, n: usize, data: &mut Vec<u8>) {
            data.push(tag);
            data.extend((n as u32).to_le_bytes());
        }

        fn text(&mut self, data: &mut Vec<u8>) {
            let text = [
                "",
                "a",
                "id",
                "сообщение",
                "👍🏽",
                "日本",
                "a longer plain text",
            ][self.below(7)];
            data.extend((text.len() as u32).to_le_bytes());
            data.extend(text.as_bytes());
        }

        fn write(&mut self, depth: usize, recording: bool, data: &mut Vec<u8>) {
            let tag = match depth {
                0 => 6 + self.below(2),
                1..5 => self.below(8),
                _ => self.below(6),
            } as u8;
            match tag {
                3 | 4 => {
                    data.push(tag);
                    let value = self.0.rotate_left(17);
                    data.extend(value.to_le_bytes());
                }
                5 => {
                    data.push(tag);
                    self.text(data);
                }
                6 | 7 => {
                    let n = [0, 1, 2, 5, 9, 60][self.below(if depth < 2 { 6 } else { 4 })];
                    self.group(tag, n, data);
                    for _ in 0..n {
                        if tag == 7 {
                            if recording {
                                data.push(5);
                            }
                            self.text(data);
                        }
                        self.write(depth + 1, recording, data);
                    }
                }
                _ => data.push(tag),
            }
        }
    }

    #[test]
    fn random_and_damaged_packets_read_like_a_plain_reader() {
        let mut random = Random(5);
        let mut seen = [[0; 2]; 2];
        for round in 0..600 {
            let mut data = Vec::new();
            random.write(0, round % 2 == 1, &mut data);
            for damage in 0..12 {
                let mut data = data.clone();
                let at = random.below(data.len());
                match damage {
                    0 => {}
                    1 => data.truncate(at),
                    2 | 3 => drop(data.remove(at)),
                    4 | 5 => data.insert(at, random.below(9) as u8),
                    6..9 => data[at] = random.below(9) as u8,
                    _ => data[at] = random.below(256) as u8,
                }
                for (seen, accepted) in seen.iter_mut().zip(compare(&data)) {
                    seen[usize::from(accepted)] += 1;
                }
            }
        }
        assert!(seen.iter().flatten().all(|&n| n > 500), "{seen:?}");
    }

    #[test]
    fn groups_of_every_size_keep_their_children_beside_each_other() {
        for tag in [6, 7] {
            let mut data = Vec::new();
            let sizes = (0..180)
                .flat_map(|n| [n, 1, 90 - n / 2, 0])
                .chain([1400, 3, 2000, 2]);
            let sizes = sizes.collect::<Vec<usize>>();
            data.push(6);
            data.extend((sizes.len() as u32).to_le_bytes());
            for (at, &n) in sizes.iter().enumerate() {
                data.push(tag);
                data.extend((n as u32).to_le_bytes());
                for i in 0..n {
                    if tag == 7 {
                        data.extend([1, 0, 0, 0, b'k']);
                    }
                    if i % 7 == 3 {
                        data.extend([6, 1, 0, 0, 0]);
                    }
                    data.push(3);
                    data.extend(((at * 10_000 + i) as i64).to_le_bytes());
                }
            }
            assert!(compare(&data)[0]);
        }
    }

    #[test]
    fn a_recording_goes_one_level_deeper_than_a_page() {
        for (depth, accepted) in [
            (62, [true, true]),
            (63, [true, true]),
            (64, [false, true]),
            (65, [false, false]),
        ] {
            for tag in [6, 7] {
                let mut data = Vec::new();
                for _ in 0..depth {
                    data.extend([tag, 1, 0, 0, 0]);
                    if tag == 7 {
                        data.extend([1, 0, 0, 0, b'k']);
                    }
                }
                data.extend([6, 0, 0, 0, 0]);
                if tag == 6 {
                    assert_eq!(compare(&data), accepted, "{depth}");
                } else {
                    assert_eq!(compare(&data), [accepted[0], false], "{depth}");
                }
            }
        }
    }

    #[test]
    fn a_block_is_never_larger_than_asked_or_than_the_packet_can_fill() {
        let mut blocks = Blocks::<u64>::default();
        let largest = BLOCK_BYTES / 8;
        for (n, most, size) in [
            (3, 1000, 3),
            (2, 1000, 6),
            (4, 1000, 6),
            (7, 9, 9),
            (largest, largest, largest),
            (200, 100_000, 200),
        ] {
            let at = blocks.with_room(n, most);
            assert_eq!(blocks.blocks[at].capacity(), size, "{n}");
            assert!(blocks.blocks[at].capacity() - blocks.blocks[at].len() >= n);
            blocks.blocks[at].extend((0..n).map(|v| v as u64));
        }
        for _ in 0..10_000 {
            let at = blocks.with_room(5, 100_000);
            blocks.blocks[at].extend([0; 5]);
        }
        assert!(blocks.blocks.iter().all(|b| b.capacity() <= largest));
        let sizes = blocks.blocks.iter().map(Vec::capacity).sum::<usize>();
        let used = blocks.blocks.iter().map(Vec::len).sum::<usize>();
        assert!(sizes < used + largest + used / 16);
    }

    #[test]
    fn texts_values_and_packets_are_accepted_up_to_their_exact_limits() {
        let text = |n: usize| {
            let mut data = vec![5];
            data.extend((n as u32).to_le_bytes());
            data.resize(5 + n, b'x');
            data
        };
        let list = |n: usize| {
            let mut data = vec![6];
            data.extend((n as u32).to_le_bytes());
            data
        };
        let packet = |data: &[u8]| [b"LPI1", data].concat();
        for (data, accepted, recording) in [
            (text(1 << 20), true, true),
            (text((1 << 20) + 1), false, true),
            ([list(MAX_VALUES), vec![0; MAX_VALUES]].concat(), true, true),
            (
                [list(MAX_VALUES + 1), vec![0; MAX_VALUES + 1]].concat(),
                false,
                false,
            ),
            (
                [
                    list(MAX_VALUES - 3),
                    vec![0; MAX_VALUES - 4],
                    list(3),
                    vec![0; 3],
                ]
                .concat(),
                true,
                true,
            ),
            (
                [
                    list(MAX_VALUES - 3),
                    vec![0; MAX_VALUES - 4],
                    list(4),
                    vec![0; 4],
                ]
                .concat(),
                false,
                false,
            ),
        ] {
            assert_eq!(page(&packet(&data), |_| ()).is_some(), accepted);
            assert_eq!(recorded(&data, |_| ()).is_some(), recording);
        }
        assert_eq!(MAX_VALUES, 1_999_998);
        let mut full = packet(&list(16));
        full.extend((0..15).flat_map(|_| text((1 << 20) - 5)));
        for (left, accepted) in [(16 << 20, true), ((16 << 20) + 1, false)] {
            let mut data = full.clone();
            data.extend(text(left - full.len() - 5));
            assert_eq!(data.len(), left);
            assert_eq!(page(&data, |_| ()).is_some(), accepted);
        }
    }
}
