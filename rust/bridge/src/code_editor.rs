#![forbid(unsafe_code)]

use crate::{FAILED_ANSWER, LoomBridgeAnswer, bytes, find, keep, with};
use loom_code_editor::preview::DevicePreset;
use loom_code_editor::{BracketSearch, CodeBuffer, CodeChange, CodeLayout, CodeMatches, CodeTyping, Move, NsRange, Point, Syntax};
use std::{
    any::Any,
    ops::Range,
    sync::{Mutex, PoisonError},
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Span {
    location: usize,
    length: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct State {
    selection: Span,
    head: usize,
    length: usize,
    lines: usize,
    undo: bool,
    redo: bool,
    change: Change,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Change {
    location: usize,
    removed: usize,
    inserted: usize,
    present: bool,
}

#[repr(C)]
pub struct Edit {
    text: LoomBridgeAnswer,
    range: Span,
    selection: Span,
    replaces: bool,
    ranged: bool,
    selects: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Row {
    line: usize,
    start: usize,
    end: usize,
    first: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Piece {
    start: usize,
    end: usize,
    x: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Brackets {
    index: usize,
    at: usize,
    depth: usize,
    step: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Device {
    width: f64,
    height: f64,
    style: u8,
    sized: bool,
}

pub fn preset(index: u8) -> DevicePreset {
    DevicePreset::ALL
        .get(usize::from(index))
        .copied()
        .unwrap_or(DevicePreset::Fit)
}

pub fn device(index: u8) -> Device {
    let preset = preset(index);
    let size = preset.size();
    let bounds = size.unwrap_or_default();
    Device {
        width: bounds.width,
        height: bounds.height,
        style: preset.frame_style() as u8,
        sized: size.is_some(),
    }
}

#[derive(Clone)]
struct Document {
    buffer: CodeBuffer,
    change: Option<CodeChange>,
}

pub const NO_EDIT: Edit = Edit {
    text: FAILED_ANSWER,
    range: Span { location: 0, length: 0 },
    selection: Span { location: 0, length: 0 },
    replaces: false,
    ranged: false,
    selects: false,
};

pub const NO_BRACKETS: Brackets = Brackets { index: 0, at: 0, depth: 0, step: 3 };

impl From<NsRange> for Span {
    fn from(range: NsRange) -> Self {
        Self { location: range.location, length: range.length }
    }
}

impl From<Range<usize>> for Span {
    fn from(range: Range<usize>) -> Self {
        Self { location: range.start, length: range.len() }
    }
}

impl From<Option<CodeChange>> for Change {
    fn from(change: Option<CodeChange>) -> Self {
        change.map_or_else(Self::default, |change| Self {
            location: change.location,
            removed: change.removed,
            inserted: change.inserted,
            present: true,
        })
    }
}

fn clamped(location: isize, length: isize, limit: usize) -> NsRange {
    let start = usize::try_from(location).unwrap_or(0).min(limit);
    NsRange::new(start, usize::try_from(length).unwrap_or(0).min(limit - start))
}

fn syntax(kind: u8) -> Syntax {
    match kind {
        0 => Syntax::Loom,
        1 => Syntax::Json,
        _ => Syntax::Plain,
    }
}

fn movement(kind: isize) -> Move {
    match kind {
        0 => Move::Left,
        1 => Move::Right,
        2 => Move::WordLeft,
        3 => Move::WordRight,
        4 => Move::LineStart,
        5 => Move::LineEnd,
        6 => Move::Start,
        _ => Move::End,
    }
}

fn state(document: &mut Document) -> State {
    let next = document.buffer.take_change();
    match (&mut document.change, next) {
        (Some(change), Some(next)) => change.join(next),
        (change, Some(_)) => *change = next,
        _ => {}
    }
    let buffer = &document.buffer;
    State {
        selection: buffer.selection().into(),
        head: buffer.head(),
        length: buffer.length(),
        lines: buffer.lines().line_count(),
        undo: buffer.can_undo(),
        redo: buffer.can_redo(),
        change: next.into(),
    }
}

pub fn on<T: Any, R: Default>(id: u64, work: impl FnOnce(&mut T) -> R) -> R {
    with(id, |kept: &Mutex<T>| work(&mut kept.lock().unwrap_or_else(PoisonError::into_inner))).unwrap_or_default()
}

fn copied<T: Any + Send + Clone>(id: u64) -> Option<LoomBridgeAnswer> {
    let copy = with(id, |kept: &Mutex<T>| kept.lock().unwrap_or_else(PoisonError::into_inner).clone())?;
    Some(keep(|_| 0, || Some(Mutex::new(copy))))
}

pub fn copy(id: u64) -> LoomBridgeAnswer {
    copied::<Document>(id)
        .or_else(|| copied::<CodeLayout>(id))
        .or_else(|| copied::<CodeMatches>(id))
        .unwrap_or(FAILED_ANSWER)
}

pub fn buffer(kind: u8, text: &str) -> LoomBridgeAnswer {
    keep(|_| 0, || Some(Mutex::new(Document { buffer: CodeBuffer::new(text, syntax(kind)), change: None })))
}

pub fn act(id: u64, action: u8, first: isize, second: isize, extending: bool, text: &str) -> State {
    on(id, |document: &mut Document| {
        let buffer = &mut document.buffer;
        let range = clamped(first, second, buffer.length());
        match action {
            1 => {
                document.change = None;
                buffer.reset(text);
            }
            2 => buffer.select(range),
            3 => buffer.move_head(range.location, extending),
            4 => buffer.move_caret(movement(first), extending),
            5 => buffer.type_text(text),
            6 => buffer.newline(),
            7 => buffer.insert(text, Some(range)),
            8 => buffer.toggle_comment(),
            9 => buffer.insert_snippet(text, Some(range)),
            10 => buffer.import_library(text),
            11 => buffer.delete(movement(first)),
            12 => buffer.undo(),
            13 => buffer.redo(),
            14 => buffer.syntax = syntax(first as u8),
            _ => {}
        }
        state(document)
    })
}

pub fn text(id: u64, start: usize, length: usize) -> LoomBridgeAnswer {
    bytes(|| {
        with(id, |kept: &Mutex<Document>| {
            let document = kept.lock().unwrap_or_else(PoisonError::into_inner);
            let part = document.buffer.units().get(start..start.checked_add(length)?)?;
            Some(String::from_utf16_lossy(part).into_bytes())
        })?
    })
}

pub fn change(id: u64) -> Change {
    on(id, |document: &mut Document| document.change.take().into())
}

fn read<R: Default>(id: u64, work: impl FnOnce(&CodeBuffer) -> R) -> R {
    on(id, |document: &mut Document| work(&document.buffer))
}

pub fn characters(id: u64) -> Span {
    read(id, |buffer| buffer.selected_characters().into())
}

pub fn unit(id: u64, clicks: usize, offset: isize) -> Span {
    read(id, |buffer| buffer.unit(clicks, clamped(offset, 0, buffer.length()).location).into())
}

pub fn content(id: u64, offset: isize) -> Span {
    read(id, |buffer| buffer.content_of_line(clamped(offset, 0, buffer.length()).location).into())
}

pub fn line(id: u64, offset: isize) -> usize {
    read(id, |buffer| buffer.lines().line(clamped(offset, 0, buffer.length()).location))
}

pub fn line_start(id: u64, line: isize) -> usize {
    read(id, |buffer| buffer.lines().offset(usize::try_from(line).unwrap_or(0)))
}

impl From<Brackets> for BracketSearch {
    fn from(search: Brackets) -> Self {
        match search.step {
            0 => Self::Start,
            1 => Self::Asks { index: search.index, at: search.at, depth: search.depth },
            2 => Self::Found(search.index, search.at),
            _ => Self::Missing,
        }
    }
}

impl From<BracketSearch> for Brackets {
    fn from(search: BracketSearch) -> Self {
        match search {
            BracketSearch::Start => Self::default(),
            BracketSearch::Asks { index, at, depth } => Self { index, at, depth, step: 1 },
            BracketSearch::Found(open, close) => Self { index: open, at: close, depth: 0, step: 2 },
            BracketSearch::Missing => NO_BRACKETS,
        }
    }
}

pub fn brackets(id: u64, search: Brackets, is_ignored: bool) -> Brackets {
    read(id, |buffer| Some(buffer.brackets(search.into(), is_ignored))).unwrap_or(BracketSearch::Missing).into()
}

pub fn text_brackets(text: &[u16], caret: isize, search: Brackets, is_ignored: bool) -> Brackets {
    let caret = clamped(caret, 0, text.len()).location;
    CodeTyping::new(text, Syntax::Loom).brackets(caret, search.into(), is_ignored).into()
}

pub fn typing(kind: u8, action: u8, text: &[u16], place: (isize, isize), typed: &str) -> Edit {
    let typing = CodeTyping::new(text, syntax(kind));
    let range = clamped(place.0, place.1, text.len());
    let edit = match action {
        0 => typing.insertion(typed, range.location),
        1 => typing.newline(range.location),
        2 => loom_code_editor::CodeEdit { range: typing.empty_pair(range.location), ..Default::default() },
        3 => typing.comment_toggle(range),
        _ => typing.library_import(typed, range),
    };
    Edit {
        replaces: edit.text.is_some(),
        ranged: edit.range.is_some(),
        selects: edit.selection.is_some(),
        range: edit.range.unwrap_or_default().into(),
        selection: edit.selection.unwrap_or_default().into(),
        text: edit.text.map_or(FAILED_ANSWER, |text| bytes(|| Some(text.into_bytes()))),
    }
}

pub fn layout(buffer: u64, width: f64, advance: f64) -> LoomBridgeAnswer {
    let made = with(buffer, |kept: &Mutex<Document>| {
        CodeLayout::new(&kept.lock().unwrap_or_else(PoisonError::into_inner).buffer, width, advance)
    });
    keep(
        |kept: &Mutex<CodeLayout>| kept.lock().map_or(0, |layout| layout.rows().len()),
        || made.map(Mutex::new),
    )
}

pub fn relayout(id: u64, buffer: u64, change: Change) -> usize {
    follow(id, buffer, change, |layout: &mut CodeLayout, change, buffer| {
        layout.replace(change, buffer);
        layout.rows().len()
    })
}

fn follow<T: Any>(id: u64, buffer: u64, change: Change, work: impl FnOnce(&mut T, CodeChange, &CodeBuffer) -> usize) -> usize {
    let change = CodeChange { location: change.location, removed: change.removed, inserted: change.inserted };
    let Some(kept) = find::<Mutex<Document>>(buffer) else { return 0 };
    let document = kept.lock().unwrap_or_else(PoisonError::into_inner);
    on(id, |kept| work(kept, change, &document.buffer))
}

pub fn row(id: u64, row: usize) -> Row {
    on(id, |layout: &mut CodeLayout| {
        layout.rows().get(row).map_or_else(Row::default, |row| Row {
            line: row.line,
            start: row.range.start,
            end: row.range.end,
            first: row.is_first,
        })
    })
}

pub fn row_at(id: u64, offset: isize, line: isize) -> usize {
    let whole = |number| usize::try_from(number).unwrap_or(0);
    on(id, |layout: &mut CodeLayout| layout.row(whole(offset), whole(line)))
}

pub fn x(id: u64, offset: isize, row: usize) -> f64 {
    on(id, |layout: &mut CodeLayout| {
        if row < layout.rows().len() { layout.x_of(usize::try_from(offset).unwrap_or(0), row) } else { 0.0 }
    })
}

pub fn offset_in_row(id: u64, row: usize, x: f64) -> usize {
    on(id, |layout: &mut CodeLayout| if row < layout.rows().len() { layout.offset_in_row(row, x) } else { 0 })
}

pub fn character(id: u64, x: f64, y: f64) -> isize {
    on(id, |layout: &mut CodeLayout| layout.character_at(Point { x, y }).map_or(-1, |offset| offset as isize))
}

fn copy_out<T: Copy>(values: impl Iterator<Item = T>, output: &mut [T]) -> usize {
    output.iter_mut().zip(values).map(|(place, value)| *place = value).count()
}

pub fn pieces(id: u64, row: usize, output: &mut [Piece]) -> usize {
    on(id, |layout: &mut CodeLayout| {
        let pieces = if row < layout.rows().len() { layout.pieces(row) } else { Vec::new() };
        copy_out(pieces.into_iter().map(|(range, x)| Piece { start: range.start, end: range.end, x }), output)
    })
}

pub fn frames(id: u64, range: (isize, isize), rows: (usize, usize), breaks: bool, output: &mut [Frame]) -> usize {
    on(id, |layout: &mut CodeLayout| {
        let frames = layout.frames(clamped(range.0, range.1, isize::MAX as usize), rows.0, rows.1, breaks);
        let frames = frames.into_iter().map(|frame| Frame { x: frame.x, y: frame.y, width: frame.width, height: frame.height });
        copy_out(frames, output)
    })
}

pub fn string(id: u64, start: usize, end: usize, output: &mut [u8]) -> usize {
    on(id, |layout: &mut CodeLayout| copy_out(layout.string(start..end).bytes(), output))
}

fn scan(mut output: &mut [u8], names: impl Iterator<Item = (u8, String)>) -> bool {
    use std::io::Write;
    for (kind, name) in names {
        let Ok(length) = u32::try_from(name.len()) else { return false };
        if output.write_all(&[kind]).is_err() || output.write_all(&length.to_le_bytes()).is_err() || output.write_all(name.as_bytes()).is_err() {
            return false;
        }
    }
    output.write_all(&[0]).is_ok()
}

pub fn colors(limit: u64, input: &[u8], output: &mut [u8]) -> bool {
    use loom_code_editor::{InlineColor, color_tokens};
    let Ok(text) = str::from_utf8(input) else { return false };
    let names = color_tokens(text, limit as usize).into_iter().map(|color| match color {
        InlineColor::Token(name) => (1, name),
        InlineColor::Hex(name) => (2, name),
    });
    scan(output, names)
}

pub fn images(limit: u64, input: &[u8], output: &mut [u8]) -> bool {
    let Ok(text) = str::from_utf8(input) else { return false };
    scan(output, loom_code_editor::image_calls(text, limit as usize).into_iter().map(|name| (1, name)))
}

pub fn matches(buffer: u64, query: &str) -> LoomBridgeAnswer {
    let made = with(buffer, |kept: &Mutex<Document>| {
        CodeMatches::new(query, &kept.lock().unwrap_or_else(PoisonError::into_inner).buffer)
    });
    keep(
        |kept: &Mutex<CodeMatches>| kept.lock().map_or(0, |matches| matches.ranges().len()),
        || made.map(Mutex::new),
    )
}

pub fn rematch(id: u64, buffer: u64, change: Change) -> usize {
    follow(id, buffer, change, |matches: &mut CodeMatches, change, buffer| {
        matches.replace(change, buffer);
        matches.ranges().len()
    })
}

pub fn ranges(id: u64, output: &mut [Span]) -> usize {
    on(id, |matches: &mut CodeMatches| copy_out(matches.ranges().iter().map(|&range| range.into()), output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DONE, free};

    #[test]
    fn preview_device_ids_round_trip_and_unknown_ids_fit_the_pane() {
        for expected in DevicePreset::ALL {
            let id = expected as u8;
            assert_eq!(preset(id), expected);
            let info = device(id);
            assert_eq!(info.style, expected.frame_style() as u8);
            assert_eq!(
                info.sized.then_some((info.width, info.height)),
                expected.size().map(|s| (s.width, s.height))
            );
        }
        assert_eq!(preset(u8::MAX), DevicePreset::Fit);
    }

    #[test]
    fn a_copy_keeps_its_own_text() {
        let first = buffer(2, "one").id;
        let second = copy(first).id;
        act(second, 7, 0, 3, false, "漢🏽");
        assert_eq!((act(first, 0, 0, 0, false, "").length, act(second, 0, 0, 0, false, "").length), (3, 3));
        assert!(change(second).present && !change(second).present && !change(first).present);
        assert!(free(first) && free(second));
        assert_eq!(copy(first).state, FAILED_ANSWER.state);
    }

    #[test]
    fn places_outside_the_text_are_moved_into_it() {
        let id = buffer(0, "ab\ncd").id;
        let state = act(id, 2, isize::MAX, isize::MAX, false, "");
        assert_eq!((state.selection.location, state.selection.length, state.lines), (5, 0, 2));
        assert_eq!(act(id, 2, -4, isize::MAX, false, "").selection.length, 5);
        assert_eq!((line(id, -1), line(id, 99), line_start(id, -1), line_start(id, 99)), (1, 2, 0, 3));
        assert_eq!((unit(id, 3, 99).location, content(id, -7).length), (3, 2));
        let rows = layout(id, 700.0, 7.0).id;
        assert_eq!((row(rows, 1).start, row(rows, 2).line, x(rows, 99, 1), x(rows, 0, 9)), (3, 0, 14.0, 0.0));
        assert_eq!((character(rows, 1.0, 99.0), offset_in_row(rows, 9, 1.0), pieces(rows, 9, &mut [])), (-1, 0, 0));
        assert!(free(id) && free(rows));
    }

    #[test]
    fn resetting_a_document_discards_unread_edits() {
        let id = buffer(0, "before").id;
        act(id, 7, 6, 0, false, "!");
        act(id, 1, 0, 0, false, "x");
        assert!(!change(id).present);
        act(id, 7, 1, 0, false, "y");
        let next = change(id);
        assert_eq!((next.location, next.removed, next.inserted), (1, 0, 1));
        assert!(free(id));
    }

    #[test]
    fn a_freed_object_answers_with_nothing() {
        let id = buffer(0, "()").id;
        let asked = brackets(id, Brackets::default(), false);
        assert_eq!((asked.step, brackets(id, brackets(id, asked, false), false)), (1, Brackets { index: 0, at: 1, depth: 0, step: 2 }));
        assert_eq!(brackets(id, asked, true).step, 3);
        assert_eq!(brackets(id, Brackets { index: 9, at: usize::MAX, depth: 1, step: 1 }, false).step, 3);
        assert_eq!(brackets(id, Brackets { at: usize::MAX, ..asked }, false), NO_BRACKETS);
        assert_eq!(brackets(id, Brackets { depth: usize::MAX, ..asked }, false), NO_BRACKETS);
        assert!(free(id));
        assert_eq!((act(id, 5, 0, 0, false, "x").length, brackets(id, Brackets::default(), false).step), (0, 3));
        assert!([layout(id, 9.0, 1.0), matches(id, "x"), text(id, 0, 0)].iter().all(|answer| answer.state != DONE));
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MapInfo {
    lines: usize,
    height: usize,
    pixel_width: usize,
    pixel_height: usize,
    scale_x: f64,
    scale_y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MapBar {
    frame: Frame,
    role: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MapLayout {
    lines: usize,
    width: f64,
    height: f64,
    scale: f64,
    content: f64,
}

impl From<loom_code_editor::Rect> for Frame {
    fn from(rect: loom_code_editor::Rect) -> Self {
        Self { x: rect.x, y: rect.y, width: rect.width, height: rect.height }
    }
}

pub fn map_info(text: &str, width: f64) -> MapInfo {
    let raster = loom_code_editor::Raster::new(text, width);
    MapInfo {
        lines: raster.line_count,
        height: raster.logical_height,
        pixel_width: raster.pixel_width,
        pixel_height: raster.pixel_height,
        scale_x: raster.scale_x,
        scale_y: raster.scale_y(),
    }
}

pub fn map_rows(text: &str, width: f64, bars: &mut [MapBar]) -> usize {
    let raster = loom_code_editor::Raster::new(text, width);
    if bars.len() < raster.line_count { return 0; }
    let mut count = 0;
    raster.for_each_row(|rect, role| {
        bars[count] = MapBar { frame: rect.into(), role: role as u8 };
        count += 1;
    });
    count
}

impl MapLayout {
    pub fn new(lines: usize, width: f64, height: f64) -> Self {
        let layout = loom_code_editor::MinimapLayout::new(lines, loom_code_editor::Size { width, height });
        Self { lines, width, height, scale: layout.scale_y, content: layout.content_height }
    }

    fn layout(self) -> loom_code_editor::MinimapLayout {
        let bounds = loom_code_editor::Size { width: self.width, height: self.height };
        loom_code_editor::MinimapLayout::new(self.lines, bounds)
    }

    pub fn diagnostic(self, line: usize) -> Frame {
        self.layout().diagnostic_rect(line).map(Frame::from).unwrap_or_default()
    }

    pub fn slider(self, height: f64, rect: Frame) -> Frame {
        self.layout().slider_rect(height, loom_code_editor::Rect::new(rect.x, rect.y, rect.width, rect.height)).into()
    }

    pub fn offset(self, y: f64, height: f64, visible: f64) -> f64 {
        self.layout().scroll_offset(y, height, visible)
    }
}

#[cfg(not(feature = "language-server"))]
#[path = "../../tools/src/editor_window/palette.rs"]
pub mod palette;
#[cfg(feature = "language-server")]
pub use loom_tools::editor_window as palette;

pub fn chrome(dark: bool) -> LoomBridgeAnswer {
    use loom_compiler::{Record, Value, json};
    bytes(|| {
        let mut colors = Record::empty();
        for (name, color) in palette::chrome_colors(dark) {
            let mut value = Record::empty();
            value.set("hex", Value::Int(color.hex as i64));
            value.set("alpha", Value::Double(color.alpha));
            colors.set(name, Value::Record(value));
        }
        let mut text = String::new();
        json::write_value(&Value::Record(colors), &mut text);
        Some(text.into_bytes())
    })
}

pub fn format_hex(r: f64, g: f64, b: f64, alpha: f64) -> LoomBridgeAnswer {
    bytes(|| Some(palette::format_hex(r, g, b, alpha).into_bytes()))
}

pub const INVALID_COLOR: palette::ColorValue = palette::ColorValue::with_alpha(0, -1.);

#[cfg(not(feature = "language-server"))]
#[allow(dead_code, unused_imports)]
#[path = "../../tools/src/preview/swift.rs"]
pub(crate) mod swift;
#[cfg(not(feature = "language-server"))]
use swift::double_description;
#[cfg(not(feature = "language-server"))]
#[allow(dead_code)]
#[path = "../../tools/src/editor_window/literal_prefix.rs"]
mod literals;
#[cfg(feature = "language-server")]
use loom_tools::editor_window as literals;

pub fn literal(limit: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| literals::packet_literal(input, limit.try_into().ok()?))
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LineInfo {
    count: usize,
    length: usize,
    non_ascii: bool,
}

pub fn line_starts(text: &str, starts: &mut [usize]) -> LineInfo {
    let mut count = 0;
    let (length, non_ascii) = loom_code_editor::LineOffsetIndex::scan(text.encode_utf16(), |start| {
        if let Some(out) = starts.get_mut(count) {
            *out = start;
        }
        count += 1;
    });
    LineInfo { count, length, non_ascii }
}

pub fn line_edit(starts: &mut [usize], length: usize, range: Span, replacement: &str, new_length: usize) -> LineInfo {
    let range = NsRange::new(range.location, range.length);
    let Some(non_ascii) = loom_code_editor::LineOffsetIndex::adjust(starts, length, range, replacement.encode_utf16(), new_length) else {
        return LineInfo::default();
    };
    LineInfo { count: starts.len(), length: new_length, non_ascii }
}
