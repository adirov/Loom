use super::stage::KeyHasher;
use gpui::{BgraImage, ImageFrame, RenderImage};
use std::{collections::HashMap, hash::BuildHasherDefault, sync::Arc, time::Duration};

pub(super) fn mix_word(hash: u64, word: u64) -> u64 {
    (hash.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95)
}

pub(super) fn bgra_height(width: u32, bgra: &[u8], max_bytes: usize) -> Option<u32> {
    let row = (width as usize).checked_mul(4)?;
    if row == 0 || bgra.is_empty() || bgra.len() > max_bytes || !bgra.len().is_multiple_of(row) {
        return None;
    }
    u32::try_from(bgra.len() / row).ok()
}

fn render_image(image: BgraImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::from_frames([ImageFrame { image, delay: Duration::ZERO }]))
}

pub(super) fn premultiplied(width: u32, height: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
    BgraImage::keep_premultiplied(width, height, bgra).ok().map(render_image)
}

pub(super) fn straight(width: u32, height: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
    BgraImage::from_bgra(width, height, bgra).ok().map(render_image)
}

pub(super) fn sweep_vec<T>(items: &mut Vec<T>, mut used: impl FnMut(&mut T) -> bool, mut retire: impl FnMut(T)) {
    let mut keep = 0;
    for index in 0..items.len() {
        if used(&mut items[index]) {
            if keep != index {
                items.swap(keep, index);
            }
            keep += 1;
        }
    }
    items.drain(keep..).for_each(&mut retire);
}

struct BucketEntry<T> {
    hash: u64,
    next: Option<usize>,
    value: T,
    painted: bool,
}

pub(super) struct FrameBuckets<T> {
    entries: Vec<BucketEntry<T>>,
    index: HashMap<u64, usize, BuildHasherDefault<KeyHasher>>,
}

impl<T> Default for FrameBuckets<T> {
    fn default() -> Self {
        Self { entries: Vec::new(), index: HashMap::default() }
    }
}

impl<T> FrameBuckets<T> {
    pub(super) fn find_mut(&mut self, hash: u64, mut matches: impl FnMut(&T) -> bool) -> Option<(&mut T, &mut bool)> {
        let mut cursor = self.index.get(&hash).copied();
        while let Some(slot) = cursor {
            if matches(&self.entries[slot].value) {
                let entry = &mut self.entries[slot];
                return Some((&mut entry.value, &mut entry.painted));
            }
            cursor = self.entries[slot].next;
        }
        None
    }

    pub(super) fn insert(&mut self, hash: u64, value: T) {
        let slot = self.entries.len();
        let next = self.index.insert(hash, slot);
        self.entries.push(BucketEntry { hash, next, value, painted: true });
    }

    pub(super) fn keep(&mut self, is_kept: impl Fn(&T) -> bool) {
        self.entries.iter_mut().for_each(|entry| entry.painted |= is_kept(&entry.value));
    }

    pub(super) fn sweep(&mut self, mut retire: impl FnMut(T)) {
        let count = self.entries.len();
        let mut i = 0;
        while i < self.entries.len() {
            if self.entries[i].painted {
                self.entries[i].painted = false;
                i += 1;
            } else {
                retire(self.entries.swap_remove(i).value);
            }
        }
        if self.entries.len() == count {
            return;
        }
        self.index.clear();
        for (slot, entry) in self.entries.iter_mut().enumerate() {
            entry.next = self.index.insert(entry.hash, slot);
        }
    }

    pub(super) fn any_painted(&self, predicate: impl Fn(&T) -> bool) -> bool {
        self.entries.iter().any(|entry| entry.painted && predicate(&entry.value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl<T> FrameBuckets<T> {
        pub(in crate::desktop) fn len(&self) -> usize {
            self.entries.len()
        }

        pub(in crate::desktop) fn bucket_len(&self, hash: u64) -> usize {
            let mut count = 0;
            let mut cursor = self.index.get(&hash).copied();
            while let Some(slot) = cursor {
                count += 1;
                cursor = self.entries[slot].next;
            }
            count
        }

        pub(in crate::desktop) fn insert_unpainted(&mut self, hash: u64, value: T) {
            let slot = self.entries.len();
            let next = self.index.insert(hash, slot);
            self.entries.push(BucketEntry { hash, next, value, painted: false });
        }

        pub(in crate::desktop) fn first(&self) -> Option<&T> {
            self.entries.first().map(|entry| &entry.value)
        }
    }

    #[test]
    fn bgra_height_checks_alignment_and_bounds() {
        assert_eq!(bgra_height(0, &[0; 4], 64), None);
        assert_eq!(bgra_height(1, &[], 64), None);
        assert_eq!(bgra_height(2, &[0; 12], 64), None);
        assert_eq!(bgra_height(2, &[0; 16], 15), None);
        assert_eq!(bgra_height(2, &[0; 16], 16), Some(2));
        assert_eq!(bgra_height(1, &[0; 4], 4), Some(1));
        assert_eq!(bgra_height(u32::MAX, &[0; 4], usize::MAX), None);
    }

    #[test]
    fn mix_word_distinguishes_inputs_and_order() {
        let a = mix_word(mix_word(1, 2), 3);
        let b = mix_word(mix_word(1, 3), 2);
        let c = mix_word(mix_word(1, 2), 4);
        assert_ne!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn premultiplied_and_straight_wrap_bgra_images() {
        let premul = premultiplied(1, 1, vec![0, 0, 128, 128]).unwrap();
        assert!(premul.is_premultiplied(0));
        assert_eq!(premul.as_bytes(0).unwrap(), &[0, 0, 128, 128]);
        let plain = straight(1, 1, vec![10, 20, 30, 128]).unwrap();
        assert!(!plain.is_premultiplied(0));
        assert_eq!(plain.as_bytes(0).unwrap(), &[10, 20, 30, 128]);
        assert!(premultiplied(2, 1, vec![0; 4]).is_none());
        assert!(straight(2, 1, vec![0; 4]).is_none());
    }

    #[test]
    fn sweep_vec_keeps_order_and_capacity_while_retiring_unused() {
        let mut items = vec![(1, true), (2, false), (3, true), (4, false), (5, true)];
        let (ptr, cap) = (items.as_ptr(), items.capacity());
        let mut dropped = Vec::new();
        sweep_vec(&mut items, |(_, used)| std::mem::take(used), |(id, _)| dropped.push(id));
        assert_eq!(items.as_ptr(), ptr);
        assert_eq!(items.capacity(), cap);
        assert_eq!(items, vec![(1, false), (3, false), (5, false)]);
        dropped.sort();
        assert_eq!(dropped, vec![2, 4]);
    }

    #[test]
    fn frame_buckets_keep_the_same_chains_until_an_entry_retires() {
        let mut buckets = FrameBuckets::default();
        buckets.insert(7, "a");
        buckets.insert(7, "b");
        buckets.insert(9, "c");
        let index = buckets.index.clone();
        let next: Vec<_> = buckets.entries.iter().map(|entry| entry.next).collect();
        for _ in 0..4 {
            buckets.sweep(|_| panic!("all entries were painted"));
            assert_eq!(buckets.index, index);
            assert_eq!(buckets.entries.iter().map(|entry| entry.next).collect::<Vec<_>>(), next);
            for (hash, name) in [(7, "a"), (7, "b"), (9, "c")] {
                let (found, painted) = buckets.find_mut(hash, |&value| value == name).unwrap();
                assert_eq!(*found, name);
                assert!(!*painted);
                *painted = true;
            }
        }
        buckets.sweep(|_| panic!("all entries were painted"));
        *buckets.find_mut(7, |&value| value == "b").unwrap().1 = true;
        *buckets.find_mut(9, |&value| value == "c").unwrap().1 = true;
        let mut retired = Vec::new();
        buckets.sweep(|value| retired.push(value));
        assert_eq!(retired, ["a"]);
        assert!(buckets.find_mut(7, |&value| value == "a").is_none());
        assert!(buckets.find_mut(7, |&value| value == "b").is_some());
        assert!(buckets.find_mut(9, |&value| value == "c").is_some());
    }

    #[test]
    fn frame_buckets_handle_hash_collisions_and_sweep_reindexing() {
        let mut buckets = FrameBuckets::default();
        buckets.insert(7, "a");
        buckets.insert_unpainted(7, "b");
        buckets.insert(7, "c");
        buckets.insert(9, "d");
        assert_eq!(buckets.len(), 4);
        assert_eq!(buckets.bucket_len(7), 3);
        assert!(buckets.any_painted(|&v| v == "a"));
        assert!(!buckets.any_painted(|&v| v == "b"));

        let mut retired = Vec::new();
        buckets.sweep(|v| retired.push(v));
        assert_eq!(retired, vec!["b"]);
        assert_eq!(buckets.len(), 3);
        assert_eq!(buckets.bucket_len(7), 2);
        assert!(!buckets.any_painted(|&v| v == "a"));

        let (found, painted) = buckets.find_mut(7, |&v| v == "a").unwrap();
        assert_eq!(*found, "a");
        assert!(!*painted);
        *painted = true;
        assert!(buckets.find_mut(7, |&v| v == "b").is_none());
        assert!(buckets.find_mut(7, |&v| v == "c").is_some());

        retired.clear();
        buckets.sweep(|v| retired.push(v));
        retired.sort();
        assert_eq!(retired, vec!["c", "d"]);
        assert_eq!(buckets.len(), 1);
        assert_eq!(buckets.bucket_len(7), 1);
        assert_eq!(buckets.first(), Some(&"a"));

        retired.clear();
        buckets.sweep(|v| retired.push(v));
        assert_eq!(retired, vec!["a"]);
        assert_eq!(buckets.len(), 0);
        assert_eq!(buckets.bucket_len(7), 0);
    }
}
