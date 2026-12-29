pub(crate) fn patch_limit(old: usize, new: usize) -> usize {
    let limit = (new.saturating_sub(1) / 2).min(12);
    if old > new || new - old > limit { 0 } else { limit }
}

pub(crate) fn subsequence(values: &[isize], output: &mut [isize]) -> bool {
    let Some((count, result)) = output.split_first_mut() else {
        return false;
    };
    if result.len() < values.len() {
        return false;
    }
    let Some(split) = values.windows(2).position(|w| w[0] >= w[1]) else {
        *count = values.len() as isize;
        return true;
    };
    let (skipped, kept) = if split == 0 || values[split - 1] < values[split + 1] {
        (split, split + 1)
    } else {
        (split + 1, split)
    };
    if values[split + 2..]
        .iter()
        .try_fold(values[kept], |prev, &v| (prev < v).then_some(v))
        .is_some()
    {
        *count = values.len() as isize - 1;
        result[..skipped].copy_from_slice(&values[..skipped]);
        result[skipped..values.len() - 1].copy_from_slice(&values[skipped + 1..]);
        return true;
    }
    let mut previous = vec![0; values.len()];
    let mut tails = Vec::<usize>::with_capacity(values.len());
    for (at, &value) in values.iter().enumerate() {
        let len = tails.len();
        let pos = if len == 0 || values[tails[len - 1]] < value {
            len
        } else {
            tails.partition_point(|&i| values[i] < value)
        };
        if pos > 0 {
            previous[at] = tails[pos - 1];
        }
        if pos == len {
            tails.push(at);
        } else {
            tails[pos] = at;
        }
    }
    *count = tails.len() as isize;
    if let Some(&last) = tails.last() {
        let mut at = last;
        for value in result[..tails.len()].iter_mut().rev() {
            *value = values[at];
            at = previous[at];
        }
    }
    true
}

#[derive(Clone, Copy, Default)]
struct Change {
    pending: isize,
    shift: isize,
}

fn prefix(tree: &[Change], mut end: usize) -> Change {
    let mut total = Change::default();
    while end > 0 {
        total.pending += tree[end].pending;
        total.shift += tree[end].shift;
        end &= end - 1;
    }
    total
}

fn adjust(tree: &mut [Change], position: usize, pending: isize, shift: isize) {
    let mut index = position + 1;
    while index < tree.len() {
        tree[index].pending += pending;
        tree[index].shift += shift;
        index += index & index.wrapping_neg();
    }
}

pub(crate) fn placements(removed: &[isize], inserts: &[isize], output: &mut [isize]) -> bool {
    if inserts.len() % 2 != 0 || output.len() != removed.len() + inserts.len() {
        return false;
    }
    let (deletes, moves) = output.split_at_mut(removed.len());
    deletes.copy_from_slice(removed);
    moves.copy_from_slice(inserts);
    if inserts.is_empty() || removed.is_empty() {
        for pair in moves.chunks_exact_mut(2) {
            pair[1] = -1;
        }
        return true;
    }
    for pair in moves.chunks_exact_mut(2) {
        let old = pair[1];
        if old >= 0
            && let Ok(i) = removed.binary_search(&old)
            && deletes[i] >= 0
        {
            deletes[i] = -1;
        } else {
            pair[1] = -1;
        }
    }
    let moved: Vec<_> = removed
        .iter()
        .zip(deletes)
        .filter_map(|(&old, deleted)| (*deleted < 0).then_some(old))
        .collect();
    if moved.is_empty() {
        return true;
    }
    let mut tree: Vec<_> = (0..=moved.len())
        .map(|i| Change {
            pending: (i & i.wrapping_neg()) as isize,
            shift: 0,
        })
        .collect();
    for (placed, pair) in moves.chunks_exact_mut(2).enumerate() {
        let new = pair[0];
        let old = pair[1];
        if old >= 0 {
            let Ok(i) = moved.binary_search(&old) else {
                return false;
            };
            let excluded = removed.partition_point(|&r| r < old);
            let offset = i as isize - excluded as isize + prefix(&tree, i + 1).shift;
            let Some(from) = old.checked_add(offset) else {
                return false;
            };
            pair[1] = from;
            adjust(&mut tree, i, -1, 0);
            adjust(&mut tree, i + 1, 0, -1);
        }
        let Some(rank) = new.checked_sub(placed as isize + 1) else {
            return false;
        };
        let mut lo = 0;
        let mut hi = removed.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if removed[mid].saturating_sub(mid as isize) <= rank {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        let predecessor = rank.saturating_add(lo as isize);
        let cutoff = moved.partition_point(|&old| old <= predecessor);
        let Some(to) = new.checked_add(prefix(&tree, cutoff).pending) else {
            return false;
        };
        pair[0] = to;
        adjust(&mut tree, cutoff, 0, 1);
    }
    true
}

#[test]
fn patch_limits_preserve_whole_record_updates() {
    for count in 0..128 {
        for changed in 1..=count {
            let sparse = changed <= 12 && changed * 2 < count;
            assert_eq!(changed <= patch_limit(count, count), sparse);
            assert_eq!(changed <= patch_limit(count - changed, count), sparse);
        }
        assert_eq!(patch_limit(count + 1, count), 0);
    }
}

const SHARED_FIELDS: usize = 64;
const SMALL_FIELDS: usize = 12;
const ORDERS: usize = 16;
const WAYS: usize = 16;

#[repr(C)]
#[derive(Default)]
pub(crate) struct ShapePolicy {
    linear: usize,
    shared: usize,
    orders: usize,
    slots: usize,
}

pub(crate) fn shape_policy() -> ShapePolicy {
    ShapePolicy { linear: SMALL_FIELDS, shared: SHARED_FIELDS, orders: ORDERS, slots: WAYS * 2 }
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct ShapePlan {
    next: u32,
    slot: u8,
    shared: bool,
    remember: bool,
}

#[inline]
pub(crate) fn recent_slot(count: usize) -> usize {
    (count % WAYS) + usize::from(count > SHARED_FIELDS) * WAYS
}

pub(crate) fn shape_plan(count: usize, size: usize, next: u32) -> ShapePlan {
    let shared = count <= SHARED_FIELDS;
    ShapePlan {
        next: next.wrapping_add(1).max(2),
        slot: recent_slot(count) as u8,
        shared,
        remember: shared && size < 1 << 14,
    }
}

pub(crate) fn pair_slot(occupied: usize, id: u32) -> usize {
    if occupied < ORDERS { occupied } else { id as usize % ORDERS }
}

#[test]
fn recent_shapes_are_separate_from_persistent_small_shapes() {
    let small = shape_plan(64, 16383, u32::MAX);
    assert!(small.shared && small.remember);
    assert_eq!(small.next, 2);
    let full = shape_plan(64, 16384, 100);
    assert!(full.shared && !full.remember);
    assert_eq!(full.next, 101);
    let large = shape_plan(80, 0, 2);
    assert!(!large.shared && !large.remember);
    assert_ne!(large.slot, small.slot);
    assert_eq!(pair_slot(15, 19), 15);
    assert_eq!(pair_slot(16, 19), 3);
}
