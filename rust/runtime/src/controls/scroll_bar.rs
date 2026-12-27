use super::{
    Point,
    batch::Scene,
    hit::HitWalk,
    scroll::{ScrollPosition, Scroller},
    swift_max,
    widgets::Kind,
};

impl Scene<'_> {
    pub(super) fn scroller(&self, instance: u32) -> Option<(ScrollPosition, Scroller)> {
        let t = self.targets.get(instance as usize)?;
        let s = t.scroll.filter(|s| !s.horizontal)?;
        let [top, bottom] = t.scroller_insets.map(|inset| swift_max(0., inset));
        let bar = Scroller {
            start: top,
            track: s.viewport - top - bottom,
            visible: s.viewport,
            content: s.viewport + s.furthest,
        };
        (!t.hides_indicators && !t.control.busy && bar.track > 0. && bar.needed())
            .then_some((s, bar))
    }

    pub(super) fn bar_at(
        &self,
        walk: &mut HitWalk,
        point: Point,
    ) -> Option<(u32, f64, ScrollPosition, Scroller)> {
        let mut front = None;
        let hit = walk.first(&self.tree, self.root, point, |hit| {
            let Some(t) = self.targets.get(hit.instance as usize) else {
                return false;
            };
            let scrolls = t.scroll.is_some_and(|s| !s.horizontal && s.furthest > 0.);
            if scrolls
                || t.covers
                || t.swallows_scroll
                || t.on_drag.is_some()
                || if t.control.kind == Kind::Field {
                    !t.control.disabled
                } else {
                    t.control.interactive()
                }
            {
                front.get_or_insert(hit.instance);
            }
            scrolls
        })?;
        let (s, bar) = self.scroller(hit.instance)?;
        let mut above = front.filter(|&id| !self.targets[id as usize].control.busy)?;
        while above != hit.instance {
            above = self.tree.nodes[above as usize]
                .parent
                .filter(|p| *p < above)?;
        }
        let edge = self.tree.nodes[hit.instance as usize].frame.width - Scroller::REACH;
        (hit.point.x >= edge && hit.point.y >= bar.start && hit.point.y < bar.start + bar.track)
            .then_some((hit.instance, hit.point.y, s, bar))
    }
}
