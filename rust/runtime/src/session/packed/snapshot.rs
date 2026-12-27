use super::*;
use crate::model::SlotId;
use crate::session::{Input, SnapshotRead};
use std::sync::OnceLock;

pub(crate) struct Snapshot {
    read: Arc<SnapshotRead>,
    slot: SlotId,
    pub(crate) count: usize,
    names: Box<[Box<str>]>,
    bounds: Vec<(usize, usize)>,
    columns: OnceLock<[Option<Column>; 2]>,
}

struct Column {
    position: usize,
    data: Vec<u8>,
    offsets: Vec<u32>,
}

impl Snapshot {
    pub(crate) fn open(
        constants: &Constants<'_>,
        arena: &mut Arena,
        read: &Arc<SnapshotRead>,
        slot: SlotId,
        count: usize,
    ) -> Option<Value> {
        if !(256..=COLLECTION_LIMIT).contains(&count) {
            return None;
        }
        let bytes = read(slot, 0, 0)?;
        if bytes.len() > STRING_BYTES {
            return None;
        }
        crate::session::packet::page(&bytes, |root| {
            let Input::List([Input::List(keys), Input::List(groups)]) = root else {
                return None;
            };
            if keys.is_empty() || keys.len() > SMALL || groups.len() != count.div_ceil(CHUNK_ROWS) {
                return None;
            }
            let mut names = Vec::with_capacity(keys.len());
            for key in *keys {
                let Input::Text(name) = key else { return None };
                names.push(*name);
            }
            let mut shapes = WireShapes::default();
            shapes.define(0, names)?;
            let shape = shapes.get(0)?;
            if !shape.ascii_unique {
                return None;
            }
            let mut charge = 32 * count + 16;
            let mut remaining = 2_000_000usize.checked_sub(count + 2)?;
            let mut chunks = Vec::with_capacity(groups.len());
            let mut bounds = Vec::with_capacity(groups.len());
            for (i, group) in groups.iter().enumerate() {
                let Input::Int(limit) = group else {
                    return None;
                };
                let start = i * CHUNK_ROWS;
                let rows = (count - start).min(CHUNK_ROWS);
                let values = (limit >> 32) as usize;
                let bytes = *limit as u32 as usize;
                if values < rows * keys.len()
                    || values > MAX_LOCAL / 2
                    || bytes < rows * shape.total_name_bytes
                    || bytes > STRING_BYTES
                {
                    return None;
                }
                remaining = remaining.checked_sub(values)?;
                charge = charge.checked_add(32 * values + bytes)?;
                chunks.push((start as u32, rows as u16));
                bounds.push((values, bytes));
            }
            if charge > arena.limit() {
                return None;
            }
            let mut data = CompactData::empty();
            data.total_bytes = charge;
            data.snapshot = Some(Box::new(Self {
                read: Arc::clone(read),
                slot,
                count,
                names: shape.names.iter().map(|&s| s.into()).collect(),
                bounds,
                columns: OnceLock::new(),
            }));
            arena
                .import_lazy_rows(
                    constants,
                    Arc::new(data),
                    &chunks,
                    &shape.sorted_names[..keys.len()],
                    shape.input_for_sorted,
                    shape.sorted_for_input,
                    shape.sorted_input,
                    charge,
                )
                .ok()?
        })?
    }

    pub(crate) fn block(
        &self,
        start: usize,
        count: usize,
    ) -> Option<(Arc<CompactData>, Amounts)> {
        let (limit, bytes) = *self.bounds.get(start / CHUNK_ROWS)?;
        let packet = (self.read)(self.slot, start, count)?;
        if packet.len() > bytes + (limit + count) * 9 + 9 {
            return None;
        }
        let mut cursor = Cursor(packet.strip_prefix(b"LPI2\x06")?);
        if cursor.count()? != count {
            return None;
        }
        let mut left = limit;
        let mut shapes = WireShapes::default();
        let rows = Rows::read(&mut cursor.0, count, 4, &mut left, &mut shapes, true)?;
        let shape = rows.shape.as_ref()?;
        if !cursor.0.is_empty()
            || left != 0
            || rows.chunks.len() != 1
            || rows.max_rel_depth as usize > VALUE_DEPTH
            || rows.max_collection as usize > COLLECTION_LIMIT
            || rows.input_bytes > (count + limit) * 16 + bytes
            || rows.amounts.bytes + rows.nested_shape_bytes > bytes
            || shape.n != self.names.len()
            || self
                .names
                .iter()
                .enumerate()
                .any(|(i, name)| shape.names[shape.sorted_for_input[i] as usize] != name.as_ref())
        {
            return None;
        }
        Some((rows.compact?, rows.amounts))
    }

    fn project(&self, position: usize) -> Option<Column> {
        if position >= self.names.len() {
            return None;
        }
        let data = (self.read)(self.slot, position + 1, 0)?;
        if data.len() > 2 * STRING_BYTES {
            return None;
        }
        let mut cursor = Cursor(data.strip_prefix(b"LPI2\x06")?);
        if cursor.count()? != self.count {
            return None;
        }
        let mut offsets = Vec::with_capacity(self.count);
        let mut stats = PassStats::default();
        let mut nested = NestedShapes::default();
        let mut shapes = WireShapes::default();
        let mut left = 0;
        for i in 0..self.count {
            if i % CHUNK_ROWS == 0 {
                stats = PassStats::default();
            }
            if !matches!(cursor.0.first(), Some(0..=5 | 8 | 10..=12)) {
                return None;
            }
            offsets.push((data.len() - cursor.0.len()) as u32);
            cursor.pass_inline_value(
                5,
                2,
                &mut left,
                &mut stats,
                &mut nested,
                &mut shapes,
                true,
                None,
            )?;
            if stats.amounts.bytes > self.bounds[i / CHUNK_ROWS].1 {
                return None;
            }
        }
        cursor.0.is_empty().then_some(Column {
            position,
            data,
            offsets,
        })
    }

    pub(crate) fn prepare(&self, key: Option<usize>, header: Option<usize>) -> bool {
        let columns = self.columns.get_or_init(|| {
            [
                key.and_then(|p| self.project(p)),
                header.and_then(|p| self.project(p)),
            ]
        });
        [key, header]
            .into_iter()
            .flatten()
            .all(|p| columns.iter().flatten().any(|c| c.position == p))
    }

    pub(crate) fn field(&self, index: usize, position: usize) -> Option<&[u8]> {
        let column = self
            .columns
            .get()?
            .iter()
            .flatten()
            .find(|c| c.position == position)?;
        column.value(index)
    }

    pub(crate) fn matches(
        &self,
        backing: &crate::values::LazyBacking,
        start: usize,
        count: usize,
    ) -> bool {
        let Some(columns) = self.columns.get() else {
            return true;
        };
        columns.iter().flatten().all(|column| {
            let sorted = backing.sorted_for_input[column.position] as usize;
            (0..count).all(|row| {
                let field = crate::values::lazy::peek_field_slice(backing, row, sorted);
                field
                    .zip(column.value(start + row))
                    .is_some_and(|(field, value)| field.starts_with(value))
            })
        })
    }
}

impl Column {
    fn value(&self, index: usize) -> Option<&[u8]> {
        let end = self
            .offsets
            .get(index + 1)
            .map_or(self.data.len(), |&i| i as usize);
        self.data.get(*self.offsets.get(index)? as usize..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::Values;
    use std::sync::atomic::AtomicUsize;

    fn list(n: usize) -> Vec<u8> {
        let mut out = b"LPI2\x06".to_vec();
        out.extend((n as u32).to_le_bytes());
        out
    }

    fn source(calls: Arc<AtomicUsize>, corrupt: u8) -> Arc<SnapshotRead> {
        Arc::new(move |slot, start, n| {
            assert_eq!(slot, SlotId(3));
            if n == 0 && start == 0 {
                let mut out = list(2);
                out.extend([6, 2, 0, 0, 0, 12, 2, b'i', b'd', 12, 3, b'd', b'a', b'y']);
                out.extend([6, 8, 0, 0, 0]);
                for _ in 0..8 {
                    out.push(3);
                    let values = if corrupt == 1 { 32768u64 } else { 64 };
                    out.extend(((values << 32) | 192).to_le_bytes());
                }
                return Some(out);
            }
            if n == 0 {
                let mut out = list(256);
                for i in 0..256 {
                    if start == 1 {
                        out.extend([10, i as u8]);
                    } else {
                        out.extend([12, 1, if corrupt == 2 { 255 } else { b'a' }]);
                    }
                }
                return Some(out);
            }
            calls.fetch_add(1, Relaxed);
            let mut out = list(n);
            for i in start..start + n {
                if i == start {
                    out.extend([
                        17, 0, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, b'i', b'd', 3, 0, 0, 0, b'd', b'a',
                        b'y',
                    ]);
                    if corrupt == 3 {
                        *out.last_mut().unwrap() = b'z';
                    }
                } else {
                    out.extend([18, 0, 0, 0, 0]);
                }
                out.extend([10, i as u8, 12, 1, b'a']);
            }
            match corrupt {
                4 => {
                    out.pop();
                }
                5 => out.push(0),
                6 => *out.last_mut().unwrap() = 255,
                8 => *out.last_mut().unwrap() = b'b',
                7 => {
                    out.truncate(out.len() - 3);
                    out.extend([12, 2, b'b', b'c']);
                }
                _ => {}
            }
            Some(out)
        })
    }

    #[test]
    fn projection_leaves_rows_on_host_and_fetches_each_chunk_once() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut arena = Arena::default();
        let constants = Constants::from_strings(vec!["id", "day"]);
        let Value::List(range) = Snapshot::open(
            &constants,
            &mut arena,
            &source(calls.clone(), 0),
            SlotId(3),
            256,
        )
        .unwrap() else {
            panic!()
        };
        let view = Values {
            constants: &constants,
            arena: &arena,
        };
        let rows = view.list(range).unwrap();
        let Value::Record(first) = rows[0] else {
            panic!()
        };
        let (backing, _) = arena.lazy_row(first).unwrap();
        let snapshot = backing.data.snapshot.as_ref().unwrap();
        assert!(snapshot.prepare(Some(0), Some(1)));
        assert_eq!(&snapshot.field(240, 0).unwrap()[..2], &[10, 240]);
        assert_eq!(&snapshot.field(240, 1).unwrap()[..3], &[12, 1, b'a']);
        assert_eq!(calls.load(Relaxed), 0);
        for i in [240, 241, 5, 1, 240] {
            let Value::Record(id) = rows[i] else { panic!() };
            let (_, values) = view.record(id).unwrap();
            assert_eq!(values[1], Value::Int(i as i64));
            assert_eq!(view.text(values[0]).unwrap(), "a");
        }
        assert_eq!(calls.load(Relaxed), 2);
        assert_eq!(arena.materialized_chunks(), 2);
    }

    #[test]
    fn snapshot_rejects_bad_bounds_columns_and_late_blocks() {
        for corrupt in 1..=8 {
            let mut arena = Arena::default();
            let constants = Constants::from_strings(vec!["id", "day"]);
            let read = source(Arc::new(AtomicUsize::new(0)), corrupt);
            let value = Snapshot::open(&constants, &mut arena, &read, SlotId(3), 256);
            if corrupt == 1 {
                assert!(value.is_none());
                continue;
            }
            let Value::List(range) = value.unwrap() else {
                panic!()
            };
            let view = Values {
                constants: &constants,
                arena: &arena,
            };
            let Value::Record(id) = view.list(range).unwrap()[255] else {
                panic!()
            };
            let (backing, _) = arena.lazy_row(id).unwrap();
            if corrupt == 8 {
                assert!(
                    backing
                        .data
                        .snapshot
                        .as_ref()
                        .unwrap()
                        .prepare(Some(0), Some(1))
                );
            }
            if corrupt == 2 {
                assert!(
                    !backing
                        .data
                        .snapshot
                        .as_ref()
                        .unwrap()
                        .prepare(Some(0), Some(1))
                );
            } else {
                assert!(view.record(id).is_err(), "{corrupt}");
            }
        }
    }
}
