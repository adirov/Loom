use super::{
    Error, TableRange,
    resources::{Face, Paragraphs, Row, ShapedText, Span},
};
use crate::desktop::text;
use loom_render::{
    Frame,
    list::TextLine,
    motion::{CounterLine, CounterRoll, CounterSegment, segments},
    page_text::{TextOutput, TextRequest},
    runtime::DisplayLayer,
    step_fills::PieTotal,
    text::Value,
};
use std::collections::HashMap;

const CAP_HEIGHT: f64 = 0.7;

#[derive(Default)]
pub(super) struct Counters {
    session: u64,
    previous: HashMap<u64, Counter>,
    current: HashMap<u64, Counter>,
    totals: HashMap<u64, Total>,
    shown_totals: HashMap<u64, Total>,
}

struct Total {
    text: String,
    size: f32,
    line: Option<CounterLine>,
    roll: Option<CounterRoll>,
    glyphs: HashMap<String, ShapedText>,
}

struct Counter {
    text: String,
    block: ShapedText,
    font: u64,
    color: u32,
    background: Option<u32>,
    place: f64,
    carried: f64,
    line: Option<CounterLine>,
    roll: Option<CounterRoll>,
    glyphs: HashMap<String, ShapedText>,
}

pub(super) fn property(request: &TextRequest<'_>, key: u16) -> Value {
    request
        .properties
        .iter()
        .rev()
        .find(|p| p.key == key && p.action.is_none())
        .map_or(Value::Null, |p| p.value)
}

pub(super) fn is_on(request: &TextRequest<'_>) -> Result<bool, Error> {
    match property(request, 131) {
        Value::String(id) => request.values.string(id).map(|mode| !mode.is_empty()),
        other => request.values.truth(other),
    }
    .map_err(|_| Error::Index)
}

pub(super) fn single(text: &str, face: Face<'_>, kern: f32) -> Result<ShapedText, Error> {
    let bytes = TableRange {
        start: 0,
        count: u32::try_from(text.len()).map_err(|_| Error::Limit)?,
    };
    let span = Span {
        bytes,
        face,
        gap: 0.,
        kern,
        attachment: None,
    };
    ShapedText::prepare(text, face, &[span], &[Row { bytes, cut: None }])
}

fn rolled(
    roll: &CounterRoll,
    now: f64,
    mut glyphs: HashMap<String, ShapedText>,
    face: Face<'_>,
    kern: f32,
    line: &TextLine,
    mut push: impl FnMut(TextLine) -> Result<(), Error>,
) -> Result<HashMap<String, ShapedText>, Error> {
    let metrics = Face {
        flags: face.flags & !1,
        ..face
    }
    .metrics()?;
    let height = f64::from(metrics.ascent) + f64::from(metrics.descent);
    let mut used = HashMap::new();
    for glyph in roll.glyphs(now) {
        let shaped = match glyphs.remove(glyph.text) {
            Some(shaped) => used.entry(glyph.text.to_owned()).or_insert(shaped),
            None => match used.entry(glyph.text.to_owned()) {
                std::collections::hash_map::Entry::Occupied(known) => known.into_mut(),
                std::collections::hash_map::Entry::Vacant(place) => {
                    place.insert(single(glyph.text, face, kern)?)
                }
            },
        };
        let pose = glyph.pose;
        if pose.opacity <= 0. {
            continue;
        }
        let left = f64::from(line.x) + glyph.x;
        let baseline = f64::from(line.baseline);
        let center = [
            left + glyph.advance / 2.,
            baseline - f64::from(face.size) * CAP_HEIGHT / 2.,
        ];
        push(TextLine {
            block: shaped.handle(),
            line: 0,
            x: (center[0] + (left - center[0]) * pose.scale) as f32,
            baseline: (center[1]
                + pose.offset * height
                + (baseline - center[1]) * pose.scale) as f32,
            scale: pose.scale as f32,
            opacity: line.opacity * pose.opacity as f32,
            tint: line.tint,
        })?;
    }
    Ok(used)
}

impl Counters {
    pub(super) fn begin(&mut self, session: u64) {
        self.previous.clear();
        self.shown_totals.clear();
        if self.session == session {
            std::mem::swap(&mut self.current, &mut self.previous);
            std::mem::swap(&mut self.totals, &mut self.shown_totals);
        }
        self.current.clear();
        self.totals.clear();
        self.session = session;
    }

    pub(super) fn finish(&mut self) {
        self.previous.clear();
        self.shown_totals.clear();
    }

    pub(super) fn total(&mut self, key: u64, face: Face<'_>, time: Option<f64>, total: PieTotal<'_>) -> Result<Option<Vec<TextLine>>, Error> {
        let segments = total.text.chars().map(|c| CounterSegment::new(c.encode_utf8(&mut [0; 4]), c.is_ascii_digit())).collect();
        let edges = total.cells.iter().map(|[x, _]| *x).chain([total.cells.last().map_or(0., |[x, advance]| x + advance)]).collect();
        let next = CounterLine::new(segments, edges, total.origin);
        let (mut roll, mut glyphs) = (None, HashMap::new());
        if let (Some(old), Some(now)) = (self.shown_totals.remove(&key), time) {
            roll = old.roll.filter(|roll| roll.is_running(now));
            if old.size == total.size {
                glyphs = old.glyphs;
            }
            if old.text != total.text {
                roll = old.line.zip(next.clone()).map(|(from, to)| {
                    let mut roll = roll.unwrap_or_else(|| CounterRoll::new(from));
                    roll.change(to, false, now);
                    roll
                });
            }
        }
        let mut lines = None;
        if let (Some(roll), Some(now)) = (&roll, time) {
            let line = TextLine { block: 0, line: 0, x: total.x as f32, baseline: total.baseline as f32, scale: 1., opacity: 1., tint: Some(total.tint) };
            let lines = lines.insert(Vec::new());
            glyphs = rolled(roll, now, glyphs, face, 0., &line, |line| {
                lines.push(line);
                Ok(())
            })?;
        } else {
            glyphs.clear();
        }
        #[cfg(feature = "capture")]
        total.fitted.get_or_init(|| Box::new(loom_render::drawing::PieTextLayout {
            width: total.width,
            size: total.size,
            cells: total.cells.to_vec(),
            rolling: roll.as_ref().zip(time).map(|(roll, now)| roll.glyphs(now).map(|g| (g.text.to_owned(), g.x)).collect()),
        }));
        self.totals.insert(key, Total { text: total.text.to_owned(), size: total.size, line: next, roll, glyphs });
        Ok(lines)
    }

    pub(super) fn tracked(layer: &DisplayLayer, request: &TextRequest<'_>, spans: &[Span<'_>]) -> Result<bool, Error> {
        Ok(layer.opacity > 0. && request.text.len() <= 4800 && spans.len() <= 1 && is_on(request)?)
    }

    fn line(
        cache: &mut Paragraphs,
        request: &TextRequest<'_>,
        face: Face<'_>,
        lines: &[TextLine],
        left: f64,
    ) -> Result<Option<CounterLine>, Error> {
        let [line] = lines else { return Ok(None) };
        if text::loom_text_right_to_left(line.block, line.line) {
            return Ok(None);
        }
        let count = match property(request, 132) {
            Value::Null => None,
            other => Some(request.values.text(other).map_err(|_| Error::Index)?),
        };
        let mut chars = request.text.char_indices();
        let mut end = 0;
        let mut breaks = Vec::new();
        for cluster in cache.clusters(&request.text, face, 0., true)?.iter() {
            let mut units = 0;
            while units < cluster.length {
                let (byte, ch) = chars.next().ok_or(Error::Index)?;
                units += ch.len_utf16() as u32;
                end = byte + ch.len_utf8();
            }
            breaks.push(end);
        }
        let found = segments(
            &request.text,
            count.as_deref().unwrap_or(&request.text),
            &breaks,
        );
        let mut at = 0;
        let mut edges = vec![0.];
        for segment in &found {
            at += segment.text.len();
            edges.push(f64::from(text::loom_text_x(line.block, line.line, at as u32)));
        }
        Ok(CounterLine::new(found, edges, f64::from(line.x) - left))
    }

    pub(super) fn prepare(
        &mut self,
        cache: &mut Paragraphs,
        request: &TextRequest<'_>,
        frame: Frame,
        place: f64,
        time: Option<f64>,
        moves: bool,
        block: ShapedText,
        spans: &[Span<'_>],
        output: &mut TextOutput<'_>,
    ) -> Result<(), Error> {
        let (face, kern) = match spans.first() {
            Some(span) => (span.face, span.kern),
            None => (super::face(request)?, 0.),
        };
        let has_marks = !output.written_spoilers().is_empty() || !output.written_pictures().is_empty() || !output.written_quotes().is_empty();
        let background = output.written_backgrounds().first().map(|background| background.color);
        let lines = output.take_lines();
        let font = super::desktop_morph::font(face, 0., kern);
        let key = request.identity.0;
        let next = if block.truncated || has_marks {
            None
        } else {
            Self::line(cache, request, face, &lines, frame.x)?
        };
        let (mut roll, mut glyphs, mut carried) = (None, HashMap::new(), 0.);
        if let (Some(old), Some(now)) = (self.previous.remove(&key), time)
            && old.font == font
            && old.background == background
            && (old.color == face.color || old.text == request.text)
        {
            roll = old.roll.filter(|roll| roll.is_running(now));
            if old.color == face.color {
                glyphs = old.glyphs;
            }
            if roll.is_some() {
                carried = old.carried + if moves { place - old.place } else { 0. };
            }
            if old.text != request.text {
                roll = match (old.line, &next) {
                    (Some(from), Some(to)) => {
                        let mut roll = roll.unwrap_or_else(|| CounterRoll::new(from.moved(if moves { place } else { old.place })));
                        let reversed = request
                            .values
                            .truth(property(request, 134))
                            .map_err(|_| Error::Index)?;
                        roll.change(to.clone().moved(place - carried), reversed, now);
                        Some(roll)
                    }
                    _ => None,
                };
            }
        }
        if let (Some(roll), Some(now), [line]) = (&roll, time, lines.as_slice()) {
            glyphs = rolled(roll, now, glyphs, face, kern, line, |line| output.line(line))?;
        } else {
            glyphs.clear();
            for line in lines {
                output.line(line)?;
            }
        }
        self.current.insert(
            key,
            Counter {
                text: request.text.clone(),
                block,
                font,
                color: face.color,
                background,
                place,
                carried,
                line: next,
                roll,
                glyphs,
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_render::{
        list::Trust,
        page_text::PageText,
        runtime::{Page, PageEvent, PageSurface, Size},
    };

    #[test]
    fn a_counter_rolls_only_between_lines_without_right_to_left_letters() {
        crate::desktop::text::tests::install_bundled();
        let hex = "4c4f4f4d04000900016e05476966742008d8a3d8b2d8b1d98205506561636808d8a3d8add985d8b109d987d8afd98ad8a9200e4769667420d987d8afd98ad8a92002676f000101030200070300050201000a020701000003020605080600050307070005040701000003020605080600050407070005030701000003020605080600050307070005050300050601000a020300050701000a02010003040101000006070300030001001900031a830002000300030001011900031a830002000300030001021900031a830002000300030001031900031a830002000300030001041900031a830002000300030001051900031a8300020000000101000308060001020304050601080000000700";
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = |now| PageSurface { viewport: Size { width: 300., height: 200. }, now, ..PageSurface::default() };
        let mut measure = super::super::DesktopMeasurer::new(1.);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(1.), &mut measure).unwrap();
        let mut counters = Counters::default();
        let mut cache = Paragraphs::default();
        let mut travels = 0;
        for (now, turn, latin) in [(1., false, false), (2., true, true), (2.1, false, true), (9., false, false)] {
            let events = [PageEvent::Handler("go", &[])];
            page.step(&events[..usize::from(turn)], &[], surface(now), &mut measure).unwrap();
            let snapshot = page.snapshot().unwrap();
            let mut rolls = Vec::new();
            counters.begin(snapshot.session_id);
            PageText::default()
                .prepare_layers(&snapshot, |layer, field, request, output| {
                    let mut theme = snapshot.layout.theme.clone();
                    let (block, spans) = super::super::desktop_rows::shape(
                        &mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), |_| Ok(()), |_, _| Ok(()),
                    )?;
                    let whole = block.handle();
                    counters.prepare(&mut cache, &request, layer.frame, layer.frame.x, snapshot.layout.counter_time(), false, block, &spans, output)?;
                    rolls.push(output.written_lines().iter().all(|line| line.block != whole));
                    if let (false, Some(roll)) = (cfg!(target_os = "macos"), &counters.current[&request.identity.0].roll) {
                        let face = super::super::face(&request)?;
                        let size = f64::from(face.size);
                        let still = output.written_lines().iter().find(|line| line.scale == 1.).unwrap().baseline;
                        let up = size * CAP_HEIGHT / 2.;
                        let shown = roll.glyphs(now).filter(|glyph| glyph.pose.opacity > 0.);
                        for (glyph, line) in shown.zip(output.written_lines()).filter(|(glyph, _)| glyph.pose.offset != 0.) {
                            let moved = f64::from(line.baseline - still) + up - up * glyph.pose.scale;
                            assert!((moved / glyph.pose.offset - size * 2444. / 2048.).abs() < 0.01, "{moved} {}", glyph.pose.offset);
                            travels += 1;
                        }
                    }
                    Ok(())
                })
                .unwrap();
            counters.finish();
            assert_eq!(rolls, [latin, false, false, false, false, false], "{now}");
        }
        assert!(cfg!(target_os = "macos") || travels > 1);
    }
}
