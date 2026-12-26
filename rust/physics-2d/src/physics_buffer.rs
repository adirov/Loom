use std::mem::size_of;

use crate::admission::MAX_GEOMETRY_ROWS;

#[derive(Clone, Debug)]
pub struct PhysicsBuffer<T> {
    items: Vec<T>,
}

impl<T> Default for PhysicsBuffer<T> {
    fn default() -> Self {
        Self::with_capacity(16)
    }
}

impl<T> PhysicsBuffer<T> {
    pub fn with_capacity(capacity: usize) -> Self {
        let mut items = Vec::new();
        let capacity = if capacity > MAX_GEOMETRY_ROWS { 4 } else { capacity.max(4) };
        let _ = items.try_reserve_exact(capacity);
        Self { items }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.items.capacity() * size_of::<T>()
    }

    pub fn as_slice(&self) -> &[T] {
        &self.items
    }

    pub fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.items
    }

    pub fn get(&self, id: i32) -> Option<&T> {
        self.items.get(id as usize)
    }

    pub fn get_mut(&mut self, id: i32) -> Option<&mut T> {
        self.items.get_mut(id as usize)
    }

    #[inline]
    pub fn push(&mut self, item: T) {
        self.items.push(item);
    }

    pub fn reserve(&mut self, capacity: usize) -> bool {
        if capacity > MAX_GEOMETRY_ROWS {
            return false;
        }
        let current = self.items.capacity();
        if capacity <= current {
            return true;
        }
        let target = capacity.max(current * 2);
        self.items.try_reserve_exact(target - self.items.len()).is_ok()
    }

    pub fn resize(&mut self, len: usize, fill: T) -> bool
    where
        T: Clone,
    {
        if !self.reserve(len) {
            return false;
        }
        self.items.resize(len, fill);
        true
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn pop(&mut self) -> Option<T> {
        self.items.pop()
    }

    pub fn swap_remove(&mut self, index: usize) -> Option<T> {
        (index < self.items.len()).then(|| self.items.swap_remove(index))
    }
}

impl PhysicsBuffer<i32> {
    pub fn list(&mut self, count: usize, mut holds: impl FnMut(usize) -> bool) {
        self.clear();
        if count <= MAX_GEOMETRY_ROWS {
            for i in 0..count {
                if holds(i) {
                    self.push(i as i32);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_sizes_leave_retained_storage_usable() {
        let mut buffer = PhysicsBuffer::with_capacity(usize::MAX);
        assert!(!buffer.reserve(usize::MAX));
        assert!(!buffer.resize(i32::MAX as usize, 1));
        buffer.list(usize::MAX, |_| true);
        assert!(buffer.is_empty());
        buffer.push(42);
        assert_eq!(buffer.get(i32::MIN), None);
        assert_eq!(buffer.get(i32::MAX), None);
        assert_eq!(buffer.swap_remove(usize::MAX), None);
        assert_eq!(buffer.get(0), Some(&42));
    }

    #[test]
    fn resize_and_slot_reuse() {
        let mut buffer = PhysicsBuffer::with_capacity(1);
        assert_eq!(buffer.bytes(), 16);
        buffer.list(9, |i| i % 2 == 0);
        assert_eq!(buffer.bytes(), 32);
        assert_eq!(buffer.swap_remove(1), Some(2));
        assert_eq!(buffer.as_slice(), &[0, 8, 4, 6]);
        assert_eq!(buffer.pop(), Some(6));
        assert!(buffer.resize(6, -1));
        assert_eq!(buffer.as_slice(), &[0, 8, 4, -1, -1, -1]);
        assert!(!buffer.resize(usize::MAX, 0));
        assert_eq!(buffer.get(-1), None);
        assert_eq!(buffer.swap_remove(6), None);
        buffer.clear();
        assert_eq!(buffer.pop(), None);
        assert_eq!(buffer.bytes(), 32);
    }
}
