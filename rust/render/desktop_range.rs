use super::{
    Error, TableRange,
    desktop_counter::property,
    resources::ShapedText,
};
use loom_render::{
    page_text::{TextOutput, TextRequest},
    text::Value,
};
use std::ops::Range;

const LIMIT: i64 = 1 << 20;

pub(super) fn is_on(request: &TextRequest<'_>) -> bool {
    !matches!(property(request, 272), Value::Null)
}

fn units(request: &TextRequest<'_>) -> Result<Option<Range<i64>>, Error> {
    let Value::List(range) = property(request, 272) else {
        return Ok(None);
    };
    let &[from, to] = request.values.list(range).map_err(|_| Error::Index)? else {
        return Ok(None);
    };
    let unit = |value| request.values.integer(value).filter(|n| (-LIMIT..=LIMIT).contains(n));
    Ok(unit(from).zip(unit(to)).map(|(from, to)| from..to))
}

fn bytes(text: &str, units: &Range<i64>) -> TableRange {
    let mut chars = text.chars();
    let (mut unit, mut byte) = (0, 0);
    let mut reach = |bound| {
        while unit < bound {
            let Some(ch) = chars.next() else { break };
            unit += ch.len_utf16() as i64;
            byte += ch.len_utf8() as u32;
        }
        byte
    };
    let start = reach(units.start);
    TableRange { start, count: reach(units.end) - start }
}

pub(super) fn cut(
    request: &TextRequest<'_>,
    block: &mut ShapedText,
    output: &mut TextOutput<'_>,
) -> Result<(), Error> {
    let Some(units) = units(request)? else {
        return Ok(());
    };
    if !output.written_backgrounds().is_empty()
        || !output.written_spoilers().is_empty()
        || !output.written_quotes().is_empty()
    {
        return Ok(());
    }
    let lines = output.take_lines();
    if units.is_empty() {
        return Ok(());
    }
    let piece = block.piece(bytes(&request.text, &units), units.contains(&-1))?;
    for line in piece.lines(&lines) {
        output.line(line?)?;
    }
    block.become_piece(piece);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_counts_utf16_units_and_stops_at_the_ends_of_the_text() {
        let found = |units: Range<i64>| {
            let found = bytes("aя😀b", &units);
            (found.start, found.count)
        };
        assert_eq!(found(0..1), (0, 1));
        assert_eq!(found(1..2), (1, 2));
        assert_eq!(found(2..4), (3, 4));
        assert_eq!(found(4..5), (7, 1));
        assert_eq!(found(-1..0), (0, 0));
        assert_eq!(found(-5..90), (0, 8));
        assert_eq!(found(9..90), (8, 0));
    }
}
