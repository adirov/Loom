use crate::scroll::ControlRect;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Glyph {
    start: isize,
    length: isize,
    rect: ControlRect,
    line: isize,
}

impl Glyph {
    fn end(self) -> isize {
        self.start.saturating_add(self.length)
    }
}

pub fn segments(glyphs: &[Glyph]) -> Option<Vec<u8>> {
    let mut ranges = Vec::new();
    for &g in glyphs {
        if g.start < 0 || g.length <= 0 || g.end() > u32::MAX as isize {
            return None;
        }
        ranges.push((g.start, g.end()));
    }
    ranges.sort_unstable();
    let mut spans: Vec<(isize, isize)> = Vec::new();
    for (lo, hi) in ranges {
        if let Some(previous) = spans.last_mut()
            && previous.1 >= lo
        {
            previous.1 = previous.1.max(hi);
        } else {
            spans.push((lo, hi));
        }
    }
    let mut out = Vec::new();
    let mut push = |n: usize| out.extend_from_slice(&(n as u32).to_le_bytes());
    push(spans.len());
    for &(start, end) in &spans {
        push(start as usize);
        push((end - start) as usize);
    }
    if spans.len() > 1 {
        for g in glyphs {
            push(spans.partition_point(|&(_, end)| end <= g.start));
        }
    }
    Some(out)
}

pub fn visible(glyphs: &[Glyph], start: isize, length: isize, join: bool) -> Vec<Glyph> {
    if length <= 0 {
        return Vec::new();
    }
    let end = start.saturating_add(length);
    let mut found = glyphs
        .iter()
        .copied()
        .filter(|g| g.start < end && g.end() > start && g.length > 0 && g.rect.width > 0.)
        .collect::<Vec<_>>();
    if join {
        found.sort_by(|a, b| {
            a.line
                .cmp(&b.line)
                .then_with(|| a.rect.x.total_cmp(&b.rect.x))
        });
        found.dedup_by(|next, previous| {
            let r = &mut previous.rect;
            let s = next.rect;
            if next.line != previous.line || s.x > r.x + r.width + 0.5 {
                return false;
            }
            let bottom = (r.y + r.height).max(s.y + s.height);
            r.y = r.y.min(s.y);
            r.height = bottom - r.y;
            r.width = r.width.max(s.x + s.width - r.x);
            true
        });
    }
    found
}

pub fn unit(clicks: isize, whole: bool) -> u8 {
    if clicks < 2 {
        0
    } else if clicks == 3 {
        2
    } else if whole {
        3
    } else {
        1
    }
}

pub fn pressed(x: f64, y: f64, px: f64, py: f64) -> bool {
    (x.ceil() - px.ceil()).abs() <= 1. && (y.ceil() - py.round()).abs() <= 1.
}

pub fn origin(
    content: ControlRect,
    width: f64,
    height: f64,
    center: bool,
    end: bool,
) -> ControlRect {
    let free = content.width - width;
    let dx = if center {
        (free / 2.).round()
    } else if end {
        free
    } else {
        0.
    };
    ControlRect {
        x: content.x + dx.max(0.),
        y: content.y + ((content.height - height) / 2.).round().max(0.),
        width,
        height,
    }
}

pub fn omission(laid_out: bool, secret: bool, empty: bool, displayed: bool, plain: bool) -> u8 {
    if secret {
        0
    } else if !laid_out || !displayed && !empty {
        1
    } else if !displayed {
        0
    } else if !plain {
        2
    } else {
        3
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_gaps_do_not_join_and_bidirectional_glyphs_keep_visual_order() {
        let glyph = |start, x, line| Glyph {
            start,
            length: 1,
            rect: ControlRect {
                x,
                y: 0.,
                width: 1.,
                height: 1.,
            },
            line,
        };
        let input = [
            glyph(4, 0., 1),
            glyph(1, 1., 0),
            glyph(0, 0., 0),
            glyph(3, 1., 1),
        ];
        let ranges = segments(&input).unwrap();
        let rows = ranges
            .chunks_exact(4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(rows, [2, 0, 2, 3, 2, 1, 0, 0, 1]);
        let rects = visible(&input, 0, 5, true);
        assert_eq!(rects.len(), 2);
        assert_eq!((rects[0].line, rects[0].rect.width), (0, 2.));
        assert_eq!(visible(&input, 1, 3, false).len(), 2);
        assert!(visible(&input, 2, 1, false).is_empty());
    }
}
