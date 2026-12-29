use super::{Arc, Departure, Host, NIL, PageLayout, Source};

#[derive(Clone, Copy)]
struct Known {
    round: u32,
    host: u32,
    owner: u32,
    source: u32,
    stirred: u32,
}

const UNKNOWN: Known = Known { round: 0, host: NIL, owner: NIL, source: NIL, stirred: 0 };

#[derive(Default)]
pub(super) struct Memory {
    key: Option<[u64; 4]>,
    known: Vec<Known>,
    round: u32,
    stirs: u32,
    pub former: Vec<Source>,
    #[cfg(test)]
    pub forgets: bool,
    #[cfg(test)]
    pub reused: usize,
}

impl Memory {
    pub(super) fn reset(&mut self) {
        self.former.clear();
        self.key = None;
    }

    pub(super) fn ensure(&mut self, len: usize) {
        if self.known.len() < len {
            self.known.resize(len, UNKNOWN);
        }
    }

    pub(super) fn begin(&mut self, page: &PageLayout, sources: &mut Vec<Source>) -> bool {
        let [serial, revision, worn, ..] = page.stamp();
        let key = Some([serial, revision, worn, page.structural_animation.to_bits()]);
        let same = self.key == key;
        #[cfg(test)]
        let same = same && !self.forgets;
        self.former.clear();
        std::mem::swap(&mut self.former, sources);
        if same {
            return false;
        }
        self.key = key;
        if self.round == u32::MAX {
            self.round = 0;
            self.known.clear();
        }
        self.round += 1;
        true
    }

    pub(super) fn source(&self, e: u32) -> usize {
        self.known.get(e as usize).map_or(usize::MAX, |known| known.source as usize)
    }

    pub(super) fn stir(&mut self, page: &PageLayout) {
        if self.stirs >= u32::MAX - 2 {
            self.stirs = 0;
            for known in &mut self.known {
                known.stirred = 0;
            }
        }
        self.stirs += 2;
        let own = self.stirs | 1;
        let tree = &page.layout.tree;
        for mut e in page.movers.gliding() {
            if let Some(known) = self.known.get_mut(e as usize) {
                let was = known.stirred & !1 == self.stirs;
                known.stirred = own;
                if was {
                    continue;
                }
            }
            e = tree.n(e).parent;
            while e != NIL && let Some(known) = self.known.get_mut(e as usize) && known.stirred & !1 != self.stirs {
                known.stirred = self.stirs;
                e = tree.n(e).parent;
            }
        }
    }

    #[inline(always)]
    pub(super) fn is_stirred(&self, e: u32) -> bool {
        self.known.get(e as usize).is_some_and(|known| known.stirred & !1 == self.stirs)
    }

    #[inline(always)]
    pub(super) fn is_gliding(&self, e: u32) -> bool {
        self.known.get(e as usize).is_some_and(|known| known.stirred == (self.stirs | 1))
    }

    #[inline(always)]
    pub(super) fn owner(&mut self, page: &PageLayout, e: u32, host: Host) -> Option<u32> {
        let stop = host.map_or(NIL, |(host, _)| host);
        let tree = &page.layout.tree;
        let mut at = e;
        let owner = loop {
            if at == NIL || at == stop {
                break NIL;
            }
            let known = &self.known[at as usize];
            if known.round == self.round && known.host == stop {
                break known.owner;
            }
            if page.owns_exit(at) {
                self.known[at as usize] = Known { round: self.round, host: stop, owner: at, ..self.known[at as usize] };
                break at;
            }
            at = tree.n(at).parent;
        };
        let mut from = e;
        while from != at {
            self.known[from as usize] = Known { round: self.round, host: stop, owner, ..self.known[from as usize] };
            from = tree.n(from).parent;
        }
        let owner = (owner != NIL).then_some(owner);
        debug_assert_eq!(owner, page.exit_owner(e, host));
        owner
    }

    pub(super) fn departure(&mut self, page: &PageLayout, e: u32, instance: usize, next: usize) -> Option<Arc<Departure>> {
        let source = std::mem::replace(&mut self.known[e as usize].source, next as u32);
        let old = self.former.get(source as usize).filter(|old| old.departure.stays(page, e));
        #[cfg(test)]
        let old = old.filter(|_| !self.forgets);
        #[cfg(test)]
        {
            self.reused += usize::from(old.is_some());
        }
        old.map(|old| old.departure.clone()).or_else(|| page.departure(instance, instance, 0.).map(Arc::new)).or_else(|| page.move_departure(e).map(Arc::new))
    }
}

#[cfg(test)]
#[path = "memory_tests.rs"]
mod tests;
