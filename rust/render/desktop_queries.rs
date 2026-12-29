use super::{
    Error, TableRange,
    desktop_measure::place,
    desktop_rows::{self, Cut, Flow, Laid},
    face, resources,
};
use crate::desktop::text::{self, LoomTextGlyph};
use loom_render::{
    page_font::PageFont,
    page_text::{FieldLines, TextRequest, requested_alone},
    runtime::Theme,
    text::{
        EvaluatedProperty, TextCluster, TextFacts, TextFont, TextFrame, TextQuery, TextRow, Value, Values, characters, plain_text, span_text,
    },
};

const MOST_RUNS: usize = 512;
const LINE_LIMIT: u16 = 27;
const TRUNCATION: u16 = 139;
const KERN: u16 = 271;
const RUN_FIELDS: [&str; 9] =
    ["size", "weight", "design", "monospaced", "digits", "features", "name", "kern", "style"];

pub(super) fn answer(query: &TextQuery<'_>) -> Option<TextFacts> {
    facts(query).ok()
}

fn property(key: u16, value: Value) -> EvaluatedProperty {
    EvaluatedProperty { key, value, action: None, binding: None }
}

#[derive(Clone, Default)]
struct Look<'a> {
    fields: Vec<(&'a str, Value)>,
    is_rounded: bool,
}

impl<'a> Look<'a> {
    fn new(values: Values<'a>, font: Value) -> Result<Self, Error> {
        let mut look = Self::default();
        look.add(values, font)?;
        Ok(look)
    }

    fn set(&mut self, name: &'a str, value: Value) {
        if name == "design" {
            self.is_rounded = false;
        }
        self.fields.retain(|(field, _)| *field != name);
        self.fields.push((name, value));
    }

    fn add(&mut self, values: Values<'a>, font: Value) -> Result<(), Error> {
        if let Value::Record(id) = font {
            let (keys, fields) = values.record(id).map_err(|_| Error::Index)?;
            for (&key, &value) in keys.iter().zip(fields) {
                self.set(values.string(key).map_err(|_| Error::Index)?, value);
            }
        } else if values.double(font).is_some() {
            self.set("size", font);
        }
        Ok(())
    }

    fn of_run(&self, values: Values<'a>, run: Value) -> Result<Self, Error> {
        let mut look = self.clone();
        if let Value::Record(_) = run {
            let own = Self::new(values, run)?;
            for name in RUN_FIELDS {
                let value = own.field(name);
                if value != Value::Null {
                    look.set(name, value);
                }
            }
            let mono = own.field("mono");
            if mono != Value::Null {
                look.set("monospaced", mono);
            }
            if values.truth(own.field("rounded")).map_err(|_| Error::Index)? {
                look.set("design", Value::Null);
                look.is_rounded = true;
            }
            look.add(values, own.field("font"))?;
        }
        Ok(look)
    }

    fn field(&self, name: &str) -> Value {
        self.fields.iter().find(|(field, _)| *field == name).map_or(Value::Null, |&(_, value)| value)
    }

    fn properties(&self) -> Vec<EvaluatedProperty> {
        let keys = [
            ("style", 24),
            ("size", 25),
            ("weight", 26),
            ("design", 172),
            ("features", 256),
            ("kern", KERN),
            ("truncation", TRUNCATION),
            ("markdown", 67),
        ];
        let known = keys.map(|(name, key)| property(key, self.field(name)));
        known.into_iter().filter(|p| p.value != Value::Null).collect()
    }

    fn font(&self, values: Values<'a>, properties: &[EvaluatedProperty]) -> Result<PageFont<'a>, Error> {
        let is_on = |name| values.truth(self.field(name)).map_err(|_| Error::Index);
        let mut font = PageFont::local(properties, values)?;
        if font.style.is_none() {
            font.size.get_or_insert(13.);
            font.weight.get_or_insert("regular");
        }
        let (mut is_monospaced, digits) = (is_on("monospaced")?, is_on("digits")?);
        if self.is_rounded {
            font.design = Some("rounded");
        }
        if let Value::String(name) = self.field("name") {
            let name = values.string(name).map_err(|_| Error::Index)?.to_lowercase();
            if ["mono", "menlo", "courier"].iter().any(|part| name.contains(part)) {
                (is_monospaced, font.design) = (true, None);
            }
        }
        font.digits = digits && !is_monospaced;
        font.monospaced = (is_monospaced || digits).then_some(is_monospaced);
        Ok(font)
    }

    fn face(&self, values: Values<'a>) -> Result<(resources::Face<'static>, f32), Error> {
        let properties = self.properties();
        let font = self.font(values, &properties)?;
        let face = requested_alone(values, &properties, font, String::new(), Value::Null, place(0.), |request| {
            face(&request)
        })??;
        let kern = values.double(self.field("kern")).filter(|kern| kern.is_finite());
        Ok((face, kern.map_or(0., |kern| kern.clamp(-100., 100.) as f32)))
    }
}

fn facts(query: &TextQuery<'_>) -> Result<TextFacts, Error> {
    let values = query.values;
    let look = Look::new(values, query.font)?;
    if query.name == "text.font" {
        let metrics = look.face(values)?.0.metrics()?;
        let [ascent, descent, cap_height, x_height] =
            [metrics.ascent, metrics.descent, metrics.cap_height, metrics.x_height].map(f64::from);
        return Ok(TextFacts::Font(TextFont { ascent, descent, cap_height, x_height }));
    }
    let is_rendered = values.truth(look.field("rendered")).map_err(|_| Error::Index)?;
    let has_own_runs = match query.name {
        "text.drawingSize" => false,
        "text.measure" => !is_rendered,
        _ => true,
    };
    let mut properties = look.properties();
    let cut = match look.field("truncation") {
        Value::String(name) if !matches!(query.name, "text.lines" | "text.containerSize") => Cut::named(values.string(name).map_err(|_| Error::Index)?),
        _ => Cut::End,
    };
    let is_one_line = matches!(cut, Cut::Middle | Cut::Start);
    if matches!(query.name, "text.lines" | "text.drawingSize" | "text.containerSize") {
        properties.retain(|p| p.key != TRUNCATION);
    }
    let (mut text, spans) = match query.text {
        spans @ (Value::List(_) | Value::Spans(_)) => (plain_text(values, spans).map_err(|_| Error::Index)?, spans),
        text => (values.text(text).map_err(|_| Error::Index)?, Value::Null),
    };
    let is_empty = text.is_empty();
    if is_empty && query.name == "text.containerSize" {
        text.push('x');
    } else if is_empty {
        return Ok(match query.name {
            "text.lines" => TextFacts::Rows(Vec::new()),
            "text.clusters" => TextFacts::Clusters(Vec::new()),
            _ => TextFacts::Size([0.; 2], 0),
        });
    }
    let flow = match query.name {
        "text.measure" if is_rendered && matches!(spans, Value::List(_)) => Flow::Drawn,
        "text.measure" | "text.size" => Flow::Measured,
        "text.containerSize" => Flow::Contained,
        _ => Flow::Shaped,
    };
    let mut paragraphs = resources::Paragraphs::default();
    let limit = usize::try_from(query.line_limit).unwrap_or(0);
    if let Value::List(items) = spans
        && has_own_runs
    {
        let mut runs = Vec::new();
        for &item in values.list(items).map_err(|_| Error::Index)?.iter().take(MOST_RUNS) {
            let count = span_text(values, item).map_err(|_| Error::Index)?.len();
            if count == 0 {
                continue;
            }
            let start = runs.last().map_or(0, |run: &resources::Span<'_>| run.bytes.start + run.bytes.count);
            let bytes = TableRange { start, count: count.try_into().map_err(|_| Error::Limit)? };
            let (face, kern) = look.of_run(values, item)?.face(values)?;
            runs.push(resources::Span { bytes, face, gap: 0., kern, attachment: None });
        }
        let limit = match limit {
            0 if is_one_line && flow == Flow::Drawn => 1,
            0 => usize::MAX,
            limit => limit,
        };
        let base = runs.first().ok_or(Error::Index)?.face;
        let laid = desktop_rows::faces(&mut paragraphs, &text, runs, base, query.max_width, limit, cut, flow)?;
        return Reader { laid: &laid, text: &text, request: None, is_one_line, flow }.facts(query);
    }
    if limit > 0 {
        properties.push(property(LINE_LIMIT, Value::Int(query.line_limit)));
    }
    let font = look.font(values, &properties)?;
    requested_alone(values, &properties, font, text, spans, place(query.max_width), |request| {
        let mut pictures = resources::NamedPictures::default();
        let laid = desktop_rows::lay(
            &mut paragraphs,
            flow,
            &request,
            &mut Theme::standard(false),
            None,
            |rows| pictures.answer_inline(rows, 1.),
            |_, _| Ok(()),
        )?;
        Reader { laid: &laid, text: &request.text, request: Some(&request), is_one_line, flow }.facts(query)
    })?
    .map(|facts| match facts {
        TextFacts::Size([_, height], lines) if is_empty => TextFacts::Size([0., height], lines),
        facts => facts,
    })
}

struct Shape<'a> {
    text: &'a str,
    byte: usize,
    index: Option<usize>,
    glyph: LoomTextGlyph,
}

struct Reader<'a> {
    laid: &'a Laid<'a>,
    text: &'a str,
    request: Option<&'a TextRequest<'a>>,
    is_one_line: bool,
    flow: Flow,
}

impl<'a> Reader<'a> {
    fn facts(&self, query: &TextQuery<'_>) -> Result<TextFacts, Error> {
        let count = self.laid.rows.len();
        let mut widths = (0..count as u32)
            .map(|line| Ok(self.laid.block.measured_line(line, false)?.width))
            .collect::<Result<Vec<_>, Error>>()?;
        if self.flow == Flow::Drawn {
            widths.iter_mut().for_each(|width| *width = width.min(query.max_width));
        } else if let (Some(width), Some(last)) = (self.laid.cut_width, widths.last_mut()) {
            *last = width;
        }
        Ok(match query.name {
            "text.lines" => TextFacts::Rows(self.rows(&widths)),
            "text.clusters" => TextFacts::Clusters(self.clusters()?),
            "text.frames" => TextFacts::Frames(self.frames(&widths, query.line_limit)?),
            "text.containerSize" => {
                let [ascent, descent] = self.extents()?;
                let count = count + usize::from(self.text.ends_with(['\n', '\r', '\u{2028}', '\u{2029}']));
                TextFacts::Size([self.widest()?, count as f64 * (ascent + descent).ceil()], count as i64)
            }
            "text.drawingSize" if self.laid.quotes.is_none() => {
                let count = if self.is_one_line { 1 } else { count };
                TextFacts::Size([self.widest()?, count as f64 * self.laid.grid.advance()], count as i64)
            }
            _ => {
                let size = match &self.laid.quotes {
                    Some(quotes) => [quotes.size.width, quotes.size.height],
                    None => {
                        let widest = widths.into_iter().fold(0., f64::max);
                        [widest, count as f64 * self.laid.grid.advance()]
                    }
                };
                TextFacts::Size(size, count as i64)
            }
        })
    }

    fn widest(&self) -> Result<f64, Error> {
        Ok(self.clusters()?.iter().map(|cluster| cluster.edges[1]).fold(0., f64::max))
    }

    fn extents(&self) -> Result<[f64; 2], Error> {
        let metrics = self.laid.font.metrics()?;
        Ok([metrics.ascent, metrics.descent].map(f64::from))
    }

    fn frames(&self, widths: &[f64], line_limit: i64) -> Result<Vec<TextFrame>, Error> {
        let [ascent, descent] = self.extents()?;
        let clusters = self.clusters()?;
        let starts = self.laid.rows.iter().map(|row| row.bytes.start);
        let paragraphs = FieldLines::paragraph_directions(self.text, starts).zip(self.pieces());
        let rows = self.baselines().into_iter().zip(widths).zip(paragraphs).enumerate();
        Ok(rows
            .map(|(line, ((y, &width), (reads_right_to_left, (_, text))))| {
                let mut row = clusters.iter().filter(|cluster| cluster.line == line).map(|cluster| cluster.is_backwards);
                let is_last_allowed = line_limit == line as i64 + 1;
                let ends_in_space = !text.trim_end().is_empty()
                    && text.ends_with(char::is_whitespace)
                    && (self.cut().is_none() || line + 1 < widths.len());
                let is_right_to_left = reads_right_to_left && ends_in_space
                    || if is_last_allowed { row.any(|is| is) } else { row.next() == Some(true) };
                TextFrame { y, width, height: (ascent + descent).floor(), is_right_to_left }
            })
            .collect())
    }

    fn baselines(&self) -> Vec<f64> {
        match (&self.laid.quotes, self.request) {
            (Some(quotes), Some(request)) => {
                quotes.bands([0.; 2], request).iter().map(|band| band.origin[1]).collect()
            }
            _ => (0..self.laid.rows.len()).map(|line| self.laid.grid.baseline(line)).collect(),
        }
    }

    fn cut(&self) -> Option<std::ops::Range<usize>> {
        let cut = self.laid.rows.last()?.cut?;
        Some(cut.start as usize..(cut.start + cut.count) as usize)
    }

    fn pieces(&self) -> Vec<(usize, &'a str)> {
        let rows = &self.laid.rows;
        rows.iter()
            .enumerate()
            .map(|(line, row)| {
                let start = row.bytes.start as usize;
                let shown = start + row.bytes.count as usize;
                let end = match (rows.get(line + 1), self.cut()) {
                    (Some(next), _) => next.bytes.start as usize,
                    (None, Some(cut)) if cut.end == shown => cut.start,
                    (None, None) if &self.text[shown..] == "\n" && !self.text[start..shown].contains('\n') => shown + 1,
                    _ => shown,
                };
                (start, &self.text[start..end])
            })
            .collect()
    }

    fn rows(&self, widths: &[f64]) -> Vec<TextRow> {
        let baseline = self.baselines().first().copied().unwrap_or(0.);
        let pieces = self.pieces().into_iter().zip(widths);
        pieces
            .zip(0..)
            .map(|(((_, text), &width), line)| {
                let ink = text::loom_text_ink(self.laid.block.handle(), line);
                let ink = [ink.x, ink.y, ink.width, ink.height].map(f64::from);
                TextRow { text: text.to_owned(), width, baseline, ink: (ink[2] > 0. && ink[3] > 0.).then_some(ink) }
            })
            .collect()
    }

    fn glyph(&self, line: usize, byte: usize) -> LoomTextGlyph {
        text::loom_text_glyph(self.laid.block.handle(), line as u32, byte as u32)
    }

    fn shapes(&self, line: usize, (start, piece): (usize, &'a str), index: &mut usize) -> Vec<Shape<'a>> {
        let cut = self.cut();
        let mut found: Vec<Shape<'a>> = Vec::new();
        let mut end = start;
        for character in characters(piece) {
            let (byte, unit) = (end, *index);
            end += character.len();
            *index += character.encode_utf16().count();
            if cut.as_ref().is_some_and(|cut| cut.contains(&byte)) {
                continue;
            }
            let mut glyph = self.glyph(line, byte);
            let starts_earlier = (glyph.start as usize) < byte;
            if starts_earlier {
                glyph.glyphs = 0;
            }
            for (part, _) in character.char_indices().skip(1) {
                let next = self.glyph(line, byte + part);
                if next.start as usize == byte + part {
                    join(&mut glyph, next);
                }
            }
            match found.last_mut() {
                Some(last) if starts_earlier => {
                    last.text = &self.text[last.byte..end];
                    join(&mut last.glyph, glyph);
                }
                _ => found.push(Shape { text: character, byte, index: Some(unit), glyph }),
            }
        }
        found
    }

    fn clusters(&self) -> Result<Vec<TextCluster>, Error> {
        let baselines = self.baselines();
        let [ascent, descent] = self.extents()?;
        let pieces = self.pieces();
        let (mut clusters, mut unit) = (Vec::new(), 0);
        for (line, &piece) in pieces.iter().enumerate() {
            let mut row = self.shapes(line, piece, &mut unit);
            if let Some(cut) = self.cut().filter(|_| line + 1 == pieces.len()) {
                row.push(Shape { text: "…", byte: cut.start, index: None, glyph: self.glyph(line, cut.start) });
            }
            let order = |shape: &Shape<'_>| if shape.glyph.backwards { -(shape.byte as i64) } else { shape.byte as i64 };
            row.sort_by(|a, b| a.glyph.left.total_cmp(&b.glyph.left).then(order(a).cmp(&order(b))));
            let mut glyph_index = 0;
            for Shape { text, byte, index, glyph } in row {
                let face = if index.is_some() { self.face(byte) } else { self.laid.font };
                clusters.push(TextCluster {
                    text: text.to_owned(),
                    index,
                    line,
                    edges: [glyph.left, glyph.right].map(f64::from),
                    is_backwards: glyph.backwards,
                    top: line as f64 * self.laid.grid.advance(),
                    baseline: *baselines.get(line).ok_or(Error::Index)?,
                    ascent,
                    descent,
                    font: if glyph.emoji { "ColorEmoji" } else { face.family }.to_owned(),
                    size: decimal(face.size),
                    glyphs: glyph.glyphs as usize,
                    glyph_index,
                });
                glyph_index += glyph.glyphs as usize;
            }
        }
        Ok(clusters)
    }

    fn face(&self, byte: usize) -> resources::Face<'a> {
        let spans = &self.laid.spans;
        let index = spans.partition_point(|span| (span.bytes.start + span.bytes.count) as usize <= byte);
        spans.get(index).or(spans.last()).map_or(self.laid.font, |span| span.face)
    }
}

fn join(glyph: &mut LoomTextGlyph, other: LoomTextGlyph) {
    glyph.glyphs += other.glyphs;
    glyph.emoji |= other.emoji;
    if other.right > other.left {
        [glyph.left, glyph.right] = if glyph.right > glyph.left {
            [glyph.left.min(other.left), glyph.right.max(other.right)]
        } else {
            [other.left, other.right]
        };
    }
}

fn decimal(size: f32) -> f64 {
    size.to_string().parse().unwrap_or(size.into())
}
