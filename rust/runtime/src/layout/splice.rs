use super::page::PageLayout;
use super::tree::{Kind, NIL};
use crate::session::{Kept, Rearranged, Session};
use crate::values::{Error, Result};
use std::ops::Range;

impl PageLayout {
    pub(super) fn rearranged<'s>(&self, session: &'s Session<'_>) -> Option<&'s Rearranged> {
        if self.is_all_dirty() {
            return None;
        }
        let known = session
            .rearranged_since(self.revision())
            .filter(|r| !self.has_relearned() || r.from_list_ops)?;
        (known.before as usize == self.elements.len()).then_some(known)
    }

    pub(super) fn follow(&mut self, session: &Session<'_>, news: &Rearranged) -> Result<()> {
        let instances = session.instances();
        let old_len = self.elements.len();
        let new_len = instances.len();
        self.removed.clear();
        let mut ascending = true;
        let mut prev_old_end = 0usize;
        for range in &news.order {
            let (start, end) = (range.start as usize, range.end as usize);
            if start < old_len {
                if start < prev_old_end {
                    ascending = false;
                    break;
                }
                prev_old_end = end;
            }
        }
        if ascending {
            let mut from = 0;
            for range in &news.order {
                let (start, end) = (range.start as usize, range.end as usize);
                if start < old_len {
                    self.removed.extend_from_slice(&self.elements[from..start]);
                    from = end;
                }
            }
            self.removed.extend_from_slice(&self.elements[from..old_len]);
        } else {
            let mut kept_old: Vec<(usize, usize)> = news
                .order
                .iter()
                .filter_map(|r| {
                    let (start, end) = (r.start as usize, r.end as usize);
                    (start < old_len).then_some((start, end))
                })
                .collect();
            kept_old.sort_unstable_by_key(|&(start, _)| start);
            let mut from = 0;
            for (start, end) in kept_old {
                self.removed.extend_from_slice(&self.elements[from..start]);
                from = end;
            }
            self.removed.extend_from_slice(&self.elements[from..old_len]);
        }

        let mut reclaim = if news.reused_in_fresh && !self.removed.is_empty() {
            let mut map = crate::hashing::Map::with_capacity_and_hasher(
                self.removed.len(),
                Default::default(),
            );
            for &e in &self.removed {
                let bound = &mut self.bound[e as usize];
                bound.instance = u32::MAX;
                map.insert(bound.identity, e);
            }
            Some(map)
        } else {
            None
        };

        let mut prefix_ranges = 0;
        let mut prefix_dst = 0usize;
        for range in &news.order {
            let (start, end) = (range.start as usize, range.end as usize);
            if start < old_len && start == prefix_dst {
                prefix_dst += end - start;
                prefix_ranges += 1;
            } else {
                break;
            }
        }

        let mut fresh = std::mem::take(&mut self.scratch.joined_fresh);
        fresh.clear();
        let mut splice_buf = std::mem::take(&mut self.scratch.splice_buf);
        splice_buf.clear();
        let tail = &news.order[prefix_ranges..];
        let mut can_shift_left = ascending;
        let mut scan_dst = prefix_dst;
        let mut left_ranges = 0;
        let mut saw_fresh = false;
        let mut suffix_kept_len = 0usize;
        if can_shift_left {
            for range in tail {
                let (start, end) = (range.start as usize, range.end as usize);
                let len = end - start;
                if start < old_len {
                    if !saw_fresh {
                        if start >= scan_dst {
                            left_ranges += 1;
                        } else {
                            can_shift_left = false;
                            break;
                        }
                    } else {
                        suffix_kept_len += len;
                    }
                } else {
                    saw_fresh = true;
                }
                scan_dst += len;
            }
        }

        let result = (|| -> Result<()> {
            if can_shift_left && left_ranges > 0 && suffix_kept_len * 2 <= new_len - prefix_dst {
                splice_buf.reserve(suffix_kept_len);
                for range in &tail[left_ranges..] {
                    let (start, end) = (range.start as usize, range.end as usize);
                    if start < old_len {
                        splice_buf.extend_from_slice(&self.elements[start..end]);
                    }
                }
                if new_len > self.elements.len() {
                    self.elements.resize(new_len, NIL);
                }
                let mut dst = prefix_dst;
                for range in &tail[..left_ranges] {
                    let (start, end) = (range.start as usize, range.end as usize);
                    let len = end - start;
                    if start != dst {
                        self.elements.copy_within(start..end, dst);
                        for offset in 0..len {
                            let e = self.elements[dst + offset];
                            self.bound[e as usize].instance = (dst + offset) as u32;
                        }
                    }
                    dst += len;
                }
                let mut saved_at = 0usize;
                for range in &tail[left_ranges..] {
                    let (start, end) = (range.start as usize, range.end as usize);
                    let len = end - start;
                    if start < old_len {
                        let slice = &splice_buf[saved_at..saved_at + len];
                        self.elements[dst..dst + len].copy_from_slice(slice);
                        if dst != start {
                            for (offset, &e) in slice.iter().enumerate() {
                                self.bound[e as usize].instance = (dst + offset) as u32;
                            }
                        }
                        saved_at += len;
                    } else {
                        let built = dst..dst + len;
                        let new = instances.get(built.clone()).ok_or(Error::InvalidReference)?;
                        if reclaim.is_none() {
                            self.reserve_dirty(len);
                        }
                        for (offset, instance) in new.iter().enumerate() {
                            let e = if let Some(reclaimed) =
                                reclaim.as_mut().and_then(|m| m.remove(&instance.identity))
                            {
                                self.bound[reclaimed as usize].instance = (dst + offset) as u32;
                                reclaimed
                            } else {
                                self.create_at(instance, (dst + offset) as u32)
                            };
                            self.elements[dst + offset] = e;
                        }
                        fresh.push(built);
                    }
                    dst += len;
                }
                self.elements.truncate(new_len);
            } else {
                let tail_len = new_len - prefix_dst;
                splice_buf.reserve(tail_len);
                let mut dst = prefix_dst;
                for range in tail {
                    let (start, end) = (range.start as usize, range.end as usize);
                    let len = end - start;
                    if start < old_len {
                        splice_buf.extend_from_slice(&self.elements[start..end]);
                        if dst != start {
                            for offset in 0..len {
                                let e = self.elements[start + offset];
                                self.bound[e as usize].instance = (dst + offset) as u32;
                            }
                        }
                    } else {
                        let built = dst..dst + len;
                        let new = instances.get(built.clone()).ok_or(Error::InvalidReference)?;
                        if reclaim.is_none() {
                            self.reserve_dirty(len);
                        }
                        for (offset, instance) in new.iter().enumerate() {
                            let e = if let Some(reclaimed) =
                                reclaim.as_mut().and_then(|m| m.remove(&instance.identity))
                            {
                                self.bound[reclaimed as usize].instance = (dst + offset) as u32;
                                reclaimed
                            } else {
                                self.create_at(instance, (dst + offset) as u32)
                            };
                            splice_buf.push(e);
                        }
                        fresh.push(built);
                    }
                    dst += len;
                }
                if new_len > self.elements.len() {
                    self.elements.resize(new_len, NIL);
                }
                self.elements[prefix_dst..new_len].copy_from_slice(&splice_buf);
                self.elements.truncate(new_len);
            }
            Ok(())
        })();

        self.scratch.splice_buf = splice_buf;
        if let Err(error) = result {
            self.scratch.joined_fresh = fresh;
            return Err(error);
        }

        if reclaim.is_some() {
            let bound = &self.bound;
            self.removed
                .retain(|&e| bound[e as usize].instance == u32::MAX);
        }

        if self.by_identity_synced {
            for &e in &self.removed {
                let bound = &mut self.bound[e as usize];
                bound.instance = u32::MAX;
                self.by_identity.remove(&bound.identity);
            }
        } else {
            for &e in &self.removed {
                self.bound[e as usize].instance = u32::MAX;
            }
        }
        if !news.dirty.is_empty() {
            self.mark_dirty_instances(&news.dirty);
        }
        self.scratch.joined_fresh = fresh;
        self.scratch.joined_lists.clear();
        for &id in &news.lists {
            if let Some(&e) = self.lists.iter().find(|&&e| self.bound[e as usize].identity == id) {
                self.scratch.joined_lists.push(e);
            } else if let Some(e) = self.live(id) {
                self.scratch.joined_lists.push(e);
            }
        }
        Ok(())
    }

    pub(super) fn join(
        &mut self,
        session: &Session<'_>,
        fresh: &[Range<usize>],
        lists: &[u32],
        reused_in_fresh: bool,
    ) -> Result<()> {
        let instances = session.instances();
        let known = self.lists.len();
        let mut fresh_at = 0usize;
        let mut kept_rows = std::mem::take(&mut self.scratch.join_kept);
        let mut fresh_rows = std::mem::take(&mut self.scratch.join_fresh);
        let mut removed_rows = std::mem::take(&mut self.scratch.join_removed);
        let result = (|| -> Result<()> {
            for &list in lists {
                let index = self.instance_of(list);
                while fresh_at < fresh.len() && fresh[fresh_at].start < index as usize {
                    if reused_in_fresh {
                        self.connect_rebuilt(session, fresh[fresh_at].clone())?;
                    } else {
                        self.connect_fresh(session, fresh[fresh_at].clone())?;
                    }
                    fresh_at += 1;
                }
                kept_rows.clear();
                fresh_rows.clear();
                removed_rows.clear();
                let mut sorted = true;
                let mut rows_aligned = true;
                let mut prev_inst = 0u32;
                let mut has_prev = false;
                for &child in self.layout.tree.children(list) {
                    let inst = self.bound[child as usize].instance;
                    if inst != u32::MAX && instances[inst as usize].parent == Some(index) {
                        if has_prev && inst < prev_inst {
                            sorted = false;
                        }
                        prev_inst = inst;
                        has_prev = true;
                        rows_aligned &=
                            instances[inst as usize].row_index.unwrap_or(NIL) == self.layout.tree.n(child).row;
                        kept_rows.push(child);
                    } else {
                        removed_rows.push(child);
                    }
                }
                if !sorted {
                    let bound = &self.bound;
                    kept_rows.sort_unstable_by_key(|&e| bound[e as usize].instance);
                }
                for range in &fresh[fresh_at..] {
                    if range.start <= index as usize {
                        continue;
                    }
                    if instances[range.start].parent.is_none_or(|parent| parent < index) {
                        break;
                    }
                    for at in range.clone() {
                        if instances[at].parent == Some(index) {
                            let row_e = self.elements[at];
                            if !reused_in_fresh || self.layout.tree.n(row_e).parent != list {
                                fresh_rows.push(row_e);
                            }
                        }
                    }
                }
                if !removed_rows.is_empty() || !fresh_rows.is_empty() || !sorted {
                    self.children.clear();
                    if fresh_rows.is_empty() {
                        self.children.extend_from_slice(&kept_rows);
                    } else if kept_rows.is_empty() {
                        self.children.extend_from_slice(&fresh_rows);
                    } else {
                        self.children.reserve(kept_rows.len() + fresh_rows.len());
                        let (mut k, mut f) = (0usize, 0usize);
                        while k < kept_rows.len() && f < fresh_rows.len() {
                            let ke = kept_rows[k];
                            let fe = fresh_rows[f];
                            if self.bound[ke as usize].instance <= self.bound[fe as usize].instance {
                                self.children.push(ke);
                                k += 1;
                            } else {
                                self.children.push(fe);
                                f += 1;
                            }
                        }
                        self.children.extend_from_slice(&kept_rows[k..]);
                        self.children.extend_from_slice(&fresh_rows[f..]);
                    }
                    self.part_children(list);
                    self.layout.tree.replace_list_children(list, &self.children, &fresh_rows);
                }
                if let Some((count, _)) = session.lazy_rows(self.identity(list)) {
                    self.fill_rows_incremental(
                        session,
                        index as usize,
                        count as usize,
                        rows_aligned,
                        &removed_rows,
                        &fresh_rows,
                    )?;
                }
            }
            while fresh_at < fresh.len() {
                if reused_in_fresh {
                    self.connect_rebuilt(session, fresh[fresh_at].clone())?;
                } else {
                    self.connect_fresh(session, fresh[fresh_at].clone())?;
                }
                fresh_at += 1;
            }
            if self.has_relearned() {
                for i in 0..self.lists.len() {
                    let list = self.lists[i];
                    if lists.contains(&list) {
                        continue;
                    }
                    let idx = self.bound[list as usize].instance;
                    if idx != u32::MAX
                        && let Some((count, _)) = session.lazy_rows(self.identity(list))
                    {
                        self.fill_rows_incremental(session, idx as usize, count as usize, true, &[], &[])?;
                    }
                }
            }
            Ok(())
        })();
        self.scratch.join_kept = kept_rows;
        self.scratch.join_fresh = fresh_rows;
        self.scratch.join_removed = removed_rows;
        result?;
        let bound = &self.bound;
        let lists = self.lists.len();
        if !self.removed.is_empty() {
            self.lists.retain(|&e| bound[e as usize].instance != u32::MAX);
        }
        if lists != known {
            self.lists.sort_unstable_by_key(|&e| bound[e as usize].instance);
        }
        Ok(())
    }

    fn connect_rebuilt(&mut self, session: &Session<'_>, range: Range<usize>) -> Result<()> {
        let instances = &session.instances()[range.clone()];
        let start = range.start;
        for list in [&mut self.first_child, &mut self.last_child, &mut self.next_sibling] {
            list.clear();
            list.resize(range.len(), NIL);
        }
        for (at, instance) in instances.iter().enumerate() {
            let Some(parent) = instance.parent else {
                self.root = self.elements[start + at];
                continue;
            };
            let Some(parent) = (parent as usize).checked_sub(start) else {
                continue;
            };
            match self.last_child[parent] {
                NIL => self.first_child[parent] = at as u32,
                before => self.next_sibling[before as usize] = at as u32,
            }
            self.last_child[parent] = at as u32;
        }
        for (at, instance) in instances.iter().enumerate() {
            let e = self.elements[start + at];
            let mut child = self.first_child[at];
            if child != NIL {
                self.children.clear();
                while child != NIL {
                    self.children.push(self.elements[start + child as usize]);
                    child = self.next_sibling[child as usize];
                }
                self.adopt_children(e);
            } else if !self.layout.tree.n(e).kids.is_empty() {
                self.children.clear();
                self.adopt_children(e);
            }
            if instance.kind == Kind::ForEach as u8
                && let Some((count, _)) = session.lazy_rows(instance.identity)
            {
                if !self.lists.contains(&e) {
                    self.lists.push(e);
                }
                self.fill_rows(session, start + at, count as usize)?;
            }
        }
        Ok(())
    }

    pub(super) fn connect_fresh(&mut self, session: &Session<'_>, range: Range<usize>) -> Result<()> {
        let instances = &session.instances()[range.clone()];
        let start = range.start;
        for list in [&mut self.first_child, &mut self.last_child, &mut self.next_sibling] {
            list.clear();
            list.resize(range.len(), NIL);
        }
        for (at, instance) in instances.iter().enumerate() {
            let Some(parent) = instance.parent else {
                self.root = self.elements[start + at];
                continue;
            };
            let Some(parent) = (parent as usize).checked_sub(start) else {
                continue;
            };
            match self.last_child[parent] {
                NIL => self.first_child[parent] = at as u32,
                before => self.next_sibling[before as usize] = at as u32,
            }
            self.last_child[parent] = at as u32;
        }
        let mut shaped = false;
        for (at, instance) in instances.iter().enumerate() {
            let mut child = self.first_child[at];
            if child != NIL {
                self.children.clear();
                while child != NIL {
                    self.children.push(self.elements[start + child as usize]);
                    child = self.next_sibling[child as usize];
                }
                self.layout.tree.attach_fresh_children(self.elements[start + at], &self.children);
                shaped = true;
            }
            if instance.kind == Kind::ForEach as u8
                && let Some((count, _)) = session.lazy_rows(instance.identity)
            {
                self.lists.push(self.elements[start + at]);
                self.fill_rows(session, start + at, count as usize)?;
            }
        }
        if shaped {
            self.layout.tree.reshape();
        }
        Ok(())
    }

    pub(super) fn connect(&mut self, session: &Session<'_>, kept: &[Kept]) -> Result<()> {
        let instances = session.instances();
        for list in [&mut self.first_child, &mut self.last_child, &mut self.next_sibling] {
            list.clear();
            list.resize(instances.len(), NIL);
        }
        let whole = || kept.iter().filter(|rows| !rows.lists).peekable();
        let (mut at, mut rows) = (0, whole());
        while let Some(instance) = instances.get(at) {
            if let Some(rows) = rows.next_if(|rows| rows.start == at) {
                at += rows.count;
                continue;
            }
            match instance.parent.map(|parent| parent as usize) {
                None => self.root = self.elements[at],
                Some(parent) => {
                    match self.last_child[parent] {
                        NIL => self.first_child[parent] = at as u32,
                        before => self.next_sibling[before as usize] = at as u32,
                    }
                    self.last_child[parent] = at as u32;
                }
            }
            at += 1;
        }
        let (mut at, mut rows) = (0, whole());
        while let Some(instance) = instances.get(at) {
            let index = at;
            at += 1;
            if let Some(rows) = rows.next_if(|rows| rows.start == at) {
                at += rows.count;
                continue;
            }
            let e = self.elements[index];
            let mut child = self.first_child[index];
            if child != NIL {
                self.children.clear();
                while child != NIL {
                    self.children.push(self.elements[child as usize]);
                    child = self.next_sibling[child as usize];
                }
                self.adopt_children(e);
            } else if !self.layout.tree.n(e).kids.is_empty() {
                self.children.clear();
                self.adopt_children(e);
            }
            if instance.kind == Kind::ForEach as u8
                && let Some((count, _)) = session.lazy_rows(instance.identity)
            {
                self.lists.push(e);
                self.fill_rows(session, index, count as usize)?;
            }
        }
        Ok(())
    }
}
