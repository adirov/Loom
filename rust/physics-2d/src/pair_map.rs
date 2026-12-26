use crate::admission::MAX_CONTACTS;

const EMPTY: u64 = u64::MAX;

#[inline]
pub fn pair_key(a: i32, b: i32) -> u64 {
    ((a.min(b) as u32 as u64) << 32) | a.max(b) as u32 as u64
}

#[inline]
fn hash(key: u64) -> usize {
    let x = key.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (x ^ (x >> 29)) as usize
}

#[derive(Clone, Debug)]
pub struct PairMap {
    keys: Vec<u64>,
    values: Vec<i32>,
    count: isize,
    occupied: usize,
}

impl Default for PairMap {
    fn default() -> Self {
        Self::with_capacity(256)
    }
}

impl PairMap {
    pub fn with_capacity(capacity: usize) -> Self {
        let capacity = if capacity > MAX_CONTACTS { 8 } else { capacity.max(8) };
        Self::table((2 * capacity).next_power_of_two())
    }

    fn table(size: usize) -> Self {
        Self { keys: vec![EMPTY; size], values: vec![-1; size], count: 0, occupied: 0 }
    }

    pub fn bytes(&self) -> usize {
        self.keys.len() * 12
    }

    #[inline]
    fn slot(&self, key: u64) -> usize {
        let mask = self.keys.len() - 1;
        let mut i = hash(key) & mask;
        while self.keys[i] != key && self.keys[i] != EMPTY {
            i = (i + 1) & mask;
        }
        i
    }

    #[inline]
    pub fn find(&self, key: u64) -> i32 {
        let i = self.slot(key);
        if self.keys[i] == key { self.values[i] } else { -1 }
    }

    pub fn insert(&mut self, key: u64, value: i32) {
        if self.count + 1 > (self.keys.len() / 2) as isize || self.occupied >= self.keys.len() - 1 {
            self.grow();
        }
        let i = self.slot(key);
        if self.keys[i] == EMPTY {
            self.count += 1;
            self.occupied += usize::from(key != EMPTY);
        }
        self.keys[i] = key;
        self.values[i] = value;
    }

    #[inline]
    pub fn update(&mut self, key: u64, value: i32) {
        let i = self.slot(key);
        if self.keys[i] == key {
            self.values[i] = value;
        }
    }

    pub fn remove(&mut self, key: u64) {
        let mut i = self.slot(key);
        if self.keys[i] != key {
            return;
        }
        self.count -= 1;
        self.occupied -= usize::from(key != EMPTY);
        let mask = self.keys.len() - 1;
        let mut j = (i + 1) & mask;
        while self.keys[j] != EMPTY {
            let home = hash(self.keys[j]) & mask;
            let between = if i <= j { i < home && home <= j } else { i < home || home <= j };
            if !between {
                self.keys[i] = self.keys[j];
                self.values[i] = self.values[j];
                i = j;
            }
            j = (j + 1) & mask;
        }
        self.keys[i] = EMPTY;
        self.values[i] = -1;
    }

    fn grow(&mut self) {
        let mut next = Self::table(self.keys.len() * 2);
        for (&key, &value) in self.keys.iter().zip(&self.values) {
            if key != EMPTY {
                next.insert(key, value);
            }
        }
        *self = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removal_repairs_a_wrapped_cluster() {
        let mut pairs = PairMap::with_capacity(1);
        let keys: Vec<_> = (0..).filter(|&k| hash(k) & 15 == 14).take(7).collect();
        for (i, &key) in keys.iter().enumerate() {
            pairs.insert(key, i as i32);
        }
        pairs.remove(keys[1]);
        pairs.remove(keys[3]);
        pairs.update(keys[4], 42);
        pairs.update(keys[3], 43);
        let actual: Vec<_> = keys.iter().map(|&k| pairs.find(k)).collect();
        assert_eq!(actual, [0, -1, 2, -1, 42, 5, 6]);
        assert_eq!(pairs.count, 5);
    }

    #[test]
    fn empty_marker_cannot_exhaust_probe_slots() {
        let mut pairs = PairMap::with_capacity(usize::MAX);
        pairs.insert(EMPTY, 7);
        assert_eq!(pairs.find(EMPTY), 7);
        for _ in 0..100 {
            pairs.remove(EMPTY);
        }
        for key in 0..256 {
            pairs.insert(key, key as i32);
        }
        assert_eq!(pairs.find(EMPTY), -1);
        assert_eq!(pairs.find(256), -1);
        for key in 0..256 {
            assert_eq!(pairs.find(key), key as i32);
        }
    }

    #[test]
    fn growth_preserves_values_and_keys_are_symmetric() {
        let mut pairs = PairMap::with_capacity(0);
        for i in 0..1024 {
            pairs.insert(pair_key(i, 256), i);
        }
        assert_eq!(pair_key(999, 2), (2 << 32) | 999);
        for i in 0..1024 {
            assert_eq!(pairs.find(pair_key(256, i)), i);
        }
        pairs.insert(pair_key(99, 256), 7);
        assert_eq!(pairs.count, 1024);
        assert_eq!(pairs.find(pair_key(256, 99)), 7);
        assert_eq!(pairs.bytes(), 4096 * 12);
    }
}
