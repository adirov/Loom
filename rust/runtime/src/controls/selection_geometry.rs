use super::{Point, swift_max, swift_min};
use crate::model::Frame;

pub fn join(previous: &mut Frame, next: Frame) -> bool {
    if next.x > previous.x + previous.width + 0.5 {
        return false;
    }
    let bottom = (previous.y + previous.height).max(next.y + next.height);
    previous.y = previous.y.min(next.y);
    previous.height = bottom - previous.y;
    previous.width = previous.width.max(next.x + next.width - previous.x);
    true
}

#[derive(Clone, Copy)]
pub struct Band {
    pub line: Frame,
    pub origin: Point,
    pub continues: bool,
    pub rtl: bool,
}

impl Band {
    fn extension(self, content: Frame) -> Frame {
        let (x, edge) = if self.rtl {
            (self.line.x, content.x)
        } else {
            (content.x + content.width, self.line.x + self.line.width)
        };
        Frame { x, width: swift_max(0., edge - x), ..content }
    }

    fn place(self, span: Frame) -> Frame {
        let limit = if self.continues && !self.rtl {
            self.line.x + self.line.width
        } else {
            f64::MAX
        };
        Frame {
            x: span.x + self.origin.x,
            y: self.line.y + self.origin.y,
            width: swift_max(0., swift_min(span.x + span.width, limit) - span.x),
            height: self.line.height,
        }
    }

    pub fn single(self, bounds: Frame) -> (Frame, Option<Frame>) {
        if !self.continues {
            return (self.place(bounds), None);
        }
        let mut parts = [bounds, bounds];
        let count = self.parts(&mut parts);
        (parts[0], (count == 2).then_some(parts[1]))
    }

    pub fn parts<T: Copy + Into<Frame> + From<Frame>>(self, parts: &mut [T]) -> usize {
        if self.continues && let Some(content) = parts.last_mut() {
            *content = self.extension((*content).into()).into();
        }
        parts.sort_unstable_by(|a, b| {
            let a: Frame = (*a).into();
            let b: Frame = (*b).into();
            a.x.total_cmp(&b.x)
        });
        let Some(first) = parts.first() else { return 0 };
        let mut span: Frame = (*first).into();
        let mut count = 0;
        for i in 1..parts.len() {
            let next = parts[i].into();
            if !join(&mut span, next) {
                parts[count] = self.place(span).into();
                count += 1;
                span = next;
            }
        }
        parts[count] = self.place(span).into();
        count + 1
    }
}

pub enum Caret {
    Wrap(f64),
    Glyph(f64),
    Trailing(f64),
    Bidi { primary: f64, secondary: f64, upstream: bool },
}

impl Caret {
    pub fn frame(self, line: Frame, width: f64) -> Frame {
        let x = match self {
            Self::Wrap(end) => swift_min(end, line.x + line.width - width),
            Self::Glyph(offset) => line.x + offset,
            Self::Trailing(end) => end,
            Self::Bidi { primary, secondary, upstream } => if upstream { secondary } else { primary },
        };
        Frame { x, width, ..line }
    }
}

pub fn past_end(y: f64, bottom: f64, empty: Frame) -> bool {
    y >= bottom || empty.width > 0. && empty.height > 0. && y >= empty.y
}

pub fn snap(start: usize, length: usize, fraction: f64) -> usize {
    if fraction > 0.5 { start.saturating_add(length) } else { start }
}

pub fn upstream(point: Point, caret: Point, other_x: f64, soft: bool) -> bool {
    if soft {
        point.y < caret.y
    } else {
        (point.x - other_x).abs() < (point.x - caret.x).abs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
        Frame { x, y, width, height }
    }

    fn band(scale: f64, continues: bool, rtl: bool) -> Band {
        Band {
            line: frame(10. * scale, 20. * scale, 80. * scale, 18. * scale),
            origin: Point { x: 4. * scale, y: -7. * scale },
            continues,
            rtl,
        }
    }

    #[test]
    fn one_run_and_final_line_follow_the_line_height_at_three_scales() {
        for s in [1., 1.5, 2.] {
            let bounds = frame(25. * s, 22. * s, 12. * s, 16. * s);
            for (continues, rtl, x, width) in [
                (false, false, 29., 12.),
                (false, true, 29., 12.),
                (true, false, 29., 65.),
                (true, true, 14., 27.),
            ] {
                let b = band(s, continues, rtl);
                let expected = frame(x * s, 13. * s, width * s, 18. * s);
                assert_eq!(b.single(bounds), (expected, None));
                let mut parts = [bounds, bounds];
                assert_eq!(b.parts(&mut parts[..1 + usize::from(continues)]), 1);
                assert_eq!(parts[0], expected);
            }
        }
    }

    #[test]
    fn mixed_runs_sort_and_extend_toward_the_paragraph_edge() {
        for s in [1., 1.5, 2.] {
            let cell = |x: f64, width: f64| frame(x * s, 22. * s, width * s, 16. * s);
            let mark = |x: f64, width: f64| frame(x * s, 13. * s, width * s, 18. * s);
            let mut ltr = [cell(70., 25.), cell(15., 12.), cell(38., 14.), cell(15., 63.)];
            assert_eq!(band(s, true, false).parts(&mut ltr), 3);
            assert_eq!(ltr[..3], [mark(19., 12.), mark(42., 14.), mark(74., 20.)]);
            let mut rtl = [cell(80., 20.), cell(15., 12.), cell(45., 20.), cell(15., 70.)];
            assert_eq!(band(s, true, true).parts(&mut rtl), 3);
            assert_eq!(rtl[..3], [mark(14., 17.), mark(49., 20.), mark(84., 20.)]);
            assert_eq!(band(s, false, true).parts::<Frame>(&mut []), 0);
            let mut empty = [cell(90., 0.)];
            assert_eq!(band(s, true, false).parts(&mut empty), 1);
            assert_eq!(empty[0], mark(94., 0.));
        }
    }

    #[test]
    fn joining_uses_an_inclusive_half_point_and_keeps_real_gaps() {
        for s in [1., 1.5, 2.] {
            let mut parts = [
                frame(29. * s + 0.75, 4., 2. * s, 5.),
                frame(26. * s + 0.5, 7., 3. * s - 0.5, 8.),
                frame(22. * s, 5., 4. * s, 6.),
            ];
            assert_eq!(band(s, false, false).parts(&mut parts), 2);
            assert_eq!(parts[0], frame(26. * s, 13. * s, 7. * s, 18. * s));
            assert_eq!(parts[1], frame(33. * s + 0.75, 13. * s, 2. * s, 18. * s));
        }
    }

    #[test]
    fn caret_positions_and_affinity_use_the_visual_line() {
        for s in [1., 1.5, 2.] {
            let line = band(s, false, false).line;
            let caret = |x: f64| frame(x * s, 20. * s, 2. * s, 18. * s);
            assert_eq!(Caret::Wrap(95. * s).frame(line, 2. * s), caret(88.));
            assert_eq!(Caret::Wrap(51. * s).frame(line, 2. * s), caret(51.));
            assert_eq!(Caret::Glyph(12. * s).frame(line, 2. * s), caret(22.));
            assert_eq!(Caret::Trailing(95. * s).frame(line, 2. * s), caret(95.));
            for (upstream, x) in [(false, 31.), (true, 62.)] {
                let bidi = Caret::Bidi { primary: 31. * s, secondary: 62. * s, upstream };
                assert_eq!(bidi.frame(line, 2. * s), caret(x));
            }
            let at = |x: f64, y: f64| Point { x: x * s, y: y * s };
            assert!(upstream(at(10., 19.), at(10., 20.), 30. * s, true));
            assert!(!upstream(at(30., 20.), at(10., 20.), 30. * s, true));
            assert!(!upstream(at(20., 19.), at(10., 20.), 30. * s, false));
            assert!(upstream(at(21., 21.), at(10., 20.), 30. * s, false));
            assert!(past_end(20. * s, 38. * s, line));
            assert!(!past_end(20. * s, 38. * s, Frame::default()));
            assert!(past_end(38. * s, 38. * s, Frame::default()));
        }
        assert_eq!(snap(3, 5, 0.5), 3);
        assert_eq!(snap(3, 5, 0.5001), 8);
    }
}
