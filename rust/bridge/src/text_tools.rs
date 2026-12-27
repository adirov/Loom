#![forbid(unsafe_code)]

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
    if u32::try_from(text.len()).is_err() || start >= text.len() || ends.len() < 2 {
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

pub(crate) fn window(old: &[u16], new: &[u16], spaces: bool) -> LoomTextWindow {
    let found = loom_text_tools::window(old, new, spaces);
    LoomTextWindow {
        old_start: found.old.start,
        old_end: found.old.end,
        new_start: found.new.start,
        new_end: found.new.end,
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
    backwards: impl FnMut(usize, std::ops::Range<usize>) -> bool,
) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(text).ok()?;
    // Negative starts are already reached at byte zero in Swift.
    let starts: Vec<_> = starts
        .iter()
        .map(|&start| usize::try_from(start.max(0)).unwrap_or(usize::MAX))
        .collect();
    let runs = loom_text_tools::FieldTextRuns::new(text, &starts, backwards);
    let mut output = Vec::new();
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
            number(&mut output, value)?;
        }
        output.extend(run.characters);
        output.extend(units);
        output.extend(run.words);
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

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
