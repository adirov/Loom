#![forbid(unsafe_code)]

use loom_runtime::controls::text_drop;

pub fn dragged(start: isize, count: usize) -> Option<std::ops::Range<usize>> {
    let start = usize::try_from(start).ok()?;
    Some(start..start.checked_add(count)?)
}

pub fn follow_drag(start: usize, count: usize, location: usize, length: usize, delta: isize) -> Option<isize> {
    let old = length.checked_add_signed(delta.checked_neg()?)?;
    let edited = location..location.checked_add(old)?;
    let next = text_drop::follow(start..start.checked_add(count)?, &edited, length)?;
    isize::try_from(next.start).ok()
}

pub(crate) fn links(text: &[u16], answer: &mut [u32]) -> bool {
    let Some((count, ends)) = answer.split_first_mut() else {
        return false;
    };
    if u32::try_from(text.len()).is_err() {
        return false;
    }
    write_links(text, 0, count, ends, usize::MAX);
    true
}

fn write_links(
    text: &[u16],
    start: usize,
    count: &mut u32,
    ends: &mut [u32],
    limit: usize,
) -> usize {
    let mut places = ends.as_chunks_mut::<2>().0.iter_mut();
    *count = 0;
    start
        + loom_text_tools::link_batch(&text[start..], limit, |link| {
            if let Some(place) = places.next() {
                *place = [(start + link.start) as u32, (start + link.end) as u32];
            }
            *count += 1;
        })
}

pub(crate) fn link_batch(text: &[u16], start: usize, answer: &mut [u32]) -> usize {
    let Some((count, ends)) = answer.split_first_mut() else {
        return 0;
    };
    if u32::try_from(text.len()).is_err() || start > text.len() {
        return 0;
    }
    if start == text.len() {
        *count = 0;
        return start;
    }
    if ends.len() < 2 {
        return 0;
    }
    write_links(text, start, count, ends, ends.len() / 2)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomTextWindow {
    old_start: usize,
    old_end: usize,
    new_start: usize,
    new_end: usize,
}

impl From<loom_text_tools::Window> for LoomTextWindow {
    fn from(found: loom_text_tools::Window) -> Self {
        Self {
            old_start: found.old.start,
            old_end: found.old.end,
            new_start: found.new.start,
            new_end: found.new.end,
        }
    }
}

impl From<LoomTextWindow> for loom_text_tools::Window {
    fn from(window: LoomTextWindow) -> Self {
        Self {
            old: window.old_start..window.old_end,
            new: window.new_start..window.new_end,
        }
    }
}

pub(crate) fn mark_ranges(
    total: usize,
    requested: (isize, isize),
    fallback: (usize, usize),
    inserted: usize,
    clause: (isize, isize),
) -> LoomTextWindow {
    let bounded = |(start, count): (isize, isize), limit: usize| {
        let start = (start.max(0) as usize).min(limit);
        (start, (count.max(0) as usize).min(limit - start))
    };
    let (old_start, length) = if requested.0 == isize::MAX { fallback } else { bounded(requested, total) };
    let (offset, span) = bounded(clause, inserted);
    let new_start = old_start.saturating_add(offset);
    LoomTextWindow {
        old_start,
        old_end: old_start.saturating_add(length),
        new_start,
        new_end: new_start.saturating_add(span),
    }
}

pub(crate) fn pairs(
    old: &[u16],
    new: &[u16],
    part: LoomTextWindow,
    whole: bool,
    matches: &mut [u32],
) -> bool {
    if u32::try_from(old.len().max(new.len())).is_err() {
        return false;
    }
    let window = loom_text_tools::Window {
        old: part.old_start..part.old_end,
        new: part.new_start..part.new_end,
    };
    if old.get(window.old.clone()).is_none()
        || new.get(window.new.clone()).is_none()
        || matches.len() != window.old.len()
    {
        return false;
    }
    let found = if whole {
        if window.old != (0..old.len()) || window.new != (0..new.len()) {
            return false;
        }
        loom_text_tools::pairs(old, new)
    } else {
        loom_text_tools::pairs_in(old, new, &window)
    };
    for run in found.runs() {
        let start = run.old as usize - window.old.start;
        for (i, slot) in matches[start..start + run.count as usize]
            .iter_mut()
            .enumerate()
        {
            *slot = run.new + i as u32 + 1;
        }
    }
    true
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LoomPieceGlyph {
    index: i64,
    x: f64,
    advance: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LoomPieceSpan {
    start: usize,
    end: usize,
    left: f64,
    right: f64,
}

pub(crate) fn piece(
    glyphs: &[LoomPieceGlyph],
    range: std::ops::Range<i64>,
    slabs: bool,
    token: bool,
    edge: f64,
    spans: &mut [LoomPieceSpan],
) -> usize {
    if range.is_empty() || glyphs.is_empty() || spans.len() < glyphs.len() {
        return 0;
    }
    let mut count = 0;
    if slabs {
        let mut owners: Vec<_> = glyphs.iter().filter(|g| g.advance > 0.).collect();
        owners.sort_by(|a, b| a.x.total_cmp(&b.x));
        for (i, g) in owners
            .iter()
            .enumerate()
            .filter(|(_, g)| range.contains(&g.index))
        {
            let left = if i == 0 { -edge } else { g.x };
            let right = owners.get(i + 1).map_or(edge, |g| g.x);
            if count != 0 && spans[count - 1].right == left {
                spans[count - 1].right = right;
            } else {
                spans[count] = LoomPieceSpan {
                    left,
                    right,
                    ..Default::default()
                };
                count += 1;
            }
        }
    } else if token {
        if range.contains(&-1) {
            spans[0] = LoomPieceSpan {
                end: glyphs.len(),
                ..Default::default()
            };
            count = 1;
        }
    } else {
        for (i, g) in glyphs.iter().enumerate() {
            if !range.contains(&g.index) {
                continue;
            }
            if count != 0 && spans[count - 1].end == i {
                spans[count - 1].end += 1;
            } else {
                spans[count] = LoomPieceSpan {
                    start: i,
                    end: i + 1,
                    ..Default::default()
                };
                count += 1;
            }
        }
    }
    count
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct LoomPieceClip {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

pub(crate) fn piece_clip(
    left: f64,
    right: f64,
    edge: f64,
    origin: f64,
    scale: f64,
    offset: f64,
    inverse: f64,
    underline: bool,
    y: f64,
    height: f64,
) -> LoomPieceClip {
    let snap = |x: f64| {
        let position = origin + x;
        let target = if underline { x } else { position };
        if target.abs() >= edge {
            return position;
        }
        let device = scale * position + offset;
        position + (device.round() - device) * inverse
    };
    let x = snap(left);
    LoomPieceClip {
        x,
        width: snap(right) - x,
        y: if underline { y } else { -edge },
        height: if underline { height } else { edge * 2. },
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LoomTextEditMark {
    offset: i64,
    length: i64,
    replacement_start: usize,
    replacement_end: usize,
}

fn number(output: &mut Vec<u8>, value: usize) -> Option<()> {
    output.extend(u32::try_from(value).ok()?.to_le_bytes());
    Some(())
}

pub(crate) fn edits(
    text: &[u8],
    marks: &[LoomTextEditMark],
    replacements: &[u8],
) -> Option<Vec<u8>> {
    use loom_text_tools::{TextEdits, TextMark};
    if text.len() > TextEdits::MAX_BYTES || marks.len() > TextEdits::MAX_MARKS {
        return None;
    }
    let text = std::str::from_utf8(text).ok()?;
    let replacements = std::str::from_utf8(replacements).ok()?;
    let marks = marks
        .iter()
        .map(|mark| {
            let replacement = if mark.replacement_end < mark.replacement_start {
                None
            } else {
                Some(replacements.get(mark.replacement_start..mark.replacement_end)?)
            };
            Some(TextMark {
                offset: mark.offset,
                length: mark.length,
                replacement,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let edits = TextEdits::new(text, &marks)?;
    let mut output = Vec::with_capacity(4 * (1 + edits.units.len() + 2 * edits.ranges.len()));
    number(&mut output, edits.units.len())?;
    for unit in edits.units {
        number(&mut output, unit.into())?;
    }
    for range in edits.ranges {
        match range {
            Some(range) => {
                number(&mut output, range.start)?;
                number(&mut output, range.end)?;
            }
            None => output.extend([255; 8]),
        }
    }
    Some(output)
}

pub(crate) fn field_runs(
    text: &[u8],
    starts: &[i64],
    backwards: &[i64],
) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(text).ok()?;
    // Negative starts are already reached at byte zero in Swift.
    let starts: Vec<_> = starts
        .iter()
        .map(|&start| usize::try_from(start.max(0)).unwrap_or(usize::MAX))
        .collect();
    let mut backwards = backwards
        .iter()
        .map(|&byte| usize::try_from(byte).unwrap_or(0))
        .peekable();
    let runs = loom_text_tools::FieldTextRuns::new(text, &starts, |_, bytes| {
        while backwards.next_if(|&byte| byte < bytes.start).is_some() {}
        backwards.next_if_eq(&bytes.start).is_some()
    });
    let mut output = Vec::new();
    write_field_runs(&mut output, &runs)?;
    Some(output)
}

pub(crate) fn write_field_runs(output: &mut Vec<u8>, runs: &loom_text_tools::FieldTextRuns) -> Option<()> {
    for (index, run) in runs.runs().enumerate() {
        let (offset, units) = runs.run_units(index)?;
        for value in [
            run.line,
            run.bytes.start,
            run.bytes.end,
            offset,
            usize::from(run.joins_previous)
                | (usize::from(run.is_backwards) << 1)
                | (usize::from(run.ends_with_break) << 2),
            run.characters.len(),
            run.words.len(),
        ] {
            number(output, value)?;
        }
        output.extend(run.characters);
        output.extend(units);
        output.extend(run.words);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_follows_the_old_range_of_an_edit() {
        assert_eq!(follow_drag(4, 3, 0, 2, 2), Some(6));
        assert_eq!(follow_drag(4, 3, 1, 0, -2), Some(2));
        assert_eq!(follow_drag(4, 3, 3, 1, -1), None);
        assert_eq!(follow_drag(4, 3, 0, 1, 2), None);
        assert_eq!(follow_drag(4, 3, 0, 0, isize::MIN), None);
    }

    #[test]
    fn a_mark_replaces_the_fallback_or_clamped_request_and_keeps_the_clause_inside() {
        let absent = (isize::MAX, 0);
        let ranges = |requested, clause| {
            let r = mark_ranges(12, requested, (3, 5), 4, clause);
            (r.old_start..r.old_end, r.new_start..r.new_end)
        };
        assert_eq!(ranges(absent, absent), (3..8, 7..7));
        assert_eq!(ranges((10, 7), (1, 8)), (10..12, 11..14));
        assert_eq!(ranges((-2, 1), (-1, 2)), (0..1, 0..2));
        assert_eq!(ranges((15, -1), (2, -3)), (12..12, 14..14));
    }

    #[test]
    fn piece_keeps_disjoint_glyphs_tokens_and_joined_edges() {
        let mut glyphs = [3, 0, 1, 4, 2].map(|index| LoomPieceGlyph {
            index,
            x: (4 - index) as f64 * 10.,
            advance: 10.,
        });
        let mut spans = [LoomPieceSpan::default(); 5];
        assert_eq!(piece(&glyphs, 0..3, false, false, 100., &mut spans), 2);
        assert_eq!((spans[0].start, spans[0].end), (1, 3));
        assert_eq!((spans[1].start, spans[1].end), (4, 5));
        assert_eq!(piece(&glyphs, 0..3, false, true, 100., &mut spans), 0);
        assert_eq!(piece(&glyphs, -1..0, false, true, 100., &mut spans), 1);
        assert_eq!((spans[0].start, spans[0].end), (0, 5));
        glyphs[4].advance = 0.;
        assert_eq!(piece(&glyphs, 0..2, true, false, 100., &mut spans), 1);
        assert_eq!((spans[0].left, spans[0].right), (30., 100.));
        assert_eq!(piece(&glyphs, 2..5, true, false, 100., &mut spans), 1);
        assert_eq!((spans[0].left, spans[0].right), (-100., 30.));
        assert_eq!(piece(&glyphs, 0..3, true, false, 100., &mut spans[..2]), 0);
    }

    #[test]
    fn piece_snaps_in_device_space_without_closing_the_outer_slab() {
        let clip = piece_clip(-100., 2.25, 100., 1., 2., 0., 0.5, true, 15., 1.);
        assert_eq!((clip.x, clip.width), (-99., 102.5));
        assert_eq!((clip.y, clip.height), (15., 1.));
        let clip = piece_clip(-2.25, 100., 100., 0., 2., 0., 0.5, false, 0., 0.);
        assert_eq!((clip.x, clip.width), (-2.5, 102.5));
        assert_eq!((clip.y, clip.height), (-100., 200.));
    }

    #[test]
    fn matching_a_range_keeps_zero_distinct_from_an_unpaired_letter() {
        let old: Vec<_> = "old a b".encode_utf16().collect();
        let new: Vec<_> = "a b".encode_utf16().collect();
        let part = LoomTextWindow {
            old_start: 4,
            old_end: 7,
            new_start: 0,
            new_end: 3,
        };
        let mut matches = [0; 3];
        assert!(!pairs(&old, &new, part, false, &mut matches[..2]));
        assert!(pairs(&old, &new, part, false, &mut matches));
        assert_eq!(matches, [1, 0, 3]);
    }

    #[test]
    fn a_batch_finishes_the_word_and_keeps_absolute_offsets() {
        let text: Vec<_> = "(a.de)(b.de) c.de".encode_utf16().collect();
        let mut one = [0; 3];
        let end = link_batch(&text, 0, &mut one);
        assert_eq!((end, one), (12, [2, 1, 5]));
        let mut both = [0; 5];
        assert_eq!(link_batch(&text[..end], 0, &mut both), end);
        assert_eq!(both, [2, 1, 5, 7, 11]);
        assert_eq!(link_batch(&text, end, &mut one), text.len());
        assert_eq!(one, [1, 13, 17]);
    }

    #[test]
    fn a_batch_at_the_text_end_keeps_the_terminal_offset() {
        let text: Vec<_> = "word".encode_utf16().collect();
        let mut answer = [u32::MAX; 3];
        assert_eq!(link_batch(&text, text.len(), &mut answer), text.len());
        assert_eq!(answer[0], 0);
    }

    #[test]
    fn the_number_of_links_comes_first_and_the_links_that_fit() {
        let text: Vec<u16> = "a.de (b.de) c.de".encode_utf16().collect();
        for (room, expected) in [
            (1, vec![3]),
            (4, vec![3, 0, 4, 0]),
            (7, vec![3, 0, 4, 6, 10, 12, 16]),
            (9, vec![3, 0, 4, 6, 10, 12, 16, 0, 0]),
        ] {
            let mut answer = vec![0; room];
            assert!(links(&text, &mut answer));
            assert_eq!(answer, expected);
        }
        assert!(!links(&text, &mut []));
    }
}
