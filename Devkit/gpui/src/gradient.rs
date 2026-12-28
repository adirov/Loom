#[derive(Clone, Copy)]
pub(crate) struct Stop {
    pub location: f32,
    pub color: [f32; 4],
}

#[inline(always)]
fn mix(base: [f32; 4], delta: [f32; 4], f: f32) -> [f32; 4] {
    [
        base[0] + f * delta[0],
        base[1] + f * delta[1],
        base[2] + f * delta[2],
        base[3] + f * delta[3],
    ]
}

mod sampler {
    use super::{Stop, mix};

    #[derive(Clone, Copy)]
    struct Segment {
        start: f32,
        end: f32,
        span: f32,
        inv_span: f32,
        color: [f32; 4],
        delta: [f32; 4],
    }

    impl Segment {
        fn new(lo: Stop, hi: Stop) -> Self {
            let span = hi.location - lo.location;
            let inv = 1. / span;
            let inv_span = if span.is_normal() && (span.to_bits() & 0x007f_ffff) == 0 && inv.is_normal() {
                inv
            } else {
                0.
            };
            Self {
                start: lo.location,
                end: hi.location,
                span,
                inv_span,
                color: lo.color,
                delta: std::array::from_fn(|i| hi.color[i] - lo.color[i]),
            }
        }

        #[inline(always)]
        fn eval(&self, t: f32) -> [f32; 4] {
            let f = if self.inv_span != 0. {
                (t - self.start) * self.inv_span
            } else {
                (t - self.start) / self.span
            };
            mix(self.color, self.delta, f)
        }

        #[inline(always)]
        fn eval_unit(&self, t: f32) -> [f32; 4] {
            mix(self.color, self.delta, t)
        }

        #[inline(always)]
        fn eval8(&self, ts: [f32; 8]) -> [[f32; 8]; 4] {
            let start = self.start;
            let mut fs = [0f32; 8];
            if self.inv_span != 0. {
                let inv = self.inv_span;
                for i in 0..8 {
                    fs[i] = (ts[i] - start) * inv;
                }
            } else {
                let span = self.span;
                for i in 0..8 {
                    fs[i] = (ts[i] - start) / span;
                }
            }
            let mut out = [[0f32; 8]; 4];
            for c in 0..4 {
                let base = self.color[c];
                let delta = self.delta[c];
                for i in 0..8 {
                    out[c][i] = base + fs[i] * delta;
                }
            }
            out
        }

        #[inline(always)]
        fn eval_unit8(&self, ts: [f32; 8]) -> [[f32; 8]; 4] {
            let mut out = [[0f32; 8]; 4];
            for c in 0..4 {
                let base = self.color[c];
                let delta = self.delta[c];
                for i in 0..8 {
                    out[c][i] = base + ts[i] * delta;
                }
            }
            out
        }
    }

    #[inline(always)]
    fn splat8(color: [f32; 4]) -> [[f32; 8]; 4] {
        [[color[0]; 8], [color[1]; 8], [color[2]; 8], [color[3]; 8]]
    }

    #[inline(always)]
    fn sample_each<E: Eval + ?Sized>(eval: &mut E, ts: [f32; 8]) -> [[f32; 8]; 4] {
        let mut out = [[0f32; 8]; 4];
        for i in 0..8 {
            let c = eval.sample(ts[i]);
            out[0][i] = c[0];
            out[1][i] = c[1];
            out[2][i] = c[2];
            out[3][i] = c[3];
        }
        out
    }

    pub(crate) trait Eval {
        fn sample(&mut self, t: f32) -> [f32; 4];

        #[inline(always)]
        fn sample8(&mut self, ts: [f32; 8]) -> [[f32; 8]; 4] {
            sample_each(self, ts)
        }
    }

    pub(crate) struct Step {
        at: f32,
        before: [f32; 4],
        after: [f32; 4],
    }

    impl Eval for Step {
        #[inline(always)]
        fn sample(&mut self, t: f32) -> [f32; 4] {
            if self.at <= t {
                self.after
            } else {
                self.before
            }
        }

        #[inline(always)]
        fn sample8(&mut self, ts: [f32; 8]) -> [[f32; 8]; 4] {
            let at = self.at;
            let mut out = [[0f32; 8]; 4];
            for c in 0..4 {
                let before = self.before[c];
                let after = self.after[c];
                for i in 0..8 {
                    out[c][i] = if at <= ts[i] { after } else { before };
                }
            }
            out
        }
    }

    pub(crate) struct Unit {
        first: [f32; 4],
        last: [f32; 4],
        segment: Segment,
    }

    impl Eval for Unit {
        #[inline(always)]
        fn sample(&mut self, t: f32) -> [f32; 4] {
            if (0. ..1.).contains(&t) {
                self.segment.eval_unit(t)
            } else if 0. <= t {
                self.last
            } else {
                self.first
            }
        }

        #[inline(always)]
        fn sample8(&mut self, ts: [f32; 8]) -> [[f32; 8]; 4] {
            let mut inside = true;
            for i in 0..8 {
                inside &= ts[i] >= 0. && ts[i] < 1.;
            }
            if inside {
                return self.segment.eval_unit8(ts);
            }
            sample_each(self, ts)
        }
    }

    pub(crate) struct Single {
        first: [f32; 4],
        last: [f32; 4],
        segment: Segment,
    }

    impl Eval for Single {
        #[inline(always)]
        fn sample(&mut self, t: f32) -> [f32; 4] {
            if (self.segment.start..self.segment.end).contains(&t) {
                self.segment.eval(t)
            } else if self.segment.start <= t {
                self.last
            } else {
                self.first
            }
        }

        #[inline(always)]
        fn sample8(&mut self, ts: [f32; 8]) -> [[f32; 8]; 4] {
            let (start, end) = (self.segment.start, self.segment.end);
            let mut inside = true;
            for i in 0..8 {
                inside &= ts[i] >= start && ts[i] < end;
            }
            if inside {
                return self.segment.eval8(ts);
            }
            if ts.iter().all(|&t| t >= end) {
                return splat8(self.last);
            }
            if ts.iter().all(|&t| t < start) {
                return splat8(self.first);
            }
            sample_each(self, ts)
        }
    }

    pub(crate) struct Many {
        first_loc: f32,
        last_loc: f32,
        first: [f32; 4],
        last: [f32; 4],
        segments: Vec<Segment>,
        index: usize,
    }

    impl Many {
        #[cold]
        #[inline(never)]
        fn seek(&mut self, t: f32) {
            if t >= self.first_loc && t < self.last_loc {
                let cur = &self.segments[self.index];
                self.index = if t >= cur.end {
                    let right = self.index + 1;
                    if t < self.segments[right].end {
                        right
                    } else {
                        let tail = &self.segments[right + 1..];
                        right + 1 + tail.partition_point(|s| s.end <= t)
                    }
                } else {
                    let left = self.index - 1;
                    if self.segments[left].start <= t {
                        left
                    } else {
                        self.segments[..left].partition_point(|s| s.end <= t)
                    }
                };
            }
        }

        #[cold]
        #[inline(never)]
        fn sample8_slow(&mut self, ts: [f32; 8]) -> [[f32; 8]; 4] {
            if ts.iter().all(|&t| t >= self.last_loc) {
                self.index = self.segments.len() - 1;
                return splat8(self.last);
            }
            if ts.iter().all(|&t| t < self.first_loc) {
                self.index = 0;
                return splat8(self.first);
            }
            sample_each(self, ts)
        }

        #[cold]
        #[inline(never)]
        fn locate(&mut self, t: f32) -> [f32; 4] {
            if self.first_loc <= t {
                if self.last_loc <= t {
                    self.index = self.segments.len() - 1;
                    return self.last;
                }
                self.seek(t);
                self.segments[self.index].eval(t)
            } else {
                self.index = 0;
                self.first
            }
        }
    }

    impl Eval for Many {
        #[inline(always)]
        fn sample(&mut self, t: f32) -> [f32; 4] {
            let seg = &self.segments[self.index];
            if (seg.start..seg.end).contains(&t) {
                seg.eval(t)
            } else if t >= seg.end && self.index + 1 == self.segments.len() {
                self.last
            } else if t < seg.start && self.index == 0 {
                self.first
            } else {
                self.locate(t)
            }
        }

        #[inline(always)]
        fn sample8(&mut self, ts: [f32; 8]) -> [[f32; 8]; 4] {
            let seg = &self.segments[self.index];
            if !(ts[0] >= seg.start && ts[0] < seg.end) {
                self.seek(ts[0]);
            }
            let seg = &self.segments[self.index];
            let (start, end) = (seg.start, seg.end);
            let mut inside = true;
            for i in 0..8 {
                inside &= ts[i] >= start && ts[i] < end;
            }
            if inside {
                return seg.eval8(ts);
            }
            self.sample8_slow(ts)
        }
    }

    pub(crate) enum Sampler {
        Constant([f32; 4]),
        Step(Step),
        Unit(Unit),
        Single(Single),
        Many(Many),
    }

    #[derive(Default)]
    pub(crate) struct SamplerBuilder {
        first: Option<Stop>,
        prev: Option<Stop>,
        all_same: bool,
        single: Option<Segment>,
        many: Vec<Segment>,
    }

    impl SamplerBuilder {
        pub(crate) fn push(&mut self, stop: Stop) {
            let Some(first) = self.first else {
                self.first = Some(stop);
                self.prev = Some(stop);
                self.all_same = true;
                return;
            };
            if stop.color != first.color {
                self.all_same = false;
            }
            if let Some(prev) = self.prev
                && stop.location > prev.location
            {
                let seg = Segment::new(prev, stop);
                if !self.many.is_empty() {
                    self.many.push(seg);
                } else if let Some(first_seg) = self.single.take() {
                    self.many.push(first_seg);
                    self.many.push(seg);
                } else {
                    self.single = Some(seg);
                }
            }
            self.prev = Some(stop);
        }

        pub(crate) fn finish(self) -> Option<Sampler> {
            let first = self.first?;
            let prev = self.prev?;
            if self.all_same {
                return Some(Sampler::Constant(first.color));
            }
            if !self.many.is_empty() {
                return Some(Sampler::Many(Many {
                    first_loc: first.location,
                    last_loc: prev.location,
                    first: first.color,
                    last: prev.color,
                    segments: self.many,
                    index: 0,
                }));
            }
            if let Some(segment) = self.single {
                return Some(if segment.start == 0. && segment.end == 1. {
                    Sampler::Unit(Unit {
                        first: first.color,
                        last: prev.color,
                        segment,
                    })
                } else {
                    Sampler::Single(Single {
                        first: first.color,
                        last: prev.color,
                        segment,
                    })
                });
            }
            Some(Sampler::Step(Step {
                at: first.location,
                before: first.color,
                after: prev.color,
            }))
        }
    }
}

pub(crate) use sampler::{Eval, Sampler, SamplerBuilder};

#[cfg(test)]
pub(crate) fn reference_interpolate(stops: &[Stop], t: f32) -> [f32; 4] {
    let upper = stops.partition_point(|s| s.location <= t);
    let lo = &stops[upper.saturating_sub(1)];
    let hi = &stops[upper.min(stops.len() - 1)];
    let f = if hi.location > lo.location {
        (t - lo.location) / (hi.location - lo.location)
    } else {
        0.
    };
    std::array::from_fn(|i| lo.color[i] + f * (hi.color[i] - lo.color[i]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(location: f32, color: u32) -> Stop {
        Stop {
            location,
            color: color.to_be_bytes().map(f32::from),
        }
    }

    fn sample_with(sampler: &mut Sampler, t: f32) -> [f32; 4] {
        match sampler {
            Sampler::Constant(color) => *color,
            Sampler::Step(eval) => eval.sample(t),
            Sampler::Unit(eval) => eval.sample(t),
            Sampler::Single(eval) => eval.sample(t),
            Sampler::Many(eval) => eval.sample(t),
        }
    }

    fn assert_same_bits(a: [f32; 4], b: [f32; 4]) {
        assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits));
    }

    #[test]
    fn interpolate_and_sampler_match_reference_bit_for_bit() {
        let sets: Vec<Vec<Stop>> = vec![
            vec![stop(0.3, 0xff102080)],
            vec![stop(0., 0xff3366ff), stop(1., 0x11aaeeff)],
            vec![stop(0.2, 0xff000080), stop(0.8, 0x00ff00c0)],
            vec![stop(0.5, 0xff000080), stop(0.5, 0x0000ffff)],
            vec![
                stop(0.2, 0xff0000ff),
                stop(0.2, 0x00ff0080),
                stop(0.8, 0x0000ffc0),
            ],
            vec![
                stop(0.2, 0xff0000ff),
                stop(0.5, 0x0000ff00),
                stop(0.5, 0xffffff80),
            ],
            vec![
                stop(0., 0xff2040ff),
                stop(0.15, 0xffaa00c0),
                stop(0.32, 0x40ee60ff),
                stop(0.5, 0x10a0ff80),
                stop(0.5, 0x8030ffe0),
                stop(0.68, 0xff40b0ff),
                stop(0.84, 0xffffff90),
                stop(1., 0x202020ff),
            ],
            (0..24)
                .map(|i| {
                    let loc = if i == 11 || i == 12 {
                        0.5
                    } else {
                        i as f32 / 23.
                    };
                    let clamped = loc.min(1.);
                    stop(
                        clamped,
                        ((i * 11) as u32) << 24
                            | ((255 - i * 9) as u32) << 16
                            | ((i * 7) as u32) << 8
                            | 0xc0,
                    )
                })
                .collect(),
        ];

        let mut ts = vec![
            -0.25,
            -0.0,
            0.0,
            0.2,
            0.5,
            0.8,
            1.0,
            1.25,
            f32::NAN,
            f32::NEG_INFINITY,
            f32::INFINITY,
        ];
        for i in 0..=200 {
            ts.push(-0.1 + i as f32 * 0.006);
        }
        for i in (0..=200).rev() {
            ts.push(-0.1 + i as f32 * 0.006);
        }
        for i in [0, 199, 50, 150, 100, 101, 99, 25, 175, 10, 190] {
            ts.push(-0.1 + i as f32 * 0.006);
        }

        for stops in &sets {
            let mut builder = SamplerBuilder::default();
            for &s in stops {
                builder.push(s);
            }
            let mut sampler = builder.finish().unwrap();
            for &t in &ts {
                let expected = reference_interpolate(stops, t);
                assert_same_bits(sample_with(&mut sampler, t), expected);
            }
        }
    }

    #[test]
    fn sampler_builder_selects_each_variant() {
        let build = |stops: &[Stop]| {
            let mut builder = SamplerBuilder::default();
            for &s in stops {
                builder.push(s);
            }
            builder.finish()
        };
        assert!(build(&[]).is_none());
        assert!(matches!(build(&[stop(0.3, 0xff102080)]), Some(Sampler::Constant(_))));
        assert!(matches!(
            build(&[stop(0., 0xff102080), stop(1., 0xff102080)]),
            Some(Sampler::Constant(_))
        ));
        assert!(matches!(
            build(&[stop(0.5, 0xff0000ff), stop(0.5, 0x0000ffff)]),
            Some(Sampler::Step(_))
        ));
        assert!(matches!(
            build(&[stop(0., 0xff0000ff), stop(1., 0x0000ffff)]),
            Some(Sampler::Unit(_))
        ));
        assert!(matches!(
            build(&[stop(0.2, 0xff0000ff), stop(0.8, 0x0000ffff)]),
            Some(Sampler::Single(_))
        ));
        assert!(matches!(
            build(&[stop(0., 0xff0000ff), stop(0.5, 0x00ff00ff), stop(1., 0x0000ffff)]),
            Some(Sampler::Many(_))
        ));
    }

    #[test]
    fn sample8_matches_scalar_bit_for_bit() {
        let sets: Vec<Vec<Stop>> = vec![
            vec![stop(0.5, 0xff000080), stop(0.5, 0x0000ffff)],
            vec![stop(0., 0xff3366ff), stop(1., 0x11aaeeff)],
            vec![stop(0.25, 0xff000080), stop(0.75, 0x00ff00c0)],
            vec![stop(0.2, 0xff000080), stop(0.8, 0x00ff00c0)],
            vec![
                stop(0., 0x3385ffff),
                stop(0.25, 0x73b8ffff),
                stop(0.5, 0x3385ffff),
                stop(0.75, 0x73b8ffff),
                stop(1., 0x3385ffff),
            ],
            vec![
                stop(0.1, 0xff2040ff),
                stop(0.22, 0xffaa00c0),
                stop(0.47, 0x40ee60ff),
                stop(0.47, 0x10a0ff80),
                stop(0.72, 0x8030ffe0),
                stop(0.91, 0x202020ff),
            ],
        ];
        let chunks: [[f32; 8]; 10] = [
            [0.0, 0.01, 0.05, 0.1, 0.15, 0.2, 0.24, 0.249999],
            [0.25, 0.28, 0.31, 0.35, 0.4, 0.44, 0.48, 0.499],
            [0.45, 0.46, 0.47, 0.48, 0.5, 0.51, 0.72, 0.75],
            [0.75, 0.78, 0.81, 0.85, 0.89, 0.92, 0.96, 0.9999],
            [-0.5, -0.2, -0.01, 0.0, 0.05, 0.09, 0.099, 0.0999],
            [0.91, 0.92, 0.95, 1.0, 1.05, 1.2, 2.0, f32::INFINITY],
            [0.9, 0.7, 0.5, 0.3, 0.1, 0.8, 0.2, 0.6],
            [-1.0, -0.5, -0.2, -0.1, -0.05, -0.01, -0.001, -1e-6],
            [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            [f32::NAN, 0.0, 0.5, 1.0, f32::NEG_INFINITY, f32::INFINITY, -0.0, 0.25],
        ];
        for stops in &sets {
            let mut builder = SamplerBuilder::default();
            for &s in stops {
                builder.push(s);
            }
            let mut sampler = builder.finish().unwrap();
            for chunk in chunks {
                let got = match &mut sampler {
                    Sampler::Constant(color) => color.map(|c| [c; 8]),
                    Sampler::Step(eval) => eval.sample8(chunk),
                    Sampler::Unit(eval) => eval.sample8(chunk),
                    Sampler::Single(eval) => eval.sample8(chunk),
                    Sampler::Many(eval) => eval.sample8(chunk),
                };
                for i in 0..8 {
                    let pixel = [got[0][i], got[1][i], got[2][i], got[3][i]];
                    assert_same_bits(pixel, reference_interpolate(stops, chunk[i]));
                }
            }
        }
    }
}
