use crate::model::{PropertyValue, SlotId};
use std::borrow::Cow;
use std::ops::Range;

pub(crate) enum Reads {
    One(SlotId),
    Other(Box<[SlotId]>),
}

impl Reads {
    fn new(slots: &[SlotId]) -> Self {
        match slots {
            &[slot] => Self::One(slot),
            slots => Self::Other(slots.into()),
        }
    }

    fn slots(&self) -> &[SlotId] {
        match self {
            Self::One(slot) => std::slice::from_ref(slot),
            Self::Other(slots) => slots,
        }
    }
}

pub(crate) struct Consumer {
    pub instance: u32,
    pub property: usize,
    pub source: PropertyValue,
    reads: Reads,
}

impl Consumer {
    pub(crate) fn updated_reads(&self, reads: &mut Vec<SlotId>) -> Option<Reads> {
        reads.sort_unstable_by_key(|s| s.0);
        reads.dedup();
        (self.reads.slots() != reads.as_slice()).then(|| Reads::new(reads))
    }
}

#[derive(Default)]
pub(crate) struct Dependencies {
    consumers: Vec<Consumer>,
    rebuild: Vec<bool>,
    by_slot: Vec<Vec<usize>>,
}

impl Dependencies {
    pub(crate) fn len(&self) -> usize {
        self.consumers.len()
    }

    pub(crate) fn clear(&mut self) {
        self.consumers.clear();
        self.rebuild.clear();
        self.by_slot.iter_mut().for_each(Vec::clear);
    }

    pub(crate) fn capacity_bytes(&self) -> usize {
        self.consumers.capacity() * size_of::<Consumer>()
            + self.by_slot.capacity() * size_of::<Vec<usize>>()
            + self
                .by_slot
                .iter()
                .map(|c| c.capacity() * size_of::<usize>())
                .sum::<usize>()
    }

    pub(crate) fn truncate(&mut self, count: usize) {
        self.consumers.truncate(count);
        for consumers in &mut self.by_slot {
            consumers.retain(|&consumer| consumer < count);
        }
    }

    pub(crate) fn follow(&mut self, to: impl Fn(u32, usize) -> Option<(u32, usize)>) {
        if self.consumers.is_empty() {
            return;
        }
        let mut prev = 0;
        let mut sorted = true;
        self.consumers.retain_mut(|consumer| {
            let to = to(consumer.instance, consumer.property);
            if let Some((instance, property)) = to {
                if property < prev {
                    sorted = false;
                }
                prev = property;
                consumer.instance = instance;
                consumer.property = property;
                true
            } else {
                false
            }
        });
        if !sorted {
            self.consumers.sort_by_key(|consumer| consumer.property);
        }
        self.by_slot.iter_mut().for_each(Vec::clear);
        for (index, consumer) in self.consumers.iter().enumerate() {
            for slot in consumer.reads.slots() {
                self.by_slot[slot.0 as usize].push(index);
            }
        }
    }

    pub(crate) fn require_rebuild(&mut self, reads: &[SlotId]) {
        for &slot in reads {
            let index = slot.0 as usize;
            if index >= self.rebuild.len() {
                self.rebuild.resize(index + 1, false);
            }
            self.rebuild[index] = true;
        }
    }

    pub(crate) fn rebuilds(&self, slot: SlotId) -> bool {
        self.rebuild.get(slot.0 as usize).copied().unwrap_or(false)
    }

    pub(crate) fn add(
        &mut self,
        instance: u32,
        property: usize,
        source: PropertyValue,
        reads: &mut Vec<SlotId>,
    ) {
        if reads.is_empty() {
            return;
        }
        reads.sort_unstable_by_key(|s| s.0);
        reads.dedup();
        self.insert(instance, property, source, reads);
    }

    fn insert(&mut self, instance: u32, property: usize, source: PropertyValue, reads: &[SlotId]) {
        let index = self.consumers.len();
        for &slot in reads.iter() {
            let slot = slot.0 as usize;
            if self.by_slot.len() <= slot {
                self.by_slot.resize_with(slot + 1, Vec::new);
            }
            self.by_slot[slot].push(index);
        }
        self.consumers.push(Consumer {
            instance,
            property,
            source,
            reads: Reads::new(reads),
        });
    }

    pub(crate) fn copy(
        &mut self,
        old: &Self,
        instances: &Range<u32>,
        place: impl Fn(u32, usize) -> (u32, usize),
    ) {
        let from = old.consumers.partition_point(|c| c.instance < instances.start);
        for consumer in old.consumers[from..].iter().take_while(|c| c.instance < instances.end) {
            let (instance, property) = place(consumer.instance, consumer.property);
            self.insert(instance, property, consumer.source, consumer.reads.slots());
        }
    }

    pub(crate) fn affected_by(&self, slots: &[SlotId]) -> Cow<'_, [usize]> {
        let affected = |slot: &SlotId| {
            self.by_slot
                .get(slot.0 as usize)
                .map(Vec::as_slice)
                .unwrap_or_default()
        };
        if let [slot] = slots {
            return affected(slot).into();
        }
        let mut consumers: Vec<_> = slots.iter().flat_map(affected).copied().collect();
        consumers.sort_unstable();
        consumers.dedup();
        consumers.into()
    }
    pub(crate) fn consumer(&self, id: usize) -> &Consumer {
        &self.consumers[id]
    }
    pub(crate) fn replace(&mut self, id: usize, updated: Reads) {
        let old = self.consumers[id].reads.slots();
        let reads = updated.slots();
        for s in old.iter().filter(|s| !reads.contains(s)) {
            self.by_slot[s.0 as usize].retain(|&c| c != id);
        }
        for s in reads.iter().filter(|s| !old.contains(s)) {
            let s = s.0 as usize;
            if self.by_slot.len() <= s {
                self.by_slot.resize_with(s + 1, Vec::new);
            }
            self.by_slot[s].push(id);
        }
        self.consumers[id].reads = updated;
    }
}
