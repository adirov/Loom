use crate::{
    hashing::{Map, WordHasher},
    model::{NodeId, Value},
    session::Instance,
    values::{Error, Result, STATE_BYTES, Values},
};
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, Debug, Default, Hash, Eq, PartialEq)]
pub struct InstanceId(pub u64);

#[derive(Hash, Eq, PartialEq)]
struct Address {
    parent: Option<InstanceId>,
    node: NodeId,
    row: Option<Vec<u8>>,
}

fn put(out: &mut Vec<u8>, bytes: &[u8], left: &mut usize) -> Result<()> {
    *left = left
        .checked_sub(bytes.len())
        .ok_or(Error::Limit("row identity bytes"))?;
    out.extend_from_slice(bytes);
    Ok(())
}

fn sized(out: &mut Vec<u8>, bytes: &[u8], left: &mut usize) -> Result<()> {
    let size = u32::try_from(bytes.len()).map_err(|_| Error::Limit("row identity bytes"))?;
    put(out, &size.to_le_bytes(), left)?;
    put(out, bytes, left)
}

pub(crate) fn encoded(values: Values<'_>, parts: &[Value]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut left = 1 << 20;
    for &part in parts {
        encode(values, part, &mut out, &mut left, 0)?;
    }
    Ok(out)
}

fn encode(
    values: Values<'_>,
    value: Value,
    out: &mut Vec<u8>,
    left: &mut usize,
    depth: usize,
) -> Result<()> {
    if depth > 128 {
        return Err(Error::Limit("row identity depth"));
    }
    let tag = match value {
        Value::Null => 0,
        Value::Bool(false) => 1,
        Value::Bool(true) => 2,
        Value::Int(_) => 3,
        Value::Double(_) => 4,
        Value::String(_) => 5,
        Value::List(_) => 6,
        Value::Record(_) => 7,
        Value::Spans(_) => 8,
    };
    put(out, &[tag], left)?;
    match value {
        Value::Int(i) => put(out, &i.to_le_bytes(), left)?,
        Value::Double(d) => {
            if d.is_nan() {
                return Err(Error::Unsupported("NaN row identity"));
            }
            let bits = if d == 0.0 { 0 } else { d.to_bits() };
            put(out, &bits.to_le_bytes(), left)?;
        }
        Value::String(id) => sized(out, values.key(id)?.as_bytes(), left)?,
        Value::List(range) => {
            put(out, &range.count.to_le_bytes(), left)?;
            for &v in values.list(range)? {
                encode(values, v, out, left, depth + 1)?;
            }
        }
        Value::Record(id) => {
            let (keys, items) = values.record(id)?;
            put(out, &(keys.len() as u32).to_le_bytes(), left)?;
            for (&key, &v) in keys.iter().zip(items) {
                sized(out, values.key(key)?.as_bytes(), left)?;
                encode(values, v, out, left, depth + 1)?;
            }
        }
        Value::Spans(id) => {
            let spans = values.spans(id)?;
            sized(out, values.key(spans.text)?.as_bytes(), left)?;
            put(out, &[u8::from(spans.plain)], left)?;
            put(out, &(spans.runs.len() as u32).to_le_bytes(), left)?;
            for run in spans.runs {
                put(out, &run.location.to_le_bytes(), left)?;
                put(out, &run.length.to_le_bytes(), left)?;
                encode(values, run.attributes, out, left, depth + 1)?;
            }
        }
        _ => (),
    }
    Ok(())
}

#[derive(Default)]
struct Occurrences {
    first: Option<u32>,
    duplicates: VecDeque<u32>,
}

impl Occurrences {
    fn push(&mut self, id: u32) {
        if self.first.is_none() {
            self.first = Some(id);
        } else {
            self.duplicates.push_back(id);
        }
    }
    fn pop(&mut self) -> Option<u32> {
        self.first.take().or_else(|| self.duplicates.pop_front())
    }
}

struct Known {
    parent: Option<(u32, InstanceId)>,
    node: NodeId,
    row: Option<(u32, u32)>,
    identity: InstanceId,
    origin: u32,
}

struct WaitingEntry {
    start: u32,
    len: u32,
    initial: u32,
    count: u32,
    next: u32,
}

pub(crate) struct Waiting {
    key: Vec<u8>,
    arena: Vec<u8>,
    entries: Vec<WaitingEntry>,
    buckets: Map<u64, u32>,
    moved: Option<(InstanceId, NodeId)>,
}

#[inline]
fn hash_waiting_key(bytes: &[u8]) -> u64 {
    let mut hasher = WordHasher::default();
    bytes.hash(&mut hasher);
    hasher.finish()
}

pub(crate) struct Identities {
    known: Vec<Known>,
    keys: Vec<u8>,
    matched: usize,
    moved: HashMap<Address, Occurrences>,
    indexed: bool,
    next: u64,
    left: usize,
    found: Option<u32>,
}

impl Identities {
    pub(crate) fn new(next: u64) -> Self {
        Self {
            known: Vec::new(),
            keys: Vec::new(),
            matched: 0,
            moved: HashMap::new(),
            indexed: false,
            next,
            left: STATE_BYTES,
            found: None,
        }
    }

    pub(crate) fn found(&self) -> Option<usize> {
        self.found.map(|at| at as usize)
    }

    pub(crate) fn upcoming(&self) -> Option<usize> {
        (!self.indexed).then_some(self.matched).filter(|&at| at < self.known.len())
    }

    pub(crate) fn found_origin(&self) -> Option<usize> {
        self.found.map(|at| self.known[at as usize].origin as usize)
    }

    pub(crate) fn skip(&mut self, from: usize, to: usize) {
        if !self.indexed && self.matched == from + 1 {
            self.matched = to;
        }
    }

    pub(crate) fn skip_known(&mut self, from: usize, count: usize) {
        if !self.indexed && self.matched == from + 1 {
            self.matched = from + count;
        }
    }

    pub(crate) fn recycle(mut self) -> Option<Self> {
        if self.known.capacity() > 4096 || self.keys.capacity() > 65536 || self.moved.capacity() > 2048 {
            return None;
        }
        self.known.clear();
        self.keys.clear();
        self.moved.clear();
        self.indexed = false;
        self.matched = 0;
        self.found = None;
        self.left = STATE_BYTES;
        Some(self)
    }

    pub(crate) fn resume(
        next: u64,
        prior: &[Instance],
        values: Values<'_>,
        spare: Option<Self>,
    ) -> Result<Self> {
        let mut ids = spare.unwrap_or_else(|| Self::new(next));
        ids.next = next;
        ids.known.reserve(prior.len());
        let mut left = STATE_BYTES;
        for (origin, i) in prior.iter().enumerate() {
            let row = match i.row_key {
                Some(key) => {
                    let start = ids.keys.len() as u32;
                    encode(values, key, &mut ids.keys, &mut left, 0)?;
                    Some((start, ids.keys.len() as u32))
                }
                None => None,
            };
            ids.known.push(Known {
                parent: i.parent.map(|p| (p, prior[p as usize].identity)),
                node: i.node,
                row,
                identity: i.identity,
                origin: origin as u32,
            });
        }
        Ok(ids)
    }

    pub(crate) fn resume_ranges(
        next: u64,
        prior: &[Instance],
        ranges: &[std::ops::Range<u32>],
        values: Values<'_>,
        spare: Option<Self>,
    ) -> Result<Self> {
        let mut ids = spare.unwrap_or_else(|| Self::new(next));
        ids.next = next;
        let total: usize = ranges.iter().map(|r| (r.end - r.start) as usize).sum();
        ids.known.reserve(total);
        let mut left = STATE_BYTES;
        for range in ranges {
            let first = ids.known.len() as u32;
            for (off, i) in prior[range.start as usize..range.end as usize].iter().enumerate() {
                let row = match i.row_key {
                    Some(key) => {
                        let start = ids.keys.len() as u32;
                        encode(values, key, &mut ids.keys, &mut left, 0)?;
                        Some((start, ids.keys.len() as u32))
                    }
                    None => None,
                };
                ids.known.push(Known {
                    parent: i.parent.map(|p| {
                        let at = p.checked_sub(range.start).map_or(0, |inside| first + inside);
                        (at, prior[p as usize].identity)
                    }),
                    node: i.node,
                    row,
                    identity: i.identity,
                    origin: range.start + off as u32,
                });
            }
        }
        Ok(ids)
    }

    pub(crate) fn next(&self) -> u64 {
        self.next
    }

    pub(crate) fn advance(&mut self, next: u64) {
        self.next = next;
    }

    fn row(&self, known: &Known) -> Option<&[u8]> {
        known
            .row
            .map(|(start, end)| &self.keys[start as usize..end as usize])
    }

    fn moved(&mut self) -> &mut HashMap<Address, Occurrences> {
        if !self.indexed {
            let rest = &self.known[self.matched..];
            self.moved.reserve(rest.len());
            for (at, known) in rest.iter().enumerate() {
                let address = Address {
                    parent: known.parent.map(|p| p.1),
                    node: known.node,
                    row: self.row(known).map(<[u8]>::to_vec),
                };
                self.moved.entry(address).or_default().push((self.matched + at) as u32);
            }
            self.indexed = true;
        }
        &mut self.moved
    }

    pub(crate) fn waiting(&self, parent: InstanceId, node: NodeId) -> Waiting {
        let mut waiting = Waiting {
            key: Vec::new(),
            arena: Vec::new(),
            entries: Vec::new(),
            buckets: Map::default(),
            moved: None,
        };
        if self.indexed {
            waiting.moved = Some((parent, node));
            return waiting;
        }
        if let Some(list) = self.matched.checked_sub(1)
            && self.known[list].identity == parent
        {
            for known in &self.known[self.matched..] {
                match known.parent {
                    Some((at, _)) if at as usize >= list => {
                        if at as usize == list
                            && known.node == node
                            && let Some(row) = self.row(known)
                        {
                            waiting.insert_bytes(row, 1);
                        }
                    }
                    _ => break,
                }
            }
        }
        waiting
    }

    pub(crate) fn assign(
        &mut self,
        instances: &[Instance],
        index: usize,
        values: Values<'_>,
    ) -> Result<InstanceId> {
        let item = &instances[index];
        self.assign_under(item, item.parent.map(|p| instances[p as usize].identity), values)
    }

    pub(crate) fn previous(mut self, instances: &[Instance], values: Values<'_>) -> Result<Vec<InstanceId>> {
        self.moved.clear();
        self.indexed = false;
        self.matched = 0;
        self.left = STATE_BYTES;
        let mut ids = Vec::with_capacity(instances.len());
        for item in instances {
            let parent = item.parent.map(|p| ids[p as usize]);
            let id = self.assign_under(item, parent, values)?;
            ids.push(if self.found.is_some() { id } else { InstanceId::default() });
        }
        Ok(ids)
    }

    fn assign_under(&mut self, i: &Instance, parent: Option<InstanceId>, values: Values<'_>) -> Result<InstanceId> {
        self.found = None;
        if !self.known.is_empty() {
            let start = self.keys.len();
            if let Some(key) = i.row_key {
                encode(values, key, &mut self.keys, &mut self.left, 0)?;
            }
            let row = i.row_key.map(|_| &self.keys[start..]);
            let found = if !self.indexed
                && let Some(known) = self.known.get(self.matched)
                && known.node == i.node
                && known.parent.map(|p| p.1) == parent
                && self.row(known) == row
            {
                self.matched += 1;
                Some(self.matched as u32 - 1)
            } else {
                let address = Address {
                    parent,
                    node: i.node,
                    row: row.map(<[u8]>::to_vec),
                };
                self.moved().get_mut(&address).and_then(Occurrences::pop)
            };
            self.keys.truncate(start);
            if let Some(at) = found {
                self.found = Some(at);
                return Ok(self.known[at as usize].identity);
            }
        }
        let id = InstanceId(self.next);
        self.next = self
            .next
            .checked_add(1)
            .ok_or(Error::Limit("instance identities"))?;
        Ok(id)
    }
}

impl Waiting {
    fn find_entry(&self, bytes: &[u8], hash: u64) -> Option<usize> {
        let mut cur = self.buckets.get(&hash).copied().unwrap_or(u32::MAX);
        while cur != u32::MAX {
            let idx = cur as usize;
            let e = &self.entries[idx];
            let s = e.start as usize;
            if &self.arena[s..s + e.len as usize] == bytes {
                return Some(idx);
            }
            cur = e.next;
        }
        None
    }

    fn insert_bytes(&mut self, bytes: &[u8], count: u32) -> usize {
        let hash = hash_waiting_key(bytes);
        if let Some(idx) = self.find_entry(bytes, hash) {
            self.entries[idx].initial += count;
            self.entries[idx].count += count;
            return idx;
        }
        let start = self.arena.len() as u32;
        let len = bytes.len() as u32;
        self.arena.extend_from_slice(bytes);
        let head = self.buckets.get(&hash).copied().unwrap_or(u32::MAX);
        let idx = self.entries.len() as u32;
        self.entries.push(WaitingEntry {
            start,
            len,
            initial: count,
            count,
            next: head,
        });
        self.buckets.insert(hash, idx);
        idx as usize
    }

    pub(crate) fn reset(&mut self) {
        for entry in &mut self.entries {
            entry.count = entry.initial;
        }
    }

    pub(crate) fn claims(&mut self, ids: &Identities, key: Value, values: Values<'_>) -> bool {
        self.key.clear();
        let mut left = STATE_BYTES;
        if self.moved.is_none() && self.entries.is_empty()
            || encode(values, key, &mut self.key, &mut left, 0).is_err()
        {
            return false;
        }
        let hash = hash_waiting_key(&self.key);
        let idx = if let Some(idx) = self.find_entry(&self.key, hash) {
            idx
        } else if let Some((parent, node)) = self.moved {
            let address = Address {
                parent: Some(parent),
                node,
                row: Some(self.key.clone()),
            };
            let count = ids
                .moved
                .get(&address)
                .map_or(0, |ids| {
                    (usize::from(ids.first.is_some()) + ids.duplicates.len()) as u32
                });
            let row = std::mem::take(&mut self.key);
            let idx = self.insert_bytes(&row, count);
            self.key = row;
            idx
        } else {
            return false;
        };
        let entry = &mut self.entries[idx];
        if entry.count > 0 {
            entry.count -= 1;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{binary::Constants, values::Arena};

    fn tree(seed: &mut u64) -> Vec<Instance> {
        let mut next = |limit: u64| {
            *seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (*seed >> 33) % limit
        };
        let mut all: Vec<Instance> = Vec::new();
        let mut path: Vec<u32> = Vec::new();
        for id in 0..next(40) as u32 {
            path.truncate(if path.is_empty() {
                0
            } else {
                1 + next(path.len() as u64) as usize
            });
            all.push(Instance {
                identity: InstanceId(0),
                row_key: (next(2) == 0).then(|| Value::Int(next(4) as i64)),
                row_index: None,
                node: NodeId(next(3) as u32),
                kind: 0,
                parent: path.last().copied(),
                properties: Default::default(),
                locals: Default::default(),
            });
            path.push(id);
        }
        all
    }

    #[test]
    fn a_failed_key_leaves_the_next_waiting_claim_intact() {
        let values = Values {
            constants: &Constants::default(),
            arena: &Arena::default(),
        };
        let ids = Identities::new(1);
        let mut waiting = ids.waiting(InstanceId(1), NodeId(0));
        let key = Value::Double(0.0);
        let mut row = Vec::new();
        let mut left = STATE_BYTES;
        encode(values, key, &mut row, &mut left, 0).unwrap();
        waiting.insert_bytes(&row, 2);
        assert!(waiting.claims(&ids, key, values));
        assert!(!waiting.claims(&ids, Value::Double(f64::NAN), values));
        assert!(waiting.claims(&ids, Value::Double(-0.0), values));
        assert!(!waiting.claims(&ids, key, values));
    }

    #[test]
    fn elements_keep_the_identity_of_the_first_waiting_one_at_their_place() {
        type Place = (Option<u64>, u32, Option<i64>);
        let place = |all: &[Instance], i: usize| -> Place {
            let row = all[i].row_key.map(|key| match key {
                Value::Int(key) => key,
                _ => unreachable!(),
            });
            (
                all[i].parent.map(|p| all[p as usize].identity.0),
                all[i].node.0,
                row,
            )
        };
        let constants = Constants::default();
        let arena = Arena::default();
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        let mut seed = 7;
        let mut kept = 0;
        let mut spare = None;
        for round in 0..4000 {
            let mut old = tree(&mut seed);
            let mut fresh = Identities::new(1);
            for i in 0..old.len() {
                old[i].identity = fresh.assign(&old, i, values).unwrap();
            }
            let mut new = tree(&mut seed);
            if round % 2 == 0 {
                let from = new.len().min(old.len()) / 2;
                new = old.clone();
                new.truncate(old.len() - from);
                new.iter_mut()
                    .skip(from)
                    .step_by(5)
                    .for_each(|i| i.row_key = Some(Value::Int(1)));
            }
            let mut waiting: HashMap<Place, VecDeque<u64>> = HashMap::new();
            for i in 0..old.len() {
                waiting
                    .entry(place(&old, i))
                    .or_default()
                    .push_back(old[i].identity.0);
            }
            let mut ids = Identities::resume(fresh.next(), &old, values, spare).unwrap();
            let mut next = fresh.next();
            for i in 0..new.len() {
                new[i].identity = InstanceId(0);
                let found = waiting
                    .get_mut(&place(&new, i))
                    .and_then(VecDeque::pop_front);
                kept += usize::from(found.is_some());
                let wanted = found.unwrap_or_else(|| {
                    next += 1;
                    next - 1
                });
                new[i].identity = ids.assign(&new, i, values).unwrap();
                assert_eq!(new[i].identity.0, wanted);
                for node in 0..3 {
                    let mut rows = ids.waiting(new[i].identity, NodeId(node));
                    let mut used = [0; 4];
                    for key in [0, 1, 1, 2, 3, 3, 3] {
                        let at = (Some(wanted), node, Some(key));
                        let left = waiting.get(&at).map_or(0, VecDeque::len);
                        let used = &mut used[key as usize];
                        let claimed = rows.claims(&ids, Value::Int(key), values);
                        assert_eq!(claimed, *used < left);
                        *used += usize::from(claimed);
                    }
                }
            }
            assert_eq!(ids.next(), next);
            spare = ids.recycle();
        }
        assert!(kept > 10000);
    }
}
