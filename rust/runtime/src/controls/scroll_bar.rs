use super::{
    Point,
    batch::{Scene, Target},
    hit::{Hit, HitWalk},
    scroll::{ScrollPosition, Scroller},
};
use crate::identity::InstanceId;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Bars {
    pub shown: Option<InstanceId>,
    pub scrolled: Option<(InstanceId, f64)>,
}

impl Bars {
    pub fn show(&mut self, next: Option<InstanceId>, time: f64) {
        if self.shown != next {
            self.scrolled = self.shown.map(|old| (old, time)).or(self.scrolled);
            self.shown = next;
        }
    }
}

#[derive(Default)]
pub(super) struct BarHits {
    scroller: Option<Hit>,
    front: Option<u32>,
}

impl BarHits {
    pub(super) fn take(&mut self, targets: &[Target], hit: Hit) -> bool {
        if self.scroller.is_none()
            && let Some(t) = targets.get(hit.instance as usize)
        {
            let scrolls = t.tokens.or(t.scroll).is_some_and(|s| !s.horizontal && s.furthest > 0.);
            if scrolls || t.covers || t.swallows_scroll || t.on_drag.is_some() || t.takes_press() {
                self.front.get_or_insert(hit.instance);
            }
            self.scroller = scrolls.then_some(hit);
        }
        self.scroller.is_some()
    }
}

impl Scene<'_> {
    pub(super) fn above(&self, instance: u32) -> impl Iterator<Item = u32> {
        std::iter::successors(Some(instance), |&at| self.tree.nodes[at as usize].parent.filter(|p| *p < at))
    }

    pub(super) fn scroller(&self, instance: u32) -> Option<(ScrollPosition, Scroller)> {
        let t = self.targets.get(instance as usize)?;
        let s = t.tokens.or(t.scroll)?;
        let margin = if t.tokens.is_some() { Scroller::TOKENS_MARGIN } else { 0. };
        let bar = Scroller::over(&s, t.scroller_insets, margin)?;
        (!t.hides_indicators && !t.control.busy).then_some((s, bar))
    }

    pub(crate) fn bar_at(
        &self,
        walk: &mut HitWalk,
        point: Point,
    ) -> Option<(u32, f64, ScrollPosition, Scroller)> {
        let mut hits = BarHits::default();
        walk.first(&self.tree, self.root, point, |hit| hits.take(self.targets, hit));
        self.bar(&hits)
    }

    pub(super) fn bar(&self, hits: &BarHits) -> Option<(u32, f64, ScrollPosition, Scroller)> {
        let hit = hits.scroller?;
        let (s, bar) = self.scroller(hit.instance)?;
        let mut above = hits.front.filter(|&id| !self.targets[id as usize].control.busy)?;
        while above != hit.instance {
            above = self.tree.nodes[above as usize]
                .parent
                .filter(|p| *p < above)?;
        }
        let edge = self.tree.nodes[hit.instance as usize].frame.width - Scroller::REACH.max(self.targets[hit.instance as usize].scroller_reach);
        (hit.point.x >= edge && hit.point.y >= bar.start && hit.point.y < bar.start + bar.track)
            .then_some((hit.instance, hit.point.y, s, bar))
    }
}
