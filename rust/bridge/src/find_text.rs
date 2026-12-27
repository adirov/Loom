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

#[repr(C)]
#[derive(Default)]
pub struct Scan {
    end: isize,
    can_scan: bool,
    can_append: bool,
    done: bool,
    incomplete: bool,
}
pub fn scan(
    total: isize,
    processed: isize,
    rows: isize,
    glyphs: isize,
    results: isize,
    omitted: bool,
) -> Scan {
    let can_append = results < 16_384;
    let done = processed == total;
    Scan {
        end: processed.saturating_add(rows.clamp(1, 64)).min(total),
        can_scan: glyphs > 0 && can_append,
        can_append,
        done,
        incomplete: done && omitted,
    }
}
pub fn supports(code: u8, pager: bool, width: f64, height: f64) -> bool {
    use loom_runtime::layout::tree::Kind::{self, *};
    match Kind::from_code(code) {
        Some(
            List | HList | Group | Bind | Conditional | ForEach | VStack | HStack | ZStack | Spacer
            | Rect | Circle | Divider | Text | Button | Svg | Slider | RadialProgress,
        ) => true,
        Some(HScroll) => !pager,
        Some(Image | Media) => width.is_finite() && height.is_finite(),
        _ => false,
    }
}

#[cfg(test)]
mod scan_tests {
    use super::*;
    #[test]
    fn scan_budget_and_omitted_rows() {
        let pending = scan(110, 10, 100, 1, 16_383, true);
        assert!(pending.can_scan && pending.can_append && !pending.done);
        assert_eq!(pending.end, 74);
        let empty = scan(55, 54, 0, 0, 99, false);
        assert_eq!(empty.end, 55);
        assert!(!empty.can_scan && empty.can_append);
        let final_row = scan(55, 55, 8, 1, 16_384, true);
        assert!(final_row.done && final_row.incomplete && !final_row.can_append);
        assert!(supports(4, false, 4., 4.));
        assert!(!supports(4, false, f64::NAN, 4.));
        assert!(!supports(30, true, 4., 4.));
    }
}

#[repr(C)]
#[derive(Default)]
pub struct SelectionPress {
    clear: bool,
    enabled: bool,
    respond: bool,
    anchor: bool,
    whole: bool,
    words: bool,
    multiple: bool,
    extend: bool,
}

pub fn selection(
    clicks: isize,
    shift: bool,
    native: bool,
    disabled: bool,
    whole: bool,
) -> SelectionPress {
    SelectionPress {
        clear: !shift,
        enabled: !native || !disabled,
        respond: !native || !shift,
        anchor: !shift,
        whole: clicks == 2 && whole,
        words: clicks == 2,
        multiple: clicks >= 2,
        extend: shift && clicks == 1,
    }
}

pub fn select_piece(
    selected: (isize, isize),
    line: isize,
    range: (isize, isize),
    anchor: (isize, isize),
    cursor: (isize, isize),
) -> Option<(isize, isize)> {
    let (first, last) = if cursor.0 < anchor.0 {
        (cursor, anchor)
    } else {
        (anchor, cursor)
    };
    let start = if line == first.0 { first.1 } else { range.0 };
    let end = if line == last.0 { last.1 } else { range.1 };
    if start == end {
        return Some(selected);
    }
    let total = selected
        .1
        .checked_sub(selected.0)?
        .checked_add(end.max(start).checked_sub(end.min(start))?)?;
    let lower = selected.0.min(start.min(end));
    Some((lower, lower.checked_add(total)?))
}

#[cfg(test)]
mod selection_tests {
    use super::*;
    #[test]
    fn backwards_multi_line_drag_counts_only_shown_characters() {
        let empty = (isize::MAX, isize::MAX);
        let first = select_piece(empty, 1, (6, 10), (1, 9), (0, 2)).unwrap();
        assert_eq!(first, (6, 9));
        assert_eq!(select_piece(first, 0, (0, 5), (1, 9), (0, 2)), Some((2, 8)));
        assert_eq!(select_piece(empty, 0, (0, 5), (0, 2), (0, 2)), Some(empty));
        assert_eq!(select_piece(empty, 0, (0, 5), (0, 4), (0, 1)), Some((1, 4)));
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Clip {
    scrolled: bool,
    action: u8,
}

pub fn clip(
    plain: bool,
    root: bool,
    clips: bool,
    scroll: bool,
    scrolled: bool,
    viewport: bool,
    radius: f64,
) -> Clip {
    let scrolled = scrolled || scroll;
    let holds = !scroll && !(root && scrolled);
    let cut = clips && (viewport || holds);
    let action = if !plain || (cut && radius != 0.) {
        0
    } else if cut {
        2
    } else {
        1
    };
    Clip { scrolled, action }
}

pub fn clipped(
    mut rect: ControlRect,
    clip: ControlRect,
    x: f64,
    y: f64,
    glyph: bool,
) -> ControlRect {
    rect.x += x;
    rect.y += y;
    let empty = ControlRect {
        width: -1.,
        ..Default::default()
    };
    if glyph && rect.width == 0. {
        let y = rect.y + rect.height * 0.5;
        return if rect.x >= clip.x
            && rect.x < clip.x + clip.width
            && y >= clip.y
            && y < clip.y + clip.height
        {
            rect
        } else {
            empty
        };
    }
    let x = rect.x.max(clip.x);
    let y = rect.y.max(clip.y);
    let width = (rect.x + rect.width).min(clip.x + clip.width) - x;
    let height = (rect.y + rect.height).min(clip.y + clip.height) - y;
    if width > 0. && height > 0. {
        ControlRect {
            x,
            y,
            width,
            height,
        }
    } else {
        empty
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Visit {
    visit: bool,
    missing: bool,
    read: bool,
}

pub fn visit(
    budget: isize,
    hidden: bool,
    opacity: f64,
    lazy: bool,
    children: isize,
    rows: isize,
    text: bool,
) -> Visit {
    let visit = budget >= 0 && !hidden && opacity > 0.;
    Visit {
        visit,
        missing: visit && lazy && children < rows,
        read: visit && text,
    }
}

pub fn center(mid: f64, view: f64, content: f64, offset: f64) -> f64 {
    loom_motion::clamped(mid - view / 2., (content - view).max(0.)) - offset
}

#[cfg(test)]
mod clip_tests {
    use super::*;
    #[test]
    fn document_scope_ignores_scrolling_masks_but_highlights_obey_them() {
        let document = clip(true, false, true, true, false, false, 0.);
        assert!(document.scrolled);
        assert_eq!(document.action, 1);
        assert_eq!(
            clip(true, true, true, false, document.scrolled, false, 0.).action,
            1
        );
        assert_eq!(
            clip(true, true, true, false, document.scrolled, true, 0.).action,
            2
        );
        assert_eq!(clip(true, true, true, false, false, true, 4.).action, 0);
        let limit = ControlRect {
            x: 0.,
            y: 0.,
            width: 30.,
            height: 20.,
        };
        let caret = ControlRect { width: 0., ..limit };
        assert_eq!(clipped(caret, limit, 29., 0., true).width, 0.);
        assert!(clipped(caret, limit, 30., 0., true).width < 0.);
        assert_eq!(clipped(limit, limit, -5., 0., false).width, 25.);
    }
}
