use crate::{Rect, rect_ops};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Update {
    pub enabled: bool,
    pub recycle: bool,
    pub host_changed: bool,
}

pub fn update(existing: Option<f64>, spacing: f64, has_factory: bool, has_host: bool) -> Update {
    let enabled = spacing >= 0. && has_factory && has_host;
    let recycle = existing.is_some_and(|old| !enabled || old != spacing);
    let host_changed = recycle && (existing.is_some_and(|old| old > 0.) || (enabled && spacing > 0.));
    Update { enabled, recycle, host_changed }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ancestor {
    pub candidate: bool,
    pub ascend: bool,
}

pub fn ancestor(depth: usize, spacing: f64, interactive: bool) -> Ancestor {
    const LIMIT: usize = 64;
    let blends = spacing > 0.;
    Ancestor {
        candidate: depth < LIMIT && spacing == 0.,
        ascend: depth < LIMIT - 1 && !blends && !interactive,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Neighbor {
    pub covered: bool,
    pub check_paint: bool,
    pub enter: bool,
    pub check_clip: bool,
}

pub fn neighbor(own: Rect, target: Rect, loom: bool, member: bool) -> Neighbor {
    let intersects = rect_ops::intersects(own, target);
    let overlaps = intersects && !member;
    Neighbor {
        covered: overlaps && !loom,
        check_paint: overlaps && loom,
        enter: loom && intersects,
        check_clip: loom && !intersects,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_spacing_can_join_before_an_interactive_or_depth_boundary() {
        for (depth, spacing, interactive, expected) in [
            (0, -1., false, (false, true)),
            (0, 0.25, false, (false, false)),
            (0, -0., false, (true, true)),
            (0, f64::NAN, false, (false, true)),
            (1, -1., true, (false, false)),
            (1, 0., true, (true, false)),
            (62, 0., false, (true, true)),
            (63, 0., false, (true, false)),
            (64, 0., false, (false, false)),
        ] {
            let step = ancestor(depth, spacing, interactive);
            assert_eq!((step.candidate, step.ascend), expected);
        }
    }

    #[test]
    fn coverage_skips_member_paint_but_still_checks_its_children() {
        let target = Rect::new(1.5, 0., 2., 2.);
        let near = Rect::new(0., 0., 1.75, 2.);
        let far = Rect::new(0., 0., 1.25, 2.);
        for (own, loom, member, expected) in [
            (near, false, false, (true, false, false, false)),
            (near, false, true, (false, false, false, false)),
            (near, true, false, (false, true, true, false)),
            (near, true, true, (false, false, true, false)),
            (far, false, false, (false, false, false, false)),
            (far, true, false, (false, false, false, true)),
            (rect_ops::NULL, true, true, (false, false, false, true)),
        ] {
            let step = neighbor(own, target, loom, member);
            assert_eq!((step.covered, step.check_paint, step.enter, step.check_clip), expected);
        }
    }

    #[test]
    fn recycling_invalidates_the_host_if_either_active_group_blends() {
        for (old, next, factory, host, expected) in [
            (None, 0.5, true, true, (true, false, false)),
            (Some(0.5), 0.5, true, true, (true, false, false)),
            (Some(0.5), 0.75, true, true, (true, true, true)),
            (Some(0.), 0.5, true, true, (true, true, true)),
            (Some(0.5), 0., true, true, (true, true, true)),
            (Some(0.), -0., true, true, (true, false, false)),
            (Some(0.), 0.5, false, true, (false, true, false)),
            (Some(0.5), 0.5, true, false, (false, true, true)),
            (Some(0.), -1., true, true, (false, true, false)),
            (Some(0.5), f64::NAN, true, true, (false, true, true)),
        ] {
            let result = update(old, next, factory, host);
            assert_eq!((result.enabled, result.recycle, result.host_changed), expected);
        }
    }
}
