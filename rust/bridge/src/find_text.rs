use crate::scroll::ControlRect;
use loom_render::{Frame, selection_shape};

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
            if next.line != previous.line {
                return false;
            }
            let mut rect = previous.rect.into();
            let joined = loom_runtime::controls::selection_geometry::join(&mut rect, next.rect.into());
            previous.rect = rect.into();
            joined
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

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Mark {
    rect: ControlRect,
    radius: f64,
    kind: u64,
}
fn shaped(rects: &[ControlRect], shape: impl FnOnce(&[Frame]) -> Vec<selection_shape::Mark>) -> Vec<Mark> {
    let rects: Vec<Frame> = rects.iter().map(|&r| r.into()).collect();
    shape(&rects)
        .into_iter()
        .map(|m| Mark { rect: m.rect.into(), radius: m.radius, kind: m.kind })
        .collect()
}
pub fn marks(kind: u8, rects: &[ControlRect], a: f64, b: f64) -> Vec<Mark> {
    match kind {
        0 => shaped(rects, |rects| selection_shape::groups(rects, a)),
        1 => shaped(rects, selection_shape::outline),
        2 => shaped(rects, |rects| selection_shape::segments(rects, a, b)),
        3 => block_corners(rects, a, b),
        _ => Vec::new(),
    }
}
pub fn selection_band(baseline: f64, height: f64, descent: f64, leading: f64) -> ControlRect {
    let (y, height) = selection_shape::band(baseline, height, descent - leading);
    ControlRect { y, height, ..ControlRect::default() }
}

use loom_runtime::controls::shown_text;
pub fn set_selection(
    element: bool,
    permitted: bool,
    start: isize,
    length: isize,
    limit: isize,
) -> u8 {
    if !element {
        return 1;
    }
    if !permitted {
        return 0;
    }
    if start == isize::MAX {
        return 1;
    }
    if shown_text::holds(start, length, limit) {
        2
    } else {
        0
    }
}
pub fn menu_kind(text: bool, hidden: bool, local: bool, parent: bool, selectable: bool) -> u8 {
    if !text || hidden {
        0
    } else if local || parent {
        1
    } else if selectable {
        2
    } else {
        0
    }
}
#[repr(C)]
#[derive(Default)]
pub struct CopyPlan {
    source: u8,
    all: bool,
    attributed: bool,
}
pub fn copy_plan(
    anywhere: bool,
    start: isize,
    length: isize,
    limit: isize,
    link: bool,
    header: bool,
    selection: bool,
    native: bool,
) -> CopyPlan {
    let source = if length > 0 && shown_text::holds(start, length, limit) {
        1
    } else if link {
        2
    } else if anywhere {
        3
    } else {
        0
    };
    CopyPlan {
        source,
        all: !selection && !header,
        attributed: !native && !header,
    }
}
#[cfg(test)]
mod copy_tests {
    use super::*;
    #[test]
    fn selection_precedes_a_link_and_a_word() {
        let plan = |start, link| copy_plan(true, start, 2, 4, link, false, false, false);
        assert_eq!(plan(1, true).source, 1);
        assert_eq!(plan(3, true).source, 2);
        assert_eq!(plan(isize::MAX, false).source, 3);
        let no = copy_plan(false, 0, 0, 4, false, true, false, false);
        assert!(!no.attributed && !no.all && no.source == 0);
        assert_eq!(set_selection(true, false, 0, 4, 4), 0);
        assert_eq!(set_selection(false, false, 0, 4, 4), 1);
        assert_eq!(set_selection(true, true, 3, 2, 4), 0);
        assert_eq!(set_selection(true, true, 0, 4, 4), 2);
    }
}

pub fn walk(
    processed: isize,
    total: isize,
    first: isize,
    rows: isize,
    glyphs: isize,
    results: isize,
    now: f64,
    deadline: f64,
) -> isize {
    let policy = scan(total, first, rows, glyphs, results, false);
    if processed >= policy.end {
        return -1;
    }
    if processed > first && now >= deadline {
        return -2;
    }
    if !policy.can_scan {
        return -3;
    }
    processed
}

pub fn within(start: isize, count: isize, offset: isize, length: isize, total: isize) -> isize {
    if !shown_text::holds(offset, length, total) {
        return -1;
    }
    offset
        .checked_sub(start)
        .filter(|&i| shown_text::holds(i, length, count))
        .unwrap_or(-1)
}
#[cfg(test)]
mod walk_tests {
    use super::*;
    #[test]
    fn pauses_before_charging_the_next_projection() {
        let next = |index, now, glyphs| walk(index, 100, 7, 4, glyphs, 1, now, 1.);
        assert_eq!(next(7, 1., 100), 7);
        assert_eq!(next(8, 1., 0), -2);
        assert_eq!(next(8, 0., 0), -3);
        assert_eq!(next(11, 2., 0), -1);
        assert_eq!(walk(7, 30, 7, 8, 1, 16384, 0., 1.), -3);
    }
    #[test]
    fn scrolled_matches_must_still_fit_the_segment_and_current_text() {
        assert_eq!(within(4, 6, 8, 2, 10), 4);
        assert_eq!(within(4, 6, 8, 2, 9), -1);
        assert_eq!(within(4, 6, 9, 2, 12), -1);
        assert_eq!(within(4, 6, 3, 2, 12), -1);
        assert_eq!(within(isize::MIN, 6, 3, 2, 12), -1);
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Release {
    pub multiple: bool,
    pub compare: bool,
    pub extend: bool,
    pub seek: bool,
    pub handled: bool,
}
pub fn release(
    clicks: isize,
    shift: bool,
    native: bool,
    anchored: bool,
    pressed: bool,
    same: bool,
    length: isize,
    selected: bool,
) -> Release {
    let press = selection(clicks, shift, native, false, false);
    Release {
        multiple: press.multiple,
        compare: press.words && pressed && same && length > 0,
        extend: press.extend && selected,
        seek: native && !anchored,
        handled: selected || anchored,
    }
}
pub fn copy_source(hosted: bool, paragraph: bool, original: bool, matching: bool) -> u8 {
    if original && matching {
        1
    } else if hosted && paragraph {
        2
    } else {
        0
    }
}
pub fn copy_links(library: bool, markdown: bool) -> u8 {
    if library {
        1
    } else if markdown {
        2
    } else {
        0
    }
}
pub fn menu_passive(text: bool, selectable: bool, disabled: bool, direct: bool) -> bool {
    text && !selectable && !disabled && direct
}
#[cfg(test)]
mod copying_tests {
    use super::*;
    #[test]
    fn original_formatting_requires_the_exact_displayed_text() {
        assert_eq!(copy_source(true, true, true, true), 1);
        assert_eq!(copy_source(true, true, true, false), 2);
        assert_eq!(copy_source(false, true, true, false), 0);
        assert_eq!(copy_links(false, true), 2);
        assert_eq!(copy_links(true, true), 1);
    }
    #[test]
    fn release_distinguishes_dragged_words_from_extension() {
        let words = release(2, false, true, true, true, true, 4, true);
        assert!(words.compare && words.handled && !words.extend);
        let shift = release(1, true, true, false, false, true, 2, true);
        assert!(shift.extend && shift.seek && !shift.compare);
        assert!(!release(1, true, false, false, false, false, 0, false).handled);
    }
}

pub fn simple_text(page: u64) -> bool {
    use loom_runtime::layout::tree::Kind::{self, *};
    crate::with_page_snapshot(page, |s| {
        let tree = &s.session.document().tree;
        tree.nodes.iter().all(|n| {
            matches!(
                Kind::from_code(n.kind),
                Some(Text | VStack | HStack | ZStack | Spacer | Rect)
            )
        }) && !tree.properties.iter().any(|p| {
            matches!(
                p.key,
                241 | 125 | 79 | 42 | 47 | 46 | 146 | 147 | 135 | 84 | 72 | 173 | 149
            )
        })
    })
    .unwrap_or(false)
}
pub fn ready(
    live: bool,
    deferred: bool,
    simple: bool,
    rows: bool,
    pending: bool,
    working: bool,
) -> bool {
    live && deferred && simple && !rows && !pending && !working
}
pub fn plane(
    hidden: bool,
    opacity: f64,
    mask: bool,
    shader: bool,
    filters: bool,
    affine: bool,
    identity: bool,
) -> bool {
    !hidden && opacity > 0. && !mask && !shader && !filters && affine && identity
}
pub fn supported_node(
    count: usize,
    kind: u8,
    pager: bool,
    width: f64,
    height: f64,
    plain: bool,
    has_runs: bool,
) -> u8 {
    use loom_runtime::layout::tree::Kind;
    if count > 2048 || !plain || !supports(kind, pager, width, height) {
        0
    } else if Kind::from_code(kind) == Some(Kind::Text) && has_runs {
        2
    } else {
        1
    }
}
#[cfg(test)]
mod displayed_tests {
    use super::*;
    #[test]
    fn pending_rows_cannot_be_searched_as_the_previous_display() {
        assert!(ready(true, true, true, false, false, false));
        assert!(!ready(true, true, true, true, false, false));
        assert!(!ready(true, true, true, false, true, false));
        assert!(plane(false, 1., false, false, false, true, true));
        assert!(!plane(false, 1., true, false, false, true, true));
        assert!(!plane(true, 1., false, false, false, true, true));
    }
    #[test]
    fn rich_text_checks_every_image_and_rejects_host_content() {
        let check = |n, runs| {
            supported_node(
                n,
                loom_runtime::layout::tree::Kind::Text as u8,
                false,
                0.,
                0.,
                true,
                runs,
            )
        };
        assert_eq!(check(2048, true), 2);
        assert_eq!(check(2048, false), 1);
        assert_eq!(check(2049, false), 0);
    }
}

pub fn copier(after: u8, rich: bool, plain: bool) -> u8 {
    if after == 0 && rich {
        1
    } else if after <= 1 && plain {
        2
    } else {
        0
    }
}

#[test]
fn copying_tries_the_rich_handler_before_plain_text_and_then_the_host() {
    assert_eq!(copier(0, true, true), 1);
    assert_eq!(copier(0, false, true), 2);
    assert_eq!(copier(1, true, true), 2);
    assert_eq!(copier(1, true, false), 0);
    assert_eq!(copier(2, true, true), 0);
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Match {
    generation: [u8; 16],
    index: isize,
    start: isize,
    length: isize,
}

pub fn accepts(hits: &[Match], current: Match, lengths: &[i64]) -> bool {
    let mut found = current.index < 0;
    for hit in hits {
        let Some(&limit) = lengths.get(hit.index as usize) else {
            return false;
        };
        if hit.generation != current.generation
            || hit.length <= 0
            || !loom_runtime::controls::shown_text::holds(hit.start, hit.length, limit as isize)
        {
            return false;
        }
        found |= *hit == current;
    }
    found
}

pub fn runs(hits: &[Match], ends: &mut [i64]) -> usize {
    let mut used = 0;
    for (i, hit) in hits.iter().enumerate() {
        if hits
            .get(i + 1)
            .is_none_or(|next| next.index != hit.index || next.generation != hit.generation)
        {
            ends[used] = (i + 1) as i64;
            used += 1;
        }
    }
    used
}

#[test]
fn runs_keep_search_order_and_refuse_stale_generations() {
    let a = Match {
        length: 1,
        ..Default::default()
    };
    let b = Match { index: 1, ..a };
    let c = Match {
        generation: [1; 16],
        ..a
    };
    let mut ends = [0; 5];
    assert_eq!(runs(&[a, a, b, a, c], &mut ends), 4);
    assert_eq!(ends, [2, 3, 4, 5, 0]);
    assert!(accepts(&[a, b], b, &[1, 2]));
    assert!(!accepts(&[a, b], c, &[1, 2]));
    assert!(!accepts(&[a, c], a, &[1]));
    assert!(!accepts(&[a, b], b, &[1]));
    assert!(!accepts(&[a, b], Match { start: 1, ..b }, &[1, 2]));
    assert!(!accepts(&[a, b], a, &[0, 2]));
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Line {
    rect: ControlRect,
    flush: f64,
}

pub fn line_rects(
    lines: &[Line],
    out: &mut [ControlRect],
    width: f64,
    join: f64,
    side: f64,
    top: f64,
    bottom: f64,
) {
    let mut order: Vec<_> = (0..lines.len()).collect();
    order.sort_by(|&i, &j| lines[j].rect.width.total_cmp(&lines[i].rect.width));
    for (r, line) in out.iter_mut().zip(lines) {
        *r = line.rect;
    }
    for i in order {
        let span = out[i].width;
        for j in [i.wrapping_sub(1), i + 1] {
            if let Some(r) = out.get_mut(j)
                && span > r.width
                && span - r.width < join
            {
                r.width = span;
            }
        }
    }
    for (r, line) in out.iter_mut().zip(lines) {
        if line.flush == 0.5 {
            r.x = ((width - r.width) / 2.).floor();
            r.width += 4. * side;
        } else {
            r.x = if line.flush == 1. {
                width - r.width
            } else {
                r.x
            } - side;
            r.width += 2. * side;
        }
        r.y -= top;
        r.height = r.height + top + bottom;
    }
}

fn block_corners(rects: &[ControlRect], outer: f64, inner: f64) -> Vec<Mark> {
    let mut result = Vec::new();
    for (i, r) in rects.iter().enumerate() {
        let before = rects.get(i.wrapping_sub(1));
        let after = rects.get(i + 1);
        let gap = match (before, after) {
            (Some(a), Some(b)) => inner.min(((b.y - (a.y + a.height)) / 2.).floor()),
            _ => inner,
        };
        for corner in 0..4 {
            let left = corner % 2 == 0;
            let top = corner < 2;
            let x = if left { r.x } else { r.x + r.width };
            let y = if top { r.y } else { r.y + r.height };
            let dx = if left { 1. } else { -1. };
            let dy = if top { 1. } else { -1. };
            let adjacent = if top { before } else { after };
            let probe = if left { x } else { x - 1. };
            let (inside, point_y, center_x, center_y) = if let Some(n) = adjacent
                .filter(|n| probe >= n.x && probe < n.x + n.width && y >= n.y && y < n.y + n.height)
            {
                let difference = if left && top {
                    r.x - n.x
                } else {
                    r.x + r.width - (n.x + n.width)
                };
                if difference.abs() < inner || gap <= 0. {
                    continue;
                }
                let y = if top { n.y + n.height } else { n.y };
                (true, y, x - dx * gap, y + dy * gap)
            } else if outer > 0. {
                (false, y, x + dx * outer, y + dy * outer)
            } else {
                continue;
            };
            result.push(Mark {
                rect: ControlRect {
                    x,
                    y: point_y,
                    width: center_x,
                    height: center_y,
                },
                radius: (center_x - x).abs(),
                kind: (i as u64) << 3
                    | u64::from(left)
                    | u64::from(top) << 1
                    | u64::from(inside) << 2,
            });
        }
    }
    result
}

#[test]
fn adjoining_selection_lines_share_width_before_alignment_and_padding() {
    let line = |width, flush| Line {
        rect: ControlRect {
            x: 2.,
            y: 4.,
            width,
            height: 13.,
        },
        flush,
    };
    let mut out = [ControlRect::default(); 3];
    line_rects(
        &[line(20., 0.), line(18., 0.5), line(9., 1.)],
        &mut out,
        41.,
        4.,
        1.,
        2.,
        3.,
    );
    assert_eq!(
        out.map(|r| (r.x, r.y, r.width, r.height)),
        [(1., 2., 22., 18.), (10., 2., 24., 18.), (31., 2., 11., 18.)]
    );
}

#[test]
fn selection_block_uses_neighbor_for_the_inside_turn() {
    let rows = [
        ControlRect {
            x: 0.,
            y: 0.,
            width: 80.,
            height: 20.,
        },
        ControlRect {
            x: 10.,
            y: 16.,
            width: 50.,
            height: 20.,
        },
    ];
    let marks = block_corners(&rows, 8., 4.);
    let left = marks.iter().find(|m| m.kind == 15).unwrap();
    assert_eq!(
        (left.rect.x, left.rect.y, left.rect.width, left.rect.height),
        (10., 20., 6., 24.)
    );
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SelectionContext {
    pub enabled: bool,
    pub reset: bool,
    pub inactive: bool,
    pub use_host: bool,
}

pub fn selection_context(
    permission: i8,
    key: i8,
    hosted: bool,
    selected: bool,
) -> SelectionContext {
    SelectionContext {
        enabled: permission != 0,
        reset: selected && permission == 0,
        inactive: key == 0,
        use_host: hosted,
    }
}

#[test]
fn selection_uses_the_window_and_keeps_an_absent_permission_provider_enabled() {
    let active = selection_context(-1, -1, false, true);
    assert!(active.enabled && !active.inactive && !active.reset && !active.use_host);
    let hidden = selection_context(0, 0, true, true);
    assert!(!hidden.enabled && hidden.inactive && hidden.reset && hidden.use_host);
    assert!(!selection_context(0, 1, false, false).reset);
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Ink {
    start: isize,
    x: f64,
    y: f64,
    advance: f64,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Run {
    count: usize,
    upper: isize,
    line: isize,
    x: f64,
    y: f64,
    ascent: f64,
    descent: f64,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Exclusion {
    start: isize,
    end: isize,
}

pub fn ink(
    text: &[u16],
    hidden: &[Exclusion],
    runs: &[Run],
    mut ink: &[Ink],
    output: &mut [Glyph],
) -> Option<usize> {
    let mut gaps: Vec<_> = hidden
        .iter()
        .filter_map(|range| {
            let start = usize::try_from(range.start.max(0)).ok()?;
            let end = usize::try_from(range.end).ok()?.min(text.len());
            (start < end).then_some((start, end))
        })
        .collect();
    gaps.sort_unstable();
    let mut last = 0;
    for (_, end) in &mut gaps {
        last = last.max(*end);
        *end = last;
    }
    let mut boundaries = Vec::new();
    let mut original = std::collections::BTreeMap::new();
    let mut count = 0;
    for run in runs {
        let (letters, tail) = ink.split_at_checked(run.count)?;
        ink = tail;
        boundaries.clear();
        boundaries.extend(letters.iter().map(|g| g.start));
        boundaries.push(run.upper);
        boundaries.sort_unstable();
        boundaries.dedup();
        if run.line < 0 {
            original.extend(boundaries.windows(2).map(|p| (p[0], p[1])));
            continue;
        }
        for g in letters {
            let end = original
                .get(&g.start)
                .or_else(|| boundaries.get(boundaries.partition_point(|v| *v <= g.start)));
            let (Ok(start), Some(end)) = (
                usize::try_from(g.start),
                end.and_then(|v| usize::try_from(*v).ok()),
            ) else {
                continue;
            };
            if start >= end
                || end > text.len()
                || text[start..end].contains(&0xfffc)
                || gaps
                    .get(gaps.partition_point(|gap| gap.1 <= start))
                    .is_some_and(|gap| gap.0 < end)
            {
                continue;
            }
            let rect = ControlRect {
                x: run.x + g.x.min(g.x + g.advance),
                y: run.y - g.y - run.ascent,
                width: g.advance.abs(),
                height: run.ascent + run.descent,
            };
            if ![rect.x, rect.y, rect.width, rect.height]
                .iter()
                .all(|v| v.is_finite())
                || rect.height <= 0.
            {
                continue;
            }
            *output.get_mut(count)? = Glyph {
                start: g.start,
                length: (end - start) as isize,
                rect,
                line: run.line,
            };
            count += 1;
        }
    }
    ink.is_empty().then_some(count)
}

#[test]
fn search_keeps_the_original_clusters_and_skips_hidden_or_replaced_glyphs() {
    let text = [97, 98, 99, 100, 0xfffc, 101, 102];
    let runs = [
        Run {
            count: 4,
            upper: 7,
            line: -1,
            ..Run::default()
        },
        Run {
            count: 5,
            upper: 7,
            line: 3,
            ascent: 10.,
            descent: 2.,
            y: 20.,
            ..Run::default()
        },
    ];
    let letters = [0, 2, 4, 5, 5, 4, 2, 0, 0].map(|start| Ink {
        start,
        x: 15.,
        advance: -6.,
        ..Ink::default()
    });
    let mut out = [Glyph::default(); 9];
    let hidden = [Exclusion { start: 3, end: 4 }];
    assert_eq!(ink(&text, &hidden, &runs, &letters, &mut out), Some(3));
    assert_eq!(
        out[..3]
            .iter()
            .map(|g| (g.start, g.length, g.line))
            .collect::<Vec<_>>(),
        [(5, 2, 3), (0, 2, 3), (0, 2, 3)]
    );
    assert_eq!(
        (
            out[0].rect.x,
            out[0].rect.y,
            out[0].rect.width,
            out[0].rect.height
        ),
        (9., 10., 6., 12.)
    );
    assert_eq!(ink(&text, &hidden, &runs, &letters[..7], &mut out), None);
    assert_eq!(ink(&text, &hidden, &runs, &letters, &mut out[..2]), None);
}

#[test]
fn a_glyph_stands_on_the_baseline_and_ends_at_the_next_cluster() {
    let find = |text: &str, gaps: &[(isize, isize)], starts: &[isize], upper, x, step, ascent| {
        let text: Vec<u16> = text.encode_utf16().collect();
        let hidden = gaps.iter().map(|&(start, end)| Exclusion { start, end });
        let hidden: Vec<_> = hidden.collect();
        let run = Run {
            count: starts.len(),
            upper,
            line: 3,
            x: 100.,
            y: 50.,
            ascent,
            descent: 2.,
        };
        let letters = starts.iter().map(|&start| Ink {
            start,
            x,
            y: 1.,
            advance: step,
        });
        let letters: Vec<_> = letters.collect();
        let mut out = vec![Glyph::default(); letters.len()];
        let count = ink(&text, &hidden, &[run], &letters, &mut out).unwrap();
        out.truncate(count);
        out
    };
    let ends = |starts: &[isize]| {
        let found = find("abcdefghi", &[], starts, 9, 0., 10., 8.);
        let ends = found.iter().map(|g| g.start + g.length);
        ends.collect::<Vec<_>>()
    };
    assert_eq!(ends(&[4, 5, 7]), [5, 7, 9]);
    assert_eq!(ends(&[7, 5, 4]), [9, 7, 5]);
    assert_eq!(ends(&[4, 4, 6]), [6, 6, 9]);
    assert!(ends(&[]).is_empty());
    let rect = |advance| {
        let g = find("abc", &[], &[1], 2, 20., advance, 8.)[0];
        (g.rect.x, g.rect.y, g.rect.width, g.rect.height)
    };
    assert_eq!(rect(10.), (120., 41., 10., 10.));
    assert_eq!(rect(-10.), (110., 41., 10., 10.));
    let wide = find("abc", &[], &[1], 3, 0., 10., 8.)[0];
    assert_eq!((wide.start, wide.length, wide.line), (1, 2, 3));
    for (start, end) in [(-1, 1), (1, 1), (2, 1), (2, 4)] {
        assert!(find("abc", &[], &[start], end, 0., 10., 8.).is_empty());
    }
    assert!(find("abc", &[], &[0], 1, 0., 10., -2.).is_empty());
    assert!(find("abc", &[], &[0], 1, f64::INFINITY, 10., 8.).is_empty());
    let spoiler = [(2, 4), (90, 95)];
    let shown = |start, end| find("abcdef", &spoiler, &[start], end, 0., 10., 8.).len();
    assert_eq!(
        [shown(0, 2), shown(1, 3), shown(3, 4), shown(4, 5)],
        [1, 0, 0, 1]
    );
    let picture = |start, end| find("a\u{fffc}b", &[], &[start], end, 0., 10., 8.).len();
    assert_eq!([picture(1, 2), picture(0, 2), picture(2, 3)], [0, 0, 1]);
}
