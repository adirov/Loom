use super::super::resources::{LineGrid, Row};
use crate::desktop::text;
use loom_render::{
    Frame,
    drawing::Ink,
    list::{Picture, TextLine},
    page_text::{
        LINE_BREAKS, TextOutput,
        caret_places::{CaretPlaces, FieldText},
        field::TextEdit,
        field_display::{FieldInks, FieldPaint},
        field_drag::FieldRoom,
        field_geometry::{FieldBytes, FieldLayout, Line, Placement, ShapedField},
        field_speech::FieldSpeech,
    },
    runtime::{Align, Bindings, DisplayLayer, Op, PageLayout, Point, Rgba, Size, SpokenField},
    search_icon::IconMark,
};
use icu_segmenter::{GraphemeClusterSegmenter, WordSegmenter};
use loom_render::page_text::typing::Caret;
use loom_bridge::{GlyphEdges, InstanceId, Letter, Row as TypedRow, Rows, TypingHost};
use std::{
    cell::{Cell, RefCell},
    ops::{Range, RangeInclusive},
};

struct Laid {
    page: u64,
    field: InstanceId,
    area: Frame,
    align: Align,
    rows: Vec<TextLine>,
    typed: Option<(String, usize)>,
    room: Option<FieldRoom>,
}

const LAID_FIELDS: usize = 64;

thread_local! {
    static LAID: RefCell<Vec<Laid>> = const { RefCell::new(Vec::new()) };
    static ROOM: Cell<Option<(InstanceId, FieldRoom)>> = const { Cell::new(None) };
}

pub(in crate::desktop) fn clusters(text: &str) -> Vec<usize> {
    GraphemeClusterSegmenter::new().segment_str(text).skip(1).collect()
}

pub(in crate::desktop) fn words(text: &str) -> Vec<usize> {
    let mut units = 0;
    let mut letters = text.char_indices().peekable();
    WordSegmenter::new_dictionary(Default::default())
        .segment_str(text)
        .map(|cut| {
            while let Some((_, letter)) = letters.next_if(|&(at, _)| at < cut) {
                units += letter.len_utf16();
            }
            units
        })
        .collect()
}

impl Laid {
    fn keep(self) {
        LAID.with_borrow_mut(|fields| {
            fields.retain(|laid| (laid.page, laid.field) != (self.page, self.field));
            if fields.len() == LAID_FIELDS {
                fields.remove(0);
            }
            fields.push(self);
        });
    }

    fn find<T>(layout: &PageLayout, field: InstanceId, read: impl FnOnce(&Self) -> Option<T>) -> Option<T> {
        LAID.with_borrow(|fields| {
            let laid = fields.iter().find(|laid| (laid.page, laid.field) == (layout.serial(), field))?;
            read(laid)
        })
    }

    fn focused<T>(layout: &PageLayout, read: impl FnOnce(&Self, &str, usize) -> Option<T>) -> Option<T> {
        let (_, active) = layout.focused_field()?;
        Self::find(layout, active.identity, |laid| match &laid.typed {
            Some((shown, prefix)) => read(laid, shown, *prefix),
            None => read(laid, &(active.prefix.clone() + active.edit.text()), active.prefix.len()),
        })
    }

    fn all_rows(&self, shown: &str, prefix: usize) -> Rows {
        let rows = (0..self.rows.len()).map(|row| self.row(row, shown, prefix).0).collect();
        Rows { rows, area: self.area }
    }

    fn top(&self, row: usize) -> f64 {
        f64::from(self.rows[row].baseline - text::loom_text_ascent(self.rows[row].block))
    }

    fn height(&self) -> f64 {
        self.rows.first().map_or(0., |row| f64::from(text::loom_text_ascent(row.block)) + f64::from(text::loom_text_descent(row.block)))
    }

    fn row(&self, row: usize, shown: &str, prefix: usize) -> (TypedRow, Vec<Letter>, bool) {
        let lines = typed_lines(&self.rows[row..self.rows.len().min(row + 2)], self.area);
        let (units, letters) = lay(shown, prefix, self.rows[row], lines[0].start..lines[0].end);
        let continued = lines.get(1).is_some_and(|next| next.start == lines[0].end)
            && !shown
                .get(..lines[0].end)
                .is_some_and(|before| before.ends_with(LINE_BREAKS));
        let right_to_left = letters.first().is_some_and(|letter| letter.rtl);
        let places = CaretPlaces::new(&letters, right_to_left, continued);
        (
            TypedRow {
                units,
                y: self.top(row),
                height: self.height(),
                right_to_left,
                places,
            },
            letters,
            continued,
        )
    }
}

pub(in crate::desktop) fn laid_rows(layout: &PageLayout) -> Rows {
    Laid::focused(layout, |laid, shown, prefix| Some(laid.all_rows(shown, prefix))).unwrap_or_default()
}

pub(in crate::desktop) fn laid_spot(
    layout: &PageLayout,
    point: Point,
    word: bool,
) -> Option<Caret> {
    Laid::focused(layout, |laid, shown, prefix| {
        let distance = |row: &usize| (laid.top(*row) + laid.height() / 2. - point.y).abs();
        let nearest = (0..laid.rows.len()).min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
        let (row, letters, continued) = laid.row(nearest, shown, prefix);
        let is_over = |letter: &&Letter| (letter.leading.min(letter.trailing)..letter.leading.max(letter.trailing)).contains(&point.x);
        if word && let Some(letter) = letters.iter().find(is_over) {
            return Some(Caret {
                index: letter.start,
                upstream: false,
            });
        }
        let end = row.units.end;
        let offset = Rows { rows: vec![row], area: laid.area }.caret_at(point)?;
        let wraps = continued && offset == end;
        if word
            && wraps
            && let Some(letter) = letters.last()
        {
            return Some(Caret {
                index: letter.start,
                upstream: false,
            });
        }
        Some(Caret {
            index: offset,
            upstream: wraps && !word,
        })
    })
}

pub(in crate::desktop) fn laid_room(layout: &PageLayout) -> Option<FieldRoom> {
    Laid::focused(layout, |laid, _, _| {
        let FieldRoom { placement, .. } = laid.room?;
        let Placement { area, clip, .. } = placement;
        let area = Frame { x: laid.area.x + area.x - clip.x, y: laid.area.y + area.y - clip.y, ..area };
        Some(FieldRoom { placement: Placement { area, ..placement }, ..laid.room? })
    })
}

fn lay(shown: &str, prefix: usize, row: TextLine, bytes: Range<usize>) -> (Range<usize>, Vec<Letter>) {
    let end = shown.len();
    let start = bytes.start.clamp(prefix, end);
    let line = shown.get(start..bytes.end.clamp(start, end)).unwrap_or_default();
    let line = line.trim_end_matches(LINE_BREAKS);
    let last = start + line.len();
    let units = shown.get(prefix..start).map_or(0, |before| before.encode_utf16().count());
    let unit = |byte: usize| units + line[..byte - start].encode_utf16().count();
    let x = |byte: usize| f64::from(row.x + text::loom_text_x(row.block, row.line, byte as u32));
    let mut at = start;
    let letters = clusters(line)
        .into_iter()
        .map(|next| {
            let next = start + next;
            let glyph = text::loom_text_glyph(row.block, row.line, at as u32);
            let following = (next < last)
                .then(|| text::loom_text_glyph(row.block, row.line, next as u32).start as usize);
            let edges = GlyphEdges {
                byte: glyph.start as usize,
                left: f64::from(row.x + glyph.left),
                right: f64::from(row.x + glyph.right),
                rtl: glyph.backwards,
                count: glyph.glyphs as usize,
            };
            let letter = Letter::from_glyph(unit(at)..unit(next), at, [x(at), x(next)], edges, following);
            at = next;
            letter
        })
        .collect();
    (unit(start)..unit(last), letters)
}

const MISSPELLED: Rgba = [1., 59. / 255., 48. / 255., 1.];
const MISSPELLED_DARK: Rgba = [1., 69. / 255., 58. / 255., 1.];

pub(in crate::desktop) struct Shape<'a> {
    rows: &'a [TextLine],
    text: FieldText<'a>,
}

impl<'a> Shape<'a> {
    pub(in crate::desktop) fn new(rows: &'a [TextLine], lines: &'a [Line], prefix: &'a str, edit: &'a TextEdit) -> Self {
        Self { rows, text: FieldText { prefix, edit, lines } }
    }

    fn layout(&self, area: Frame, align: Align) -> Option<FieldLayout<'_, Self>> {
        let FieldText { prefix, edit, lines } = self.text;
        let first = self.rows.first()?;
        let hint = prefix.is_empty() && edit.text().is_empty();
        Some(FieldLayout {
            edit,
            bytes: FieldBytes::Plain { prefix: prefix.len() },
            shape: self,
            lines,
            placement: Placement { area, clip: area, left: area.x, top: 0., hang: 0., text_width: area.width, overflow: 0. },
            ascent: text::loom_text_ascent(first.block).into(),
            descent: text::loom_text_descent(first.block).into(),
            hint_at_end: hint && align == Align::End,
            wraps: edit.multiline,
            spot: None,
        })
    }
}

fn typed_rows<'a>(layout: &PageLayout, layer: &DisplayLayer, rows: &'a [TextLine]) -> &'a [TextLine] {
    if layout.layout.tree.n(layer.element).kind == loom_render::Kind::TokenField {
        &rows[rows.partition_point(|row| row.tint.is_some())..]
    } else {
        rows
    }
}

fn typed_lines(rows: &[TextLine], area: Frame) -> Vec<Line> {
    let line = |row: &TextLine| {
        let [left, right] = [-f32::MAX, f32::MAX].map(|x| text::loom_text_byte(row.block, row.line, x) as usize);
        Line { start: left.min(right), end: left.max(right), lead: f64::from(row.x) - area.x, baseline: row.baseline.into() }
    };
    rows.iter().map(line).collect()
}

impl ShapedField for Shape<'_> {
    fn glyph_x(&self, line: usize, byte: usize) -> f64 {
        let row = self.rows[line];
        text::loom_text_x(row.block, row.line, byte as u32).into()
    }

    fn byte_at(&self, line: usize, x: f64) -> usize {
        let row = self.rows[line];
        text::loom_text_byte(row.block, row.line, x as f32) as usize
    }

    fn width(&self, line: usize, _: usize) -> f64 {
        let row = self.rows[line];
        text::loom_text_line_width(row.block, row.line).into()
    }

    fn caret_places(&self, line: usize) -> Option<CaretPlaces> {
        if !self.rows.iter().any(|row| text::loom_text_right_to_left(row.block, row.line)) {
            return None;
        }
        let glyph = |byte| text::batch::glyph_edges(self.rows[line], byte);
        self.text.caret_places(line, |byte| self.glyph_x(line, byte), glyph)
    }

    fn is_right_to_left(&self, line: usize) -> bool {
        self.text.is_right_to_left(line)
    }

    fn is_backwards(&self, line: usize, byte: usize) -> bool {
        let row = self.rows[line];
        text::loom_text_right_to_left(row.block, row.line) && text::batch::glyph_edges(row, byte).rtl
    }

    fn extents(&self, line: usize, bytes: Range<usize>, mut emit: impl FnMut(RangeInclusive<f64>)) {
        let row = self.rows[line];
        let (start, end) = (bytes.start as u32, bytes.end as u32);
        for i in 0..text::loom_text_extents(row.block, row.line, start, end) {
            let edge = |right| {
                f64::from(text::loom_text_extent_edge(
                    row.block, row.line, start, end, i, right,
                ))
            };
            emit(edge(false)..=edge(true));
        }
    }
}

pub(in crate::desktop) fn shift(
    output: &mut TextOutput<'_>,
    area: Frame,
    size: Size,
    block: u32,
    rows: &[Row],
    grid: &LineGrid,
    has_suffix: bool,
) -> [f64; 2] {
    let Some(active) = output.active_field() else {
        return [0.; 2];
    };
    let (mut lines, mut drawn) = (Vec::with_capacity(rows.len()), Vec::with_capacity(rows.len()));
    for (index, row) in rows.iter().enumerate() {
        let (start, baseline) = (row.bytes.start as usize, grid.baseline(index));
        lines.push(Line { start, end: start + row.bytes.count as usize, lead: 0., baseline });
        drawn.push(TextLine { block, line: index as u32, x: 0., baseline: baseline as f32, scale: 1., opacity: 1., tint: None });
    }
    let height = [text::loom_text_ascent(block), text::loom_text_descent(block)].map(f64::from);
    let shape = Shape::new(&drawn, &lines, &active.prefix, &active.edit);
    let room = output.field_shift(area, size, &shape, &lines, height, has_suffix);
    ROOM.set(room.map(|room| (active.identity, room)));
    room.map_or([0.; 2], |room| room.view)
}

pub(super) fn typed_area(
    resources: &dyn Bindings,
    layer: &DisplayLayer,
    frame: Frame,
    images: &[Picture],
    icons: &[IconMark],
    shift: f64,
) -> Option<Frame> {
    let tokens = resources.token_field(layer.instance).map(|tokens| tokens.editor);
    let area = tokens.or_else(|| loom_render::page_text::field_clip(resources.layout()?, layer, frame, images, icons))?;
    Some(Frame { x: area.x + shift, ..area })
}

pub(in crate::desktop) fn speech(resources: &dyn Bindings, layer: &DisplayLayer, glyphs: Op, field: &SpokenField<'_>) -> Option<FieldSpeech> {
    let Op::Text { frame, color, align } = glyphs else {
        return None;
    };
    let (rows, images, icons) = (
        resources.text(layer, frame, color, align).ok()?,
        resources.attachments(layer).ok()?,
        resources.text_icons(layer).ok()?,
    );
    let shift = resources.search_shift(layer).ok()?;
    let area = typed_area(resources, layer, frame, images, icons, shift)?;
    let rows = typed_rows(resources.layout()?, layer, rows);
    let lines = typed_lines(rows, area);
    let mut speech = Shape::new(rows, &lines, &field.prefix, &field.edit).layout(area, align)?.speech(field.is_edited)?;
    for line in speech.lines.iter_mut().flatten() {
        line.frame.x -= layer.frame.x + shift;
        line.frame.y -= layer.frame.y;
    }
    Some(speech)
}

pub(super) fn paint(
    layout: &PageLayout,
    layer: &DisplayLayer,
    area: Frame,
    glyphs: Op,
    rows: &[TextLine],
) -> Option<(Vec<Op>, Option<(Op, f64)>)> {
    let active = layout.active_field(layer.instance);
    let rows = typed_rows(layout, layer, rows);
    loom_bridge::set_typing_host(TypingHost {
        clusters,
        words,
        rows: |request| {
            let Some((field, text)) = request.other else { return laid_rows(request.layout) };
            Laid::find(request.layout, field, |laid| Some(laid.all_rows(text, 0))).unwrap_or_default()
        },
        speech: |layout, id, field| Laid::find(layout, id, |laid| {
            let lines = typed_lines(&laid.rows, laid.area);
            Shape::new(&laid.rows, &lines, &field.prefix, &field.edit).layout(laid.area, laid.align)?.speech(field.is_edited)
        }),
        spot: laid_spot,
        room: laid_room,
    });
    let typed = active.map(|active| (active.prefix.clone() + active.edit.text(), active.prefix.len()));
    let field = layout.identity(layer.element);
    let room = ROOM.get().filter(|(shown, _)| active.is_some() && *shown == field).map(|(_, room)| room);
    let Op::Text { color, align, .. } = glyphs else { return None };
    Laid { page: layout.serial(), field, area, align, rows: rows.to_vec(), typed, room }.keep();
    let misspelled = layout.misspelled(layer.element);
    let (edit, prefix) = match (active, misspelled) {
        (Some(active), _) => (&active.edit, &active.prefix),
        (None, Some(field)) => (&field.edit, &field.prefix),
        (None, None) => return None,
    };
    let lines = typed_lines(rows, area);
    let shape = Shape::new(rows, &lines, prefix, edit);
    let field = shape.layout(area, align)?;
    let mut inks = FieldInks::from_theme(&layout.theme, Ink::NONE, Ink::NONE);
    inks.foreground = color;
    if let Some(caret) = active.and_then(|active| active.caret) {
        inks.caret = caret;
    }
    let mut text = vec![glyphs];
    if let Some(misspelled) = misspelled {
        let color = if layout.theme.dark { MISSPELLED_DARK } else { MISSPELLED };
        field.dots(&misspelled.marks, |frame| {
            text.push(Op::Fill { frame, color, radius: frame.width / 2., ellipse: false });
        });
    }
    let mut ops = Vec::new();
    let mut blink = active.map(|active| active.blink);
    let caret = FieldPaint {
        active: active.zip(blink.as_mut()).map(|(active, blink)| (&active.edit, blink)),
        drop: None,
        key_window: active.is_some_and(|active| active.key_window),
        time: layout.field_time().unwrap_or(0.),
        inks: &inks,
    }
    .paint_contents(&field, &text, &mut ops);
    Some((ops, caret))
}
