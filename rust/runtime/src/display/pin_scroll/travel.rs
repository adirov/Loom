use super::{Interval, PinBounds, PinPlacement};
use std::ops::Range;

impl PinBounds {
    pub fn along(
        self,
        offset: f64,
        scale: f64,
        viewport: f64,
        leading: impl Iterator<Item = Self> + Clone,
        path: &[f64],
        relative: bool,
        spot: f64,
    ) -> PinPlacement {
        let mut base = self.placement(offset, scale, viewport, leading.clone());
        let at = |y| {
            if y == offset {
                base
            } else {
                self.placement(y, scale, viewport, leading.clone())
            }
        };
        let held = (relative && base.held)
            || path
                .iter()
                .any(|&y| at(if relative { offset + y } else { y }).held);
        let away = held && at(spot).away;
        base.held = held;
        base.away = away;
        base
    }

    fn limits(self) -> [f64; 2] {
        [self.start - self.line, self.end - self.height - self.line]
    }

    pub fn turns(self, leaders: impl Iterator<Item = Self> + Clone, mut push: impl FnMut(f64)) {
        self.limits().into_iter().for_each(&mut push);
        let mut heights = vec![0.];
        for other in leaders.clone() {
            if !heights.contains(&other.height) {
                heights.push(other.height);
            }
        }
        for other in leaders {
            other.limits().into_iter().for_each(&mut push);
            let covered = other.line + other.height;
            push(self.start - covered);
            push(self.end - self.height - covered);
            for space in &heights {
                push(other.start - self.line - self.height - space);
            }
        }
    }

    pub fn motion(
        self,
        old: Self,
        previous: Option<f64>,
        end: Option<f64>,
        mut push: impl FnMut(f64, f64),
    ) {
        if let Some(end) = end {
            let at_rest = |b: Self| b.top(0., &mut Interval::default()).y;
            let start = at_rest(old);
            let from = previous.unwrap_or(start);
            if (end - at_rest(self)).abs() > 0.01 || (from - start).abs() > 0.01 {
                if (from - end).abs() > 0.25 {
                    push(0., from - end);
                    push(1., 0.);
                }
                return;
            }
        }
        let top = |progress: f64| {
            let blend = |from: f64, to: f64| from + (to - from) * progress;
            blend(old.end - old.height, self.end - self.height)
                .min(blend(old.start, self.start).max(blend(old.line, self.line)))
        };
        let crossings = |bounds: Self| {
            let [start, end] = bounds.limits();
            [start, end, bounds.start - bounds.end + bounds.height]
        };
        let mut turns = [0.; 5];
        let mut count = 1;
        for (from, to) in crossings(old).into_iter().zip(crossings(self)) {
            if (from - to).abs() <= 0.0001 {
                continue;
            }
            let t = from / (from - to);
            if t > 0. && t < 1. {
                turns[count] = t;
                count += 1;
            }
        }
        turns[1..count].sort_unstable_by(f64::total_cmp);
        turns[count] = 1.;
        let rest = top(1.);
        let times = &turns[..=count];
        if end.is_none() || times.iter().any(|&t| (top(t) - rest).abs() > 0.25) {
            for &t in times {
                push(t, top(t) - rest);
            }
        }
    }

    pub fn rows(
        offsets: &[f64],
        heights: &[f64],
        origin: f64,
        top: f64,
        bottom: f64,
        window: Option<(usize, Range<usize>)>,
    ) -> Range<usize> {
        if offsets.is_empty() || offsets.len() != heights.len() {
            return 0..0;
        }
        let range = |top: f64, bottom: f64| {
            let mut low = 0;
            let mut high = offsets.len();
            while low < high {
                let mid = low + (high - low) / 2;
                if origin + offsets[mid] + heights[mid] <= top {
                    low = mid + 1;
                } else {
                    high = mid;
                }
            }
            let start = low.min(offsets.len() - 1);
            let end = offsets.partition_point(|&y| origin + y < bottom);
            start..end.max(start + 1)
        };
        if let Some((count, previous)) = window {
            let (offset, viewport) = (top, bottom);
            let slack = viewport / 4.;
            if count == offsets.len() {
                let near = range(offset - slack, offset + viewport + slack);
                if previous.start <= near.start && near.end <= previous.end {
                    return 0..0;
                }
            }
            range(offset - viewport, offset + viewport * 2.)
        } else {
            range(top, bottom)
        }
    }
}
